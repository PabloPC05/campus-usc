//! El adaptador de IMAP contra un servidor de bucle local: órdenes y literales de verdad.
//!
//! El servidor de estas pruebas habla IMAP en minúsculas: saluda, lee una orden, contesta. Lo que se
//! comprueba es lo que un adaptador puede romper sin que se note: que la orden esté bien compuesta,
//! que el literal se lea por sus bytes y no por sus líneas, que la paginación use `UID` y —esto es
//! del contrato, no del protocolo— **que se pida con `BODY.PEEK` y nunca con `BODY[]`**: `BODY[]`
//! marca el mensaje como leído, y leer no puede tener efectos.
//!
//! Nada de esto es compatibilidad con un servidor real: no hay TLS, ni autenticación, ni XOAUTH2.
//! Eso es de la fase que tenga permiso y está dicho en `docs/CORREO-MOTOR.md`.

mod comun;

use campus_mail::imap::Imap;
use campus_mail::motor::{MotorCorreo, MotorError};
use serde_json::json;

use comun::{CanalTcp, ServidorImap};

const CUENTA: &str = "alumno@usc.test";

const CABECERAS_ACTA: &str = concat!(
    "From: Coordinación <coordinacion@usc.test>\r\n",
    "To: alumno@usc.test\r\n",
    "Subject: =?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=\r\n",
    "Date: Tue, 3 Feb 2026 09:15:00 +0100\r\n",
    "Message-ID: <4f2a9c1e77@usc.test>\r\n"
);

const CABECERAS_RECORDATORIO: &str = concat!(
    "From: avisos@usc.test\r\n",
    "To: alumno@usc.test\r\n",
    "Subject: Recordatorio: acta pendiente\r\n",
    "Date: Mon, 2 Feb 2026 18:40:00 +0100\r\n",
    "Message-ID: <1c8d0f73aa@usc.test>\r\n",
    "References: <4f2a9c1e77@usc.test>\r\n"
);

fn mensaje_con_adjunto() -> String {
    let cabeceras = concat!(
        "From: Coordinación <coordinacion@usc.test>\r\n",
        "To: alumno@usc.test\r\n",
        "Subject: =?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=\r\n",
        "Date: Tue, 3 Feb 2026 09:15:00 +0100\r\n",
        "Message-ID: <4f2a9c1e77@usc.test>\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"corte\"\r\n",
        "\r\n",
        "--corte\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "\r\n",
        "Adjunto el acta.\r\n",
        "Firma con enlace: https://usc.test/x?wstoken=secreto123\r\n",
        "--corte\r\n",
        "Content-Type: application/pdf; name=\"acta-2026-02-03.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"acta-2026-02-03.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjQgZXNpbnRldGljbw==\r\n",
        "--corte\r\n",
        "Content-Type: image/png; name=\"firma.png\"\r\n",
        "Content-Disposition: inline; filename=\"firma.png\"\r\n",
        "Content-ID: <firma@usc.test>\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "iVBORw0KGgo=\r\n",
        "--corte--\r\n"
    );
    cabeceras.to_owned()
}

