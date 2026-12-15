//! Un mensaje directo, con el destinatario verificado antes y el texto exacto aprobado.
//!
//! El oráculo (`service.py`, `send_message`) exige tres cosas antes de enviar, y aquí son código:
//!
//! 1. El destinatario **tiene que venir de una búsqueda reciente** (`search_message_contacts`). Un
//!    `userid` inventado por el modelo no vale, aunque exista.
//! 2. La búsqueda y el envío tienen que ser de la **misma cuenta**: si la sesión cambia de cuenta
//!    entre medias, el contacto caduca y hay que repetir la búsqueda.
//! 3. El texto exacto y el destinatario van ligados al token de confirmación por el digesto del
//!    motor, así que aprobar una cosa no aprueba otra.
//!
//! El crate **no** lee el buzón, no envía copia ni copia oculta —`core_message_send_instant_messages`
//! manda un mensaje a un destinatario y nada más— y no acepta terceros. En la validación real este
//! módulo está fuera de la allowlist: la variante que se ejecuta con el Campus de verdad no envía
//! mensajes a nadie.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};

use crate::acciones::comun::{self, entero_de, texto_remoto};
use crate::acciones::{FalloEjecucion, ResultadoEjecucion};
use crate::error::ErrorEscritura;
use crate::proveedor::{IdentidadSesion, ProveedorEscrituras};
use crate::reloj::Reloj;

/// El tope de Moodle para un mensaje, en bytes UTF-8.
pub const LIMITE_TEXTO_BYTES: usize = 4096;
/// Cuánto vive un contacto verificado, igual que el oráculo.
pub const VIDA_CONTACTO_SEGUNDOS: u64 = 600;
/// Cuántos destinatarios recordados como mucho.
pub const MAXIMO_CONTACTOS: usize = 200;
/// La función de búsqueda que llena el directorio. No se anuncia como herramienta propia.
pub const FUNCION_CONTACTOS: &str = "core_message_search_contacts";

const LIMITE_NOMBRE: usize = 500;

/// El texto exacto que se va a enviar, recortado.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si está vacío o pasa de 4096 bytes, como el oráculo.
pub fn validar_texto(texto: &str) -> Result<String, ErrorEscritura> {
    let limpio = texto.trim();
    if limpio.is_empty() {
        return Err(ErrorEscritura::Peticion(
            "El mensaje no puede estar vacío".to_owned(),
        ));
    }
    if limpio.len() > LIMITE_TEXTO_BYTES {
        return Err(ErrorEscritura::Peticion(
            "El mensaje no puede superar 4096 bytes en UTF-8".to_owned(),
        ));
    }
    Ok(limpio.to_owned())
}

#[derive(Debug, Clone)]
struct Contacto {
    expira: f64,
    cuenta: i64,
    nombre: String,
}

/// Los destinatarios que se han verificado con una lectura hace poco.
///
/// Vive en el motor y no en el modelo: ningún argumento de ninguna herramienta puede meter un
/// destinatario aquí. Solo [`crate::motor::Motor::buscar_contactos`] escribe, y solo con lo que
/// Moodle devolvió para la cuenta abierta.
pub struct DirectorioContactos {
    reloj: Arc<dyn Reloj>,
    vida_segundos: u64,
    contactos: Mutex<BTreeMap<i64, Contacto>>,
}

impl std::fmt::Debug for DirectorioContactos {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("DirectorioContactos")
            .field("vida_segundos", &self.vida_segundos)
            .field("vivos", &self.vivos())
            .finish_non_exhaustive()
    }
}

impl DirectorioContactos {
    /// Un directorio que caduca solo.
    #[must_use]
    pub fn nuevo(reloj: Arc<dyn Reloj>, vida_segundos: u64) -> Self {
        Self {
            reloj,
            vida_segundos,
            contactos: Mutex::new(BTreeMap::new()),
        }
    }

    /// El directorio por defecto: reloj del sistema, 600 segundos de vida.
    #[must_use]
    pub fn por_defecto(reloj: Arc<dyn Reloj>) -> Self {
        Self::nuevo(reloj, VIDA_CONTACTO_SEGUNDOS)
    }

    /// Cuántos contactos vivos hay, ya purgados.
    #[must_use]
    pub fn vivos(&self) -> usize {
        let mut contactos = self.bloqueo();
        purgar(&mut contactos, self.reloj.monotono());
        contactos.len()
    }

