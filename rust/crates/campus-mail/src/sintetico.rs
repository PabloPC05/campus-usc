//! Lo sintético: un buzón en memoria, una conexión de guion y el juego de fixtures de `#39`.
//!
//! Aquí es donde el crate se puede probar sin un proveedor, sin una cuenta y sin permiso. Hay tres
//! piezas y cada una sirve para una cosa distinta:
//!
//! - [`Buzon`] — un buzón en memoria que **se comporta** como un motor: pagina, agrupa hilos,
//!   distingue la firma del adjunto y sanea el cuerpo. Sirve para probar el motor entero.
//! - [`ConexionGuionizada`] — una conexión HTTP con respuestas preparadas que además guarda los
//!   pedidos recibidos. Sirve para comprobar **qué se pidió** al adaptador de Graph, no solo qué
//!   contestó.
//! - [`Guion`] — el juego de fixtures de `#39` (`docs/correo/fixtures/correo_sintetico.json`)
//!   reproducido por el trait del motor. Si el contrato cambia, esta reproducción deja de pasar.
//!
//! **Nada de esto es compatibilidad con un buzón real.** Es un laboratorio: el buzón sintético
//! responde lo que se le escribe y las direcciones son del dominio reservado `.test`.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::codificacion::base64_codificar;
use crate::contrato::{CodigoError, LIMITES, Operacion, validar_solicitud};
use crate::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp};
use crate::mensaje::{Adjunto, Carpeta, Direccion, Mensaje};
use crate::motor::{
    ACCION_ENVIAR, ACCION_GUARDAR_BORRADOR, AprobacionHumana, MotorCorreo, MotorError,
};
use crate::saneado;

/// Una conexión que no conecta: el piloto no tiene red y esto lo deja escrito en el tipo.
#[derive(Debug, Clone, Copy, Default)]
pub struct ConexionNula;

impl ConexionHttp for ConexionNula {
    fn enviar(&self, _pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        Err(HttpError::Transporte(
            "este motor no tiene red: no hay conexión HTTP en el piloto".to_owned(),
        ))
    }
}

/// Un canal IMAP que no conecta: el piloto no habla IMAP y esto lo deja escrito en el tipo.
#[derive(Debug, Clone, Copy, Default)]
pub struct CanalNulo;

impl crate::imap::CanalImap for CanalNulo {
    fn mandar(&self, _orden: &str) -> Result<String, crate::imap::ImapError> {
        Err(crate::imap::ImapError::Canal(
            "este motor no tiene red: no hay canal IMAP en el piloto".to_owned(),
        ))
    }
}

/// Un canal IMAP de guion: cada orden se busca por prefijo en la lista y se contesta con su
/// respuesta, que es texto de IMAP de verdad (con sus literales). Guarda lo que le pidieron.
#[derive(Debug, Default)]
pub struct CanalGuionizado {
    respuestas: Vec<(String, String)>,
    ordenes: Mutex<Vec<String>>,
}

impl CanalGuionizado {
    /// Un canal con esas respuestas, emparejadas por el prefijo de la orden.
    #[must_use]
    pub fn nueva(respuestas: Vec<(String, String)>) -> Self {
        Self {
            respuestas,
            ordenes: Mutex::new(Vec::new()),
        }
    }

    /// Las órdenes que recibió, en orden.
    #[must_use]
    pub fn ordenes(&self) -> Vec<String> {
        self.ordenes
            .lock()
            .map(|ordenes| ordenes.clone())
            .unwrap_or_default()
    }
}

impl crate::imap::CanalImap for CanalGuionizado {
    fn mandar(&self, orden: &str) -> Result<String, crate::imap::ImapError> {
        if let Ok(mut ordenes) = self.ordenes.lock() {
            ordenes.push(orden.to_owned());
        }
        self.respuestas
            .iter()
            .find(|(prefijo, _)| orden.starts_with(prefijo.as_str()))
            .map(|(_, respuesta)| respuesta.clone())
            .ok_or_else(|| {
                crate::imap::ImapError::Canal(format!("el guion no tiene respuesta para «{orden}»"))
            })
    }
}

