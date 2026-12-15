//! Los manifiestos de cliente de un artefacto y el paquete `.mcpb` que va a su lado.
//!
//! Un artefacto nativo no basta para que un cliente lo cargue: cada cliente lee su propio
//! documento. Aquí se generan los tres, con la forma que ya usan los paquetes de escritorio del
//! repositorio, y el `.mcpb` que Claude Desktop sabe abrir desde su interfaz:
//!
//! * `cliente/mcp.json`, esquema `agent-plugins` 1.0.0, con el mismo formato que
//!   `packaging/chatgpt/mcp.json` (#38), pero con el **binario de al lado** en vez de un intérprete:
//!   `command` es `${PLUGIN_ROOT}/bin/campus-usc-mcp` y no hay `python` en ninguna parte;
//! * `cliente/plugin.json`, esquema `agent-plugins` 1.0.0, del piloto: solo lectura, sin
//!   `onboardingSkill` ni `skills` (eso es de #38 y aquí no existe);
//! * `cliente/manifest.json`, el `manifest.json` del `.mcpb` en la versión 0.4 del esquema, con
//!   `server.type: "binary"` y `${__dirname}` en `mcp_config`: sin `env`, sin
//!   `platform_overrides`, sin `${HOME}` y sin rutas absolutas. Un paquete es un destino;
//! * `cliente/LEEME-cliente.md`, que dice qué es cada documento y qué no se ha probado.
//!
//! El `.mcpb` se escribe **al lado** del artefacto, no dentro: es otro fichero, con otras dos
//! entradas (`manifest.json` en la raíz y `server/bin/<ejecutable>`, los mismos bytes que el
//! componente `mcp-cli`). Sin icono: este repositorio no tiene ninguno y no se finge uno; un
//! `icon` que apunte a un fichero que no está es peor que no declararlo.
//!
//! Nada de esto instala un cliente ni escribe su configuración: son ficheros que viajan con el
//! artefacto para que otro trabajo (#38 el catálogo, #41 el `.mcpb` con su icono y su validador)
//! los use.

use serde_json::{Map, Value, json};

use crate::archivo::Entrada;
use crate::destinos::{Destino, NOMBRE_MCP};
use crate::manifiesto::{Datos, MODO_EJECUTABLE};
use crate::{plantillas, zip};

/// El documento con los servidores MCP que declara el paquete.
pub(crate) const MCP: &str = "cliente/mcp.json";
/// El documento que describe el plugin.
pub(crate) const PLUGIN: &str = "cliente/plugin.json";
/// El `manifest.json` del `.mcpb`, tal y como va dentro del artefacto.
pub(crate) const MANIFEST: &str = "cliente/manifest.json";
/// El LEEME de los documentos de cliente.
pub(crate) const LEEME: &str = "cliente/LEEME-cliente.md";

/// El nombre de la entrada del manifiesto dentro del `.mcpb`: en la raíz, sin carpeta.
pub(crate) const MANIFEST_EN_EL_PAQUETE: &str = "manifest.json";
/// El nombre del servidor en `mcpServers` y el del plugin: el mismo, como en #38.
pub(crate) const NOMBRE_CLIENTE: &str = "campus-usc";
/// La variable que el anfitrión sustituye por la raíz del plugin en `mcp.json`.
pub(crate) const VARIABLE_PLUGIN: &str = "${PLUGIN_ROOT}";
/// La variable que el anfitrión sustituye por la carpeta del paquete en el `.mcpb`.
pub(crate) const VARIABLE_PAQUETE: &str = "${__dirname}";
/// El esquema de `mcp.json`: el mismo que ya usa `packaging/chatgpt/mcp.json` (#38).
pub(crate) const ESQUEMA_MCP: &str = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json";
/// El esquema de `plugin.json`.
pub(crate) const ESQUEMA_PLUGIN: &str =
    "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
