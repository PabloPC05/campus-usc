//! Dónde vive la credencial del Campus: el llavero del sistema o, si no hay, un archivo privado.
//!
//! Port de `campus_usc_core.credentials` (#34) con las mejoras de #40. Dos almacenes, un valor, y
//! una regla para cuando no coinciden:
//!
//! * Con un llavero utilizable (macOS, Windows, un Linux de escritorio) el valor va allí.
//! * Sin llavero (un servidor, una VM por SSH, un GNOME Keyring bloqueado) el valor va a un
//!   archivo privado: 0600 dentro de una carpeta 0700, bajo la configuración del usuario. Esto
//!   solo pasa si la política lo permite —[`politica_desde`]—, y de serie **no** lo permite: la
//!   instalación normal falla cerrada en vez de escribir una credencial en claro.
//!
//! El caso interesante es un equipo que no tenía llavero y luego lo tiene: el archivo guarda una
//! sesión obtenida **después** de la última escritura del llavero, y leer el llavero primero
//! contestaría con una cookie caducada para siempre («la sesión caducó» justo después de entrar).
//! Por eso el archivo anota **cuándo** se escribió cada valor, y un valor del archivo más nuevo se
//! usa y se migra al llavero. Un archivo de antes de esa contabilidad (sin marca) nunca gana: el
//! llavero es el almacén primario y una edad desconocida no es prueba de ser más nuevo.
//!
//! Dos escritores, un archivo. Leer y reescribir el archivo privado (y el de marcas, que solo
//! tiene números) se hace con un cerrojo en la misma carpeta, así que dos `campus entrar` a la vez
//! no pierden la segunda escritura. El cerrojo **no** se tiene durante una llamada al llavero:
//! desbloquearlo puede esperar a una persona, y bloquear la otra ventana ese rato sería peor que
//! la carrera. Lo que el cerrojo no cubre, dicho entero: el llavero mismo (no hay
//! comparar-y-cambiar portable, y hay una sola entrada —la sesión—, así que la ventana está entre
//! dos inicios de sesión) y, si el cerrojo no se consigue en cinco segundos, se escribe igual:
//! fallar al guardar una sesión que se acaba de obtener es peor que una actualización perdida, y
//! es exactamente lo que pasaba antes de que hubiera cerrojo.
//!
//! Nada del valor se registra, se devuelve en un error ni se escribe fuera de esos dos sitios.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::PoisonError;

use serde_json::{Map, Value, json};

use crate::archivo::{escribir_privado, expandir_inicio};
use crate::cerrojo::Cerrojo;
use crate::llavero::LlaveroSistema;
use crate::reloj::{Reloj, RelojSistema};
use crate::secreto::Secreto;

/// El nombre del servicio en el llavero del sistema, igual que en el oráculo.
pub const SERVICIO: &str = "mcp-usc";

/// El nombre de la credencial de la sesión del Campus, igual que en el oráculo.
pub const CLAVE_SESION: &str = "moodle-session";

/// La variable de entorno que el oráculo acepta para una sesión sin llavero.
pub const VARIABLE_SESION: &str = "USC_MOODLE_SESSION";

/// Dónde se guarda el archivo privado cuando no hay llavero.
pub const VARIABLE_ARCHIVO: &str = "USC_CREDENTIALS_FILE";

/// La variable de entorno que decide la política: `optional` (o `file`, `0`, …) vuelve a permitir
/// el archivo privado; ausente, `required` o cualquier otra cosa dejan el llavero o nada.
pub const VARIABLE_LLAVERO: &str = "USC_CREDENTIALS_KEYRING";

/// El valor de [`VARIABLE_LLAVERO`] que **apaga** el llavero del sistema: la credencial va al
/// archivo privado y a ningún otro sitio.
///
/// Existe por dos casos concretos y por ninguno más: una máquina que no tiene llavero (un servidor,
/// una VM por SSH) y las pruebas del repositorio, que no pueden leer ni escribir el almacén del
/// sistema de quien las lanza. El llavero es **uno solo para todo el equipo**, así que usarlo en una
/// prueba no solo toca lo que no es suyo: deja de haber aislamiento entre pruebas, porque la sesión
/// que guarda una aparece en la siguiente. La política de serie no cambia: sin variable, el llavero
/// o nada.
pub const VALOR_SIN_LLAVERO: &str = "ninguno";

/// La versión del formato de los dos archivos; la misma que escribió #34.
pub const FORMATO: i64 = 2;

/// El texto de #40 cuando esta instalación no puede usar ningún llavero.
pub const TEXTO_SIN_LLAVERO: &str = "Esta instalación guarda la sesión del Campus solo en el llavero del sistema y el llavero no se puede usar en este equipo: no se ha leído nada y no se ha guardado nada. Desbloquea el llavero del sistema (en Linux, entra en el escritorio con el llavero abierto) y vuelve a entrar con «campus entrar».";

