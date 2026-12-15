//! El contrato JSON con la interfaz y con el transporte: el de #40, sin inventar campos.
//!
//! Una ventana nativa no tiene que reimplementar los estados, el vocabulario ni la escalera: lee
//! este JSON y pinta. Es el mismo contrato que ya consumía la ventana de #40
//! (`onboarding.capabilities` + `presenter.screen`), reutilizado campo por campo, para que el
//! integrador no tenga dos dialectos que mantener:
//!
//! * `capacities` — qué puede hacer este equipo, **sin abrir nada y sin pedir nada**.
//! * `session` — si hay sesión, dónde está y qué generación manda.
//! * `connections` — dos filas, Campus y correo, cada una con su estado; nunca un estado mezclado.
//!   El correo es otro proveedor con su propia fila y su propio dueño (#52): [`conexiones_con`] dice
//!   además con qué está conectado (`provider`), y ninguno de los dos estados se deriva del otro.
//! * `error` — `{code, message, action}` cuando algo falla, nunca una traza.
//!
//! Dos diferencias dichas enteras, porque son política y no olvido:
//!
//! * `safari_exporter` y `safari_allowed` van siempre en `false`: este módulo no lee las cookies
//!   del navegador personal de nadie, ni con opt-in. La sesión entra por el camino oficial.
//! * `profile_remembers` y `silent_retry_pending` van en `false` si nadie los sabe: el perfil
//!   aislado y su marca de reintento son del flujo de acceso, no del almacén de la sesión.

use serde_json::{Value, json};

use crate::almacen::Origen;
use crate::sesion::{Cuenta, ErrorSesion, Estado, FlujoOficial, Gestor, Metodo, SesionAutorizada};

/// Los estados del correo de la USC, leídos y nunca escritos desde aquí.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoCorreo {
    /// Nadie lo ha conectado (es opcional).
    NoDisponible,
    /// Conectado desde su asistente.
    Conectado,
    /// Su sesión caducó.
    Caducado,
    /// No responde.
    Error,
}

impl EstadoCorreo {
    /// El nombre del contrato (`unavailable`, `connected`, `expired`, `error`).
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::NoDisponible => "unavailable",
            Self::Conectado => "connected",
            Self::Caducado => "expired",
            Self::Error => "error",
        }
    }

    fn texto_para_leer(self) -> (&'static str, &'static str) {
        match self {
            Self::NoDisponible => (
                "No configurado (opcional)",
                "El correo de la USC se conecta desde tu asistente de correo, con su propio consentimiento. Esta ventana nunca pide ni guarda esa contraseña.",
            ),
            Self::Conectado => (
                "Conectado desde tu asistente de correo",
                "Esta ventana no guarda ninguna credencial del correo.",
            ),
            Self::Caducado => (
                "Sesión de correo caducada",
                "Vuelve a conectarlo desde tu asistente de correo; el Campus sigue funcionando igual.",
            ),
            Self::Error => (
                "El correo no responde",
                "Es independiente del Campus: lo que falle ahí no afecta a tu sesión del Campus.",
            ),
        }
    }
}

/// Con qué se ha conectado el correo de la USC, si se ha conectado con algo.
///
/// Es de #52 y lo elige su asistente, no esta ventana: aquí solo se dice cuál es para que la fila
/// del correo no mienta con un «no configurado» genérico cuando lo que hay es IMAP o Graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProveedorCorreo {
    /// Nadie lo ha conectado, o se conectó con algo que este contrato no nombra.
    #[default]
    Ninguno,
    /// IMAP con la contraseña de aplicación de la USC.
    Imap,
    /// La API de Microsoft Graph.
    Graph,
}

impl ProveedorCorreo {
    /// La clave del contrato (`none`, `imap`, `graph`).
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Ninguno => "none",
            Self::Imap => "imap",
            Self::Graph => "graph",
        }
    }
}

/// El texto de cada estado del Campus, el mismo que ya usaba la ventana de #40.
fn campus_para_leer(estado: &Estado) -> (&'static str, &'static str) {
    match estado {
        Estado::SinSesion | Estado::Revocada => (
            "Sin conexión",
            "Todavía no hay ninguna sesión guardada en este equipo.",
        ),
        Estado::Autorizando => (
            "Conectando…",
            "Se está abriendo el acceso oficial. La contraseña se escribe en la web de la USC.",
        ),
        Estado::Conectada => (
            "Conectado",
            "La sesión está guardada en el llavero de este equipo.",
        ),
        Estado::Caducada => (
            "Sesión caducada",
            "La sesión guardada ya no vale. Vuelve a entrar para renovarla.",
        ),
        Estado::Error { .. } => (
            "No se pudo conectar",
            "El último intento no terminó. Vuelve a intentarlo.",
        ),
    }
}

