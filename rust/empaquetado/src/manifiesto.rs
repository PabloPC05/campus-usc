//! El manifiesto de un artefacto: qué es, de dónde sale y qué lleva dentro.
//!
//! Va en JSON, se escribe con `serde_json` y se lee sin `derive` (no se trae `serde` a este crate):
//! el verificador navega el documento como `Value`, que es lo que necesita para decir *qué* campo
//! no cuadra en vez de «falta un campo».
//!
//! Hay dos manifiestos y no es un descuido:
//!
//! * **dentro** del archivo, `artefacto.json`, con el hash de los componentes y sin el hash del
//!   archivo (un archivo no puede contener su propio sha256);
//! * **al lado** del archivo, `<mismo nombre>.json`, con lo de dentro más `sha256_archivo`, que es
//!   lo que se compara con la descarga y lo que se publica en un `SHA256SUMS`.
//!
//! # Esquema 2: dos componentes
//!
//! El artefacto lleva dos ejecutables y el manifiesto los lista en `componentes`, cada uno con su
//! nombre, su ruta, su rol, su sha256, sus bytes, su arquitectura y su modo. Orden de las claves,
//! tal y como salen escritas:
//!
//! `esquema`, `version`, `destino`, `triple`, `sistema`, `plataforma`, `maquina`, `formato`,
//! `archivo`, `sha256`, `contenido`, `bytes`, `epoch`, `rustc`, `firma`, `notarizacion`,
//! `protocolo`, `herramientas`, `alcance`, `cliente_documentado`, `componentes`, `cliente`.
//!
//! `sha256`, `contenido` y `bytes` son de nivel de artefacto y describen el **componente
//! principal** —el MCP—, no el archivo ni la suma de los dos: los verificadores anteriores al
//! esquema 2 leen esos tres nombres y tienen que seguir encontrando lo mismo.
//!
//! # Los documentos de cliente
//!
//! `cliente` describe lo que un cliente necesita para cargar el binario: las rutas de los tres
//! documentos que viajan en `cliente/`, el nombre del paquete `.mcpb` que va **al lado** del
//! archivo, y lo que no se cumple, dicho con el mismo tamaño que lo que sí: el catálogo que ChatGPT
//! exige lo pone #38 (`catalogo`), aquí no se instala ningún cliente (`instala_cliente`), nada se ha
//! probado en uno real (`probado_en_cliente_real`), el paquete no va firmado (`firmado`) y el
//! validador oficial de `mcpb` no se ha ejecutado (`validador_oficial`).
//!
//! El de al lado añade `sha256_archivo` y `sha256_mcpb`: un archivo no puede contener su propio
//! hash, y el del `.mcpb` es de un fichero que no está dentro de este.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::cliente;
use crate::destinos::Destino;
use crate::hash::hex;

/// La revisión del formato de este manifiesto. Sube cuando cambia un campo con significado.
pub(crate) const ESQUEMA: u32 = 2;

/// La revisión del protocolo MCP con la que se negocia en la verificación.
///
/// Es la misma que usan las pruebas del piloto (`crates/campus-cli/tests/stdio.rs`): si el servidor
/// deja de aceptarla, no es que el artefacto esté mal empaquetado, es que cambió el protocolo.
pub(crate) const PROTOCOLO: &str = "2025-06-18";

/// El rol del componente que habla MCP por stdio y trae la CLI de diagnóstico.
pub(crate) const ROL_MCP: &str = "mcp-cli";

/// El rol del componente que abre la ventana de acceso y configuración.
pub(crate) const ROL_UI: &str = "ui";

/// Los permisos con los que viaja un ejecutable en el artefacto.
pub(crate) const MODO_EJECUTABLE: u32 = 0o755;

/// Lo que hace falta para que ChatGPT Desktop instale esto: un catálogo personal (`marketplace.json`,
/// trabajo #38). Se dice en el manifiesto porque un paquete sin catálogo no se instala ahí.
pub(crate) const CATALOGO: &str = "requerido_para_chatgpt";

/// El estado real del validador oficial de `mcpb`: no se ha ejecutado. Se dice, no se supone.
pub(crate) const VALIDADOR_NO_EJECUTADO: &str = "no_ejecutado";

