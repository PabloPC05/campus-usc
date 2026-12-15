//! La prueba diferencial contra `#39`: el dorado lo escribe el propio contrato de Python.
//!
//! `rust/tools/correo-paridad/make_golden.py` saca `contrato.py` de la rama `desktop/outlook-usc`
//! y guarda, para cada entrada, si el contrato la acepta o la rechaza y **con qué texto exacto**.
//! Aquí se repite la misma matriz contra el port de Rust. Un mensaje reescrito «casi igual» es un
//! fallo, y eso es lo que impide que la interfaz enseñe dos textos distintos según el motor.
//!
//! Lo que esta prueba **no** dice: que el correo funcione. El dorado es del contrato de datos, no
//! de un buzón; ningún caso ha tocado un proveedor, ni una cuenta, ni un permiso real.

use std::path::PathBuf;

use campus_mail::contrato::{CodigoError, Operacion, error, validar_respuesta, validar_solicitud};
use serde_json::Value;

/// Los casos en los que el port se separa del original **a propósito**.
///
/// Se declaran aquí, con el texto que da Rust, para que la separación no pueda crecer en silencio:
/// la prueba exige que cada una siga siendo la que se dice y que no haya ninguna otra.
const DIVERGENCIAS: [(&str, &str); 1] = [(
    "una carpeta que no es un objeto",
    "una carpeta tiene que ser un objeto",
)];

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/correo")
}

fn leer_json(nombre: &str) -> Value {
    let ruta = fixtures().join(nombre);
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|fallo| panic!("no se pudo leer {}: {fallo}", ruta.display()));
    serde_json::from_str(&texto)
        .unwrap_or_else(|fallo| panic!("{} no es JSON válido: {fallo}", ruta.display()))
}

/// Pasa CRLF a LF. Las fixtures son texto y el CRLF solo aparece por cómo se hizo el checkout.
fn a_lf(bytes: &[u8]) -> Vec<u8> {
    let mut salida = Vec::with_capacity(bytes.len());
    let mut resto = bytes;
    while let Some((primero, siguientes)) = resto.split_first() {
        if *primero == b'\r' && siguientes.first() == Some(&b'\n') {
            resto = siguientes;
            continue;
        }
        salida.push(*primero);
        resto = siguientes;
    }
    salida
}

/// Materializa una orden de repetir del dorado.
///
/// El dorado guarda una cadena larguísima como `{"__repetir__": {...}}` en vez de con cuatro
/// millones de caracteres dentro: el fichero tiene que caber en el repositorio. `make_golden.py`
/// hace lo mismo al llamar al oráculo, así que las dos puntas ven exactamente la misma entrada.
fn materializar(valor: &Value) -> Value {
    match valor {
        Value::Object(mapa) if mapa.len() == 1 && mapa.contains_key("__repetir__") => {
            let orden = &mapa["__repetir__"];
            let caracter = orden["caracter"].as_str().unwrap_or("x");
            let veces = orden["veces"]
                .as_u64()
                .and_then(|veces| usize::try_from(veces).ok())
                .unwrap_or(0);
            Value::String(caracter.repeat(veces))
        }
        Value::Object(mapa) => Value::Object(
            mapa.iter()
                .map(|(clave, contenido)| (clave.clone(), materializar(contenido)))
                .collect(),
        ),
        Value::Array(lista) => Value::Array(lista.iter().map(materializar).collect()),
        otro => otro.clone(),
    }
}