/// El texto de #40 cuando la única copia está donde esta instalación no mira.
pub const TEXTO_SOLO_ARCHIVO: &str = "La sesión del Campus está en el archivo privado de credenciales y esta instalación solo lee el llavero del sistema: no se ha usado esa copia y no se ha guardado nada. Bórrala con «campus salir» y vuelve a entrar con «campus entrar» y el llavero disponible.";

/// Segundos tras los que un cerrojo de la carpeta se considera abandonado.
const CERROJO_ESTANCAMIENTO: f64 = 30.0;

/// Segundos que se espera el cerrojo de la carpeta antes de escribir de todas formas.
const CERROJO_ESPERA: f64 = 5.0;

/// De dónde sale un valor, para que una interfaz lo diga sin leerlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origen {
    /// El llavero del sistema.
    Llavero,
    /// El archivo privado de la carpeta de configuración.
    Archivo,
    /// Una variable de entorno (`USC_MOODLE_SESSION`).
    Entorno,
    /// La petición en curso, inyectada por quien llama.
    Peticion,
    /// No hay nada guardado.
    Ninguno,
}

impl Origen {
    /// El nombre del contrato JSON (`keyring`, `private_file`, …), el mismo que el oráculo.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Llavero => "keyring",
            Self::Archivo => "private_file",
            Self::Entorno => "environment",
            Self::Peticion => "request",
            Self::Ninguno => "none",
        }
    }
}

/// Qué se hace cuando el llavero no se puede usar.
///
/// # Una divergencia deliberada con el oráculo (#40)
///
/// En el oráculo #40 el valor por defecto era el archivo privado y el llavero se pedía con
/// `USC_CREDENTIALS_KEYRING=required`. Aquí es al revés: [`Politica::SoloLlavero`] es la política
/// de serie y [`Politica::Consistente`] hay que pedirla explícitamente (`optional`, `file`, …).
///
/// El motivo es la distribución de escritorio. Una credencial de sesión en un archivo en claro,
/// aunque sea 0600 dentro de una carpeta 0700, sobrevive a los respaldos, a un `rsync` a otra
/// máquina y a cualquier copia de la carpeta de configuración; el llavero del sistema la custodia
/// el sistema operativo, con su bloqueo y su cuenta. Así que la instalación normal no escribe
/// texto plano **nunca**: si no hay llavero, se falla cerrado con el texto de [`TEXTO_SIN_LLAVERO`]
/// y se le dice a la persona qué hacer. Quien de verdad quiera el archivo —un servidor sin llavero,
/// una prueba manual— lo pide, y entonces sí se comporta como #40.
///
/// Un valor que no se reconozca no cambia nada: ver [`politica_desde`]. Y [`VALOR_SIN_LLAVERO`]
/// apaga el llavero del sistema en vez de caer a él: el archivo privado y nada más, que es lo que
/// piden una máquina sin llavero y las pruebas del repositorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Politica {
    /// La de siempre: se cae al archivo privado (#34). Hay que pedirla.
    Consistente,
    /// La de la distribución de escritorio, y la de serie: el llavero o nada (#40).
    SoloLlavero,
}

/// Por qué un llavero no contesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LlaveroError {
    /// No hay llavero en este equipo, o el que hay no se puede abrir.
    #[error("el llavero «{plataforma}» no está disponible: {motivo}")]
    NoDisponible {
        /// Qué llavero se intentó.
        plataforma: &'static str,
        /// Por qué no se puede usar.
        motivo: &'static str,
    },
    /// El llavero existe y falló al leer, escribir o borrar.
    #[error("el llavero del sistema falló")]
    Fallo,
}

/// Lo que este crate necesita de un llavero: tres operaciones y un nombre.
///
/// El trait existe para que las pruebas usen un llavero de mentira ([`LlaveroMemoria`], o
/// [`LlaveroBloqueado`] cuando lo que se quiere reproducir es que no hay ninguno) y para que el
/// llavero de verdad se pueda enchufar sin tocar nada más: el de este binario es
/// [`crate::llavero::LlaveroSistema`].
pub trait Llavero: Send + Sync {
    /// Cómo se llama esta plataforma, para un mensaje que se lee.
    fn plataforma(&self) -> &'static str;

    /// El valor guardado, si hay uno.
    fn leer(&self, servicio: &str, nombre: &str) -> Result<Option<String>, LlaveroError>;

    /// Guarda el valor, sustituyendo el anterior.
    fn escribir(&self, servicio: &str, nombre: &str, valor: &str) -> Result<(), LlaveroError>;

    /// Borra el valor; borrar lo que no está no es un fallo.
    fn borrar(&self, servicio: &str, nombre: &str) -> Result<(), LlaveroError>;
}

