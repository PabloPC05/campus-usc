//! Números escritos por una persona y claves de nombre, como en `campus_usc_core.grade_simulation`.

use std::fmt;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

use crate::valores::{colapsar_espacios, python_str};

/// Lo que no se puede calcular sin adivinar. El mensaje se le enseña a la persona tal cual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulacionError {
    mensaje: String,
}

impl SimulacionError {
    /// Un error con el texto exacto que el oráculo produce para el mismo caso.
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self {
            mensaje: mensaje.into(),
        }
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.mensaje
    }
}

impl fmt::Display for SimulacionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.mensaje)
    }
}

impl std::error::Error for SimulacionError {}

/// `grade_simulation.numero`: `«7,5»`, `«7.5»` o `«8»` → un decimal exacto.
///
/// El oráculo escribe `str(valor)` antes de mirarlo, así que aquí también se convierte
/// cualquier valor JSON a texto en vez de exigir un número.
pub fn numero(valor: Option<&serde_json::Value>, que: &str) -> Result<Decimal, SimulacionError> {
    let texto = python_str(valor);
    numero_de_texto(&texto, que)
}

/// Igual que [`numero`], pero desde un texto ya extraído.
pub fn numero_de_texto(texto: &str, que: &str) -> Result<Decimal, SimulacionError> {
    let limpio: String = texto
        .trim()
        .replace(',', ".")
        .chars()
        .filter(|caracter| *caracter != ' ')
        .collect();
    if limpio.is_empty() {
        return Err(SimulacionError::nuevo(format!("Falta el número de {que}.")));
    }
    let minusculas = limpio.to_ascii_lowercase();
    let sin_signo = minusculas.trim_start_matches(['+', '-']);
    if matches!(sin_signo, "inf" | "infinity" | "nan" | "snan") {
        return Err(SimulacionError::nuevo(format!(
            "«{texto}» no es un número finito ({que})."
        )));
    }
    Decimal::from_str_exact(&limpio)
        // `Decimal("1e2")` es válido en Python; `from_str_exact` no acepta exponente.
        .or_else(|_| Decimal::from_scientific(&limpio))
        .map_err(|_| {
            SimulacionError::nuevo(format!(
                "«{texto}» no es un número ({que}): escribe 7,5 o 7.5, con la coma o el punto."
            ))
        })
}

/// `grade_simulation.clave`: para comparar nombres, sin mayúsculas, tildes ni espacios de más.
///
/// NFKD + quitar diacríticos + *case folding* completo (`ß` → `ss`, `ﬁ` → `fi`), que es lo que
/// hace `str.casefold()` y no lo que hace `str.lower()`.
#[must_use]
pub fn clave(nombre: &str) -> String {
    use unicode_normalization::UnicodeNormalization;

    let descompuesto: String = nombre.nfkd().collect();
    let sin_tildes: String = descompuesto
        .chars()
        .filter(|caracter| !es_combinante(*caracter))
        .collect();
    colapsar_espacios(&caseless::default_case_fold_str(&sin_tildes))
}

/// El subconjunto de `unicodedata.combining` que aparece al descomponer texto latino, griego y
/// cirílico: los bloques de marcas diacríticas y de espaciado combinable.
fn es_combinante(caracter: char) -> bool {
    matches!(
        u32::from(caracter),
        0x0300..=0x036F
            | 0x0483..=0x0489
            | 0x0591..=0x05BD
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06ED
            | 0x0900..=0x0903
            | 0x093A..=0x094F
            | 0x0E31..=0x0E3A
            | 0x0E47..=0x0E4E
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20F0
            | 0xFE20..=0xFE2F
    )
}

/// `grade_simulation.texto`: un número para leer, con coma decimal y redondeo normal.
#[must_use]
pub fn texto(valor: Option<Decimal>, decimales: u32) -> String {
    match valor {
        None => "–".to_owned(),
        Some(numero) => crate::grades::redondear(numero, decimales)
            .to_string()
            .replace('.', ","),
    }
}

/// Un `Decimal` a `f64`, como hace `float(Decimal)` en el oráculo.
///
/// El oráculo nunca compara estos flotantes, solo los imprime, así que la conversión es la
/// misma `f64` y el mismo `ryu` de `serde_json` que produce Python con su `repr`.
#[must_use]
pub fn a_flotante(valor: Decimal) -> f64 {
    valor.to_f64().unwrap_or(f64::NAN)
}
