//! El envío completo por TLS: borrador, aprobación, envío y reintento que no duplica.
//!
//! Lo que se prueba aquí es el camino entero contra un servidor de laboratorio: que el borrador sale
//! con el contenido exacto que se aprobó, que el envío es un segundo efecto con su propia
//! aprobación, que un reintento con la misma huella **no** manda un segundo correo, que un envío
//! ambiguo no se reintenta, y que un tercero no llega ni a componer un pedido.
//!
//! Lo que no se prueba: que un buzón real de una universidad acepte nada de esto. Eso necesita un
//! consentimiento que no existe (`docs/CORREO-TRANSPORTE.md`).

mod comun;

use campus_mail::envio::{
    ACCION_ENVIAR, ACCION_GUARDAR_BORRADOR, AprobacionEnvio, EnviadorGraph, EnvioError, Mensaje,
    PoliticaEnvio, RegistroEnvios,
};
use campus_mail::http::TokenAcceso;
use campus_mail::transporte::{Configuracion, PoliticaCorreo, TransporteTls};
use campus_writes::aprobacion::{Aprobador, AprobadorAusente, Decision, SolicitudAprobacion};
use serde_json::{Value, json};

use comun::Preparada;
use comun::tls::{CA_SINTETICA, SERVIDOR, ServidorTls};

const PROPIA: &str = "alumno-propio@usc.test";
const SEGUNDA: &str = "segunda-propia@usc.test";
const TOKEN: &str = "token-de-laboratorio-no-real";
const ID_BORRADOR: &str = "AAMk-borrador-1";

/// Una persona que dice que sí a todo lo que se le enseña.
struct AprobadorDeAcuerdo;

impl Aprobador for AprobadorDeAcuerdo {
    fn decidir(&self, _solicitud: &SolicitudAprobacion) -> Decision {
        Decision::Aprobada
    }
}

/// Una persona que dice que no.
struct AprobadorEnContra;

impl Aprobador for AprobadorEnContra {
    fn decidir(&self, _solicitud: &SolicitudAprobacion) -> Decision {
        Decision::Rechazada("no en esta prueba".to_owned())
    }
}

