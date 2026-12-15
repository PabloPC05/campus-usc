//! Lectura pública de punta a punta contra un servidor de loopback: sin red de verdad.
//!
//! El oráculo prueba `SafePublicHttpFetcher` con un transporte falso de `httpx`; aquí el
//! equivalente es un `TcpListener` en `127.0.0.1` que sirve los mismos bytes que un fixture.
//! Se comprueban las cuatro decisiones que importan de la caché y del lector:
//!
//! 1. la primera lectura descarga y guarda;
//! 2. la segunda sale de la caché y **no** hace petición;
//! 3. caducada, se revalida con `If-None-Match` y un 304 refresca la entrada;
//! 4. si la fuente falla, se sirve la copia caducada marcada como degradada.
//!
//! Nada de esto dice nada sobre la web real de la USC: es un servidor local con un HTML escrito
//! a mano.

use std::collections::BTreeMap;

use campus_public::cache::{CachePublica, Estado, Opciones};
use campus_public::http::{
    ClienteLoopback, ErrorHttp, LectorPublico, RespuestaFija, ServidorLoopback,
};

fn rutas(pares: &[(&str, RespuestaFija)]) -> BTreeMap<String, RespuestaFija> {
    pares
        .iter()
        .map(|(ruta, respuesta)| ((*ruta).to_owned(), respuesta.clone()))
        .collect()
}

fn cache() -> CachePublica {
    CachePublica::nueva(Opciones {
        ttl_segundos: 300.0,
        obsoleta_si_error_segundos: 3_600.0,
        ..Opciones::default()
    })
    .expect("opciones válidas")
}

const PAGINA: &str =
    "<html><body><h1>Convocatorias</h1><p>Exame de Redes 15/12/2026</p></body></html>";

fn html_con_etag() -> RespuestaFija {
    let mut respuesta = RespuestaFija::html(PAGINA);
    respuesta
        .cabeceras
        .push((String::from("etag"), String::from("\"v1\"")));
    respuesta
}

#[test]
fn la_primera_lectura_descarga_y_la_segunda_sale_de_la_cache() {
    let servidor = ServidorLoopback::arrancar(rutas(&[("/gl/exames", html_con_etag())]))
        .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let url = servidor.url("/gl/exames");
    let cabeceras = BTreeMap::new();

    let primera = lector
        .leer(
            &url,
            &cabeceras,
            false,
            10.0,
            "2025-12-15T10:00:00+00:00",
            |_| Ok(()),
        )
        .expect("la primera lectura funciona");
    assert_eq!(primera.metadatos.estado, Estado::Fresca);
    assert!(!primera.metadatos.exito_cache);
    assert_eq!(primera.contenido, PAGINA.as_bytes().to_vec());
    assert_eq!(primera.metadatos.etag.as_deref(), Some("\"v1\""));
    assert_eq!(primera.metadatos.tipo_medio, "text/html");

    let segunda = lector
        .leer(
            &url,
            &cabeceras,
            false,
            20.0,
            "2025-12-15T10:00:10+00:00",
            |_| Ok(()),
        )
        .expect("la segunda lectura sale de la caché");
    assert!(segunda.metadatos.exito_cache);
    assert_eq!(segunda.metadatos.estado, Estado::Fresca);
    assert_eq!(segunda.metadatos.edad_segundos, 10.0);
    // Una sola petición: la segunda no salió a la red.
    assert_eq!(servidor.peticiones().len(), 1);
}

#[test]
fn caducada_se_revalida_con_el_etag_y_un_304_la_refresca() {
    let servidor = ServidorLoopback::arrancar(rutas(&[("/gl/exames", html_con_etag())]))
        .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let url = servidor.url("/gl/exames");
    let cabeceras = BTreeMap::new();

    lector
        .leer(
            &url,
            &cabeceras,
            false,
            10.0,
            "2025-12-15T10:00:00+00:00",
            |_| Ok(()),
        )
        .expect("primera lectura");

    // El servidor pasa a contestar 304 y la copia caduca.
    servidor.cambiar("/gl/exames", RespuestaFija::sin_cambios());
    let revalidada = lector
        .leer(
            &url,
            &cabeceras,
            false,
            500.0,
            "2025-12-15T10:08:20+00:00",
            |_| Ok(()),
        )
        .expect("la revalidación funciona");
    assert_eq!(revalidada.metadatos.estado, Estado::Revalidada);
    assert_eq!(revalidada.contenido, PAGINA.as_bytes().to_vec());

    let peticiones = servidor.peticiones();
    assert_eq!(peticiones.len(), 2);
    assert_eq!(
        peticiones[1]
            .cabeceras
            .get("if-none-match")
            .map(String::as_str),
        Some("\"v1\""),
        "la segunda petición tiene que ser condicional"
    );
}

#[test]
fn si_la_fuente_falla_sirve_la_copia_caducada_marcada() {
    let servidor = ServidorLoopback::arrancar(rutas(&[("/gl/exames", html_con_etag())]))
        .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let url = servidor.url("/gl/exames");
    let cabeceras = BTreeMap::new();

    lector
        .leer(
            &url,
            &cabeceras,
            false,
            10.0,
            "2025-12-15T10:00:00+00:00",
            |_| Ok(()),
        )
        .expect("primera lectura");

    // La fuente empieza a contestar 500.
    servidor.cambiar(
        "/gl/exames",
        RespuestaFija {
            estado: 500,
            cabeceras: Vec::new(),
            cuerpo: b"error".to_vec(),
        },
    );
    let degradada = lector
        .leer(
            &url,
            &cabeceras,
            false,
            400.0,
            "2025-12-15T10:06:40+00:00",
            |_| Ok(()),
        )
        .expect("la copia caducada sirve de respaldo");
    assert_eq!(degradada.metadatos.estado, Estado::Degradada);
    assert_eq!(
        degradada.metadatos.motivo_degradado.as_deref(),
        Some("la fuente respondió con error de servidor")
    );
    assert_eq!(degradada.contenido, PAGINA.as_bytes().to_vec());
}

