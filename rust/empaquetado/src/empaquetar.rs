//! Empaquetar: de unos binarios compilados a un archivo reproducible con su manifiesto y su hash.
//!
//! Lo que se empaqueta es lo que se ha medido: los bytes de cada binario se leen una vez, se hashean
//! y se escriben en el archivo desde memoria. No hay una segunda lectura entre el hash y el archivo
//! que pueda discrepar.
//!
//! Todo lo que entra en el archivo es determinista: fecha fija por `--epoch`, orden fijo de
//! ficheros, sin uid ni gid, y el JSON con las claves en el orden en que se insertan
//! (`preserve_order`). Dos ejecuciones con los mismos binarios y la misma fecha dan el mismo sha256.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::archivo::Entrada;
use crate::destinos::{self, Binario, Destino, Formato};
use crate::hash::{hex, sha256};
use crate::manifiesto::{self, Datos, DatosBinario};
use crate::{binario, plantillas, tar, zip};

/// Lo que hay que empaquetar y con qué fecha.
#[derive(Debug)]
pub(crate) struct Peticion {
    /// Las rutas de los binarios compilados. Tienen que ser los declarados en [`destinos::BINARIOS`],
    /// con su nombre de Cargo: ni uno menos ni uno de más.
    pub binarios: Vec<PathBuf>,
    /// A qué destino va.
    pub destino: Destino,
    /// Dónde se dejan el archivo, su `.sha256` y su manifiesto externo.
    pub salida: PathBuf,
    /// La versión. Si no se dice, se le pregunta a los binarios; si se dice, tiene que coincidir.
    pub version: Option<String>,
    /// La fecha de las cabeceras y de los ficheros de texto.
    pub epoch: u64,
    /// Estado real de firma. Por defecto, `sin_firmar`.
    pub firma: String,
    /// Estado real de notarización. Por defecto, `no`.
    pub notarizacion: String,
    /// `rustc --version` con el que se compiló.
    pub rustc: String,
}

/// Un binario ya empaquetado.
#[derive(Clone, Debug)]
pub(crate) struct EmpaquetadoBinario {
    /// El nombre real del ejecutable dentro del paquete.
    pub nombre: String,
    /// El sha256 de sus bytes.
    pub sha256: String,
    /// Su tamaño.
    pub bytes: u64,
    /// El contenedor y la arquitectura que se leyeron del fichero.
    pub arquitectura: String,
}

/// Lo que ha salido.
#[derive(Debug)]
pub(crate) struct Empaquetado {
    /// El archivo `.tar` o `.zip`.
    pub archivo: PathBuf,
    /// La carpeta desplegada, que es lo que se verifica.
    pub carpeta: PathBuf,
    /// El manifiesto externo, ya escrito.
    pub manifiesto: Value,
    /// Los binarios que han viajado, en su orden.
    pub binarios: Vec<EmpaquetadoBinario>,
    /// El sha256 del archivo.
    pub sha256_archivo: String,
    /// La versión empaquetada.
    pub version: String,
}

/// El nombre de Cargo de un binario, sacado de la ruta que se pasó por `--binario`.
///
/// Se acepta `campus-mcp-rs` y `campus-mcp-rs.exe`: en Windows el ejecutable lleva extensión y quien
/// llama no tiene por qué quitarla.
#[must_use]
fn nombre_de_cargo(ruta: &Path) -> String {
    ruta.file_stem().map_or_else(
        || ruta.display().to_string(),
        |nombre| nombre.to_string_lossy().into_owned(),
    )
}

