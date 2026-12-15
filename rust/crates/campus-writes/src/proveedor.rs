//! De dónde salen las lecturas y adónde va la única escritura.
//!
//! [`ProveedorEscrituras`] es la costura del motor. Tiene tres métodos y una regla: **una lectura
//! nunca escribe y una escritura se llama una sola vez por confirmación**, sin reintentos. El motor
//! es el único que decide cuándo se llama a cada cosa.
//!
//! Hay dos implementaciones y ninguna habla con la USC:
//!
//! - [`SobreTransporte`] envuelve el trait del agente 3, [`campus_auth::TransporteCampus`], el
//!   mismo que usan las lecturas. Traduce sus errores a la única distinción que le importa al
//!   motor: *no se envió nada* frente a *pudo enviarse*. Un `TransporteError::Protocolo` significa
//!   que la respuesta no se puede interpretar, así que se declara **incierto**, igual que el
//!   oráculo, que trata `CampusError` después de una mutación como `outcome: unknown`.
//! - [`Simulado`] contesta con payloads de Moodle escritos a mano, por cuenta, y deja inyectar
//!   fallos. Es lo único que trae este crate compilado: la identidad es `userid = 4242` y no
//!   existe en la USC.
//!
//! La identidad que ve el motor es [`IdentidadSesion`]: un número de alumno y una **generación**.
//! La generación sube cuando la cuenta cambia, así que un token emitido con una sesión no vale con
//! otra aunque el `userid` coincida. Ni cookies, ni tokens, ni llaveros: nada de eso cruza esta
//! frontera, y por eso el proveedor es opaco para el motor.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use campus_auth::{Identidad, TransporteCampus, TransporteError};
use serde_json::{Value, json};

use crate::adjuntos::AdjuntoVerificado;
use crate::error::ErrorEscritura;

/// El conjunto de archivos ya verificado que el proveedor sube y guarda.
///
/// Lleva los bytes **exactos** que se aprobaron: el motor los pidió a la fuente de contenido y los
/// comparó con el tamaño y el SHA-256 del token justo antes de llamar aquí. La ruta de origen no
/// viaja, y por eso el motor nunca abre un fichero.
#[derive(Debug, Clone)]
pub struct EntregaArchivos {
    assignment_id: i64,
    archivos: Vec<AdjuntoVerificado>,
}

impl EntregaArchivos {
    /// Empaqueta la entrega verificada.
    #[must_use]
    pub fn nuevo(assignment_id: i64, archivos: Vec<AdjuntoVerificado>) -> Self {
        Self {
            assignment_id,
            archivos,
        }
    }

    /// La tarea de Moodle.
    #[must_use]
    pub fn assignment_id(&self) -> i64 {
        self.assignment_id
    }

    /// Los archivos, con sus bytes comprobados.
    #[must_use]
    pub fn archivos(&self) -> &[AdjuntoVerificado] {
        &self.archivos
    }
}

/// Quién es la cuenta y en qué generación de sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdentidadSesion {
    /// El `userid` de Moodle.
    pub user_id: i64,
    /// Sube cuando la misma instalación cambia de cuenta o de sesión.
    pub generacion: u64,
}

/// Si el efecto pudo ocurrir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaseFallo {
    /// No hay sesión: nada salió de aquí.
    SinSesion,
    /// El Campus no expone esa función: nada salió de aquí.
    NoDisponible,
    /// Lo rechazó la política local antes de construir la petición: nada salió de aquí.
    ///
    /// No es [`ClaseFallo::SinSesion`] —reconectar no lo arregla— ni
    /// [`ClaseFallo::NoDisponible`] —el Campus no tiene la culpa—, y desde luego no es
    /// [`ClaseFallo::Incierto`]: la petición no llegó a existir.
    Rechazado,
    /// Se pudo enviar y no hay respuesta que valga: no se sabe si ocurrió.
    Incierto,
}

impl ClaseFallo {
    /// Si el efecto pudo aplicarse.
    #[must_use]
    pub fn pudo_aplicarse(self) -> bool {
        matches!(self, Self::Incierto)
    }
}

/// Un fallo del proveedor, con la clase que decide el resto del flujo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FalloProveedor {
    /// Si el efecto pudo ocurrir.
    pub clase: ClaseFallo,
    /// El texto para la persona, ya sin secretos.
    pub detalle: String,
}

impl FalloProveedor {
    /// Un fallo con su clase.
    #[must_use]
    pub fn nuevo(clase: ClaseFallo, detalle: impl Into<String>) -> Self {
        Self {
            clase,
            detalle: detalle.into(),
        }
    }
}

