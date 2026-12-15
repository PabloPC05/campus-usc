//! El adaptador IMAP: órdenes de texto, literales y el contrato del motor fuera.
//!
//! IMAP es un protocolo de líneas con literales (`{123}` seguido de 123 bytes) y aquí se trata
//! como tal: el adaptador **compone** órdenes y **lee** respuestas, y todo lo que no es composición
//! está en otro módulo (MIME en [`crate::mime`], búsqueda en [`crate::busqueda`], saneado en
//! [`crate::saneado`]).
//!
//! La costura es [`CanalImap`]: una orden entra, una respuesta sale. En este repositorio hay un
//! canal sintético y, en las pruebas, un socket de bucle local. **No hay una ruta a un servidor de
//! correo real**: no hay TLS, ni XOAUTH2, ni DNS. Eso es de la fase que tenga permiso, y está dicho
//! en `docs/CORREO-MOTOR.md`.
//!
//! Tres cosas que se hacen como se tienen que hacer y se prueban:
//!
//! - **Paginación por `UID`**, no por número de mensaje: un `UID` no cambia cuando alguien borra
//!   otro mensaje, y el número sí.
//! - **`has:attachment` se filtra en local**, porque IMAP no tiene criterio para eso.
//! - **El `id` de un mensaje lleva su carpeta dentro** (`i:<uid>:<carpeta>`), así que se puede leer
//!   un mensaje sin haber buscado antes y sin guardar estado entre llamadas.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::busqueda::{self, FiltroLocal};
use crate::codificacion::{base64_codificar, base64_decodificar, decodificar_palabras};
use crate::contrato::{LIMITES, Operacion, validar_solicitud};
use crate::fechas;
use crate::hilo::{self, Claves};
use crate::mensaje::{Adjunto, Carpeta, Direccion, Lectura, Mensaje};
use crate::mime;
use crate::motor::{AprobacionHumana, MotorCorreo, MotorError};
use crate::saneado;

/// Por qué falló una orden.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImapError {
    /// No se pudo hablar con el servidor.
    #[error("no se pudo completar la orden: {0}")]
    Canal(String),
    /// La respuesta no tiene la forma que IMAP manda.
    #[error("la respuesta de IMAP no se entiende: {0}")]
    Protocolo(String),
}

/// Quien sabe mandar una orden IMAP y devolver la respuesta.
pub trait CanalImap: Send + Sync {
    /// Manda la orden (sin la etiqueta: la pone el canal, que es quien conoce el diálogo) y
    /// devuelve la respuesta completa, incluida la línea etiquetada.
    ///
    /// # Errors
    ///
    /// [`ImapError::Canal`] si no hay forma de completarla.
    fn mandar(&self, orden: &str) -> Result<String, ImapError>;
}

/// Cuántos candidatos se miran como mucho al reconstruir un hilo.
const CANDIDATOS_DE_HILO: usize = 200;

/// El adaptador.
pub struct Imap<C: CanalImap> {
    canal: C,
    cuenta: String,
    /// La carpeta seleccionada, para no repetir `SELECT` en cada llamada.
    seleccionada: Mutex<Option<String>>,
}

impl<C: CanalImap> Imap<C> {
    /// Un adaptador sobre ese canal, para esa cuenta.
    #[must_use]
    pub fn nuevo(canal: C, cuenta: impl Into<String>) -> Self {
        Self {
            canal,
            cuenta: cuenta.into(),
            seleccionada: Mutex::new(None),
        }
    }

    /// La cuenta con la que trabaja.
    #[must_use]
    pub fn cuenta(&self) -> &str {
        &self.cuenta
    }

    fn mandar(&self, orden: &str) -> Result<String, MotorError> {
        self.canal
            .mandar(orden)
            .map_err(|fallo| MotorError::Limite {
                motivo: fallo.to_string(),
            })
    }

    /// Las carpetas del servidor, con su alias cuando el uso especial lo dice.
    fn listar(&self) -> Result<Vec<Carpeta>, MotorError> {
        let respuesta = self.mandar("LIST \"\" \"*\"")?;
        Ok(parsear_list(&respuesta))
    }