/// Una conexión con respuestas preparadas, que además recuerda lo que le pidieron.
#[derive(Debug, Default)]
pub struct ConexionGuionizada {
    respuestas: Vec<(String, RespuestaHttp)>,
    pedidos: Mutex<Vec<PedidoHttp>>,
}

impl ConexionGuionizada {
    /// Una conexión que contesta con la primera respuesta cuya URL empiece por ese prefijo.
    #[must_use]
    pub fn nueva(respuestas: Vec<(String, RespuestaHttp)>) -> Self {
        Self {
            respuestas,
            pedidos: Mutex::new(Vec::new()),
        }
    }

    /// Los pedidos que recibió, en orden.
    #[must_use]
    pub fn pedidos(&self) -> Vec<PedidoHttp> {
        self.pedidos
            .lock()
            .map(|pedidos| pedidos.clone())
            .unwrap_or_default()
    }
}

impl ConexionHttp for ConexionGuionizada {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
        if let Ok(mut pedidos) = self.pedidos.lock() {
            pedidos.push(pedido.clone());
        }
        self.respuestas
            .iter()
            .find(|(prefijo, _)| pedido.url.starts_with(prefijo))
            .map(|(_, respuesta)| respuesta.clone())
            .ok_or_else(|| {
                HttpError::Transporte(format!("el guion no tiene respuesta para {}", pedido.url))
            })
    }
}

/// Un mensaje dentro del buzón sintético, con su cuerpo y sus adjuntos de verdad.
#[derive(Debug, Clone)]
struct Guardado {
    mensaje: Mensaje,
    texto: String,
    html: Option<String>,
    contenidos: Vec<Vec<u8>>,
}

/// Un buzón en memoria con el comportamiento del motor.
#[derive(Debug)]
pub struct Buzon {
    cuenta: String,
    mensajes: Vec<Guardado>,
}

impl Buzon {
    /// Un buzón vacío para esa cuenta.
    #[must_use]
    pub fn nuevo(cuenta: impl Into<String>) -> Self {
        Self {
            cuenta: cuenta.into(),
            mensajes: Vec::new(),
        }
    }

    /// Añade un mensaje. El `id` lo pone quien construye: en un buzón sintético es un dato.
    pub fn anadir(&mut self, mensaje: Mensaje, texto: impl Into<String>, html: Option<String>) {
        let contenidos = Vec::new();
        self.mensajes.push(Guardado {
            mensaje,
            texto: texto.into(),
            html,
            contenidos,
        });
    }

