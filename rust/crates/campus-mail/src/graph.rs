//! El adaptador de Microsoft Graph: JSON de Graph dentro, contrato del motor fuera.
//!
//! Lo que hace este módulo es traducción, y toda la traducción está a la vista: qué se pide
//! (`$select`, `$expand`, `$filter`), cómo se pagina (`@odata.nextLink`, nunca un `$skip` calculado
//! a mano) y qué se hace con un `429`.
//!
//! Sobre el `429`, el texto anterior decía que se reintentaba una sola vez, y no era verdad: este
//! adaptador **no reintenta nada**. Lee `Retry-After` y devuelve [`MotorError::Throttled`] con los
//! segundos que el proveedor pide, o [`MotorError::Limite`] si pide más de lo que el contrato
//! permite esperar. Reintentar dentro del adaptador sería esconder una espera de hasta dos minutos
//! dentro de una llamada, y repetir una petición que puede haber tenido efecto es justo lo que no se
//! hace; quien decide esperar es quien llama.
//!
//! **No hay una ruta a un buzón real.** El adaptador habla por [`ConexionHttp`], y en este
//! repositorio lo único que hay al otro lado es un buzón sintético y un socket de bucle local en
//! las pruebas. Que estas pruebas pasen no dice que el tenant de una universidad tenga el permiso
//! `Mail.Read`: eso está documentado como **no demostrado** y el módulo no lo promete.
//!
//! El token entra en [`TokenAcceso`] y solo sale en la cabecera `Authorization`; ni un mensaje de
//! error lo repite.

use serde_json::Value;

use crate::busqueda::{self, Consulta};
use crate::contrato::{ContratoIncumplido, Operacion, validar_solicitud};
use crate::hilo::identificador;
use crate::http::{ConexionHttp, HttpError, PedidoHttp, RespuestaHttp, TokenAcceso};
use crate::mensaje::{Adjunto, Carpeta, Direccion, Lectura, Mensaje};
use crate::motor::{MotorCorreo, MotorError};
use crate::saneado;

/// Los campos que se piden de un mensaje, en una sola línea para que se lea qué se está pidiendo.
const CAMPOS_MENSAJE: &str =
    "id,subject,from,toRecipients,receivedDateTime,bodyPreview,isRead,conversationId,body";

/// Los campos de un adjunto.
const CAMPOS_ADJUNTO: &str = "id,name,contentType,size,isInline,contentBytes";

/// El adaptador, con su costura inyectada.
pub struct Grafo<C: ConexionHttp> {
    conexion: C,
    base: String,
    token: TokenAcceso,
    cuenta: String,
}

impl<C: ConexionHttp> Grafo<C> {
    /// Un adaptador contra esa base (`https://graph.microsoft.com/v1.0` en el servicio real, una
    /// URL de bucle local en las pruebas) para esa cuenta.
    #[must_use]
    pub fn nuevo(
        conexion: C,
        base: impl Into<String>,
        token: TokenAcceso,
        cuenta: impl Into<String>,
    ) -> Self {
        Self {
            conexion,
            base: base.into().trim_end_matches('/').to_owned(),
            token,
            cuenta: cuenta.into(),
        }
    }

    /// La cuenta con la que trabaja.
    #[must_use]
    pub fn cuenta(&self) -> &str {
        &self.cuenta
    }

    fn url(&self, ruta: &str) -> String {
        format!("{}/{}", self.base, ruta.trim_start_matches('/'))
    }