/// La revisión del manifiesto `.mcpb` que se escribe.
pub(crate) const MANIFEST_VERSION: &str = "0.4";
/// El esquema del manifiesto `.mcpb`, tal y como lo declara #41.
pub(crate) const ESQUEMA_MCPB: &str = "https://raw.githubusercontent.com/modelcontextprotocol/mcpb/main/schemas/mcpb-manifest-v0.4.schema.json";
/// La extensión del cliente donde viven las claves de interfaz.
pub(crate) const EXTENSION_OPENAI: &str = "com.openai";
/// La clave de `_meta`: la misma que usa el manifiesto de #41.
pub(crate) const CLAVE_META: &str = "com.pablocp05.campus-usc";
/// Cómo se llama la interfaz en el cliente.
pub(crate) const NOMBRE_INTERFAZ: &str = "Campus USC";
/// La categoría del catálogo.
pub(crate) const CATEGORIA: &str = "Education";
/// La única capacidad que declara el piloto: lee, no escribe.
pub(crate) const CAPACIDAD_LECTURA: &str = "Read";
/// El autor del paquete.
pub(crate) const AUTOR: &str = "PabloPC05";
/// El repositorio del proyecto.
pub(crate) const REPOSITORIO: &str = "https://github.com/PabloPC05/campus-usc";

/// El nombre del paquete `.mcpb` de un destino: `<base>.mcpb`, con el mismo nombre que el archivo.
#[must_use]
pub(crate) fn nombre_mcpb(destino: Destino, version: &str) -> String {
    format!("{}.mcpb", destino.base(version))
}

/// La entrada del ejecutable del MCP dentro del `.mcpb`: `server/bin/campus-usc-mcp[.exe]`.
#[must_use]
pub(crate) fn entrada_mcpb(destino: Destino) -> String {
    format!("server/{}", destino.ruta_componente(NOMBRE_MCP))
}

/// Lo que el cliente del anfitrión verá en `mcp_config.command`: `${__dirname}/<entrada>`.
#[must_use]
pub(crate) fn comando_en_el_paquete(entrada: &str) -> String {
    format!("{VARIABLE_PAQUETE}/{entrada}")
}

/// Lo que el cliente del anfitrión verá en `mcp.json`: `${PLUGIN_ROOT}/bin/<ejecutable>`.
#[must_use]
pub(crate) fn comando_del_plugin(archivo: &str) -> String {
    format!("{VARIABLE_PLUGIN}/{archivo}")
}

/// Los documentos de cliente ya escritos, y el `.mcpb` en memoria.
#[derive(Debug)]
pub(crate) struct Cliente {
    /// El texto de `cliente/mcp.json`.
    pub mcp: String,
    /// El texto de `cliente/plugin.json`.
    pub plugin: String,
    /// El texto de `cliente/manifest.json`, que es el mismo que va en el `.mcpb`.
    pub manifest: String,
    /// El texto de `cliente/LEEME-cliente.md`.
    pub leeme: String,
    /// Los bytes del `.mcpb`.
    pub mcpb: Vec<u8>,
}

impl Cliente {
    /// Los cuatro documentos, como entradas del archivo, en el orden en que se escriben.
    #[must_use]
    pub(crate) fn entradas(&self) -> Vec<Entrada<'_>> {
        vec![
            Entrada {
                nombre: MCP,
                modo: 0o644,
                contenido: self.mcp.as_bytes(),
            },
            Entrada {
                nombre: PLUGIN,
                modo: 0o644,
                contenido: self.plugin.as_bytes(),
            },
            Entrada {
                nombre: MANIFEST,
                modo: 0o644,
                contenido: self.manifest.as_bytes(),
            },
            Entrada {
                nombre: LEEME,
                modo: 0o644,
                contenido: self.leeme.as_bytes(),
            },
        ]
    }
}

/// Genera los tres documentos de cliente, su LEEME y el `.mcpb` con el binario del MCP dentro.
///
/// El binario que entra en el `.mcpb` son **los mismos bytes** que se han medido y hasheado para el
/// componente `mcp-cli`: no se vuelve a leer del disco.
///
/// # Errors
///
/// Si un documento no se puede serializar o si el `.mcpb` no se puede escribir (fecha fuera de
/// rango, nombre imposible). No hay nada más que pueda fallar aquí.
pub(crate) fn preparar(datos: &Datos, bytes_mcp: &[u8], epoch: u64) -> Result<Cliente, String> {
    let mcp = texto(&de_mcp(datos), "cliente/mcp.json")?;
    let plugin = texto(&de_plugin(datos), "cliente/plugin.json")?;
    let manifest = texto(&de_manifest(datos), "cliente/manifest.json")?;
    let leeme = plantillas::leeme_cliente(datos);
    let mcpb = paquete(&manifest, datos, bytes_mcp, epoch)?;
    Ok(Cliente {
        mcp,
        plugin,
        manifest,
        leeme,
        mcpb,
    })
}