/// Lo que el motor necesita del Campus, y nada más.
pub trait ProveedorEscrituras: Send + Sync {
    /// La cuenta y su generación.
    ///
    /// # Errors
    ///
    /// [`FalloProveedor`] si no hay sesión o si Moodle no da una identidad usable.
    fn identidad(&self) -> Result<IdentidadSesion, FalloProveedor>;

    /// Una lectura sin efecto.
    ///
    /// # Errors
    ///
    /// [`FalloProveedor`] si no hay sesión, la función no está expuesta o la respuesta no se
    /// entiende.
    fn leer(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor>;

    /// La escritura, exactamente una vez por confirmación.
    ///
    /// # Errors
    ///
    /// [`FalloProveedor`] con [`ClaseFallo::Incierto`] si el envío pudo ocurrir y no hay respuesta
    /// que lo aclare. El motor **no** reintenta en ese caso.
    fn escribir(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor>;

    /// Sube el conjunto verificado y guarda la entrega, **una sola vez** por confirmación.
    ///
    /// Moodle no tiene una llamada que haga esto de una vez: hay que reservar un área de borrador
    /// (`core_files_get_unused_draft_itemid`), subir cada fichero (`core_files_upload`) y guardar
    /// la entrega (`mod_assign_save_submission`). Esa secuencia es del proveedor, no del motor, y
    /// por eso es un método aparte: el motor lo llama una vez, no reintenta nunca y, si la
    /// implementación no sabe si terminó, responde [`ClaseFallo::Incierto`] y el resultado queda
    /// como desconocido. La implementación **tiene** que parar en el primer fallo y no repetir
    /// pasos: un borrador a medias no es una entrega, y dos subidas son dos ficheros.
    ///
    /// Por defecto no está disponible: un transporte que no sube archivos lo dice así y no se
    /// envía nada.
    ///
    /// # Errors
    ///
    /// [`FalloProveedor`] si no se pudo empezar, si Moodle rechazó la subida, o si pudo aplicarse
    /// sin respuesta interpretable.
    fn entregar(&self, entrega: &EntregaArchivos) -> Result<Value, FalloProveedor> {
        let _ = entrega;
        Err(FalloProveedor::nuevo(
            ClaseFallo::NoDisponible,
            "Este transporte no sabe subir archivos de entrega; no se envió nada.",
        ))
    }
}

/// El proveedor que envuelve el transporte del agente 3.
#[derive(Debug)]
pub struct SobreTransporte<T> {
    transporte: T,
    generacion: Mutex<Option<(i64, u64)>>,
}

impl<T: TransporteCampus> SobreTransporte<T> {
    /// Envuelve un transporte del Campus.
    pub fn nuevo(transporte: T) -> Self {
        Self {
            transporte,
            generacion: Mutex::new(None),
        }
    }

    fn generacion(&self) -> MutexGuard<'_, Option<(i64, u64)>> {
        self.generacion
            .lock()
            .expect("el contador de generación no se envenena")
    }
}

impl<T: TransporteCampus> ProveedorEscrituras for SobreTransporte<T> {
    fn identidad(&self) -> Result<IdentidadSesion, FalloProveedor> {
        let Identidad { user_id } = self.transporte.identidad().map_err(traducir)?;
        if user_id <= 0 {
            return Err(FalloProveedor::nuevo(
                ClaseFallo::SinSesion,
                "Moodle no devolvió una identidad válida.",
            ));
        }
        let mut generacion = self.generacion();
        let actual = match *generacion {
            None => 1,
            Some((anterior, valor)) if anterior == user_id => valor,
            Some((_, valor)) => valor.saturating_add(1),
        };
        *generacion = Some((user_id, actual));
        Ok(IdentidadSesion {
            user_id,
            generacion: actual,
        })
    }

