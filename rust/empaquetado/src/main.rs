//! `campus-dist`: empaquetado reproducible de los binarios del Campus USC y verificación del
//! contrato que ya cumplen las pruebas del piloto.
//!
//! Órdenes:
//!
//! ```text
//! campus-dist destinos [--json]
//! campus-dist empaquetar --mcp RUTA --ui RUTA --destino ID [--salida DIR] [--version V] [--epoch S]
//!                        [--firma ESTADO] [--notarizacion ESTADO] [--rustc TEXTO] [--json]
//! campus-dist verificar [--directorio DIR] [--fixtures RUTA] [--inventario RUTA]
//!                       [--limite SEGUNDOS] [--json]
//! campus-dist enchufe --destino ID [--version V]
//! ```
//!
//! No publica nada, no firma nada y no toca la configuración de nadie: escribe archivos donde se le
//! dice y habla con el binario por stdio. Ver `rust/docs/DISTRIBUTION.md`.

#![forbid(unsafe_code)]

mod archivo;
mod binario;
mod cliente;
mod crc32;
mod destinos;
mod empaquetar;
mod fechas;
mod hash;
mod inventario;
mod manifiesto;
mod plantillas;
mod proceso;
mod stdio;
mod tar;
mod unzip;
mod verificar;
mod zip;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

use crate::destinos::{DESTINOS, Destino};

const AYUDA: &str = "\
campus-dist — empaquetado reproducible y verificación de los binarios del Campus USC

Uso:
  campus-dist destinos [--json]                 los seis destinos, su triple y su runner
  campus-dist empaquetar --mcp RUTA --ui RUTA --destino ID [opciones]
                                                escribe el archivo, su sha256, el paquete .mcpb y
                                                su manifiesto
      --mcp RUTA            el binario del MCP y su CLI (rol mcp-cli)
      --binario RUTA        alias de --mcp, por compatibilidad con la primera versión
      --ui RUTA             el binario de la ventana (rol ui); obligatorio: el artefacto lleva los dos
      --salida DIR          dónde dejarlos (por defecto ./dist)
      --version V           versión; si falta, se le pregunta al binario del MCP
      --epoch SEGUNDOS      fecha de las cabeceras (por defecto SOURCE_DATE_EPOCH, o 1980-01-01)
      --firma ESTADO        sin_firmar | ad_hoc | desarrollador_id | notarizado
      --notarizacion EST    no | si
      --rustc TEXTO         la versión de rustc que compiló los binarios
  campus-dist verificar [--directorio DIR] [--fixtures RUTA] [--inventario RUTA] [--limite SEGUNDOS]
                        [--json]                comprueba un artefacto desplegado: manifiesto,
                                                componentes, documentos de cliente, el paquete
                                                .mcpb, herramientas y contrato stdio
      --inventario RUTA     el inventario del oráculo; por defecto se busca en
                            fixtures/golden/ junto a quien llama y junto al
                            ejecutable (igual que los dorados de --fixtures)
  campus-dist enchufe --destino ID [--version V]
                                                qué documentos de cliente se generan, dónde van y
                                                qué sigue siendo de #38 y de #41

El artefacto lleva dentro los documentos de cliente (cliente/mcp.json, cliente/plugin.json,
cliente/manifest.json y su LEEME) y, al lado, el paquete .mcpb con el binario del MCP dentro.