fn directorio(nombre: &str) -> std::path::PathBuf {
    let ruta = std::env::temp_dir().join(format!(
        "campus-correo-envio-{}-{nombre}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&ruta);
    std::fs::create_dir_all(&ruta).expect("directorio temporal");
    ruta
}

fn politica() -> PoliticaEnvio {
    PoliticaEnvio::de_prueba(PROPIA, vec![PROPIA.to_owned(), SEGUNDA.to_owned()])
        .expect("la política de prueba se construye")
}

fn enviador(servidor: &ServidorTls, nombre: &str) -> EnviadorGraph<TransporteTls> {
    let transporte = TransporteTls::nuevo(
        PoliticaCorreo::bucle_local_de_pruebas(),
        &Configuracion::de_pruebas(CA_SINTETICA.to_vec()),
        "127.0.0.1",
    )
    .expect("el cliente TLS se construye");
    EnviadorGraph::nuevo(
        transporte,
        servidor.base_graph(),
        TokenAcceso::nuevo(TOKEN),
        politica(),
        RegistroEnvios::abrir(directorio(nombre).join("envios.jsonl"))
            .expect("el registro se abre"),
    )
}

fn mensaje() -> Mensaje {
    Mensaje::nuevo(
        PROPIA,
        vec![PROPIA.to_owned()],
        "Prueba de extremo a extremo",
        "Cuerpo de la prueba. No dice nada a nadie.",
    )
}

/// El manejador que hace de Graph: crea el borrador y acepta el envío.
fn graph_de_laboratorio(peticion: &comun::tls::Peticion) -> Preparada {
    if peticion.linea.starts_with("POST /v1.0/me/messages ") {
        return (201, Vec::new(), json!({"id": ID_BORRADOR}).to_string());
    }
    if peticion
        .linea
        .starts_with(&format!("POST /v1.0/me/messages/{ID_BORRADOR}/send "))
    {
        return (202, Vec::new(), String::new());
    }
    (404, Vec::new(), "{}".to_owned())
}

#[test]
fn el_borrador_sale_con_el_contenido_exacto_que_se_aprobo() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    let enviador = enviador(&servidor, "borrador");
    let mensaje = mensaje();
    let aprobacion = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect("la persona aprobó el borrador");

    let identificador = enviador
        .guardar_borrador(&mensaje, &aprobacion)
        .expect("el borrador se guarda");
    assert_eq!(identificador, ID_BORRADOR);

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1);
    assert_eq!(
        peticiones[0].cabecera("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    let cuerpo: Value = serde_json::from_str(&peticiones[0].cuerpo).expect("el cuerpo es JSON");
    assert_eq!(
        cuerpo.get("subject").and_then(Value::as_str),
        Some("Prueba de extremo a extremo")
    );
    assert_eq!(
        cuerpo
            .get("toRecipients")
            .and_then(Value::as_array)
            .and_then(|lista| lista.first())
            .and_then(|destinatario| destinatario.get("emailAddress"))
            .and_then(|direccion| direccion.get("address"))
            .and_then(Value::as_str),
        Some(PROPIA)
    );
    assert!(
        cuerpo.get("ccRecipients").is_none(),
        "un envío de prueba no lleva copias"
    );
}

#[test]
fn el_envio_necesita_su_propia_aprobacion_y_no_la_del_borrador() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    let enviador = enviador(&servidor, "dos-aprobaciones");
    let mensaje = mensaje();
    let del_borrador = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect("aprobación de borrador");
    let identificador = enviador
        .guardar_borrador(&mensaje, &del_borrador)
        .expect("el borrador se guarda");

    let fallo = enviador
        .enviar(&identificador, &mensaje, &del_borrador)
        .expect_err("la aprobación del borrador no envía");
    assert!(matches!(fallo, EnvioError::SinAprobacion(_)), "{fallo:?}");

    let del_envio = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_ENVIAR,
        &json!({"borrador": identificador, "mensaje": mensaje.a_json()}),
    )
    .expect("aprobación de envío");
    let respuesta = enviador
        .enviar(&identificador, &mensaje, &del_envio)
        .expect("el envío se acepta");
    assert_eq!(
        respuesta.get("enviado").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        respuesta.get("mensaje").and_then(Value::as_str),
        Some(ID_BORRADOR)
    );
    assert_eq!(
        servidor.peticiones().len(),
        2,
        "borrador y envío, dos pedidos"
    );
}

#[test]
fn un_reintento_con_la_misma_huella_no_manda_un_segundo_correo() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    let enviador = enviador(&servidor, "reintento");
    let mensaje = mensaje();
    let del_borrador = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect("aprobación de borrador");
    let identificador = enviador
        .guardar_borrador(&mensaje, &del_borrador)
        .expect("el borrador se guarda");

    let primera = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_ENVIAR,
        &json!({"borrador": identificador, "mensaje": mensaje.a_json()}),
    )
    .expect("aprobación de envío");
    enviador
        .enviar(&identificador, &mensaje, &primera)
        .expect("el primero se envía");
    let pedidos_tras_el_primero = servidor.peticiones().len();

    // Un reintento es una aprobación nueva del mismo contenido: la clave ya consta como enviada.
    let segunda = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_ENVIAR,
        &json!({"borrador": identificador, "mensaje": mensaje.a_json()}),
    )
    .expect("aprobación de envío repetida");
    let respuesta = enviador
        .enviar(&identificador, &mensaje, &segunda)
        .expect("el reintento dice que ya salió");
    assert_eq!(
        respuesta.get("enviado").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        servidor.peticiones().len(),
        pedidos_tras_el_primero,
        "no se mandó un segundo correo"
    );
}

