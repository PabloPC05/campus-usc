//! La media ponderada de `simulate_grade`, con la aritmética del oráculo.
//!
//! Port de `campus_usc_core.grade_simulation`. El oráculo usa `Decimal` con 28 dígitos y
//! `ROUND_HALF_UP` al imprimir, `ROUND_CEILING` para la nota que hace falta. Aquí los
//! productos y las sumas son `rust_decimal` (exactos) y **la única división** del cálculo —la
//! nota necesaria— se hace como fracción `i128`, así que el techo se calcula sobre el valor
//! exacto y no sobre un cociente ya redondeado. Ver `docs/PARITY-CONTRACT.md`.
//!
//! El módulo no dice «aprobado» y no adivina la fórmula de Moodle: eso es una decisión de
//! producto, no un detalle de implementación.

use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;
use serde_json::{Map, Value, json};

use crate::decimal::SimulacionError;
use crate::decimal::{a_flotante, clave, texto};
use crate::valores::colapsar_espacios;

/// El aviso que viaja en cada respuesta y que un agente no debe reescribir.
pub const AVISO: &str = "media ponderada simple con tus datos; no es una nota oficial";
/// Los estados posibles de la media, nunca de la asignatura.
pub const ESTADOS: [&str; 4] = ["sin_pendientes", "asegurado", "alcanzable", "imposible"];
/// En qué se apoya el resultado. Textos nuestros, no del Campus.
pub const SUPUESTOS: [&str; 3] = [
    "cada parte aporta peso × nota / 100 y la nota final es la suma de esos puntos",
    "las notas van de 0 a la escala que indiques (10 por defecto)",
    "la nota necesaria se redondea hacia arriba y la media, al mostrarla",
];
/// De dónde salen los números.
pub const FUENTES: [&str; 2] = [
    "los pesos y las notas los escribes tú (--peso, --nota, --minimo)",
    "nada del Campus: no se leyeron tus notas ni se abrió ninguna página",
];
/// Lo que este cálculo no hace.
pub const LIMITES: [&str; 3] = [
    "no es tu nota oficial: el profesorado puede redondear de otra forma o usar otra fórmula",
    "no se aplican reglas de Moodle (media de categorías, descartar la peor nota, bonificaciones…)",
    "tampoco se adivinan mínimos: solo cuentan los que declares con --minimo",
];

/// El máximo de decimales que admite la simulación.
pub const MAX_DECIMALES: u32 = 4;

const CIEN: i128 = 100;

/// Una parte de la nota final: su peso (%), la nota que supones y su mínimo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parte {
    /// Nombre tal y como lo escribió la persona, ya sin espacios de más.
    pub nombre: String,
    /// Peso en porcentaje, mayor que 0 y como mucho 100.
    pub peso: Decimal,
    /// Nota supuesta; `None` deja la parte pendiente.
    pub nota: Option<Decimal>,
    /// Mínimo declarado para esa parte, si lo hay.
    pub minimo: Option<Decimal>,
}

impl Parte {
    /// ¿Queda por saber la nota de esta parte?
    #[must_use]
    pub fn pendiente(&self) -> bool {
        self.nota.is_none()
    }

    /// Los puntos que suma al total (peso × nota / 100), exactos, o `None` si está pendiente.
    #[must_use]
    pub fn aporta(&self) -> Option<Decimal> {
        self.nota
            .map(|nota| self.peso * nota / Decimal::ONE_HUNDRED)
    }
}

/// Una fracción exacta `num/den`, con `den > 0`, para la nota que hace falta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Razon {
    num: i128,
    den: i128,
}

impl Razon {
    fn cero() -> Self {
        Self { num: 0, den: 1 }
    }

    fn de_decimal(valor: Decimal) -> Self {
        let den = 10i128.checked_pow(valor.scale()).unwrap_or(i128::MAX);
        Self::nueva(valor.mantissa(), den)
    }

    fn nueva(num: i128, den: i128) -> Self {
        let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
        if den == 0 {
            return Self::cero();
        }
        let divisor = maximo_comun_divisor(num.unsigned_abs(), den.unsigned_abs());
        if divisor > 1 {
            Self {
                num: num / i128::try_from(divisor).unwrap_or(1),
                den: den / i128::try_from(divisor).unwrap_or(1),
            }
        } else {
            Self { num, den }
        }
    }

