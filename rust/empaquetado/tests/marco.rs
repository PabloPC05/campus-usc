//! La prueba de extremo a extremo: empaquetar los dos binarios de verdad y verificarlos.
//!
//! Usa los dos binarios de verdad —el del MCP y el de la ventana— por la ruta que le digan
//! (`CAMPUS_DIST_BINARIO` y `CAMPUS_DIST_UI`) o por la que haya en
//! `../target/{release,debug}/{campus-mcp-rs,campus-usc-ui}`; todo lo demás lo hace llamando a
//! `campus-dist` como lo llamaría CI: sin tocar funciones por dentro.
//!
//! Los dos son obligatorios: la verificación comprueba el componente `ui` —su `--version` y su
//! `--resumen` sin pantalla— y con un sustituto no se podría. Si falta alguno, la prueba se salta con
//! el motivo escrito. En CI no se salta: el flujo de trabajo define `CAMPUS_DIST_EXIGIR_BINARIO=1` y
//! entonces la ausencia es un fallo, para que un `cargo test` verde no signifique «no probé nada».

use std::fmt::Write;

use std::path::{Path, PathBuf};
use std::process::Command;

fn campus_dist() -> &'static str {
    env!("CARGO_BIN_EXE_campus-dist")
}

fn carpeta_de_trabajo(nombre: &str) -> PathBuf {
    let ruta = std::env::temp_dir().join(format!("campus-dist-{nombre}-{}", std::process::id()));
    std::fs::remove_dir_all(&ruta).ok();
    std::fs::create_dir_all(&ruta).expect("carpeta temporal");
    ruta
}

fn binario_del_piloto() -> Option<PathBuf> {
    if let Ok(ruta) = std::env::var("CAMPUS_DIST_BINARIO") {
        let ruta = PathBuf::from(ruta);
        return ruta.is_file().then_some(ruta);
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for perfil in ["release", "debug"] {
        let candidato = raiz.join("target").join(perfil).join("campus-mcp-rs");
        if candidato.is_file() {
            return Some(candidato);
        }
    }
    None
}

/// El binario de la ventana: `CAMPUS_DIST_UI` o el que haya compilado en `../target`.
fn binario_de_la_ventana() -> Option<PathBuf> {
    if let Ok(ruta) = std::env::var("CAMPUS_DIST_UI") {
        let ruta = PathBuf::from(ruta);
        if ruta.is_file() {
            return Some(ruta);
        }
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for perfil in ["release", "debug"] {
        let candidato = raiz.join("target").join(perfil).join("campus-usc-ui");
        if candidato.is_file() {
            return Some(candidato);
        }
    }
    None
}

/// Los dos componentes de verdad: sin los dos no hay artefacto que verificar.
fn binarios() -> Option<(PathBuf, PathBuf)> {
    let mcp = binario_del_piloto()?;
    let ui = binario_de_la_ventana()?;
    Some((mcp, ui))
}

/// La cabecera de las pruebas que se saltan cuando no están los dos binarios.
fn omitida_sin_binarios() {
    assert!(
        std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
        "CAMPUS_DIST_EXIGIR_BINARIO está definido y no están los dos binarios: compílalos antes"
    );
    eprintln!(
        "omitida: faltan el binario del piloto o el de la ventana. Compila con \
         `cargo build --release -p campus-cli -p campus-ui-desktop` en rust/ o define \
         CAMPUS_DIST_BINARIO y CAMPUS_DIST_UI."
    );
}

/// El destino que corresponde a esta máquina, para que el binario se pueda ejecutar al verificar.
fn destino_local() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        (sistema, maquina) => panic!("no hay destino para {sistema}/{maquina}"),
    }
}

fn fichas() -> PathBuf {
    dorados().join("pilot_cases.json")
}

/// El inventario del oráculo: la lista de las herramientas que existen en el servidor Python.
fn inventario() -> PathBuf {
    dorados().join("tools_manifest.json")
}

fn dorados() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
        .join("golden")
}

