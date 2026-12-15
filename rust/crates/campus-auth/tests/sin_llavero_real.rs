//! La guarda que impide que una prueba vuelva a escribir en el llavero de verdad.
//!
//! Ocurrió una vez: una tanda de pruebas del backend nativo acabó guardando una credencial
//! **sintética** en el Keychain real (`servicio mcp-usc`) y después borró la entrada. No se llegó a
//! leer nada de nadie, pero el almacén del sistema se tocó desde `cargo test`, que es justo lo que
//! no puede pasar. `docs/AUDIT-AUTH.md` § «Incidencia: pruebas contra el llavero real» lo cuenta sin
//! secretos.
//!
//! La regla, en dos mitades:
//!
//! 1. **En tiempo de ejecución**, el único constructor que una prueba puede usar es
//!    [`LlaveroSistema::nuevo_de_prueba`], que devuelve `None` si detrás hay un backend nativo. Una
//!    prueba que se lo salte falla en vez de escribir en el Keychain de quien lanza `cargo test`.
//! 2. **En el código fuente**, esta prueba recorre los `tests/` de todos los crates y falla si
//!    alguien vuelve a escribir el constructor nativo o `Almacen::desde_entorno` en una prueba.
//!
//! Lo que **no** hace: no comprueba `src/`, donde el adaptador nativo tiene que existir para el
//! binario, ni inspecciona el llavero del sistema, ni escribe en él.

use std::fs;
use std::path::{Path, PathBuf};

use campus_auth::llavero::{Backend, LlaveroSistema};

/// El nombre de este fichero: se salta a sí mismo, porque contiene los patrones que persigue.
const ESTE_FICHERO: &str = "sin_llavero_real.rs";

/// Lo que ninguna prueba puede escribir.
const PROHIBIDO: [&str; 2] = ["LlaveroSistema::nuevo()", "Almacen::desde_entorno()"];

fn raiz_de_crates() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("campus-auth vive dentro de crates/")
        .to_path_buf()
}

/// Todos los `.rs` de todos los `tests/` de todos los crates del workspace.
fn ficheros_de_prueba(raiz: &Path) -> Vec<PathBuf> {
    let mut encontrados = Vec::new();
    let Ok(entradas) = fs::read_dir(raiz) else {
        return encontrados;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if !ruta.is_dir() {
            continue;
        }
        let tests = ruta.join("tests");
        if tests.is_dir() {
            acumular(&tests, &mut encontrados);
        }
    }
    encontrados.sort();
    encontrados
}

fn acumular(directorio: &Path, salida: &mut Vec<PathBuf>) {
    let Ok(entradas) = fs::read_dir(directorio) else {
        return;
    };
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            acumular(&ruta, salida);
        } else if ruta.extension().is_some_and(|extension| extension == "rs") {
            salida.push(ruta);
        }
    }
}

#[test]
fn ninguna_prueba_escribe_el_llavero_del_sistema() {
    let ficheros = ficheros_de_prueba(&raiz_de_crates());
    assert!(
        !ficheros.is_empty(),
        "no se encontró ni un fichero de pruebas: la guarda no estaría mirando nada"
    );

    let mut culpables = Vec::new();
    for fichero in &ficheros {
        if fichero
            .file_name()
            .is_some_and(|nombre| nombre == ESTE_FICHERO)
        {
            continue;
        }
        let Ok(texto) = fs::read_to_string(fichero) else {
            continue;
        };
        for (numero, linea) in texto.lines().enumerate() {
            // Un comentario que menciona el patrón no construye nada.
            if linea.trim_start().starts_with("//") {
                continue;
            }
            for prohibido in PROHIBIDO {
                if linea.contains(prohibido) {
                    culpables.push(format!("{}:{}: {prohibido}", fichero.display(), numero + 1));
                }
            }
        }
    }

    assert!(
        culpables.is_empty(),
        "una prueba no puede construir el llavero del sistema ni el almacén del entorno; usa \
         `LlaveroSistema::nuevo_de_prueba()` o `LlaveroMemoria`. Ver docs/AUDIT-AUTH.md:\n{}",
        culpables.join("\n")
    );
}

#[test]
fn el_constructor_de_prueba_se_niega_cuando_hay_backend_nativo() {
    // En esta prueba no se instala el almacén de mentira de `keyring`, así que si la plataforma
    // tiene backend nativo el constructor tiene que decir que no. Si la tiene de mentira (porque
    // otra tanda la instaló), entonces sí lo devuelve: las dos ramas son válidas y lo que no vale
    // es que un backend nativo pase por el camino de prueba.
    match LlaveroSistema::backend_compilado() {
        Backend::AlmacenDeMentira => {
            assert!(
                LlaveroSistema::nuevo_de_prueba().is_some(),
                "con el almacén de mentira puesto, el constructor de prueba tiene que servir"
            );
        }
        Backend::Desconocido => {}
        nativo => {
            assert!(
                nativo.es_nativo(),
                "un backend desconocido no es nativo: {nativo:?}"
            );
            assert!(
                LlaveroSistema::nuevo_de_prueba().is_none(),
                "con backend nativo ({nativo:?}) el constructor de prueba no puede devolver nada: \
                 escribiría en el llavero de quien ejecuta las pruebas"
            );
        }
    }
}
