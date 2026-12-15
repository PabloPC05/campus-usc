//! `campus-dist`: empaquetado reproducible de los binarios nativos del Campus USC —el servidor MCP y
//! la CLI de fuentes públicas— y verificación del contrato que ya cumplen las pruebas del piloto.
//!
//! Órdenes:
//!
//! ```text
//! campus-dist destinos [--json]
//! campus-dist empaquetar --binario RUTA --destino ID [--salida DIR] [--version V] [--epoch S]
//!                        [--firma ESTADO] [--notarizacion ESTADO] [--rustc TEXTO] [--json]
//! campus-dist verificar [--directorio DIR] [--fixtures RUTA] [--limite SEGUNDOS] [--json]
//! campus-dist enchufe --destino ID [--binario RUTA]
//! ```
//!
//! No publica nada, no firma nada y no toca la configuración de nadie: escribe archivos donde se le
//! dice y habla con el binario por stdio. Ver `rust/docs/DISTRIBUTION.md`.

#![forbid(unsafe_code)]

mod archivo;
mod binario;
mod crc32;
mod destinos;
mod empaquetar;
mod fechas;
mod hash;
mod manifiesto;
mod plantillas;
mod stdio;
mod tar;
mod verificar;
mod zip;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

use crate::destinos::{DESTINOS, Destino};

const AYUDA: &str = "\
campus-dist — empaquetado reproducible y verificación del paquete nativo del Campus USC