/// Comprueba que los binarios pedidos son los del paquete, y los devuelve en el orden en que viajan.
///
/// Esto es lo que alinea la lista: si falta uno, el paquete no sale; si sobra uno, el paquete no
/// sale y el error dice qué es y por qué no viaja. La ventana cae en el segundo caso.
///
/// # Errors
///
/// Si un nombre no es de los declarados, si está repetido o si falta alguno de ellos.
pub(crate) fn ordenar_binarios(rutas: &[PathBuf]) -> Result<Vec<(Binario, PathBuf)>, String> {
    let mut elegidos: Vec<(Binario, PathBuf)> = Vec::with_capacity(rutas.len());
    for ruta in rutas {
        let nombre = nombre_de_cargo(ruta);
        if let Some(excluido) = destinos::excluido_por_nombre(&nombre) {
            return Err(format!(
                "«{}» no viaja en este paquete: {}",
                excluido.nombre, excluido.motivo
            ));
        }
        let Some(binario) = destinos::binario_por_nombre(&nombre) else {
            let conocidos: Vec<&str> = destinos::BINARIOS
                .iter()
                .map(|binario| binario.nombre)
                .collect();
            return Err(format!(
                "«{nombre}» no es un binario del paquete: los que viajan son {}",
                conocidos.join(", ")
            ));
        };
        if elegidos
            .iter()
            .any(|(otro, _)| otro.nombre == binario.nombre)
        {
            return Err(format!(
                "«{}» está repetido: cada binario va una sola vez",
                binario.nombre
            ));
        }
        elegidos.push((binario, ruta.clone()));
    }
    let faltan: Vec<&str> = destinos::BINARIOS
        .iter()
        .filter(|esperado| {
            !elegidos
                .iter()
                .any(|(elegido, _)| elegido.nombre == esperado.nombre)
        })
        .map(|binario| binario.nombre)
        .collect();
    if !faltan.is_empty() {
        return Err(format!(
            "el paquete lleva {} binarios y falta --binario de: {}",
            destinos::BINARIOS.len(),
            faltan.join(", ")
        ));
    }
    // En el orden de la tabla y no en el que llegaron: dos ejecuciones con los argumentos cambiados
    // de orden tienen que dar el mismo archivo.
    let mut en_orden = Vec::with_capacity(elegidos.len());
    for esperado in destinos::BINARIOS {
        if let Some((binario, ruta)) = elegidos
            .iter()
            .find(|(elegido, _)| elegido.nombre == esperado.nombre)
        {
            en_orden.push((*binario, ruta.clone()));
        }
    }
    Ok(en_orden)
}