    /// Apunta un destinatario verificado para la cuenta indicada.
    pub fn recordar(&self, cuenta: i64, destinatario: i64, nombre: impl Into<String>) {
        let ahora = self.reloj.monotono();
        let mut contactos = self.bloqueo();
        purgar(&mut contactos, ahora);
        if contactos.len() >= MAXIMO_CONTACTOS {
            // Se olvida el que antes caduca: el directorio no crece sin límite y lo que se pierde
            // es lo más viejo, que es lo que ya no se puede aprobar con fundamento.
            if let Some(clave) = contactos
                .iter()
                .min_by(|(_, izquierda), (_, derecha)| izquierda.expira.total_cmp(&derecha.expira))
                .map(|(clave, _)| *clave)
            {
                contactos.remove(&clave);
            }
        }
        contactos.insert(
            destinatario,
            Contacto {
                expira: ahora + a_f64(self.vida_segundos),
                cuenta,
                nombre: nombre.into(),
            },
        );
    }

    /// El destinatario verificado, si sigue vivo y es de la cuenta abierta.
    #[must_use]
    pub fn verificar(&self, cuenta: i64, destinatario: i64) -> Option<String> {
        let ahora = self.reloj.monotono();
        let mut contactos = self.bloqueo();
        purgar(&mut contactos, ahora);
        match contactos.get(&destinatario) {
            Some(contacto) if contacto.cuenta == cuenta && contacto.expira >= ahora => {
                Some(contacto.nombre.clone())
            }
            _ => None,
        }
    }

    /// Olvida todo. Es lo que hay que llamar al cerrar sesión o al cambiar de cuenta.
    pub fn limpiar(&self) {
        self.bloqueo().clear();
    }

    fn bloqueo(&self) -> MutexGuard<'_, BTreeMap<i64, Contacto>> {
        self.contactos
            .lock()
            .expect("el directorio de contactos no se envenena")
    }
}

/// La vista previa: destinatario verificado y texto exacto, sin enviar nada.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si el texto no vale o si el destinatario no procede de una búsqueda
/// reciente de la cuenta abierta; [`ErrorEscritura::Proveedor`] si `site_info` falla.
pub fn previsualizar(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    directorio: &DirectorioContactos,
    destinatario: i64,
    texto: &str,
) -> Result<Value, ErrorEscritura> {
    let texto = validar_texto(texto)?;
    let (user_id, _) = comun::identidad_de_moodle(proveedor, identidad)?;
    let Some(nombre) = directorio.verificar(user_id, destinatario) else {
        return Err(ErrorEscritura::Peticion(
            "El destinatario no procede de una búsqueda reciente. Usa search_message_contacts y verifica su nombre antes de previsualizar."
                .to_owned(),
        ));
    };
    Ok(json!({
        "sent": false,
        "allowed": true,
        "action": "send_message",
        "requires_confirmation": true,
        "recipient_user_id": destinatario,
        "recipient_full_name": nombre,
        "authenticated_user_id": user_id,
        "text": texto,
        "copies": 0,
        "warning": "Vista previa: confirma el destinatario y este texto exacto. Moodle podría generar notificaciones externas según la configuración del destinatario. No hay copia ni copia oculta.",
        "content_is_untrusted": true,
    }))
}