/// Un llavero que no hay: el doble de pruebas de «este equipo no tiene llavero».
///
/// No es lo que usa el binario —[`Almacen::desde_entorno`] enchufa
/// [`crate::llavero::LlaveroSistema`], el llavero de verdad—, sino el doble con el que se reproduce
/// el caso de un servidor, de una VM por SSH o de un escritorio con el llavero bloqueado: las tres
/// operaciones fallan con [`LlaveroError::NoDisponible`] y la política
/// [`Politica::SoloLlavero`] convierte ese fallo en el texto de #40 en vez de escribir la sesión en
/// texto plano. Es el llavero que nunca miente: no guarda nada.
#[derive(Debug, Clone, Copy, Default)]
pub struct LlaveroBloqueado;

impl LlaveroBloqueado {
    /// El doble de «no hay llavero».
    #[must_use]
    pub fn nuevo() -> Self {
        Self
    }

    /// El nombre del llavero que le toca a este sistema operativo.
    ///
    /// Es el mismo que diría [`crate::llavero::Backend::nombre`], y se delega para que la lista de
    /// plataformas esté escrita una sola vez.
    #[must_use]
    pub fn plataforma_de_sistema() -> &'static str {
        crate::llavero::Backend::de_sistema().nombre()
    }
}

impl Llavero for LlaveroBloqueado {
    fn plataforma(&self) -> &'static str {
        Self::plataforma_de_sistema()
    }

    fn leer(&self, _servicio: &str, _nombre: &str) -> Result<Option<String>, LlaveroError> {
        Err(LlaveroError::NoDisponible {
            plataforma: Self::plataforma_de_sistema(),
            motivo: MOTIVO_BLOQUEADO,
        })
    }

    fn escribir(&self, _servicio: &str, _nombre: &str, _valor: &str) -> Result<(), LlaveroError> {
        Err(LlaveroError::NoDisponible {
            plataforma: Self::plataforma_de_sistema(),
            motivo: MOTIVO_BLOQUEADO,
        })
    }

    fn borrar(&self, _servicio: &str, _nombre: &str) -> Result<(), LlaveroError> {
        Err(LlaveroError::NoDisponible {
            plataforma: Self::plataforma_de_sistema(),
            motivo: MOTIVO_BLOQUEADO,
        })
    }
}

/// Por qué el doble de pruebas de «no hay llavero» no contesta. Se lee en un mensaje.
const MOTIVO_BLOQUEADO: &str =
    "este equipo no tiene llavero del sistema: lo dice un doble de pruebas, que no guarda nada";

/// Un llavero en memoria: para las pruebas y para una ventana que quiera funcionar sin llavero.
///
/// Se le puede quitar y devolver la disponibilidad ([`LlaveroMemoria::caer`],
/// [`LlaveroMemoria::recuperar`]) para reproducir el caso que documenta el módulo: un equipo sin
/// llavero al que le aparece uno.
pub struct LlaveroMemoria {
    valores: std::sync::Mutex<BTreeMap<String, String>>,
    disponible: std::sync::Mutex<bool>,
}

impl std::fmt::Debug for LlaveroMemoria {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("LlaveroMemoria")
            .field(
                "entradas",
                &self.valores.lock().map_or(0, |valores| valores.len()),
            )
            .finish_non_exhaustive()
    }
}

impl LlaveroMemoria {
    /// Un llavero que funciona.
    #[must_use]
    pub fn nuevo() -> Self {
        Self {
            valores: std::sync::Mutex::new(BTreeMap::new()),
            disponible: std::sync::Mutex::new(true),
        }
    }

    /// Un llavero que no está (un servidor, una VM por SSH, un escritorio sin sesión).
    #[must_use]
    pub fn no_disponible() -> Self {
        let llavero = Self::nuevo();
        llavero.caer();
        llavero
    }

    /// Deja de estar disponible, sin borrar lo que tenía.
    pub fn caer(&self) {
        *self
            .disponible
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = false;
    }

    /// Vuelve a estar disponible, con lo que tuviera.
    pub fn recuperar(&self) {
        *self
            .disponible
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
    }

    /// Lo que hay guardado en el llavero, solo para comprobar en una prueba que se migró.
    #[must_use]
    pub fn valor(&self, nombre: &str) -> Option<String> {
        self.valores
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(nombre)
            .cloned()
    }

    fn comprobar_disponibilidad(&self) -> Result<(), LlaveroError> {
        if *self
            .disponible
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            Ok(())
        } else {
            Err(LlaveroError::NoDisponible {
                plataforma: "memoria",
                motivo: "configurado como no disponible",
            })
        }
    }
}