/// Un fichero ejecutable del artefacto y lo que se sabe de él.
#[derive(Clone, Debug)]
pub(crate) struct Componente {
    /// El nombre del componente, sin `.exe` y sin carpeta.
    pub nombre: &'static str,
    /// Su ruta relativa a la raíz del artefacto: `bin/campus-usc-mcp`.
    pub archivo: String,
    /// Para qué sirve: `mcp-cli` o `ui`.
    pub rol: &'static str,
    /// El sha256 de sus bytes, en hexadecimal minúscula.
    pub sha256: String,
    /// Su tamaño.
    pub bytes: u64,
    /// Contenedor y arquitectura leídos del propio fichero: `Mach-O arm64`, `ELF x86_64`…
    pub arquitectura: String,
    /// Los permisos POSIX con los que se escribe dentro del archivo.
    pub modo: u32,
}

impl Componente {
    /// La entrada de `componentes`, con las claves en el orden del esquema.
    ///
    /// `modo` va como texto octal (`"0755"`) y no como número: un 493 en JSON no dice nada a quien
    /// lo lea, y los permisos se leen y se escriben en octal en todas partes.
    #[must_use]
    pub(crate) fn json(&self) -> Value {
        let mut documento = Map::new();
        documento.insert("nombre".to_owned(), json!(self.nombre));
        documento.insert("archivo".to_owned(), json!(self.archivo));
        documento.insert("rol".to_owned(), json!(self.rol));
        documento.insert("sha256".to_owned(), json!(self.sha256));
        documento.insert("bytes".to_owned(), json!(self.bytes));
        documento.insert("arquitectura".to_owned(), json!(self.arquitectura));
        documento.insert("modo".to_owned(), json!(format!("{:04o}", self.modo)));
        Value::Object(documento)
    }
}

/// Lo que se sabe del artefacto antes de empaquetarlo.
#[derive(Debug)]
pub(crate) struct Datos {
    /// El destino al que va.
    pub destino: Destino,
    /// La versión que anuncia el binario del MCP, que es la del artefacto.
    pub version: String,
    /// La fecha con la que se escriben las cabeceras del archivo (segundos desde la época).
    pub epoch: u64,
    /// `rustc --version`, tal cual.
    pub rustc: String,
    /// Estado real de firma: `sin_firmar`, `ad_hoc`, `desarrollador_id` o `notarizado`.
    pub firma: String,
    /// Si hay notarización. Va aparte de la firma porque son dos pasos distintos.
    pub notarizacion: String,
    /// Las herramientas que anuncia el servidor, en su orden.
    pub herramientas: Vec<String>,
    /// El componente principal: el MCP y su CLI.
    pub mcp: Componente,
    /// El componente de la ventana.
    pub ui: Componente,
}

/// La frase que repetirá todo lo que se publique: qué alcance tiene este binario.
///
/// Se compone de la lista anunciada —recuento y nombres— y no de una constante con el número escrito
/// a mano: si el binario anuncia otra cosa, la frase lo dice. Sin lista no inventa un recuento.
#[must_use]
pub(crate) fn alcance(herramientas: &[String]) -> String {
    let dentro = match herramientas.len() {
        0 => "un Campus sintético, sin ninguna herramienta anunciada".to_owned(),
        1 => format!(
            "una herramienta de solo lectura sobre un Campus sintético ({})",
            herramientas[0]
        ),
        cuantas => format!(
            "{cuantas} herramientas de solo lectura sobre un Campus sintético ({})",
            herramientas.join(", ")
        ),
    };
    format!(
        "Piloto Rust del Campus USC: {dentro}. Sin sesión, sin credenciales, sin red y sin \
         escrituras."
    )
}

impl Datos {
    /// Los componentes en el orden en que se escriben: el principal primero.
    #[must_use]
    fn componentes(&self) -> [&Componente; 2] {
        [&self.mcp, &self.ui]
    }