    fn resta(self, otro: Self) -> Self {
        Self::nueva(
            self.num
                .saturating_mul(otro.den)
                .saturating_sub(otro.num.saturating_mul(self.den)),
            self.den.saturating_mul(otro.den),
        )
    }

    fn por_entero(self, factor: i128) -> Self {
        Self::nueva(self.num.saturating_mul(factor), self.den)
    }

    fn entre(self, otro: Self) -> Self {
        Self::nueva(
            self.num.saturating_mul(otro.den),
            self.den.saturating_mul(otro.num),
        )
    }

    fn maximo(self, otro: Self) -> Self {
        if self.comparar(otro).is_lt() {
            otro
        } else {
            self
        }
    }

    fn comparar(self, otro: Self) -> std::cmp::Ordering {
        self.num
            .saturating_mul(otro.den)
            .cmp(&otro.num.saturating_mul(self.den))
    }

    /// El valor redondeado hacia arriba a `decimales` posiciones, exacto.
    fn techo(self, decimales: u32) -> Decimal {
        let potencia = 10i128.checked_pow(decimales).unwrap_or(1);
        let escalado = self.num.saturating_mul(potencia);
        let entero = if escalado >= 0 {
            escalado.saturating_add(self.den.saturating_sub(1)) / self.den
        } else {
            -((-escalado) / self.den)
        };
        con_decimales(entero, decimales)
    }
}

fn maximo_comun_divisor(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let resto = a % b;
        a = b;
        b = resto;
    }
    if a == 0 { 1 } else { a }
}

fn con_decimales(mantisa: i128, decimales: u32) -> Decimal {
    Decimal::try_from_i128_with_scale(mantisa, decimales).unwrap_or(Decimal::ZERO)
}

/// `_cuantizar(valor, decimales, ROUND_HALF_UP)`, con los ceros de relleno que imprime el
/// oráculo (`format(..., "f")`).
#[must_use]
pub fn cuantizar(valor: Decimal, decimales: u32) -> Decimal {
    let redondeado =
        valor.round_dp_with_strategy(decimales, RoundingStrategy::MidpointAwayFromZero);
    rellenar(redondeado, decimales)
}

/// `_cuantizar(valor, decimales, ROUND_CEILING)`: pedir de más, nunca de menos.
#[must_use]
pub fn cuantizar_arriba(valor: Decimal, decimales: u32) -> Decimal {
    let redondeado = valor.round_dp_with_strategy(decimales, RoundingStrategy::ToPositiveInfinity);
    rellenar(redondeado, decimales)
}

fn rellenar(valor: Decimal, decimales: u32) -> Decimal {
    if valor.scale() >= decimales {
        return valor;
    }
    let potencia = 10i128.checked_pow(decimales - valor.scale()).unwrap_or(1);
    valor
        .mantissa()
        .checked_mul(potencia)
        .and_then(|mantisa| Decimal::try_from_i128_with_scale(mantisa, decimales).ok())
        .unwrap_or(valor)
}

/// Alias del oráculo para el redondeo normal.
#[must_use]
pub fn redondear(valor: Decimal, decimales: u32) -> Decimal {
    cuantizar(valor, decimales)
}

/// El resultado: lo que ya sumas, lo que falta y lo que haría falta sacar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Simulacion {
    /// Las partes, en el orden en que se escribieron.
    pub partes: Vec<Parte>,
    /// La nota que se quiere alcanzar.
    pub objetivo: Decimal,
    /// El máximo de la escala (10 por defecto).
    pub escala: Decimal,
    /// Cuántos decimales se muestran.
    pub decimales: u32,
}

impl Simulacion {
    /// El peso que ya tiene nota.
    #[must_use]
    pub fn peso_con_nota(&self) -> Decimal {
        self.partes
            .iter()
            .filter(|parte| parte.nota.is_some())
            .map(|parte| parte.peso)
            .sum()
    }

    /// El peso que sigue pendiente.
    #[must_use]
    pub fn peso_pendiente(&self) -> Decimal {
        Decimal::ONE_HUNDRED - self.peso_con_nota()
    }

