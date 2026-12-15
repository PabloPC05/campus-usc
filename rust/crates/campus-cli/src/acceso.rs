//! Qué transporte usa el binario, decidido en un solo sitio.
//!
//! El piloto tiene **tres** modos y no se eligen solos:
//!
//! | `CAMPUS_USC_RS_FIXTURES` | credencial en el almacén | Modo | Qué contesta |
//! | --- | --- | --- | --- |
//! | encendido (`1`, `si`, `sí`, `true`, `yes`) | da igual | [`Modo::Fixtures`] | un Campus sintético compilado dentro del binario, sin red |
//! | apagado | sí (llavero o archivo privado) | [`Modo::Acceso`] | el Campus de verdad, con esa credencial y solo por `https://cv.usc.es` |
//! | apagado | no | [`Modo::Cerrado`] | `SinSesion` en todas las llamadas |//!
//! Tres reglas que sostienen esto, y cada una tiene su prueba:
//!
//! 1. **El defecto es cerrado y no hay caída a datos sintéticos.** Un cliente que se conecta a un
//!    binario sin la variable no puede confundir un Campus de mentira con el suyo: recibe el mismo
//!    error que da el oráculo cuando no hay sesión.
//! 2. **Fixtures manda sobre acceso.** Si la variable está puesta, no se construye ni un cliente
//!    HTTP: quien mide la paridad tiene que poder ejecutar sin que su propia credencial convierta
//!    una prueba en tráfico real.
//! 3. **Una credencial del entorno no cuenta.** `USC_MOODLE_SESSION` la pone cualquiera —incluido
//!    quien controla al modelo—, así que ni activa el modo acceso ni se manda al Campus: el modo se
//!    decide por lo que hay en el llavero o en el archivo privado, y `doctor` dice que hay una
//!    variable puesta y que no se usa. El almacén de `campus-auth` sí la lee (es lo que hace el
//!    oráculo); la fuente de credencial del transporte se niega, que es donde importa.
//!
//! Nada de esto abre una ventana, lee una cookie, pide una contraseña ni habla con un proveedor de
//! identidad. La credencial del modo acceso la pega una persona con `campus-mcp-rs acceso`.

use std::sync::Arc;

use campus_auth::TransporteCampus;
use campus_auth::acceso::{
    FlujoTokenPegado, FuenteDeSesion, TokenInvalido, TokenPegado, consentimiento_local,
    origen_de_la_credencial, sesion_en_el_entorno,
};
use campus_auth::almacen::Origen;
use campus_auth::http::cliente::{ClienteHttp, Configuracion};
use campus_auth::http::politica::DESTINO_CAMPUS;
use campus_auth::http::{PoliticaDestinos, TransporteHttp};
use campus_auth::sesion::{ErrorSesion, Gestor, SesionAutorizada};
use campus_auth::sin_credencial::SinCredencial;
use campus_auth::sintetico::Sintetico;

/// La variable que enciende el Campus sintético.
pub(crate) const VARIABLE_FIXTURES: &str = "CAMPUS_USC_RS_FIXTURES";

/// Los tres modos del binario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Modo {
    /// Sin sesión y sin datos: toda llamada falla cerrada. Es el defecto.
    Cerrado,
    /// El Campus inventado de las fixtures. Sin red.
    Fixtures,
    /// El Campus de verdad, con la credencial que hay en el almacén de este equipo.
    Acceso,
}

impl Modo {
    /// El nombre que se publica en `server.source` del manifiesto.
    pub(crate) fn fuente(self) -> &'static str {
        match self {
            Self::Cerrado => "closed",
            Self::Fixtures => "synthetic",
            Self::Acceso => "access",
        }
    }

    /// La línea de `doctor`: qué transporte está puesto, en una frase.
    pub(crate) fn descripcion(self) -> &'static str {
        match self {
            Self::Cerrado => "transporte: cerrado (sin sesión, toda llamada falla cerrada)",
            Self::Fixtures => "transporte: sintético (fixtures, sin red, sin credenciales)",
            Self::Acceso => "transporte: acceso local (token REST del almacén)",
        }
    }

    /// Si este modo puede llegar a hacer una petición de red. `doctor` lo dice, y las pruebas del
    /// binario se apoyan en ello.
    pub(crate) fn hace_red(self) -> bool {
        matches!(self, Self::Acceso)
    }
}