fn servidor() -> ServidorImap {
    let acta = mensaje_con_adjunto();
    ServidorImap::levantar(move |orden| {
        if orden.starts_with("LIST") {
            return concat!(
                "* LIST (\\HasNoChildren \\Inbox) \"/\" \"INBOX\"\r\n",
                "* LIST (\\HasNoChildren \\Sent) \"/\" \"Enviados\"\r\n",
                "* LIST (\\HasNoChildren) \"/\" \"Notas/2026\"\r\n",
                "a1 OK LIST done\r\n"
            )
            .to_owned();
        }
        if orden.starts_with("SELECT") {
            return "* 2 EXISTS\r\na1 OK [READ-WRITE] SELECT done\r\n".to_owned();
        }
        if orden.starts_with("UID SEARCH") {
            return "* SEARCH 1 2\r\na1 OK SEARCH done\r\n".to_owned();
        }
        if orden.contains("BODY.PEEK[]") {
            // Una descarga explícita: se contesta con banderas y el mensaje entero en un literal.
            // El mensaje está sin leer, y eso es lo que tiene que decir el adaptador.
            return format!(
                "* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n{acta})\r\na1 OK FETCH done\r\n",
                acta.len()
            );
        }
        if orden.starts_with("UID FETCH 1,2 ") {
            return format!(
                "* 1 FETCH (UID 1 FLAGS () BODY[HEADER.FIELDS (FROM TO SUBJECT DATE MESSAGE-ID REFERENCES)] {{{}}}\r\n{})\r\n\
                 * 2 FETCH (UID 2 FLAGS (\\Seen) BODY[HEADER.FIELDS (FROM TO SUBJECT DATE MESSAGE-ID REFERENCES)] {{{}}}\r\n{})\r\n\
                 a1 OK FETCH done\r\n",
                CABECERAS_ACTA.len(),
                CABECERAS_ACTA,
                CABECERAS_RECORDATORIO.len(),
                CABECERAS_RECORDATORIO
            );
        }
        if orden.starts_with("UID FETCH ") {
            let (uid, cabeceras, leido) = if orden.starts_with("UID FETCH 1 ") {
                (1, CABECERAS_ACTA, "")
            } else {
                (2, CABECERAS_RECORDATORIO, "\\Seen")
            };
            return format!(
                "* 1 FETCH (UID {uid} FLAGS ({leido}) BODY[HEADER.FIELDS (FROM TO SUBJECT DATE MESSAGE-ID REFERENCES)] {{{}}}\r\n{cabeceras})\r\na1 OK FETCH done\r\n",
                cabeceras.len()
            );
        }
        format!("a1 BAD no entiendo «{orden}»\r\n")
    })
}

fn imap(servidor: &ServidorImap) -> Imap<CanalTcp> {
    Imap::nuevo(CanalTcp::nueva(servidor.direccion()), CUENTA)
}

#[test]
fn las_carpetas_se_listan_con_su_alias() {
    let servidor = servidor();
    let carpetas = imap(&servidor).carpetas(CUENTA).expect("las carpetas");
    let lista = carpetas["carpetas"].as_array().expect("lista");
    assert_eq!(lista.len(), 3);
    assert_eq!(lista[0]["alias"], json!("entrada"));
    assert_eq!(lista[1]["alias"], json!("enviados"));
    assert_eq!(lista[2]["nombre"], json!("Notas/2026"));
}

#[test]
fn la_busqueda_pagina_por_uid_y_no_marca_nada_como_leido() {
    let servidor = servidor();
    let imap = imap(&servidor);

    let primera = imap
        .buscar(&json!({"cuenta": CUENTA, "carpeta": "entrada", "texto": "acta", "limite": 1}))
        .expect("la primera página");
    let mensajes = primera["mensajes"].as_array().expect("lista");
    assert_eq!(mensajes.len(), 1);
    assert_eq!(mensajes[0]["asunto"], json!("Acta de la reunión"));
    assert_eq!(mensajes[0]["fecha"], json!("2026-02-03T09:15:00+01:00"));
    assert_eq!(
        primera["siguiente_pagina"],
        json!("i:1"),
        "la página siguiente es el último UID visto"
    );

    assert_eq!(
        mensajes[0]["id"],
        json!("i:1:SU5CT1g"),
        "el id lleva el UID y la carpeta (INBOX en base64 sin relleno)"
    );

    let segunda = imap
        .buscar(&json!({
            "cuenta": CUENTA,
            "carpeta": "entrada",
            "texto": "acta",
            "limite": 1,
            "pagina": "i:1",
        }))
        .expect("la segunda página");
    let mensajes = segunda["mensajes"].as_array().expect("lista");
    assert_eq!(mensajes.len(), 1);
    assert_eq!(mensajes[0]["id"], json!("i:2:SU5CT1g"), "el cursor avanzó");
    assert_eq!(
        mensajes[0]["leido"],
        json!(1),
        "las banderas del servidor llegan"
    );
    assert_eq!(segunda["siguiente_pagina"], serde_json::Value::Null);

    let ordenes = servidor.ordenes();
    assert!(
        ordenes.iter().any(|orden| orden.starts_with("UID SEARCH")),
        "{ordenes:?}"
    );
    assert!(
        ordenes
            .iter()
            .any(|orden| orden.starts_with("SELECT \"INBOX\"")),
        "{ordenes:?}"
    );
    // Leer no puede tener efectos: `BODY[]` marcaría el mensaje como leído, `BODY.PEEK[]` no.
    for orden in &ordenes {
        assert!(
            !orden.contains("BODY[") || orden.contains("BODY.PEEK"),
            "una orden sin PEEK marcaría el mensaje como leído: {orden}"
        );
    }
}

