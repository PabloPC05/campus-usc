//! El manifiesto de un artefacto: qué es, de dónde sale y qué lleva dentro.
//!
//! Va en JSON, se escribe con `serde_json` y se lee sin `derive` (no se trae `serde` a este crate):
//! el verificador navega el documento como `Value`, que es lo que necesita para decir *qué* campo
//! no cuadra en vez de «falta un campo».
//!
//! Hay dos manifiestos y no es un descuido:
//!
//! * **dentro** del archivo, `artefacto.json`, con el hash del binario y sin el hash del archivo
//!   (un archivo no puede contener su propio sha256);
//! * **al lado** del archivo, `<mismo nombre>.json`, con lo de dentro más `sha256_archivo`, que es
//!   lo que se compara con la descarga y lo que se publica en un `SHA256SUMS`.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::destinos::Destino;
use crate::hash::hex;

/// La revisión del formato de este manifiesto. Sube cuando cambia un campo con significado.
pub(crate) const ESQUEMA: u32 = 1;

/// La revisión del protocolo MCP con la que se negocia en la verificación.
///
/// Es la misma que usan las pruebas del piloto (`crates/campus-cli/tests/stdio.rs`): si el servidor
/// deja de aceptarla, no es que el artefacto esté mal empaquetado, es que cambió el protocolo.
pub(crate) const PROTOCOLO: &str = "2025-06-18";

/// Lo que se sabe del binario antes de empaquetarlo.
#[derive(Debug)]
pub(crate) struct Datos {
    /// El destino al que va.
    pub destino: Destino,
    /// La versión que anuncia el binario.
    pub version: String,
    /// El sha256 del binario, en hexadecimal minúscula.
    pub sha256: String,
    /// El tamaño del binario.
    pub bytes: u64,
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
    /// Contenedor y arquitectura leídos del propio fichero: `Mach-O arm64`, `ELF x86_64`…
    pub arquitectura: String,
}

/// La frase que repetirá todo lo que se publique: qué alcance tiene este binario.
pub(crate) const ALCANCE: &str = "Piloto Rust del Campus USC: cuatro lecturas de solo lectura sobre un \
Campus sintético. Sin sesión, sin credenciales, sin red y sin escrituras.";

impl Datos {
    /// El documento que va dentro del archivo.
    #[must_use]
    pub(crate) fn dentro(&self) -> Value {
        let mut documento = Map::new();
        documento.insert("esquema".to_owned(), json!(ESQUEMA));
        documento.insert("nombre".to_owned(), json!(crate::destinos::NOMBRE_BINARIO));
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
        documento.insert("contenido".to_owned(), json!(self.destino.ejecutable()));
        documento.insert("sha256".to_owned(), json!(self.sha256));
        documento.insert("bytes".to_owned(), json!(self.bytes));
        documento.insert("epoch".to_owned(), json!(self.epoch));
        documento.insert("rustc".to_owned(), json!(self.rustc));
        documento.insert("arquitectura".to_owned(), json!(self.arquitectura));
        documento.insert("firma".to_owned(), json!(self.firma));
        documento.insert("notarizacion".to_owned(), json!(self.notarizacion));
        documento.insert("protocolo".to_owned(), json!(PROTOCOLO));
        documento.insert("herramientas".to_owned(), json!(self.herramientas));
        documento.insert("alcance".to_owned(), json!(ALCANCE));
        documento.insert(
            "cliente_documentado".to_owned(),
            json!(self.destino.cliente_documentado),
        );
        Value::Object(documento)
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
            sha256: "00".repeat(32),
            bytes: 1234,
            epoch: 315_532_800,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned()],
            arquitectura: "Mach-O arm64".to_owned(),
        }
    }

    #[test]
    fn dentro_no_lleva_el_hash_del_archivo_y_fuera_si() {
        let dentro = datos().dentro();
        assert!(dentro.get("sha256_archivo").is_none());
        let fuera = datos().fuera("11".repeat(32).as_str());
        assert!(fuera.get("sha256_archivo").is_some());
        assert_eq!(fuera["sha256"], dentro["sha256"]);
    }

    #[test]
    fn el_manifiesto_dice_lo_que_hay_y_lo_que_no() {
        let documento = datos().dentro();
        assert_eq!(documento["esquema"], ESQUEMA);
        assert_eq!(documento["protocolo"], PROTOCOLO);
        assert_eq!(documento["contenido"], "campus-usc-mcp");
        assert_eq!(documento["destino"], "macos-arm64");
        assert_eq!(documento["firma"], "sin_firmar");
        assert_eq!(documento["arquitectura"], "Mach-O arm64");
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