    /// Las partes sin nota.
    #[must_use]
    pub fn pendientes(&self) -> Vec<&Parte> {
        self.partes
            .iter()
            .filter(|parte| parte.pendiente())
            .collect()
    }

    /// Lo que ya sumas hacia la nota final.
    #[must_use]
    pub fn puntos(&self) -> Decimal {
        self.partes.iter().filter_map(Parte::aporta).sum()
    }

    /// La media, solo cuando no queda nada pendiente.
    #[must_use]
    pub fn media(&self) -> Option<Decimal> {
        if self.pendientes().is_empty() {
            Some(self.puntos())
        } else {
            None
        }
    }

    /// Lo máximo que puede acabar saliendo: lo pendiente, a la nota máxima de la escala.
    #[must_use]
    pub fn maxima(&self) -> Decimal {
        self.puntos() + self.peso_pendiente() * self.escala / Decimal::ONE_HUNDRED
    }

    fn necesaria(&self) -> Option<Razon> {
        if self.pendientes().is_empty() {
            return None;
        }
        let peso = Razon::de_decimal(self.peso_pendiente());
        if peso.num == 0 {
            return None;
        }
        Some(
            Razon::de_decimal(self.objetivo)
                .resta(Razon::de_decimal(self.puntos()))
                .por_entero(CIEN)
                .entre(peso),
        )
    }

    /// El mínimo más alto declarado entre las partes pendientes (`0` si ninguno).
    #[must_use]
    pub fn minimo_pendiente(&self) -> Decimal {
        self.pendientes()
            .iter()
            .filter_map(|parte| parte.minimo)
            .max()
            .unwrap_or(Decimal::ZERO)
    }

    fn necesaria_con_minimos(&self) -> Option<Razon> {
        let necesaria = self.necesaria()?;
        Some(necesaria.maximo(Razon::de_decimal(self.minimo_pendiente())))
    }

    /// Partes ya calificadas por debajo del mínimo que declaraste.
    #[must_use]
    pub fn minimos_incumplidos(&self) -> Vec<&Parte> {
        self.partes
            .iter()
            .filter(|parte| {
                matches!((parte.minimo, parte.nota), (Some(minimo), Some(nota)) if nota < minimo)
            })
            .collect()
    }

