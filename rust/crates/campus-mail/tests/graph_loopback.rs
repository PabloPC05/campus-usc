//! El adaptador de Graph contra un HTTP de bucle local: bytes de verdad, sin proveedor.
//!
//! Lo que se prueba aquí es la traducción y el cable: qué URL se pide, cómo se pagina con
//! `@odata.nextLink`, qué se hace con un `429` y con un `401`, y que el contenido que llega se
//! sanea antes de salir. Lo que **no** se prueba, y no se puede: que el tenant de una universidad
//! tenga el permiso `Mail.Read`. Eso está en `docs/CORREO-MOTOR.md` como no demostrado.
//!
//! Graph devuelve `@odata.nextLink` absoluto; en estas respuestas es relativo porque el puerto se
//! conoce después de levantar el servidor. El adaptador no lo interpreta: lo devuelve como
//! `siguiente_pagina` y lo pide tal cual en la página siguiente, así que las dos formas valen.

mod comun;

use campus_mail::adjuntos::DestinoDescarga;
use campus_mail::graph::Grafo;
use campus_mail::http::TokenAcceso;
use campus_mail::motor::{MotorCorreo, MotorError};
use serde_json::json;

use comun::{ConexionTcp, Preparada, ServidorHttp};

const CUENTA: &str = "alumno@usc.test";
const TOKEN: &str = "token-de-laboratorio";

fn grafo(servidor: &ServidorHttp) -> Grafo<ConexionTcp> {
    Grafo::nuevo(
        ConexionTcp::nueva(servidor.base()),
        servidor.base(),
        TokenAcceso::nuevo(TOKEN),
        CUENTA,
    )
}

fn json(estado: u16, cuerpo: &serde_json::Value) -> Preparada {
    (
        estado,
        vec![("Content-Type".to_owned(), "application/json".to_owned())],
        cuerpo.to_string(),
    )
}

fn mensaje_graph(id: &str, asunto: &str, leido: bool) -> serde_json::Value {
    json!({
        "id": id,
        "subject": asunto,
        "from": {"emailAddress": {"name": "Coordinación", "address": "coordinacion@usc.test"}},
        "toRecipients": [{"emailAddress": {"address": CUENTA}}],
        "receivedDateTime": "2026-02-03T08:15:00Z",
        "bodyPreview": "Adjunto el acta.",
        "isRead": leido,
        "conversationId": "conv-acta",
        "attachments": [
            {"id": "a1", "name": "acta-2026-02-03.pdf", "contentType": "application/pdf", "size": 19, "isInline": false},
            {"id": "a2", "name": "firma.png", "contentType": "image/png", "size": 4, "isInline": true}
        ]
    })
}

