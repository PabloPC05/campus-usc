//! El manifiesto de un artefacto: qué es, de dónde sale y qué lleva dentro.
//!
//! Va en JSON, se escribe con `serde_json` y se lee sin `derive` (no se trae `serde` a este crate):
//! el verificador navega el documento como `Value`, que es lo que necesita para decir *qué* campo
//! no cuadra en vez de «falta un campo».
//!
//! Hay dos manifiestos y no es un descuido:
//!
//! * **dentro** del archivo, `artefacto.json`, con el hash de cada binario y sin el hash del archivo
//!   (un archivo no puede contener su propio sha256);
//! * **al lado** del archivo, `<mismo nombre>.json`, con lo de dentro más `sha256_archivo`, que es
//!   lo que se compara con la descarga y lo que se publica en un `SHA256SUMS`.
//!
//! El paquete lleva más de un binario desde que el workspace se consolidó, así que los datos de cada
//! uno van en `binarios`, una lista en el orden en que se escriben dentro del archivo. Y lo que el
//! paquete **no** lleva —la ventana— también se declara, con su motivo: un artefacto que no dice lo
//! que se ha quedado fuera invita a creer que no existe.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::destinos::{self, Destino};
use crate::hash::hex;

/// La revisión del formato de este manifiesto. Sube cuando cambia un campo con significado.
///
/// La 2 es la del paquete con varios binarios: `binarios` sustituye a `sha256`, `bytes`,
/// `contenido` y `arquitectura`, que describían un solo ejecutable.
pub(crate) const ESQUEMA: u32 = 2;

/// La revisión del protocolo MCP con la que se negocia en la verificación.
///
/// Es la misma que usan las pruebas del piloto (`crates/campus-cli/tests/stdio.rs`): si el servidor
/// deja de aceptarla, no es que el artefacto esté mal empaquetado, es que cambió el protocolo.
pub(crate) const PROTOCOLO: &str = "2025-06-18";

/// Lo que se sabe de un binario antes de empaquetarlo.
#[derive(Clone, Debug)]
pub(crate) struct DatosBinario {
    /// El nombre real del ejecutable dentro del paquete, con `.exe` donde toca.
    pub nombre: String,
    /// El papel que cumple: `servidor-mcp` o `cli-fuentes`.
    pub papel: &'static str,
    /// Una frase que explica qué es.
    pub descripcion: &'static str,
    /// El sha256 del binario, en hexadecimal minúscula.
    pub sha256: String,
    /// El tamaño del binario.
    pub bytes: u64,
    /// Contenedor y arquitectura leídos del propio fichero: `Mach-O arm64`, `ELF x86_64`…
    pub arquitectura: String,
}

/// Lo que se sabe del paquete antes de empaquetarlo.
#[derive(Debug)]
pub(crate) struct Datos {
    /// El destino al que va.
    pub destino: Destino,
    /// La versión que anuncian los binarios, que tiene que ser la misma en todos.
    pub version: String,
    /// Los binarios, en el orden en que se escriben dentro del archivo.
    pub binarios: Vec<DatosBinario>,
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
}

/// La frase que repetirá todo lo que se publique: qué alcance tiene este paquete.
pub(crate) const ALCANCE: &str = "Piloto Rust del Campus USC: el servidor MCP con cuatro lecturas de \
solo lectura sobre un Campus sintético y la CLI de fuentes públicas, que lee páginas guardadas. Sin \
sesión, sin credenciales, sin red y sin escrituras.";

impl Datos {
    /// El documento que va dentro del archivo.
    #[must_use]
    pub(crate) fn dentro(&self) -> Value {
        let mut documento = Map::new();
        documento.insert("esquema".to_owned(), json!(ESQUEMA));
        documento.insert("nombre".to_owned(), json!(destinos::PAQUETE));
        documento.insert("version".to_owned(), json!(self.version));
        documento.insert("destino".to_owned(), json!(self.destino.id));
        documento.insert("sistema".to_owned(), json!(self.destino.sistema));
        documento.insert("triple".to_owned(), json!(self.destino.triple));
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
        documento.insert("binarios".to_owned(), self.binarios_json());
        documento.insert("epoch".to_owned(), json!(self.epoch));
        documento.insert("rustc".to_owned(), json!(self.rustc));
        documento.insert("firma".to_owned(), json!(self.firma));
        documento.insert("notarizacion".to_owned(), json!(self.notarizacion));
        documento.insert("protocolo".to_owned(), json!(PROTOCOLO));
        documento.insert("herramientas".to_owned(), json!(self.herramientas));
        documento.insert("alcance".to_owned(), json!(ALCANCE));
        documento.insert(
            "cliente_documentado".to_owned(),
            json!(self.destino.cliente_documentado),
        );
        documento.insert("fuera_del_paquete".to_owned(), fuera_del_paquete());
        Value::Object(documento)
    }