/// Ejecuta un caso del dorado y devuelve el fallo, si lo hay.
fn ejecutar_caso(caso: &Value) -> Option<String> {
    let nota = caso["nota"].as_str().unwrap_or("(sin nota)");
    let operacion = caso["operacion"]
        .as_str()
        .expect("cada caso tiene operación");
    let funcion = caso["funcion"].as_str().expect("cada caso tiene función");
    let entrada = &materializar(&caso["entrada"]);
    let esperado = caso["resultado"]
        .as_str()
        .expect("cada caso tiene resultado");
    let obtenido = match funcion {
        "solicitud" | "respuesta" => {
            let operacion = Operacion::desde_nombre(operacion)
                .map_err(|fallo| format!("{nota}: {fallo}"))
                .ok()?;
            let resultado = if funcion == "solicitud" {
                validar_solicitud(operacion, entrada)
            } else {
                validar_respuesta(operacion, entrada)
            };
            resultado
                .map(|()| Value::Null)
                .map_err(|fallo| fallo.mensaje)
        }
        "error" => {
            let nombre = entrada["codigo"]
                .as_str()
                .expect("el caso de error trae su código");
            let retry_after = entrada["retry_after"].as_u64();
            // Un código que no existe no tiene forma: el contrato lo rechaza por su nombre, igual
            // que `error()` en el original.
            match CodigoError::desde_nombre(nombre) {
                Some(codigo) => error(codigo, retry_after).map_err(|fallo| fallo.mensaje),
                None => Err(format!("código de error desconocido: {nombre}")),
            }
        }
        otro => return Some(format!("{nota}: función desconocida {otro}")),
    };
    match (esperado, obtenido) {
        ("ok", Ok(valor)) => {
            let esperado_valor = &caso["valor"];
            (funcion == "error" && &valor != esperado_valor).then(|| {
                format!(
                    "{nota}: la forma del error no coincide\npython: {esperado_valor}\nrust:   {valor}"
                )
            })
        }
        ("error", Err(mensaje)) => {
            let esperado_mensaje = caso["mensaje"].as_str().unwrap_or_default();
            match DIVERGENCIAS.iter().find(|(nombre, _)| *nombre == nota) {
                Some((_, declarado)) => {
                    if mensaje != *declarado {
                        return Some(format!(
                            "{nota}: la divergencia declarada cambió\ndeclarado: {declarado}\nrust:      {mensaje}"
                        ));
                    }
                    (mensaje == esperado_mensaje).then(|| {
                        format!("{nota}: la divergencia ya no existe, quítala de DIVERGENCIAS")
                    })
                }
                None if mensaje != esperado_mensaje => Some(format!(
                    "{nota} ({funcion} {operacion})\npython: {esperado_mensaje}\nrust:   {mensaje}"
                )),
                None => None,
            }
        }
        ("ok", Err(mensaje)) => Some(format!("{nota}: python acepta y Rust rechaza: {mensaje}")),
        ("error", Ok(_)) => Some(format!("{nota}: python rechaza y Rust acepta")),
        (otro, _) => Some(format!("{nota}: resultado inesperado en el dorado: {otro}")),
    }
}

#[test]
fn el_port_reproduce_el_contrato_de_python_caso_por_caso() {
    let dorado = leer_json("golden_contrato.json");
    let casos = dorado.as_array().expect("el dorado es una lista");
    assert_eq!(
        casos.len(),
        94,
        "el dorado cambió de tamaño: se regeneró con otro juego de casos"
    );
    let fallos: Vec<String> = casos.iter().filter_map(ejecutar_caso).collect();
    for (nombre, _) in DIVERGENCIAS {
        assert!(
            casos
                .iter()
                .any(|caso| caso["nota"].as_str() == Some(nombre)),
            "la divergencia declarada «{nombre}» no está en el dorado: bórrala de DIVERGENCIAS"
        );
    }
    assert!(
        fallos.is_empty(),
        "{} de {} casos no coinciden con el oráculo:\n\n{}",
        fallos.len(),
        casos.len(),
        fallos.join("\n\n")
    );
}

#[test]
fn las_fixtures_vendidas_son_las_de_la_rama_y_declaran_su_formato() {
    let juego = leer_json("correo_sintetico.json");
    assert_eq!(juego["formato"], "correo-usc/contrato-motor");
    assert_eq!(juego["version"], 1);
    let casos = juego["casos"].as_array().expect("casos es una lista");
    assert!(
        !casos.is_empty(),
        "un juego de fixtures vacío no prueba nada"
    );

    // Cuando la rama de #39 esté en el árbol, la copia tiene que ser byte a byte la misma. Así la
    // copia no se queda vieja en silencio: o coincide, o la prueba lo dice.
    let ruta_original = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/correo/fixtures/correo_sintetico.json");
    if ruta_original.exists() {
        let original = std::fs::read(&ruta_original).expect("la fixtures de #39 se puede leer");
        let copia = std::fs::read(fixtures().join("correo_sintetico.json"))
            .expect("la copia se puede leer");
        assert_eq!(
            original, copia,
            "la copia de rust/fixtures/correo/ se separó de docs/correo/fixtures/: \
             regenera con rust/tools/correo-paridad/make_golden.py"
        );
    }
}

