//! Qué transporte usa el binario, decidido en un solo sitio.
//!
//! El piloto tiene tres modos y **no se eligen solos**:
//!
//! | `CAMPUS_USC_RS_VERTICAL` | `CAMPUS_USC_RS_FIXTURES` | Transporte | Qué contesta |
//! | --- | --- | --- | --- |
//! | ausente | encendido (`1`, `si`, `sí`, `true`, `yes`) | [`Sintetico`] | un Campus sintético compilado dentro del binario |
//! | ausente | ausente o cualquier otra cosa | [`SinCredencial`] | `SinSesion` en toda lectura del Campus |
//! | `pruebas` | lo que sea | HTTP de verdad, en bucle local | la lectura del curso autorizado, contra un Moodle de `127.0.0.1` |
//! | `1` (o cualquier otro encendido) | lo que sea | ninguno | **cerrado**, con el motivo escrito |
//!
//! El modo por defecto es el cerrado. Eso es deliberado: **no hay caída a datos sintéticos**. Un
//! cliente que se conecta a un binario sin la variable no puede confundir un Campus de mentira con
//! el suyo, porque no recibe ninguno de los dos: recibe el mismo error que da el oráculo cuando no
//! hay sesión.
//!
//! # El corte vertical, y por qué está cerrado
//!
//! `pruebas` es el corte vertical completo —lista blanca de cursos, sesión, transporte HTTP, guarda
//! de alcance y generación comprobada antes y después de la red— con **dos** cosas inyectadas: el
//! llavero es de memoria (con una sesión inventada) y el destino es `127.0.0.1`. No lee el llavero
//! de nadie, no tiene credenciales reales y no puede hablar con la USC ni con ningún otro sitio: la
//! política de destinos del modo de pruebas solo acepta `http://127.0.0.1`.
//!
//! Lo que **falta** para que sea una lectura real es lo único que este binario no tiene: un
//! proveedor de sesión oficial (la ventana de la USC). Por eso `CAMPUS_USC_RS_VERTICAL=1` no abre
//! nada: deja el binario cerrado y dice por qué. Cuando exista ese proveedor, el camino ya está
//! escrito y probado, y lo único que cambia es de dónde sale la sesión y qué destino se le pasa al
//! cliente.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use campus_auth::almacen::{Almacen, LlaveroMemoria, Politica};
use campus_auth::fuente::FuenteDelGestor;
use campus_auth::generacion::Generaciones;
use campus_auth::http::cliente::Configuracion;
use campus_auth::http::{ClienteHttp, PoliticaDestinos, TransporteHttp};
use campus_auth::reloj::{Reloj, RelojSistema};
use campus_auth::sesion::{
    Ambito, Consentimiento, Cuenta, Disponibilidad, ErrorAcceso, FlujoOficial, Gestor, Metodo,
    Peticion, SesionObtenida,
};
use campus_auth::sin_credencial::SinCredencial;
use campus_auth::sintetico::Sintetico;
use campus_auth::vigia::TransporteVigilado;
use campus_auth::{Identidad, TransporteCampus, TransporteError};
use campus_core::alcance::Alcance;
use serde_json::Value;

use crate::sesion as credencial_de_entorno;

/// La variable que enciende el Campus sintético.
pub(crate) const VARIABLE_FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";
/// La variable con la ruta de la lista de cursos autorizados.
pub(crate) const VARIABLE_ALCANCE: &str = "CAMPUS_USC_RS_ALCANCE";
/// La variable que pide el corte vertical: `pruebas`, o un `1` que **no** abre nada.
pub(crate) const VARIABLE_VERTICAL: &str = "CAMPUS_USC_RS_VERTICAL";
/// La variable con el destino del modo de pruebas: solo se acepta `127.0.0.1`.
pub(crate) const VARIABLE_BASE: &str = "CAMPUS_USC_RS_BASE";

/// El `userid` de la cuenta inventada del modo de pruebas.
const USER_ID_SINTETICO: i64 = 4242;
/// La sesión inventada. Se reconoce como inventada a la legua, a propósito.
const SESION_SINTETICA: &str = "sesion-sintetica-de-prueba";
/// El `sesskey` inventado de la sesión inventada.
const SESSKEY_SINTETICA: &str = "sesskey-sintetica-de-prueba";
/// El techo de bytes del modo de pruebas: el mismo que el del transporte, y pequeño a propósito.
const TECHO_DE_PRUEBAS: usize = 1_048_576;