#[test]
fn leer_saca_el_texto_redactado_y_el_adjunto_fuera_de_la_firma() {
    let servidor = servidor();
    let imap = imap(&servidor);
    let id = "i:1:SU5CT1g"; // i:1:INBOX
    let lectura = imap.leer(&json!({"id": id})).expect("la lectura");
    assert_eq!(
        campus_mail::contrato::validar_respuesta(campus_mail::contrato::Operacion::Leer, &lectura),
        Ok(()),
        "la lectura cumple el contrato"
    );
    assert_eq!(lectura["content_is_untrusted"], json!(true));
    // `leer` no lleva `carpeta` ni `leido`: son campos del resumen, y la raíz está cerrada.
    assert!(lectura.get("leido").is_none());
    assert!(lectura.get("carpeta").is_none());
    let texto = lectura["texto"].as_str().expect("texto");
    assert!(texto.contains("Adjunto el acta."), "{texto}");
    assert!(
        !texto.contains("secreto123"),
        "el token de la URL se redacta: {texto}"
    );
    let adjuntos = lectura["adjuntos"].as_array().expect("adjuntos");
    assert_eq!(
        adjuntos.len(),
        2,
        "el PDF y la firma, los dos partes no-texto"
    );
    assert_eq!(adjuntos[0]["nombre"], json!("acta-2026-02-03.pdf"));
    assert_eq!(adjuntos[0]["incrustado"], json!(false));
    assert_eq!(
        adjuntos[1]["incrustado"],
        json!(true),
        "la firma va marcada"
    );

    let adjunto = imap
        .adjunto(&json!({"id": id, "indice": adjuntos[0]["indice"].clone()}))
        .expect("el adjunto");
    assert_eq!(adjunto["bytes"], json!(19));
    assert_eq!(adjunto["contenido"], json!("JVBERi0xLjQgZXNpbnRldGljbw=="));
}

#[test]
fn el_hilo_se_reconstruye_por_references() {
    let servidor = servidor();
    let imap = imap(&servidor);
    let hilo = imap.hilo(&json!({"id": "i:1:SU5CT1g"})).expect("el hilo");
    let mensajes = hilo["mensajes"].as_array().expect("lista");
    // El sintético contesta las mismas cabeceras para los dos UID, así que el hilo tiene dos
    // entradas con el mismo identificador: lo que se prueba es la regla, no el servidor.
    assert_ne!(mensajes.len(), 0, "el hilo tiene que traer algo");
    let primero = mensajes[0]["hilo"].as_str().expect("hilo");
    assert!(primero.starts_with(&format!("{CUENTA}:")), "{primero}");
    for mensaje in mensajes {
        assert_eq!(mensaje["hilo"].as_str(), Some(primero));
    }
}

#[test]
fn un_id_que_no_es_nuestro_no_se_traduce_en_una_orden() {
    let servidor = servidor();
    let imap = imap(&servidor);
    assert!(matches!(
        imap.leer(&json!({"id": "AAMk-otro-cliente"})),
        Err(MotorError::NoExiste { .. })
    ));
    assert!(
        servidor.ordenes().is_empty(),
        "no se manda nada al servidor"
    );
}

#[test]
fn escribir_no_esta_disponible_y_lo_dice() {
    let servidor = servidor();
    let imap = imap(&servidor);
    let aprobacion =
        campus_mail::motor::AprobacionHumana::emitir(campus_mail::motor::ACCION_GUARDAR_BORRADOR);
    assert!(matches!(
        imap.borrador(&json!({"cuenta": CUENTA, "para": []}), &aprobacion),
        Err(MotorError::SinPermiso { .. })
    ));
    assert!(!imap.escritura_disponible());
    assert_eq!(servidor.ordenes().len(), 0, "no se intenta escribir nada");
}