/// Empaqueta los binarios para el destino.
///
/// # Errors
///
/// Si un binario no se puede leer o ejecutar, si no contesta `--version` o `manifest`, si los
/// binarios no son del destino, o si no se puede escribir en la salida.
// El orden importa —leer los binarios, preguntarles su versión y sus herramientas, hashear, escribir
// el archivo y los tres ficheros de al lado— y se lee mejor seguido que repartido en ayudantes.
#[allow(clippy::too_many_lines)]
pub(crate) fn ejecutar(peticion: &Peticion) -> Result<Empaquetado, String> {
    let declarados = ordenar_binarios(&peticion.binarios)?;

    let mut datos_binarios = Vec::with_capacity(declarados.len());
    let mut contenidos: Vec<Vec<u8>> = Vec::with_capacity(declarados.len());
    let mut version: Option<String> = None;
    for (binario, ruta) in &declarados {
        if !ruta.is_file() {
            return Err(format!(
                "no existe el binario {}: compílalo antes de empaquetar",
                ruta.display()
            ));
        }
        let bytes = std::fs::read(ruta)
            .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
        if bytes.is_empty() {
            return Err(format!("{} está vacío", ruta.display()));
        }

        // Antes de nada, que el fichero sea el ejecutable del destino: sin esto, un Mach-O puede
        // salir dentro de un artefacto que dice `windows-x64` y el manifiesto afirmaría un triple
        // falso.
        let descripcion =
            binario::describir(&bytes).map_err(|error| format!("{}: {error}", ruta.display()))?;
        let arquitectura = binario::comprobar(&descripcion, peticion.destino)
            .map_err(|error| format!("{}: {error}", ruta.display()))?;

        // Un paquete, una versión: si los binarios no coinciden, el LEEME mentiría sobre alguno.
        let dicha = version_del_binario(ruta)?;
        if let Some(pedida) = &peticion.version
            && *pedida != dicha
        {
            return Err(format!(
                "--version dice {pedida} y {} dice {dicha}",
                ruta.display()
            ));
        }
        match &version {
            None => version = Some(dicha),
            Some(primera) if *primera != dicha => {
                return Err(format!(
                    "el paquete declara una sola versión y los binarios no coinciden: \
                     {primera} frente a {dicha} en {}",
                    ruta.display()
                ));
            }
            Some(_) => {}
        }

        datos_binarios.push(DatosBinario {
            nombre: peticion.destino.ejecutable(*binario),
            papel: binario.papel.id(),
            descripcion: binario.descripcion,
            sha256: hex(&sha256(&bytes)),
            bytes: bytes.len() as u64,
            arquitectura: arquitectura.clone(),
        });
        contenidos.push(bytes);
    }
    let Some(version) = version else {
        return Err("no hay binarios que empaquetar".to_owned());
    };
    // Los nombres de dentro del archivo, ya con la versión que dicen los binarios.
    let base = peticion.destino.base(&version);
    let nombres: Vec<String> = declarados
        .iter()
        .map(|(binario, _)| format!("{base}/{}", peticion.destino.ejecutable(*binario)))
        .collect();

    let herramientas = match declarados
        .iter()
        .find(|(binario, _)| binario.papel == destinos::Papel::Servidor)
    {
        Some((_, ruta)) => herramientas_del_binario(ruta)?,
        None => {
            return Err(
                "el paquete no lleva el servidor MCP: no hay herramientas que anunciar".to_owned(),
            );
        }
    };

    let datos = Datos {
        destino: peticion.destino,
        version: version.clone(),
        binarios: datos_binarios.clone(),
        epoch: peticion.epoch,
        rustc: peticion.rustc.clone(),
        firma: peticion.firma.clone(),
        notarizacion: peticion.notarizacion.clone(),
        herramientas,
    };

    let nombre_leeme = format!("{base}/LEEME.md");
    let nombre_manifiesto = format!("{base}/artefacto.json");
    let nombre_sumas = format!("{base}/SHA256SUMS");
    let nombre_instalador = format!("{base}/{}", peticion.destino.instalador());

    let dentro = datos.dentro();
    let texto_manifiesto = serde_json::to_string_pretty(&dentro)
        .map_err(|error| format!("no se pudo escribir el manifiesto: {error}"))?;
    let texto_sumas = texto_de_sumas(&datos.binarios);
    let texto_leeme = plantillas::leeme(&datos);
    let texto_instalador = plantillas::instalador(&datos);

    let mut entradas: Vec<Entrada<'_>> = nombres
        .iter()
        .zip(&contenidos)
        .map(|(nombre, contenido)| Entrada {
            nombre,
            modo: 0o755,
            contenido,
        })
        .collect();
    entradas.push(Entrada {
        nombre: &nombre_leeme,
        modo: 0o644,
        contenido: texto_leeme.as_bytes(),
    });
    entradas.push(Entrada {
        nombre: &nombre_manifiesto,
        modo: 0o644,
        contenido: texto_manifiesto.as_bytes(),
    });
    entradas.push(Entrada {
        nombre: &nombre_sumas,
        modo: 0o644,
        contenido: texto_sumas.as_bytes(),
    });
    entradas.push(Entrada {
        nombre: &nombre_instalador,
        modo: 0o755,
        contenido: texto_instalador.as_bytes(),
    });

    let paquete = match peticion.destino.formato {
        Formato::Tar => tar::escribir(&entradas, peticion.epoch),
        Formato::Zip => zip::escribir(&entradas, peticion.epoch),
    }
    .map_err(|error| format!("no se pudo escribir el archivo: {error}"))?;

    std::fs::create_dir_all(&peticion.salida).map_err(|error| {
        format!(
            "no se pudo crear la carpeta de salida {}: {error}",
            peticion.salida.display()
        )
    })?;

    let carpeta = peticion.salida.join(&base);
    // Se despliega en la carpeta de salida y no en `carpeta`: los nombres de las entradas ya llevan
    // el prefijo `base/`, que es lo que hace que el archivo se descomprima en una sola carpeta.
    desplegar(&peticion.salida, &entradas)?;

    let archivo = peticion.salida.join(peticion.destino.archivo(&version));
    std::fs::write(&archivo, &paquete)
        .map_err(|error| format!("no se pudo escribir {}: {error}", archivo.display()))?;
    let sha256_archivo = hex(&sha256(&paquete));

    let sumas_archivo = peticion
        .salida
        .join(format!("{}.sha256", archivo_name(&archivo)));
    std::fs::write(
        &sumas_archivo,
        manifiesto::suma(&archivo_name(&archivo), &sha256_archivo),
    )
    .map_err(|error| format!("no se pudo escribir {}: {error}", sumas_archivo.display()))?;

    let externo = datos.fuera(&sha256_archivo);
    let ruta_externo = peticion.salida.join(format!("{base}.json"));
    let texto_externo = serde_json::to_string_pretty(&externo)
        .map_err(|error| format!("no se pudo escribir el manifiesto externo: {error}"))?;
    std::fs::write(&ruta_externo, &texto_externo)
        .map_err(|error| format!("no se pudo escribir {}: {error}", ruta_externo.display()))?;

    Ok(Empaquetado {
        archivo,
        carpeta,
        manifiesto: externo,
        binarios: datos_binarios
            .into_iter()
            .map(|binario| EmpaquetadoBinario {
                nombre: binario.nombre,
                sha256: binario.sha256,
                bytes: binario.bytes,
                arquitectura: binario.arquitectura,
            })
            .collect(),
        sha256_archivo,
        version,
    })
}