    /// El documento que va dentro del archivo.
    #[must_use]
    pub(crate) fn dentro(&self) -> Value {
        let mut documento = Map::new();
        documento.insert("esquema".to_owned(), json!(ESQUEMA));
        documento.insert("version".to_owned(), json!(self.version));
        documento.insert("destino".to_owned(), json!(self.destino.id));
        documento.insert("triple".to_owned(), json!(self.destino.triple));
        documento.insert("sistema".to_owned(), json!(self.destino.sistema));
        documento.insert("plataforma".to_owned(), json!(self.destino.plataforma));
        documento.insert("maquina".to_owned(), json!(self.destino.maquina));
        documento.insert(
            "formato".to_owned(),
            json!(self.destino.formato.extension()),
        );
        documento.insert(
            "archivo".to_owned(),
            json!(self.destino.archivo(&self.version)),
        );
        // Los tres nombres de siempre, que describen el componente principal.
        documento.insert("sha256".to_owned(), json!(self.mcp.sha256));
        documento.insert("contenido".to_owned(), json!(self.mcp.archivo));
        documento.insert("bytes".to_owned(), json!(self.mcp.bytes));
        documento.insert("epoch".to_owned(), json!(self.epoch));
        documento.insert("rustc".to_owned(), json!(self.rustc));
        documento.insert("firma".to_owned(), json!(self.firma));
        documento.insert("notarizacion".to_owned(), json!(self.notarizacion));
        documento.insert("protocolo".to_owned(), json!(PROTOCOLO));
        documento.insert("herramientas".to_owned(), json!(self.herramientas));
        documento.insert("alcance".to_owned(), json!(alcance(&self.herramientas)));
        documento.insert(
            "cliente_documentado".to_owned(),
            json!(self.destino.cliente_documentado),
        );
        documento.insert(
            "componentes".to_owned(),
            Value::Array(
                self.componentes()
                    .iter()
                    .map(|componente| componente.json())
                    .collect(),
            ),
        );
        documento.insert("cliente".to_owned(), self.bloque_cliente());
        Value::Object(documento)
    }

    /// Lo que un cliente necesita saber, y lo que este artefacto no hace con él.
    ///
    /// Las rutas son las de dentro del artefacto, relativas a su raíz, como las de `componentes`.
    /// El `.mcpb` es el único nombre que apunta fuera: viaja al lado del archivo, no dentro.
    fn bloque_cliente(&self) -> Value {
        let mut documento = Map::new();
        documento.insert("mcp".to_owned(), json!(cliente::MCP));
        documento.insert("plugin".to_owned(), json!(cliente::PLUGIN));
        documento.insert("manifest".to_owned(), json!(cliente::MANIFEST));
        documento.insert("leeme".to_owned(), json!(cliente::LEEME));
        documento.insert(
            "mcpb".to_owned(),
            json!(cliente::nombre_mcpb(self.destino, &self.version)),
        );
        documento.insert("catalogo".to_owned(), json!(CATALOGO));
        documento.insert("instala_cliente".to_owned(), json!(false));
        documento.insert("probado_en_cliente_real".to_owned(), json!(false));
        documento.insert("firmado".to_owned(), json!(false));
        documento.insert(
            "validador_oficial".to_owned(),
            json!(VALIDADOR_NO_EJECUTADO),
        );
        Value::Object(documento)
    }

    /// El documento que va al lado del archivo: el de dentro más los dos hashes de fuera.
    ///
    /// `sha256_archivo` es el del `.tar` o `.zip`; `sha256_mcpb`, el del paquete `.mcpb` que se
    /// escribe a su lado. Ninguno de los dos puede ir dentro: el archivo no contiene su propio
    /// hash y el `.mcpb` no está en la carpeta del artefacto.
    #[must_use]
    pub(crate) fn fuera(&self, sha256_archivo: &str, sha256_mcpb: &str) -> Value {
        let mut documento = match self.dentro() {
            Value::Object(mapa) => mapa,
            otro => unreachable!("el manifiesto siempre es un objeto: {otro}"),
        };
        documento.insert("sha256_archivo".to_owned(), json!(sha256_archivo));
        documento.insert("sha256_mcpb".to_owned(), json!(sha256_mcpb));
        Value::Object(documento)
    }

    /// El `SHA256SUMS` del artefacto: una línea por componente, con su ruta relativa.
    ///
    /// Es el formato de `shasum -a 256 -c SHA256SUMS` y de `sha256sum -c SHA256SUMS` ejecutados
    /// **desde la raíz del artefacto**: dos espacios entre el hash y la ruta, y la ruta con `/`.
    #[must_use]
    pub(crate) fn sumas(&self) -> String {
        let mut texto = String::new();
        for componente in self.componentes() {
            texto.push_str(&suma(&componente.archivo, &componente.sha256));
        }
        texto
    }
}

