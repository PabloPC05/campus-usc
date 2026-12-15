//! El transporte de correo con TLS de verdad, contra un servidor de laboratorio.
//!
//! Lo que se prueba aquí y lo que no, porque la diferencia es el asunto de este fichero:
//!
//! - **Se prueba** que el cliente verifica el certificado (cadena, nombre y fecha) antes de mandar
//!   nada; que no hay un camino en claro; que una redirección no se sigue ni se lleva el `Bearer` a
//!   otro dominio; que un `@odata.nextLink` a otro host no sale; que el tope de bytes corta mientras
//!   se lee; que una cabecera con un salto de línea no llega al cable; que un error no repite el
//!   token; y que lo que vuelve cumple el contrato.
//! - **No se prueba** —no se puede desde aquí— que el tenant de una universidad consienta
//!   `Mail.Read`. Eso no lo demuestra un certificado sintético: lo demuestra un administrador
//!   firmando un consentimiento, y eso está fuera de este repositorio (`docs/CORREO-TRANSPORTE.md`).
//!
//! El servidor es un socket de `127.0.0.1` con una CA sintética
//! (`rust/fixtures/correo/tls`, generada por `rust/tools/correo-tls/generar-fixtures-tls.sh`). Ni
//! una prueba sale de la máquina.

mod comun;

use campus_mail::graph::Grafo;
use campus_mail::http::{ConexionHttp, HttpError, PedidoHttp, TokenAcceso};
use campus_mail::motor::{MotorCorreo, MotorError};
use campus_mail::transporte::{Configuracion, PoliticaCorreo, TransporteTls};
use serde_json::{Value, json};