#[test]
fn pasada_la_ventana_de_copia_caducada_el_fallo_se_propaga() {
    let servidor = ServidorLoopback::arrancar(rutas(&[("/gl/exames", html_con_etag())]))
        .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let url = servidor.url("/gl/exames");
    let cabeceras = BTreeMap::new();

    lector
        .leer(
            &url,
            &cabeceras,
            false,
            0.0,
            "2025-12-15T10:00:00+00:00",
            |_| Ok(()),
        )
        .expect("primera lectura");
    servidor.cambiar(
        "/gl/exames",
        RespuestaFija {
            estado: 503,
            cabeceras: Vec::new(),
            cuerpo: Vec::new(),
        },
    );
    // Muy por encima del margen de `stale-if-error`.
    let error = lector
        .leer(&url, &cabeceras, false, 10_000.0, "x", |_| Ok(()))
        .expect_err("ya no hay copia que servir");
    assert_eq!(error, ErrorHttp::Estado(503));
}

#[test]
fn lo_que_no_valida_el_llamante_no_se_guarda() {
    let servidor = ServidorLoopback::arrancar(rutas(&[("/gl/exames", html_con_etag())]))
        .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let url = servidor.url("/gl/exames");
    let cabeceras = BTreeMap::new();

    let error = lector
        .leer(
            &url,
            &cabeceras,
            false,
            10.0,
            "2025-12-15T10:00:00+00:00",
            |_| Err(String::from("el esquema de la página cambió")),
        )
        .expect_err("la validación falla");
    assert_eq!(
        error,
        ErrorHttp::Protocolo(String::from("el esquema de la página cambió"))
    );
    assert_eq!(
        lector.cache().cuantas_entradas(),
        0,
        "no se guarda nada sin validar"
    );

    // Y la siguiente lectura vuelve a pedirla, porque no había nada guardado.
    lector
        .leer(
            &url,
            &cabeceras,
            false,
            20.0,
            "2025-12-15T10:00:10+00:00",
            |_| Ok(()),
        )
        .expect("esta vez valida");
    assert_eq!(servidor.peticiones().len(), 2);
}

#[test]
fn un_cuerpo_demasiado_grande_se_rechaza_sin_guardarlo() {
    let grande = "x".repeat(5_000);
    let servidor =
        ServidorLoopback::arrancar(rutas(&[("/gl/grande", RespuestaFija::html(grande))]))
            .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_024);
    let url = servidor.url("/gl/grande");
    let error = lector
        .leer(
            &url,
            &BTreeMap::new(),
            false,
            10.0,
            "2025-12-15T10:00:00+00:00",
            |_| Ok(()),
        )
        .expect_err("el cuerpo pasa del límite");
    assert_eq!(error, ErrorHttp::CuerpoDemasiadoGrande(1_024));
    assert_eq!(lector.cache().cuantas_entradas(), 0);
}

#[test]
fn el_lector_publico_no_habla_con_http_ni_con_otro_host() {
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::nuevo(&cliente, cache(), 1_000_000);
    let error = lector
        .leer(
            "http://www.usc.gal/x",
            &BTreeMap::new(),
            false,
            0.0,
            "x",
            |_| Ok(()),
        )
        .expect_err("la política exige https");
    assert_eq!(error, ErrorHttp::NoPermitida);

    let mut loopback = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let error = loopback
        .leer(
            "http://127.0.0.2/x",
            &BTreeMap::new(),
            false,
            0.0,
            "x",
            |_| Ok(()),
        )
        .expect_err("solo 127.0.0.1");
    assert_eq!(error, ErrorHttp::SoloLoopback);
}

#[test]
fn la_pagina_de_loopback_se_parsea_con_el_mismo_lector_de_lineas() {
    let servidor =
        ServidorLoopback::arrancar(rutas(&[("/gl/exames", RespuestaFija::html(PAGINA))]))
            .expect("servidor de loopback");
    let cliente = ClienteLoopback::default();
    let mut lector = LectorPublico::de_loopback(&cliente, cache(), 1_000_000);
    let respuesta = lector
        .leer(
            &servidor.url("/gl/exames"),
            &BTreeMap::new(),
            false,
            1.0,
            "2025-12-15T10:00:00+00:00",
            |respuesta| {
                // El llamante valida el esquema antes de que se guarde nada.
                if respuesta
                    .cuerpo
                    .windows(5)
                    .any(|ventana| ventana == b"<html")
                {
                    Ok(())
                } else {
                    Err(String::from("no parece una página"))
                }
            },
        )
        .expect("lectura correcta");
    let pagina = campus_public::web::lineas_y_enlaces(&respuesta.contenido);
    assert_eq!(
        pagina.lineas,
        vec![
            String::from("Convocatorias"),
            String::from("Exame de Redes 15/12/2026"),
        ]
    );
    let fragmentos = campus_public::web::fragmentos(&pagina.lineas, &[], 2, true);
    assert_eq!(fragmentos.len(), 1);
    assert!(fragmentos[0].contains("15/12/2026"));
}
