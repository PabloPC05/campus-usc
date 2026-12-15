//! La descarga de ficheros: por trozos, con techo y con redirecciones validadas salto a salto.
//!
//! Es la pieza que hacía falta para `read_course_resource`: el oráculo baja el fichero con
//! `fetch_file(url, max_bytes)` y aquí se hace lo mismo sobre el mismo trait congelado. Lo que se
//! comprueba es lo que puede salir mal en una descarga real:
//!
//! - **El techo por llamada**: un cuerpo que pasa de `max_bytes` se corta al leer, también cuando
//!   el servidor no declara `Content-Length`; no se acumula para luego descartar.
//! - **La redirección legítima**: `pluginfile.php` manda el fichero a otra ruta del mismo host y
//!   eso se sigue, con la cookie y sin perder la cuenta de los saltos.
//! - **La redirección que no se sigue**: a otro host, a `http`, o en cadena interminable. Cada
//!   salto pasa por la política de destinos antes de pedirse, así que un `Location` hostil no
//!   llega a provocar una petición.
//! - **La redirección al login**: eso no es una descarga, es la sesión caducada.
//! - **Sin sesión no hay descarga**: con un token REST el fichero viajaría con el token en la URL,
//!   que es justo lo que la política prohíbe.
//!
//! El servidor es local, la cookie es inventada y no hay ni una petición saliente.

mod soporte;

use std::sync::Arc;

use campus_auth::TransporteError;
use campus_auth::credencial::{CredencialFija, FuenteDeCredencial};
use campus_auth::http::cliente::{Configuracion, MAX_REDIRECCIONES};
use campus_auth::http::{BytesDescargados, ClienteHttp, PoliticaDestinos};
use soporte::servidor::{MoodleFicticio, Respuesta};

const COOKIE: &str = "MoodleSession=cookie-de-prueba";
const SESSKEY: &str = "sesskey-de-prueba";

fn sesion() -> Arc<dyn FuenteDeCredencial> {
    Arc::new(CredencialFija::con_sesion(COOKIE, SESSKEY, 4242))
}

fn cliente(servidor: &MoodleFicticio) -> ClienteHttp {
    ClienteHttp::nuevo(
        &servidor.base(),
        PoliticaDestinos::bucle_local_de_pruebas(),
        sesion(),
        Configuracion::de_pruebas(1_048_576),
    )
    .expect("el cliente de pruebas se construye")
}

/// Un fichero como los sirve `pluginfile.php`: con su tipo y sin el `application/json` del guion.
fn fichero(cuerpo: &str) -> Respuesta {
    Respuesta {
        estado: 200,
        cabeceras: vec![(
            "Content-Type".to_owned(),
            "application/pdf; charset=binary".to_owned(),
        )],
        cuerpo: cuerpo.to_owned(),
        sin_longitud: false,
    }
}

#[tokio::test]
async fn descarga_los_bytes_y_se_queda_con_el_tipo_del_servidor() {
    let servidor = MoodleFicticio::arrancar(vec![fichero("contenido-del-fichero")]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let descargado = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect("el fichero llega");

    assert_eq!(descargado.contenido, b"contenido-del-fichero");
    assert_eq!(descargado.media_type.as_deref(), Some("application/pdf"));
    assert_eq!(descargado.url_final, url);

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1);
    assert_eq!(peticiones[0].metodo, "GET");
    assert_eq!(peticiones[0].cabecera("cookie"), Some(COOKIE));
    assert_eq!(peticiones[0].cabecera("accept"), Some("*/*"));
}

#[tokio::test]
async fn el_techo_de_la_llamada_corta_la_lectura_sin_content_length() {
    // 4 KB con un tope de 1 KB: el mismo caso que la lectura JSON, pero con el tope de la
    // llamada en vez del de la configuración.
    let servidor = MoodleFicticio::arrancar(vec![fichero(&"x".repeat(4_096)).sin_longitud()]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/grande.bin",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("el fichero pasa del tope");
    assert_eq!(error, TransporteError::FicheroDemasiadoGrande);
}

#[tokio::test]
async fn sigue_una_redireccion_del_mismo_host() {
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(302).con("Location", "/almacen/real/apuntes.pdf"),
        fichero("ya-estoy-aqui"),
    ]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let descargado = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect("la redirección se sigue");

    assert_eq!(descargado.contenido, b"ya-estoy-aqui");
    assert!(descargado.url_final.ends_with("/almacen/real/apuntes.pdf"));

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 2, "una petición por salto");
    assert_eq!(peticiones[1].ruta(), "/almacen/real/apuntes.pdf");
    assert_eq!(peticiones[1].cabecera("cookie"), Some(COOKIE));
}

#[tokio::test]
async fn una_redireccion_a_otro_host_no_llega_a_pedirse() {
    // El segundo destino sale de la política; si se pidiera, el guion no tendría respuesta y la
    // prueba fallaría por otra razón. Lo que se afirma es que solo hubo una petición.
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(302).con("Location", "https://otro.example/apuntes.pdf"),
    ]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("un destino ajeno se rechaza");
    assert_eq!(error, TransporteError::DestinoNoPermitido);
    assert_eq!(
        servidor.peticiones().len(),
        1,
        "la redirección se valida antes de pedirla"
    );
}