use comun::Preparada;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Espera, con fecha límite, a que se cumpla una condición del servidor.
///
/// El servidor vive en otro hilo: cuando el cliente rechaza un certificado, el contador de fallos se
/// incrementa un instante después. Una prueba que mire el contador sin esperar compite con ese hilo
/// y falla una vez de cada cien, que es la peor clase de prueba.
fn esperar(condicion: impl Fn() -> bool) -> bool {
    let limite = Instant::now() + Duration::from_secs(5);
    while Instant::now() < limite {
        if condicion() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    condicion()
}
use comun::tls::{AJENO, CA_SINTETICA, CADUCADO, INTRUSO, SERVIDOR, ServidorTls};

const CUENTA: &str = "alumno@usc.test";
const TOKEN: &str = "token-de-laboratorio-no-real";

fn transporte(config: &Configuracion) -> TransporteTls {
    TransporteTls::nuevo(
        PoliticaCorreo::bucle_local_de_pruebas(),
        config,
        "127.0.0.1",
    )
    .expect("el cliente TLS se construye")
}

fn transporte_de_pruebas() -> TransporteTls {
    transporte(&Configuracion::de_pruebas(CA_SINTETICA.to_vec()))
}

fn grafo(servidor: &ServidorTls) -> Grafo<TransporteTls> {
    Grafo::nuevo(
        transporte_de_pruebas(),
        servidor.base_graph(),
        TokenAcceso::nuevo(TOKEN),
        CUENTA,
    )
}

fn json_ok(cuerpo: &Value) -> Preparada {
    (
        200,
        vec![("Content-Type".to_owned(), "application/json".to_owned())],
        cuerpo.to_string(),
    )
}

fn mensaje_graph(id: &str, asunto: &str) -> Value {
    json!({
        "id": id,
        "subject": asunto,
        "from": {"emailAddress": {"name": "Secretaría", "address": "secretaria@usc.test"}},
        "toRecipients": [{"emailAddress": {"address": CUENTA}}],
        "receivedDateTime": "2026-02-03T08:15:00Z",
        "bodyPreview": "Adjunto el resguardo.",
        "isRead": false,
        "conversationId": "conv-resguardo"
    })
}

#[test]
fn la_busqueda_viaja_por_tls_con_el_bearer_y_vuelve_por_el_contrato() {
    let servidor = ServidorTls::levantar(SERVIDOR, |peticion| {
        if peticion.ruta().starts_with("/v1.0/me/messages?") {
            return json_ok(&json!({"value": [mensaje_graph("AAMk1", "Resguardo de matrícula")]}));
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let respuesta = grafo(&servidor)
        .buscar(&json!({"cuenta": CUENTA, "texto": "resguardo"}))
        .expect("la búsqueda cumple el contrato");

    // El contrato: `mensajes` y `siguiente_pagina`, nada más.
    let objeto = respuesta.as_object().expect("la respuesta es un objeto");
    assert!(objeto.contains_key("mensajes"));
    assert!(objeto.contains_key("siguiente_pagina"));
    assert_eq!(
        objeto.len(),
        2,
        "la raíz de la respuesta está cerrada: {objeto:?}"
    );

    // Y el cable: lo que llegó al servidor es un pedido de Graph con el bearer puesto.
    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 1);
    assert_eq!(
        peticiones[0].cabecera("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert!(peticiones[0].ruta().starts_with("/v1.0/me/messages?"));
}

#[test]
fn un_certificado_de_otra_raiz_se_rechaza_antes_de_mandar_nada() {
    let servidor = ServidorTls::levantar(INTRUSO, |_| json_ok(&json!({"value": []})));
    let fallo = grafo(&servidor)
        .buscar(&json!({"cuenta": CUENTA}))
        .expect_err("una raíz que no se conoce no entra");
    // El adaptador lo llama «no puedo con más»; lo que importa es que no hubo datos.
    assert!(matches!(fallo, MotorError::Limite { .. }), "{fallo:?}");
    let texto = fallo.to_string().to_lowercase();
    assert!(
        texto.contains("tls") || texto.contains("conectar"),
        "{texto}"
    );
    assert_eq!(servidor.peticiones().len(), 0, "no se mandó ni un pedido");
    assert!(
        esperar(|| servidor.fallos_de_tls() >= 1),
        "el apretón de manos falló"
    );
}

#[test]
fn un_certificado_caducado_se_rechaza() {
    let servidor = ServidorTls::levantar(CADUCADO, |_| json_ok(&json!({"value": []})));
    let fallo = transporte_de_pruebas()
        .enviar(&PedidoHttp::get(format!(
            "{}/v1.0/me/messages",
            servidor.base()
        )))
        .expect_err("un certificado fuera de plazo no entra");
    assert!(matches!(fallo, HttpError::Transporte(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
    assert!(esperar(|| servidor.fallos_de_tls() >= 1));
}

#[test]
fn un_certificado_de_otro_nombre_se_rechaza() {
    let servidor = ServidorTls::levantar(AJENO, |_| json_ok(&json!({"value": []})));
    let fallo = transporte_de_pruebas()
        .enviar(&PedidoHttp::get(format!(
            "{}/v1.0/me/messages",
            servidor.base()
        )))
        .expect_err("un certificado para otro nombre no entra");
    assert!(matches!(fallo, HttpError::Transporte(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
    assert!(esperar(|| servidor.fallos_de_tls() >= 1));
}

#[test]
fn sin_la_raiz_sintetica_el_servidor_de_laboratorio_no_entra() {
    // La configuración del producto: solo las raíces de `webpki-roots`. Un certificado sintético no
    // encadena con ninguna, así que no hay lectura… y no hay un camino en claro al que caer.
    let servidor = ServidorTls::levantar(SERVIDOR, |_| json_ok(&json!({"value": []})));
    let fallo = transporte(&Configuracion::default())
        .enviar(&PedidoHttp::get(format!(
            "{}/v1.0/me/messages",
            servidor.base()
        )))
        .expect_err("el producto no confía en una CA sintética");
    assert!(matches!(fallo, HttpError::Transporte(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn una_redireccion_a_otro_host_no_se_sigue_ni_se_lleva_el_token() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| {
        (
            302,
            vec![(
                "Location".to_owned(),
                "https://evil.test/v1.0/me/messages".to_owned(),
            )],
            String::new(),
        )
    });
    let pedido = PedidoHttp::get(format!("{}/v1.0/me/messages", servidor.base()))
        .con_cabecera("Authorization", format!("Bearer {TOKEN}"));
    let fallo = transporte_de_pruebas()
        .enviar(&pedido)
        .expect_err("un 302 no es una lectura");
    match &fallo {
        HttpError::Redireccion { estado, destino } => {
            assert_eq!(*estado, 302);
            assert_eq!(destino, "evil.test");
        }
        otro => panic!("se esperaba una redirección rechazada: {otro:?}"),
    }
    let texto = fallo.to_string();
    assert!(!texto.contains(TOKEN), "el error repite el token: {texto}");
    // Un solo pedido: la redirección no se siguió, así que a `evil.test` no se fue.
    assert_eq!(servidor.peticiones().len(), 1);
}

#[test]
fn un_302_al_mismo_host_tampoco_se_sigue() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| {
        (
            302,
            vec![("Location".to_owned(), "/v1.0/me/messages?$top=1".to_owned())],
            String::new(),
        )
    });
    let fallo = transporte_de_pruebas()
        .enviar(&PedidoHttp::get(format!(
            "{}/v1.0/me/messages",
            servidor.base()
        )))
        .expect_err("seguir redirecciones no es un atajo, es otra puerta");
    assert!(matches!(fallo, HttpError::Redireccion { .. }), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 1);
}

#[test]
fn un_nextlink_a_otro_host_no_sale_del_proceso() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| json_ok(&json!({"value": []})));
    let fallo = grafo(&servidor)
        .buscar(&json!({
            "cuenta": CUENTA,
            "pagina": "g:https://evil.test/v1.0/me/messages?$skip=2"
        }))
        .expect_err("una página de otro host no se pide");
    assert!(matches!(fallo, MotorError::SinPermiso { .. }), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn un_nextlink_del_mismo_host_se_pide() {
    // Graph devuelve `@odata.nextLink` **absoluto**. El servidor de pruebas no conoce su puerto
    // hasta que está levantado, así que la base se rellena después y el manejador la lee al atender.
    let base = Arc::new(Mutex::new(String::new()));
    let base_del_manejador = Arc::clone(&base);
    let servidor = ServidorTls::levantar(SERVIDOR, move |peticion| {
        let base = base_del_manejador
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        if peticion.ruta().contains("$skiptoken=pagina-2") {
            return json_ok(&json!({"value": [mensaje_graph("AAMk2", "Segunda página")]}));
        }
        json_ok(&json!({
            "value": [mensaje_graph("AAMk1", "Primera página")],
            "@odata.nextLink": format!("{base}/v1.0/me/messages?$skiptoken=pagina-2")
        }))
    });
    if let Ok(mut guardia) = base.lock() {
        *guardia = servidor.base().to_owned();
    }
    let motor = grafo(&servidor);
    let primera = motor
        .buscar(&json!({"cuenta": CUENTA, "limite": 1}))
        .expect("la primera página cumple el contrato");
    let siguiente = primera
        .get("siguiente_pagina")
        .and_then(Value::as_str)
        .expect("hay una página siguiente");
    assert!(
        siguiente.ends_with("/v1.0/me/messages?$skiptoken=pagina-2"),
        "{siguiente}"
    );
    let segunda = motor
        .buscar(&json!({"cuenta": CUENTA, "pagina": siguiente}))
        .expect("la segunda página también cumple el contrato");
    assert_eq!(
        segunda
            .get("mensajes")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(servidor.peticiones().len(), 2);
}

#[test]
fn el_tope_de_paginas_frena_la_persecucion() {
    let base = Arc::new(Mutex::new(String::new()));
    let base_del_manejador = Arc::clone(&base);
    let servidor = ServidorTls::levantar(SERVIDOR, move |_| {
        let base = base_del_manejador
            .lock()
            .map(|b| b.clone())
            .unwrap_or_default();
        json_ok(&json!({
            "value": [mensaje_graph("AAMk", "Más")],
            "@odata.nextLink": format!("{base}/v1.0/me/messages?$skiptoken=otra")
        }))
    });
    if let Ok(mut guardia) = base.lock() {
        *guardia = servidor.base().to_owned();
    }
    let motor = grafo(&servidor);
    let mut pagina = String::new();
    let mut peticiones = 0;
    loop {
        let solicitud = if pagina.is_empty() {
            json!({"cuenta": CUENTA, "limite": 1})
        } else {
            json!({"cuenta": CUENTA, "pagina": pagina})
        };
        match motor.buscar(&solicitud) {
            Ok(respuesta) => {
                peticiones += 1;
                pagina = respuesta
                    .get("siguiente_pagina")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                assert!(!pagina.is_empty(), "el servidor de pruebas siempre pagina");
            }
            Err(fallo) => {
                assert!(matches!(fallo, MotorError::SinPermiso { .. }), "{fallo:?}");
                break;
            }
        }
        assert!(peticiones < 100, "el freno de páginas no frenó");
    }
    // La primera página no lleva `$skiptoken`; las siguientes, hasta el freno.
    assert_eq!(peticiones, campus_mail::transporte::MAX_PAGINAS + 1);
}

#[test]
fn el_tope_de_bytes_corta_mientras_se_lee() {
    let grande = "x".repeat(4 * 1024);
    let servidor = ServidorTls::levantar(SERVIDOR, move |_| {
        (200, Vec::new(), format!("{{\"value\":[\"{grande}\"]}}"))
    });
    let config = Configuracion::de_pruebas(CA_SINTETICA.to_vec()).con_max_bytes(512);
    let fallo = transporte(&config)
        .enviar(&PedidoHttp::get(format!(
            "{}/v1.0/me/messages",
            servidor.base()
        )))
        .expect_err("un cuerpo de cuatro kilobytes no cabe en quinientos doce bytes");
    assert!(matches!(fallo, HttpError::Limite(_)), "{fallo:?}");
}

#[test]
fn una_cabecera_con_salto_de_linea_no_llega_al_cable() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| json_ok(&json!({"value": []})));
    let pedido = PedidoHttp::get(format!("{}/v1.0/me/messages", servidor.base()))
        .con_cabecera("X-Inocente", "valor\r\nAuthorization: Bearer inyectado");
    let fallo = transporte_de_pruebas()
        .enviar(&pedido)
        .expect_err("una cabecera con CRLF es una inyección");
    assert!(matches!(fallo, HttpError::Peticion(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn una_cabecera_que_pone_el_transporte_se_rechaza() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| json_ok(&json!({"value": []})));
    let pedido = PedidoHttp::get(format!("{}/v1.0/me/messages", servidor.base()))
        .con_cabecera("Host", "graph.microsoft.com");
    let fallo = transporte_de_pruebas()
        .enviar(&pedido)
        .expect_err("el host lo pone el transporte");
    assert!(matches!(fallo, HttpError::Peticion(_)), "{fallo:?}");
    assert_eq!(servidor.peticiones().len(), 0);
}

#[test]
fn el_error_de_un_401_no_repite_el_token() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| {
        (
            401,
            vec![(
                "WWW-Authenticate".to_owned(),
                "Bearer error=\"invalid_token\"".to_owned(),
            )],
            "{\"error\":{\"code\":\"InvalidAuthenticationToken\"}}".to_owned(),
        )
    });
    let fallo = grafo(&servidor)
        .buscar(&json!({"cuenta": CUENTA}))
        .expect_err("sin consentimiento no hay lectura");
    assert!(matches!(fallo, MotorError::SinPermiso { .. }), "{fallo:?}");
    let texto = format!("{fallo:?} {fallo}");
    assert!(!texto.contains(TOKEN), "el error repite el token: {texto}");
}

#[test]
fn un_cuerpo_que_no_es_json_no_se_interpreta() {
    let servidor = ServidorTls::levantar(SERVIDOR, |_| {
        (200, Vec::new(), "esto no es JSON".to_owned())
    });
    let fallo = grafo(&servidor)
        .buscar(&json!({"cuenta": CUENTA}))
        .expect_err("un cuerpo que no es JSON no es una búsqueda");
    assert!(matches!(fallo, MotorError::Contrato(_)), "{fallo:?}");
}

#[test]
fn las_carpetas_van_por_la_ruta_permitida() {
    let servidor = ServidorTls::levantar(SERVIDOR, |peticion| {
        if peticion.ruta().starts_with("/v1.0/me/mailFolders?$top=") {
            return json_ok(&json!({"value": [
                {"displayName": "Bandeja de entrada", "wellKnownName": "inbox", "unreadItemCount": 2}
            ]}));
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let respuesta = grafo(&servidor)
        .carpetas(CUENTA)
        .expect("las carpetas cumplen el contrato");
    assert_eq!(
        respuesta
            .get("carpetas")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(servidor.peticiones().len(), 1);
}
