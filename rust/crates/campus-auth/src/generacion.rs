//! La generación de la sesión: distinguir la sesión con la que empezó una petición de la de ahora.
//!
//! Cerrar sesión (`campus salir`, `mcp-usc logout`) y renovarla pueden solaparse: una renovación en
//! segundo plano, una renovación silenciosa o una página lenta pueden seguir en vuelo mientras la
//! cookie se borra, se sustituye o se cambia por la de otra cuenta. Sin forma de distinguirlas, la
//! respuesta de la sesión vieja llega **después** del cambio y, peor, su cookie rotada se escribe de
//! vuelta: se revive localmente una sesión que se acababa de cerrar.
//!
//! Cada cambio de sesión (entrar, importar una sesión, salir) escribe una **generación** nueva. Una
//! petición captura la generación con la que empieza y, cuando llega la respuesta, la comprueba
//! otra vez; si cambió, la respuesta es de una sesión que ya no existe y se descarta en vez de
//! usarse o guardarse. La generación vive en un archivo, así que la comprobación vale también entre
//! procesos (el servidor MCP, la CLI y quien renueve son procesos distintos).
//!
//! Una generación es un contador **y** un `nonce` aleatorio:
//!
//! * el contador se lee y se incrementa dentro de un cerrojo exclusivo, así que no retrocede
//!   mientras el disco coopere (es lo que una persona lee en un registro);
//! * el `nonce` es nuevo en cada subida. Dos subidas que se cruzan (un cerrojo que se agotó, un
//!   archivo reemplazado dos veces) pueden perder un incremento del contador, pero no pueden
//!   producir dos veces la misma generación, así que una generación capturada nunca vuelve a
//!   coincidir por accidente. Eso es lo que hace que la comprobación falle cerrada en vez de
//!   fiarse de una respuesta vieja.
//!
//! Si el contador no se puede escribir (disco de solo lectura, sin espacio), el archivo de estado
//! se borra: la generación que quede ya no coincide con ninguna capturada antes del fallo, porque
//! el contador del proceso subió igual, así que las respuestas en vuelo se descartan en vez de
//! aceptarse por confianza. Un estado ilegible no inventa una sesión: se lee como generación cero
//! y el primer cambio la deja atrás.
//!
//! Port de `campus_usc_core.session_state` (#34). El archivo no guarda ningún secreto: un entero,
//! un aleatorio y cuándo cambió.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::archivo::{escribir_privado, expandir_inicio};
use crate::azar;
use crate::cerrojo::Cerrojo;
use crate::reloj::{Reloj, RelojSistema};

/// La variable que mueve el archivo de estado (`USC_SESSION_STATE_FILE`), como en el oráculo.
pub const VARIABLE_ESTADO: &str = "USC_SESSION_STATE_FILE";

/// La versión del formato del archivo de estado.
pub const FORMATO: i64 = 2;

/// El nombre del archivo, dentro de la configuración del programa.
pub const NOMBRE_ARCHIVO: &str = "session-state.json";

/// El nombre del cerrojo que serializa la subida.
pub const NOMBRE_CERROJO: &str = "session-state.lock";

/// Segundos tras los que el cerrojo de una subida se considera abandonado.
const CERROJO_ESTANCAMIENTO: f64 = 5.0;

/// Segundos que se espera el cerrojo: subir una generación son milisegundos.
const CERROJO_ESPERA: f64 = 1.0;

/// Lo que una petición capturó: compáralo con [`Generaciones::actual`] antes de fiarte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generacion {
    /// El contador durable, monótono mientras el disco coopere.
    pub epoca: u64,
    /// Nuevo en cada subida: un incremento perdido nunca puede parecer «sin cambios».
    pub nonce: String,
    /// Contador del proceso, para que incluso un disco roto cambie algo.
    pub local: u64,
}

impl Generacion {
    /// La generación de un programa recién instalado, o la de un estado ilegible.
    #[must_use]
    pub fn vacia() -> Self {
        Self {
            epoca: 0,
            nonce: String::new(),
            local: 0,
        }
    }

    /// Si no hay ningún cambio registrado.
    #[must_use]
    pub fn es_vacia(&self) -> bool {
        self.epoca == 0 && self.nonce.is_empty() && self.local == 0
    }

    /// La forma del contrato: `{"epoch", "local"}`, la misma que `generation.as_dict()` del
    /// oráculo. El `nonce` no se publica: no es un secreto, pero tampoco le sirve a nadie fuera.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({ "epoch": self.epoca, "local": self.local })
    }
}

/// El archivo de estado y el contador de este proceso.
#[derive(Debug)]
pub struct Generaciones {
    ruta: PathBuf,
    local: AtomicU64,
}