impl Llavero for LlaveroMemoria {
    fn plataforma(&self) -> &'static str {
        "memoria"
    }

    fn leer(&self, _servicio: &str, nombre: &str) -> Result<Option<String>, LlaveroError> {
        self.comprobar_disponibilidad()?;
        Ok(self.valor(nombre))
    }

    fn escribir(&self, _servicio: &str, nombre: &str, valor: &str) -> Result<(), LlaveroError> {
        self.comprobar_disponibilidad()?;
        self.valores
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(nombre.to_owned(), valor.to_owned());
        Ok(())
    }

    fn borrar(&self, _servicio: &str, nombre: &str) -> Result<(), LlaveroError> {
        self.comprobar_disponibilidad()?;
        self.valores
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(nombre);
        Ok(())
    }
}

/// Qué detalle de #40 se aplica cuando el llavero hace falta y no está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detalle {
    /// No se puede usar ningún llavero.
    SinLlavero,
    /// La sesión solo está en el archivo privado y esta instalación no lo lee.
    SoloEnArchivoPrivado,
}

impl std::fmt::Display for Detalle {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador.write_str(match self {
            Self::SinLlavero => TEXTO_SIN_LLAVERO,
            Self::SoloEnArchivoPrivado => TEXTO_SOLO_ARCHIVO,
        })
    }
}

/// Lo que puede fallar al usar el almacén.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ErrorAlmacen {
    /// El llavero existe y no dejó leer.
    #[error("No se pudo leer el almacén seguro de credenciales del sistema.")]
    NoSePudoLeer,
    /// El llavero existe y no dejó escribir.
    #[error("No se pudo escribir en el almacén seguro de credenciales del sistema.")]
    NoSePudoEscribir,
    /// El llavero existe y no dejó borrar.
    #[error("No se pudo borrar la credencial del almacén seguro del sistema.")]
    NoSePudoBorrar,
    /// No hay llavero y el archivo privado tampoco se pudo escribir.
    #[error("No hay llavero del sistema y no se pudo guardar el archivo privado.")]
    ArchivoPrivadoNoEscribible,
    /// La política de #40: el llavero o nada.
    #[error("{0}")]
    LlaveroNoDisponible(Detalle),
    /// Se intentó guardar nada.
    #[error("No se puede guardar una credencial vacía.")]
    CredencialVacia,
}

impl ErrorAlmacen {
    /// Un código estable y sin secretos, para que una interfaz lo traduzca ella misma.
    #[must_use]
    pub fn codigo(self) -> &'static str {
        match self {
            Self::NoSePudoLeer
            | Self::NoSePudoEscribir
            | Self::NoSePudoBorrar
            | Self::ArchivoPrivadoNoEscribible => "credential_store_unavailable",
            Self::LlaveroNoDisponible(_) => "keyring_unavailable",
            Self::CredencialVacia => "credential_empty",
        }
    }

    /// El error como lo lee una interfaz: `{"code", "message"}`, el contrato de #40.
    #[must_use]
    pub fn como_json(self) -> Value {
        json!({ "code": self.codigo(), "message": self.to_string() })
    }
}

/// Un almacén de credenciales: un llavero y, si la política lo permite, un archivo privado.
pub struct Almacen {
    servicio: String,
    llavero: Arc<dyn Llavero>,
    politica: Politica,
    archivo: Option<PathBuf>,
    reloj: Arc<dyn Reloj>,
}

impl std::fmt::Debug for Almacen {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Almacen")
            .field("servicio", &self.servicio)
            .field("llavero", &self.llavero.plataforma())
            .field("politica", &self.politica)
            .field("archivo", &self.archivo)
            .finish_non_exhaustive()
    }
}

impl Almacen {
    /// El almacén que describe el entorno: el llavero del sistema, archivo por defecto y política.
    ///
    /// Con [`VALOR_SIN_LLAVERO`] puesto, el llavero es [`LlaveroBloqueado`] y la política vuelve a
    /// [`Politica::Consistente`]: la credencial va al archivo privado y nada más, sin tocar el
    /// almacén del sistema.
    #[must_use]
    pub fn desde_entorno() -> Self {
        let pedida = std::env::var(VARIABLE_LLAVERO).ok();
        Self {
            servicio: SERVICIO.to_owned(),
            llavero: if pide_sin_llavero(pedida.as_deref()) {
                Arc::new(LlaveroBloqueado::nuevo())
            } else {
                Arc::new(LlaveroSistema::nuevo())
            },
            politica: politica_desde(pedida.as_deref()),
            archivo: ruta_archivo_privado(),
            reloj: Arc::new(RelojSistema),
        }
    }

    /// El mismo almacén, con otro llavero: lo que usan las pruebas y el integrador.
    #[must_use]
    pub fn con_llavero(llavero: Arc<dyn Llavero>) -> Self {
        Self {
            llavero,
            ..Self::desde_entorno()
        }
    }

    /// Un almacén con todo puesto a mano.
    #[must_use]
    pub fn nuevo(
        llavero: Arc<dyn Llavero>,
        politica: Politica,
        archivo: Option<PathBuf>,
        reloj: Arc<dyn Reloj>,
    ) -> Self {
        Self {
            servicio: SERVICIO.to_owned(),
            llavero,
            politica,
            archivo,
            reloj,
        }
    }