    /// Si un enlace de paginación se puede pedir sin llevarse el token a otro sitio.
    ///
    /// El `@odata.nextLink` lo escribe el servidor, y la petición sale con la cabecera
    /// `Authorization` ya puesta: se acepta una ruta relativa —que se resuelve contra esta base— y una
    /// URL absoluta solo si su origen es el mismo. `//otro.host` es una URL de otro origen escrita de
    /// forma abreviada y se rechaza igual.
    fn pagina_del_mismo_origen(&self, url: &str) -> bool {
        if let Some(autoridad) = Self::autoridad(url) {
            return Some(autoridad) == Self::autoridad(&self.base);
        }
        // Sin `://` no hay autoridad que comparar: o es una ruta, o es una URL mal escrita. Una ruta
        // que empieza por `//` es un origen, y una que trae `://` en medio es una URL sin host.
        !url.starts_with("//") && !url.contains("://")
    }

    /// La autoridad (`esquema://host[:puerto]`) de una URL, sin el resto.
    ///
    /// Sin dependencias y a propósito aburrido: se corta en el primer `/`, `?` o `#` que venga
    /// después del esquema. Una URL sin esquema, o con el host vacío, no tiene autoridad y no pasa.
    fn autoridad(url: &str) -> Option<&str> {
        let corte = url.find("://")? + 3;
        let resto = &url[corte..];
        let fin = resto.find(['/', '?', '#']).unwrap_or(resto.len());
        (fin > 0).then(|| &url[..corte + fin])
    }

    /// Manda un pedido y devuelve el JSON, con los estados traducidos a lo que el contrato entiende.
    fn pedir(&self, operacion: Operacion, pedido: PedidoHttp) -> Result<Value, MotorError> {
        let pedido = pedido.con_cabecera("Authorization", self.token.cabecera_autorizacion());
        let respuesta = self.conexion.enviar(&pedido).map_err(|fallo| match fallo {
            HttpError::Transporte(motivo) => MotorError::Limite { motivo },
            HttpError::Json(motivo) => MotorError::Contrato(motivo),
        })?;
        Self::interpretar(operacion, &respuesta)
    }

    fn interpretar(operacion: Operacion, respuesta: &RespuestaHttp) -> Result<Value, MotorError> {
        if respuesta.es_exito() {
            return respuesta.json().map_err(|fallo| match fallo {
                HttpError::Json(motivo) => MotorError::Contrato(motivo),
                HttpError::Transporte(motivo) => MotorError::Limite { motivo },
            });
        }
        match respuesta.estado {
            401 | 403 => Err(MotorError::SinPermiso { operacion }),
            404 => Err(MotorError::NoExiste {
                que: "lo que se pidió".to_owned(),
            }),
            429 | 503 => match respuesta.retry_after() {
                Some(segundos)
                    if segundos <= crate::contrato::LIMITES.espera_maxima_reintento_segundos =>
                {
                    Err(MotorError::Throttled { segundos })
                }
                Some(_) => Err(MotorError::Limite {
                    motivo: format!(
                        "el proveedor pide esperar más de {} s: se deja de reintentar",
                        crate::contrato::LIMITES.espera_maxima_reintento_segundos
                    ),
                }),
                // Un 429 sin `Retry-After` no dice cuánto: se devuelve la espera corta que el
                // contrato permite, y quien llama sabrá de dónde sale ese número.
                None => Err(MotorError::Throttled { segundos: 30 }),
            },
            estado => Err(MotorError::Proveedor { estado }),
        }
    }

    /// El nombre de carpeta que Graph entiende para un alias del contrato.
    ///
    /// «destacados» no es una carpeta en Graph: se filtra por la marca de destacado.
    fn carpeta_de(alias: &str) -> Option<&'static str> {
        match alias {
            "entrada" => Some("inbox"),
            "enviados" => Some("sentitems"),
            "borradores" => Some("drafts"),
            "archivo" => Some("archive"),
            "spam" => Some("junkemail"),
            "papelera" => Some("deleteditems"),
            _ => None,
        }
    }
}