/// El motivo con el que se cierra el modo real: no hay proveedor de sesión oficial en este binario.
const MOTIVO_SIN_FLUJO: &str = "el modo vertical real necesita un proveedor de sesión oficial (la \
                                 ventana de la USC) y este binario no lo tiene: se queda cerrado, \
                                 sin sesión y sin red. Ver rust/docs/VERTICAL-2025-26.md";

/// Con qué se atiende una llamada: el transporte, la lista blanca y el modo.
pub(crate) struct Acceso {
    /// El transporte ya elegido. En el modo vertical es el HTTP con la sesión vigilada.
    pub(crate) transporte: Arc<dyn TransporteCampus>,
    /// La lista de cursos autorizados, si se declaró un fichero. Sin `None` no hay guarda.
    pub(crate) alcance: Option<Arc<Alcance>>,
    /// En qué modo arrancó el proceso, para `doctor` y para las instrucciones del saludo.
    pub(crate) modo: Modo,
    /// La carpeta temporal del modo de pruebas: se borra al terminar el proceso.
    _carpeta: Option<Carpeta>,
}

impl std::fmt::Debug for Acceso {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Acceso")
            .field("modo", &self.modo)
            .field("con_alcance", &self.alcance.is_some())
            .finish_non_exhaustive()
    }
}

/// En qué modo arrancó el proceso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Modo {
    /// Sin sesión y sin datos: toda lectura falla cerrada.
    Cerrado,
    /// El Campus inventado compilado dentro del binario.
    Fixtures,
    /// El corte vertical contra un Moodle de `127.0.0.1`, con llavero y sesión inyectados.
    VerticalPruebas,
    /// Se pidió el modo real y no hay con qué: cerrado, con el motivo.
    Bloqueado(String),
    /// La configuración del modo pedido no vale: cerrado, con el motivo.
    MalConfigurado(String),
}

impl Modo {
    /// Una línea para `doctor` y para el manifiesto.
    #[must_use]
    pub(crate) fn descripcion(&self) -> String {
        match self {
            Self::Cerrado => "cerrado (sin sesión, toda llamada falla cerrada)".to_owned(),
            Self::Fixtures => "sintético (fixtures, sin red, sin credenciales)".to_owned(),
            Self::VerticalPruebas => {
                "vertical de pruebas (HTTP en 127.0.0.1, llavero y sesión inyectados)".to_owned()
            }
            Self::Bloqueado(motivo) => format!("cerrado a propósito: {motivo}"),
            Self::MalConfigurado(motivo) => format!("cerrado por configuración: {motivo}"),
        }
    }

    /// El nombre corto que va en el manifiesto.
    #[must_use]
    pub(crate) fn nombre(&self) -> &'static str {
        match self {
            Self::Cerrado | Self::Bloqueado(_) => "closed",
            Self::Fixtures => "synthetic",
            Self::VerticalPruebas => "vertical-local",
            Self::MalConfigurado(_) => "misconfigured",
        }
    }
}

/// Si el binario tiene que servir el Campus sintético.
#[must_use]
pub(crate) fn modo_fixtures() -> bool {
    modo_fixtures_con(std::env::var(VARIABLE_FIXTURES).ok().as_deref())
}

/// La misma decisión con el valor ya leído, para poder probar las dos ramas sin tocar el entorno.
///
/// Acepta lo mismo que el resto del proyecto y con la misma regla: `1`, `si`, `sí`, `true`, `yes`,
/// sin distinguir mayúsculas ni espacios. Ni `0` ni una variable vacía encienden nada.
#[must_use]
pub(crate) fn modo_fixtures_con(valor: Option<&str>) -> bool {
    encendido(valor)
}

fn encendido(valor: Option<&str>) -> bool {
    valor.is_some_and(|valor| {
        matches!(
            valor.trim().to_lowercase().as_str(),
            "1" | "si" | "sí" | "true" | "yes"
        )
    })
}