    /// El nombre del servicio en el llavero.
    #[must_use]
    pub fn servicio(&self) -> &str {
        &self.servicio
    }

    /// La política en vigor.
    #[must_use]
    pub fn politica(&self) -> Politica {
        self.politica
    }

    /// El llavero que se está usando.
    #[must_use]
    pub fn llavero(&self) -> &dyn Llavero {
        self.llavero.as_ref()
    }

    /// Dónde está el archivo privado, si este equipo tiene carpeta de configuración.
    #[must_use]
    pub fn ruta_archivo(&self) -> Option<&Path> {
        self.archivo.as_deref()
    }

    /// El valor guardado, si hay uno.
    ///
    /// # Errors
    ///
    /// [`ErrorAlmacen`] cuando el llavero falla (no cuando no existe: eso es la caída al archivo)
    /// o cuando la política es [`Politica::SoloLlavero`] y el llavero no se puede usar.
    pub fn leer(&self, nombre: &str) -> Result<Option<Secreto>, ErrorAlmacen> {
        self.leer_con_peticion(nombre, None)
    }

    /// Igual que [`Almacen::leer`], con la credencial de la petición en curso primero.
    ///
    /// La petición manda: si quien llama trae la sesión de esta petición concreta (un servidor
    /// multiusuario, una prueba), no se lee nada del disco.
    ///
    /// # Errors
    ///
    /// Las mismas que [`Almacen::leer`].
    pub fn leer_con_peticion(
        &self,
        nombre: &str,
        peticion: Option<&str>,
    ) -> Result<Option<Secreto>, ErrorAlmacen> {
        if let Some(valor) = peticion.filter(|valor| !valor.is_empty()) {
            return Ok(Some(Secreto::nuevo(valor)));
        }
        if let Some(valor) = variable_de_entorno(nombre) {
            return Ok(Some(Secreto::nuevo(valor)));
        }
        if self.politica == Politica::SoloLlavero {
            return self.solo_llavero(nombre);
        }
        let del_archivo = self.del_archivo(nombre);
        match self.llavero.leer(&self.servicio, nombre) {
            Err(LlaveroError::NoDisponible { .. }) => {
                Ok(del_archivo.map(|(valor, _)| Secreto::nuevo(valor)))
            }
            Err(LlaveroError::Fallo) => Err(ErrorAlmacen::NoSePudoLeer),
            Ok(None) => match del_archivo {
                Some((valor, _)) => {
                    self.adoptar(nombre, &valor);
                    Ok(Some(Secreto::nuevo(valor)))
                }
                None => Ok(None),
            },
            Ok(Some(valor)) => match del_archivo {
                None => Ok(Some(Secreto::nuevo(valor))),
                Some((del_fichero, guardado)) => {
                    if del_fichero == valor {
                        // El mismo secreto en dos sitios es uno de más.
                        self.quitar_del_archivo(nombre);
                        return Ok(Some(Secreto::nuevo(valor)));
                    }
                    if self.archivo_es_mas_nuevo(nombre, guardado) {
                        // Una sesión obtenida mientras el llavero estaba caído.
                        self.adoptar(nombre, &del_fichero);
                        Ok(Some(Secreto::nuevo(del_fichero)))
                    } else {
                        // Una copia vieja o sin fecha: el llavero es el almacén primario.
                        self.quitar_del_archivo(nombre);
                        Ok(Some(Secreto::nuevo(valor)))
                    }
                }
            },
        }
    }

    /// De dónde saldría el valor, sin devolverlo.
    ///
    /// Nunca lanza y nunca lee el valor: es lo que una interfaz enseña como «guardada en el
    /// llavero» (o «en un archivo privado», o «en el entorno») para que una persona sepa qué
    /// quitará `campus salir` y qué no.
    #[must_use]
    pub fn donde(&self, nombre: &str) -> Origen {
        self.donde_con_peticion(nombre, None)
    }

    /// Igual que [`Almacen::donde`], con la credencial de la petición en curso primero.
    #[must_use]
    pub fn donde_con_peticion(&self, nombre: &str, peticion: Option<&str>) -> Origen {
        if peticion.is_some_and(|valor| !valor.is_empty()) {
            return Origen::Peticion;
        }
        if variable_de_entorno(nombre).is_some() {
            return Origen::Entorno;
        }
        if matches!(self.llavero.leer(&self.servicio, nombre), Ok(Some(_))) {
            return Origen::Llavero;
        }
        if self.del_archivo(nombre).is_some() {
            // Con `SoloLlavero` esto se dice igual: una copia en texto plano que esta instalación
            // no usa es justo lo que hay que enseñar, no disimular.
            return Origen::Archivo;
        }
        Origen::Ninguno
    }