/// El transporte ya elegido, con el modo que de verdad quedó puesto y por qué.
///
/// `modo` y `detalle` son lo que cuenta `doctor` y lo que publica `manifest`; el transporte es lo
/// que usa el servidor. Se construyen juntos para que no haya forma de decir un modo y servir otro.
pub(crate) struct Puesta {
    /// El modo que quedó puesto (puede no ser el que se pidió, si algo falló y se cerró).
    pub(crate) modo: Modo,
    /// Por qué, sin secretos: qué variable hay puesta, dónde está la credencial o qué falló.
    pub(crate) detalle: String,
    transporte: Arc<dyn TransporteCampus>,
}

impl Puesta {
    /// El transporte que toca.
    pub(crate) fn transporte(&self) -> Arc<dyn TransporteCampus> {
        Arc::clone(&self.transporte)
    }
}

impl std::fmt::Debug for Puesta {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("Puesta")
            .field("modo", &self.modo)
            .field("detalle", &self.detalle)
            .finish_non_exhaustive()
    }
}

/// La misma decisión con el valor ya leído, para poder probar las dos ramas sin tocar el entorno.
///
/// Acepta lo mismo que el resto del proyecto y con la misma regla: `1`, `si`, `sí`, `true`, `yes`,
/// sin distinguir mayúsculas ni espacios. Ni `0` ni una variable vacía encienden nada.
#[must_use]
pub(crate) fn modo_fixtures_con(valor: Option<&str>) -> bool {
    valor.is_some_and(|valor| {
        matches!(
            valor.trim().to_lowercase().as_str(),
            "1" | "si" | "sí" | "true" | "yes"
        )
    })
}

/// El modo que pide el entorno, mirando solo dos cosas y sin construir nada.
///
/// Es una función pura a propósito: la decisión es lo único peligroso de este archivo y se puede
/// probar entera sin tocar el entorno del proceso.
#[must_use]
pub(crate) fn decidir(fixtures: Option<&str>, origen: Origen) -> Modo {
    if modo_fixtures_con(fixtures) {
        return Modo::Fixtures;
    }
    // Solo el llavero y el archivo privado son «el almacén de este equipo». Una sesión que venga de
    // la petición (un servidor multiusuario) o del entorno no la usa un binario de escritorio.
    if matches!(origen, Origen::Llavero | Origen::Archivo) {
        return Modo::Acceso;
    }
    Modo::Cerrado
}

/// El transporte del proceso, ya elegido. Si algo falla al preparar el acceso, se cierra.
#[must_use]
pub(crate) fn transporte() -> Arc<dyn TransporteCampus> {
    preparar().transporte()
}

/// Decide el modo y construye el transporte, en una sola pasada.
#[must_use]
pub(crate) fn preparar() -> Puesta {
    let gestor = Arc::new(Gestor::desde_entorno());
    let fixtures = std::env::var(VARIABLE_FIXTURES).ok();
    let origen = origen_de_la_credencial(&gestor);
    let modo = decidir(fixtures.as_deref(), origen);
    let detalle = detalle(modo, fixtures.as_deref(), origen);
    match modo {
        Modo::Fixtures => Puesta {
            modo,
            detalle,
            transporte: Arc::new(Sintetico::nuevo()),
        },
        Modo::Cerrado => Puesta {
            modo,
            detalle,
            transporte: Arc::new(SinCredencial::nuevo()),
        },
        Modo::Acceso => match transporte_de_acceso(gestor) {
            Ok(transporte) => Puesta {
                modo,
                detalle,
                transporte,
            },
            // Nunca se cae al sintético: si el acceso no se puede preparar, se cierra y se dice.
            Err(error) => Puesta {
                modo: Modo::Cerrado,
                detalle: format!(
                    "el transporte de acceso no se pudo preparar ({error}): se arranca cerrado"
                ),
                transporte: Arc::new(SinCredencial::nuevo()),
            },
        },
    }
}