/// La forma del informe `--json`: lo que un script lee sin mirar el texto.
fn comprobar_forma_json(corrida: &Salida, empaquetado: &serde_json::Value) {
    assert!(
        corrida.estado,
        "verificar --json tiene que salir con 0:\n{}\n{}",
        corrida.stdout, corrida.stderr
    );
    let informe: serde_json::Value =
        serde_json::from_str(&corrida.stdout).expect("verificar --json devuelve JSON");
    let declaradas = empaquetado["manifiesto"]["herramientas"]
        .as_array()
        .expect("herramientas del manifiesto")
        .len();
    assert_eq!(informe["ok"], true, "{informe}");
    assert_eq!(informe["fallos"], 0, "{informe}");
    assert!(
        informe["destino"].is_string() && informe["version"].is_string(),
        "{informe}"
    );
    assert_eq!(
        informe["herramientas_anunciadas"], declaradas,
        "por stdio se anuncian las herramientas del manifiesto: {informe}"
    );
    assert!(
        informe["inventario"]["herramientas"].as_u64().unwrap_or(0) > 0,
        "el inventario con el que se comprobó no puede estar vacío: {informe}"
    );
    assert!(
        informe["inventario"]["error"].is_null(),
        "un inventario que se leyó no puede traer error: {informe}"
    );
    let comprobaciones = informe["comprobaciones"]
        .as_array()
        .expect("comprobaciones");
    assert!(!comprobaciones.is_empty());
    for comprobacion in comprobaciones {
        assert_eq!(comprobacion["ok"], true, "{comprobacion}");
        assert!(
            comprobacion["nombre"].is_string() && comprobacion["detalle"].is_string(),
            "cada comprobación lleva nombre y detalle: {comprobacion}"
        );
    }
}

struct Salida {
    estado: bool,
    stdout: String,
    stderr: String,
}

fn correr(programa: &str, argumentos: &[&str], entorno: &[(&str, &str)]) -> Salida {
    let mut orden = Command::new(programa);
    orden.args(argumentos);
    for (clave, valor) in entorno {
        orden.env(clave, valor);
    }
    let salida = orden.output().expect("no se pudo ejecutar");
    Salida {
        estado: salida.status.success(),
        stdout: String::from_utf8_lossy(&salida.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&salida.stderr).into_owned(),
    }
}

/// Los nombres de fichero de los dos componentes en el destino de esta máquina.
fn ficheros_de_componentes(destino: &str) -> (String, String) {
    let sufijo = if destino.starts_with("windows") {
        ".exe"
    } else {
        ""
    };
    (
        format!("bin/campus-usc-mcp{sufijo}"),
        format!("bin/campus-usc-ui{sufijo}"),
    )
}

/// Empaqueta los dos componentes y devuelve el informe `--json` de `campus-dist`.
///
/// # Panics
///
/// Si `campus-dist` falla: en estas pruebas, un empaquetado que no sale es el fallo.
fn empaquetar(
    mcp: &Path,
    ui: &Path,
    destino: &str,
    salida: &Path,
    epoch: &str,
    opcion_mcp: &str,
) -> serde_json::Value {
    let corrida = correr(
        campus_dist(),
        &[
            "empaquetar",
            opcion_mcp,
            &mcp.to_string_lossy(),
            "--ui",
            &ui.to_string_lossy(),
            "--destino",
            destino,
            "--salida",
            &salida.to_string_lossy(),
            "--epoch",
            epoch,
            "--json",
        ],
        &[],
    );
    assert!(
        corrida.estado,
        "empaquetar falló:\n{}\n{}",
        corrida.stdout, corrida.stderr
    );
    serde_json::from_str(&corrida.stdout).expect("empaquetar --json devuelve JSON")
}