/// Comprueba que una copia de las fixtures, con los finales de línea que traiga, da el sha1
/// registrado.
///
/// Recibe **bytes** y no un `String` porque el caso que hay que cubrir es el del checkout de
/// Windows (`core.autocrlf=true`), donde el mismo fichero llega con CRLF. La primera versión de
/// esta prueba derivaba la variante CRLF de la copia que git ya había convertido, y `\n` → `\r\n`
/// sobre un `\r\n` da `\r\r\n`, que [`a_lf`] no deshace: el trabajo de Windows se puso en rojo con
/// el contenido correcto. La forma LF se calcula **primero** y de ella sale la variante CRLF, así
/// que el orden de las conversiones no depende de cómo esté configurado el clon.
fn procedencia_cuadra(bytes: &[u8]) -> Result<(), String> {
    let procedencia = leer_json("PROCEDENCIA.json");
    let esperado = procedencia["sha1_de_las_copias"]["docs/correo/fixtures/correo_sintetico.json"]
        .as_str()
        .ok_or("la procedencia no declara el sha1 de las fixtures")?;
    let en_lf = a_lf(bytes);
    let con_crlf = String::from_utf8(en_lf.clone())
        .map_err(|fallo| format!("las fixtures no son UTF-8: {fallo}"))?
        .replace('\n', "\r\n");
    for (finales, forma) in [("LF", en_lf.as_slice()), ("CRLF", con_crlf.as_bytes())] {
        let obtenido = campus_mail::huella::sha1_hex(&a_lf(forma));
        if obtenido != esperado {
            return Err(format!(
                "la copia de las fixtures no es la que se registró (checkout con {finales}): \
                 registrado {esperado}, obtenido {obtenido}. Regenera con make_golden.py"
            ));
        }
    }
    Ok(())
}

#[test]
fn la_procedencia_de_las_fixtures_se_puede_comprobar_sin_la_rama() {
    // El sha256 lo guarda el script para quien lo quiera cotejar con `sha256sum`; el sha1 lo
    // comprueba esta prueba con el SHA-1 del propio crate, y así la procedencia no depende de que
    // la rama de #39 esté en el árbol.
    let copia = std::fs::read(fixtures().join("correo_sintetico.json")).expect("la copia se lee");
    procedencia_cuadra(&copia).unwrap_or_else(|fallo| panic!("{fallo}"));
    let procedencia = leer_json("PROCEDENCIA.json");
    let esperado = procedencia["sha1_de_las_copias"]["docs/correo/fixtures/correo_sintetico.json"]
        .as_str()
        .expect("la procedencia declara el sha1 de las fixtures");
    let copia =
        std::fs::read_to_string(fixtures().join("correo_sintetico.json")).expect("la copia se lee");
    // La procedencia se comprueba sobre el contenido con LF, no sobre los bytes del checkout: git en
    // Windows (`core.autocrlf`) convierte los finales de línea al sacar los ficheros, y entonces el
    // hash de los mismos datos cambiaría según cómo esté configurado el clon. Se prueba con las dos
    // formas para no dejar el caso de Windows sin cubrir en una máquina que no lo es.
    //
    // Las dos formas se construyen **desde el texto normalizado a LF**. Construir la variante CRLF
    // con `replace("\n", "\r\n")` sobre el texto tal cual llegó daba `\r\r\n` en un checkout que
    // ya venía con CRLF, y entonces el digest de esa variante no cuadraba en Windows aunque el
    // fichero fuera el mismo. El caso se veía solo en la matriz de CI, no en macOS.
    let a_lf_texto = String::from_utf8(a_lf(copia.as_bytes())).expect("las fixtures son UTF-8");
    let con_crlf = a_lf_texto.replace('\n', "\r\n");
    for (finales, bytes) in [("LF", a_lf_texto.as_bytes()), ("CRLF", con_crlf.as_bytes())] {
        assert_eq!(
            campus_mail::huella::sha1_hex(&a_lf(bytes)),
            esperado,
            "la copia de las fixtures no es la que se registró (checkout con {finales}): \
             regenera con make_golden.py"
        );
    }
    assert_eq!(procedencia["commit"].as_str().map(str::len), Some(40));
}