    /// Guarda el valor en el llavero o, si no hay, en el archivo privado.
    ///
    /// # Errors
    ///
    /// [`ErrorAlmacen::CredencialVacia`] si el valor está vacío, y el error de llavero o de
    /// archivo que corresponda.
    pub fn guardar(&self, nombre: &str, valor: &str) -> Result<(), ErrorAlmacen> {
        // En blanco no es una credencial: guardarla sería dejar una sesión que nunca valdrá.
        if valor.trim().is_empty() {
            return Err(ErrorAlmacen::CredencialVacia);
        }
        if self.politica == Politica::SoloLlavero {
            self.llavero
                .escribir(&self.servicio, nombre, valor)
                .map_err(|_| ErrorAlmacen::LlaveroNoDisponible(Detalle::SinLlavero))?;
            // El archivo de marcas no tiene secretos y mantiene coherente «qué copia es más nueva».
            self.escribir_marca(nombre, Some(self.reloj.ahora()));
            return Ok(());
        }
        match self.llavero.escribir(&self.servicio, nombre, valor) {
            Ok(()) => {
                // Guardado en el llavero: la copia privada (si la había) es basura, y su marca no
                // puede hacerla parecer más nueva en la siguiente lectura.
                self.quitar_del_archivo(nombre);
                self.escribir_marca(nombre, Some(self.reloj.ahora()));
                Ok(())
            }
            Err(LlaveroError::NoDisponible { .. }) => self.guardar_en_archivo(nombre, valor),
            Err(LlaveroError::Fallo) => Err(ErrorAlmacen::NoSePudoEscribir),
        }
    }

    /// Borra el valor de los dos almacenes.
    ///
    /// Borra la copia en claro incluso con [`Politica::SoloLlavero`]: quitar texto plano siempre es
    /// seguro, y es lo que tiene que hacer `campus salir` para no dejar nada.
    ///
    /// # Errors
    ///
    /// [`ErrorAlmacen`] si el llavero existe y no dejó borrar.
    pub fn borrar(&self, nombre: &str) -> Result<(), ErrorAlmacen> {
        self.quitar_del_archivo(nombre);
        match self.llavero.borrar(&self.servicio, nombre) {
            Ok(()) => {
                self.escribir_marca(nombre, None);
                Ok(())
            }
            // Sin llavero no hay nada más que borrar: lo que hubiera estaba en el archivo.
            Err(LlaveroError::NoDisponible { .. }) => Ok(()),
            Err(LlaveroError::Fallo) => Err(ErrorAlmacen::NoSePudoBorrar),
        }
    }

    // --- la política estricta: el llavero del sistema, o nada -------------------------------

    /// El valor del llavero; el archivo privado no se lee para sacar el valor.
    fn solo_llavero(&self, nombre: &str) -> Result<Option<Secreto>, ErrorAlmacen> {
        match self.llavero.leer(&self.servicio, nombre) {
            Ok(Some(valor)) => Ok(Some(Secreto::nuevo(valor))),
            Ok(None) => {
                if self.hay_copia_en_claro(nombre) {
                    Err(ErrorAlmacen::LlaveroNoDisponible(
                        Detalle::SoloEnArchivoPrivado,
                    ))
                } else {
                    Ok(None)
                }
            }
            Err(_) => {
                // El llavero no se puede usar. Si además hay una copia en texto plano, eso es lo
                // primero que hay que decir: es la que se va a quedar ahí mintiendo.
                if self.hay_copia_en_claro(nombre) {
                    Err(ErrorAlmacen::LlaveroNoDisponible(
                        Detalle::SoloEnArchivoPrivado,
                    ))
                } else {
                    Err(ErrorAlmacen::LlaveroNoDisponible(Detalle::SinLlavero))
                }
            }
        }
    }

    /// Si el archivo privado tiene un valor para `nombre` (sin devolverlo).
    fn hay_copia_en_claro(&self, nombre: &str) -> bool {
        self.del_archivo(nombre).is_some()
    }

    // --- los dos archivos ------------------------------------------------------------------

    /// El valor y su marca de tiempo del archivo privado, si está.
    fn del_archivo(&self, nombre: &str) -> Option<(String, f64)> {
        self.leer_archivo().remove(nombre)
    }

    fn leer_archivo(&self) -> BTreeMap<String, (String, f64)> {
        let Some(ruta) = self.archivo.as_deref() else {
            return BTreeMap::new();
        };
        let Ok(texto) = fs::read_to_string(ruta) else {
            return BTreeMap::new();
        };
        let Ok(documento) = serde_json::from_str::<Value>(&texto) else {
            return BTreeMap::new();
        };
        interpretar_credenciales(&documento)
    }