    /// El nombre real de la carpeta que corresponde a un alias del contrato.
    fn carpeta_real(&self, alias: Option<&str>) -> Result<String, MotorError> {
        let Some(alias) = alias.filter(|alias| !alias.is_empty()) else {
            return Ok("INBOX".to_owned());
        };
        if let Some(nombre) = alias.strip_prefix("r:") {
            return Ok(nombre.to_owned());
        }
        let carpetas = self.listar()?;
        carpetas
            .iter()
            .find(|carpeta| carpeta.alias.as_deref() == Some(alias))
            .map(|carpeta| carpeta.nombre.clone())
            .or_else(|| {
                carpetas
                    .iter()
                    .find(|carpeta| {
                        carpeta
                            .nombre
                            .eq_ignore_ascii_case(&nombre_por_defecto(alias))
                    })
                    .map(|carpeta| carpeta.nombre.clone())
            })
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("la carpeta {alias}"),
            })
    }

    fn seleccionar(&self, carpeta: &str) -> Result<(), MotorError> {
        let ya_esta = self
            .seleccionada
            .lock()
            .is_ok_and(|actual| actual.as_deref() == Some(carpeta));
        if ya_esta {
            return Ok(());
        }
        let respuesta = self.mandar(&format!("SELECT {}", comillas(carpeta)))?;
        if respuesta.contains("NO ") || respuesta.contains("BAD ") {
            return Err(MotorError::NoExiste {
                que: format!("la carpeta {carpeta}"),
            });
        }
        if let Ok(mut actual) = self.seleccionada.lock() {
            *actual = Some(carpeta.to_owned());
        }
        Ok(())
    }

    fn buscar_uids(&self, linea: &str) -> Result<Vec<u32>, MotorError> {
        let respuesta = self.mandar(&format!("UID SEARCH {linea}"))?;
        Ok(parsear_search(&respuesta))
    }

    /// Los mensajes de esos `UID`, solo con sus cabeceras.
    fn cabeceras(&self, uids: &[u32], carpeta: &str) -> Result<Vec<Resumen>, MotorError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let conjunto = uids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<String>>()
            .join(",");
        let respuesta = self.mandar(&format!(
            "UID FETCH {conjunto} (UID FLAGS BODY.PEEK[HEADER.FIELDS (FROM TO SUBJECT DATE MESSAGE-ID REFERENCES)])"
        ))?;
        Ok(parsear_fetch_cabeceras(&respuesta)
            .into_iter()
            .map(|registro| {
                let cabeceras = mime::leer_cabeceras_de_texto(&registro.cabeceras);
                let claves = Claves::desde_cabeceras(
                    cabeceras.obtener("references"),
                    cabeceras.obtener("message-id"),
                );
                Resumen {
                    uid: registro.uid,
                    carpeta: carpeta.to_owned(),
                    asunto: cabeceras.obtener("subject").map(decodificar_palabras),
                    de: cabeceras
                        .obtener("from")
                        .map(parsear_direcciones)
                        .unwrap_or_default(),
                    para: cabeceras
                        .obtener("to")
                        .map(parsear_direcciones)
                        .unwrap_or_default(),
                    fecha: cabeceras
                        .obtener("date")
                        .and_then(fechas::desde_rfc5322)
                        .unwrap_or_default(),
                    leido: registro.leido,
                    hilo: hilo::de_mensaje(&self.cuenta, &claves),
                }
            })
            .collect())
    }

    fn crudo(&self, uid: u32) -> Result<Vec<u8>, MotorError> {
        let respuesta = self.mandar(&format!("UID FETCH {uid} (BODY.PEEK[])"))?;
        literales(&respuesta)
            .into_iter()
            .max_by_key(Vec::len)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el mensaje {uid}"),
            })
    }

    fn id_de(uid: u32, carpeta: &str) -> String {
        format!("i:{uid}:{}", codificar_carpeta(carpeta))
    }

    fn partir_id(id: &str) -> Result<(u32, String), MotorError> {
        let resto = id.strip_prefix("i:").ok_or_else(|| MotorError::NoExiste {
            que: format!("el mensaje {id}"),
        })?;
        let (uid, carpeta) = resto.split_once(':').ok_or_else(|| MotorError::NoExiste {
            que: format!("el mensaje {id}"),
        })?;
        Ok((
            uid.parse().map_err(|_| MotorError::NoExiste {
                que: format!("el mensaje {id}"),
            })?,
            decodificar_carpeta(carpeta)?,
        ))
    }
}