/// La prueba se lee como el recorrido de un artefacto: empaquetar, verificar, instalar y quitar.
#[allow(clippy::too_many_lines)]
#[test]
fn empaqueta_verifica_y_desinstala_sin_dejar_rastro() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("e2e");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let epoch = "1765000000";

    // 1. Empaquetar los dos componentes.
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, epoch, "--mcp");
    let archivo = manifiesto["archivo"].as_str().expect("archivo").to_owned();
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let sha_archivo = manifiesto["sha256_archivo"]
        .as_str()
        .expect("hash")
        .to_owned();

    assert!(salida.join(&archivo).is_file(), "falta {archivo}");
    assert!(
        salida.join(format!("{archivo}.sha256")).is_file(),
        "falta el .sha256 del archivo"
    );
    assert_eq!(manifiesto["manifiesto"]["destino"], destino);
    assert_eq!(manifiesto["manifiesto"]["firma"], "sin_firmar");
    assert_eq!(
        manifiesto["manifiesto"]["notarizacion"], "no",
        "un artefacto sin firma no puede decir que está notarizado"
    );
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);
    assert!(
        carpeta.join(&mcp_ruta).is_file(),
        "el componente principal tiene que estar en {mcp_ruta}"
    );
    assert!(
        carpeta.join(&ui_ruta).is_file(),
        "la ventana tiene que estar en {ui_ruta}"
    );

    // 2. Empaquetar otra vez: mismos binarios y misma fecha, mismos bytes.
    let otra_vez = empaquetar(&binario, &ui, destino, &salida, epoch, "--mcp");
    assert_eq!(
        otra_vez["sha256_archivo"], sha_archivo,
        "dos empaquetados iguales tienen que dar el mismo archivo"
    );

    // 3. Verificar la carpeta desplegada, que es lo que va dentro del archivo: no puede quedar ni un
    //    fallo, y el componente `ui` entra en la comprobación como cualquier otro.
    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &inventario().to_string_lossy(),
        ],
        &[],
    );
    assert!(
        verificacion.estado,
        "el artefacto tiene que verificar sin fallos:\n{}\n{}",
        verificacion.stdout, verificacion.stderr
    );
    for esperado in [
        "ok   componentes",
        &format!("ok   fichero de {mcp_ruta}"),
        &format!("ok   modo de {mcp_ruta}"),
        "ok   SHA256SUMS",
        "ok   --version (mcp-cli)",
        "ok   manifest (mcp-cli)",
        "ok   --version (ui)",
        "ok   --resumen (ui)",
        "ok   inventario del oráculo",
        "ok   saludo (initialize)",
        "ok   tools/list",
        "ok   herramientas en el inventario",
        "ok   annotations",
        "ok   llamada de referencia",
        "ok   cierre de la entrada",
        "0 fallos",
    ] {
        assert!(
            verificacion.stdout.contains(esperado),
            "el informe no comprobó «{esperado}»:\n{}",
            verificacion.stdout
        );
    }
    assert!(
        !verificacion.stdout.contains("FALLO"),
        "no puede quedar ninguna comprobación en fallo:\n{}",
        verificacion.stdout
    );

    // El mismo informe en JSON: la forma que se encadena en un script.
    let en_json = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &inventario().to_string_lossy(),
            "--json",
        ],
        &[],
    );
    comprobar_forma_json(&en_json, &manifiesto);

    // 4. Los instaladores de verdad, si esta máquina los puede ejecutar.
    if cfg!(unix) {
        let raiz = trabajo.join("instalado");
        let instalador = carpeta.join("instalar.sh");
        // El intérprete del sistema lo analiza antes de ejecutarlo: un `.sh` con un error de sintaxis
        // no llega a la persona que descarga el artefacto. (El `.ps1` no tiene comprobador aquí; lo
        // analiza el trabajo de Windows en CI.)
        let sintaxis = correr("sh", &["-n", &instalador.to_string_lossy()], &[]);
        assert!(
            sintaxis.estado,
            "el instalador no analiza: {}",
            sintaxis.stderr
        );
        let con_raiz = raiz.to_string_lossy().into_owned();
        let instalado = correr(
            "sh",
            &[&instalador.to_string_lossy(), "--raiz", &con_raiz],
            &[],
        );
        assert!(
            instalado.estado,
            "el instalador falló:\n{}\n{}",
            instalado.stdout, instalado.stderr
        );
        let version = manifiesto["manifiesto"]["version"]
            .as_str()
            .expect("versión")
            .to_owned();
        for componente in [&mcp_ruta, &ui_ruta] {
            let copia = raiz.join(&version).join(destino).join(componente);
            assert!(
                copia.is_file(),
                "el instalador no dejó {componente} en {copia:?}"
            );
        }
        assert_eq!(
            std::fs::read(raiz.join(&version).join(destino).join(&mcp_ruta)).expect("leer"),
            std::fs::read(&binario).expect("leer el original"),
            "el binario instalado tiene que ser el mismo"
        );

        let quitado = correr(
            "sh",
            &[
                &instalador.to_string_lossy(),
                "--raiz",
                &con_raiz,
                "--desinstalar",
            ],
            &[],
        );
        assert!(quitado.estado, "desinstalar falló: {}", quitado.stderr);
        assert!(
            !raiz.exists(),
            "la desinstalación tiene que dejar la carpeta limpia: {raiz:?}"
        );
    }

    std::fs::remove_dir_all(&trabajo).ok();
}