Uso:
  campus-dist destinos [--json]                 los seis destinos, su triple y su runner
  campus-dist empaquetar --binario RUTA --binario RUTA --destino ID [opciones]
                                                escribe el archivo, su sha256 y su manifiesto
      --binario RUTA        uno de los binarios del paquete; se repite una vez por binario
      --salida DIR          dónde dejarlos (por defecto ./dist)
      --version V           versión; si falta, se le pregunta a los binarios
      --epoch SEGUNDOS      fecha de las cabeceras (por defecto SOURCE_DATE_EPOCH, o 1980-01-01)
      --firma ESTADO        sin_firmar | ad_hoc | desarrollador_id | notarizado
      --notarizacion EST    no | si
      --rustc TEXTO         la versión de rustc que compiló los binarios
  campus-dist verificar [--directorio DIR] [--fixtures RUTA] [--limite SEGUNDOS] [--json]
                                                comprueba un artefacto desplegado: manifiesto,
                                                hashes, permisos y contrato stdio
  campus-dist enchufe --destino ID [--binario RUTA]
                                                cómo se enchufa el servidor en los paquetes de
                                                escritorio (#38 ChatGPT, #41 Claude)

El paquete lleva dos binarios del workspace y con su nombre real: campus-mcp-rs (el servidor MCP por
stdio) y campus-fuentes (la CLI de fuentes públicas). campus-usc-ui, la ventana, no viaja todavía y
`empaquetar` lo dice con su motivo si se le pasa.

Nada de esto hace red, firma, publica ni escribe configuración de ningún cliente.";

fn main() -> ExitCode {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    match ejecutar(&argumentos) {
        Ok(()) => ExitCode::SUCCESS,
        Err((codigo, mensaje)) => {
            eprintln!("{mensaje}");
            ExitCode::from(codigo)
        }
    }
}

fn ejecutar(argumentos: &[String]) -> Result<(), (u8, String)> {
    match argumentos.first().map(String::as_str) {
        None | Some("--help" | "-h" | "ayuda") => {
            println!("{AYUDA}");
            Ok(())
        }
        Some("--version" | "-V") => {
            println!("campus-dist {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("destinos") => {
            orden_destinos(&argumentos[1..]);
            Ok(())
        }
        Some("empaquetar") => orden_empaquetar(&argumentos[1..]),
        Some("verificar") => orden_verificar(&argumentos[1..]),
        Some("enchufe") => orden_enchufe(&argumentos[1..]),
        Some(otra) => Err((64, format!("orden desconocida: {otra}\n\n{AYUDA}"))),
    }
}

fn orden_destinos(argumentos: &[String]) {
    let destinos: Vec<Value> = DESTINOS
        .iter()
        .map(|destino| {
            json!({
                "id": destino.id,
                "triple": destino.triple,
                "plataforma": destino.plataforma,
                "maquina": destino.maquina,
                "sistema": destino.sistema,
                "formato": destino.formato.extension(),
                "runner": destino.runner,
                "cliente_documentado": destino.cliente_documentado,
                "nota": destino.nota,
            })
        })
        .collect();
    if bandera(argumentos, "--json") {
        imprimir_json(&json!({"destinos": destinos}));
        return;
    }
    for (indice, destino) in DESTINOS.iter().enumerate() {
        println!(
            "{:<14} {:<28} {:<6} {:<22} {}",
            destino.id,
            destino.triple,
            destino.formato.extension(),
            destino.runner,
            if destino.cliente_documentado {
                "cliente documentado"
            } else {
                "cliente sin documentar"
            }
        );
        if indice + 1 == DESTINOS.len() {
            println!();
            println!(
                "Un binario que arranca no es un cliente que lo carga: son dos columnas distintas."
            );
        }
    }
}

fn orden_empaquetar(argumentos: &[String]) -> Result<(), (u8, String)> {
    let destino = destino_pedido(argumentos)?;
    let binarios: Vec<PathBuf> = opciones(argumentos, "--binario")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if binarios.is_empty() {
        let esperados: Vec<&str> = destinos::BINARIOS
            .iter()
            .map(|binario| binario.nombre)
            .collect();
        return Err((
            64,
            format!(
                "falta --binario RUTA: el paquete lleva {} y se pasa una vez por binario ({})",
                destinos::BINARIOS.len(),
                esperados.join(", ")
            ),
        ));
    }
    let salida =
        opcion(argumentos, "--salida").map_or_else(|| PathBuf::from("dist"), PathBuf::from);
    let epoch = match opcion(argumentos, "--epoch") {
        Some(texto) => texto
            .parse::<u64>()
            .map_err(|error| (64, format!("--epoch no es un número de segundos: {error}")))?,
        None => epoch_por_defecto(),
    };
    let peticion = empaquetar::Peticion {
        binarios,
        destino,
        salida,
        version: opcion(argumentos, "--version"),
        epoch,
        firma: opcion(argumentos, "--firma").unwrap_or_else(|| "sin_firmar".to_owned()),
        notarizacion: opcion(argumentos, "--notarizacion").unwrap_or_else(|| "no".to_owned()),
        rustc: opcion(argumentos, "--rustc").unwrap_or_else(version_de_rustc),
    };
    let empaquetado = empaquetar::ejecutar(&peticion).map_err(|error| (1, error))?;
    if bandera(argumentos, "--json") {
        imprimir_json(&empaquetar::informe_json(&empaquetado));
    } else {
        println!("{}", empaquetar::informe_texto(&empaquetado));
    }
    Ok(())
}

fn orden_verificar(argumentos: &[String]) -> Result<(), (u8, String)> {
    let directorio =
        opcion(argumentos, "--directorio").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let fixtures = opcion(argumentos, "--fixtures")
        .map_or_else(verificar::fixtures_por_defecto, PathBuf::from);
    let limite = match opcion(argumentos, "--limite") {
        Some(texto) => texto
            .parse::<u64>()
            .map_err(|error| (64, format!("--limite no es un número de segundos: {error}")))?,
        None => 20,
    };
    let opciones = verificar::Opciones {
        directorio,
        fixtures,
        limite: Duration::from_secs(limite),
    };
    let informe = verificar::ejecutar(&opciones).map_err(|error| (1, error))?;
    if bandera(argumentos, "--json") {
        imprimir_json(&informe.json());
    } else {
        println!("{}", informe.texto());
    }
    if informe.ok() {
        Ok(())
    } else {
        Err((1, String::new()))
    }
}

fn orden_enchufe(argumentos: &[String]) -> Result<(), (u8, String)> {
    let destino = destino_pedido(argumentos)?;
    let servidor = *destinos::BINARIOS
        .iter()
        .find(|binario| binario.papel == destinos::Papel::Servidor)
        .ok_or_else(|| (1, "la tabla del paquete no tiene servidor MCP".to_owned()))?;
    let ejecutable = destino.ejecutable(servidor);
    let binario = opcion(argumentos, "--binario")
        .unwrap_or_else(|| format!("${{PLUGIN_ROOT}}/bin/{ejecutable}"));
    let documento = json!({
        "destino": destino.id,
        "triple": destino.triple,
        "binario": ejecutable,
        "donde_estan_los_paquetes": "los empaquetadores de escritorio (#38 ChatGPT, #41 Claude) no están en este repositorio: esto describe la costura para cuando lleguen, no una orden que se pueda ejecutar desde aquí",
        "claude_desktop": {
            "paquete": "#41 (packaging/claude/build.py, fuera de este repositorio)",
            "costura": format!(
                "python3 packaging/claude/build.py build --target {} --runtime native --executable {binario}",
                destino.id
            ),
            "manifiesto": {"server": {"type": "binary", "entry_point": format!("server/bin/{ejecutable}")}},
            "documentado_por_el_fabricante": destino.cliente_documentado,
            "comprobado_aqui": "el binario habla MCP por stdio, negocia 2025-06-18 y sale con 0 al cerrarle la entrada; que Claude Desktop cargue el paquete no se ha probado en esta máquina",
        },
        "chatgpt_desktop": {
            "paquete": "#38 (packaging/chatgpt, fuera de este repositorio)",
            "costura": "la entrada de mcp.json cambia de `python3 runtime/arranque.py` al binario nativo de al lado",
            "mcp": {"servers": {"campus-usc": {"command": binario.clone(), "args": []}}},
            "instalacion": "el catálogo personal (marketplace.json) sigue haciendo falta: no hay instalación de una carpeta suelta ni de un ZIP",
            "documentado_por_el_fabricante": destino.cliente_documentado,
            "comprobado_aqui": "el mismo stdio; ninguna suposición sobre Python",
        },
        "la_cli_no_se_enchufa": format!(
            "{} no habla MCP y no se declara en ningún cliente: se ejecuta a mano",
            destino.ejecutable(destinos::BINARIOS[1])
        ),
        "no_comprobado": [
            "que un cliente real instale y cargue el paquete",
            "la firma y la notarización (no hay certificado)",
            "los clientes en preview de Linux y en Windows ARM64",
        ],
    });
    imprimir_json(&documento);
    Ok(())
}

fn destino_pedido(argumentos: &[String]) -> Result<Destino, (u8, String)> {
    let id = opcion(argumentos, "--destino").ok_or_else(|| {
        (
            64,
            "falta --destino ID (ver `campus-dist destinos`)".to_owned(),
        )
    })?;
    destinos::buscar(&id).ok_or_else(|| {
        let conocidos: Vec<&str> = DESTINOS.iter().map(|destino| destino.id).collect();
        (
            64,
            format!("«{id}» no es un destino conocido: {}", conocidos.join(", ")),
        )
    })
}

/// El valor de `--clave valor` o `--clave=valor`.
fn opcion(argumentos: &[String], nombre: &str) -> Option<String> {
    let mut iter = argumentos.iter();
    while let Some(actual) = iter.next() {
        if actual == nombre {
            return iter.next().cloned();
        }
        if let Some(valor) = actual.strip_prefix(&format!("{nombre}=")) {
            return Some(valor.to_owned());
        }
    }
    None
}

/// Todos los valores de `--clave valor` o `--clave=valor`, en el orden en que aparecen.
///
/// `--binario` se repite una vez por binario del paquete, así que hay que leerlos todos y no el
/// primero: quedarse con el primero empaquetaría un paquete incompleto sin decirlo.
fn opciones(argumentos: &[String], nombre: &str) -> Vec<String> {
    let prefijo = format!("{nombre}=");
    let mut valores = Vec::new();
    let mut iter = argumentos.iter();
    while let Some(actual) = iter.next() {
        if actual == nombre {
            if let Some(valor) = iter.next() {
                valores.push(valor.clone());
            }
        } else if let Some(valor) = actual.strip_prefix(&prefijo) {
            valores.push(valor.to_owned());
        }
    }
    valores
}

/// Si `--clave` está presente.
fn bandera(argumentos: &[String], nombre: &str) -> bool {
    argumentos.iter().any(|argumento| argumento == nombre)
}

/// La fecha de las cabeceras: `SOURCE_DATE_EPOCH` si está, y si no el 1 de enero de 1980.
///
/// Un valor fijo por defecto y no el reloj del sistema: un artefacto empaquetado dos veces sin decir
/// nada tiene que salir idéntico.
fn epoch_por_defecto() -> u64 {
    std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|texto| texto.parse::<u64>().ok())
        .unwrap_or(315_532_800)
}

fn version_de_rustc() -> String {
    std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .filter(|salida| salida.status.success())
        .map_or_else(
            || "desconocido".to_owned(),
            |salida| String::from_utf8_lossy(&salida.stdout).trim().to_owned(),
        )
}

fn imprimir_json(documento: &Value) {
    match serde_json::to_string_pretty(documento) {
        Ok(texto) => println!("{texto}"),
        Err(error) => eprintln!("no se pudo escribir el JSON: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_opciones_se_leen_de_las_dos_formas() {
        let argumentos: Vec<String> = ["--destino", "macos-arm64", "--json"]
            .iter()
            .map(|texto| (*texto).to_owned())
            .collect();
        assert_eq!(
            opcion(&argumentos, "--destino").as_deref(),
            Some("macos-arm64")
        );
        assert!(bandera(&argumentos, "--json"));
        assert!(!bandera(&argumentos, "--salida"));
        let con_igual: Vec<String> = ["--destino=linux-x64"]
            .iter()
            .map(|t| (*t).to_owned())
            .collect();
        assert_eq!(
            opcion(&con_igual, "--destino").as_deref(),
            Some("linux-x64")
        );
    }

    /// El paquete lleva dos binarios: leer solo el primero empaquetaría la mitad y no lo diría.
    #[test]
    fn los_binarios_se_leen_todos() {
        let argumentos: Vec<String> = [
            "--binario",
            "/x/campus-mcp-rs",
            "--destino",
            "macos-arm64",
            "--binario=/x/campus-fuentes",
        ]
        .iter()
        .map(|texto| (*texto).to_owned())
        .collect();
        assert_eq!(
            opciones(&argumentos, "--binario"),
            [
                "/x/campus-mcp-rs".to_owned(),
                "/x/campus-fuentes".to_owned()
            ]
        );
        assert_eq!(opciones(&argumentos, "--firma"), Vec::<String>::new());
    }

    #[test]
    fn un_destino_desconocido_se_rechaza_con_la_lista() {
        let argumentos: Vec<String> = ["--destino", "macos-universal"]
            .iter()
            .map(|texto| (*texto).to_owned())
            .collect();
        match destino_pedido(&argumentos) {
            Err((64, mensaje)) => assert!(mensaje.contains("macos-arm64"), "{mensaje}"),
            otro => panic!("se esperaba un error de uso: {otro:?}"),
        }
    }

    #[test]
    fn la_ayuda_no_promete_nada_que_no_haga() {
        assert!(
            AYUDA.contains("hace red"),
            "la ayuda tiene que decir que no hace red"
        );
        for orden in ["destinos", "empaquetar", "verificar", "enchufe"] {
            assert!(AYUDA.contains(orden), "la ayuda no menciona {orden}");
        }
        // La lista de binarios, con los nombres reales y con lo que se queda fuera.
        for nombre in ["campus-mcp-rs", "campus-fuentes", "campus-usc-ui"] {
            assert!(AYUDA.contains(nombre), "la ayuda no menciona {nombre}");
        }
        assert!(
            AYUDA.contains("no viaja"),
            "la ayuda tiene que decir que la ventana no viaja"
        );
    }
}
