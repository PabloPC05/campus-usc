//! Presentación: convertir las respuestas en algo que se pueda leer.
//!
//! Este crate **no** trae un toolkit gráfico y no lo va a traer en el piloto. Lo que trae es la
//! costura que una ventana necesitará: dado el JSON de una herramienta, unas filas con nombre,
//! valor y aviso, sin `println!` y sin colores. La terminal de `campus-cli` pinta esas filas;
//! una ventana futura (Tauri, egui, lo que sea) pintará las mismas.
//!
//! La razón de separarlo ahora y no después es que el piloto tiene que demostrar que la
//! distribución gráfica es posible sin arrastrar el dominio: si la presentación necesitara el
//! transporte o el SDK, esa frontera ya estaría rota en la fase 1.
//!
//! El módulo [`correo`] va por el mismo camino: el estado del motor de correo y la pantalla de
//! acceso, con una regla propia que no tiene el resto del crate —una fila nunca rellena un hueco;
//! si el JSON no trae el dato, dice «no configurado»—.

#![forbid(unsafe_code)]

pub mod correo;

use serde_json::Value;

/// Una fila de una tabla de presentación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fila {
    /// La etiqueta de la izquierda.
    pub etiqueta: String,
    /// El valor de la derecha, ya formateado.
    pub valor: String,
    /// Un aviso opcional que la interfaz puede destacar.
    pub aviso: Option<String>,
}

/// Un bloque de presentación: un título y sus filas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bloque {
    /// El título del bloque.
    pub titulo: String,
    /// Las filas, en orden.
    pub filas: Vec<Fila>,
}

impl Bloque {
    fn nuevo(titulo: impl Into<String>) -> Self {
        Self {
            titulo: titulo.into(),
            filas: Vec::new(),
        }
    }

    fn con(mut self, etiqueta: impl Into<String>, valor: impl Into<String>) -> Self {
        self.filas.push(Fila {
            etiqueta: etiqueta.into(),
            valor: valor.into(),
            aviso: None,
        });
        self
    }

    /// El bloque como texto de terminal, una fila por línea.
    #[must_use]
    pub fn texto(&self) -> String {
        let mut lineas = vec![self.titulo.clone()];
        for fila in &self.filas {
            let linea = format!("  {}: {}", fila.etiqueta, fila.valor);
            match &fila.aviso {
                Some(aviso) => lineas.push(format!("{linea}  ({aviso})")),
                None => lineas.push(linea),
            }
        }
        lineas.join("\n")
    }
}

/// El resumen de `list_courses`, ya como bloques.
#[must_use]
pub fn cursos(valor: &Value) -> Vec<Bloque> {
    let Some(cursos) = valor.as_array() else {
        return Vec::new();
    };
    cursos
        .iter()
        .map(|curso| {
            Bloque::nuevo(texto(curso, "full_name"))
                .con("id", numero(curso, "id"))
                .con("código", texto(curso, "short_name"))
                .con("desde", texto(curso, "start_at"))
                .con("hasta", texto(curso, "end_at"))
        })
        .collect()
}

/// El resumen de `list_pending_work`, ya como bloques.
#[must_use]
pub fn pendientes(valor: &Value) -> Vec<Bloque> {
    let Some(eventos) = valor.as_array() else {
        return Vec::new();
    };
    eventos
        .iter()
        .map(|evento| {
            let mut bloque = Bloque::nuevo(texto(evento, "name"))
                .con("materia", texto(evento, "course_name"))
                .con("cuándo", texto(evento, "starts_at"))
                .con("tiempo", texto(evento, "time_left"));
            if evento
                .get("description_truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                bloque.filas.push(Fila {
                    etiqueta: "descripción".to_owned(),
                    valor: "recortada".to_owned(),
                    aviso: Some("el texto completo está en el Campus".to_owned()),
                });
            }
            bloque
        })
        .collect()
}

/// El resumen de `get_my_grades`, ya como bloques: una fila por curso con nota.
#[must_use]
pub fn notas(valor: &Value) -> Vec<Bloque> {
    let mut salida = Vec::new();
    let cursos = valor
        .get("result")
        .and_then(|resultado| resultado.get("grades"))
        .and_then(Value::as_array);
    if let Some(cursos) = cursos {
        let mut bloque = Bloque::nuevo("Calificaciones por materia");
        for curso in cursos {
            let codigo = texto(curso, "courseidnumber");
            let nota = texto(curso, "grade");
            bloque.filas.push(Fila {
                etiqueta: if codigo.is_empty() {
                    numero(curso, "courseid")
                } else {
                    codigo
                },
                valor: nota,
                aviso: None,
            });
        }
        salida.push(bloque);
    }
    let elementos = valor
        .get("result")
        .and_then(|resultado| resultado.get("usergrades"))
        .and_then(|usuario| usuario.get(0))
        .and_then(|usuario| usuario.get("gradeitems"))
        .and_then(Value::as_array);
    if let Some(elementos) = elementos {
        let mut bloque = Bloque::nuevo("Elementos de calificación");
        for elemento in elementos {
            bloque.filas.push(Fila {
                etiqueta: texto(elemento, "itemname"),
                valor: texto(elemento, "gradeformatted"),
                aviso: None,
            });
        }
        salida.push(bloque);
    }
    salida
}

/// El resumen de `simulate_grade`: los números y el aviso, nunca la palabra «aprobado».
#[must_use]
pub fn simulacion(valor: &Value) -> Vec<Bloque> {
    let mut resumen = Bloque::nuevo("Media ponderada")
        .con("puntos", numero(valor, "puntos_con_nota"))
        .con("máxima posible", numero(valor, "maxima"))
        .con("necesaria", numero(valor, "necesaria"))
        .con("estado", texto(valor, "estado"));
    let mut partes = Bloque::nuevo("Partes");
    if let Some(lista) = valor.get("partes").and_then(Value::as_array) {
        for parte in lista {
            partes.filas.push(Fila {
                etiqueta: texto(parte, "nombre"),
                valor: format!(
                    "peso {} · nota {}",
                    numero(parte, "peso"),
                    numero(parte, "nota")
                ),
                aviso: parte
                    .get("pendiente")
                    .and_then(Value::as_bool)
                    .filter(|pendiente| *pendiente)
                    .map(|_| "pendiente".to_owned()),
            });
        }
    }
    resumen.filas.push(Fila {
        etiqueta: "aviso".to_owned(),
        valor: texto(valor, "aviso"),
        aviso: None,
    });
    vec![resumen, partes]
}

fn texto(valor: &Value, clave: &str) -> String {
    match valor.get(clave) {
        Some(Value::String(texto)) => texto.clone(),
        Some(Value::Null) | None => String::new(),
        Some(otro) => otro.to_string(),
    }
}

fn numero(valor: &Value, clave: &str) -> String {
    match valor.get(clave) {
        Some(Value::Null) | None => "–".to_owned(),
        Some(otro) => otro.to_string(),
    }
}
