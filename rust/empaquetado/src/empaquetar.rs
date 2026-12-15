//! Empaquetar: de un binario compilado a un archivo reproducible con su manifiesto y su hash.
//!
//! Lo que se empaqueta es lo que se ha medido: los bytes del binario se leen una vez, se hashean y
//! se escriben en el archivo desde memoria. No hay una segunda lectura entre el hash y el archivo
//! que pueda discrepar.
//!
//! Todo lo que entra en el archivo es determinista: fecha fija por `--epoch`, orden fijo de
//! ficheros, sin uid ni gid, y el JSON con las claves en el orden en que se insertan
//! (`preserve_order`). Dos ejecuciones con el mismo binario y la misma fecha dan el mismo sha256.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::archivo::Entrada;
use crate::destinos::{Destino, Formato};
use crate::hash::{hex, sha256};
use crate::manifiesto::{self, Datos};
use crate::{binario, plantillas, tar, zip};

/// Lo que hay que empaquetar y con qué fecha.
#[derive(Debug)]
pub(crate) struct Peticion {
    /// El binario compilado para el destino.
    pub binario: PathBuf,
    /// A qué destino va.
    pub destino: Destino,
    /// Dónde se dejan el archivo, su `.sha256` y su manifiesto externo.
    pub salida: PathBuf,
    /// La versión. Si no se dice, se le pregunta al binario.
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

/// Lo que ha salido.
#[derive(Debug)]
pub(crate) struct Empaquetado {
    /// El archivo `.tar` o `.zip`.
    pub archivo: PathBuf,
    /// La carpeta desplegada, que es lo que se verifica.
    pub carpeta: PathBuf,
    /// El manifiesto externo, ya escrito.
    pub manifiesto: Value,
    /// El sha256 del binario.
    pub sha256_binario: String,
    /// El sha256 del archivo.
    pub sha256_archivo: String,
    /// Los bytes del binario.
    pub bytes: u64,
    /// La versión empaquetada.
    pub version: String,
}

/// Empaqueta el binario para el destino.
///
/// # Errors
///
/// Si el binario no se puede leer o ejecutar, si no contesta `--version` o `manifest`, o si no se
/// puede escribir en la salida.
// El orden importa —leer el binario, preguntarle su versión y sus herramientas, hashear, escribir el
// archivo y los tres ficheros de al lado— y se lee mejor seguido que repartido en ayudantes.
#[allow(clippy::too_many_lines)]
pub(crate) fn ejecutar(peticion: &Peticion) -> Result<Empaquetado, String> {
    if !peticion.binario.is_file() {
        return Err(format!(
            "no existe el binario {}: compílalo antes de empaquetar",
            peticion.binario.display()
        ));
    }
    let bytes = std::fs::read(&peticion.binario)
        .map_err(|error| format!("no se pudo leer {}: {error}", peticion.binario.display()))?;
    if bytes.is_empty() {
        return Err(format!("{} está vacío", peticion.binario.display()));
    }

    // Antes de nada, que el fichero sea el ejecutable del destino: sin esto, un Mach-O puede salir
    // dentro de un artefacto que dice `windows-x64` y el manifiesto afirmaría un triple falso.
    let descripcion = binario::describir(&bytes)?;
    let arquitectura = binario::comprobar(&descripcion, peticion.destino)?;

    let version = match &peticion.version {
        Some(version) => version.clone(),
        None => version_del_binario(&peticion.binario)?,
    };
    let herramientas = herramientas_del_binario(&peticion.binario)?;
    let sha256_binario = hex(&sha256(&bytes));
    let datos = Datos {
        destino: peticion.destino,
        version: version.clone(),
        sha256: sha256_binario.clone(),
        bytes: bytes.len() as u64,
        epoch: peticion.epoch,
        rustc: peticion.rustc.clone(),
        firma: peticion.firma.clone(),
        notarizacion: peticion.notarizacion.clone(),
        herramientas,
        arquitectura,
    };

    let base = peticion.destino.base(&version);
    let ejecutable = peticion.destino.ejecutable();
    let nombre_binario = format!("{base}/{ejecutable}");
    let nombre_leeme = format!("{base}/LEEME.md");
    let nombre_manifiesto = format!("{base}/artefacto.json");
    let nombre_sumas = format!("{base}/SHA256SUMS");
    let nombre_instalador = format!("{base}/{}", peticion.destino.instalador());

    let dentro = datos.dentro();
    let texto_manifiesto = serde_json::to_string_pretty(&dentro)
        .map_err(|error| format!("no se pudo escribir el manifiesto: {error}"))?;
    let texto_sumas = manifiesto::suma(&ejecutable, &sha256_binario);
    let texto_leeme = plantillas::leeme(&datos);
    let texto_instalador = plantillas::instalador(&datos);

    let entradas = vec![
        Entrada {
            nombre: &nombre_binario,
            modo: 0o755,
            contenido: &bytes,
        },
        Entrada {
            nombre: &nombre_leeme,
            modo: 0o644,
            contenido: texto_leeme.as_bytes(),
        },
        Entrada {
            nombre: &nombre_manifiesto,
            modo: 0o644,
            contenido: texto_manifiesto.as_bytes(),
        },
        Entrada {
            nombre: &nombre_sumas,
            modo: 0o644,
            contenido: texto_sumas.as_bytes(),
        },
        Entrada {
            nombre: &nombre_instalador,
            modo: 0o755,
            contenido: texto_instalador.as_bytes(),
        },
    ];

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
        sha256_binario,
        sha256_archivo,
        bytes: bytes.len() as u64,
        version,
    })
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
        format!("bytes del binario: {}", empaquetado.bytes),
        format!("sha256 del binario: {}", empaquetado.sha256_binario),
        format!("sha256 del archivo: {}", empaquetado.sha256_archivo),
        format!(
            "firma: {}",
            empaquetado.manifiesto["firma"].as_str().unwrap_or("?")
        ),
        format!(
            "notarización: {}",
            empaquetado.manifiesto["notarizacion"]
                .as_str()
                .unwrap_or("?")
        ),
        format!("carpeta: {}", empaquetado.carpeta.display()),
    ];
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
        "sha256": empaquetado.sha256_binario,
        "sha256_archivo": empaquetado.sha256_archivo,
        "bytes": empaquetado.bytes,
        "manifiesto": empaquetado.manifiesto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;

    #[test]
    fn sin_binario_no_se_empaqueta_nada() {
        let destino = buscar("macos-arm64").expect("destino");
        let peticion = Peticion {
            binario: PathBuf::from("/no/existe/campus-mcp-rs"),
            destino,
            salida: std::env::temp_dir().join("campus-dist-prueba-vacia"),
            version: None,
            epoch: 315_532_800,
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            rustc: "rustc de prueba".to_owned(),
        };
        let error = ejecutar(&peticion).expect_err("tiene que fallar");
        assert!(error.contains("no existe el binario"), "{error}");
    }

    #[test]
    fn el_nombre_del_archivo_se_saca_de_la_ruta() {
        assert_eq!(archivo_name(Path::new("/tmp/a/b.zip")), "b.zip");
    }
}