    /// La lista de binarios, en el orden en que viajan.
    fn binarios_json(&self) -> Value {
        Value::Array(
            self.binarios
                .iter()
                .map(|binario| {
                    json!({
                        "nombre": binario.nombre,
                        "papel": binario.papel,
                        "descripcion": binario.descripcion,
                        "sha256": binario.sha256,
                        "bytes": binario.bytes,
                        "arquitectura": binario.arquitectura,
                    })
                })
                .collect(),
        )
    }

    /// El documento que va al lado del archivo: el de dentro más el hash del archivo.
    #[must_use]
    pub(crate) fn fuera(&self, sha256_archivo: &str) -> Value {
        let mut documento = match self.dentro() {
            Value::Object(mapa) => mapa,
            otro => unreachable!("el manifiesto siempre es un objeto: {otro}"),
        };
        documento.insert("sha256_archivo".to_owned(), json!(sha256_archivo));
        Value::Object(documento)
    }
}

/// Lo que el paquete no lleva, con su motivo: la ventana, hoy.
fn fuera_del_paquete() -> Value {
    Value::Array(
        destinos::FUERA_DEL_PAQUETE
            .iter()
            .map(|excluido| {
                json!({
                    "nombre": excluido.nombre,
                    "motivo": excluido.motivo,
                })
            })
            .collect(),
    )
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

/// El texto de un `SHA256SUMS` al estilo de `shasum`: `<hex>  <nombre>`.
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
    use crate::destinos::buscar;

    fn datos() -> Datos {
        Datos {
            destino: buscar("macos-arm64").expect("destino"),
            version: "0.1.0".to_owned(),
            binarios: vec![
                DatosBinario {
                    nombre: "campus-mcp-rs".to_owned(),
                    papel: destinos::Papel::Servidor.id(),
                    descripcion: "el servidor MCP por stdio",
                    sha256: "00".repeat(32),
                    bytes: 1234,
                    arquitectura: "Mach-O arm64".to_owned(),
                },
                DatosBinario {
                    nombre: "campus-fuentes".to_owned(),
                    papel: destinos::Papel::Fuentes.id(),
                    descripcion: "la CLI de fuentes públicas",
                    sha256: "11".repeat(32),
                    bytes: 567,
                    arquitectura: "Mach-O arm64".to_owned(),
                },
            ],
            epoch: 315_532_800,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned()],
        }
    }

    #[test]
    fn dentro_no_lleva_el_hash_del_archivo_y_fuera_si() {
        let dentro = datos().dentro();
        assert!(dentro.get("sha256_archivo").is_none());
        let fuera = datos().fuera("11".repeat(32).as_str());
        assert!(fuera.get("sha256_archivo").is_some());
        assert_eq!(fuera["binarios"], dentro["binarios"]);
    }

    #[test]
    fn el_manifiesto_dice_lo_que_hay_y_lo_que_no() {
        let documento = datos().dentro();
        assert_eq!(documento["esquema"], ESQUEMA);
        assert_eq!(documento["protocolo"], PROTOCOLO);
        assert_eq!(documento["nombre"], destinos::PAQUETE);
        assert_eq!(documento["destino"], "macos-arm64");
        assert_eq!(documento["firma"], "sin_firmar");

        // Los dos binarios, con su hash y su arquitectura, en el orden en que viajan.
        let binarios = documento["binarios"].as_array().expect("binarios");
        assert_eq!(binarios.len(), 2);
        assert_eq!(binarios[0]["nombre"], "campus-mcp-rs");
        assert_eq!(binarios[1]["nombre"], "campus-fuentes");
        for binario in binarios {
            assert_eq!(binario["arquitectura"], "Mach-O arm64");
            assert_eq!(
                binario["sha256"].as_str().map(str::len),
                Some(64),
                "un sha256 en hexadecimal minúscula"
            );
            assert!(binario["bytes"].as_u64().unwrap_or(0) > 0);
        }
        assert_eq!(binarios[0]["papel"], destinos::Papel::Servidor.id());
        assert_eq!(binarios[1]["papel"], destinos::Papel::Fuentes.id());

        // Y lo que no viaja, con el motivo escrito.
        let fuera = documento["fuera_del_paquete"]
            .as_array()
            .expect("excluidos");
        assert_eq!(fuera.len(), 1);
        assert_eq!(fuera[0]["nombre"], "campus-usc-ui");
        assert!(
            fuera[0]["motivo"]
                .as_str()
                .unwrap_or("")
                .contains("ventana"),
            "el motivo de la ventana tiene que estar"
        );

        let alcance = documento["alcance"].as_str().expect("alcance");
        assert!(alcance.contains("sin red"), "{alcance}");
        assert!(alcance.contains("sintético"), "{alcance}");
    }

    #[test]
    fn el_orden_de_las_claves_es_estable() {
        // `preserve_order` en serde_json: el mismo documento se escribe igual siempre, así que dos
        // empaquetados del mismo binario dan el mismo archivo.
        let uno = serde_json::to_string(&datos().dentro()).expect("json");
        let otro = serde_json::to_string(&datos().dentro()).expect("json");
        assert_eq!(uno, otro);
    }
}