fn nombre_por_defecto(alias: &str) -> String {
    match alias {
        "enviados" => "Sent".to_owned(),
        "borradores" => "Drafts".to_owned(),
        "archivo" => "Archive".to_owned(),
        "spam" => "Junk".to_owned(),
        "papelera" => "Trash".to_owned(),
        "destacados" => "Flagged".to_owned(),
        _ => "INBOX".to_owned(),
    }
}

/// Lo que se saca de las cabeceras de un mensaje para el resumen.
#[derive(Debug, Clone)]
struct Resumen {
    uid: u32,
    carpeta: String,
    asunto: Option<String>,
    de: Vec<Direccion>,
    para: Vec<Direccion>,
    fecha: String,
    leido: bool,
    hilo: Option<String>,
}

impl Resumen {
    fn a_mensaje(&self, cuenta: &str, id: String) -> Mensaje {
        Mensaje {
            id,
            cuenta: cuenta.to_owned(),
            carpeta: Carpeta::alias_de_nombre(&self.carpeta)
                .or_else(|| Carpeta::alias_de_uso(&self.carpeta))
                .map(str::to_owned)
                .or_else(|| Some(self.carpeta.clone())),
            asunto: self.asunto.clone(),
            de: self.de.clone(),
            para: self.para.clone(),
            fecha: self.fecha.clone(),
            extracto: None,
            leido: self.leido,
            adjuntos: Vec::new(),
            hilo: self.hilo.clone(),
        }
    }
}

impl<C: CanalImap> MotorCorreo for Imap<C> {
    fn carpetas(&self, cuenta: &str) -> Result<Value, MotorError> {
        if !cuenta.is_empty() && cuenta != self.cuenta {
            return Err(MotorError::SinPermiso {
                operacion: Operacion::Carpetas,
            });
        }
        let carpetas = self.listar()?;
        let carpetas: Vec<Value> = carpetas
            .iter()
            .take(LIMITES.carpetas_max)
            .map(Carpeta::a_json)
            .collect();
        Ok(json!({ "carpetas": carpetas }))
    }