#[test]
fn un_checkout_con_crlf_tiene_la_misma_procedencia() {
    // Regresión del fallo real de la CI en Windows: el contenido es el mismo, pero el checkout
    // llega con CRLF y la prueba calculaba la variante CRLF sobre ese texto ya convertido.
    let en_lf = std::fs::read(fixtures().join("correo_sintetico.json")).expect("la copia se lee");
    let con_crlf = String::from_utf8(a_lf(&en_lf))
        .expect("las fixtures son UTF-8")
        .replace('\n', "\r\n");
    assert!(
        con_crlf.contains("\r\n"),
        "la variante tiene que tener finales CRLF de verdad"
    );
    procedencia_cuadra(con_crlf.as_bytes())
        .unwrap_or_else(|fallo| panic!("checkout con CRLF: {fallo}"));
    // Y la vuelta CRLF → LF → CRLF es la identidad: convertir dos veces produce `\r\r\n`, que ya
    // no son las mismas fixtures. Es exactamente lo que hacía la versión que falló.
    let dos_veces = con_crlf.replace('\n', "\r\n");
    assert_ne!(
        a_lf(dos_veces.as_bytes()),
        a_lf(con_crlf.as_bytes()),
        "la doble conversión no puede pasar por LF: por eso se normaliza antes de convertir"
    );
}

#[test]
fn cada_caso_de_las_fixtures_cumple_el_contrato_en_los_dos_sentidos() {
    let juego = leer_json("correo_sintetico.json");
    let mut vistos: Vec<Operacion> = Vec::new();
    for caso in juego["casos"].as_array().expect("casos es una lista") {
        let nombre = caso["nombre"].as_str().expect("cada caso tiene nombre");
        let operacion = Operacion::desde_nombre(caso["operacion"].as_str().expect("operación"))
            .unwrap_or_else(|fallo| panic!("{nombre}: {fallo}"));
        validar_solicitud(operacion, &caso["solicitud"])
            .unwrap_or_else(|fallo| panic!("{nombre}: la solicitud no vale: {fallo}"));
        validar_respuesta(operacion, &caso["respuesta"])
            .unwrap_or_else(|fallo| panic!("{nombre}: la respuesta no vale: {fallo}"));
        vistos.push(operacion);
    }
    for operacion in Operacion::TODAS {
        assert!(
            vistos.contains(&operacion),
            "el juego no cubre la operación {}",
            operacion.nombre()
        );
    }
}

#[test]
fn el_adjunto_de_las_fixtures_tiene_los_bytes_que_dice() {
    let juego = leer_json("correo_sintetico.json");
    let caso = juego["casos"]
        .as_array()
        .expect("casos")
        .iter()
        .find(|caso| caso["operacion"] == "adjunto")
        .expect("hay un caso de adjunto");
    let contenido = caso["respuesta"]["contenido"]
        .as_str()
        .expect("el contenido viene en base64");
    let bytes = caso["respuesta"]["bytes"]
        .as_u64()
        .expect("el caso dice sus bytes");
    let decodificado = campus_mail::codificacion::base64_decodificar(contenido)
        .expect("el base64 de las fixtures se puede decodificar");
    assert_eq!(
        u64::try_from(decodificado.len()).expect("cabe"),
        bytes,
        "el base64 no mide lo que el caso dice"
    );
    assert_eq!(
        campus_mail::codificacion::base64_codificar(&decodificado),
        contenido,
        "la codificación no vuelve al mismo texto"
    );
}

#[test]
fn ninguna_fixture_lleva_un_buzon_real() {
    let texto = std::fs::read_to_string(fixtures().join("correo_sintetico.json"))
        .expect("las fixtures se leen");
    assert!(
        texto.contains(".test"),
        "el dominio reservado .test tiene que estar"
    );
    for real in [
        "@usc.es",
        "@gmail.com",
        "@outlook.com",
        "@hotmail.com",
        "usal.es",
    ] {
        assert!(
            !texto.contains(real),
            "las fixtures llevan un dominio real: {real}"
        );
    }
    // Ni un JWT ni una clave privada: el correo real no entra aquí ni por accidente.
    for marca in ["eyJ", "BEGIN PRIVATE KEY", "client_secret", "refresh_token"] {
        assert!(!texto.contains(marca), "las fixtures llevan «{marca}»");
    }
}