    /// Añade un adjunto a un mensaje ya puesto.
    ///
    /// # Errors
    ///
    /// [`MotorError::NoExiste`] si el `id` no está en el buzón.
    pub fn anadir_adjunto(
        &mut self,
        id: &str,
        adjunto: Adjunto,
        contenido: Vec<u8>,
    ) -> Result<(), MotorError> {
        let guardado = self
            .mensajes
            .iter_mut()
            .find(|guardado| guardado.mensaje.id == id)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el mensaje {id}"),
            })?;
        guardado.mensaje.adjuntos.push(adjunto);
        guardado.contenidos.push(contenido);
        Ok(())
    }

    /// Cuántos mensajes tiene.
    #[must_use]
    pub fn cuantos(&self) -> usize {
        self.mensajes.len()
    }

    fn buscar_en(&self, solicitud: &Value) -> Result<Value, MotorError> {
        let consulta = crate::busqueda::desde_solicitud(solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let limite = solicitud
            .get("limite")
            .and_then(Value::as_u64)
            .and_then(|limite| usize::try_from(limite).ok())
            .filter(|limite| *limite > 0)
            .unwrap_or(LIMITES.mensajes_por_pagina);
        let desde = solicitud
            .get("pagina")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let inicio: usize = match desde.strip_prefix("p:") {
            Some(numero) => numero.parse().unwrap_or(0),
            None if desde.is_empty() => 0,
            None => {
                return Err(MotorError::NoExiste {
                    que: format!("la página {desde}"),
                });
            }
        };
        let mut candidatos: Vec<&Guardado> = self
            .mensajes
            .iter()
            .filter(|guardado| {
                consulta
                    .carpeta
                    .as_deref()
                    .is_none_or(|carpeta| guardado.mensaje.carpeta.as_deref() == Some(carpeta))
            })
            .filter(|guardado| {
                consulta.solo_sin_leer && !guardado.mensaje.leido
                    || consulta.solo_leidos && guardado.mensaje.leido
                    || !consulta.solo_sin_leer && !consulta.solo_leidos
            })
            .filter(|guardado| {
                !consulta.con_adjuntos || !guardado.mensaje.adjuntos_de_verdad().is_empty()
            })
            .filter(|guardado| {
                consulta
                    .texto
                    .iter()
                    .all(|termino| contiene(&guardado.mensaje, &guardado.texto, termino))
            })
            .filter(|guardado| {
                consulta.de.iter().all(|buscado| {
                    guardado
                        .mensaje
                        .de
                        .iter()
                        .any(|direccion| direccion.direccion.contains(buscado.as_str()))
                })
            })
            .filter(|guardado| {
                consulta.para.iter().all(|buscado| {
                    guardado
                        .mensaje
                        .para
                        .iter()
                        .any(|direccion| direccion.direccion.contains(buscado.as_str()))
                })
            })
            .filter(|guardado| {
                consulta.asunto.iter().all(|buscado| {
                    guardado.mensaje.asunto.as_deref().is_some_and(|asunto| {
                        asunto.to_lowercase().contains(&buscado.to_lowercase())
                    })
                })
            })
            .filter(|guardado| {
                consulta
                    .desde
                    .as_deref()
                    .is_none_or(|desde| guardado.mensaje.fecha.as_str() >= desde)
            })
            .filter(|guardado| {
                consulta
                    .hasta
                    .as_deref()
                    .is_none_or(|hasta| guardado.mensaje.fecha.as_str() < hasta)
            })
            .collect();
        candidatos.sort_by(|a, b| b.mensaje.fecha.cmp(&a.mensaje.fecha));
        let total = candidatos.len();
        let pagina: Vec<Value> = candidatos
            .into_iter()
            .skip(inicio)
            .take(limite)
            .map(|guardado| guardado.mensaje.a_json())
            .collect();
        let siguiente = inicio + pagina.len();
        Ok(json!({
            "mensajes": pagina,
            "siguiente_pagina": if siguiente < total { Some(format!("p:{siguiente}")) } else { None },
        }))
    }

    fn guardado(&self, id: &str) -> Result<&Guardado, MotorError> {
        self.mensajes
            .iter()
            .find(|guardado| guardado.mensaje.id == id)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el mensaje {id}"),
            })
    }
}

fn contiene(mensaje: &Mensaje, texto: &str, termino: &str) -> bool {
    let buscado = termino.to_lowercase();
    texto.to_lowercase().contains(&buscado)
        || mensaje
            .asunto
            .as_deref()
            .is_some_and(|asunto| asunto.to_lowercase().contains(&buscado))
}

impl MotorCorreo for Buzon {
    fn carpetas(&self, cuenta: &str) -> Result<Value, MotorError> {
        if !cuenta.is_empty() && cuenta != self.cuenta {
            return Err(MotorError::SinPermiso {
                operacion: Operacion::Carpetas,
            });
        }
        let mut por_carpeta: BTreeMap<&str, u64> = BTreeMap::new();
        for guardado in &self.mensajes {
            if let Some(carpeta) = guardado.mensaje.carpeta.as_deref() {
                let sin_leer = por_carpeta.entry(carpeta).or_insert(0);
                if !guardado.mensaje.leido {
                    *sin_leer += 1;
                }
            }
        }
        let mut carpetas: Vec<Value> = Vec::new();
        for (indice, nombre) in [
            "entrada",
            "enviados",
            "borradores",
            "archivo",
            "spam",
            "papelera",
        ]
        .iter()
        .enumerate()
        {
            let visible = match *nombre {
                "entrada" => "INBOX",
                "enviados" => "Enviados",
                "borradores" => "Borradores",
                "archivo" => "Archivo",
                "spam" => "Correo no deseado",
                _ => "Papelera",
            };
            let _ = indice;
            carpetas.push(
                Carpeta {
                    alias: Some((*nombre).to_owned()),
                    nombre: visible.to_owned(),
                    mensajes_sin_leer: Some(por_carpeta.get(*nombre).copied().unwrap_or(0)),
                }
                .a_json(),
            );
        }
        Ok(json!({ "carpetas": carpetas }))
    }