    /// Escritura atómica 0600 del archivo privado. Presupone el cerrojo de la carpeta.
    fn escribir_archivo(&self, valores: &BTreeMap<String, (String, f64)>) -> std::io::Result<()> {
        let Some(ruta) = self.archivo.as_deref() else {
            return Err(std::io::Error::other("sin ruta de archivo privado"));
        };
        if valores.is_empty() {
            return match fs::remove_file(ruta) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            };
        }
        let items: Map<String, Value> = valores
            .iter()
            .map(|(nombre, (valor, guardado))| {
                (
                    nombre.clone(),
                    json!({ "value": valor, "saved_at": guardado }),
                )
            })
            .collect();
        let documento = json!({ "v": FORMATO, "items": items });
        escribir_privado(ruta, &documento.to_string())
    }

    fn guardar_en_archivo(&self, nombre: &str, valor: &str) -> Result<(), ErrorAlmacen> {
        let _cerrojo = self.cerrojo();
        let mut valores = self.leer_archivo();
        valores.insert(nombre.to_owned(), (valor.to_owned(), self.reloj.ahora()));
        self.escribir_archivo(&valores)
            .map_err(|_| ErrorAlmacen::ArchivoPrivadoNoEscribible)
    }

    fn quitar_del_archivo(&self, nombre: &str) {
        let _cerrojo = self.cerrojo();
        let mut valores = self.leer_archivo();
        if valores.remove(nombre).is_none() {
            return;
        }
        let _ = self.escribir_archivo(&valores);
    }

    fn leer_marcas(&self) -> BTreeMap<String, f64> {
        let Some(ruta) = self.ruta_marcas() else {
            return BTreeMap::new();
        };
        let Ok(texto) = fs::read_to_string(ruta) else {
            return BTreeMap::new();
        };
        let Ok(documento) = serde_json::from_str::<Value>(&texto) else {
            return BTreeMap::new();
        };
        interpretar_marcas(&documento)
    }

    fn escribir_marca(&self, nombre: &str, guardado: Option<f64>) {
        let _cerrojo = self.cerrojo();
        let mut valores = self.leer_marcas();
        match guardado {
            Some(marca) => {
                valores.insert(nombre.to_owned(), marca);
            }
            None => {
                valores.remove(nombre);
            }
        }
        let Some(ruta) = self.ruta_marcas() else {
            return;
        };
        if valores.is_empty() {
            let _ = fs::remove_file(ruta);
            return;
        }
        let documento = json!({ "v": FORMATO, "keyring": valores });
        let _ = escribir_privado(&ruta, &documento.to_string());
    }

    /// Un valor más nuevo que el llavero se usa y se migra; uno sin fecha, nunca.
    fn archivo_es_mas_nuevo(&self, nombre: &str, guardado: f64) -> bool {
        if guardado <= 0.0 {
            return false; // del formato viejo: una edad desconocida no es prueba de ser más nuevo
        }
        guardado > self.leer_marcas().get(nombre).copied().unwrap_or(0.0)
    }

    /// Lleva un valor privado más nuevo al llavero y borra la copia privada.
    fn adoptar(&self, nombre: &str, valor: &str) {
        if self
            .llavero
            .escribir(&self.servicio, nombre, valor)
            .is_err()
        {
            return; // se queda legible donde está
        }
        self.escribir_marca(nombre, Some(self.reloj.ahora()));
        self.quitar_del_archivo(nombre);
    }

    fn ruta_marcas(&self) -> Option<PathBuf> {
        self.archivo
            .as_ref()
            .map(|ruta| ruta.with_file_name("credenciales-estado.json"))
    }

    fn cerrojo(&self) -> Option<crate::cerrojo::Tomado> {
        self.archivo.as_ref().map(|ruta| {
            Cerrojo::nueva(ruta_cerrojo(ruta))
                .con_limites(CERROJO_ESTANCAMIENTO, CERROJO_ESPERA)
                .tomar()
        })
    }
}

/// El cerrojo de una carpeta de credenciales: el mismo nombre para el archivo y las marcas.
#[must_use]
pub fn ruta_cerrojo(archivo: &Path) -> PathBuf {
    archivo.with_file_name(format!(
        "{}.lock",
        archivo.file_name().map_or("credenciales", |nombre| nombre
            .to_str()
            .unwrap_or("credenciales"))
    ))
}

/// La política que pide el entorno: por defecto, el llavero del sistema o nada.
#[must_use]
pub fn politica_desde_entorno() -> Politica {
    politica_desde(std::env::var(VARIABLE_LLAVERO).ok().as_deref())
}

