//! El almacén de credenciales, el cerrojo entre procesos y la generación de sesión.
//!
//! Son las tres piezas que el oráculo ya tenía en #34 y #40. Aquí se comprueban con un llavero de
//! memoria y una carpeta temporal: lo que se guarda es una cadena inventada, no una credencial.

mod comun;

use std::sync::Arc;

use campus_auth::almacen::{
    Almacen, CLAVE_SESION, Detalle, ErrorAlmacen, Llavero, LlaveroError, LlaveroMemoria, Origen,
    Politica, TEXTO_SIN_LLAVERO,
};
use campus_auth::cerrojo::{Cerrojo, duenio};
use campus_auth::generacion::Generaciones;
use campus_auth::secreto::Secreto;
use comun::{almacen, carpeta, reloj, sin_credencial_de_entorno};

/// La sesión de mentira que usan estas pruebas. No es de nadie.
const SINTETICA: &str = "sesion-sintetica-de-prueba";

#[test]
fn con_llavero_se_guarda_ahi_y_no_se_toca_el_archivo() {
    sin_credencial_de_entorno();
    let casa = carpeta("llavero");
    let archivo = casa.join("credenciales.json");
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::Consistente,
        archivo.clone(),
        reloj(),
    );

    almacen.guardar(CLAVE_SESION, SINTETICA).unwrap();

    let leido = almacen.leer(CLAVE_SESION).unwrap().expect("hay sesión");
    assert_eq!(leido.exponer(), SINTETICA);
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Llavero);
    assert_eq!(llavero.valor(CLAVE_SESION).as_deref(), Some(SINTETICA));
    assert!(!archivo.exists(), "con llavero no se escribe texto plano");
}

#[test]
fn sin_llavero_va_a_un_archivo_privado() {
    sin_credencial_de_entorno();
    let casa = carpeta("sin-llavero");
    let archivo = casa.join("credenciales.json");
    let llavero = Arc::new(LlaveroMemoria::no_disponible());
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::Consistente,
        archivo.clone(),
        reloj(),
    );

    almacen.guardar(CLAVE_SESION, SINTETICA).unwrap();

    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Archivo);
    assert_eq!(
        almacen.leer(CLAVE_SESION).unwrap().unwrap().exponer(),
        SINTETICA
    );
    assert!(archivo.exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let permisos = std::fs::metadata(&archivo).unwrap().permissions().mode() & 0o777;
        assert_eq!(permisos, 0o600, "solo su dueño puede leer la sesión");
        let carpeta_permisos = std::fs::metadata(&casa).unwrap().permissions().mode() & 0o700;
        assert_eq!(carpeta_permisos, 0o700);
    }
}

#[test]
fn un_archivo_mas_nuevo_que_el_llavero_gana_y_se_migra() {
    sin_credencial_de_entorno();
    let casa = carpeta("migracion");
    let archivo = casa.join("credenciales.json");
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let el_reloj = reloj();
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::Consistente,
        archivo.clone(),
        Arc::clone(&el_reloj),
    );

    // El llavero escribe primero: la marca queda en 1_765_000_000.
    almacen.guardar(CLAVE_SESION, "vieja").unwrap();

    // El llavero se cae y se obtiene una sesión nueva: va al archivo, más nueva.
    el_reloj.avanzar(100.0);
    llavero.caer();
    almacen.guardar(CLAVE_SESION, "nueva").unwrap();
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Archivo);

    // El llavero vuelve: la copia más nueva es la del archivo, y se usa y se migra.
    llavero.recuperar();
    el_reloj.avanzar(100.0);
    let leido = almacen.leer(CLAVE_SESION).unwrap().expect("hay sesión");
    assert_eq!(leido.exponer(), "nueva");
    assert_eq!(llavero.valor(CLAVE_SESION).as_deref(), Some("nueva"));
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Llavero);
}

#[test]
fn una_copia_del_formato_viejo_no_gana_al_llavero() {
    sin_credencial_de_entorno();
    let casa = carpeta("formato-viejo");
    let archivo = casa.join("credenciales.json");
    // Lo que escribía #34 antes de las marcas de tiempo: nombre -> valor.
    std::fs::write(&archivo, format!("{{\"{CLAVE_SESION}\":\"vieja\"}}")).unwrap();
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    llavero
        .escribir("mcp-usc", CLAVE_SESION, "del-llavero")
        .unwrap();
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::Consistente,
        archivo,
        reloj(),
    );

    let leido = almacen.leer(CLAVE_SESION).unwrap().expect("hay sesión");

    assert_eq!(leido.exponer(), "del-llavero");
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Llavero);
}