    fn buscar(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Buscar, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        self.buscar_en(solicitud)
    }

    fn leer(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Leer, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let maximo = solicitud
            .get("maximo_caracteres")
            .and_then(Value::as_u64)
            .and_then(|maximo| usize::try_from(maximo).ok());
        let guardado = self.guardado(id)?;
        let cuerpo = saneado::cuerpo(Some(&guardado.texto), guardado.html.as_deref(), maximo);
        let mut respuesta = guardado.mensaje.a_json();
        let Some(mapa) = respuesta.as_object_mut() else {
            return Err(MotorError::Contrato(
                "el mensaje no es un objeto".to_owned(),
            ));
        };
        mapa.remove("extracto");
        mapa.insert("texto".to_owned(), Value::String(cuerpo.texto));
        if let Some(html) = cuerpo.html {
            mapa.insert("html".to_owned(), Value::String(html));
        }
        mapa.insert("content_is_untrusted".to_owned(), Value::Bool(true));
        Ok(respuesta)
    }

    fn hilo(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Hilo, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let guardado = self.guardado(id)?;
        let Some(hilo) = guardado.mensaje.hilo.as_deref() else {
            return Ok(json!({ "mensajes": [guardado.mensaje.a_json()] }));
        };
        let mut mensajes: Vec<Value> = self
            .mensajes
            .iter()
            .filter(|candidato| candidato.mensaje.hilo.as_deref() == Some(hilo))
            .map(|candidato| candidato.mensaje.a_json())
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
        let guardado = self.guardado(id)?;
        let adjunto = guardado.adjunto_de_verdad(indice)?;
        let contenido = guardado.contenidos.get(indice).cloned().unwrap_or_default();
        Ok(json!({
            "nombre": adjunto.nombre,
            "tipo": adjunto.tipo.clone().unwrap_or_else(|| "application/octet-stream".to_owned()),
            "bytes": contenido.len(),
            "contenido": base64_codificar(&contenido),
        }))
    }

    fn borrador(
        &self,
        solicitud: &Value,
        aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Borrador, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        aprobacion.consumir(ACCION_GUARDAR_BORRADOR)?;
        // Simulado: no se guarda en ningún sitio, y la respuesta lo dice con el nombre del caso.
        Ok(json!({
            "borrador": "sintetico.d.1",
            "guardado_sin_enviar": true,
        }))
    }

    fn enviar(
        &self,
        solicitud: &Value,
        aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Enviar, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        aprobacion.consumir(ACCION_ENVIAR)?;
        Ok(json!({
            "mensaje": "sintetico.s.1",
            "enviado": true,
        }))
    }

    fn lectura_disponible(&self) -> bool {
        true
    }

    fn escritura_disponible(&self) -> bool {
        false
    }
}

impl Guardado {
    fn adjunto_de_verdad(&self, indice: usize) -> Result<&Adjunto, MotorError> {
        let adjunto = self
            .mensaje
            .adjuntos
            .iter()
            .find(|adjunto| adjunto.indice == indice)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el adjunto {indice}"),
            })?;
        if adjunto.incrustado {
            return Err(MotorError::NoExiste {
                que: format!("el adjunto {indice}: es una imagen de la firma, no un adjunto"),
            });
        }
        Ok(adjunto)
    }
}