    fn leer(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor> {
        self.transporte
            .invocar(funcion, argumentos)
            .map_err(traducir)
    }

    fn escribir(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor> {
        self.transporte
            .invocar(funcion, argumentos)
            .map_err(traducir)
    }
}

fn traducir(error: TransporteError) -> FalloProveedor {
    match error {
        TransporteError::SinSesion => FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.",
        ),
        // La credencial existe y el Campus la rechaza: tampoco salió nada, así que el token se puede
        // volver a usar. Es `SinSesion` para el modelo de confirmación —reconectar lo arregla— pero el
        // texto lo distingue, que es lo que necesita quien lo lee.
        TransporteError::FuncionNoDisponible { funcion } => FalloProveedor::nuevo(
            ClaseFallo::NoDisponible,
            format!("Moodle no expuso la función {funcion}."),
        ),
        TransporteError::IdentidadInvalida => FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "Moodle no devolvió una identidad válida.",
        ),
        TransporteError::Protocolo(detalle) => FalloProveedor::nuevo(ClaseFallo::Incierto, detalle),
        // La política de destinos rechaza la URL **antes** de construir la petición: nada salió de
        // aquí, y por eso el token se puede volver a usar sin miedo a duplicar el efecto.
        TransporteError::DestinoNoPermitido => FalloProveedor::nuevo(
            ClaseFallo::Rechazado,
            "La URL del Campus no pasa la política de destinos: no se envió nada.",
        ),
        TransporteError::CredencialRechazada => FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "La credencial del Campus Virtual no es válida o ha caducado. Ejecuta de nuevo \
             `mcp-usc login` o configura un token válido.",
        ),
        TransporteError::SesionCaducada => FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "La sesión del Campus Virtual ha caducado. Ejecuta `mcp-usc login`.",
        ),
        // Un `401`/`403` es sesión, no red. Cualquier otro estado llegó después de enviar la
        // escritura, así que el efecto es incierto y no se reintenta.
        TransporteError::Http { estado } => match estado {
            401 | 403 => FalloProveedor::nuevo(
                ClaseFallo::SinSesion,
                "La sesión del Campus Virtual ha caducado. Ejecuta `mcp-usc login`.",
            ),
            _ => FalloProveedor::nuevo(
                ClaseFallo::Incierto,
                format!("El Campus Virtual devolvió un error HTTP {estado}."),
            ),
        },
        TransporteError::Red => FalloProveedor::nuevo(
            ClaseFallo::Incierto,
            "No se pudo conectar por HTTP con el Campus Virtual.",
        ),
        TransporteError::RespuestaDemasiadoGrande => FalloProveedor::nuevo(
            ClaseFallo::Incierto,
            "La respuesta supera el límite de bytes configurado.",
        ),
        TransporteError::Configuracion(detalle) => {
            FalloProveedor::nuevo(ClaseFallo::Rechazado, detalle)
        }
        // La sesión cambió con la escritura en el aire: la respuesta se descartó y no se sabe si el
        // Campus la aplicó, así que el efecto es incierto y no se reintenta a ciegas.
        TransporteError::GeneracionCambiada => FalloProveedor::nuevo(
            ClaseFallo::Incierto,
            "La sesión cambió mientras se escribía: no se sabe si el Campus aplicó la operación.",
        ),
    }
}

/// Una cuenta de mentira con sus respuestas y sus acuses.
#[derive(Debug, Clone, Default)]
pub struct CuentaSimulada {
    /// El `userid` que devuelve `core_webservice_get_site_info`.
    pub user_id: i64,
    /// Lo que contesta cada función de lectura.
    pub lecturas: BTreeMap<String, Value>,
    /// Lo que contesta cada función de escritura.
    pub escrituras: BTreeMap<String, Value>,
}

/// Una llamada de escritura que llegó al proveedor, para poder contarla en las pruebas.
#[derive(Debug, Clone, PartialEq)]
pub struct Escritura {
    /// La función webservice invocada.
    pub funcion: String,
    /// Los argumentos exactos.
    pub argumentos: Value,
}

#[derive(Debug)]
struct EstadoSimulado {
    cuenta: String,
    generacion: u64,
    cuentas: BTreeMap<String, CuentaSimulada>,
    intentos: Vec<Escritura>,
    fallos_lectura: VecDeque<ClaseFallo>,
    fallos_escritura: VecDeque<ClaseFallo>,
}

/// Un Campus de mentira, con dos cuentas y guion de fallos.
#[derive(Debug)]
pub struct Simulado {
    estado: Mutex<EstadoSimulado>,
}