#[test]
fn con_politica_solo_llavero_y_sin_llavero_no_se_guarda_nada() {
    sin_credencial_de_entorno();
    let casa = carpeta("solo-llavero");
    let archivo = casa.join("credenciales.json");
    let llavero = Arc::new(LlaveroMemoria::no_disponible());
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::SoloLlavero,
        archivo.clone(),
        reloj(),
    );

    let error = almacen.guardar(CLAVE_SESION, SINTETICA).unwrap_err();
    assert_eq!(error.codigo(), "keyring_unavailable");
    assert_eq!(error.to_string(), TEXTO_SIN_LLAVERO);
    assert_eq!(
        error,
        ErrorAlmacen::LlaveroNoDisponible(Detalle::SinLlavero)
    );
    assert!(
        !archivo.exists(),
        "fingir que se guardó en texto plano sería peor que fallar"
    );
    assert!(almacen.leer(CLAVE_SESION).is_err());
    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Ninguno);
}

#[test]
fn con_politica_solo_llavero_una_copia_en_texto_plano_se_dice_no_se_usa() {
    sin_credencial_de_entorno();
    let casa = carpeta("solo-llavero-archivo");
    let archivo = casa.join("credenciales.json");
    std::fs::write(
        &archivo,
        format!(
            "{{\"v\":2,\"items\":{{\"{CLAVE_SESION}\":{{\"value\":\"vieja\",\"saved_at\":1.0}}}}}}"
        ),
    )
    .unwrap();
    let almacen = almacen(
        Arc::new(LlaveroMemoria::no_disponible()),
        Politica::SoloLlavero,
        archivo,
        reloj(),
    );

    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Archivo);
    let error = almacen.leer(CLAVE_SESION).unwrap_err();
    assert_eq!(
        error,
        ErrorAlmacen::LlaveroNoDisponible(Detalle::SoloEnArchivoPrivado)
    );
    assert_eq!(error.codigo(), "keyring_unavailable");
}

#[test]
fn borrar_quita_las_dos_copias_y_se_puede_repetir() {
    sin_credencial_de_entorno();
    let casa = carpeta("borrar");
    let archivo = casa.join("credenciales.json");
    let llavero = Arc::new(LlaveroMemoria::nuevo());
    let almacen = almacen(
        Arc::clone(&llavero),
        Politica::Consistente,
        archivo,
        reloj(),
    );
    almacen.guardar(CLAVE_SESION, SINTETICA).unwrap();

    almacen.borrar(CLAVE_SESION).unwrap();
    almacen.borrar(CLAVE_SESION).unwrap();

    assert_eq!(almacen.donde(CLAVE_SESION), Origen::Ninguno);
    assert_eq!(llavero.valor(CLAVE_SESION), None);
    assert!(almacen.leer(CLAVE_SESION).unwrap().is_none());
}

#[test]
fn una_credencial_vacia_no_se_guarda() {
    sin_credencial_de_entorno();
    let almacen = almacen(
        Arc::new(LlaveroMemoria::nuevo()),
        Politica::Consistente,
        carpeta("vacia").join("credenciales.json"),
        reloj(),
    );

    assert_eq!(
        almacen.guardar(CLAVE_SESION, "  ").unwrap_err(),
        ErrorAlmacen::CredencialVacia
    );
    assert_eq!(
        almacen.guardar(CLAVE_SESION, "").unwrap_err(),
        ErrorAlmacen::CredencialVacia
    );
}

#[test]
fn un_error_de_llavero_no_lleva_el_valor() {
    let secreto = Secreto::nuevo(SINTETICA);
    let error = LlaveroError::NoDisponible {
        plataforma: "memoria",
        motivo: "probando",
    };

    assert!(!format!("{secreto:?}").contains(SINTETICA));
    assert_eq!(format!("{secreto:?}"), "Secreto(<redactado>)");
    assert!(!format!("{error:?}").contains(SINTETICA));
    assert!(!error.to_string().contains(SINTETICA));
}

// --- el cerrojo entre procesos ---------------------------------------------------------------

#[test]
fn un_segundo_cerrojo_no_entra_mientras_el_primero_lo_tiene() {
    let ruta = carpeta("cerrojo-dos").join("prueba.lock");
    let primero = Cerrojo::nueva(&ruta).tomar();
    assert!(primero.obtenido());
    assert!(ruta.exists());

    let segundo = Cerrojo::nueva(&ruta).con_limites(30.0, 0.05).tomar();
    assert!(!segundo.obtenido());

    drop(primero);
    assert!(!ruta.exists(), "el que lo tenía lo suelta al salir");
}

#[test]
fn un_cerrojo_joven_no_se_roba() {
    let ruta = carpeta("cerrojo-joven").join("prueba.lock");
    let primero = Cerrojo::nueva(&ruta).tomar();

    // Se le quita el cerrojo a un proceso vivo: aunque su pid ya no exista, es de alguien.
    let segundo = Cerrojo::nueva(&ruta).con_limites(0.5, 0.0).tomar();

    assert!(!segundo.obtenido());
    assert!(ruta.exists());
    drop(primero);
    let _ = std::fs::remove_file(&ruta);
}