    fn buscar(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Buscar, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let consulta = busqueda::desde_solicitud(solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let limite = solicitud
            .get("limite")
            .and_then(Value::as_u64)
            .and_then(|limite| usize::try_from(limite).ok())
            .filter(|limite| *limite > 0)
            .unwrap_or(LIMITES.mensajes_por_pagina);
        let carpeta = self.carpeta_real(consulta.carpeta.as_deref())?;
        self.seleccionar(&carpeta)?;
        let plan = busqueda::plan_imap(&consulta);
        let mut uids = self.buscar_uids(&plan.linea())?;
        uids.sort_unstable();
        uids.dedup();
        // El cursor de página es el último `UID` visto: si alguien borra un mensaje por el medio,
        // los siguientes no se mueven.
        let cursor = match solicitud.get("pagina").and_then(Value::as_str) {
            Some(pagina) if !pagina.is_empty() => {
                let resto = pagina
                    .strip_prefix("i:")
                    .ok_or_else(|| MotorError::NoExiste {
                        que: format!("la página {pagina}"),
                    })?;
                resto.parse::<u32>().map_err(|_| MotorError::NoExiste {
                    que: format!("la página {pagina}"),
                })?
            }
            Some(_) | None => 0,
        };
        let candidatos: Vec<u32> = uids.into_iter().filter(|uid| *uid > cursor).collect();

        // `has:attachment` no existe en IMAP: se comprueba en local, y eso cuesta una descarga por
        // candidato. Se dice en la documentación en vez de fingir un criterio del servidor.
        let con_adjuntos = plan.locales.contains(&FiltroLocal::ConAdjuntos);
        let total = candidatos.len();
        let mut consumidos = 0;
        let mut elegidos: Vec<u32> = Vec::new();
        for (indice, uid) in candidatos.iter().enumerate() {
            if elegidos.len() == limite {
                consumidos = indice;
                break;
            }
            consumidos = indice + 1;
            if con_adjuntos {
                let crudo = self.crudo(*uid)?;
                if mime::analizar(&crudo).adjuntos().is_empty() {
                    continue;
                }
            }
            elegidos.push(*uid);
        }
        // Solo hay página siguiente si quedaban candidatos sin mirar: ofrecer una página vacía
        // porque la anterior venía llena hace que un cliente pida una vez de más.
        let siguiente = if consumidos < total {
            elegidos.last().map(|uid| format!("i:{uid}"))
        } else {
            None
        };
        let resumenes = self.cabeceras(&elegidos, &carpeta)?;
        let mensajes: Vec<Value> = resumenes
            .iter()
            .map(|resumen| {
                let id = Self::id_de(resumen.uid, &carpeta);
                resumen.a_mensaje(&self.cuenta, id).a_json()
            })
            .collect();
        Ok(json!({
            "mensajes": mensajes,
            "siguiente_pagina": siguiente,
        }))
    }

    fn leer(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Leer, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let (uid, carpeta) = Self::partir_id(id)?;
        self.seleccionar(&carpeta)?;
        let crudo = self.crudo(uid)?;
        let analizado = mime::analizar(&crudo);
        let maximo = solicitud
            .get("maximo_caracteres")
            .and_then(Value::as_u64)
            .and_then(|maximo| usize::try_from(maximo).ok());
        let cuerpo = saneado::cuerpo(
            analizado.texto().as_deref(),
            analizado.html().as_deref(),
            maximo,
        );
        let claves = Claves::desde_cabeceras(
            analizado.cabeceras.obtener("references"),
            analizado.cabeceras.obtener("message-id"),
        );
        let lectura = Lectura {
            id: id.to_owned(),
            cuenta: self.cuenta.clone(),
            asunto: analizado
                .cabeceras
                .obtener("subject")
                .map(decodificar_palabras),
            de: analizado
                .cabeceras
                .obtener("from")
                .map(parsear_direcciones)
                .unwrap_or_default(),
            para: analizado
                .cabeceras
                .obtener("to")
                .map(parsear_direcciones)
                .unwrap_or_default(),
            fecha: analizado
                .cabeceras
                .obtener("date")
                .and_then(fechas::desde_rfc5322)
                .unwrap_or_default(),
            texto: cuerpo.texto,
            html: cuerpo.html,
            adjuntos: adjuntos_numerados(&analizado)
                .into_iter()
                .map(|(_, adjunto)| adjunto)
                .collect(),
            hilo: hilo::de_mensaje(&self.cuenta, &claves),
        };
        Ok(lectura.a_json())
    }

    fn hilo(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Hilo, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let (uid, carpeta) = Self::partir_id(id)?;
        self.seleccionar(&carpeta)?;
        let crudo = self.crudo(uid)?;
        let analizado = mime::analizar(&crudo);
        let claves = Claves::desde_cabeceras(
            analizado.cabeceras.obtener("references"),
            analizado.cabeceras.obtener("message-id"),
        );
        let Some(objetivo) = hilo::de_mensaje(&self.cuenta, &claves) else {
            return Ok(json!({ "mensajes": [] }));
        };
        // Reconstruir el hilo sin `THREAD`: se miran las cabeceras de los candidatos y se agrupa
        // con la misma regla. Es lo que hace un motor local sin índice del servidor.
        let mut uids = self.buscar_uids("ALL")?;
        uids.sort_unstable();
        uids.truncate(CANDIDATOS_DE_HILO);
        let resumenes = self.cabeceras(&uids, &carpeta)?;
        let mut mensajes: Vec<Value> = resumenes
            .iter()
            .filter(|resumen| resumen.hilo.as_deref() == Some(objetivo.as_str()))
            .map(|resumen| {
                let id = Self::id_de(resumen.uid, &carpeta);
                resumen.a_mensaje(&self.cuenta, id).a_json()
            })
            .collect();
        mensajes.sort_by(|a, b| a["fecha"].as_str().cmp(&b["fecha"].as_str()));
        Ok(json!({ "mensajes": mensajes }))
    }

    fn adjunto(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Adjunto, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let indice = solicitud
            .get("indice")
            .and_then(Value::as_u64)
            .and_then(|indice| usize::try_from(indice).ok())
            .unwrap_or_default();
        let (uid, carpeta) = Self::partir_id(id)?;
        self.seleccionar(&carpeta)?;
        let crudo = self.crudo(uid)?;
        let analizado = mime::analizar(&crudo);
        let (posicion, adjunto) = adjuntos_numerados(&analizado)
            .into_iter()
            .find(|(indice_parte, _)| *indice_parte == indice)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el adjunto {indice} del mensaje {id}"),
            })?;
        let contenido = analizado
            .partes
            .get(posicion)
            .map(|parte| parte.contenido.clone())
            .unwrap_or_default();
        if contenido.len() > LIMITES.adjunto_bytes {
            return Err(MotorError::Limite {
                motivo: format!(
                    "el adjunto mide {} bytes y el tope es {}",
                    contenido.len(),
                    LIMITES.adjunto_bytes
                ),
            });
        }
        Ok(json!({
            "nombre": adjunto.nombre,
            "tipo": adjunto.tipo.clone().unwrap_or_else(|| "application/octet-stream".to_owned()),
            "bytes": contenido.len(),
            "contenido": base64_codificar(&contenido),
        }))
    }

    fn borrador(
        &self,
        _solicitud: &Value,
        _aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        Err(MotorError::SinPermiso {
            operacion: Operacion::Borrador,
        })
    }

    fn enviar(
        &self,
        _solicitud: &Value,
        _aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        Err(MotorError::SinPermiso {
            operacion: Operacion::Enviar,
        })
    }

    fn lectura_disponible(&self) -> bool {
        true
    }
}

