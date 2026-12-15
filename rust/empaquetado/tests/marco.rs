//! La prueba de extremo a extremo: empaquetar los binarios de verdad y verificar el artefacto.
//!
//! Usa los binarios del piloto por las rutas que le digan —`CAMPUS_DIST_BINARIO` y
//! `CAMPUS_DIST_FUENTES`, o las que haya en `../target/{release,debug}/`— y todo lo demás lo hace
//! llamando a `campus-dist` como lo llamaría CI: sin tocar funciones por dentro.
//!
//! Si faltan los binarios, la prueba se salta con el motivo escrito. En CI no se salta: el flujo de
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

/// Un binario del paquete: su ruta y el nombre que tiene que llevar dentro del artefacto.
struct Binario {
    nombre: &'static str,
    ruta: PathBuf,
}

fn buscar_binario(variable: &str, nombre: &str) -> Option<PathBuf> {
    if let Ok(ruta) = std::env::var(variable) {
        let ruta = PathBuf::from(ruta);
        return ruta.is_file().then_some(ruta);
    }
    let raiz = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for perfil in ["release", "debug"] {
        let candidato = raiz.join("target").join(perfil).join(nombre);
        if candidato.is_file() {
            return Some(candidato);
        }
    }
    None
}

/// Los dos binarios del paquete, o `None` con el motivo ya escrito si falta alguno.
fn binarios_del_piloto() -> Option<Vec<Binario>> {
    let mut binarios = Vec::new();
    for (variable, nombre) in [
        ("CAMPUS_DIST_BINARIO", "campus-mcp-rs"),
        ("CAMPUS_DIST_FUENTES", "campus-fuentes"),
    ] {
        if let Some(ruta) = buscar_binario(variable, nombre) {
            binarios.push(Binario { nombre, ruta });
        } else {
            assert!(
                std::env::var("CAMPUS_DIST_EXIGIR_BINARIO").is_err(),
                "CAMPUS_DIST_EXIGIR_BINARIO está definido y falta {nombre}: compílalo antes"
            );
            eprintln!(
                "omitida: falta {nombre}. Compila con `cargo build --release --locked` en rust/ \
                 o define {variable}."
            );
            return None;
        }
    }
    Some(binarios)
}

/// El destino que corresponde a esta máquina, para que los binarios se puedan ejecutar al verificar.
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