/// El juego de fixtures de `#39`, reproducido por el trait del motor.
///
/// Carga el JSON de `rust/fixtures/correo/correo_sintetico.json` y responde **lo que el caso dice**.
/// No piensa: si una solicitud no está en el juego, devuelve [`MotorError::NoExiste`]. Es lo que se
/// usa para comprobar que las fixtures, el contrato y el motor hablan de lo mismo.
#[derive(Debug, Clone, Default)]
pub struct Guion {
    casos: BTreeMap<(String, String), Value>,
}

impl Guion {
    /// Carga el juego desde su JSON.
    ///
    /// # Errors
    ///
    /// Un texto con el motivo si el documento no tiene la forma del juego de fixtures.
    pub fn desde_json(juego: &Value) -> Result<Self, String> {
        if juego.get("formato").and_then(Value::as_str) != Some("correo-usc/contrato-motor") {
            return Err("el juego no declara el formato correo-usc/contrato-motor".to_owned());
        }
        let casos = juego
            .get("casos")
            .and_then(Value::as_array)
            .ok_or_else(|| "el juego no trae casos".to_owned())?;
        let mut indice = BTreeMap::new();
        for caso in casos {
            let operacion = caso
                .get("operacion")
                .and_then(Value::as_str)
                .ok_or_else(|| "un caso sin operación".to_owned())?;
            let solicitud = caso
                .get("solicitud")
                .ok_or_else(|| "un caso sin solicitud".to_owned())?;
            let respuesta = caso
                .get("respuesta")
                .ok_or_else(|| "un caso sin respuesta".to_owned())?;
            indice.insert(
                (operacion.to_owned(), canonical(solicitud)),
                respuesta.clone(),
            );
        }
        Ok(Self { casos: indice })
    }

    /// Cuántos casos tiene el guion.
    #[must_use]
    pub fn casos(&self) -> usize {
        self.casos.len()
    }

    /// La respuesta de ese caso, si está.
    #[must_use]
    pub fn respuesta(&self, operacion: Operacion, solicitud: &Value) -> Option<&Value> {
        self.casos
            .get(&(operacion.nombre().to_owned(), canonical(solicitud)))
    }

    fn responder(&self, operacion: Operacion, solicitud: &Value) -> Result<Value, MotorError> {
        let respuesta =
            self.respuesta(operacion, solicitud)
                .ok_or_else(|| MotorError::NoExiste {
                    que: format!("el caso {} {solicitud}", operacion.nombre()),
                })?;
        // Un caso de error del juego se convierte en el error del motor, no en un dato.
        if let Some(codigo) = respuesta.get("error").and_then(Value::as_str) {
            return match CodigoError::desde_nombre(codigo) {
                Some(CodigoError::Throttled) => Err(MotorError::Throttled {
                    segundos: respuesta
                        .get("retry_after")
                        .and_then(Value::as_u64)
                        .unwrap_or(30),
                }),
                Some(CodigoError::SinPermiso) => Err(MotorError::SinPermiso { operacion }),
                Some(CodigoError::NoExiste) => Err(MotorError::NoExiste {
                    que: "lo que pide el caso".to_owned(),
                }),
                Some(CodigoError::Limite) => Err(MotorError::Limite {
                    motivo: "el caso dice que el motor no puede con más".to_owned(),
                }),
                Some(_) | None => Err(MotorError::Contrato(format!(
                    "código de error del juego sin traducción: {codigo}"
                ))),
            };
        }
        Ok(respuesta.clone())
    }
}

impl MotorCorreo for Guion {
    fn carpetas(&self, _cuenta: &str) -> Result<Value, MotorError> {
        self.responder(Operacion::Carpetas, &json!({ "cuenta": "alumno@usc.test" }))
    }

    fn buscar(&self, solicitud: &Value) -> Result<Value, MotorError> {
        self.responder(Operacion::Buscar, solicitud)
    }

    fn leer(&self, solicitud: &Value) -> Result<Value, MotorError> {
        self.responder(Operacion::Leer, solicitud)
    }