/// Los adjuntos de un mensaje, con el índice de su parte para poder pedirlos después.
fn adjuntos_numerados(analizado: &mime::Analizado) -> Vec<(usize, Adjunto)> {
    analizado
        .partes
        .iter()
        .enumerate()
        .filter(|(_, parte)| !parte.es_texto())
        .map(|(indice, parte)| {
            (
                indice,
                Adjunto {
                    nombre: parte.nombre_o("adjunto"),
                    tipo: Some(parte.tipo.clone()),
                    bytes: parte.contenido.len(),
                    incrustado: parte.incrustado(),
                    indice,
                },
            )
        })
        .collect()
}

/// Escapa un nombre de carpeta como `astring` de IMAP.
#[must_use]
pub fn comillas(valor: &str) -> String {
    busqueda::comillas(valor)
}

fn codificar_carpeta(carpeta: &str) -> String {
    base64_codificar(carpeta.as_bytes())
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_owned()
}

fn decodificar_carpeta(codificada: &str) -> Result<String, MotorError> {
    let normal = codificada.replace('-', "+").replace('_', "/");
    base64_decodificar(&normal)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|_| MotorError::NoExiste {
            que: format!("la carpeta del identificador {codificada}"),
        })
}

/// Los literales `{n}` de una respuesta, en orden.
#[must_use]
pub fn literales(respuesta: &str) -> Vec<Vec<u8>> {
    let bytes = respuesta.as_bytes();
    let mut salida = Vec::new();
    let mut indice = 0;
    while indice < bytes.len() {
        if bytes[indice] == b'{'
            && let Some(cierre) = respuesta[indice..].find('}')
        {
            let dentro = &respuesta[indice + 1..indice + cierre];
            // Un literal de `usize::MAX` desbordaría la suma: se suma con comprobación y, si no
            // cabe, se descarta el literal en vez de leer lo que no toca.
            if let Some(longitud) = dentro.parse::<usize>().ok().filter(|_| {
                dentro
                    .trim()
                    .chars()
                    .all(|caracter| caracter.is_ascii_digit())
            }) {
                let inicio = indice + cierre + 1;
                // Después de `}` viene un salto de línea y luego los bytes declarados.
                let inicio =
                    if bytes.get(inicio) == Some(&b'\r') && bytes.get(inicio + 1) == Some(&b'\n') {
                        inicio + 2
                    } else if bytes.get(inicio) == Some(&b'\n') {
                        inicio + 1
                    } else {
                        inicio
                    };
                let Some(fin) = inicio.checked_add(longitud).map(|fin| fin.min(bytes.len())) else {
                    indice += 1;
                    continue;
                };
                salida.push(bytes[inicio..fin].to_vec());
                indice = fin;
                continue;
            }
        }
        indice += 1;
    }
    salida
}

/// Las líneas `* SEARCH n n n` de una respuesta.
#[must_use]
pub fn parsear_search(respuesta: &str) -> Vec<u32> {
    let mut uids = Vec::new();
    for linea in respuesta.lines() {
        let linea = linea.trim();
        let Some(resto) = linea.strip_prefix("* SEARCH") else {
            continue;
        };
        for trozo in resto.split_whitespace() {
            if let Ok(uid) = trozo.parse::<u32>() {
                uids.push(uid);
            }
        }
    }
    uids
}