    /// Qué se puede decir de la media, nunca si la asignatura está aprobada.
    #[must_use]
    pub fn estado(&self) -> &'static str {
        let Some(exigida) = self.necesaria_con_minimos() else {
            return ESTADOS[0];
        };
        if exigida.comparar(Razon::de_decimal(self.escala)).is_gt() {
            return ESTADOS[3];
        }
        if exigida.comparar(Razon::cero()).is_le() {
            return ESTADOS[1];
        }
        ESTADOS[2]
    }

    /// La media llega al objetivo; `None` mientras haya partes sin nota.
    #[must_use]
    pub fn alcanza_objetivo(&self) -> Option<bool> {
        self.media().map(|media| media >= self.objetivo)
    }

    /// La nota necesaria redondeada hacia arriba.
    #[must_use]
    pub fn exigida(&self) -> Option<Decimal> {
        self.necesaria_con_minimos()
            .map(|razon| razon.maximo(Razon::cero()).techo(self.decimales))
    }

    /// La misma cuenta sin tus mínimos, para poder decir cuál manda.
    #[must_use]
    pub fn exigida_por_la_media(&self) -> Option<Decimal> {
        self.necesaria()
            .map(|razon| razon.maximo(Razon::cero()).techo(self.decimales))
    }

    /// El informe como JSON, con el orden de claves y los tipos que fija el oráculo.
    #[must_use]
    pub fn to_dict(&self) -> Map<String, Value> {
        let mut salida = Map::new();
        salida.insert("tipo".to_owned(), json!("simulacion_notas"));
        salida.insert("aviso".to_owned(), json!(AVISO));
        salida.insert("escala".to_owned(), flotante(self.escala, self.decimales));
        salida.insert(
            "objetivo".to_owned(),
            flotante(self.objetivo, self.decimales),
        );
        salida.insert("decimales".to_owned(), json!(self.decimales));
        salida.insert(
            "peso_con_nota".to_owned(),
            flotante(self.peso_con_nota(), self.decimales),
        );
        salida.insert(
            "peso_pendiente".to_owned(),
            flotante(self.peso_pendiente(), self.decimales),
        );
        salida.insert(
            "puntos_con_nota".to_owned(),
            flotante(self.puntos(), self.decimales),
        );
        salida.insert("maxima".to_owned(), flotante(self.maxima(), self.decimales));
        salida.insert(
            "media".to_owned(),
            self.media()
                .map_or(Value::Null, |media| flotante(media, self.decimales)),
        );
        salida.insert(
            "necesaria".to_owned(),
            opcional(self.exigida(), self.decimales),
        );
        salida.insert(
            "necesaria_por_la_media".to_owned(),
            opcional(self.exigida_por_la_media(), self.decimales),
        );
        salida.insert("estado".to_owned(), json!(self.estado()));
        salida.insert(
            "alcanza_objetivo".to_owned(),
            self.alcanza_objetivo().map_or(Value::Null, Value::Bool),
        );
        salida.insert(
            "partes".to_owned(),
            Value::Array(
                self.partes
                    .iter()
                    .map(|parte| self.parte_json(parte))
                    .collect(),
            ),
        );
        salida.insert(
            "minimos_incumplidos".to_owned(),
            Value::Array(
                self.minimos_incumplidos()
                    .iter()
                    .map(|parte| Value::String(parte.nombre.clone()))
                    .collect(),
            ),
        );
        salida.insert("supuestos".to_owned(), json!(SUPUESTOS));
        salida.insert("fuentes".to_owned(), json!(FUENTES));
        salida.insert("limites".to_owned(), json!(LIMITES));
        salida
    }

    fn parte_json(&self, parte: &Parte) -> Value {
        let mut salida = Map::new();
        salida.insert("nombre".to_owned(), json!(parte.nombre));
        salida.insert("peso".to_owned(), flotante(parte.peso, self.decimales));
        salida.insert(
            "nota".to_owned(),
            parte
                .nota
                .map_or(Value::Null, |nota| flotante(nota, self.decimales)),
        );
        salida.insert(
            "minimo".to_owned(),
            parte
                .minimo
                .map_or(Value::Null, |minimo| flotante(minimo, self.decimales)),
        );
        salida.insert(
            "aporta".to_owned(),
            parte
                .aporta()
                .map_or(Value::Null, |puntos| flotante(puntos, self.decimales)),
        );
        salida.insert("pendiente".to_owned(), json!(parte.pendiente()));
        salida.insert(
            "cumple_minimo".to_owned(),
            match (parte.minimo, parte.nota) {
                (Some(minimo), Some(nota)) => json!(nota >= minimo),
                _ => Value::Null,
            },
        );
        Value::Object(salida)
    }

    /// El informe para leer en la terminal, sin JSON.
    #[must_use]
    pub fn informe(&self) -> String {
        let mut lineas = vec![texto(Some(self.puntos()), self.decimales)];
        for parte in &self.partes {
            lineas.push(format!(
                "{}: {}{}",
                parte.nombre,
                texto(parte.nota, self.decimales),
                parte.minimo.map_or(String::new(), |minimo| format!(
                    " (mínimo {})",
                    texto(Some(minimo), self.decimales)
                ))
            ));
        }
        lineas.join("\n")
    }
}

fn flotante(valor: Decimal, decimales: u32) -> Value {
    let convertido = a_flotante(cuantizar(valor, decimales));
    serde_json::Number::from_f64(convertido).map_or(Value::Null, Value::Number)
}

fn opcional(valor: Option<Decimal>, decimales: u32) -> Value {
    valor.map_or(Value::Null, |valor| flotante(valor, decimales))
}