    fn hilo(&self, solicitud: &Value) -> Result<Value, MotorError> {
        self.responder(Operacion::Hilo, solicitud)
    }

    fn adjunto(&self, solicitud: &Value) -> Result<Value, MotorError> {
        self.responder(Operacion::Adjunto, solicitud)
    }

    fn borrador(
        &self,
        solicitud: &Value,
        aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        aprobacion.consumir(ACCION_GUARDAR_BORRADOR)?;
        self.responder(Operacion::Borrador, solicitud)
    }

    fn enviar(
        &self,
        solicitud: &Value,
        aprobacion: &AprobacionHumana,
    ) -> Result<Value, MotorError> {
        aprobacion.consumir(ACCION_ENVIAR)?;
        self.responder(Operacion::Enviar, solicitud)
    }

    fn lectura_disponible(&self) -> bool {
        true
    }
}

/// Una forma canónica del JSON: las claves ordenadas y sin espacios de más.
fn canonical(valor: &Value) -> String {
    serde_json::to_string(valor).unwrap_or_default()
}

/// Una dirección inventada del dominio reservado, para no escribirla a mano en cada prueba.
#[must_use]
pub fn direccion_sintetica(nombre: &str, local: &str) -> Direccion {
    Direccion::nueva(format!("{local}@usc.test")).con_nombre(nombre)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn mensaje(id: &str, asunto: &str, fecha: &str, hilo: &str) -> Mensaje {
        Mensaje {
            id: id.to_owned(),
            cuenta: "alumno@usc.test".to_owned(),
            carpeta: Some("entrada".to_owned()),
            asunto: Some(asunto.to_owned()),
            de: vec![direccion_sintetica("Coordinación", "coordinacion")],
            para: vec![Direccion::nueva("alumno@usc.test")],
            fecha: fecha.to_owned(),
            extracto: None,
            leido: false,
            adjuntos: Vec::new(),
            hilo: Some(hilo.to_owned()),
        }
    }

    #[test]
    fn el_buzon_pagina_y_no_repite_la_ultima_pagina() {
        let mut buzon = Buzon::nuevo("alumno@usc.test");
        for indice in 0..3 {
            buzon.anadir(
                mensaje(
                    &format!("usc.test.g.{indice}"),
                    &format!("acta {indice}"),
                    &format!("2026-02-0{}T09:00:00+01:00", indice + 1),
                    "usc.test:9a1b",
                ),
                "cuerpo del acta",
                None,
            );
        }
        let primera = buzon
            .buscar(&json!({"cuenta": "alumno@usc.test", "texto": "acta", "limite": 2}))
            .expect("la primera página");
        assert_eq!(primera["mensajes"].as_array().expect("lista").len(), 2);
        assert_eq!(primera["siguiente_pagina"], json!("p:2"));
        let segunda = buzon
            .buscar(&json!({
                "cuenta": "alumno@usc.test",
                "texto": "acta",
                "limite": 2,
                "pagina": "p:2",
            }))
            .expect("la segunda página");
        assert_eq!(segunda["mensajes"].as_array().expect("lista").len(), 1);
        assert_eq!(segunda["siguiente_pagina"], Value::Null);
    }

    #[test]
    fn el_hilo_agrupa_por_su_identificador_y_ordena_por_fecha() {
        let mut buzon = Buzon::nuevo("alumno@usc.test");
        buzon.anadir(
            mensaje(
                "usc.test.g.2",
                "respuesta",
                "2026-02-03T09:00:00+01:00",
                "usc.test:aa",
            ),
            "segundo",
            None,
        );
        buzon.anadir(
            mensaje(
                "usc.test.g.1",
                "original",
                "2026-02-02T09:00:00+01:00",
                "usc.test:aa",
            ),
            "primero",
            None,
        );
        buzon.anadir(
            mensaje(
                "usc.test.g.3",
                "otro",
                "2026-02-04T09:00:00+01:00",
                "usc.test:bb",
            ),
            "otro",
            None,
        );
        let hilo = buzon.hilo(&json!({"id": "usc.test.g.2"})).expect("el hilo");
        let mensajes = hilo["mensajes"].as_array().expect("lista");
        assert_eq!(mensajes.len(), 2);
        assert_eq!(mensajes[0]["id"], json!("usc.test.g.1"));
    }

    #[test]
    fn la_imagen_de_la_firma_no_se_descarga_como_adjunto() {
        let mut buzon = Buzon::nuevo("alumno@usc.test");
        buzon.anadir(
            mensaje(
                "usc.test.g.1",
                "acta",
                "2026-02-03T09:00:00+01:00",
                "usc.test:aa",
            ),
            "cuerpo",
            None,
        );
        buzon
            .anadir_adjunto(
                "usc.test.g.1",
                Adjunto {
                    nombre: "acta.pdf".to_owned(),
                    tipo: Some("application/pdf".to_owned()),
                    bytes: 19,
                    incrustado: false,
                    indice: 0,
                },
                b"%PDF-1.4 esintetico".to_vec(),
            )
            .expect("adjunto");
        buzon
            .anadir_adjunto(
                "usc.test.g.1",
                Adjunto {
                    nombre: "firma.png".to_owned(),
                    tipo: Some("image/png".to_owned()),
                    bytes: 4,
                    incrustado: true,
                    indice: 1,
                },
                b"PNG!".to_vec(),
            )
            .expect("firma");
        let adjunto = buzon
            .adjunto(&json!({"id": "usc.test.g.1", "indice": 0}))
            .expect("el adjunto de verdad");
        assert_eq!(adjunto["bytes"], json!(19));
        assert_eq!(adjunto["contenido"], json!("JVBERi0xLjQgZXNpbnRldGljbw=="));
        let firma = buzon.adjunto(&json!({"id": "usc.test.g.1", "indice": 1}));
        assert!(matches!(firma, Err(MotorError::NoExiste { .. })));
    }

    #[test]
    fn escribir_exige_aprobacion_y_no_se_gasta_dos_veces() {
        let buzon = Buzon::nuevo("alumno@usc.test");
        let solicitud = json!({"cuenta": "alumno@usc.test", "para": ["profesorado@usc.test"]});
        assert!(matches!(
            buzon.borrador(&solicitud, &AprobacionHumana::emitir(ACCION_ENVIAR)),
            Err(MotorError::SinAprobacion { .. })
        ));
        let aprobacion = AprobacionHumana::emitir(ACCION_GUARDAR_BORRADOR);
        let respuesta = buzon
            .borrador(&solicitud, &aprobacion)
            .expect("con aprobación");
        assert_eq!(respuesta["guardado_sin_enviar"], json!(true));
        assert!(matches!(
            buzon.borrador(&solicitud, &aprobacion),
            Err(MotorError::SinAprobacion { .. })
        ));
    }

    #[test]
    fn el_guion_reproduce_las_fixtures_de_39() {
        let ruta = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/correo/correo_sintetico.json");
        let texto = std::fs::read_to_string(&ruta).expect("las fixtures se leen");
        let juego: Value = serde_json::from_str(&texto).expect("las fixtures son JSON");
        let guion = Guion::desde_json(&juego).expect("el juego se carga");
        // Nueve solicitudes distintas: los dos casos de error comparten la misma, y una solicitud
        // repetida se queda con el último caso del juego. Está dicho en la documentación del tipo.
        assert_eq!(
            guion.casos(),
            9,
            "el juego tiene nueve solicitudes distintas"
        );
        let respuesta = guion
            .buscar(&json!({"cuenta": "alumno@usc.test", "carpeta": "entrada", "texto": "acta", "limite": 2}))
            .expect("el caso está en el juego");
        assert_eq!(respuesta["siguiente_pagina"], json!("pagina-2-inventada"));
    }

    #[test]
    fn la_conexion_nula_no_conecta_y_lo_dice() {
        let fallo = ConexionNula
            .enviar(&PedidoHttp::get("https://graph.test/me"))
            .expect_err("no hay red");
        assert!(fallo.to_string().contains("no tiene red"));
    }
}