/// Un documento en JSON legible, con las claves en el orden en que se insertan.
fn texto(documento: &Value, nombre: &str) -> Result<String, String> {
    serde_json::to_string_pretty(documento)
        .map_err(|error| format!("no se pudo escribir {nombre}: {error}"))
}

/// El `.mcpb`: un `.zip` sin comprimir con dos entradas y fecha fija.
fn paquete(manifest: &str, datos: &Datos, bytes_mcp: &[u8], epoch: u64) -> Result<Vec<u8>, String> {
    let entrada = entrada_mcpb(datos.destino);
    let entradas = [
        Entrada {
            nombre: MANIFEST_EN_EL_PAQUETE,
            modo: 0o644,
            contenido: manifest.as_bytes(),
        },
        Entrada {
            nombre: &entrada,
            modo: MODO_EJECUTABLE,
            contenido: bytes_mcp,
        },
    ];
    zip::escribir(&entradas, epoch)
        .map_err(|error| format!("no se pudo escribir el paquete .mcpb: {error}"))
}

/// `cliente/mcp.json`: un solo servidor, por stdio, apuntando al binario de al lado.
fn de_mcp(datos: &Datos) -> Value {
    let mut servidor = Map::new();
    servidor.insert("type".to_owned(), json!("stdio"));
    servidor.insert(
        "command".to_owned(),
        json!(comando_del_plugin(&datos.mcp.archivo)),
    );
    servidor.insert("args".to_owned(), Value::Array(Vec::new()));
    servidor.insert("cwd".to_owned(), json!(VARIABLE_PLUGIN));

    let mut servidores = Map::new();
    servidores.insert(NOMBRE_CLIENTE.to_owned(), Value::Object(servidor));

    let mut documento = Map::new();
    documento.insert("$schema".to_owned(), json!(ESQUEMA_MCP));
    documento.insert("mcpServers".to_owned(), Value::Object(servidores));
    Value::Object(documento)
}

/// `cliente/plugin.json`: el piloto, sin skills y sin `onboardingSkill` (eso es de #38).
fn de_plugin(datos: &Datos) -> Value {
    let mut interfaz = Map::new();
    interfaz.insert("displayName".to_owned(), json!(NOMBRE_INTERFAZ));
    interfaz.insert("shortDescription".to_owned(), json!(descripcion(datos)));
    interfaz.insert(
        "longDescription".to_owned(),
        json!(descripcion_larga(datos)),
    );
    interfaz.insert("category".to_owned(), json!(CATEGORIA));
    // Solo lectura: el piloto no escribe nada, así que no declara `Write` ni `Execute`.
    interfaz.insert("capabilities".to_owned(), json!([CAPACIDAD_LECTURA]));

    let mut openai = Map::new();
    openai.insert("interface".to_owned(), Value::Object(interfaz));

    let mut extensiones = Map::new();
    extensiones.insert(EXTENSION_OPENAI.to_owned(), Value::Object(openai));

    let mut documento = Map::new();
    documento.insert("$schema".to_owned(), json!(ESQUEMA_PLUGIN));
    documento.insert("name".to_owned(), json!(NOMBRE_CLIENTE));
    documento.insert("version".to_owned(), json!(datos.version));
    documento.insert("description".to_owned(), json!(descripcion(datos)));
    documento.insert("author".to_owned(), autor());
    documento.insert("homepage".to_owned(), json!(REPOSITORIO));
    documento.insert("repository".to_owned(), json!(REPOSITORIO));
    documento.insert("license".to_owned(), json!("MIT"));
    documento.insert("keywords".to_owned(), palabras_clave());
    documento.insert("extensions".to_owned(), Value::Object(extensiones));
    Value::Object(documento)
}

