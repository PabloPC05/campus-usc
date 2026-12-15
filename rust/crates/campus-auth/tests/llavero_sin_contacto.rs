//! El aislamiento del llavero visto desde el hueco que deja la guarda de #68.
//!
//! `tests/sin_llavero_real.rs` recorre los `tests/` de todos los crates y falla si alguien vuelve a
//! escribir `LlaveroSistema::nuevo()` o `Almacen::desde_entorno()` en una prueba. Su propio
//! comentario dice lo que **no** mira: `src/`, «donde el adaptador nativo tiene que existir para el
//! binario». Eso es correcto para el código de producción, pero un módulo `#[cfg(test)]` dentro de
//! `src/` es una prueba, y hay 74 ficheros con uno. Esa mitad no la cubre nadie.
//!
//! Este fichero añade esa mitad, y nada más: escanea el código fuente y no construye, lee, escribe
//! ni borra ninguna entrada de ningún llavero. No hay `get`, ni `set`, ni `delete`, ni una llamada a
//! `keyring` en todo el fichero.
//!
//! Qué es y qué no es: cada fichero de `tests/` es un binario de prueba distinto y `cargo test` los
//! ejecuta en paralelo, sin orden garantizado. Esto es **detección**, no prevención: si alguien
//! escribe una prueba inline que construya el llavero nativo, este escaneo lo denuncia en la misma
//! tanda, no impide que esa prueba corra. La prevención de verdad es
//! `LlaveroSistema::nuevo_de_prueba()`, que devuelve `None` cuando hay backend nativo; esto solo
//! cierra el hueco de que nadie la usara.
//!
//! Ver `docs/AUDITORIA-VERTICAL-LECTURA.md`, hallazgo H-3.

use std::fs;
use std::path::{Path, PathBuf};

/// Lo que ninguna prueba —ni de `tests/` ni inline en `src/`— puede construir.
///
/// Los nombres se escriben en dos trozos a propósito: `sin_llavero_real.rs` recorre los `tests/` de
/// todos los crates buscando estos literales, y este fichero los contiene como dato. Partirlos deja
/// la guarda de #68 intacta —no se toca su lista ni se la añade una excepción— y a la vez permite
/// que este escaneo tenga algo que buscar.
const PROHIBIDO: [&str; 2] = [
    concat!("LlaveroSistema::", "nuevo()"),
    concat!("Almacen::", "desde_entorno()"),
];

/// La firma que documenta H-4, tal y como está hoy en `almacen.rs`.
const FIRMA_CON_LLAVERO: &str = "pub fn con_llavero(llavero: Arc<dyn Llavero>) -> Self";

/// Los `src/` de todos los crates del workspace.
fn raices_de_src() -> Vec<PathBuf> {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("campus-auth vive dentro de crates/")
        .to_path_buf();
    let mut salida = Vec::new();
    let Ok(entradas) = fs::read_dir(&crates) else {
        return salida;
    };
    for entrada in entradas.flatten() {
        let src = entrada.path().join("src");
        if src.is_dir() {
            salida.push(src);
        }
    }
    salida.sort();
    salida
}

fn ficheros_rust(directorio: &Path, salida: &mut Vec<PathBuf>) {
    let Ok(entradas) = fs::read_dir(directorio) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            ficheros_rust(&ruta, salida);
        } else if ruta.extension().is_some_and(|extension| extension == "rs") {
            salida.push(ruta);
        }
    }
}

/// Las líneas de un fichero que están dentro de un módulo `#[cfg(test)]`, con su número.
///
/// Es un escaneo de texto, no un análisis sintáctico: desde la primera marca hasta el final del
/// fichero. La marca se busca al principio de la línea, no como línea exacta, para no saltarse un
/// `#[cfg(test)] mod tests {` escrito en una sola línea. Falla del lado seguro: si alguien parte el
/// módulo o pone una marca antes, se miran más líneas, no menos.
fn lineas_de_prueba(texto: &str) -> Vec<(usize, &str)> {
    let Some((indice, _)) = texto
        .lines()
        .enumerate()
        .find(|(_, linea)| linea.trim_start().starts_with("#[cfg(test)]"))
    else {
        return Vec::new();
    };
    texto
        .lines()
        .enumerate()
        .skip(indice)
        .map(|(numero, linea)| (numero + 1, linea))
        .collect()
}