/// Traduce una dirección de Graph: `{emailAddress: {name, address}}`.
fn direccion(valor: &Value) -> Option<Direccion> {
    let correo = valor.get("emailAddress")?.get("address")?.as_str()?;
    if correo.trim().is_empty() {
        return None;
    }
    let mut direccion = Direccion::nueva(correo);
    if let Some(nombre) = valor
        .get("emailAddress")
        .and_then(|correo| correo.get("name"))
        .and_then(Value::as_str)
        .filter(|nombre| !nombre.trim().is_empty())
    {
        direccion = direccion.con_nombre(nombre);
    }
    Some(direccion)
}

/// Las direcciones de un campo que Graph da como lista (`toRecipients`) o como objeto (`from`).
fn direcciones(valor: &Value, campo: &str) -> Vec<Direccion> {
    match valor.get(campo) {
        Some(Value::Array(lista)) => lista.iter().filter_map(direccion).collect(),
        Some(unico @ Value::Object(_)) => direccion(unico).into_iter().collect(),
        Some(Value::Null | _) | None => Vec::new(),
    }
}

fn adjunto_de_graph(valor: &Value, indice: usize) -> Adjunto {
    let tamano = valor.get("size").and_then(Value::as_u64).unwrap_or(0);
    Adjunto {
        nombre: valor
            .get("name")
            .and_then(Value::as_str)
            .filter(|nombre| !nombre.trim().is_empty())
            .unwrap_or("adjunto")
            .to_owned(),
        tipo: valor
            .get("contentType")
            .and_then(Value::as_str)
            .map(str::to_owned),
        bytes: usize::try_from(tamano).unwrap_or(0),
        incrustado: valor
            .get("isInline")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        indice,
    }
}

fn adjuntos_de(valor: &Value) -> Vec<Adjunto> {
    valor
        .get("attachments")
        .and_then(Value::as_array)
        .map(|lista| {
            lista
                .iter()
                .enumerate()
                .map(|(indice, adjunto)| adjunto_de_graph(adjunto, indice))
                .collect()
        })
        .unwrap_or_default()
}

fn mensaje_de_graph(valor: &Value, cuenta: &str, carpeta: Option<&str>) -> Option<Mensaje> {
    let id = valor.get("id")?.as_str()?.to_owned();
    let fecha = valor
        .get("receivedDateTime")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let hilo = valor
        .get("conversationId")
        .and_then(Value::as_str)
        .map(|conversacion| identificador(cuenta, conversacion));
    let extracto = valor
        .get("bodyPreview")
        .and_then(Value::as_str)
        .map(|previo| saneado::cuerpo(Some(previo), None, Some(200)).texto);
    Some(Mensaje {
        id,
        cuenta: cuenta.to_owned(),
        carpeta: carpeta.map(str::to_owned),
        asunto: valor
            .get("subject")
            .and_then(Value::as_str)
            .map(str::to_owned),
        de: direcciones(valor, "from"),
        para: direcciones(valor, "toRecipients"),
        fecha,
        extracto,
        leido: valor
            .get("isRead")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        adjuntos: adjuntos_de(valor),
        hilo,
    })
}