/// El nombre que el binario tiene dentro del artefacto: el mismo, con `.exe` donde toca.
fn nombre_dentro(nombre: &str) -> String {
    if cfg!(windows) {
        format!("{nombre}.exe")
    } else {
        nombre.to_owned()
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

/// Los argumentos de `empaquetar` para estos binarios, en el orden que sea.
fn argumentos_de_empaquetado(binarios: &[Binario], destino: &str, salida: &str) -> Vec<String> {
    let mut argumentos = vec!["empaquetar".to_owned()];
    for binario in binarios {
        argumentos.push("--binario".to_owned());
        argumentos.push(binario.ruta.to_string_lossy().into_owned());
    }
    argumentos.extend([
        "--destino".to_owned(),
        destino.to_owned(),
        "--salida".to_owned(),
        salida.to_owned(),
        "--json".to_owned(),
    ]);
    argumentos
}

fn correr_vec(argumentos: &[String]) -> Salida {
    let prestados: Vec<&str> = argumentos.iter().map(String::as_str).collect();
    correr(campus_dist(), &prestados, &[])
}

/// La prueba se lee como el recorrido de un artefacto: empaquetar, verificar, instalar y quitar.
#[allow(clippy::too_many_lines)]
#[test]
fn empaqueta_verifica_y_desinstala_sin_dejar_rastro() {
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };

    let trabajo = carpeta_de_trabajo("e2e");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let salida_arg = salida.to_string_lossy().into_owned();
    let epoch = "1765000000";

    // 1. Empaquetar. Los binarios se pasan al revés a propósito: el orden de los argumentos no
    //    puede cambiar el artefacto.
    let mut argumentos = argumentos_de_empaquetado(&binarios, destino, &salida_arg);
    argumentos.push("--epoch".to_owned());
    argumentos.push(epoch.to_owned());
    let primera = correr_vec(&argumentos);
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

    // 2. Los dos binarios están dentro, con el hash que declara el manifiesto y con su papel.
    let declarados = manifiesto["binarios"]
        .as_array()
        .expect("binarios en el informe")
        .clone();
    assert_eq!(declarados.len(), binarios.len(), "{declarados:?}");
    assert_eq!(declarados[0]["nombre"], "campus-mcp-rs");
    assert_eq!(declarados[1]["nombre"], "campus-fuentes");
    let sumas = std::fs::read_to_string(carpeta.join("SHA256SUMS")).expect("SHA256SUMS");
    for (declarado, binario) in declarados.iter().zip(&binarios) {
        let nombre = nombre_dentro(binario.nombre);
        assert_eq!(declarado["nombre"], nombre);
        let ruta = carpeta.join(&nombre);
        assert!(ruta.is_file(), "falta {nombre} dentro del artefacto");
        assert_eq!(
            std::fs::read(&ruta).expect("leer el del artefacto"),
            std::fs::read(&binario.ruta).expect("leer el original"),
            "el binario del artefacto tiene que ser el mismo bytes a bytes"
        );
        let sha = declarado["sha256"].as_str().expect("sha256").to_owned();
        assert_eq!(sha.len(), 64);
        assert!(
            sumas.contains(&format!("{sha}  {nombre}")),
            "SHA256SUMS no trae el hash de {nombre}: {sumas}"
        );
        assert_eq!(
            declarado["bytes"].as_u64(),
            Some(std::fs::metadata(&ruta).expect("tamaño").len())
        );
    }

    // Y la ventana no está, que es lo que el manifiesto dice.
    assert!(
        !carpeta.join(nombre_dentro("campus-usc-ui")).exists(),
        "la ventana no viaja en el paquete"
    );
    assert_eq!(
        manifiesto["manifiesto"]["fuera_del_paquete"][0]["nombre"],
        "campus-usc-ui"
    );

    // 3. Empaquetar otra vez: mismos binarios y misma fecha, mismos bytes.
    let segunda = correr_vec(&argumentos);
    assert!(segunda.estado, "el segundo empaquetado falló");
    let otra_vez: serde_json::Value = serde_json::from_str(&segunda.stdout).expect("json");
    assert_eq!(
        otra_vez["sha256_archivo"], sha_archivo,
        "dos empaquetados iguales tienen que dar el mismo archivo"
    );

    // 4. Verificar la carpeta desplegada, que es lo que va dentro del archivo.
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
        "binarios declarados",
        "sha256 de campus-mcp-rs",
        "sha256 de campus-fuentes",
        "permiso de ejecución de campus-mcp-rs",
        "permiso de ejecución de campus-fuentes",
        "manifest del servidor",
        "contrato stdio",
        "inventario de la CLI de fuentes",
        "ventana fuera del paquete",
    ] {
        assert!(
            verificacion.stdout.contains(esperado),
            "el informe no comprobó «{esperado}»:\n{}",
            verificacion.stdout
        );
    }

    // 5. El instalador de verdad, si esta máquina lo puede ejecutar.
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
        for binario in &binarios {
            let nombre = nombre_dentro(binario.nombre);
            let copia = raiz.join(&version).join(destino).join(&nombre);
            assert!(
                copia.is_file(),
                "el instalador no dejó {nombre} en {copia:?}"
            );
            assert_eq!(
                std::fs::read(&copia).expect("leer el instalado"),
                std::fs::read(&binario.ruta).expect("leer el original"),
                "el {nombre} instalado tiene que ser el mismo"
            );
        }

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

/// Lo que se pidió alinear: un artefacto al que le falta uno de los binarios declarados no pasa.
#[test]
fn un_paquete_sin_la_cli_de_fuentes_no_pasa_la_verificacion() {
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };
    let trabajo = carpeta_de_trabajo("sin-fuentes");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let argumentos = argumentos_de_empaquetado(&binarios, destino, &salida.to_string_lossy());
    let corrida = correr_vec(&argumentos);
    assert!(corrida.estado, "empaquetar falló: {}", corrida.stderr);
    let manifiesto: serde_json::Value = serde_json::from_str(&corrida.stdout).expect("json");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));

    // Le quitamos la CLI, como haría una copia incompleta del artefacto.
    std::fs::remove_file(carpeta.join(nombre_dentro("campus-fuentes"))).expect("quitar la CLI");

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
        "un paquete sin la CLI no puede pasar:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("FALLO"),
        "y tiene que decirlo:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("campus-fuentes"),
        "el fallo tiene que nombrar el binario que falta:\n{}",
        verificacion.stdout
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