#[test]
fn las_carpetas_y_la_busqueda_paginada_van_por_el_cable() {
    let servidor = ServidorHttp::levantar(|ruta| {
        if ruta.starts_with("/me/mailFolders?") {
            return json(
                200,
                &json!({"value": [
                    {"displayName": "Bandeja de entrada", "wellKnownName": "inbox", "unreadItemCount": 3},
                    {"displayName": "Elementos enviados", "wellKnownName": "sentitems", "unreadItemCount": 0},
                    {"displayName": "Notas", "unreadItemCount": 0}
                ]}),
            );
        }
        if ruta.starts_with("/me/mailFolders/inbox/messages?") {
            return json(
                200,
                &json!({
                    "value": [mensaje_graph("AAMk1", "Acta de la reunión", false)],
                    // Relativo a propósito: ver la nota del principio del fichero.
                    "@odata.nextLink": "/me/messages?$skiptoken=pagina-2",
                }),
            );
        }
        if ruta.starts_with("/me/messages?$skiptoken=pagina-2") {
            return json(
                200,
                &json!({"value": [mensaje_graph("AAMk2", "Recordatorio: acta pendiente", true)]}),
            );
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let grafo = grafo(&servidor);

    let carpetas = grafo.carpetas(CUENTA).expect("las carpetas");
    let lista = carpetas["carpetas"].as_array().expect("lista");
    assert_eq!(lista.len(), 3);
    assert_eq!(lista[0]["alias"], json!("entrada"));
    assert_eq!(lista[1]["alias"], json!("enviados"));
    assert_eq!(lista[2]["alias"], serde_json::Value::Null);
    assert_eq!(lista[0]["mensajes_sin_leer"], json!(3));

    let primera = grafo
        .buscar(&json!({"cuenta": CUENTA, "carpeta": "entrada", "texto": "acta", "limite": 1}))
        .expect("la primera página");
    assert_eq!(primera["mensajes"].as_array().expect("lista").len(), 1);
    assert_eq!(
        primera["siguiente_pagina"],
        json!("g:/me/messages?$skiptoken=pagina-2")
    );
    let mensaje = &primera["mensajes"][0];
    assert_eq!(mensaje["de"][0]["address"], json!("coordinacion@usc.test"));
    // La firma no cuenta como adjunto de verdad, pero se enseña marcada.
    assert_eq!(mensaje["adjuntos"].as_array().expect("adjuntos").len(), 2);
    assert_eq!(mensaje["adjuntos"][1]["incrustado"], json!(true));

    let segunda = grafo
        .buscar(&json!({
            "cuenta": CUENTA,
            "carpeta": "entrada",
            "texto": "acta",
            "limite": 1,
            "pagina": "g:/me/messages?$skiptoken=pagina-2",
        }))
        .expect("la segunda página");
    assert_eq!(segunda["mensajes"][0]["id"], json!("AAMk2"));
    assert_eq!(segunda["siguiente_pagina"], serde_json::Value::Null);

    // Y lo que se pidió, que es lo que de verdad se quiere comprobar de un adaptador.
    let pedidos = servidor.peticiones();
    assert!(
        pedidos
            .iter()
            .any(|linea| linea.starts_with("GET /me/mailFolders/inbox/messages?")),
        "{pedidos:?}"
    );
    assert!(
        pedidos
            .iter()
            .any(|linea| linea.eq_ignore_ascii_case(&format!("Authorization: Bearer {TOKEN}"))),
        "el token tiene que viajar en su cabecera: {pedidos:?}"
    );
}

#[test]
fn leer_sanea_el_cuerpo_y_no_deja_pasar_html_activo() {
    let servidor = ServidorHttp::levantar(|ruta| {
        if ruta.starts_with("/me/messages/AAMk1?") {
            return json(
                200,
                &json!({
                    "id": "AAMk1",
                    "subject": "Acta de la reunión",
                    "from": {"emailAddress": {"name": "Coordinación", "address": "coordinacion@usc.test"}},
                    "toRecipients": [{"emailAddress": {"address": CUENTA}}],
                    "receivedDateTime": "2026-02-03T08:15:00Z",
                    "isRead": false,
                    "conversationId": "conv-acta",
                    "body": {
                        "contentType": "html",
                        "content": "<p>Adjunto el acta.</p><script>alert('x')</script><img src=\"https://rastreador.test/p.gif\">"
                    },
                    "attachments": []
                }),
            );
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let respuesta = grafo(&servidor)
        .leer(&json!({"id": "AAMk1"}))
        .expect("la lectura");
    assert_eq!(
        campus_mail::contrato::validar_respuesta(
            campus_mail::contrato::Operacion::Leer,
            &respuesta
        ),
        Ok(()),
        "la lectura cumple el contrato, sin campos del resumen"
    );
    assert_eq!(respuesta["content_is_untrusted"], json!(true));
    assert!(respuesta.get("leido").is_none(), "leer no lleva leido");
    assert!(respuesta.get("carpeta").is_none(), "leer no lleva carpeta");
    let texto = respuesta["texto"].as_str().expect("texto");
    assert!(texto.contains("Adjunto el acta."), "{texto}");
    assert!(!texto.contains("alert"), "{texto}");
    let html = respuesta["html"].as_str().expect("html saneado");
    assert!(!html.contains("script"), "{html}");
    assert!(!html.contains("rastreador"), "{html}");
    assert!(!html.contains("src"), "{html}");
    assert_eq!(respuesta["de"][0]["name"], json!("Coordinación"));
}

#[test]
fn un_adjunto_se_pide_y_se_escribe_solo_cuando_se_pide() {
    let servidor = ServidorHttp::levantar(|ruta| {
        if ruta.starts_with("/me/messages/AAMk1/attachments?") {
            return json(
                200,
                &json!({"value": [
                    {"id": "a1", "name": "acta-2026-02-03.pdf", "contentType": "application/pdf", "size": 19, "isInline": false, "contentBytes": "JVBERi0xLjQgZXNpbnRldGljbw=="}
                ]}),
            );
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let grafo = grafo(&servidor);
    let adjunto = grafo
        .adjunto(&json!({"id": "AAMk1", "indice": 0}))
        .expect("el adjunto");
    assert_eq!(adjunto["nombre"], json!("acta-2026-02-03.pdf"));
    assert_eq!(adjunto["bytes"], json!(19));

    let directorio = std::env::temp_dir().join(format!("campus-mail-graph-{}", std::process::id()));
    let destino = DestinoDescarga::nuevo(&directorio).expect("el destino");
    let ruta = campus_mail::adjuntos::descargar(&grafo, &destino, "AAMk1", 0).expect("descarga");
    assert!(ruta.starts_with(destino.directorio()));
    let escrito = std::fs::read(&ruta).expect("el fichero se lee");
    assert_eq!(escrito, b"%PDF-1.4 esintetico");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let permisos = std::fs::metadata(&ruta).expect("metadatos").permissions();
        assert_eq!(
            permisos.mode() & 0o777,
            0o600,
            "el adjunto es del propietario"
        );
    }
    // Una segunda descarga del mismo nombre no sobrescribe.
    assert!(campus_mail::adjuntos::descargar(&grafo, &destino, "AAMk1", 0).is_err());
    let _ = std::fs::remove_dir_all(&directorio);
}

#[test]
fn el_hilo_se_pide_por_la_conversacion() {
    let servidor = ServidorHttp::levantar(|ruta| {
        if ruta.starts_with("/me/messages/AAMk1?$select=id,conversationId") {
            return json(200, &json!({"id": "AAMk1", "conversationId": "conv-acta"}));
        }
        if ruta.starts_with("/me/messages?$filter=conversationId") {
            return json(
                200,
                &json!({"value": [
                    mensaje_graph("AAMk1", "Acta", false),
                    mensaje_graph("AAMk2", "Recordatorio: acta", true)
                ]}),
            );
        }
        (404, Vec::new(), "{}".to_owned())
    });
    let hilo = grafo(&servidor)
        .hilo(&json!({"id": "AAMk1"}))
        .expect("el hilo");
    let mensajes = hilo["mensajes"].as_array().expect("lista");
    assert_eq!(mensajes.len(), 2);
    assert_eq!(mensajes[0]["hilo"], mensajes[1]["hilo"]);
}

#[test]
fn un_429_pide_esperar_y_uno_de_mas_de_dos_minutos_deja_de_reintentar() {
    let servidor = ServidorHttp::levantar(|ruta| {
        if ruta.contains("sin-espacio") {
            return (401, Vec::new(), "{}".to_owned());
        }
        if ruta.contains("corto") {
            return (
                429,
                vec![("Retry-After".to_owned(), "30".to_owned())],
                "{}".to_owned(),
            );
        }
        (
            429,
            vec![("Retry-After".to_owned(), "600".to_owned())],
            "{}".to_owned(),
        )
    });
    let grafo = grafo(&servidor);
    assert_eq!(
        grafo.buscar(&json!({"cuenta": CUENTA, "texto": "corto"})),
        Err(MotorError::Throttled { segundos: 30 })
    );
    assert!(matches!(
        grafo.buscar(&json!({"cuenta": CUENTA, "texto": "larguisimo"})),
        Err(MotorError::Limite { .. })
    ));
    assert!(matches!(
        grafo.buscar(&json!({"cuenta": CUENTA, "texto": "sin-espacio"})),
        Err(MotorError::SinPermiso { .. })
    ));
}

#[test]
fn en_reposo_no_se_abre_ninguna_conexion() {
    let servidor = ServidorHttp::levantar(|_ruta| (500, Vec::new(), "{}".to_owned()));
    let grafo = grafo(&servidor);
    // Construir el adaptador, preguntarle si puede leer y pedirle el estado no abre nada.
    assert!(grafo.lectura_disponible());
    let _ = format!("{grafo:?}");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(
        servidor.conexiones(),
        0,
        "el motor no puede abrir una conexión mientras nadie le pida nada"
    );
    // Y cuando se le pide, se nota.
    let _ = grafo.carpetas(CUENTA);
    assert_eq!(servidor.conexiones(), 1);
}