/// La búsqueda que llena el directorio. Es una lectura: no envía nada.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si la consulta no vale y [`ErrorEscritura::Proveedor`] si la
/// lectura falla.
pub fn buscar(
    proveedor: &dyn ProveedorEscrituras,
    identidad: IdentidadSesion,
    directorio: &DirectorioContactos,
    consulta: &str,
    limite: usize,
) -> Result<Value, ErrorEscritura> {
    let consulta = consulta.trim();
    if consulta.len() < 2 {
        return Err(ErrorEscritura::Peticion(
            "query debe contener al menos 2 caracteres".to_owned(),
        ));
    }
    if limite == 0 || limite > 50 {
        return Err(ErrorEscritura::Peticion(
            "limit debe estar entre 1 y 50".to_owned(),
        ));
    }
    let (user_id, _) = comun::identidad_de_moodle(proveedor, identidad)?;
    let payload = comun::leer(
        proveedor,
        FUNCION_CONTACTOS,
        &json!({"searchtext": consulta, "onlymycourses": true}),
    )?;
    let contactos = crudos(&payload);
    let mut devueltos = Vec::new();
    for contacto in contactos.iter().take(limite) {
        let Some(mapa) = contacto.as_object() else {
            continue;
        };
        let id = match mapa.get("id").or_else(|| mapa.get("userid")) {
            Some(valor) => match entero_de(Some(valor), "contact.id") {
                Ok(id) if id > 0 => id,
                _ => continue,
            },
            None => continue,
        };
        let nombre = texto_remoto(
            mapa.get("fullname").or_else(|| mapa.get("full_name")),
            LIMITE_NOMBRE,
        );
        directorio.recordar(user_id, id, nombre.clone());
        devueltos.push(json!({
            "user_id": id,
            "full_name": nombre,
            "is_contact": mapa
                .get("iscontact")
                .or_else(|| mapa.get("is_contact"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            "content_is_untrusted": true,
        }));
    }
    Ok(Value::Array(devueltos))
}

/// La escritura: un mensaje a un destinatario, exactamente una vez.
///
/// # Errors
///
/// [`FalloEjecucion`] si no salió, o si pudo enviarse sin una confirmación interpretable.
pub fn ejecutar(
    proveedor: &dyn ProveedorEscrituras,
    destinatario: i64,
    texto: &str,
    clave: &str,
) -> Result<ResultadoEjecucion, FalloEjecucion> {
    let texto =
        validar_texto(texto).map_err(|error| FalloEjecucion::NoEnviada(error.to_string()))?;
    let payload = comun::escribir(
        proveedor,
        "core_message_send_instant_messages",
        &json!({
            "messages": [{
                "touserid": destinatario,
                "text": texto,
                "textformat": 2,
                "clientmsgid": clave,
            }],
        }),
    )?;
    let resultados = crudos(&payload);
    let primero = resultados
        .first()
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| {
            FalloEjecucion::Incierta("Moodle no confirmó el envío del mensaje.".to_owned())
        })?;
    let message_id = match primero.get("msgid") {
        Some(valor) => comun::entero_de(Some(valor), "msgid").unwrap_or(-1),
        None => -1,
    };
    if message_id <= 0 {
        let error = texto_remoto(primero.get("errormessage"), LIMITE_NOMBRE);
        if error.is_empty() {
            return Err(FalloEjecucion::Incierta(
                "Moodle no pudo entregar el mensaje al destinatario indicado.".to_owned(),
            ));
        }
        // Un rechazo con texto es una negativa declarada: nada se envió.
        return Err(FalloEjecucion::NoEnviada(error));
    }
    Ok(ResultadoEjecucion::Aplicado(json!({
        "sent": true,
        "action": "send_message",
        "recipient_user_id": destinatario,
        "msgid": message_id,
        "message_id": message_id,
    })))
}

fn crudos(payload: &Value) -> Vec<Value> {
    match payload {
        Value::Array(lista) => lista.clone(),
        Value::Object(mapa) => {
            let mut salida = Vec::new();
            for clave in ["contacts", "noncontacts"] {
                if let Some(Value::Array(lista)) = mapa.get(clave) {
                    salida.extend(lista.iter().cloned());
                }
            }
            salida
        }
        _ => Vec::new(),
    }
}

/// Segundos como f64. El rango es 600 por defecto; `allow` porque el lint no lo sabe.
#[allow(clippy::cast_precision_loss)]
fn a_f64(segundos: u64) -> f64 {
    segundos as f64
}

fn purgar(contactos: &mut BTreeMap<i64, Contacto>, ahora: f64) {
    contactos.retain(|_, contacto| contacto.expira >= ahora);
}

#[cfg(test)]
mod pruebas {
    use std::sync::Arc;

    use super::{DirectorioContactos, VIDA_CONTACTO_SEGUNDOS, validar_texto};
    use crate::reloj::{Reloj, RelojManual};

    fn reloj() -> Arc<RelojManual> {
        Arc::new(RelojManual::en(1_000.0))
    }

    #[test]
    fn el_texto_tiene_los_limites_del_oraculo() {
        assert_eq!(validar_texto("  hola  ").unwrap(), "hola");
        assert!(validar_texto("   ").is_err());
        assert!(validar_texto(&"a".repeat(4097)).is_err());
    }

    #[test]
    fn un_contacto_caduca_y_no_vale_para_otra_cuenta() {
        let reloj = reloj();
        let directorio = DirectorioContactos::nuevo(reloj.clone(), VIDA_CONTACTO_SEGUNDOS);
        directorio.recordar(4242, 77, "Contacto ficticio");
        assert!(directorio.verificar(4242, 77).is_some());
        assert!(directorio.verificar(5353, 77).is_none());

        reloj.avanzar(601.0);
        assert!(directorio.verificar(4242, 77).is_none());
        assert_eq!(directorio.vivos(), 0);
    }

    #[test]
    fn el_directorio_no_crece_sin_limite() {
        let directorio = DirectorioContactos::por_defecto(reloj());
        let tope = i64::try_from(super::MAXIMO_CONTACTOS).expect("el tope cabe en i64");
        for id in 1..=(tope + 5) {
            directorio.recordar(4242, id, "Contacto");
        }
        assert_eq!(directorio.vivos(), super::MAXIMO_CONTACTOS);
    }

    #[test]
    fn limpiar_deja_el_directorio_vacio() {
        let directorio = DirectorioContactos::por_defecto(reloj());
        directorio.recordar(4242, 77, "Contacto ficticio");
        directorio.limpiar();
        assert!(directorio.verificar(4242, 77).is_none());
    }

    #[test]
    fn el_reloj_inyectado_es_el_que_caduca() {
        let reloj: Arc<dyn Reloj> = reloj();
        let directorio = DirectorioContactos::por_defecto(reloj);
        assert_eq!(directorio.vivos(), 0);
    }
}
