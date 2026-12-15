//! La prueba de extremo a extremo: empaquetar el binario de verdad y verificarlo.
//!
//! Usa el binario del piloto por la ruta que le digan —`CAMPUS_DIST_BINARIO`, o la que haya en
//! `../target/{release,debug}/campus-mcp-rs`— y todo lo demás lo hace llamando a `campus-dist` como
//! lo llamaría CI: sin tocar funciones por dentro.
//!
//! Si el binario no está, la prueba se salta con el motivo escrito. En CI no se salta: el flujo de
//! trabajo define `CAMPUS_DIST_EXIGIR_BINARIO=1` y entonces la ausencia es un fallo, para que un
//! `cargo test` verde no signifique «no probé nada».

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
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
        .join("golden")
        .join("pilot_cases.json")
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

/// La prueba se lee como el recorrido de un artefacto: empaquetar, verificar, instalar y quitar.
#[allow(clippy::too_many_lines)]
#[test]
fn empaqueta_verifica_y_desinstala_sin_dejar_rastro() {
    let Some(binario) = binario_del_piloto() else {
        assert!(
            std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
            "CAMPUS_DIST_EXIGIR_BINARIO está definido y no hay binario del piloto: compílalo antes"
        );
        eprintln!(
            "omitida: no hay binario del piloto. Compila con `cargo build --release -p campus-cli` \
             en rust/ o define CAMPUS_DIST_BINARIO."
        );
        return;
    };

    let trabajo = carpeta_de_trabajo("e2e");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let binario = binario.to_string_lossy().into_owned();
    let salida_arg = salida.to_string_lossy().into_owned();
    let epoch = "1765000000";

    // 1. Empaquetar.
    let primera = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--binario",
            &binario,
            "--destino",
            destino,
            "--salida",
            &salida_arg,
            "--epoch",
            epoch,
            "--json",
        ],
        &[],
    );
    assert!(
        primera.estado,
        "empaquetar falló: {}\n{}",
        primera.stdout, primera.stderr
    );
    let manifiesto: serde_json::Value =
        serde_json::from_str(&primera.stdout).expect("empaquetar --json devuelve JSON");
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

    // 2. Empaquetar otra vez: mismo binario y misma fecha, mismos bytes.
    let segunda = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--binario",
            &binario,
            "--destino",
            destino,
            "--salida",
            &salida_arg,
            "--epoch",
            epoch,
            "--json",
        ],
        &[],
    );
    assert!(segunda.estado, "el segundo empaquetado falló");
    let otra_vez: serde_json::Value = serde_json::from_str(&segunda.stdout).expect("json");
    assert_eq!(
        otra_vez["sha256_archivo"], sha_archivo,
        "dos empaquetados iguales tienen que dar el mismo archivo"
    );

    // 3. Verificar la carpeta desplegada, que es lo que va dentro del archivo.
    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
        ],
        &[],
    );
    assert!(
        verificacion.estado,
        "la verificación falló:\n{}\n{}",
        verificacion.stdout, verificacion.stderr
    );
    assert!(
        verificacion.stdout.contains("0 fallos"),
        "el informe tiene que decir que no hubo fallos:\n{}",
        verificacion.stdout
    );
    for esperado in [
        "sha256 del binario",
        "permiso de ejecución",
        "manifest",
        "contrato stdio",
    ] {
        assert!(
            verificacion.stdout.contains(esperado),
            "el informe no comprobó «{esperado}»:\n{}",
            verificacion.stdout
        );
    }

    // 4. El instalador de verdad, si esta máquina lo puede ejecutar.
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
        let copia = raiz.join(version).join(destino).join("campus-usc-mcp");
        assert!(
            copia.is_file(),
            "el instalador no dejó el binario en {copia:?}"
        );
        assert_eq!(
            std::fs::read(&copia).expect("leer el instalado"),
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
    let Some(binario) = binario_del_piloto() else {
        assert!(
            std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
            "CAMPUS_DIST_EXIGIR_BINARIO está definido y no hay binario del piloto: compílalo antes"
        );
        eprintln!("omitida: no hay binario del piloto para comprobar la arquitectura");
        return;
    };
    let trabajo = carpeta_de_trabajo("ajeno");
    let salida = trabajo.join("artefactos");
    let ajeno = destino_ajeno();
    let salida_corrida = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--binario",
            &binario.to_string_lossy(),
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
    assert!(
        salida_corrida.stderr.contains(esperado),
        "el error tiene que decir qué contenedor es: {}",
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

#[test]
fn un_artefacto_manipulado_no_pasa_la_verificacion() {
    let trabajo = carpeta_de_trabajo("manipulado");
    let carpeta = trabajo.join("campus-usc-mcp-0.1.0-macos-arm64");
    std::fs::create_dir_all(&carpeta).expect("carpeta");
    // Un manifiesto con la forma correcta y un binario que no le corresponde.
    std::fs::write(
        carpeta.join("artefacto.json"),
        serde_json::json!({
            "esquema": 1,
            "nombre": "campus-usc-mcp",
            "version": "0.1.0",
            "destino": "macos-arm64",
            "sistema": "macOS 13 o superior (Apple Silicon)",
            "triple": "aarch64-apple-darwin",
            "plataforma": "darwin",
            "maquina": "arm64",
            "formato": "tar",
            "archivo": "campus-usc-mcp-0.1.0-macos-arm64.tar",
            "contenido": "campus-usc-mcp",
            "sha256": "00".repeat(32),
            "bytes": 3,
            "epoch": 315_532_800,
            "rustc": "de prueba",
            "firma": "sin_firmar",
            "notarizacion": "no",
            "protocolo": "2025-06-18",
            "herramientas": ["list_courses"],
            "alcance": "de prueba"
        })
        .to_string(),
    )
    .expect("manifiesto");
    std::fs::write(carpeta.join("campus-usc-mcp"), b"no soy el binario").expect("binario");
    std::fs::write(carpeta.join("LEEME.md"), b"leeme").expect("leeme");
    std::fs::write(carpeta.join("SHA256SUMS"), b"00  campus-usc-mcp\n").expect("sumas");
    std::fs::write(carpeta.join("instalar.sh"), b"#!/bin/sh\n").expect("instalador");

    let verificacion = correr(
        campus_dist(),
        &[
            "verificar",
            "--directorio",
            &carpeta.to_string_lossy(),
            "--fixtures",
            &fichas().to_string_lossy(),
        ],
        &[],
    );
    assert!(
        !verificacion.estado,
        "un artefacto con el hash cambiado no puede pasar"
    );
    assert!(
        verificacion.stdout.contains("sha256 del binario"),
        "el informe tiene que decir qué comprobación falló:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("FALLO"),
        "y marcarla como fallo:\n{}",
        verificacion.stdout
    );

    std::fs::remove_dir_all(&trabajo).ok();
}

/// La revisión del piloto lo encontró: un recibo con una ruta de fuera se llevaba por delante el
/// fichero. Ahora la desinstalación solo borra dentro de su carpeta, y esto lo sujeta.
#[cfg(unix)]
#[test]
fn la_desinstalacion_no_toca_nada_fuera_de_su_carpeta() {
    let Some(binario) = binario_del_piloto() else {
        assert!(
            std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
            "CAMPUS_DIST_EXIGIR_BINARIO está definido y no hay binario del piloto: compílalo antes"
        );
        eprintln!("omitida: no hay binario del piloto para probar el recibo");
        return;
    };
    let trabajo = carpeta_de_trabajo("recibo");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let corrida = correr(
        campus_dist(),
        &[
            "empaquetar",
            "--binario",
            &binario.to_string_lossy(),
            "--destino",
            destino,
            "--salida",
            &salida.to_string_lossy(),
            "--json",
        ],
        &[],
    );
    assert!(corrida.estado, "empaquetar falló: {}", corrida.stderr);
    let manifiesto: serde_json::Value = serde_json::from_str(&corrida.stdout).expect("json");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));
    let version = manifiesto["manifiesto"]["version"]
        .as_str()
        .expect("versión");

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