/// `cliente/manifest.json`: el manifiesto del `.mcpb`, con un binario y un destino.
fn de_manifest(datos: &Datos) -> Value {
    let entrada = entrada_mcpb(datos.destino);

    let mut configuracion = Map::new();
    configuracion.insert("command".to_owned(), json!(comando_en_el_paquete(&entrada)));
    configuracion.insert("args".to_owned(), Value::Array(Vec::new()));

    let mut servidor = Map::new();
    servidor.insert("type".to_owned(), json!("binary"));
    servidor.insert("entry_point".to_owned(), json!(entrada));
    servidor.insert("mcp_config".to_owned(), Value::Object(configuracion));

    let mut compatibilidad = Map::new();
    compatibilidad.insert(
        "platforms".to_owned(),
        Value::Array(vec![json!(datos.destino.plataforma)]),
    );

    let mut suyo = Map::new();
    suyo.insert("runtime".to_owned(), json!("native"));
    suyo.insert("binary_version".to_owned(), json!(datos.version));
    suyo.insert("target".to_owned(), json!(datos.destino.id));
    let mut meta = Map::new();
    meta.insert(CLAVE_META.to_owned(), Value::Object(suyo));

    let mut documento = Map::new();
    documento.insert("$schema".to_owned(), json!(ESQUEMA_MCPB));
    documento.insert("manifest_version".to_owned(), json!(MANIFEST_VERSION));
    documento.insert(
        "name".to_owned(),
        json!(format!("{NOMBRE_MCP}-{}", datos.destino.id)),
    );
    documento.insert(
        "display_name".to_owned(),
        json!(format!("{NOMBRE_INTERFAZ} ({})", datos.destino.etiqueta)),
    );
    documento.insert("version".to_owned(), json!(datos.version));
    documento.insert("description".to_owned(), json!(descripcion(datos)));
    documento.insert(
        "long_description".to_owned(),
        json!(descripcion_larga(datos)),
    );
    documento.insert("author".to_owned(), autor());
    documento.insert(
        "repository".to_owned(),
        json!({"type": "git", "url": format!("{REPOSITORIO}.git")}),
    );
    documento.insert("homepage".to_owned(), json!(REPOSITORIO));
    documento.insert("license".to_owned(), json!("MIT"));
    documento.insert("keywords".to_owned(), palabras_clave());
    documento.insert("server".to_owned(), Value::Object(servidor));
    documento.insert("compatibility".to_owned(), Value::Object(compatibilidad));
    documento.insert("_meta".to_owned(), Value::Object(meta));
    Value::Object(documento)
}

fn autor() -> Value {
    json!({"name": AUTOR, "url": REPOSITORIO})
}

fn palabras_clave() -> Value {
    json!(["usc", "moodle", "campus-virtual", "universidad"])
}

/// La frase corta del piloto, con el recuento que el binario anuncia.
///
/// Sin lista no se inventa un número: se dice que no hay ninguna herramienta anunciada.
fn descripcion(datos: &Datos) -> String {
    let dentro = match datos.herramientas.len() {
        0 => "sin ninguna herramienta anunciada".to_owned(),
        1 => format!(
            "una herramienta de solo lectura ({})",
            datos.herramientas[0]
        ),
        cuantas => format!("{cuantas} herramientas de solo lectura"),
    };
    format!(
        "Piloto Rust del Campus USC: {dentro} sobre un Campus sintético. Sin sesión, sin \
         credenciales y sin red."
    )
}