/// Un destino de otro sistema, para comprobar que el fichero manda sobre el nombre.
fn destino_ajeno() -> &'static str {
    match std::env::consts::OS {
        "macos" => "linux-x64",
        "linux" => "windows-x64",
        _ => "macos-arm64",
    }
}

#[test]
fn un_binario_de_otro_sistema_no_se_empaqueta_con_ese_nombre() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("ajeno");
    let salida = trabajo.join("artefactos");
    let ajeno = destino_ajeno();
    let salida_corrida = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--mcp",
            &binario.to_string_lossy(),
            "--ui",
            &ui.to_string_lossy(),
            "--destino",
            ajeno,
            "--salida",
            &salida.to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !salida_corrida.estado,
        "no se puede empaquetar un binario de {} como {ajeno}",
        std::env::consts::OS
    );
    let esperado = match ajeno {
        "linux-x64" => "ELF",
        "windows-x64" => "PE",
        _ => "Mach-O",
    };
    // El error dice qué es el fichero, cuál de los dos componentes falló y qué se esperaba.
    assert!(
        salida_corrida.stderr.contains(esperado),
        "el error tiene que decir qué contenedor es: {}",
        salida_corrida.stderr
    );
    assert!(
        salida_corrida.stderr.contains("el MCP"),
        "el error tiene que decir qué componente es: {}",
        salida_corrida.stderr
    );
    assert!(
        !salida
            .join("campus-usc-mcp-0.1.0-".to_owned() + ajeno)
            .exists(),
        "y no puede dejar un artefacto a medias"
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

// Los dos componentes tienen que estar en SHA256SUMS con su ruta relativa, en el formato que
// comprueba `shasum -a 256 -c` desde la raíz del artefacto.
#[cfg(unix)]
#[test]
fn los_dos_componentes_aparecen_en_sha256sums() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("sumas");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);

    let texto = std::fs::read_to_string(carpeta.join("SHA256SUMS")).expect("SHA256SUMS");
    let lineas: Vec<&str> = texto.lines().collect();
    assert_eq!(
        lineas.len(),
        2,
        "una línea por componente, ni una más: {texto}"
    );
    for (linea, ruta) in lineas.iter().zip([&mcp_ruta, &ui_ruta]) {
        let (hash, nombre) = linea
            .split_once("  ")
            .unwrap_or_else(|| panic!("«{linea}» no tiene dos espacios"));
        assert_eq!(hash.len(), 64, "«{hash}» no es un sha256");
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "«{hash}»");
        assert_eq!(nombre, ruta, "la ruta tiene que ser la relativa del bin/");
    }
    // Y el manifiesto dice lo mismo que el fichero de sumas.
    let documentos = std::fs::read_to_string(carpeta.join("artefacto.json")).expect("manifiesto");
    let documentos: serde_json::Value = serde_json::from_str(&documentos).expect("json");
    for (indice, ruta) in [&mcp_ruta, &ui_ruta].into_iter().enumerate() {
        assert_eq!(documentos["componentes"][indice]["archivo"], *ruta);
        assert!(
            lineas[indice].starts_with(
                documentos["componentes"][indice]["sha256"]
                    .as_str()
                    .expect("sha256")
            ),
            "la suma de {ruta} no es la del manifiesto"
        );
    }

    // La comprobación de verdad: la herramienta del sistema, desde la raíz del artefacto.
    let herramienta = if Command::new("shasum").arg("--version").output().is_ok() {
        "shasum"
    } else {
        "sha256sum"
    };
    let mut orden = Command::new(herramienta);
    if herramienta == "shasum" {
        orden.args(["-a", "256", "-c", "SHA256SUMS"]);
    } else {
        orden.args(["-c", "SHA256SUMS"]);
    }
    let comprobacion = orden
        .current_dir(&carpeta)
        .output()
        .expect("comprobar las sumas con la herramienta del sistema");
    assert!(
        comprobacion.status.success(),
        "las sumas no cuadran:\n{}\n{}",
        String::from_utf8_lossy(&comprobacion.stdout),
        String::from_utf8_lossy(&comprobacion.stderr)
    );

    std::fs::remove_dir_all(&trabajo).ok();
}