/// El `SHA256SUMS` del artefacto: una línea por binario, en el orden en que viajan.
///
/// Se construye aparte para poder comprobar los seis destinos sin compilar para los seis: un `.zip`
/// de Windows lista `campus-mcp-rs.exe` y un `.tar` lista `campus-mcp-rs`.
#[must_use]
pub(crate) fn texto_de_sumas(binarios: &[DatosBinario]) -> String {
    binarios
        .iter()
        .map(|binario| manifiesto::suma(&binario.nombre, &binario.sha256))
        .collect()
}

/// Deja en disco lo mismo que va dentro del archivo, con sus permisos.
///
/// El verificador y las pruebas del instalador trabajan sobre esta carpeta extraída del archivo, no
/// sobre una copia distinta: lo que se comprueba es lo que viaja.
fn desplegar(carpeta: &Path, entradas: &[Entrada<'_>]) -> Result<(), String> {
    for entrada in entradas {
        let mut ruta = carpeta.to_path_buf();
        let mut tramos = entrada.nombre.split('/').peekable();
        while let Some(tramo) = tramos.next() {
            ruta = ruta.join(tramo);
            if tramos.peek().is_some() {
                std::fs::create_dir_all(&ruta)
                    .map_err(|error| format!("no se pudo crear {}: {error}", ruta.display()))?;
            }
        }
        std::fs::write(&ruta, entrada.contenido)
            .map_err(|error| format!("no se pudo escribir {}: {error}", ruta.display()))?;
        poner_modo(&ruta, entrada.modo)?;
    }
    Ok(())
}

#[cfg(unix)]
fn poner_modo(ruta: &Path, modo: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(modo)).map_err(|error| {
        format!(
            "no se pudo dar permisos {modo:o} a {}: {error}",
            ruta.display()
        )
    })
}

#[cfg(not(unix))]
fn poner_modo(_ruta: &Path, _modo: u32) -> Result<(), String> {
    // En Windows no hay bits de permiso: el formato del archivo los lleva para quien descomprima en
    // un sistema que sí los tenga, y aquí no hay nada que aplicar.
    Ok(())
}

/// El nombre del fichero sin su carpeta.
#[must_use]
pub(crate) fn archivo_name(ruta: &Path) -> String {
    ruta.file_name().map_or_else(
        || ruta.display().to_string(),
        |nombre| nombre.to_string_lossy().into_owned(),
    )
}

/// La versión que anuncia el binario: la última palabra de `--version`.
///
/// # Errors
///
/// Si el binario no se puede ejecutar o no imprime nada.
pub(crate) fn version_del_binario(binario: &Path) -> Result<String, String> {
    let salida = Command::new(binario)
        .arg("--version")
        .output()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", binario.display()))?;
    if !salida.status.success() {
        return Err(format!(
            "{} --version salió con {}: {}",
            binario.display(),
            salida.status,
            String::from_utf8_lossy(&salida.stderr).trim()
        ));
    }
    let texto = String::from_utf8_lossy(&salida.stdout);
    texto
        .split_whitespace()
        .next_back()
        .map(str::to_owned)
        .ok_or_else(|| format!("{} --version no imprimió nada", binario.display()))
}