impl Simulado {
    /// Carga un guion en JSON.
    ///
    /// Forma del fichero: `{"cuenta_inicial": "ada", "cuentas": {"ada": {"user_id": 4242,
    /// "lecturas": {...}, "escrituras": {...}}}}`. Ver `fixtures/moodle_simulado.json`.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si el JSON no tiene esa forma o la cuenta inicial no existe.
    pub fn desde_json(texto: &str) -> Result<Self, ErrorEscritura> {
        let raiz: Value = serde_json::from_str(texto).map_err(|error| {
            ErrorEscritura::Peticion(format!("guion simulado ilegible: {error}"))
        })?;
        let cuenta_inicial = raiz
            .get("cuenta_inicial")
            .and_then(Value::as_str)
            .ok_or_else(|| ErrorEscritura::Peticion("falta cuenta_inicial".to_owned()))?;
        let cuentas = raiz
            .get("cuentas")
            .and_then(Value::as_object)
            .ok_or_else(|| ErrorEscritura::Peticion("faltan cuentas".to_owned()))?;
        let mut mapa = BTreeMap::new();
        for (nombre, datos) in cuentas {
            let user_id = datos
                .get("user_id")
                .and_then(Value::as_i64)
                .ok_or_else(|| {
                    ErrorEscritura::Peticion(format!("la cuenta {nombre} no tiene user_id"))
                })?;
            mapa.insert(
                nombre.clone(),
                CuentaSimulada {
                    user_id,
                    lecturas: mapa_de(datos.get("lecturas"))?,
                    escrituras: mapa_de(datos.get("escrituras"))?,
                },
            );
        }
        if !mapa.contains_key(cuenta_inicial) {
            return Err(ErrorEscritura::Peticion(format!(
                "la cuenta inicial {cuenta_inicial} no está en el guion"
            )));
        }
        Ok(Self {
            estado: Mutex::new(EstadoSimulado {
                cuenta: cuenta_inicial.to_owned(),
                generacion: 1,
                cuentas: mapa,
                intentos: Vec::new(),
                fallos_lectura: VecDeque::new(),
                fallos_escritura: VecDeque::new(),
            }),
        })
    }

    /// El nombre de la cuenta simulada activa.
    #[must_use]
    pub fn cuenta(&self) -> String {
        self.estado().cuenta.clone()
    }

    /// Cambia de cuenta y sube la generación, como un `login` distinto.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si esa cuenta no está en el guion.
    pub fn cambiar_cuenta(&self, nombre: &str) -> Result<(), ErrorEscritura> {
        let mut estado = self.estado();
        if !estado.cuentas.contains_key(nombre) {
            return Err(ErrorEscritura::Peticion(format!(
                "la cuenta {nombre} no está en el guion"
            )));
        }
        nombre.clone_into(&mut estado.cuenta);
        estado.generacion = estado.generacion.saturating_add(1);
        Ok(())
    }

    /// Cambia lo que contesta una lectura de la cuenta activa, para simular que Moodle cambió.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si la cuenta no existe (no debería pasar).
    pub fn fijar_lectura(&self, funcion: &str, valor: Value) -> Result<(), ErrorEscritura> {
        let mut estado = self.estado();
        let activa = estado.cuenta.clone();
        let cuenta = estado
            .cuentas
            .get_mut(&activa)
            .ok_or_else(|| ErrorEscritura::Peticion("cuenta simulada inexistente".to_owned()))?;
        cuenta.lecturas.insert(funcion.to_owned(), valor);
        Ok(())
    }

    /// Programa un fallo para la siguiente lectura.
    pub fn fallo_de_lectura(&self, clase: ClaseFallo) {
        self.estado().fallos_lectura.push_back(clase);
    }

    /// Programa un fallo para la siguiente escritura.
    pub fn fallo_de_escritura(&self, clase: ClaseFallo) {
        self.estado().fallos_escritura.push_back(clase);
    }

    /// Las escrituras que llegaron al proveedor, en orden.
    #[must_use]
    pub fn intentos(&self) -> Vec<Escritura> {
        self.estado().intentos.clone()
    }

    /// Cuántas escrituras llegaron al proveedor.
    #[must_use]
    pub fn escrituras(&self) -> usize {
        self.estado().intentos.len()
    }

    fn estado(&self) -> MutexGuard<'_, EstadoSimulado> {
        self.estado
            .lock()
            .expect("el proveedor simulado no se envenena")
    }
}

impl ProveedorEscrituras for Simulado {
    fn identidad(&self) -> Result<IdentidadSesion, FalloProveedor> {
        let estado = self.estado();
        let cuenta = estado.cuentas.get(&estado.cuenta).ok_or_else(|| {
            FalloProveedor::nuevo(ClaseFallo::SinSesion, "no hay una cuenta simulada activa")
        })?;
        Ok(IdentidadSesion {
            user_id: cuenta.user_id,
            generacion: estado.generacion,
        })
    }