impl<C: ConexionHttp> MotorCorreo for Grafo<C> {
    fn carpetas(&self, cuenta: &str) -> Result<Value, MotorError> {
        let url = self.url(&format!(
            "me/mailFolders?$top={}",
            crate::contrato::LIMITES.carpetas_max
        ));
        let cuerpo = self.pedir(Operacion::Carpetas, PedidoHttp::get(url))?;
        let lista = cuerpo
            .get("value")
            .and_then(Value::as_array)
            .ok_or_else(|| MotorError::Contrato("mailFolders no trae «value»".to_owned()))?;
        let carpetas: Vec<Carpeta> = lista
            .iter()
            .filter_map(|carpeta| {
                let nombre = carpeta.get("displayName")?.as_str()?.to_owned();
                let bien_conocida = carpeta
                    .get("wellKnownName")
                    .and_then(Value::as_str)
                    .unwrap_or(&nombre);
                Some(Carpeta {
                    alias: Carpeta::alias_de_nombre(bien_conocida).map(str::to_owned),
                    nombre,
                    mensajes_sin_leer: carpeta.get("unreadItemCount").and_then(Value::as_u64),
                })
            })
            .collect();
        // La raíz está cerrada: solo `carpetas`, nada de la cuenta ni del proveedor.
        let _ = cuenta;
        Ok(serde_json::json!({
            "carpetas": carpetas.iter().map(Carpeta::a_json).collect::<Vec<Value>>(),
        }))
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
            .unwrap_or(crate::contrato::LIMITES.mensajes_por_pagina);
        let carpeta = solicitud.get("carpeta").and_then(Value::as_str);

        // Una página que ya viene dada es una URL de Graph, pero no cualquier URL: se pide solo si su
        // autoridad es la de este adaptador. El `@odata.nextLink` lo escribe el servidor, y pedirlo
        // tal cual —con la cabecera `Authorization` ya puesta— es la forma más barata de que un token
        // acabe en otro sitio: basta con que el servidor devuelva otro host en el enlace.
        let url = match solicitud.get("pagina").and_then(Value::as_str) {
            Some(pagina) if pagina.starts_with("g:") => {
                let url = pagina.trim_start_matches("g:");
                if !self.pagina_del_mismo_origen(url) {
                    return Err(MotorError::Contrato(
                        "la página de Graph apunta a otro origen: no se sigue".to_owned(),
                    ));
                }
                url.to_owned()
            }
            Some(pagina) if !pagina.is_empty() => {
                return Err(MotorError::NoExiste {
                    que: format!("la página {pagina}"),
                });
            }
            Some(_) | None => self.url_busqueda(&consulta, carpeta, limite),
        };
        let cuerpo = self.pedir(Operacion::Buscar, PedidoHttp::get(url))?;
        let lista = cuerpo
            .get("value")
            .and_then(Value::as_array)
            .ok_or_else(|| MotorError::Contrato("messages no trae «value»".to_owned()))?;
        let mensajes: Vec<Value> = lista
            .iter()
            .filter_map(|valor| mensaje_de_graph(valor, &self.cuenta, carpeta))
            .map(|mensaje| mensaje.a_json())
            .collect();
        let siguiente = cuerpo
            .get("@odata.nextLink")
            .and_then(Value::as_str)
            .map(|enlace| format!("g:{enlace}"));
        Ok(serde_json::json!({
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
        let url = self.url(&format!(
            "me/messages/{}?$select={CAMPOS_MENSAJE}&$expand=attachments($select={CAMPOS_ADJUNTO})",
            codificar_segmento(id)
        ));
        let mensaje = self.pedir(Operacion::Leer, PedidoHttp::get(url))?;
        let resumen =
            mensaje_de_graph(&mensaje, &self.cuenta, None).ok_or_else(|| MotorError::NoExiste {
                que: format!("el mensaje {id}"),
            })?;
        let maximo = solicitud
            .get("maximo_caracteres")
            .and_then(Value::as_u64)
            .and_then(|maximo| usize::try_from(maximo).ok());
        let cuerpo = mensaje.get("body");
        let es_html = cuerpo
            .and_then(|cuerpo| cuerpo.get("contentType"))
            .and_then(Value::as_str)
            .is_some_and(|tipo| tipo.eq_ignore_ascii_case("html"));
        let contenido = cuerpo
            .and_then(|cuerpo| cuerpo.get("content"))
            .and_then(Value::as_str);
        let (texto, html) = if es_html {
            let saneado = saneado::cuerpo(None, contenido, maximo);
            (saneado.texto, saneado.html)
        } else {
            (saneado::cuerpo(contenido, None, maximo).texto, None)
        };
        Ok(Lectura {
            id: resumen.id,
            cuenta: self.cuenta.clone(),
            asunto: resumen.asunto,
            de: resumen.de,
            para: resumen.para,
            fecha: resumen.fecha,
            texto,
            html,
            adjuntos: resumen.adjuntos,
            hilo: resumen.hilo,
        }
        .a_json())
    }

    fn hilo(&self, solicitud: &Value) -> Result<Value, MotorError> {
        validar_solicitud(Operacion::Hilo, solicitud)
            .map_err(|fallo| MotorError::Contrato(fallo.mensaje))?;
        let id = solicitud
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let url = self.url(&format!(
            "me/messages/{}?$select=id,conversationId",
            codificar_segmento(id)
        ));
        let mensaje = self.pedir(Operacion::Hilo, PedidoHttp::get(url))?;
        let conversacion = mensaje
            .get("conversationId")
            .and_then(Value::as_str)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el mensaje {id}"),
            })?
            .replace('\'', "''");
        let filtro = codificar(&format!("conversationId eq '{conversacion}'"));
        let url = self.url(&format!(
            "me/messages?$filter={filtro}&$top={}&$select={CAMPOS_MENSAJE}",
            crate::contrato::LIMITES.mensajes_por_pagina
        ));
        let cuerpo = self.pedir(Operacion::Hilo, PedidoHttp::get(url))?;
        let lista = cuerpo
            .get("value")
            .and_then(Value::as_array)
            .ok_or_else(|| MotorError::Contrato("el hilo no trae «value»".to_owned()))?;
        let mensajes: Vec<Value> = lista
            .iter()
            .filter_map(|valor| mensaje_de_graph(valor, &self.cuenta, None))
            .map(|mensaje| mensaje.a_json())
            .collect();
        Ok(serde_json::json!({ "mensajes": mensajes }))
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
        let url = self.url(&format!(
            "me/messages/{}/attachments?$select={CAMPOS_ADJUNTO}",
            codificar_segmento(id)
        ));
        let cuerpo = self.pedir(Operacion::Adjunto, PedidoHttp::get(url))?;
        let lista = cuerpo
            .get("value")
            .and_then(Value::as_array)
            .ok_or_else(|| MotorError::Contrato("attachments no trae «value»".to_owned()))?;
        let adjunto = lista.get(indice).ok_or_else(|| MotorError::NoExiste {
            que: format!("el adjunto {indice} del mensaje {id}"),
        })?;
        let contenido = adjunto
            .get("contentBytes")
            .and_then(Value::as_str)
            .ok_or_else(|| MotorError::NoExiste {
                que: format!("el contenido del adjunto {indice}"),
            })?;
        let tamano = adjunto.get("size").and_then(Value::as_u64).unwrap_or(0);
        Ok(serde_json::json!({
            "nombre": adjunto.get("name").and_then(Value::as_str).unwrap_or("adjunto"),
            "tipo": adjunto.get("contentType").and_then(Value::as_str).unwrap_or("application/octet-stream"),
            "bytes": tamano,
            "contenido": contenido,
        }))
    }

    fn borrador(
        &self,
        _solicitud: &Value,
        _aprobacion: &crate::motor::AprobacionHumana,
    ) -> Result<Value, MotorError> {
        Err(MotorError::SinPermiso {
            operacion: Operacion::Borrador,
        })
    }

    fn enviar(
        &self,
        _solicitud: &Value,
        _aprobacion: &crate::motor::AprobacionHumana,
    ) -> Result<Value, MotorError> {
        Err(MotorError::SinPermiso {
            operacion: Operacion::Enviar,
        })
    }

    fn lectura_disponible(&self) -> bool {
        self.token.presente()
    }
}

impl<C: ConexionHttp> Grafo<C> {
    fn url_busqueda(&self, consulta: &Consulta, carpeta: Option<&str>, limite: usize) -> String {
        let (filtro, busqueda) = busqueda::plan_graph(consulta);
        let mut url = match carpeta {
            Some(alias) if alias.starts_with("r:") => {
                format!(
                    "me/mailFolders/{}/messages",
                    codificar_segmento(&alias[2..])
                )
            }
            Some(alias) => match Self::carpeta_de(alias) {
                Some(carpeta) => format!("me/mailFolders/{carpeta}/messages"),
                // «destacados» no es carpeta: se busca en todo el buzón y se filtra por la marca.
                None => "me/messages".to_owned(),
            },
            None => "me/messages".to_owned(),
        };
        let mut filtros: Vec<String> = Vec::new();
        if let Some(filtro) = filtro {
            filtros.push(filtro);
        }
        if carpeta == Some("destacados") {
            filtros.push("flag/flagStatus eq 'flagged'".to_owned());
        }
        let mut parametros: Vec<String> = vec![
            format!("$top={limite}"),
            format!("$select={CAMPOS_MENSAJE}"),
            format!("$expand=attachments($select={CAMPOS_ADJUNTO})"),
        ];
        if !filtros.is_empty() {
            // Un `$filter` lleva espacios y comillas: en una URL no pueden ir crudos.
            parametros.push(format!("$filter={}", codificar(&filtros.join(" and "))));
        }
        if let Some(busqueda) = busqueda {
            parametros.push(format!("$search={}", codificar(&busqueda)));
        }
        url.push('?');
        url.push_str(&parametros.join("&"));
        self.url(&url)
    }
}

/// Codifica un valor para que sea **un** segmento de ruta.
///
/// Es [`codificar`] más una regla: un valor que sea `.` o `..` se codifica entero. Sin eso,
/// `..%2F..` sigue llevando dos puntos suspensivos y un servidor que normalice la ruta antes de mirar
/// el `%2F` los convertiría en un salto de directorio. Los puntos de dentro de un identificador se
/// dejan como están: los identificadores de Graph los llevan.
fn codificar_segmento(valor: &str) -> String {
    use std::fmt::Write as _;
    let mut codificado = String::with_capacity(valor.len());
    for byte in valor.bytes() {
        match byte {
            // El punto se codifica siempre: `..%2F..` sigue llevando dos puntos suspensivos, y un
            // servidor que normalice la ruta antes de mirar el `%2F` los convertiría en un salto.
            // `%2E` se decodifica a `.`, así que un identificador normal no cambia de valor.
            b'.' => codificado.push_str("%2E"),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' => {
                codificado.push(char::from(byte));
            }
            otro => {
                let _ = write!(codificado, "%{otro:02X}");
            }
        }
    }
    codificado
}