/// El acceso del proceso, ya elegido y con la lista de cursos cargada.
#[must_use]
pub(crate) fn acceso() -> Acceso {
    let alcance = match alcance_de_entorno() {
        Ok(alcance) => alcance,
        // Una lista que se pidió y no vale no se ignora: sin ella no hay guarda, y arrancar sin
        // guarda es exactamente lo que no puede pasar.
        Err(motivo) => return cerrado_por(motivo),
    };
    match vertical_de_entorno() {
        Vertical::Apagado => {
            if modo_fixtures() {
                // En modo fixtures el Campus es inventado y la credencial también:
                // `USC_MOODLE_TOKEN` es lo que usa el arnés de paridad para dar a los dos lados **el
                // mismo** estado de sesión. Los tokens que se aceptan son `fixture-token-…`;
                // ninguno es real.
                montado(
                    Modo::Fixtures,
                    Some(Arc::new(Sintetico::con_credencial(
                        credencial_de_entorno::credencial_de_entorno(),
                    ))),
                    alcance,
                )
            } else {
                montado(Modo::Cerrado, None, alcance)
            }
        }
        Vertical::Pruebas => preparar_pruebas(alcance),
        Vertical::Real => Acceso {
            // El motivo va en el transporte, no solo en el modo: una llamada tiene que poder
            // explicar por qué no se atiende sin consultar el estado del proceso.
            transporte: Arc::new(Cerrado(MOTIVO_SIN_FLUJO.to_owned())),
            alcance,
            modo: Modo::Bloqueado(MOTIVO_SIN_FLUJO.to_owned()),
            _carpeta: None,
        },
    }
}

/// Un acceso con lo que se le pase; sin transporte, el que falla cerrado.
fn montado(
    modo: Modo,
    transporte: Option<Arc<dyn TransporteCampus>>,
    alcance: Option<Arc<Alcance>>,
) -> Acceso {
    Acceso {
        transporte: transporte.unwrap_or_else(|| Arc::new(SinCredencial::nuevo())),
        alcance,
        modo,
        _carpeta: None,
    }
}

/// El acceso cerrado por un motivo, con el motivo en cada error.
fn cerrado_por(motivo: String) -> Acceso {
    Acceso {
        transporte: Arc::new(Cerrado(motivo.clone())),
        alcance: None,
        modo: Modo::MalConfigurado(motivo),
        _carpeta: None,
    }
}

/// Lo que pide la variable del corte vertical.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Vertical {
    /// Nadie lo pidió: el binario sigue con el modo de siempre.
    Apagado,
    /// El corte vertical con el llavero y el destino inyectados.
    Pruebas,
    /// Se pidió el modo real. No hay proveedor de sesión oficial, así que no abre nada.
    Real,
}

fn vertical_de_entorno() -> Vertical {
    match std::env::var(VARIABLE_VERTICAL).ok() {
        None => Vertical::Apagado,
        Some(valor) => {
            let limpio = valor.trim().to_lowercase();
            if matches!(limpio.as_str(), "pruebas" | "test" | "tests") {
                Vertical::Pruebas
            } else if encendido(Some(&limpio)) {
                Vertical::Real
            } else {
                Vertical::Apagado
            }
        }
    }
}

/// La lista de cursos autorizados, si la variable apunta a un fichero.
///
/// # Errors
///
/// El motivo, ya escrito para una persona, si el fichero no se puede leer o no vale. Una lista que
/// no carga **no** se convierte en «sin lista»: eso sería quitar la guarda por un error de tecleo.
fn alcance_de_entorno() -> Result<Option<Arc<Alcance>>, String> {
    let Some(ruta) = std::env::var(VARIABLE_ALCANCE)
        .ok()
        .map(|valor| valor.trim().to_owned())
        .filter(|valor| !valor.is_empty())
    else {
        return Ok(None);
    };
    let texto = std::fs::read_to_string(&ruta).map_err(|error| {
        format!(
            "no se pudo leer la lista de cursos autorizados ({VARIABLE_ALCANCE}={ruta}): {error}"
        )
    })?;
    let alcance = Alcance::desde_json(&texto).map_err(|error| {
        format!("la lista de cursos autorizados no vale ({VARIABLE_ALCANCE}={ruta}): {error}")
    })?;
    Ok(Some(Arc::new(alcance)))
}