#[test]
fn un_tercero_no_llega_a_componer_un_pedido() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    let enviador = enviador(&servidor, "tercero");
    let ajeno = Mensaje::nuevo(
        PROPIA,
        vec!["tercero@usc.test".to_owned()],
        "Hola",
        "Esto no sale.",
    );
    let aprobacion = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_GUARDAR_BORRADOR,
        &ajeno.a_json(),
    )
    .expect("la persona aprobó lo que le enseñaron");
    let fallo = enviador
        .guardar_borrador(&ajeno, &aprobacion)
        .expect_err("un tercero no está verificado");
    assert!(
        matches!(fallo, EnvioError::DestinatarioNoVerificado(_)),
        "{fallo:?}"
    );
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn sin_aprobador_no_sale_ni_el_borrador() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    // El enviador existe para que el registro y la política estén construidos: lo que se prueba es
    // que sin aprobador no se llega ni a preguntar.
    let _enviador = enviador(&servidor, "sin-aprobador");
    let mensaje = mensaje();
    let fallo = AprobacionEnvio::pedir(
        &AprobadorAusente,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect_err("sin superficie humana no hay aprobación");
    assert!(matches!(fallo, EnvioError::SinAprobacion(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn una_persona_que_dice_que_no_para_el_envio() {
    let servidor = ServidorTls::levantar(SERVIDOR, graph_de_laboratorio);
    let _ = enviador(&servidor, "dice-no");
    let mensaje = mensaje();
    let fallo = AprobacionEnvio::pedir(
        &AprobadorEnContra,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect_err("un no es un no");
    let texto = fallo.to_string();
    assert!(texto.contains("no en esta prueba"), "{texto}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn un_envio_ambiguo_no_se_reintenta() {
    // El servidor acepta el borrador y contesta `500` al envío: no consta que saliera, y por tanto
    // la clave queda en desconocido. Reintentar sería mandar un correo que puede haber salido.
    let servidor = ServidorTls::levantar(SERVIDOR, |peticion| {
        if peticion.linea.starts_with("POST /v1.0/me/messages ") {
            return (201, Vec::new(), json!({"id": ID_BORRADOR}).to_string());
        }
        (500, Vec::new(), "{}".to_owned())
    });
    let enviador = enviador(&servidor, "ambiguo");
    let mensaje = mensaje();
    let del_borrador = AprobacionEnvio::pedir(
        &AprobadorDeAcuerdo,
        ACCION_GUARDAR_BORRADOR,
        &mensaje.a_json(),
    )
    .expect("aprobación de borrador");
    let identificador = enviador
        .guardar_borrador(&mensaje, &del_borrador)
        .expect("el borrador se guarda");

    let carga = json!({"borrador": identificador, "mensaje": mensaje.a_json()});
    let primera = AprobacionEnvio::pedir(&AprobadorDeAcuerdo, ACCION_ENVIAR, &carga)
        .expect("aprobación de envío");
    let fallo = enviador
        .enviar(&identificador, &mensaje, &primera)
        .expect_err("un 500 no es un envío confirmado");
    assert!(
        matches!(fallo, EnvioError::Proveedor { estado: 500 }),
        "{fallo:?}"
    );

    let segunda = AprobacionEnvio::pedir(&AprobadorDeAcuerdo, ACCION_ENVIAR, &carga)
        .expect("aprobación de envío repetida");
    let fallo = enviador
        .enviar(&identificador, &mensaje, &segunda)
        .expect_err("un envío ambiguo no se reintenta");
    assert!(matches!(fallo, EnvioError::Desconocido), "{fallo:?}");
}

#[test]
fn el_registro_sobrevive_al_proceso() {
    let directorio = directorio("persistente");
    let ruta = directorio.join("envios.jsonl");
    {
        let registro = RegistroEnvios::abrir(&ruta).expect("el registro se abre");
        registro.reservar("huella").expect("se reserva");
        registro.confirmar("huella", "id-1").expect("se confirma");
    }
    let registro = RegistroEnvios::abrir(&ruta).expect("el registro se vuelve a abrir");
    assert_eq!(
        registro.estado("huella").expect("se lee"),
        Some(campus_mail::envio::EstadoEnvio::Enviado("id-1".to_owned()))
    );
}