/// Las líneas `* LIST (flags) "/" "nombre"`.
#[must_use]
pub fn parsear_list(respuesta: &str) -> Vec<Carpeta> {
    let mut carpetas = Vec::new();
    for linea in respuesta.lines() {
        let linea = linea.trim();
        let Some(resto) = linea.strip_prefix("* LIST") else {
            continue;
        };
        let Some(abre) = resto.find('(') else {
            continue;
        };
        let Some(cierra) = resto[abre..].find(')').map(|fin| fin + abre) else {
            continue;
        };
        let banderas = &resto[abre + 1..cierra];
        let tras = resto[cierra + 1..].trim();
        // Después de las banderas va el delimitador y el nombre, entre comillas o no.
        // El último entrecomillado es el nombre; el primero es el delimitador (`"/"`).
        let nombre = match (
            tras.rfind('"'),
            tras.rfind('"').and_then(|fin| tras[..fin].rfind('"')),
        ) {
            (Some(fin), Some(inicio)) if fin > inicio => Some(tras[inicio + 1..fin].to_owned()),
            _ => tras.split_whitespace().last().map(str::to_owned),
        };
        let Some(nombre) = nombre else {
            continue;
        };
        let alias = banderas
            .split_whitespace()
            .find_map(Carpeta::alias_de_uso)
            .or_else(|| Carpeta::alias_de_nombre(&nombre));
        carpetas.push(Carpeta {
            alias: alias.map(str::to_owned),
            nombre,
            mensajes_sin_leer: None,
        });
    }
    carpetas
}

/// Un registro de `FETCH` con cabeceras.
#[derive(Debug, Clone)]
pub struct RegistroCabeceras {
    /// El `UID` del mensaje.
    pub uid: u32,
    /// Si lleva la bandera `\Seen`.
    pub leido: bool,
    /// El bloque de cabeceras tal cual llegó.
    pub cabeceras: String,
}

/// Las cabeceras de una respuesta `FETCH`, con su `UID` y sus banderas.
#[must_use]
pub fn parsear_fetch_cabeceras(respuesta: &str) -> Vec<RegistroCabeceras> {
    let mut registros = Vec::new();
    let literales = literales(respuesta);
    let mut pendiente: Option<RegistroCabeceras> = None;
    for linea in respuesta.lines() {
        let linea = linea.trim_start();
        let Some(resto) = linea.strip_prefix("* ") else {
            continue;
        };
        if let Some(anterior) = pendiente.take() {
            registros.push(anterior);
        }
        let uid = resto
            .split_whitespace()
            .map(|trozo| trozo.trim_start_matches('('))
            .skip_while(|trozo| *trozo != "UID")
            .nth(1)
            .and_then(|uid| uid.parse().ok())
            .unwrap_or(0);
        let leido = resto.contains("\\Seen");
        pendiente = Some(RegistroCabeceras {
            uid,
            leido,
            cabeceras: String::new(),
        });
    }
    if let Some(anterior) = pendiente.take() {
        registros.push(anterior);
    }
    for (registro, literal) in registros.iter_mut().zip(literales) {
        registro.cabeceras = String::from_utf8_lossy(&literal).into_owned();
    }
    registros
}

/// `Nombre <a@b>, otro@c` a direcciones.
#[must_use]
pub fn parsear_direcciones(valor: &str) -> Vec<Direccion> {
    let mut salida = Vec::new();
    let mut actual = String::new();
    let mut entre_comillas = false;
    let mut profundidad = 0usize;
    for caracter in valor.chars().chain(std::iter::once(',')) {
        match caracter {
            '"' => {
                entre_comillas = !entre_comillas;
                actual.push(caracter);
            }
            '<' if !entre_comillas => {
                profundidad += 1;
                actual.push(caracter);
            }
            '>' if !entre_comillas => {
                profundidad = profundidad.saturating_sub(1);
                actual.push(caracter);
            }
            ',' if !entre_comillas && profundidad == 0 => {
                if let Some(direccion) = una_direccion(&actual) {
                    salida.push(direccion);
                }
                actual.clear();
            }
            otro => actual.push(otro),
        }
    }
    salida
}