/// El corte vertical completo, con las dos cosas que este binario no tiene inyectadas.
///
/// La lista de cursos es obligatoria: un corte vertical sin declaraciones no tendría guarda, y su
/// única lectura posible sería la que no se puede hacer.
fn preparar_pruebas(alcance: Option<Arc<Alcance>>) -> Acceso {
    let Some(alcance) = alcance else {
        return cerrado_por(format!(
            "el modo vertical de pruebas necesita la lista de cursos autorizados: pon \
             {VARIABLE_ALCANCE} con el fichero de 2025/2026"
        ));
    };
    let Some(base) = std::env::var(VARIABLE_BASE)
        .ok()
        .map(|valor| valor.trim().to_owned())
        .filter(|valor| !valor.is_empty())
    else {
        return cerrado_por(format!(
            "el modo vertical de pruebas necesita el destino: pon {VARIABLE_BASE} con la base de un \
             Moodle en 127.0.0.1"
        ));
    };
    montar_pruebas(&base, alcance).unwrap_or_else(cerrado_por)
}

/// El corte vertical montado contra el Moodle de `127.0.0.1`.
fn montar_pruebas(base: &str, alcance: Arc<Alcance>) -> Result<Acceso, String> {
    let carpeta = Carpeta::nueva()?;
    let gestor = Arc::new(gestor_en_memoria(&carpeta));
    entrar_en_sintetico(&gestor)?;
    let fuente: Arc<dyn campus_auth::credencial::FuenteDeCredencial> =
        Arc::new(FuenteDelGestor::nueva(Arc::clone(&gestor)));
    // La política del modo de pruebas solo admite `http://127.0.0.1`: el cliente valida la base al
    // construirse, así que una base que no sea bucle local no llega a montarse.
    let cliente = ClienteHttp::nuevo(
        base,
        PoliticaDestinos::bucle_local_de_pruebas(),
        fuente,
        Configuracion::de_pruebas(TECHO_DE_PRUEBAS),
    )
    .map_err(|error| format!("no se pudo construir el cliente del modo de pruebas: {error}"))?;
    let http = TransporteHttp::nuevo(Arc::new(cliente)).map_err(|error| {
        format!("no se pudo arrancar el transporte del modo de pruebas: {error}")
    })?;
    // El vigilante es lo que hace que una respuesta de una sesión cerrada a mitad no se sirva.
    let vigilado: Arc<dyn TransporteCampus> = Arc::new(TransporteVigilado::nuevo(
        Arc::new(http),
        Arc::clone(gestor.generaciones()),
    ));
    Ok(Acceso {
        transporte: vigilado,
        alcance: Some(alcance),
        modo: Modo::VerticalPruebas,
        _carpeta: Some(carpeta),
    })
}

/// Un gestor que no toca nada del equipo: llavero en memoria y estado dentro de la carpeta.
fn gestor_en_memoria(carpeta: &Carpeta) -> Gestor {
    let reloj: Arc<dyn Reloj> = Arc::new(RelojSistema);
    let almacen = Arc::new(Almacen::nuevo(
        Arc::new(LlaveroMemoria::nuevo()),
        Politica::SoloLlavero,
        Some(carpeta.ruta().join("credenciales.json")),
        Arc::clone(&reloj),
    ));
    let generaciones = Arc::new(Generaciones::en(carpeta.ruta().join("session-state.json")));
    Gestor::nuevo(almacen, generaciones, reloj)
}

/// Entra con la sesión inventada, por el flujo inventado, con consentimiento local.
fn entrar_en_sintetico(gestor: &Gestor) -> Result<(), String> {
    let consentimiento = Consentimiento::local(
        "campus-mcp-rs (modo vertical de pruebas)",
        RelojSistema.ahora(),
        Ambito::Campus,
    )
    .ok_or_else(|| "no se pudo construir el consentimiento del modo de pruebas".to_owned())?;
    gestor
        .autorizar(&FlujoSintetico, &consentimiento)
        .map(|_| ())
        .map_err(|error| format!("no se pudo sembrar la sesión del modo de pruebas: {error}"))
}