/// Comprueba las partes y devuelve la simulación, con los mensajes del oráculo.
///
/// # Errors
///
/// Devuelve [`SimulacionError`] con el texto exacto que produce
/// `grade_simulation.simular` para el mismo caso.
pub fn simular(
    partes: Vec<Parte>,
    objetivo: Decimal,
    escala: Decimal,
    decimales: u32,
) -> Result<Simulacion, SimulacionError> {
    if partes.is_empty() {
        return Err(SimulacionError::nuevo(
            "No hay ninguna parte: escribe al menos --peso nombre=100.",
        ));
    }
    if escala <= Decimal::ZERO {
        return Err(SimulacionError::nuevo(format!(
            "La escala tiene que ser mayor que 0 (--escala {}).",
            texto(Some(escala), 2)
        )));
    }
    if objetivo <= Decimal::ZERO || objetivo > escala {
        return Err(SimulacionError::nuevo(format!(
            "El objetivo {} no está entre 0 y la escala {}.",
            texto(Some(objetivo), 2),
            texto(Some(escala), 2)
        )));
    }
    if decimales > MAX_DECIMALES {
        return Err(SimulacionError::nuevo(format!(
            "--decimales admite de 0 a {MAX_DECIMALES}."
        )));
    }
    let mut vistos: Vec<String> = Vec::with_capacity(partes.len());
    for parte in &partes {
        let marca = clave(&parte.nombre);
        if vistos.contains(&marca) {
            return Err(SimulacionError::nuevo(format!(
                "«{}» aparece dos veces en --peso.",
                parte.nombre
            )));
        }
        vistos.push(marca);
        if parte.peso <= Decimal::ZERO || parte.peso > Decimal::ONE_HUNDRED {
            return Err(SimulacionError::nuevo(format!(
                "El peso de «{}» es {} %: tiene que ser mayor que 0 y como mucho 100.",
                parte.nombre,
                texto(Some(parte.peso), 2)
            )));
        }
        if parte
            .nota
            .is_some_and(|nota| nota < Decimal::ZERO || nota > escala)
        {
            return Err(SimulacionError::nuevo(format!(
                "La nota de «{}» es {} y la escala va de 0 a {}.",
                parte.nombre,
                texto(parte.nota, 2),
                texto(Some(escala), 2)
            )));
        }
        if parte
            .minimo
            .is_some_and(|minimo| minimo <= Decimal::ZERO || minimo > escala)
        {
            return Err(SimulacionError::nuevo(format!(
                "El mínimo de «{}» es {}: tiene que estar entre 0 y {}.",
                parte.nombre,
                texto(parte.minimo, 2),
                texto(Some(escala), 2)
            )));
        }
    }
    let total: Decimal = partes.iter().map(|parte| parte.peso).sum();
    if total != Decimal::ONE_HUNDRED {
        return Err(SimulacionError::nuevo(format!(
            "Los pesos suman {} % y tienen que sumar 100 %: no adivino el resto \
             (reparte el 100 % entre las partes que conozcas).",
            texto(Some(total), 2)
        )));
    }
    Ok(Simulacion {
        partes,
        objetivo,
        escala,
        decimales,
    })
}

/// Construye una [`Parte`] desde un objeto JSON suelto, con las comprobaciones del oráculo.
///
/// # Errors
///
/// Devuelve el mensaje que el oráculo produce cuando la parte no es un objeto, no tiene
/// nombre o trae un número que no se puede leer.
pub fn parte_desde_json(indice: usize, valor: &Value) -> Result<Parte, SimulacionError> {
    let Value::Object(mapa) = valor else {
        return Err(SimulacionError::nuevo(format!(
            "la parte {indice} tiene que ser un objeto con name y weight"
        )));
    };
    let nombre = colapsar_espacios(&crate::valores::python_str(mapa.get("name")));
    if nombre.is_empty() {
        return Err(SimulacionError::nuevo(format!(
            "la parte {indice} no tiene name"
        )));
    }
    let peso = crate::decimal::numero(mapa.get("weight"), &format!("weight de «{nombre}»"))?;
    let nota = match mapa.get("grade") {
        None | Some(Value::Null) => None,
        Some(Value::String(texto)) if texto.is_empty() => None,
        Some(valor) => Some(crate::decimal::numero(
            Some(valor),
            &format!("grade de «{nombre}»"),
        )?),
    };
    let minimo = match mapa.get("minimum") {
        None | Some(Value::Null) => None,
        Some(Value::String(texto)) if texto.is_empty() => None,
        Some(valor) => Some(crate::decimal::numero(
            Some(valor),
            &format!("minimum de «{nombre}»"),
        )?),
    };
    Ok(Parte {
        nombre,
        peso,
        nota,
        minimo,
    })
}
