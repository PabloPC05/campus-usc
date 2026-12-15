//! Empaquetar: de dos binarios compilados a un archivo reproducible con su manifiesto y su hash.
//!
//! Lo que se empaqueta es lo que se ha medido: los bytes de cada binario se leen una vez, se
//! hashean y se escriben en el archivo desde memoria. No hay una segunda lectura entre el hash y el
//! archivo que pueda discrepar.
//!
//! Todo lo que entra en el archivo es determinista: fecha fija por `--epoch`, orden fijo de
//! ficheros, sin uid ni gid, y el JSON con las claves en el orden en que se insertan
//! (`preserve_order`). Dos ejecuciones con los mismos binarios y la misma fecha dan el mismo
//! sha256.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::archivo::Entrada;
use crate::cliente;
use crate::destinos::{self, Destino, Formato};
use crate::hash::{hex, sha256};
use crate::manifiesto::{self, Componente, Datos, MODO_EJECUTABLE, ROL_MCP, ROL_UI};
use crate::{binario, plantillas, tar, zip};

/// Lo que hay que empaquetar y con qué fecha.
#[derive(Debug)]
pub(crate) struct Peticion {
    /// El binario del MCP y su CLI, compilado para el destino.
    pub mcp: PathBuf,
    /// El binario de la ventana, compilado para el mismo destino.
    pub ui: PathBuf,
    /// A qué destino va.
    pub destino: Destino,
    /// Dónde se dejan el archivo, su `.sha256` y su manifiesto externo.
    pub salida: PathBuf,
    /// La versión. Si no se dice, se le pregunta al binario del MCP.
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

/// Lo que ha salido, componente a componente.
#[derive(Debug)]
pub(crate) struct Resumen {
    /// El nombre del componente.
    pub nombre: &'static str,
    /// Su ruta relativa dentro del artefacto.
    pub archivo: String,
    /// Su rol.
    pub rol: &'static str,
    /// Su sha256.
    pub sha256: String,
    /// Su tamaño.
    pub bytes: u64,
}

/// Lo que ha salido.
#[derive(Debug)]
pub(crate) struct Empaquetado {
    /// El archivo `.tar` o `.zip`.
    pub archivo: PathBuf,
    /// La carpeta desplegada, que es lo que se verifica.
    pub carpeta: PathBuf,
    /// El paquete `.mcpb` que va al lado del archivo.
    pub mcpb: PathBuf,
    /// El sha256 del paquete `.mcpb`.
    pub sha256_mcpb: String,
    /// El manifiesto externo, ya escrito.
    pub manifiesto: Value,
    /// Los dos componentes, el principal primero.
    pub componentes: Vec<Resumen>,
    /// El sha256 del archivo.
    pub sha256_archivo: String,
    /// La versión empaquetada.
    pub version: String,
}

impl Empaquetado {
    /// El componente principal, que es el que describe el nivel de artefacto.
    fn principal(&self) -> &Resumen {
        // Siempre hay dos y el primero es el principal: lo construye `ejecutar`.
        &self.componentes[0]
    }
}

/// Empaqueta los dos binarios para el destino.
///
/// # Errors
///
/// Si un componente no se puede leer, no es un ejecutable de este destino o no contesta
/// `--version` y `manifest` (el del MCP), o si no se puede escribir en la salida. Los dos
/// componentes se miran **antes** de escribir nada: un artefacto a medias no se deja.
// El orden importa —leer y validar los dos ficheros, preguntarle al MCP su versión y sus
// herramientas, hashear, escribir el archivo y los ficheros de al lado— y se lee mejor seguido que
// repartido en ayudantes.
#[allow(clippy::too_many_lines)]
pub(crate) fn ejecutar(peticion: &Peticion) -> Result<Empaquetado, String> {
    let bytes_mcp = leer_componente(&peticion.mcp, "el binario del MCP")?;
    let bytes_ui = leer_componente(&peticion.ui, "el binario de la ventana")?;

    // Antes de nada, que cada fichero sea el ejecutable del destino: sin esto, un Mach-O puede salir
    // dentro de un artefacto que dice `windows-x64` y el manifiesto afirmaría un triple falso.
    let arquitectura_mcp = validar(&bytes_mcp, peticion.destino, "el MCP", &peticion.mcp)?;
    let arquitectura_ui = validar(&bytes_ui, peticion.destino, "la ventana", &peticion.ui)?;

    let version = match &peticion.version {
        Some(version) => version.clone(),
        None => version_del_binario(&peticion.mcp)?,
    };
    // Las herramientas se le preguntan al servidor, que es el único que las tiene.
    let herramientas = herramientas_del_binario(&peticion.mcp)?;

    let datos = Datos {
        destino: peticion.destino,
        version: version.clone(),
        epoch: peticion.epoch,
        rustc: peticion.rustc.clone(),
        firma: peticion.firma.clone(),
        notarizacion: peticion.notarizacion.clone(),
        herramientas,
        mcp: componente(
            peticion.destino,
            destinos::NOMBRE_MCP,
            ROL_MCP,
            &bytes_mcp,
            arquitectura_mcp,
        ),
        ui: componente(
            peticion.destino,
            destinos::NOMBRE_UI,
            ROL_UI,
            &bytes_ui,
            arquitectura_ui,
        ),
    };

    // Los documentos de cliente y el paquete `.mcpb`, antes de nada más: el manifiesto de fuera
    // declara el sha256 del `.mcpb`, así que hay que tenerlo calculado antes de escribirlo. El
    // binario que entra en el paquete es el mismo `bytes_mcp` que se ha medido, no una relectura.
    let documentos = cliente::preparar(&datos, &bytes_mcp, peticion.epoch)?;
    let sha256_mcpb = hex(&sha256(&documentos.mcpb));
    let nombre_mcpb = cliente::nombre_mcpb(peticion.destino, &version);

    let base = peticion.destino.base(&version);
    let nombre_mcp = format!("{base}/{}", datos.mcp.archivo);
    let nombre_ui = format!("{base}/{}", datos.ui.archivo);
    let nombre_leeme = format!("{base}/LEEME.md");
    let nombre_manifiesto = format!("{base}/artefacto.json");
    let nombre_sumas = format!("{base}/SHA256SUMS");
    let nombre_instalador = format!("{base}/{}", peticion.destino.instalador());

    let dentro = datos.dentro();
    let texto_manifiesto = serde_json::to_string_pretty(&dentro)
        .map_err(|error| format!("no se pudo escribir el manifiesto: {error}"))?;
    let texto_sumas = datos.sumas();
    let texto_leeme = plantillas::leeme(&datos);
    let texto_instalador = plantillas::instalador(&datos);

    // Orden fijo: primero los dos componentes, en el orden del manifiesto, y después los textos.
    let mut entradas = vec![
        Entrada {
            nombre: &nombre_mcp,
            modo: MODO_EJECUTABLE,
            contenido: &bytes_mcp,
        },
        Entrada {
            nombre: &nombre_ui,
            modo: MODO_EJECUTABLE,
            contenido: &bytes_ui,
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
            modo: MODO_EJECUTABLE,
            contenido: texto_instalador.as_bytes(),
        },
    ];
    // Y los cuatro documentos de cliente, al final y en su orden: `cliente/mcp.json`,
    // `cliente/plugin.json`, `cliente/manifest.json` y `cliente/LEEME-cliente.md`.
    //
    // Van dentro de la carpeta del artefacto como todo lo demás: `cliente::entradas()` devuelve
    // rutas relativas al paquete cliente (`cliente/mcp.json`), así que el prefijo lo pone quien
    // escribe el archivo. Sin él salían en la raíz del `.tar` —una segunda carpeta al descomprimir—
    // y el despliegue los dejaba al lado del artefacto, no dentro; el verificador los buscaba dentro
    // y los cuatro fallaban.
    let del_cliente = documentos.entradas();
    let nombres_cliente: Vec<String> = del_cliente
        .iter()
        .map(|entrada| format!("{base}/{}", entrada.nombre))
        .collect();
    for (indice, entrada) in del_cliente.iter().enumerate() {
        entradas.push(Entrada {
            nombre: &nombres_cliente[indice],
            modo: entrada.modo,
            contenido: entrada.contenido,
        });
    }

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

    // El `.mcpb` va al lado del archivo, con su propia línea de suma: es otro fichero publicado, y
    // quien lo descargue tiene que poder comprobarlo sin descargar el artefacto entero.
    let ruta_mcpb = peticion.salida.join(&nombre_mcpb);
    std::fs::write(&ruta_mcpb, &documentos.mcpb)
        .map_err(|error| format!("no se pudo escribir {}: {error}", ruta_mcpb.display()))?;
    let sumas_mcpb = peticion.salida.join(format!("{nombre_mcpb}.sha256"));
    std::fs::write(&sumas_mcpb, manifiesto::suma(&nombre_mcpb, &sha256_mcpb))
        .map_err(|error| format!("no se pudo escribir {}: {error}", sumas_mcpb.display()))?;

    let externo = datos.fuera(&sha256_archivo, &sha256_mcpb);
    let ruta_externo = peticion.salida.join(format!("{base}.json"));
    let texto_externo = serde_json::to_string_pretty(&externo)
        .map_err(|error| format!("no se pudo escribir el manifiesto externo: {error}"))?;
    std::fs::write(&ruta_externo, &texto_externo)
        .map_err(|error| format!("no se pudo escribir {}: {error}", ruta_externo.display()))?;

    let componentes = vec![resumen(&datos.mcp), resumen(&datos.ui)];
    Ok(Empaquetado {
        archivo,
        carpeta,
        mcpb: ruta_mcpb,
        sha256_mcpb,
        manifiesto: externo,
        componentes,
        sha256_archivo,
        version,
    })
}

/// El resumen de un componente para el informe.
fn resumen(componente: &Componente) -> Resumen {
    Resumen {
        nombre: componente.nombre,
        archivo: componente.archivo.clone(),
        rol: componente.rol,
        sha256: componente.sha256.clone(),
        bytes: componente.bytes,
    }
}

/// Arma el componente con lo medido de sus bytes.
fn componente(
    destino: Destino,
    nombre: &'static str,
    rol: &'static str,
    bytes: &[u8],
    arquitectura: String,
) -> Componente {
    Componente {
        nombre,
        archivo: destino.ruta_componente(nombre),
        rol,
        sha256: hex(&sha256(bytes)),
        bytes: bytes.len() as u64,
        arquitectura,
        modo: MODO_EJECUTABLE,
    }
}

/// Lee un componente entero, o dice qué falta.
fn leer_componente(ruta: &Path, etiqueta: &str) -> Result<Vec<u8>, String> {
    if !ruta.is_file() {
        return Err(format!(
            "no existe {etiqueta} {}: compílalo antes de empaquetar",
            ruta.display()
        ));
    }
    let bytes = std::fs::read(ruta)
        .map_err(|error| format!("no se pudo leer {etiqueta} {}: {error}", ruta.display()))?;
    if bytes.is_empty() {
        return Err(format!("{etiqueta} {} está vacío", ruta.display()));
    }
    Ok(bytes)
}

/// Comprueba que el fichero es un ejecutable del destino y devuelve qué es.
///
/// El error dice lo que el fichero es (`Mach-O (macOS) arm64`, `ELF (Linux) x86_64`…) y lo que el
/// destino esperaba, con la ruta del componente delante: quien lo lea sabe qué fichero pasó y qué
/// había que pasar.
fn validar(
    bytes: &[u8],
    destino: Destino,
    componente: &str,
    ruta: &Path,
) -> Result<String, String> {
    let descripcion = binario::describir(bytes)
        .map_err(|error| format!("{componente} ({}): {error}", ruta.display()))?;
    binario::comprobar(&descripcion, destino)
        .map_err(|error| format!("{componente} ({}): {error}", ruta.display()))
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
    ];
    for componente in &empaquetado.componentes {
        lineas.push(format!(
            "componente {} ({}): {} bytes, sha256 {}",
            componente.rol, componente.archivo, componente.bytes, componente.sha256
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
    lineas.push(format!(
        "documentos de cliente: {}, {}, {}, {}",
        cliente::MCP,
        cliente::PLUGIN,
        cliente::MANIFEST,
        cliente::LEEME
    ));
    lineas.push(format!(
        "paquete de cliente: {} (sha256 {})",
        archivo_name(&empaquetado.mcpb),
        empaquetado.sha256_mcpb
    ));
    lineas.push(format!("carpeta: {}", empaquetado.carpeta.display()));
    if let Some(herramientas) = empaquetado.manifiesto["herramientas"].as_array() {
        lineas.push(format!("herramientas: {}", herramientas.len()));
    }
    lineas.join("\n")
}

/// El manifiesto como JSON compacto, para encadenar en un script.
///
/// `sha256` y `bytes` son los del componente principal, que es lo que leen los scripts que ya
/// existían; los dos componentes van en `componentes`.
#[must_use]
pub(crate) fn informe_json(empaquetado: &Empaquetado) -> Value {
    let principal = empaquetado.principal();
    json!({
        "archivo": archivo_name(&empaquetado.archivo),
        "carpeta": empaquetado.carpeta.display().to_string(),
        "version": empaquetado.version,
        "sha256": principal.sha256,
        "bytes": principal.bytes,
        "sha256_archivo": empaquetado.sha256_archivo,
        "mcpb": archivo_name(&empaquetado.mcpb),
        "sha256_mcpb": empaquetado.sha256_mcpb,
        "cliente": empaquetado.manifiesto["cliente"],
        "componentes": empaquetado.componentes.iter().map(|componente| json!({
            "nombre": componente.nombre,
            "archivo": componente.archivo,
            "rol": componente.rol,
            "sha256": componente.sha256,
            "bytes": componente.bytes,
        })).collect::<Vec<Value>>(),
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
            mcp: PathBuf::from("/no/existe/campus-usc-mcp"),
            ui: PathBuf::from("/no/existe/campus-usc-ui"),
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