/// Las herramientas que anuncia el binario, en su orden.
///
/// # Errors
///
/// Si el binario no contesta `manifest` o el JSON no tiene la forma esperada.
pub(crate) fn herramientas_del_binario(binario: &Path) -> Result<Vec<String>, String> {
    let salida = Command::new(binario)
        .arg("manifest")
        .output()
        .map_err(|error| {
            format!(
                "no se pudo ejecutar {} manifest: {error}",
                binario.display()
            )
        })?;
    if !salida.status.success() {
        return Err(format!(
            "{} manifest salió con {}",
            binario.display(),
            salida.status
        ));
    }
    let documento: Value = serde_json::from_slice(&salida.stdout)
        .map_err(|error| format!("{} manifest no es JSON: {error}", binario.display()))?;
    let lista = documento["tools"].as_array().ok_or_else(|| {
        format!(
            "{} manifest no trae la lista de herramientas",
            binario.display()
        )
    })?;
    let mut nombres = Vec::with_capacity(lista.len());
    for herramienta in lista {
        let nombre = herramienta["name"].as_str().ok_or_else(|| {
            format!(
                "{} manifest trae una herramienta sin nombre: {herramienta}",
                binario.display()
            )
        })?;
        nombres.push(nombre.to_owned());
    }
    Ok(nombres)
}

/// Lo que se imprime al terminar de empaquetar: ni más ni menos que lo que se puede comprobar.
#[must_use]
pub(crate) fn informe_texto(empaquetado: &Empaquetado) -> String {
    let destino = empaquetado.manifiesto["destino"].as_str().unwrap_or("?");
    let triple = empaquetado.manifiesto["triple"].as_str().unwrap_or("?");
    let mut lineas = vec![
        format!("empaquetado: {}", archivo_name(&empaquetado.archivo)),
        format!("destino: {destino} ({triple})"),
        format!("versión: {}", empaquetado.version),
        format!("binarios: {}", empaquetado.binarios.len()),
    ];
    for binario in &empaquetado.binarios {
        lineas.push(format!(
            "  {}: {} bytes, sha256 {}",
            binario.nombre, binario.bytes, binario.sha256
        ));
    }
    lineas.push(format!(
        "sha256 del archivo: {}",
        empaquetado.sha256_archivo
    ));
    lineas.push(format!(
        "firma: {}",
        empaquetado.manifiesto["firma"].as_str().unwrap_or("?")
    ));
    lineas.push(format!(
        "notarización: {}",
        empaquetado.manifiesto["notarizacion"]
            .as_str()
            .unwrap_or("?")
    ));
    lineas.push(format!("carpeta: {}", empaquetado.carpeta.display()));
    if let Some(herramientas) = empaquetado.manifiesto["herramientas"].as_array() {
        lineas.push(format!("herramientas: {}", herramientas.len()));
    }
    lineas.join("\n")
}