#[test]
fn sin_ui_es_un_error_de_uso_y_no_empaqueta_nada() {
    let Some(binario) = binario_del_piloto() else {
        assert!(
            std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
            "CAMPUS_DIST_EXIGIR_BINARIO está definido y no hay binario del piloto: compílalo antes"
        );
        eprintln!("omitida: no hay binario del piloto para comprobar el error de uso");
        return;
    };
    let trabajo = carpeta_de_trabajo("sin-ui");
    let salida = trabajo.join("artefactos");
    let corrida = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--mcp",
            &binario.to_string_lossy(),
            "--destino",
            destino_local(),
            "--salida",
            &salida.to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !corrida.estado,
        "--ui es obligatorio y esto no puede salir bien"
    );
    assert!(
        corrida.stderr.contains("--ui"),
        "el error tiene que nombrar --ui: {}",
        corrida.stderr
    );
    assert!(
        !salida.exists(),
        "un error de uso no puede dejar artefactos a medias"
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

#[test]
fn el_alias_binario_sigue_empaquetando_el_mcp() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("alias");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--binario");
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);
    assert_eq!(manifiesto["manifiesto"]["componentes"][0]["rol"], "mcp-cli");
    assert_eq!(
        manifiesto["manifiesto"]["componentes"][0]["archivo"],
        mcp_ruta
    );
    assert_eq!(
        manifiesto["manifiesto"]["componentes"][1]["archivo"],
        ui_ruta
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

#[test]
fn el_leeme_nombra_los_dos_binarios_y_las_tres_subordenes() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("leeme");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let leeme = std::fs::read_to_string(carpeta.join("LEEME.md")).expect("LEEME.md");
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);
    for esperado in [&mcp_ruta, &ui_ruta] {
        assert!(leeme.contains(esperado), "el LEEME no nombra {esperado}");
    }
    for orden in ["manifest", "call", "doctor"] {
        assert!(leeme.contains(orden), "el LEEME no nombra «{orden}»");
    }
    assert!(leeme.contains("stdio"), "tiene que decir que habla stdio");
    assert!(leeme.contains("--resumen"), "y cómo se pide el resumen");
    assert!(
        leeme.contains("no la abre nunca"),
        "tiene que decir que el servidor no abre la ventana"
    );
    assert!(
        leeme.contains("marketplace"),
        "tiene que decir que ChatGPT exige catálogo"
    );
    assert!(
        leeme.contains("desde su interfaz"),
        "y que Claude se instala desde su interfaz"
    );
    // Lo que no puede pasar: mandar `tar -xf` en un .zip o `Expand-Archive` en un .tar.
    if destino.starts_with("windows") {
        for ajeno in ["tar -xf", "./instalar.sh"] {
            assert!(!leeme.contains(ajeno), "un .zip no manda «{ajeno}»");
        }
    } else {
        assert!(
            !leeme.contains("Expand-Archive"),
            "un .tar no manda Expand-Archive"
        );
    }
    std::fs::remove_dir_all(&trabajo).ok();
}

#[test]
fn artefacto_json_lleva_componentes_y_el_principal_sigue_en_sha256_contenido() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("manifiesto");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let texto = std::fs::read_to_string(carpeta.join("artefacto.json")).expect("artefacto.json");
    let dentro: serde_json::Value = serde_json::from_str(&texto).expect("json");
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);

    assert_eq!(
        dentro["esquema"], 2,
        "el esquema de dos componentes es el 2"
    );
    let componentes = dentro["componentes"].as_array().expect("componentes");
    assert_eq!(componentes.len(), 2);
    assert_eq!(componentes[0]["rol"], "mcp-cli");
    assert_eq!(componentes[0]["archivo"], mcp_ruta);
    assert_eq!(componentes[0]["nombre"], "campus-usc-mcp");
    assert_eq!(componentes[0]["modo"], "0755");
    let arquitectura = componentes[0]["arquitectura"]
        .as_str()
        .expect("arquitectura");
    assert!(
        ["Mach-O", "ELF", "PE"]
            .iter()
            .any(|contenedor| arquitectura.contains(contenedor)),
        "la arquitectura se lee del fichero: {arquitectura}"
    );
    assert_eq!(componentes[1]["rol"], "ui");
    assert_eq!(componentes[1]["archivo"], ui_ruta);
    assert_eq!(componentes[1]["nombre"], "campus-usc-ui");
    // El nivel de artefacto sigue siendo el del componente principal, que es lo que lee el
    // verificador de siempre.
    assert_eq!(dentro["sha256"], componentes[0]["sha256"]);
    assert_eq!(dentro["contenido"], componentes[0]["archivo"]);
    assert_eq!(dentro["bytes"], componentes[0]["bytes"]);
    assert!(dentro.get("sha256_archivo").is_none());
    assert!(
        dentro.get("nombre").is_none(),
        "el nombre vive en componentes"
    );

    let externo = salida
        .join(manifiesto["archivo"].as_str().expect("archivo"))
        .with_extension("json");
    let externo = std::fs::read_to_string(&externo).expect("manifiesto de fuera");
    let externo: serde_json::Value = serde_json::from_str(&externo).expect("json");
    assert_eq!(
        externo["sha256_archivo"], manifiesto["sha256_archivo"],
        "el de fuera añade el hash del archivo"
    );
    assert_eq!(externo["componentes"], dentro["componentes"]);
    std::fs::remove_dir_all(&trabajo).ok();
}