/// La política que corresponde a un valor de [`VARIABLE_LLAVERO`] ya leído.
///
/// Solo baja a [`Politica::Consistente`] —el archivo privado vuelve a estar permitido— si el valor
/// dice explícitamente que se puede usar el archivo: `optional`, `opcional`, `file`, `archivo`,
/// `false` o `0`, sin distinguir mayúsculas ni espacios de alrededor.
///
/// `required`, `obligatorio`, la variable sin definir y **cualquier valor que no se reconozca**
/// dejan [`Politica::SoloLlavero`]. Una errata no puede degradar la política en silencio: se falla
/// cerrado, y el valor desconocido se comporta como la instalación normal.
///
/// Recibe el valor ya leído para poder probarse sin tocar el entorno del proceso.
#[must_use]
pub fn politica_desde(valor: Option<&str>) -> Politica {
    let pedida = valor.map(|valor| valor.trim().to_lowercase());
    match pedida.as_deref() {
        // `ninguno` y `none` son el opt-in de [`VALOR_SIN_LLAVERO`]: sin llavero del sistema, la
        // credencial va al archivo privado, que es lo único que queda.
        Some("optional" | "opcional" | "file" | "archivo" | "false" | "0" | "ninguno" | "none") => {
            Politica::Consistente
        }
        _ => Politica::SoloLlavero,
    }
}

/// Si el valor pedido apaga el llavero del sistema ([`VALOR_SIN_LLAVERO`], o su forma inglesa).
///
/// Recibe el valor ya leído para poder probarse sin tocar el entorno del proceso, igual que
/// [`politica_desde`].
#[must_use]
pub fn pide_sin_llavero(valor: Option<&str>) -> bool {
    matches!(
        valor.map(|valor| valor.trim().to_lowercase()).as_deref(),
        Some("ninguno" | "none")
    )
}

/// Dónde va el archivo privado: `USC_CREDENTIALS_FILE`, o la carpeta de configuración.
#[must_use]
pub fn ruta_archivo_privado() -> Option<PathBuf> {
    if let Some(elegida) = variable_no_vacia(VARIABLE_ARCHIVO) {
        return Some(expandir_inicio(&elegida));
    }
    Some(directorio_config()?.join("credenciales.json"))
}

/// La carpeta de configuración del programa, con el mismo criterio que `platformdirs` en el
/// oráculo (`appauthor=False`): `mcp-usc` y nada más.
#[must_use]
pub fn directorio_config() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|casa| {
            PathBuf::from(casa)
                .join("Library")
                .join("Application Support")
                .join("mcp-usc")
        })
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|datos| PathBuf::from(datos).join("mcp-usc"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|valor| !valor.is_empty()) {
            return Some(PathBuf::from(xdg).join("mcp-usc"));
        }
        std::env::var_os("HOME").map(|casa| PathBuf::from(casa).join(".config").join("mcp-usc"))
    }
}

/// La credencial que el entorno puede dar, si la hay y no está vacía.
fn variable_de_entorno(nombre: &str) -> Option<String> {
    if nombre != CLAVE_SESION {
        return None;
    }
    variable_no_vacia(VARIABLE_SESION)
}

/// Un valor de entorno que no esté vacío ni sea solo espacios.
fn variable_no_vacia(nombre: &str) -> Option<String> {
    let valor = std::env::var(nombre).ok()?;
    let limpio = valor.trim();
    if limpio.is_empty() {
        None
    } else {
        Some(limpio.to_owned())
    }
}

/// Lee `{"v": 2, "items": {nombre: {value, saved_at}}}` y el formato anterior, sin marcas.
fn interpretar_credenciales(documento: &Value) -> BTreeMap<String, (String, f64)> {
    let Some(objeto) = documento.as_object() else {
        return BTreeMap::new();
    };
    let version = objeto.get("v").and_then(Value::as_i64);
    if let (Some(FORMATO), Some(items)) = (version, objeto.get("items").and_then(Value::as_object))
    {
        let mut valores = BTreeMap::new();
        for (nombre, entrada) in items {
            let Some(valor) = entrada.get("value").and_then(Value::as_str) else {
                continue;
            };
            let guardado = entrada
                .get("saved_at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            valores.insert(nombre.clone(), (valor.to_owned(), guardado));
        }
        return valores;
    }
    // El formato anterior a las marcas de tiempo: legible, pero de edad desconocida.
    objeto
        .iter()
        .filter(|(nombre, valor)| {
            valor.is_string() && nombre.as_str() != "v" && nombre.as_str() != "items"
        })
        .map(|(nombre, valor)| {
            (
                nombre.clone(),
                (valor.as_str().unwrap_or_default().to_owned(), 0.0),
            )
        })
        .collect()
}

/// Lee `{"v": 2, "keyring": {nombre: marca}}`.
fn interpretar_marcas(documento: &Value) -> BTreeMap<String, f64> {
    documento
        .get("keyring")
        .and_then(Value::as_object)
        .map(|marcas| {
            marcas
                .iter()
                .filter_map(|(nombre, marca)| Some((nombre.clone(), marca.as_f64()?)))
                .collect()
        })
        .unwrap_or_default()
}