impl Generaciones {
    /// Las generaciones del archivo que dice el entorno, o el de la carpeta de configuración.
    #[must_use]
    pub fn desde_entorno() -> Self {
        let ruta = std::env::var(VARIABLE_ESTADO)
            .ok()
            .filter(|valor| !valor.trim().is_empty())
            .map_or_else(
                || {
                    crate::almacen::directorio_config().map_or_else(
                        || PathBuf::from(NOMBRE_ARCHIVO),
                        |dir| dir.join(NOMBRE_ARCHIVO),
                    )
                },
                |valor| expandir_inicio(valor.trim()),
            );
        Self::en(ruta)
    }

    /// Las generaciones de un archivo concreto.
    #[must_use]
    pub fn en(ruta: impl Into<PathBuf>) -> Self {
        Self {
            ruta: ruta.into(),
            local: AtomicU64::new(0),
        }
    }

    /// El archivo donde vive la generación.
    #[must_use]
    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// La generación actual, tal y como la capturaría una petición ahora.
    ///
    /// Se lee de disco en cada llamada y sin caché: una clave `(mtime, tamaño)` no prueba nada en
    /// un sistema de archivos con marcas de un segundo, donde la siguiente subida puede caer con
    /// los mismos dígitos y el mismo tamaño. Una generación vieja es una sesión vieja aceptada, así
    /// que el archivo es la única fuente de verdad.
    #[must_use]
    pub fn actual(&self) -> Generacion {
        let (epoca, nonce) = self.leer_estado();
        Generacion {
            epoca,
            nonce,
            local: self.local.load(Ordering::SeqCst),
        }
    }

    /// Si la sesión se movió después de que se capturara `capturada`.
    #[must_use]
    pub fn cambio_desde(&self, capturada: &Generacion) -> bool {
        *capturada != self.actual()
    }

    /// Empieza una generación nueva: toda respuesta de la anterior se descarta.
    pub fn nueva_generacion(&self, motivo: &str) -> Generacion {
        self.local.fetch_add(1, Ordering::SeqCst);
        let nonce = azar::hex(32);
        {
            let _cerrojo = Cerrojo::nueva(self.ruta.with_file_name(NOMBRE_CERROJO))
                .con_limites(CERROJO_ESTANCAMIENTO, CERROJO_ESPERA)
                .tomar();
            // El leer-modificar-escribir va **dentro** del cerrojo: leer el contador antes de
            // tomarlo es exactamente cómo dos procesos acaban escribiendo el mismo número. Si el
            // cerrojo no se pudo tomar, el contador puede repetirse, pero el `nonce` nuevo hace
            // que toda generación capturada quede vieja igual: nada puede fiarse por accidente, y
            // eso es lo que tiene que sostenerse.
            let (epoca, _anterior) = self.leer_estado();
            if !self.escribir_estado(epoca + 1, &nonce, motivo) {
                // No se pudo registrar: nadie puede fiarse de la generación que quedó.
                let _ = std::fs::remove_file(&self.ruta);
            }
        }
        self.actual()
    }

    /// El motivo de la última subida, tal y como se escribió (`session_started`, …).
    #[must_use]
    pub fn motivo_actual(&self) -> String {
        let Ok(texto) = std::fs::read_to_string(&self.ruta) else {
            return String::new();
        };
        let Ok(documento) = serde_json::from_str::<Value>(&texto) else {
            return String::new();
        };
        documento
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    /// `(epoca, nonce)`; `(0, "")` cuando no hay estado legible.
    fn leer_estado(&self) -> (u64, String) {
        let Ok(texto) = std::fs::read_to_string(&self.ruta) else {
            return (0, String::new());
        };
        let Ok(documento) = serde_json::from_str::<Value>(&texto) else {
            return (0, String::new());
        };
        if documento.get("v").and_then(Value::as_i64) != Some(FORMATO) {
            return (0, String::new());
        }
        let Some(epoca) = documento.get("epoch").and_then(Value::as_u64) else {
            return (0, String::new());
        };
        let Some(nonce) = documento
            .get("nonce")
            .and_then(Value::as_str)
            .filter(|nonce| !nonce.is_empty())
        else {
            return (0, String::new());
        };
        (epoca, nonce.to_owned())
    }

    /// Escritura atómica del contador; `false` cuando no se pudo registrar.
    fn escribir_estado(&self, epoca: u64, nonce: &str, motivo: &str) -> bool {
        let documento = json!({
            "v": FORMATO,
            "epoch": epoca,
            "nonce": nonce,
            "changed_at": RelojSistema.ahora(),
            "reason": motivo,
        });
        escribir_privado(&self.ruta, &documento.to_string()).is_ok()
    }
}