/// La explicación de por qué está puesto ese modo, sin secretos y sin nombres de archivo de nadie.
fn detalle(modo: Modo, fixtures: Option<&str>, origen: Origen) -> String {
    let mut notas: Vec<String> = Vec::new();
    if modo == Modo::Fixtures {
        notas.push(format!("{VARIABLE_FIXTURES} puesta: Campus sintético"));
        if origen != Origen::Ninguno {
            notas.push("la credencial del almacén no se usa en este modo".to_owned());
        }
    }
    if modo == Modo::Acceso {
        notas.push(format!("credencial en {}", origen.como_texto()));
    }
    if modo == Modo::Cerrado && !modo_fixtures_con(fixtures) {
        notas.push(match origen {
            Origen::Entorno => {
                "hay una sesión en el entorno (USC_MOODLE_SESSION) y no se usa".to_owned()
            }
            _ => "no hay ninguna credencial en el almacén de este equipo".to_owned(),
        });
    }
    if sesion_en_el_entorno() && modo != Modo::Acceso {
        notas.push(
            "USC_MOODLE_SESSION está puesta y no se usa: pega un token con «campus-mcp-rs acceso»"
                .to_owned(),
        );
    }
    notas.join(" · ")
}

/// El transporte HTTP de verdad, con la fuente de credencial única del proceso.
///
/// La política es la del producto (`https` y `cv.usc.es`) y la fuente consulta el almacén en cada
/// petición: nada de copiar el secreto a una estructura que viva más que la petición.
fn transporte_de_acceso(
    gestor: Arc<Gestor>,
) -> Result<Arc<dyn TransporteCampus>, campus_auth::TransporteError> {
    let fuente = Arc::new(FuenteDeSesion::token(gestor));
    let cliente = Arc::new(ClienteHttp::nuevo(
        DESTINO_CAMPUS,
        PoliticaDestinos::campus_usc(),
        fuente,
        Configuracion::default(),
    )?);
    Ok(Arc::new(TransporteHttp::nuevo(cliente)?))
}

/// Por qué no se pudo entrar por el camino local. Todos los textos son fijos y sin el token.
#[derive(Debug)]
pub(crate) enum ErrorDeEntrada {
    /// La línea que se leyó no es un token.
    Token(TokenInvalido),
    /// La sesión no se pudo guardar (almacén, consentimiento, generación).
    Sesion(ErrorSesion),
    /// La entrada estándar falló, o se cerró sin nada.
    Entrada,
}

impl std::fmt::Display for ErrorDeEntrada {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Token(error) => write!(formateador, "{error}"),
            Self::Sesion(error) => write!(formateador, "{error} (código: {})", error.codigo()),
            Self::Entrada => formateador.write_str(
                "No se pudo leer el token de la entrada estándar: escribe o pega el token y pulsa \
                 Intro.",
            ),
        }
    }
}

/// Guarda en el almacén de este equipo el token que se acaba de pegar, con consentimiento local.
///
/// Pasa por [`Gestor::autorizar`], que es el mismo camino que usa cualquier otra entrada: comprueba
/// el ámbito del consentimiento, captura la generación antes y después, anota de quién es la sesión
/// (aquí, de nadie todavía) y escribe el secreto en el llavero o en el archivo 0600.
pub(crate) fn entrar(
    gestor: &Gestor,
    texto: &str,
    ahora: i64,
) -> Result<SesionAutorizada, ErrorDeEntrada> {
    let token = TokenPegado::nueva(texto).map_err(ErrorDeEntrada::Token)?;
    let flujo = FlujoTokenPegado::nuevo(token);
    let consentimiento = consentimiento_local(segundos(ahora))
        .ok_or(ErrorDeEntrada::Sesion(ErrorSesion::SinAutorizacionLocal))?;
    gestor
        .autorizar(&flujo, &consentimiento)
        .map_err(ErrorDeEntrada::Sesion)
}