/// La descripción larga: lo que el paquete es, y lo que no.
fn descripcion_larga(datos: &Datos) -> String {
    let dentro = match datos.herramientas.len() {
        0 => "no anuncia ninguna herramienta".to_owned(),
        1 => format!(
            "anuncia una herramienta de solo lectura: {}",
            datos.herramientas[0]
        ),
        cuantas => format!(
            "anuncia {cuantas} herramientas de solo lectura: {}",
            datos.herramientas.join(", ")
        ),
    };
    format!(
        "Servidor MCP local del piloto Rust del Campus USC, compilado para {} y para ningún otro \
         sistema.\n\n\
         Habla MCP por stdio ({}) y no abre ningún puerto. Lleva el binario nativo del piloto, no \
         el servidor Python del proyecto: {dentro}.\n\n\
         Es un piloto de solo lectura sobre un Campus sintético: los datos son fixtures escritos a \
         mano dentro del binario y la cuenta es siempre la 4242. No hay sesión, ni credenciales, ni \
         red, ni escrituras: no entrega, no envía y no matricula nada.\n\n\
         Lo que este paquete no trae: no declara icono, no está firmado ni notarizado, no se ha \
         probado en un cliente real y no declara nada en la configuración de nadie.",
        datos.destino.sistema,
        crate::manifiesto::PROTOCOLO
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;
    use crate::hash::{hex, sha256};
    use crate::manifiesto::{Componente, ROL_MCP, ROL_UI};
    use crate::unzip;

    fn componente(destino: Destino, nombre: &'static str, rol: &'static str) -> Componente {
        Componente {
            nombre,
            archivo: destino.ruta_componente(nombre),
            rol,
            sha256: "ab".repeat(32),
            bytes: 10,
            arquitectura: "Mach-O arm64".to_owned(),
            modo: MODO_EJECUTABLE,
        }
    }

    fn datos(destino_id: &str) -> Datos {
        let destino = buscar(destino_id).expect("destino");
        Datos {
            destino,
            version: "0.1.0".to_owned(),
            epoch: 1_765_000_000,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned()],
            mcp: componente(destino, "campus-usc-mcp", ROL_MCP),
            ui: componente(destino, "campus-usc-ui", ROL_UI),
        }
    }

    fn cliente(destino: &str) -> Cliente {
        preparar(&datos(destino), b"binario falso", 1_765_000_000).expect("cliente")
    }

    fn json(texto: &str) -> Value {
        serde_json::from_str(texto).expect("JSON")
    }

    #[test]
    fn mcp_json_es_un_servidor_stdio_que_apunta_al_binario_de_al_lado() {
        let documento = json(&cliente("macos-arm64").mcp);
        let servidores = documento["mcpServers"].as_object().expect("mcpServers");
        assert_eq!(servidores.len(), 1, "un solo servidor: {documento}");
        let servidor = &servidores[NOMBRE_CLIENTE];
        assert_eq!(servidor["type"], "stdio");
        assert_eq!(servidor["command"], "${PLUGIN_ROOT}/bin/campus-usc-mcp");
        assert!(
            servidor["args"].as_array().is_some_and(Vec::is_empty),
            "{servidor}"
        );
        assert_eq!(servidor["cwd"], "${PLUGIN_ROOT}");
        assert_eq!(
            documento["$schema"],
            "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json"
        );
    }

    // Nada de intérprete: si alguien vuelve a meter Python, la comprobación de `python` en el
    // verificador y esta prueba lo dicen.
    #[test]
    fn mcp_json_no_nombra_ningun_interprete() {
        for destino in ["macos-arm64", "windows-x64"] {
            let texto = cliente(destino).mcp;
            assert!(!texto.to_lowercase().contains("python"), "{texto}");
            assert!(!texto.contains("runtime/"), "{texto}");
            assert!(
                !texto.contains("/Users/") && !texto.contains("C:\\"),
                "sin rutas absolutas: {texto}"
            );
        }
    }

    #[test]
    fn en_windows_el_comando_lleva_el_exe() {
        let documento = json(&cliente("windows-x64").mcp);
        assert_eq!(
            documento["mcpServers"][NOMBRE_CLIENTE]["command"],
            "${PLUGIN_ROOT}/bin/campus-usc-mcp.exe"
        );
    }

    #[test]
    fn plugin_json_es_el_piloto_y_solo_lee() {
        let documento = json(&cliente("macos-arm64").plugin);
        assert_eq!(documento["name"], "campus-usc");
        assert_eq!(documento["version"], "0.1.0");
        assert_eq!(documento["license"], "MIT");
        assert_eq!(documento["repository"], REPOSITORIO);
        let interfaz = &documento["extensions"][EXTENSION_OPENAI]["interface"];
        assert_eq!(interfaz["displayName"], "Campus USC");
        assert_eq!(interfaz["category"], "Education");
        assert_eq!(interfaz["capabilities"], json!(["Read"]));
        // Sin lo que es de #38: aquí no hay skills ni onboarding.
        assert!(
            documento["extensions"][EXTENSION_OPENAI]
                .get("onboardingSkill")
                .is_none()
        );
        assert!(!cliente("macos-arm64").plugin.contains("skills"));
        let descripcion = documento["description"].as_str().expect("descripción");
        assert!(descripcion.contains("Piloto"), "{descripcion}");
        assert!(descripcion.contains("sintético"), "{descripcion}");
        assert!(!descripcion.to_lowercase().contains("mfa"), "{descripcion}");
        assert!(!descripcion.contains("entregas"), "{descripcion}");
    }

    #[test]
    fn el_manifiesto_del_paquete_es_el_de_la_version_cero_cuatro() {
        let documento = json(&cliente("macos-arm64").manifest);
        assert_eq!(documento["manifest_version"], "0.4");
        assert_eq!(documento["$schema"], ESQUEMA_MCPB);
        assert_eq!(documento["name"], "campus-usc-mcp-macos-arm64");
        assert_eq!(
            documento["display_name"],
            "Campus USC (macOS, Apple Silicon (arm64))"
        );
        assert_eq!(documento["version"], "0.1.0");
        assert_eq!(documento["server"]["type"], "binary");
        assert_eq!(
            documento["server"]["entry_point"],
            "server/bin/campus-usc-mcp"
        );
        assert_eq!(
            documento["server"]["mcp_config"]["command"],
            "${__dirname}/server/bin/campus-usc-mcp"
        );
        assert!(
            documento["server"]["mcp_config"]["args"]
                .as_array()
                .is_some_and(Vec::is_empty),
            "{documento}"
        );
        assert_eq!(documento["compatibility"]["platforms"], json!(["darwin"]));
        assert_eq!(
            documento["_meta"][CLAVE_META]["runtime"], "native",
            "el runtime se declara y es el nativo"
        );
        assert_eq!(documento["_meta"][CLAVE_META]["target"], "macos-arm64");
        // Un paquete es un destino: ni `env`, ni `platform_overrides`, ni `${HOME}`.
        assert!(documento["server"].get("env").is_none());
        assert!(
            documento["server"]["mcp_config"]
                .get("platform_overrides")
                .is_none()
        );
        let texto = cliente("macos-arm64").manifest;
        assert!(!texto.contains("${HOME}"), "{texto}");
        // Ni icono: no hay ninguno en el repositorio y no se finge.
        assert!(documento.get("icon").is_none(), "{documento}");
    }

    #[test]
    fn el_paquete_lleva_dos_entradas_y_el_manifiesto_en_la_raiz() {
        let cliente = cliente("macos-arm64");
        let entradas = unzip::leer(&cliente.mcpb).expect("se lee");
        assert_eq!(entradas.len(), 2, "dos entradas y ninguna más");
        assert_eq!(entradas[0].nombre, "manifest.json");
        assert_eq!(entradas[0].modo, 0o644);
        assert_eq!(entradas[0].contenido, cliente.manifest.as_bytes());
        assert_eq!(entradas[1].nombre, "server/bin/campus-usc-mcp");
        assert_eq!(entradas[1].modo, 0o755);
        assert!(entradas[1].ejecutable());
        assert_eq!(entradas[1].contenido, b"binario falso");
        assert_eq!(
            hex(&sha256(&entradas[1].contenido)),
            hex(&sha256(b"binario falso")),
            "los bytes del paquete son los del componente"
        );
    }

    #[test]
    fn el_nombre_del_paquete_y_de_su_entrada_siguen_al_destino() {
        assert_eq!(
            nombre_mcpb(buscar("windows-x64").expect("destino"), "0.1.0"),
            "campus-usc-mcp-0.1.0-windows-x64.mcpb"
        );
        assert_eq!(
            entrada_mcpb(buscar("windows-x64").expect("destino")),
            "server/bin/campus-usc-mcp.exe"
        );
    }

    #[test]
    fn dos_preparaciones_iguales_dan_los_mismos_bytes() {
        let uno = cliente("linux-arm64");
        let otro = cliente("linux-arm64");
        assert_eq!(uno.mcp, otro.mcp);
        assert_eq!(uno.plugin, otro.plugin);
        assert_eq!(uno.manifest, otro.manifest);
        assert_eq!(uno.leeme, otro.leeme);
        assert_eq!(uno.mcpb, otro.mcpb, "el paquete también es determinista");
    }

    #[test]
    fn los_documentos_son_las_cuatro_entradas_del_artefacto() {
        let cliente = cliente("macos-arm64");
        let entradas = cliente.entradas();
        let nombres: Vec<&str> = entradas.iter().map(|entrada| entrada.nombre).collect();
        assert_eq!(nombres, [MCP, PLUGIN, MANIFEST, LEEME]);
        for nombre in [MCP, PLUGIN, MANIFEST, LEEME] {
            assert!(nombre.starts_with("cliente/"), "{nombre}");
        }
    }
}