    fn leer(&self, funcion: &str, _argumentos: &Value) -> Result<Value, FalloProveedor> {
        let mut estado = self.estado();
        if let Some(clase) = estado.fallos_lectura.pop_front() {
            return Err(FalloProveedor::nuevo(clase, "fallo simulado de lectura"));
        }
        let cuenta = estado.cuentas.get(&estado.cuenta).ok_or_else(|| {
            FalloProveedor::nuevo(ClaseFallo::SinSesion, "no hay una cuenta simulada activa")
        })?;
        cuenta.lecturas.get(funcion).cloned().ok_or_else(|| {
            FalloProveedor::nuevo(
                ClaseFallo::NoDisponible,
                format!("Moodle no expuso la función {funcion}."),
            )
        })
    }

    fn escribir(&self, funcion: &str, argumentos: &Value) -> Result<Value, FalloProveedor> {
        let mut estado = self.estado();
        estado.intentos.push(Escritura {
            funcion: funcion.to_owned(),
            argumentos: argumentos.clone(),
        });
        if let Some(clase) = estado.fallos_escritura.pop_front() {
            return Err(FalloProveedor::nuevo(clase, "fallo simulado de escritura"));
        }
        let cuenta = estado.cuentas.get(&estado.cuenta).ok_or_else(|| {
            FalloProveedor::nuevo(ClaseFallo::SinSesion, "no hay una cuenta simulada activa")
        })?;
        cuenta.escrituras.get(funcion).cloned().ok_or_else(|| {
            FalloProveedor::nuevo(
                ClaseFallo::NoDisponible,
                format!("Moodle no expuso la función {funcion}."),
            )
        })
    }

    fn entregar(&self, entrega: &EntregaArchivos) -> Result<Value, FalloProveedor> {
        let mut estado = self.estado();
        // Una entrada de intento por operación: el motor llama una sola vez y así se puede contar.
        estado.intentos.push(Escritura {
            funcion: "mod_assign_save_submission".to_owned(),
            argumentos: json!({
                "assignmentid": entrega.assignment_id(),
                "files": entrega
                    .archivos()
                    .iter()
                    .map(|archivo| archivo.adjunto().json())
                    .collect::<Vec<Value>>(),
            }),
        });
        if let Some(clase) = estado.fallos_escritura.pop_front() {
            return Err(FalloProveedor::nuevo(clase, "fallo simulado de escritura"));
        }
        let cuenta = estado.cuentas.get(&estado.cuenta).ok_or_else(|| {
            FalloProveedor::nuevo(ClaseFallo::SinSesion, "no hay una cuenta simulada activa")
        })?;
        cuenta
            .escrituras
            .get("mod_assign_save_submission")
            .cloned()
            .ok_or_else(|| {
                FalloProveedor::nuevo(
                    ClaseFallo::NoDisponible,
                    "Moodle no expuso la función mod_assign_save_submission.".to_owned(),
                )
            })
    }
}

/// Un proveedor que no contesta nada, para probar el camino sin sesión.
#[derive(Debug, Clone, Copy, Default)]
pub struct SinSesion;

impl ProveedorEscrituras for SinSesion {
    fn identidad(&self) -> Result<IdentidadSesion, FalloProveedor> {
        Err(FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.",
        ))
    }

    fn leer(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, FalloProveedor> {
        Err(FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.",
        ))
    }

    fn escribir(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, FalloProveedor> {
        Err(FalloProveedor::nuevo(
            ClaseFallo::SinSesion,
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`.",
        ))
    }
}

/// El guion simulado que trae el crate compilado dentro.
pub const GUION_SIMULADO: &str = include_str!("../fixtures/moodle_simulado.json");

/// El proveedor simulado con el guion del crate.
///
/// # Panics
///
/// Si el guion empaquetado no parsea. Es un `include_str!`: si está roto, la prueba de empaquetado
/// lo dice antes de que nadie lo ejecute.
#[must_use]
pub fn simulado_del_crate() -> Simulado {
    Simulado::desde_json(GUION_SIMULADO).expect("el guion simulado del crate parsea")
}

fn mapa_de(valor: Option<&Value>) -> Result<BTreeMap<String, Value>, ErrorEscritura> {
    match valor {
        None => Ok(BTreeMap::new()),
        Some(Value::Object(mapa)) => Ok(mapa
            .iter()
            .map(|(clave, valor)| (clave.clone(), valor.clone()))
            .collect()),
        Some(_) => Err(ErrorEscritura::Peticion(
            "lecturas y escrituras del guion tienen que ser objetos".to_owned(),
        )),
    }
}