/// Lee un manifiesto de disco.
///
/// # Errors
///
/// Si el fichero no se puede leer o no es JSON.
pub(crate) fn leer(ruta: &Path) -> Result<Value, String> {
    let texto = std::fs::read_to_string(ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
    serde_json::from_str(&texto)
        .map_err(|error| format!("{} no es JSON válido: {error}", ruta.display()))
}

/// El texto de una línea de `SHA256SUMS` al estilo de `shasum`: `<hex>  <nombre>`.
#[must_use]
pub(crate) fn suma(nombre: &str, sha256: &str) -> String {
    format!("{sha256}  {nombre}\n")
}

/// El sha256 de un fichero, o el error ya redactado para stderr.
pub(crate) fn hash_de(ruta: &Path) -> Result<String, String> {
    crate::hash::sha256_archivo(ruta)
        .map(|digest| hex(&digest))
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::{NOMBRE_MCP, NOMBRE_UI, buscar};

    fn componente(nombre: &'static str, rol: &'static str, sha256: &str, bytes: u64) -> Componente {
        let destino = buscar("macos-arm64").expect("destino");
        Componente {
            nombre,
            archivo: destino.ruta_componente(nombre),
            rol,
            sha256: sha256.to_owned(),
            bytes,
            arquitectura: "Mach-O arm64".to_owned(),
            modo: MODO_EJECUTABLE,
        }
    }

    fn datos() -> Datos {
        Datos {
            destino: buscar("macos-arm64").expect("destino"),
            version: "0.1.0".to_owned(),
            epoch: 315_532_800,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned()],
            mcp: componente(NOMBRE_MCP, ROL_MCP, &"00".repeat(32), 1234),
            ui: componente(NOMBRE_UI, ROL_UI, &"11".repeat(32), 4321),
        }
    }

    #[test]
    fn el_alcance_se_compone_de_la_lista_anunciada() {
        // Sin lista no hay recuento que decir: la frase no inventa un número.
        assert!(alcance(&[]).contains("sin ninguna herramienta anunciada"));
        let una = vec!["list_courses".to_owned()];
        let texto = alcance(&una);
        assert!(texto.contains("una herramienta de solo lectura"), "{texto}");
        assert!(texto.contains("list_courses"), "{texto}");
        let dos = vec!["list_courses".to_owned(), "get_my_grades".to_owned()];
        let texto = alcance(&dos);
        assert!(texto.contains("2 herramientas"), "{texto}");
        assert!(texto.contains("get_my_grades"), "{texto}");
        assert!(!texto.contains("cuatro"), "{texto}");
    }

    #[test]
    fn dentro_no_lleva_el_hash_del_archivo_y_fuera_si() {
        let dentro = datos().dentro();
        assert!(dentro.get("sha256_archivo").is_none());
        assert!(dentro.get("sha256_mcpb").is_none());
        let fuera = datos().fuera("22".repeat(32).as_str(), "33".repeat(32).as_str());
        assert!(fuera.get("sha256_archivo").is_some());
        assert_eq!(fuera["sha256_mcpb"], "33".repeat(32).as_str());
        assert_eq!(fuera["sha256"], dentro["sha256"]);
    }

    // El bloque `cliente` dice dónde están los documentos de dentro y el paquete de fuera, y las
    // tres cosas que no se cumplen: no hay catálogo, no se instala ningún cliente y no se ha probado.
    #[test]
    fn el_bloque_de_cliente_dice_lo_que_hay_y_lo_que_no() {
        let cliente = &datos().dentro()["cliente"];
        assert_eq!(cliente["mcp"], "cliente/mcp.json");
        assert_eq!(cliente["plugin"], "cliente/plugin.json");
        assert_eq!(cliente["manifest"], "cliente/manifest.json");
        assert_eq!(cliente["leeme"], "cliente/LEEME-cliente.md");
        assert_eq!(cliente["mcpb"], "campus-usc-mcp-0.1.0-macos-arm64.mcpb");
        assert_eq!(cliente["catalogo"], "requerido_para_chatgpt");
        assert_eq!(cliente["instala_cliente"], false);
        assert_eq!(cliente["probado_en_cliente_real"], false);
        assert_eq!(cliente["firmado"], false);
        assert_eq!(cliente["validador_oficial"], "no_ejecutado");
        let claves: Vec<&str> = cliente
            .as_object()
            .expect("objeto")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            claves,
            [
                "mcp",
                "plugin",
                "manifest",
                "leeme",
                "mcpb",
                "catalogo",
                "instala_cliente",
                "probado_en_cliente_real",
                "firmado",
                "validador_oficial"
            ]
        );
    }

    #[test]
    fn el_manifiesto_dice_lo_que_hay_y_lo_que_no() {
        let documento = datos().dentro();
        assert_eq!(documento["esquema"], ESQUEMA);
        assert_eq!(documento["esquema"], 2);
        assert_eq!(documento["protocolo"], PROTOCOLO);
        assert_eq!(documento["destino"], "macos-arm64");
        assert_eq!(documento["firma"], "sin_firmar");
        let alcance = documento["alcance"].as_str().expect("alcance");
        assert!(alcance.contains("sin red"), "{alcance}");
        assert!(alcance.contains("sintético"), "{alcance}");
    }

    #[test]
    fn los_dos_componentes_estan_con_su_rol_y_su_ruta() {
        let documento = datos().dentro();
        let componentes = documento["componentes"].as_array().expect("componentes");
        assert_eq!(componentes.len(), 2);
        assert_eq!(componentes[0]["rol"], ROL_MCP);
        assert_eq!(componentes[0]["archivo"], "bin/campus-usc-mcp");
        assert_eq!(componentes[0]["modo"], "0755");
        assert_eq!(componentes[1]["rol"], ROL_UI);
        assert_eq!(componentes[1]["archivo"], "bin/campus-usc-ui");
    }

    // El verificador que ya existe lee `sha256`, `contenido` y `bytes` en la raíz del documento:
    // siguen ahí y siguen siendo los del MCP, no los de la ventana ni los del archivo.
    #[test]
    fn el_nivel_de_artefacto_describe_el_componente_principal() {
        let documento = datos().dentro();
        assert_eq!(documento["sha256"], documento["componentes"][0]["sha256"]);
        assert_eq!(
            documento["contenido"],
            documento["componentes"][0]["archivo"]
        );
        assert_eq!(documento["bytes"], documento["componentes"][0]["bytes"]);
        assert_ne!(documento["sha256"], documento["componentes"][1]["sha256"]);
    }

    #[test]
    fn las_sumas_llevan_una_linea_por_componente_con_su_ruta() {
        let texto = datos().sumas();
        let lineas: Vec<&str> = texto.lines().collect();
        assert_eq!(lineas.len(), 2, "{texto}");
        assert_eq!(
            lineas[0],
            format!("{}  bin/campus-usc-mcp", "00".repeat(32))
        );
        assert_eq!(lineas[1], format!("{}  bin/campus-usc-ui", "11".repeat(32)));
        assert!(texto.ends_with('\n'));
    }

    #[test]
    fn el_orden_de_las_claves_es_estable() {
        // `preserve_order` en serde_json: el mismo documento se escribe igual siempre, así que dos
        // empaquetados del mismo binario dan el mismo archivo.
        let uno = serde_json::to_string(&datos().dentro()).expect("json");
        let otro = serde_json::to_string(&datos().dentro()).expect("json");
        assert_eq!(uno, otro);
        let documento = datos().dentro();
        let claves: Vec<&str> = documento
            .as_object()
            .expect("objeto")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(&claves[..4], ["esquema", "version", "destino", "triple"]);
        assert_eq!(claves.last().copied(), Some("cliente"));
        assert!(
            claves.contains(&"componentes"),
            "los componentes van antes que el bloque de cliente"
        );
        let dentro_del_componente: Vec<&str> = documento["componentes"][0]
            .as_object()
            .expect("componente")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            dentro_del_componente,
            [
                "nombre",
                "archivo",
                "rol",
                "sha256",
                "bytes",
                "arquitectura",
                "modo"
            ]
        );
    }
}