fn codificar(valor: &str) -> String {
    let mut salida = String::with_capacity(valor.len());
    for byte in valor.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                salida.push(char::from(byte));
            }
            otro => {
                use std::fmt::Write as _;
                let _ = write!(salida, "%{otro:02X}");
            }
        }
    }
    salida
}

impl<C: ConexionHttp> std::fmt::Debug for Grafo<C> {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Grafo")
            .field("base", &self.base)
            .field("cuenta", &self.cuenta)
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

/// Convierte un incumplimiento del contrato en el error del motor, para no perder el texto.
#[must_use]
pub fn contrato_a_error(fallo: ContratoIncumplido) -> MotorError {
    MotorError::Contrato(fallo.mensaje)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn un_mensaje_de_graph_se_traduce_al_contrato() {
        let valor = json!({
            "id": "AAMkAGI2",
            "subject": "Acta de la reunión",
            "from": {"emailAddress": {"name": "Coordinación", "address": "coordinacion@usc.test"}},
            "toRecipients": [{"emailAddress": {"address": "alumno@usc.test"}}],
            "receivedDateTime": "2026-02-03T08:15:00Z",
            "bodyPreview": "Adjunto el acta.",
            "isRead": false,
            "conversationId": "conv-1",
            "attachments": [
                {"id": "a1", "name": "acta.pdf", "contentType": "application/pdf", "size": 182_734, "isInline": false},
                {"id": "a2", "name": "firma.png", "contentType": "image/png", "size": 4096, "isInline": true}
            ]
        });
        let mensaje =
            mensaje_de_graph(&valor, "alumno@usc.test", Some("entrada")).expect("traduce");
        assert_eq!(
            mensaje.de[0].como_texto(),
            "Coordinación <coordinacion@usc.test>"
        );
        assert_eq!(mensaje.adjuntos.len(), 2);
        assert_eq!(mensaje.adjuntos_de_verdad().len(), 1);
        assert!(!mensaje.leido);
        assert_eq!(
            mensaje.hilo,
            Some(identificador("alumno@usc.test", "conv-1"))
        );
        let sanidad = crate::contrato::validar_respuesta(
            Operacion::Buscar,
            &json!({"mensajes": [mensaje.a_json()]}),
        );
        assert_eq!(sanidad, Ok(()));
    }

    #[test]
    fn una_direccion_sin_correo_no_se_inventa() {
        assert_eq!(
            direccion(&json!({"emailAddress": {"name": "sin dirección"}})),
            None
        );
        assert_eq!(direccion(&json!({"emailAddress": {"address": "  "}})), None);
    }

    #[test]
    fn la_url_de_busqueda_lleva_lo_que_tiene_que_llevar() {
        let grafo = Grafo::nuevo(
            crate::sintetico::ConexionNula,
            "https://graph.test/v1.0",
            TokenAcceso::nuevo("t"),
            "alumno@usc.test",
        );
        let consulta = busqueda::interpretar("de:avisos@usc.test is:unread acta");
        let url = grafo.url_busqueda(&consulta, Some("entrada"), 2);
        assert!(
            url.starts_with("https://graph.test/v1.0/me/mailFolders/inbox/messages?"),
            "{url}"
        );
        assert!(url.contains("$top=2"), "{url}");
        assert!(url.contains("isRead%20eq%20false"), "{url}");
        assert!(
            !url.contains(' '),
            "una URL no lleva espacios crudos: {url}"
        );
        assert!(url.contains("$search="), "{url}");
    }

    /// Una conexión que apunta lo que se le pide y contesta lo que se le dice.
    ///
    /// Existe porque las dos defensas que se prueban aquí no se ven en el resultado, sino en la
    /// petición: qué URL sale y qué cabecera lleva.
    struct ConexionApuntada {
        pedidos: std::sync::Arc<std::sync::Mutex<Vec<PedidoHttp>>>,
        respuesta: serde_json::Value,
    }

    impl ConexionHttp for ConexionApuntada {
        fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError> {
            if let Ok(mut apuntados) = self.pedidos.lock() {
                apuntados.push(pedido.clone());
            }
            Ok(RespuestaHttp::nueva(200, self.respuesta.to_string()))
        }
    }

    struct GrafoApuntado {
        grafo: Grafo<ConexionApuntada>,
        pedidos: std::sync::Arc<std::sync::Mutex<Vec<PedidoHttp>>>,
    }

    fn grafo_que_apunta(base: &str, respuesta: serde_json::Value) -> GrafoApuntado {
        let pedidos = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let grafo = Grafo::nuevo(
            ConexionApuntada {
                pedidos: std::sync::Arc::clone(&pedidos),
                respuesta,
            },
            base,
            TokenAcceso::nuevo("TOKEN-QUE-NO-DEBE-SALIR"),
            "alumno@usc.test",
        );
        GrafoApuntado { grafo, pedidos }
    }

    #[test]
    fn un_identificador_no_puede_reescribir_la_ruta() {
        // El contrato solo exige que el `id` sea texto, así que lo que impide que un id se convierta
        // en otra ruta de Graph es la codificación, no la validación.
        let apuntado = grafo_que_apunta("https://graph.test/v1.0", json!({"id": "x"}));
        let _ = apuntado.grafo.leer(&json!({
            "cuenta": "alumno@usc.test",
            "id": "../../me/sendMail?",
        }));
        let pedidos = apuntado
            .pedidos
            .lock()
            .expect("el cerrojo no está envenenado");
        let url = &pedidos.first().expect("la petición salió").url;
        assert!(!url.contains("../../"), "{url}");
        assert!(
            url.contains("me/messages/%2E%2E%2F%2E%2E%2Fme%2FsendMail%3F?"),
            "{url}"
        );
        // Y un identificador que es exactamente `..` se codifica entero: dejarlo tal cual sería un
        // salto de directorio para cualquier servidor que normalice antes de decodificar.
        let otro = grafo_que_apunta("https://graph.test/v1.0", json!({"id": "x"}));
        let _ = otro
            .grafo
            .leer(&json!({"cuenta": "alumno@usc.test", "id": ".."}));
        let pedidos = otro.pedidos.lock().expect("el cerrojo no está envenenado");
        let url = &pedidos.first().expect("la petición salió").url;
        assert!(url.contains("me/messages/%2E%2E?"), "{url}");
        assert!(!url.contains("/..?"), "{url}");
    }

    #[test]
    fn un_enlace_a_otro_origen_no_se_sigue() {
        for pagina in [
            "g:https://otro.test/v1.0/me/messages?$skiptoken=1",
            "g://otro.test/me/messages?$skiptoken=1",
            "g:https://graph.test.evil/v1.0/me/messages?$skiptoken=1",
        ] {
            let apuntado = grafo_que_apunta("https://graph.test/v1.0", json!({"value": []}));
            let fallo = apuntado
                .grafo
                .buscar(&json!({
                    "cuenta": "alumno@usc.test",
                    "carpeta": "entrada",
                    "pagina": pagina,
                }))
                .expect_err("un enlace a otro origen no se sigue");
            assert!(matches!(fallo, MotorError::Contrato(_)), "{fallo:?}");
            let pedidos = apuntado
                .pedidos
                .lock()
                .expect("el cerrojo no está envenenado");
            assert!(
                pedidos.is_empty(),
                "no puede salir ninguna petición con el token para {pagina}"
            );
        }
    }

    #[test]
    fn una_ruta_o_una_pagina_del_mismo_origen_si_se_piden() {
        let casos = [
            (
                "https://graph.test/v1.0",
                "g:/me/messages?$skiptoken=2",
                "/me/messages?$skiptoken=2",
            ),
            (
                "https://graph.test/v1.0",
                "g:https://graph.test/v1.0/me/messages?$skiptoken=3",
                "https://graph.test/v1.0/me/messages?$skiptoken=3",
            ),
        ];
        for (base, pagina, esperada) in casos {
            let apuntado = grafo_que_apunta(base, json!({"value": []}));
            apuntado
                .grafo
                .buscar(&json!({
                    "cuenta": "alumno@usc.test",
                    "carpeta": "entrada",
                    "pagina": pagina,
                }))
                .expect("la página del mismo origen se pide");
            let pedidos = apuntado
                .pedidos
                .lock()
                .expect("el cerrojo no está envenenado");
            let pedido = pedidos.first().expect("salió una petición");
            assert_eq!(pedido.url, esperada);
            assert_eq!(
                pedido.cabecera("authorization"),
                Some("Bearer TOKEN-QUE-NO-DEBE-SALIR")
            );
        }
    }

    #[test]
    fn la_autoridad_no_se_lee_a_tropezones() {
        let leer = Grafo::<crate::sintetico::ConexionNula>::autoridad;
        assert_eq!(
            leer("https://graph.test:443/v1.0/x"),
            Some("https://graph.test:443")
        );
        assert_eq!(leer("https://graph.test?x=1"), Some("https://graph.test"));
        assert_eq!(leer("https:///x"), None, "sin host no hay autoridad");
        assert_eq!(leer("/me/messages"), None, "una ruta no tiene autoridad");
        assert_eq!(leer("me/messages"), None);
    }
}