/// Qué puede hacer este equipo, sin abrir nada y sin pedir nada.
#[must_use]
pub fn capacidades(gestor: &Gestor, flujo: &dyn FlujoOficial, intento_en_curso: bool) -> Value {
    let disponibilidad = flujo.disponibilidad();
    let sesion = sesion_json(gestor);
    let presente = sesion.get("present").and_then(Value::as_bool) == Some(true);
    let ventana = disponibilidad.disponible;
    let mut metodos: Vec<&str> = Vec::new();
    if ventana {
        metodos.push(Metodo::VentanaOficial.como_texto());
    }
    if presente {
        metodos.push(Metodo::RenovacionSilenciosa.como_texto());
    }
    // El acceso local (token REST pegado) se anuncia como lo que es: un método más, distinto de los
    // dos de la ventana, que una interfaz tiene que poder nombrar sin llamarlo «navegador».
    if metodo_guardado(gestor) == Some(Metodo::TokenPegado) {
        metodos.push(Metodo::TokenPegado.como_texto());
    }
    json!({
        "window": ventana,
        "system_browser": "",
        "bundled_browser": "",
        "screen": ventana,
        "headless": ventana,
        "safari_exporter": false,
        "safari_allowed": false,
        "profile_remembers": false,
        "silent_retry_pending": false,
        "window_unavailable": disponibilidad.motivo,
        "methods": metodos,
        "state": gestor.estado_con(intento_en_curso).como_json(),
        "session": sesion,
    })
}

/// Por dónde entró la sesión guardada, si se sabe.
fn metodo_guardado(gestor: &Gestor) -> Option<Metodo> {
    gestor.metadatos().metodo
}

/// Si hay sesión, dónde está y qué generación manda. Sin el valor de nada.
#[must_use]
pub fn sesion_json(gestor: &Gestor) -> Value {
    let credencial: Origen = gestor.almacen().donde(crate::almacen::CLAVE_SESION);
    json!({
        "present": credencial != Origen::Ninguno,
        "credential": credencial.como_texto(),
        "generation": gestor.generaciones().actual().como_json(),
    })
}

/// La sesión en vigor, como la lee una interfaz: identidad, método y vencimiento, sin secreto.
#[must_use]
pub fn sesion_autorizada_json(sesion: &SesionAutorizada) -> Value {
    json!({
        "account": sesion.cuenta().map(Cuenta::como_json),
        "method": sesion.metodo().map(Metodo::como_texto),
        "expires_at": sesion.expira_en(),
        "generation": sesion.generacion().como_json(),
    })
}

/// Las dos conexiones, como dos filas con su propio estado.
///
/// El correo lo lee este módulo y nunca lo toca: si el Campus se conecta, la fila del correo sigue
/// diciendo lo mismo, porque son dos cuentas con dos dueños. Con [`ProveedorCorreo::Ninguno`] no se
/// nombra proveedor; para decir cuál es, [`conexiones_con`].
#[must_use]
pub fn conexiones(gestor: &Gestor, correo: EstadoCorreo) -> Value {
    conexiones_con(gestor, correo, ProveedorCorreo::Ninguno)
}

/// Las dos conexiones, con el proveedor del correo a la vista.
///
/// Añade `provider` a la fila del correo y nada más: el estado del correo y el del Campus se leen
/// de sitios distintos y ninguno se deriva del otro. Conectar el Campus no cambia la fila del
/// correo, y un correo roto no cambia el estado del Campus.
#[must_use]
pub fn conexiones_con(gestor: &Gestor, correo: EstadoCorreo, proveedor: ProveedorCorreo) -> Value {
    let estado = gestor.estado();
    let (valor, detalle) = campus_para_leer(&estado);
    let cuenta = if estado == Estado::Conectada {
        gestor
            .metadatos()
            .cuenta
            .map(|cuenta| format!(" · {}", cuenta.etiqueta))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let (correo_valor, correo_detalle) = correo.texto_para_leer();
    json!([
        {
            "id": "campus",
            "title": "Campus Virtual",
            "state": estado.como_texto(),
            "value": format!("{valor}{cuenta}"),
            "detail": detalle,
            "external": false,
        },
        {
            "id": "email",
            "title": "Correo de la USC",
            "state": correo.como_texto(),
            "value": correo_valor,
            "detail": correo_detalle,
            "external": true,
            "provider": proveedor.clave(),
        }
    ])
}

/// Un fallo, tal y como lo pinta una interfaz: código estable, frase y qué hacer.
#[must_use]
pub fn error_json(error: &ErrorSesion) -> Value {
    error.como_json()
}