// El desinstalador quita los dos ficheros del recibo y no se lleva por delante otra versión que
// esté al lado.
#[cfg(unix)]
#[test]
fn el_desinstalador_quita_los_dos_ficheros_y_deja_otra_version_al_lado() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("dos-ficheros");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let version = manifiesto["manifiesto"]["version"]
        .as_str()
        .expect("versión")
        .to_owned();
    let instalador = carpeta.join("instalar.sh");
    let (mcp_ruta, ui_ruta) = ficheros_de_componentes(destino);

    let raiz = trabajo.join("instalado");
    let con_raiz = raiz.to_string_lossy().into_owned();
    let instalado = correr(
        "sh",
        &[&instalador.to_string_lossy(), "--raiz", &con_raiz],
        &[],
    );
    assert!(instalado.estado, "instalar falló: {}", instalado.stderr);

    let de_esta_version = raiz.join(&version).join(destino);
    assert!(de_esta_version.join(&mcp_ruta).is_file());
    assert!(de_esta_version.join(&ui_ruta).is_file());
    let recibo = std::fs::read_to_string(de_esta_version.join("recibo.txt")).expect("recibo");
    assert_eq!(
        recibo.lines().count(),
        2,
        "el recibo tiene los dos ficheros: {recibo}"
    );

    // Otra versión al lado, con lo suyo dentro.
    let otra = raiz.join("9.9.9").join(destino).join("bin");
    std::fs::create_dir_all(&otra).expect("otra versión");
    let suyo = otra.join("campus-usc-mcp");
    std::fs::write(&suyo, b"otra version").expect("fichero de otra versión");

    let quitado = correr(
        "sh",
        &[
            &instalador.to_string_lossy(),
            "--raiz",
            &con_raiz,
            "--desinstalar",
        ],
        &[],
    );
    assert!(quitado.estado, "desinstalar falló: {}", quitado.stderr);
    assert!(
        !de_esta_version.join(&mcp_ruta).exists(),
        "el recibo incluye el MCP"
    );
    assert!(
        !de_esta_version.join(&ui_ruta).exists(),
        "el recibo incluye la ventana"
    );
    assert!(
        !de_esta_version.exists(),
        "y la carpeta de esta versión se va si queda vacía"
    );
    assert!(
        !raiz.join(&version).exists(),
        "igual que la carpeta de la versión"
    );
    assert!(
        suyo.is_file(),
        "y la otra versión se queda donde está: {suyo:?}"
    );
    assert!(raiz.is_dir(), "la raíz sigue teniendo la otra versión");

    std::fs::remove_dir_all(&trabajo).ok();
}

