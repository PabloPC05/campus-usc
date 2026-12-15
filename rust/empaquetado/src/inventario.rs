//! El inventario del oráculo: qué herramientas existen y qué declara cada una.
//!
//! `rust/fixtures/golden/tools_manifest.json` es una **lista** de entradas de `tools/list` copiadas
//! del servidor Python (con su revisión dentro). Es la fuente de verdad del universo: una
//! herramienta que no esté aquí no existe, y por eso el verificador compara con esta lista y no con
//! una escrita a mano en el código. Lo que **este** artefacto anuncia es otra cosa y se lee de su
//! propio manifiesto, campo `herramientas`.
//!
//! No se compila dentro del binario (`include_str!`): se lee por ruta al verificar, porque un
//! inventario ausente o ilegible tiene que ser un fallo con su ruta en el mensaje y no un «todo
//! bien» con cero comparaciones.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// El inventario del oráculo, ya leído.
#[derive(Clone, Debug)]
pub(crate) struct Inventario {
    /// De dónde se leyó: va en los mensajes, para que un fallo diga qué fichero mirar.
    ruta: PathBuf,
    /// Las herramientas, en el orden del oráculo.
    entradas: Vec<Entrada>,
}

/// Una herramienta del inventario.
#[derive(Clone, Debug)]
pub(crate) struct Entrada {
    /// Su nombre, tal y como lo anuncia el oráculo.
    pub nombre: String,
    /// Sus anotaciones, ya copiadas: `readOnlyHint`, `destructiveHint`…
    pub anotaciones: Option<Value>,
}

impl Inventario {
    /// Lee el inventario de un fichero.
    ///
    /// # Errors
    ///
    /// Si el fichero no se puede leer, no es JSON, no es una lista o una entrada no trae nombre. El
    /// mensaje lleva la ruta: sin inventario no se puede comprobar nada, y hay que saber cuál falta.
    pub(crate) fn leer(ruta: &Path) -> Result<Self, String> {
        let texto = std::fs::read_to_string(ruta).map_err(|error| {
            format!(
                "no se pudo leer el inventario del oráculo {}: {error}",
                ruta.display()
            )
        })?;
        let documento: Value = serde_json::from_str(&texto).map_err(|error| {
            format!(
                "el inventario del oráculo {} no es JSON válido: {error}",
                ruta.display()
            )
        })?;
        let lista = documento.as_array().ok_or_else(|| {
            format!(
                "el inventario del oráculo {} no es una lista de herramientas",
                ruta.display()
            )
        })?;
        let mut entradas = Vec::with_capacity(lista.len());
        for herramienta in lista {
            let nombre = herramienta["name"].as_str().ok_or_else(|| {
                format!(
                    "el inventario del oráculo {} trae una herramienta sin nombre: {herramienta}",
                    ruta.display()
                )
            })?;
            entradas.push(Entrada {
                nombre: nombre.to_owned(),
                anotaciones: herramienta
                    .get("annotations")
                    .filter(|valor| !valor.is_null())
                    .cloned(),
            });
        }
        Ok(Self {
            ruta: ruta.to_path_buf(),
            entradas,
        })
    }

    /// De dónde se leyó.
    #[must_use]
    pub(crate) fn ruta(&self) -> &Path {
        &self.ruta
    }

    /// Cuántas herramientas tiene: la `M` del «N de M».
    #[must_use]
    pub(crate) fn total(&self) -> usize {
        self.entradas.len()
    }

    /// Si la herramienta existe en el inventario.
    #[must_use]
    pub(crate) fn contiene(&self, nombre: &str) -> bool {
        self.entradas.iter().any(|entrada| entrada.nombre == nombre)
    }

    /// Las anotaciones que el oráculo declara para una herramienta, si está y las trae.
    #[must_use]
    pub(crate) fn anotaciones(&self, nombre: &str) -> Option<&Value> {
        self.entradas
            .iter()
            .find(|entrada| entrada.nombre == nombre)
            .and_then(|entrada| entrada.anotaciones.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escribir(nombre: &str, contenido: &str) -> PathBuf {
        let ruta = std::env::temp_dir().join(format!(
            "campus-dist-inventario-{}-{nombre}",
            std::process::id()
        ));
        std::fs::write(&ruta, contenido).expect("inventario de prueba");
        ruta
    }

    #[test]
    fn lee_los_nombres_y_las_anotaciones() {
        let ruta = escribir(
            "lista.json",
            r#"[
                {"name": "list_courses", "annotations": {"readOnlyHint": true}},
                {"name": "simulate_grade", "description": "sin anotaciones"}
            ]"#,
        );
        let inventario = Inventario::leer(&ruta).expect("se lee");
        assert_eq!(inventario.total(), 2);
        assert!(inventario.contiene("simulate_grade"));
        assert!(!inventario.contiene("inventada"));
        assert!(inventario.anotaciones("simulate_grade").is_none());
        assert_eq!(
            inventario.anotaciones("list_courses").expect("anotaciones")["readOnlyHint"],
            true
        );
        std::fs::remove_file(&ruta).ok();
    }

    #[test]
    fn un_inventario_que_falta_lo_dice_con_su_ruta() {
        let error = Inventario::leer(Path::new("/no/existe/tools_manifest.json"))
            .expect_err("tiene que fallar");
        assert!(error.contains("tools_manifest.json"), "{error}");
        assert!(error.contains("inventario del oráculo"), "{error}");
    }

    #[test]
    fn un_inventario_que_no_es_una_lista_es_un_fallo() {
        let ruta = escribir("objeto.json", r#"{"tools": []}"#);
        let error = Inventario::leer(&ruta).expect_err("tiene que fallar");
        assert!(error.contains("no es una lista"), "{error}");
        std::fs::remove_file(&ruta).ok();
    }
}