fn una_direccion(trozo: &str) -> Option<Direccion> {
    let limpio = trozo.trim();
    if limpio.is_empty() {
        return None;
    }
    if let (Some(abre), Some(cierra)) = (limpio.find('<'), limpio.rfind('>')) {
        let direccion = limpio[abre + 1..cierra].trim();
        if direccion.is_empty() {
            return None;
        }
        let nombre = decodificar_palabras(limpio[..abre].trim().trim_matches('"'))
            .trim()
            .to_owned();
        let direccion = Direccion::nueva(direccion);
        return Some(if nombre.is_empty() {
            direccion
        } else {
            direccion.con_nombre(nombre)
        });
    }
    let direccion = limpio.trim_matches('"').trim();
    if !direccion.contains('@') {
        return None;
    }
    Some(Direccion::nueva(direccion))
}

impl<C: CanalImap> std::fmt::Debug for Imap<C> {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Imap")
            .field("cuenta", &self.cuenta)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn un_literal_imposible_no_desborda_ni_lee_de_mas() {
        // `usize::MAX` desbordaba la suma; y un `{n}` con signo no es un literal.
        let respuesta = "{18446744073709551615}\r\nAB\r\n{-1}\r\nCD\r\n";
        for literal in literales(respuesta) {
            assert!(literal.len() <= respuesta.len());
        }
        assert_eq!(literales("{4}\r\nABCD"), vec![b"ABCD".to_vec()]);
    }

    #[test]
    fn un_search_se_lee_como_una_lista_de_uids() {
        assert_eq!(
            parsear_search("* SEARCH 3 5 8\r\na1 OK UID SEARCH done\r\n"),
            vec![3, 5, 8]
        );
        assert_eq!(parsear_search("* SEARCH\r\na1 OK\r\n"), Vec::<u32>::new());
    }

    #[test]
    fn el_list_trae_alias_por_uso_especial_y_por_nombre() {
        let respuesta = concat!(
            "* LIST (\\HasNoChildren \\Inbox) \"/\" \"INBOX\"\r\n",
            "* LIST (\\HasNoChildren \\Sent) \"/\" \"Enviados\"\r\n",
            "* LIST (\\HasNoChildren) \"/\" \"Notas/2026\"\r\n",
            "* LIST (\\HasNoChildren \\Junk) \"/\" \"Correo no deseado\"\r\n",
            "a1 OK LIST done\r\n"
        );
        let carpetas = parsear_list(respuesta);
        assert_eq!(carpetas.len(), 4);
        assert_eq!(carpetas[0].alias.as_deref(), Some("entrada"));
        assert_eq!(carpetas[1].alias.as_deref(), Some("enviados"));
        assert_eq!(carpetas[2].alias, None);
        assert_eq!(carpetas[2].nombre, "Notas/2026");
        assert_eq!(carpetas[3].alias.as_deref(), Some("spam"));
    }

    #[test]
    fn un_fetch_con_literal_se_lee_por_sus_bytes() {
        let cabeceras = "From: a@usc.test\r\nSubject: hola\r\n";
        let respuesta = format!(
            "* 1 FETCH (UID 7 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n{cabeceras})\r\na2 OK FETCH done\r\n",
            cabeceras.len()
        );
        let registros = parsear_fetch_cabeceras(&respuesta);
        assert_eq!(registros.len(), 1);
        assert_eq!(registros[0].uid, 7);
        assert!(registros[0].leido);
        assert!(registros[0].cabeceras.contains("Subject: hola"));
    }

    #[test]
    fn las_direcciones_se_separan_sin_romper_los_nombres() {
        let direcciones =
            parsear_direcciones("\"Pérez, Ana\" <ana@usc.test>, avisos@usc.test, sin arroba");
        assert_eq!(direcciones.len(), 2);
        assert_eq!(direcciones[0].nombre.as_deref(), Some("Pérez, Ana"));
        assert_eq!(direcciones[0].direccion, "ana@usc.test");
        assert_eq!(direcciones[1].direccion, "avisos@usc.test");
    }

    #[test]
    fn el_identificador_de_un_mensaje_lleva_su_carpeta_dentro() {
        let id = Imap::<crate::sintetico::CanalNulo>::id_de(12, "Notas/2026");
        assert!(id.starts_with("i:12:"));
        let (uid, carpeta) =
            Imap::<crate::sintetico::CanalNulo>::partir_id(&id).expect("se puede partir");
        assert_eq!(uid, 12);
        assert_eq!(carpeta, "Notas/2026");
        assert!(Imap::<crate::sintetico::CanalNulo>::partir_id("otra-cosa").is_err());
    }
}