#[test]
fn un_cerrojo_abandonado_se_aparta() {
    let ruta = carpeta("cerrojo-viejo").join("prueba.lock");
    std::fs::write(
        &ruta,
        "{\"lock\":\"prueba.lock\",\"token\":\"de-un-proceso-muerto\",\"pid\":1,\"created_at\":1.0}",
    )
    .unwrap();

    let tomado = Cerrojo::nueva(&ruta).con_limites(1.0, 1.0).tomar();

    assert!(tomado.obtenido());
    let quien = duenio(&ruta).expect("el cerrojo nuevo se puede leer");
    assert_ne!(
        quien.get("token").and_then(|valor| valor.as_str()),
        Some("de-un-proceso-muerto")
    );
}

#[test]
fn solo_se_suelta_el_cerrojo_propio() {
    let ruta = carpeta("cerrojo-ajeno").join("prueba.lock");
    let tomado = Cerrojo::nueva(&ruta).tomar();
    assert!(tomado.obtenido());

    // Otro proceso lo tomó por encima: borrarlo dejaría dos dueños.
    std::fs::write(&ruta, "{\"token\":\"otro-proceso\",\"created_at\":1.0}").unwrap();
    drop(tomado);

    assert!(ruta.exists(), "no se borra un cerrojo que ya no es nuestro");
}

// --- la generación ---------------------------------------------------------------------------

#[test]
fn cada_generacion_es_distinta_y_la_epoca_sube() {
    let casa = carpeta("generacion");
    let generaciones = Generaciones::en(casa.join("session-state.json"));

    let primera = generaciones.nueva_generacion("session_started");
    let segunda = generaciones.nueva_generacion("session_ended");

    assert_eq!(primera.epoca + 1, segunda.epoca);
    assert_ne!(primera.nonce, segunda.nonce);
    assert_ne!(primera, segunda);
    assert_eq!(generaciones.motivo_actual(), "session_ended");
}

#[test]
fn una_generacion_capturada_deja_de_valer_cuando_otro_proceso_la_sube() {
    let casa = carpeta("generacion-dos-procesos");
    let ruta = casa.join("session-state.json");
    // Dos instancias sobre el mismo archivo: dos procesos, como la CLI y el servidor.
    let uno = Generaciones::en(&ruta);
    let otro = Generaciones::en(&ruta);
    let capturada = uno.actual();
    assert!(!uno.cambio_desde(&capturada));

    otro.nueva_generacion("session_forgotten");

    assert!(uno.cambio_desde(&capturada));
    assert_ne!(uno.actual(), capturada);
}

#[test]
fn un_estado_ilegible_no_se_fia() {
    let casa = carpeta("generacion-ilegible");
    let ruta = casa.join("session-state.json");
    std::fs::write(&ruta, "no soy json").unwrap();

    let generaciones = Generaciones::en(&ruta);

    assert!(generaciones.actual().es_vacia());
    assert_eq!(generaciones.actual().nonce, "");
    // Un estado ilegible es «generación cero»: no se parece a ninguna que tuviera época. Y el
    // primer cambio la deja atrás, que es lo que importa para descartar respuestas en vuelo.
    let capturada = generaciones.actual();
    generaciones.nueva_generacion("session_started");
    assert!(generaciones.cambio_desde(&capturada));
    assert!(!generaciones.actual().es_vacia());
}

#[test]
fn el_estado_de_la_generacion_no_tiene_secretos() {
    let casa = carpeta("generacion-json");
    let ruta = casa.join("session-state.json");
    let generaciones = Generaciones::en(&ruta);
    generaciones.nueva_generacion("session_started");

    let texto = std::fs::read_to_string(&ruta).unwrap();
    let documento: serde_json::Value = serde_json::from_str(&texto).unwrap();

    assert_eq!(documento["v"], serde_json::json!(2));
    assert!(documento["epoch"].is_u64());
    assert!(documento["changed_at"].is_f64());
    let claves: Vec<&String> = documento.as_object().unwrap().keys().collect();
    for clave in &claves {
        assert!(
            ["v", "epoch", "nonce", "changed_at", "reason"].contains(&clave.as_str()),
            "el archivo de la generación solo guarda números, el nonce y el motivo: sobra {clave}"
        );
    }
    assert!(!texto.contains(SINTETICA));
}

#[test]
fn el_almacen_del_entorno_dice_su_politica() {
    let almacen = Almacen::desde_entorno();
    assert!(matches!(
        almacen.politica(),
        Politica::Consistente | Politica::SoloLlavero
    ));
    assert_eq!(almacen.servicio(), "mcp-usc");
    assert_eq!(
        almacen.llavero().plataforma(),
        campus_auth::almacen::LlaveroBloqueado::plataforma_de_sistema()
    );
}