#[tokio::test]
async fn un_salto_a_http_plano_lo_rechaza_la_politica_del_producto() {
    // La política de pruebas admite `http` en bucle local a propósito (no hay TLS que montar en
    // una prueba), así que este caso se afirma sobre la política del producto: un salto a `http`
    // no pasa, y por tanto no llegaría a pedirse.
    let producto = PoliticaDestinos::campus_usc();
    assert!(
        producto
            .unir("http://127.0.0.1/", "almacen/apuntes.pdf")
            .is_err(),
        "el producto solo habla https"
    );
    assert!(
        producto
            .unir("https://otro.example/", "almacen/apuntes.pdf")
            .is_err(),
        "y solo con hosts de la USC"
    );
    assert!(
        producto
            .unir("https://cv.usc.es/", "pluginfile.php/9/apuntes.pdf")
            .is_ok(),
        "el Campus sí pasa"
    );
}

#[tokio::test]
async fn una_cadena_de_redirecciones_se_corta() {
    // Un salto más de los permitidos: el guion contesta siempre lo mismo, así que sin el tope la
    // prueba se colgaría en vez de fallar.
    let guion: Vec<Respuesta> = (0..=MAX_REDIRECCIONES)
        .map(|salto| Respuesta::estado(302).con("Location", &format!("/salto/{salto}/apuntes.pdf")))
        .collect();
    let servidor = MoodleFicticio::arrancar(guion);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("la cadena se corta");
    match error {
        TransporteError::Protocolo(mensaje) => {
            assert!(mensaje.contains("redirecciones"), "{mensaje}");
        }
        otro => panic!("se esperaba un error de protocolo, llegó {otro:?}"),
    }
    // Una petición por salto más la que descubre el salto de más: tres seguidos y el cuarto se
    // rechaza sin pedirlo.
    assert_eq!(servidor.peticiones().len(), MAX_REDIRECCIONES + 1);
}

#[tokio::test]
async fn una_redireccion_al_login_es_una_sesion_caducada() {
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(302).con("Location", "/login/index.php"),
    ]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("el login no es un fichero");
    assert_eq!(error, TransporteError::SesionCaducada);
}

#[tokio::test]
async fn sin_sesion_no_se_descarga_porque_el_token_viajaria_en_la_url() {
    let servidor = MoodleFicticio::arrancar(vec![fichero("no-deberia-llegar")]);
    let cliente = ClienteHttp::nuevo(
        &servidor.base(),
        PoliticaDestinos::bucle_local_de_pruebas(),
        Arc::new(CredencialFija::con_token("token-de-prueba-0123456789")),
        Configuracion::de_pruebas(1_048_576),
    )
    .expect("el cliente se construye");
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente
        .descargar(&url, 1_024)
        .await
        .expect_err("sin sesión no hay descarga");
    match error {
        TransporteError::Configuracion(mensaje) => {
            assert!(mensaje.contains("sesión"), "{mensaje}");
        }
        otro => panic!("se esperaba un error de configuración, llegó {otro:?}"),
    }
    assert!(servidor.peticiones().is_empty(), "no se pidió nada");
}

#[tokio::test]
async fn un_techo_cero_se_rechaza_antes_de_pedir() {
    let servidor = MoodleFicticio::arrancar(vec![fichero("nada")]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 0)
        .await
        .expect_err("un techo de cero no es un techo");
    assert!(matches!(error, TransporteError::Configuracion(_)));
    assert!(servidor.peticiones().is_empty(), "no se pidió nada");
}

#[tokio::test]
async fn una_url_fuera_de_la_politica_no_se_pide() {
    let servidor = MoodleFicticio::arrancar(vec![fichero("nada")]);
    let error = cliente(&servidor)
        .descargar("https://otro.example/apuntes.pdf", 1_024)
        .await
        .expect_err("el host no es de la política");
    assert_eq!(error, TransporteError::DestinoNoPermitido);
    assert!(servidor.peticiones().is_empty(), "no se pidió nada");
}

#[tokio::test]
async fn el_error_no_repite_la_url_que_puede_llevar_token() {
    let servidor = MoodleFicticio::arrancar(vec![Respuesta::estado(500)]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("el Campus falló");
    let texto = error.to_string();
    assert!(!texto.contains("pluginfile.php"), "{texto}");
    assert!(!texto.contains(COOKIE), "{texto}");
}

#[tokio::test]
async fn una_redireccion_relativa_al_login_tambien_es_sesion_caducada() {
    // El `Location` de Moodle no siempre lleva la barra delante; con la comprobación vieja, este
    // caso seguía adelante en vez de decir que la sesión caducó.
    let servidor = MoodleFicticio::arrancar(vec![
        Respuesta::estado(302).con("Location", "login/index.php"),
    ]);
    let url = format!(
        "{}/pluginfile.php/9/mod_resource/content/1/apuntes.pdf",
        servidor.base()
    );
    let error = cliente(&servidor)
        .descargar(&url, 1_024)
        .await
        .expect_err("el login relativo no es un fichero");
    assert_eq!(error, TransporteError::SesionCaducada);
    assert_eq!(servidor.peticiones().len(), 1, "no se siguió el salto");
}

#[test]
fn el_debug_de_una_descarga_no_lleva_ni_la_url_ni_el_cuerpo() {
    let descargado = BytesDescargados {
        contenido: b"contenido-privado-del-curso".to_vec(),
        media_type: Some("application/pdf".to_owned()),
        url_final: "https://cv.usc.es/webservice/pluginfile.php/9/apuntes.pdf?token=secreto123"
            .to_owned(),
    };
    let texto = format!("{descargado:?}");
    assert!(!texto.contains("pluginfile.php"), "{texto}");
    assert!(!texto.contains("secreto123"), "{texto}");
    assert!(!texto.contains("contenido-privado"), "{texto}");
    // Lo útil para depurar sigue estando.
    assert!(texto.contains("27"), "{texto}");
    assert!(texto.contains("application/pdf"), "{texto}");
}