/// Un artefacto con la forma del esquema 2 y ficheros que no le corresponden: sirve para comprobar
/// lo que el verificador rechaza sin depender de que haya binarios compilados.
fn artefacto_de_mentira(trabajo: &Path) -> PathBuf {
    let carpeta = trabajo.join("campus-usc-mcp-0.1.0-macos-arm64");
    std::fs::create_dir_all(carpeta.join("bin")).expect("carpeta");
    // Un manifiesto con la forma del esquema 2 y un binario que no le corresponde.
    std::fs::write(
        carpeta.join("artefacto.json"),
        serde_json::json!({
            "esquema": 2,
            "version": "0.1.0",
            "destino": "macos-arm64",
            "triple": "aarch64-apple-darwin",
            "sistema": "macOS 13 o superior (Apple Silicon)",
            "plataforma": "darwin",
            "maquina": "arm64",
            "formato": "tar",
            "archivo": "campus-usc-mcp-0.1.0-macos-arm64.tar",
            "sha256": "00".repeat(32),
            "contenido": "bin/campus-usc-mcp",
            "bytes": 3,
            "epoch": 315_532_800,
            "rustc": "de prueba",
            "firma": "sin_firmar",
            "notarizacion": "no",
            "protocolo": "2025-06-18",
            "herramientas": ["list_courses"],
            "alcance": "de prueba",
            "cliente_documentado": true,
            "componentes": [
                {
                    "nombre": "campus-usc-mcp",
                    "archivo": "bin/campus-usc-mcp",
                    "rol": "mcp-cli",
                    "sha256": "00".repeat(32),
                    "bytes": 3,
                    "arquitectura": "Mach-O arm64",
                    "modo": "0755"
                },
                {
                    "nombre": "campus-usc-ui",
                    "archivo": "bin/campus-usc-ui",
                    "rol": "ui",
                    "sha256": "11".repeat(32),
                    "bytes": 3,
                    "arquitectura": "Mach-O arm64",
                    "modo": "0755"
                }
            ]
        })
        .to_string(),
    )
    .expect("manifiesto");
    std::fs::write(carpeta.join("bin/campus-usc-mcp"), b"no soy el binario").expect("binario");
    std::fs::write(carpeta.join("bin/campus-usc-ui"), b"ni yo").expect("ventana");
    std::fs::write(carpeta.join("LEEME.md"), b"leeme").expect("leeme");
    std::fs::write(
        carpeta.join("SHA256SUMS"),
        format!(
            "{}  bin/campus-usc-mcp\n{}  bin/campus-usc-ui\n",
            "00".repeat(32),
            "11".repeat(32)
        ),
    )
    .expect("sumas");
    std::fs::write(carpeta.join("instalar.sh"), b"#!/bin/sh\n").expect("instalador");
    carpeta
}

#[test]
fn un_artefacto_manipulado_no_pasa_la_verificacion() {
    let trabajo = carpeta_de_trabajo("manipulado");
    let carpeta = artefacto_de_mentira(&trabajo);

    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &inventario().to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !verificacion.estado,
        "un artefacto con el hash cambiado no puede pasar"
    );
    // El fallo dice qué componente y qué le pasa, no solo que algo falló.
    assert!(
        verificacion
            .stdout
            .contains("FALLO fichero de bin/campus-usc-mcp"),
        "el informe tiene que nombrar el componente:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("sha256"),
        "y qué no cuadra:\n{}",
        verificacion.stdout
    );

    std::fs::remove_dir_all(&trabajo).ok();
}

// Un inventario ausente no puede acabar en «todo bien»: es un fallo que dice qué ruta falta.
#[test]
fn sin_inventario_la_verificacion_falla_y_dice_que_falta() {
    let trabajo = carpeta_de_trabajo("sin-inventario");
    let carpeta = artefacto_de_mentira(&trabajo);
    let ausente = trabajo.join("no-existe-tools_manifest.json");

    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &ausente.to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !verificacion.estado,
        "sin inventario no se puede dar nada por bueno:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("FALLO inventario del oráculo"),
        "la comprobación del inventario tiene que estar y fallar:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion
            .stdout
            .contains(&ausente.to_string_lossy().into_owned()),
        "y el mensaje tiene que decir la ruta que falta:\n{}",
        verificacion.stdout
    );
    // Y las herramientas no se dan por buenas sin inventario: no puede decir que todo cuadra.
    assert!(
        verificacion
            .stdout
            .contains("FALLO herramientas en el inventario"),
        "sin inventario no se puede afirmar que nada sea inventado:\n{}",
        verificacion.stdout
    );

    std::fs::remove_dir_all(&trabajo).ok();
}