#[test]
fn ninguna_prueba_inline_de_src_construye_el_llavero_nativo() {
    let mut ficheros = Vec::new();
    for src in raices_de_src() {
        ficheros_rust(&src, &mut ficheros);
    }
    ficheros.sort();
    assert!(
        ficheros.len() > 50,
        "solo se miraron {} ficheros: la guarda no estaría mirando el workspace",
        ficheros.len()
    );

    let mut con_pruebas_inline = 0_usize;
    let mut culpables = Vec::new();
    for fichero in &ficheros {
        let Ok(texto) = fs::read_to_string(fichero) else {
            continue;
        };
        let lineas = lineas_de_prueba(&texto);
        if lineas.is_empty() {
            continue;
        }
        con_pruebas_inline += 1;
        for (numero, linea) in lineas {
            // Un comentario que menciona el patrón no construye nada.
            if linea.trim_start().starts_with("//") {
                continue;
            }
            for prohibido in PROHIBIDO {
                if linea.contains(prohibido) {
                    culpables.push(format!("{}:{numero}: {prohibido}", fichero.display()));
                }
            }
        }
    }

    assert!(
        con_pruebas_inline > 20,
        "solo {con_pruebas_inline} ficheros con pruebas inline: el escaneo no está mirando donde \
         cree que mira"
    );
    assert!(
        culpables.is_empty(),
        "una prueba inline de `src/` no puede construir el llavero del sistema ni el almacén del \
         entorno: eso escribe en el almacén de quien lanza `cargo test`. Usa `LlaveroMemoria` o \
         `LlaveroSistema::nuevo_de_prueba()`. Ver docs/AUDITORIA-VERTICAL-LECTURA.md (H-3):\n{}",
        culpables.join("\n")
    );
}

/// La ruta indirecta: `Almacen::con_llavero` no evita el entorno, lo hereda.
///
/// `con_llavero(llavero)` construye el almacén con `..Self::desde_entorno()`, así que además del
/// llavero inyectado toma la política y la ruta del fichero privado **del entorno de quien ejecuta
/// la prueba**, y construye un `LlaveroSistema::nuevo()` que luego descarta. Construirlo no abre
/// nada —`LlaveroSistema` solo guarda un enum y no toca `keyring` hasta `leer`/`escribir`/`borrar`—,
/// así que hoy no hay incidente; lo que hay es una prueba que depende del entorno en vez de un
/// directorio temporal, y eso no se ve en la guarda de #68 porque `con_llavero` no está en su lista.
///
/// Esta prueba no ejecuta nada del llavero: comprueba el texto de `almacen.rs` y falla si el
/// constructor deja de delegar (lo que sería el arreglo) para que alguien actualice este hallazgo a
/// propósito en vez de que la nota se quede obsoleta. Mira la firma y, justo detrás, la delegación,
/// en dos comprobaciones sueltas: partir los argumentos en varias líneas no la rompe, cambiar el
/// comportamiento sí.
#[test]
fn con_llavero_hereda_el_entorno_y_se_sabe() {
    let almacen = raices_de_src()
        .into_iter()
        .map(|src| src.join("almacen.rs"))
        .find(|ruta| ruta.is_file())
        .expect("campus-auth/src/almacen.rs tiene que existir");
    let texto = fs::read_to_string(&almacen).expect("el fuente se puede leer");
    let normalizado: String = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(desde) = normalizado.find(FIRMA_CON_LLAVERO) else {
        panic!(
            "con_llavero ya no tiene la firma que documenta H-4: si el constructor cambió, \
             actualiza el hallazgo y esta prueba a propósito"
        );
    };
    // El cuerpo empieza justo después de la firma; si en vez de delegar recibiera la política y la
    // ruta, aquí no habría `..Self::desde_entorno()` y eso es exactamente lo que se quiere saber.
    let cuerpo: String = normalizado[desde..].chars().take(240).collect();
    assert!(
        cuerpo.contains("..Self::desde_entorno()"),
        "con_llavero ya no delega en desde_entorno(): si se separó el entorno del llavero, el \
         hallazgo H-4 está cerrado y esta prueba y su nota en docs/AUDITORIA-VERTICAL-LECTURA.md \
         hay que quitarlas a propósito. Cuerpo leído: {cuerpo}"
    );
}