/// El flujo del modo de pruebas: entrega una sesión inventada y no abre nada.
///
/// No es un flujo oficial y no pretende serlo: se llama así, la sesión se llama
/// `sesion-sintetica-de-prueba` y el destino solo puede ser `127.0.0.1`. Existe para que el camino
/// de la sesión —llavero, generación, fuente, vigilante— sea el mismo que usará el día que haya
/// proveedor oficial, en vez de uno de mentira que no pruebe nada.
struct FlujoSintetico;

impl FlujoOficial for FlujoSintetico {
    fn disponibilidad(&self) -> Disponibilidad {
        Disponibilidad::si()
    }

    fn obtener(&self, _peticion: &Peticion) -> Result<SesionObtenida, ErrorAcceso> {
        let cuenta = Cuenta::nueva(USER_ID_SINTETICO, "alumno sintético")
            .ok_or_else(|| ErrorAcceso::Rechazado("cuenta sintética inválida".to_owned()))?;
        SesionObtenida::nueva(SESION_SINTETICA, cuenta, Metodo::VentanaOficial, None)
            .map(|sesion| sesion.con_contexto(SESSKEY_SINTETICA))
            .ok_or_else(|| ErrorAcceso::Rechazado("sesión sintética vacía".to_owned()))
    }
}

/// La carpeta temporal del modo de pruebas: privada desde que nace y borrada al terminar.
struct Carpeta {
    ruta: PathBuf,
}

impl Carpeta {
    /// La carpeta de este proceso, dentro del directorio temporal.
    fn nueva() -> Result<Self, String> {
        let ruta =
            std::env::temp_dir().join(format!("campus-mcp-rs-vertical-{}", std::process::id()));
        std::fs::create_dir_all(&ruta)
            .map_err(|error| format!("no se pudo crear {}: {error}", ruta.display()))?;
        campus_auth::permisos::preparar_directorio(&ruta)
            .map_err(|error| format!("no se pudo proteger {}: {error}", ruta.display()))?;
        Ok(Self { ruta })
    }

    fn ruta(&self) -> &Path {
        &self.ruta
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        // Mejor esfuerzo: un borrado que falla no puede cambiar lo que el programa contesta.
        let _ = std::fs::remove_dir_all(&self.ruta);
    }
}

/// Un transporte que no habla con nadie y explica por qué en cada llamada.
#[derive(Debug)]
struct Cerrado(String);

impl Cerrado {
    fn motivo(&self) -> TransporteError {
        TransporteError::Configuracion(self.0.clone())
    }
}

impl TransporteCampus for Cerrado {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Err(self.motivo())
    }

    fn invocar(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        Err(self.motivo())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_interruptor_acepta_lo_mismo_que_el_resto_del_proyecto() {
        for encendido in [
            "1", "si", "SI", "sí", "Sí", "sÍ", "SÍ", "true", "TRUE", " Yes ",
        ] {
            assert!(modo_fixtures_con(Some(encendido)), "{encendido} enciende");
        }
        for apagado in ["", "0", "no", "false", "quizá", "fixtures"] {
            assert!(!modo_fixtures_con(Some(apagado)), "{apagado} no enciende");
        }
        assert!(!modo_fixtures_con(None));
    }

    #[test]
    fn el_acceso_cerrado_no_tiene_alcance_ni_habla() {
        let acceso = montado(Modo::Cerrado, None, None);
        assert!(acceso.alcance.is_none());
        assert!(matches!(
            acceso
                .transporte
                .invocar("core_course_get_contents", &Value::Null),
            Err(TransporteError::SinSesion)
        ));
        assert_eq!(acceso.modo.nombre(), "closed");
    }

    #[test]
    fn una_configuracion_que_no_vale_se_dice_en_cada_llamada() {
        let acceso = cerrado_por("falta la lista".to_owned());
        let error = acceso
            .transporte
            .invocar("core_course_get_contents", &Value::Null)
            .expect_err("cerrado por configuración");
        assert!(error.to_string().contains("falta la lista"), "{error}");
        assert_eq!(acceso.modo.nombre(), "misconfigured");
    }
}