/// La revisión del piloto lo encontró: un recibo con una ruta de fuera se llevaba por delante el
/// fichero. Ahora la desinstalación solo borra dentro de su carpeta, y esto lo sujeta.
#[cfg(unix)]
#[test]
fn la_desinstalacion_no_toca_nada_fuera_de_su_carpeta() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("recibo");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let version = manifiesto["manifiesto"]["version"]
        .as_str()
        .expect("versión")
        .to_owned();

    let raiz = trabajo.join("instalado");
    let instalado = correr(
        "sh",
        &[
            &carpeta.join("instalar.sh").to_string_lossy(),
            "--raiz",
            &raiz.to_string_lossy(),
        ],
        &[],
    );
    assert!(instalado.estado, "instalar falló: {}", instalado.stderr);

    // Un recibo manipulado que intenta borrar algo de fuera.
    let fuera = trabajo.join("importante.txt");
    std::fs::write(&fuera, b"no me borres").expect("fichero de fuera");
    let recibo = raiz.join(version).join(destino).join("recibo.txt");
    let mut lineas = std::fs::read_to_string(&recibo).expect("recibo");
    let _ = writeln!(lineas, "{}", fuera.display());
    std::fs::write(&recibo, lineas).expect("recibo manipulado");

    let quitado = correr(
        "sh",
        &[
            &carpeta.join("instalar.sh").to_string_lossy(),
            "--raiz",
            &raiz.to_string_lossy(),
            "--desinstalar",
        ],
        &[],
    );
    assert!(quitado.estado, "desinstalar falló: {}", quitado.stderr);
    assert!(
        fuera.is_file(),
        "la desinstalación borró un fichero que no era suyo: {fuera:?}"
    );
    assert!(
        quitado.stderr.contains("no se toca"),
        "y tiene que avisar de lo que no toca: {}",
        quitado.stderr
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

/// El recuento se dice como «N de M del inventario del oráculo», con las dos cifras leídas de los
/// ficheros: ni un número fijo en el código ni una lista de nombres escrita a mano.
#[test]
fn el_recuento_sale_del_manifiesto_del_artefacto_y_del_inventario() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("recuento");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let anunciadas = manifiesto["manifiesto"]["herramientas"]
        .as_array()
        .expect("el manifiesto declara herramientas")
        .len();
    let total = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(inventario()).expect("inventario del oráculo"),
    )
    .expect("el inventario es JSON")
    .as_array()
    .expect("el inventario es una lista")
    .len();

    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &inventario().to_string_lossy(),
        ],
        &[],
    );
    assert!(
        verificacion.estado,
        "con el inventario del oráculo tiene que verificar entero:\n{}",
        verificacion.stdout
    );
    let esperado = format!(
        "ok   herramientas en el inventario: {anunciadas} de {total} del inventario del oráculo"
    );
    assert!(
        verificacion.stdout.contains(&esperado),
        "el recuento tiene que ser «{esperado}»:\n{}",
        verificacion.stdout
    );
    // Y las anotaciones se comparan con las del inventario, no se inventan.
    assert!(
        verificacion.stdout.contains("ok   annotations"),
        "las anotaciones tienen que cuadrar con el inventario:\n{}",
        verificacion.stdout
    );

    std::fs::remove_dir_all(&trabajo).ok();
}

/// Una herramienta anunciada que no está en el inventario del oráculo es un fallo, y el detalle dice
/// cuál: el artefacto no puede anunciar nada que el oráculo no tenga.
#[test]
fn una_herramienta_que_no_esta_en_el_inventario_es_un_fallo() {
    let Some((binario, ui)) = binarios() else {
        omitida_sin_binarios();
        return;
    };
    let trabajo = carpeta_de_trabajo("herramienta-inventada");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let manifiesto = empaquetar(&binario, &ui, destino, &salida, "1765000000", "--mcp");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let primera = manifiesto["manifiesto"]["herramientas"][0]
        .as_str()
        .expect("el manifiesto declara herramientas")
        .to_owned();

    // El inventario del oráculo sin la primera herramienta que el artefacto declara.
    let completo: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(inventario()).expect("inventario del oráculo"),
    )
    .expect("el inventario es JSON");
    let recortado: Vec<&serde_json::Value> = completo
        .as_array()
        .expect("el inventario es una lista")
        .iter()
        .filter(|entrada| entrada["name"] != primera.as_str())
        .collect();
    let ruta_recortado = trabajo.join("inventario-sin-una.json");
    std::fs::write(
        &ruta_recortado,
        serde_json::to_string(&recortado).expect("json"),
    )
    .expect("inventario recortado");

    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
            "--inventario",
            &ruta_recortado.to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !verificacion.estado,
        "una herramienta que no está en el inventario no puede pasar:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion
            .stdout
            .contains("FALLO herramientas en el inventario"),
        "la comprobación del inventario tiene que fallar:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion
            .stdout
            .contains(&format!("no están en él: {primera}")),
        "el detalle tiene que nombrar «{primera}»:\n{}",
        verificacion.stdout
    );

    std::fs::remove_dir_all(&trabajo).ok();
}