/// El manifiesto como JSON compacto, para encadenar en un script.
#[must_use]
pub(crate) fn informe_json(empaquetado: &Empaquetado) -> Value {
    json!({
        "archivo": archivo_name(&empaquetado.archivo),
        "carpeta": empaquetado.carpeta.display().to_string(),
        "version": empaquetado.version,
        "binarios": empaquetado.binarios.iter().map(|binario| json!({
            "nombre": binario.nombre,
            "sha256": binario.sha256,
            "bytes": binario.bytes,
            "arquitectura": binario.arquitectura,
        })).collect::<Vec<Value>>(),
        "sha256_archivo": empaquetado.sha256_archivo,
        "manifiesto": empaquetado.manifiesto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;

    fn peticion(binarios: Vec<PathBuf>) -> Peticion {
        Peticion {
            binarios,
            destino: buscar("macos-arm64").expect("destino"),
            salida: std::env::temp_dir().join("campus-dist-prueba-vacia"),
            version: None,
            epoch: 315_532_800,
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            rustc: "rustc de prueba".to_owned(),
        }
    }

    #[test]
    fn sin_binario_no_se_empaqueta_nada() {
        let solo_el_servidor = peticion(vec![PathBuf::from("/no/existe/campus-mcp-rs")]);
        let error = ejecutar(&solo_el_servidor).expect_err("tiene que fallar");
        assert!(
            error.contains("el paquete lleva 2 binarios y falta --binario de: campus-fuentes"),
            "{error}"
        );

        let los_dos = peticion(vec![
            PathBuf::from("/no/existe/campus-mcp-rs"),
            PathBuf::from("/no/existe/campus-fuentes"),
        ]);
        let error = ejecutar(&los_dos).expect_err("tiene que fallar");
        assert!(error.contains("no existe el binario"), "{error}");
    }

    #[test]
    fn la_ventana_se_rechaza_con_su_motivo() {
        let con_la_ventana = peticion(vec![
            PathBuf::from("/no/existe/campus-mcp-rs"),
            PathBuf::from("/no/existe/campus-fuentes"),
            PathBuf::from("/no/existe/campus-usc-ui"),
        ]);
        let error = ejecutar(&con_la_ventana).expect_err("tiene que fallar");
        assert!(error.contains("campus-usc-ui"), "{error}");
        assert!(error.contains("ventana"), "{error}");
        assert!(error.contains("no viaja"), "{error}");
    }

    #[test]
    fn un_binario_desconocido_se_rechaza_sin_leerlo() {
        let con_otra_cosa = peticion(vec![
            PathBuf::from("/no/existe/campus-mcp-rs"),
            PathBuf::from("/no/existe/campus-fuentes"),
            PathBuf::from("/no/existe/otra-cosa"),
        ]);
        let error = ejecutar(&con_otra_cosa).expect_err("tiene que fallar");
        assert!(error.contains("otra-cosa"), "{error}");
        assert!(error.contains("campus-mcp-rs, campus-fuentes"), "{error}");
    }

    #[test]
    fn el_orden_de_los_argumentos_no_cambia_el_resultado() {
        let uno = ordenar_binarios(&[
            PathBuf::from("/x/campus-mcp-rs"),
            PathBuf::from("/x/campus-fuentes"),
        ])
        .expect("orden");
        let otro = ordenar_binarios(&[
            PathBuf::from("/x/campus-fuentes"),
            PathBuf::from("/x/campus-mcp-rs"),
        ])
        .expect("orden");
        let nombres = |pares: &[(Binario, PathBuf)]| -> Vec<&'static str> {
            pares.iter().map(|(binario, _)| binario.nombre).collect()
        };
        assert_eq!(nombres(&uno), ["campus-mcp-rs", "campus-fuentes"]);
        assert_eq!(nombres(&uno), nombres(&otro));
    }

    #[test]
    fn el_ejecutable_de_windows_se_acepta_con_punto_exe() {
        let pares = ordenar_binarios(&[
            PathBuf::from("/x/campus-mcp-rs.exe"),
            PathBuf::from("/x/campus-fuentes.exe"),
        ])
        .expect("orden");
        assert_eq!(pares.len(), 2);
    }

    /// Lo que dice cada destino, sin compilar para cada uno: los dos binarios, con su nombre real y
    /// su extensión, cada uno con su sha256 y una sola vez.
    #[test]
    fn los_seis_destinos_listan_los_dos_binarios_con_su_sha256() {
        for destino in destinos::DESTINOS {
            let binarios: Vec<DatosBinario> = destinos::BINARIOS
                .iter()
                .map(|binario| DatosBinario {
                    nombre: destino.ejecutable(*binario),
                    papel: binario.papel.id(),
                    descripcion: binario.descripcion,
                    sha256: "ab".repeat(32),
                    bytes: 1,
                    arquitectura: "de prueba".to_owned(),
                })
                .collect();
            let texto = crate::empaquetar::texto_de_sumas(&binarios);
            let lineas: Vec<&str> = texto.lines().collect();
            assert_eq!(lineas.len(), destinos::BINARIOS.len(), "{texto}");
            for (linea, (esperado, binario)) in
                lineas.iter().zip(destinos::BINARIOS.iter().zip(&binarios))
            {
                let (sha, nombre) = linea.split_once("  ").expect("formato de shasum");
                assert_eq!(sha, "ab".repeat(32), "{}: {linea}", destino.id);
                assert_eq!(nombre, binario.nombre);
                let extension = match destino.formato {
                    Formato::Zip => ".exe",
                    Formato::Tar => "",
                };
                assert_eq!(
                    nombre,
                    format!("{}{extension}", esperado.nombre),
                    "{}: el nombre real del binario",
                    destino.id
                );
            }
        }
    }

    #[test]
    fn el_nombre_del_archivo_se_saca_de_la_ruta() {
        assert_eq!(archivo_name(Path::new("/tmp/a/b.zip")), "b.zip");
    }
}