Nada de esto hace red, firma, publica, instala un cliente ni escribe configuración de ninguno.";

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
    // `--binario` sigue valiendo por `--mcp`: es el nombre que tenía la única entrada de la primera
    // versión y hay flujos que lo usan. El artefacto lleva los dos binarios igualmente.
    let mcp = opcion(argumentos, "--mcp")
        .or_else(|| opcion(argumentos, "--binario"))
        .map(PathBuf::from)
        .ok_or_else(|| {
            (
                64,
                "falta --mcp RUTA: el binario del MCP y su CLI que se empaqueta (--binario es su \
                 alias)"
                    .to_owned(),
            )
        })?;
    let ui = opcion(argumentos, "--ui")
        .map(PathBuf::from)
        .ok_or_else(|| {
            (
            64,
            "falta --ui RUTA: el binario de la ventana de acceso y configuración. El artefacto \
             lleva los dos componentes (--mcp y --ui) y no se empaqueta con uno solo"
                .to_owned(),
        )
        })?;
    let salida =
        opcion(argumentos, "--salida").map_or_else(|| PathBuf::from("dist"), PathBuf::from);
    let epoch = match opcion(argumentos, "--epoch") {
        Some(texto) => texto
            .parse::<u64>()
            .map_err(|error| (64, format!("--epoch no es un número de segundos: {error}")))?,
        None => epoch_por_defecto(),
    };
    let peticion = empaquetar::Peticion {
        mcp,
        ui,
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
    // Los dorados y el inventario se buscan al lado de quien llama y al lado del ejecutable; si no
    // están en ninguno de esos sitios, se dice en cuáles se buscó en vez de fallar al leerlos.
    let fixtures = match opcion(argumentos, "--fixtures") {
        Some(texto) => PathBuf::from(texto),
        None => verificar::fixtures_por_defecto().map_err(|error| (1, error))?,
    };
    let inventario = match opcion(argumentos, "--inventario") {
        Some(texto) => PathBuf::from(texto),
        None => verificar::inventario_por_defecto().map_err(|error| (1, error))?,
    };
    let limite = match opcion(argumentos, "--limite") {
        Some(texto) => texto
            .parse::<u64>()
            .map_err(|error| (64, format!("--limite no es un número de segundos: {error}")))?,
        None => 20,
    };
    let opciones = verificar::Opciones {
        directorio,
        fixtures,
        inventario,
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
    // La versión solo cambia los nombres: sin ella se imprime la forma con su hueco escrito, que es
    // más honesto que inventarse un número.
    let version = opcion(argumentos, "--version").unwrap_or_else(|| "<versión>".to_owned());
    let archivo = destino.archivo(&version);
    let mcpb = cliente::nombre_mcpb(destino, &version);
    let entrada_del_paquete = cliente::entrada_mcpb(destino);
    let comando_en_el_plugin =
        cliente::comando_del_plugin(&destino.ruta_componente(destinos::NOMBRE_MCP));
    let comando_en_el_paquete = cliente::comando_en_el_paquete(&entrada_del_paquete);
    let documento = json!({
        "destino": destino.id,
        "triple": destino.triple,
        "plataforma": destino.plataforma,
        "maquina": destino.maquina,
        "etiqueta": destino.etiqueta,
        "binario": destino.ejecutable(),
        "artefacto": archivo,
        "dentro_del_artefacto": {
            "cliente/mcp.json": format!(
                "un servidor «{}» por stdio: «{comando_en_el_plugin}» con «{}» de cwd, sin intérprete",
                cliente::NOMBRE_CLIENTE,
                cliente::VARIABLE_PLUGIN
            ),
            "cliente/plugin.json": format!(
                "la ficha del plugin: name «{}», la versión del artefacto y capacidades solo «Read»",
                cliente::NOMBRE_CLIENTE
            ),
            "cliente/manifest.json": format!(
                "el manifiesto del .mcpb: revisión {}, server.type binary, entry_point «{entrada_del_paquete}» y mcp_config.command «{comando_en_el_paquete}»",
                cliente::MANIFEST_VERSION
            ),
            "cliente/LEEME-cliente.md": "qué es cada documento, qué no trae el paquete y qué no se ha probado",
        },
        "al_lado_del_artefacto": {
            "mcpb": mcpb,
            "suma": format!("{mcpb}.sha256"),
            "entradas": [cliente::MANIFEST_EN_EL_PAQUETE, entrada_del_paquete],
            "que_es": "un ZIP sin comprimir con el manifiesto en la raíz y el binario del MCP dentro, con los mismos bytes que el componente",
        },
        "sigue_siendo_de_38": [
            "el catálogo personal (marketplace.json): ChatGPT Desktop no instala una carpeta suelta, un ZIP ni un .mcpb",
            "las skills y el onboarding del paquete de ChatGPT",
            "publicar el paquete de cliente",
        ],
        "sigue_siendo_de_41": [
            "empaquetar el .mcpb con su icono: aquí no hay icono y el manifiesto no declara ninguno",
            "pasar el .mcpb por el validador oficial de mcpb: validador_oficial queda en no_ejecutado",
        ],
        "no_instala_ningun_cliente": true,
        "no_escribe_configuracion": true,
        "no_comprobado": [
            "que un cliente real instale y cargue el paquete",
            "la firma y la notarización: el artefacto y el .mcpb van sin firmar",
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
        assert!(
            AYUDA.contains("--inventario"),
            "la ayuda tiene que decir contra qué inventario se comprueba"
        );
    }

    #[test]
    fn la_ayuda_declara_los_dos_componentes_y_el_alias() {
        assert!(AYUDA.contains("--mcp RUTA"), "la ayuda no menciona --mcp");
        assert!(AYUDA.contains("--ui RUTA"), "la ayuda no menciona --ui");
        assert!(
            AYUDA.contains("alias de --mcp"),
            "la ayuda tiene que decir que --binario es un alias"
        );
        assert!(AYUDA.contains("mcp-cli"));
        assert!(AYUDA.contains("rol ui"));
    }

    #[test]
    fn sin_ui_es_un_error_de_uso() {
        let argumentos: Vec<String> = [
            "--mcp",
            "/no/existe/campus-usc-mcp",
            "--destino",
            "macos-arm64",
        ]
        .iter()
        .map(|texto| (*texto).to_owned())
        .collect();
        match orden_empaquetar(&argumentos) {
            Err((64, mensaje)) => assert!(mensaje.contains("--ui"), "{mensaje}"),
            otro => panic!("se esperaba un error de uso: {otro:?}"),
        }
    }

    #[test]
    fn sin_mcp_se_dice_que_es_lo_que_falta() {
        let argumentos: Vec<String> = [
            "--ui",
            "/no/existe/campus-usc-ui",
            "--destino",
            "macos-arm64",
        ]
        .iter()
        .map(|texto| (*texto).to_owned())
        .collect();
        match orden_empaquetar(&argumentos) {
            Err((64, mensaje)) => {
                assert!(mensaje.contains("--mcp"), "{mensaje}");
                assert!(mensaje.contains("--binario"), "y su alias: {mensaje}");
            }
            otro => panic!("se esperaba un error de uso: {otro:?}"),
        }
    }
}