/// Y si la ventana se colara dentro, tampoco: el paquete declara que no viaja.
#[test]
fn la_ventana_dentro_del_paquete_no_pasa_la_verificacion() {
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };
    let trabajo = carpeta_de_trabajo("ventana");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let argumentos = argumentos_de_empaquetado(&binarios, destino, &salida.to_string_lossy());
    let corrida = correr_vec(&argumentos);
    assert!(corrida.estado, "empaquetar falló: {}", corrida.stderr);
    let manifiesto: serde_json::Value = serde_json::from_str(&corrida.stdout).expect("json");
    let carpeta = PathBuf::from(manifiesto["carpeta"].as_str().expect("carpeta"));

    std::fs::write(carpeta.join(nombre_dentro("campus-usc-ui")), b"la ventana").expect("colarla");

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
        "la ventana no puede viajar en el paquete:\n{}",
        verificacion.stdout
    );
    assert!(
        verificacion.stdout.contains("ventana fuera del paquete"),
        "el informe tiene que comprobar la ventana:\n{}",
        verificacion.stdout
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

/// La ventana tampoco entra por `--binario`: el error dice qué es y por qué no viaja.
#[test]
fn empaquetar_rechaza_la_ventana_con_su_motivo() {
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };
    // No hace falta que exista el ejecutable de la ventana: se rechaza por su nombre.
    let mut todos: Vec<Binario> = binarios;
    todos.push(Binario {
        nombre: "campus-usc-ui",
        ruta: PathBuf::from("/no/existe/campus-usc-ui"),
    });
    let trabajo = carpeta_de_trabajo("rechazo-ventana");
    let argumentos = argumentos_de_empaquetado(
        &todos,
        destino_local(),
        &trabajo.join("artefactos").to_string_lossy(),
    );
    let corrida = correr_vec(&argumentos);
    assert!(!corrida.estado, "no se puede empaquetar la ventana");
    assert!(
        corrida.stderr.contains("campus-usc-ui") && corrida.stderr.contains("ventana"),
        "el error tiene que decir qué es: {}",
        corrida.stderr
    );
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
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };
    let trabajo = carpeta_de_trabajo("ajeno");
    let salida = trabajo.join("artefactos");
    let ajeno = destino_ajeno();
    let argumentos = argumentos_de_empaquetado(&binarios, ajeno, &salida.to_string_lossy());
    let salida_corrida = correr_vec(&argumentos);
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
        !salida.join("campus-usc-0.1.0-".to_owned() + ajeno).exists(),
        "y no puede dejar un artefacto a medias"
    );
    std::fs::remove_dir_all(&trabajo).ok();
}

#[test]
fn un_artefacto_manipulado_no_pasa_la_verificacion() {
    let trabajo = carpeta_de_trabajo("manipulado");
    let carpeta = trabajo.join("campus-usc-0.1.0-macos-arm64");
    std::fs::create_dir_all(&carpeta).expect("carpeta");
    // Un manifiesto con la forma correcta y unos binarios que no le corresponden.
    std::fs::write(
        carpeta.join("artefacto.json"),
        serde_json::json!({
            "esquema": 2,
            "nombre": "campus-usc",
            "version": "0.1.0",
            "destino": "macos-arm64",
            "sistema": "macOS 13 o superior (Apple Silicon)",
            "triple": "aarch64-apple-darwin",
            "plataforma": "darwin",
            "maquina": "arm64",
            "formato": "tar",
            "archivo": "campus-usc-0.1.0-macos-arm64.tar",
            "binarios": [
                {"nombre": "campus-mcp-rs", "papel": "servidor-mcp", "descripcion": "de prueba", "sha256": "00".repeat(32), "bytes": 3, "arquitectura": "Mach-O arm64"},
                {"nombre": "campus-fuentes", "papel": "cli-fuentes", "descripcion": "de prueba", "sha256": "11".repeat(32), "bytes": 3, "arquitectura": "Mach-O arm64"},
            ],
            "epoch": 315_532_800,
            "rustc": "de prueba",
            "firma": "sin_firmar",
            "notarizacion": "no",
            "protocolo": "2025-06-18",
            "herramientas": ["list_courses"],
            "alcance": "de prueba",
            "fuera_del_paquete": [{"nombre": "campus-usc-ui", "motivo": "la ventana no se reparte todavía"}],
        })
        .to_string(),
    )
    .expect("manifiesto");
    for nombre in ["campus-mcp-rs", "campus-fuentes"] {
        std::fs::write(carpeta.join(nombre), b"no soy el binario").expect("binario");
    }
    std::fs::write(carpeta.join("LEEME.md"), b"leeme").expect("leeme");
    std::fs::write(
        carpeta.join("SHA256SUMS"),
        format!(
            "{}  campus-mcp-rs\n{}  campus-fuentes\n",
            "00".repeat(32),
            "11".repeat(32)
        ),
    )
    .expect("sumas");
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
        verificacion.stdout.contains("sha256 de campus-mcp-rs"),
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
    let Some(binarios) = binarios_del_piloto() else {
        return;
    };
    let trabajo = carpeta_de_trabajo("recibo");
    let salida = trabajo.join("artefactos");
    let destino = destino_local();
    let argumentos = argumentos_de_empaquetado(&binarios, destino, &salida.to_string_lossy());
    let corrida = correr_vec(&argumentos);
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