/// Cierra la sesión en este equipo: borra la credencial y sube la generación.
pub(crate) fn salir(gestor: &Gestor) -> Result<(), ErrorSesion> {
    gestor.revocar()
}

/// El resultado de `entrar`, contado sin secretos: lo que `acceso` imprime al terminar.
#[must_use]
pub(crate) fn resumen_de_entrada(sesion: &SesionAutorizada, origen: Origen) -> String {
    let generacion = sesion.generacion().epoca;
    format!(
        "sesión guardada en {} con un token REST (método {}), generación {generacion}. No se ha \
         comprobado contra el Campus: la primera lectura lo hará.",
        origen.como_texto(),
        sesion
            .metodo()
            .map_or("desconocido", campus_auth::sesion::Metodo::como_texto)
    )
}

/// Los segundos que entran en un `f64` sin perder nada por el camino en este siglo.
fn segundos(ahora: i64) -> f64 {
    #[allow(
        clippy::cast_precision_loss,
        reason = "una marca de tiempo en segundos entra exacta en un f64 hasta 2^53"
    )]
    {
        ahora as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    use campus_auth::almacen::{Almacen, CLAVE_SESION, Llavero, LlaveroMemoria, Politica};
    use campus_auth::generacion::Generaciones;
    use campus_auth::reloj::{Reloj, RelojFijo};
    use campus_auth::sesion::Estado;

    const TOKEN: &str = "token-sintetico-0123456789";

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
    fn el_defecto_es_cerrado_y_las_fixtures_son_explicitas() {
        assert_eq!(decidir(None, Origen::Ninguno), Modo::Cerrado);
        assert_eq!(decidir(Some("0"), Origen::Ninguno), Modo::Cerrado);
        assert_eq!(decidir(Some("1"), Origen::Ninguno), Modo::Fixtures);
    }

    #[test]
    fn una_credencial_en_el_almacen_enciende_el_acceso() {
        assert_eq!(decidir(None, Origen::Llavero), Modo::Acceso);
        assert_eq!(decidir(None, Origen::Archivo), Modo::Acceso);
    }

    #[test]
    fn una_credencial_del_entorno_o_de_la_peticion_no_enciende_el_acceso() {
        assert_eq!(decidir(None, Origen::Entorno), Modo::Cerrado);
        assert_eq!(decidir(None, Origen::Peticion), Modo::Cerrado);
    }

    #[test]
    fn las_fixtures_mandan_sobre_la_credencial() {
        // Quien mide la paridad no puede acabar hablando con el Campus porque tenga una sesión.
        assert_eq!(decidir(Some("1"), Origen::Llavero), Modo::Fixtures);
        assert_eq!(decidir(Some("1"), Origen::Archivo), Modo::Fixtures);
    }

    #[test]
    fn los_tres_modos_se_nombran_y_solo_uno_hace_red() {
        assert_eq!(Modo::Cerrado.fuente(), "closed");
        assert_eq!(Modo::Fixtures.fuente(), "synthetic");
        assert_eq!(Modo::Acceso.fuente(), "access");
        assert!(!Modo::Cerrado.hace_red());
        assert!(!Modo::Fixtures.hace_red());
        assert!(Modo::Acceso.hace_red());
    }

    /// Un almacén de este equipo: carpeta propia, llavero de memoria y reloj fijo.
    fn almacen_de_prueba(
        etiqueta: &str,
        llavero: Arc<dyn Llavero>,
    ) -> (Almacen, std::path::PathBuf) {
        static CONTADOR: AtomicU32 = AtomicU32::new(0);
        let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let casa = std::env::temp_dir().join(format!(
            "campus-cli-acceso-{etiqueta}-{}-{unico}",
            std::process::id()
        ));
        std::fs::create_dir_all(&casa).expect("carpeta temporal");
        let reloj: Arc<dyn Reloj> = Arc::new(RelojFijo::en(1_765_000_000.0));
        let almacen = Almacen::nuevo(
            llavero,
            Politica::Consistente,
            Some(casa.join("credenciales.json")),
            reloj,
        );
        (almacen, casa)
    }

    fn gestor_con(almacen: Almacen, casa: &std::path::Path) -> Gestor {
        let reloj: Arc<dyn Reloj> = Arc::new(RelojFijo::en(1_765_000_000.0));
        Gestor::nuevo(
            Arc::new(almacen),
            Arc::new(Generaciones::en(casa.join("session-state.json"))),
            reloj,
        )
    }

    #[test]
    fn el_modo_pasa_a_acceso_cuando_el_token_esta_guardado() {
        let (almacen, casa) = almacen_de_prueba("modo", Arc::new(LlaveroMemoria::nuevo()));
        let gestor = gestor_con(almacen, &casa);
        assert_eq!(
            decidir(None, origen_de_la_credencial(&gestor)),
            Modo::Cerrado
        );
        entrar(&gestor, TOKEN, 1_765_000_000).expect("entra con un token válido");
        assert_eq!(gestor.estado(), Estado::Conectada);
        assert_eq!(
            decidir(None, origen_de_la_credencial(&gestor)),
            Modo::Acceso
        );
    }

    #[test]
    fn salir_vuelve_a_dejar_el_binario_cerrado() {
        let (almacen, casa) = almacen_de_prueba("salir", Arc::new(LlaveroMemoria::nuevo()));
        let gestor = gestor_con(almacen, &casa);
        entrar(&gestor, TOKEN, 1_765_000_000).expect("entra");
        salir(&gestor).expect("sale");
        assert_eq!(
            decidir(None, origen_de_la_credencial(&gestor)),
            Modo::Cerrado
        );
        assert_eq!(gestor.estado(), Estado::Revocada);
    }

    #[test]
    fn un_token_vacio_no_deja_el_binario_en_acceso() {
        let (almacen, casa) = almacen_de_prueba("vacio", Arc::new(LlaveroMemoria::nuevo()));
        let gestor = gestor_con(almacen, &casa);
        let error = entrar(&gestor, "   ", 1_765_000_000).expect_err("vacío no entra");
        assert!(matches!(error, ErrorDeEntrada::Token(TokenInvalido::Vacio)));
        assert_eq!(gestor.estado(), Estado::SinSesion);
        assert_eq!(
            decidir(None, origen_de_la_credencial(&gestor)),
            Modo::Cerrado
        );
    }

    #[test]
    fn el_resumen_de_la_entrada_no_lleva_el_token() {
        let (almacen, casa) = almacen_de_prueba("resumen", Arc::new(LlaveroMemoria::nuevo()));
        let gestor = gestor_con(almacen, &casa);
        let sesion = entrar(&gestor, TOKEN, 1_765_000_000).expect("entra");
        let resumen = resumen_de_entrada(&sesion, origen_de_la_credencial(&gestor));
        assert!(!resumen.contains(TOKEN), "{resumen}");
        assert!(resumen.contains("pasted_rest_token"), "{resumen}");
        assert!(!format!("{sesion:?}").contains(TOKEN));
    }

    #[test]
    fn un_token_pegado_no_trae_cuenta_y_no_se_inventa() {
        let (almacen, casa) = almacen_de_prueba("cuenta", Arc::new(LlaveroMemoria::nuevo()));
        let gestor = gestor_con(almacen, &casa);
        entrar(&gestor, TOKEN, 1_765_000_000).expect("entra");
        let metadatos = gestor.metadatos();
        assert!(metadatos.cuenta.is_none(), "no hay userid sin preguntar");
        assert_eq!(
            metadatos.metodo,
            Some(campus_auth::sesion::Metodo::TokenPegado)
        );
        // Y el almacén tiene la credencial, no una copia en otro sitio.
        assert_ne!(origen_de_la_credencial(&gestor), Origen::Ninguno);
        assert!(gestor.almacen().leer(CLAVE_SESION).unwrap().is_some());
    }
}
