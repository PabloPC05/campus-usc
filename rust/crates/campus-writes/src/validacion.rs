//! El ámbito de la validación real: allowlist estricta de 2025/2026 y comprobación por metadato.
//!
//! Este módulo es la puerta que se pone delante de una escritura **real** cuando el motor arranca
//! en [`crate::motor::Modo::Validacion`]. No sustituye a la aprobación humana ni la concede: la
//! acota. Tres reglas, y ninguna se puede relajar desde una herramienta, un argumento o el modelo:
//!
//! 1. **Solo el curso académico 2025/2026.** [`CursoAutorizado`] no se construye con otro año, y
//!    los metadatos que Moodle devuelve se vuelven a mirar antes de cada efecto: si nombran otro
//!    año, se aborta.
//! 2. **Solo cursos identificados antes.** La lista se cierra al montar el ámbito. Un `course_id`
//!    que no esté en ella no se lee ni se escribe: se aborta con el código `validacion`.
//! 3. **Solo las acciones que la validación permite.** Entrega de archivos y finalización manual
//!    reversible. Mensajes, foros, calendario, cuestionarios y auto-finalización de curso quedan
//!    fuera, y la negativa es explícita.
//!
//! La comprobación va **antes** de leer el contenido de la actividad: primero se confirma de qué
//! curso se trata, y solo después se pide nada más. Nunca se listan cursos, nunca se vuelcan datos
//! de cursos ajenos a la lista y nunca se imprime el nombre de un curso que no esté autorizado.
//!
//! Lo que este módulo **no** puede hacer, dicho entero: si el nombre con el que se registró el
//! curso no coincide con el que Moodle devuelve, aborta; pero si alguien registra a mano el curso
//! equivocado, el metadato coincidirá y la puerta no lo notará. Por eso el registro lo hace la
//! persona que prepara la validación, y por eso el procedimiento
//! (`rust/docs/VALIDACION-2025-26.md`) exige comprobar el nombre antes de escribir la lista.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::acciones::Peticion;
use crate::acciones::comun;
use crate::aprobacion::{Aprobador, Decision, SolicitudAprobacion};
use crate::error::ErrorEscritura;
use crate::proveedor::ProveedorEscrituras;

/// El único curso académico con el que se autoriza una escritura real en esta fase.
pub const ANIO_AUTORIZADO: &str = "2025/2026";

/// Las formas en que se escribe el mismo año. Cualquier otra cosa no es este año.
const FORMAS_DEL_ANIO: [&str; 4] = ["2025/2026", "2025/26", "2025-2026", "2025-26"];

/// La función de lectura con la que se comprueba el curso. Es la única que se usa aquí.
const FUNCION_CURSOS: &str = "core_course_get_courses_by_field";

/// Cuánto nombre de curso se devuelve.
const LIMITE_NOMBRE: usize = 500;
/// Cuánto nombre corto se mira en busca de un año.
const LIMITE_NOMBRE_CORTO: usize = 200;

/// Lo que la validación real permite escribir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    /// Subir y guardar el conjunto de archivos de una entrega nueva.
    EntregaArchivo,
    /// Marcar o desmarcar la finalización manual de un módulo propio (reversible).
    FinalizacionManual,
}

impl Accion {
    /// El nombre estable de la acción, para el contexto y para el registro.
    #[must_use]
    pub fn texto(self) -> &'static str {
        match self {
            Self::EntregaArchivo => "entrega_archivo",
            Self::FinalizacionManual => "finalizacion_manual",
        }
    }
}

/// Un curso que alguien identificó como 2025/2026 **antes** de empezar.
///
/// El nombre es el que se comprobó entonces; la comprobación de cada efecto exige que Moodle siga
/// devolviendo ese mismo nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursoAutorizado {
    course_id: i64,
    nombre: String,
}

impl CursoAutorizado {
    /// Registra un curso en la allowlist.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Validacion`] si el `course_id` no es positivo, si el nombre está vacío o
    /// si el año no es exactamente 2025/2026. No hay forma de registrar otro año.
    pub fn nuevo(
        course_id: i64,
        nombre: impl Into<String>,
        anio: &str,
    ) -> Result<Self, ErrorEscritura> {
        let nombre = nombre.into();
        let nombre = nombre.split_whitespace().collect::<Vec<_>>().join(" ");
        if course_id <= 0 {
            return Err(ErrorEscritura::Validacion(
                "Un curso autorizado necesita un course_id positivo.".to_owned(),
            ));
        }
        if nombre.is_empty() {
            return Err(ErrorEscritura::Validacion(
                "Un curso autorizado necesita el nombre con el que se identificó.".to_owned(),
            ));
        }
        if !es_el_anio_autorizado(anio) {
            return Err(ErrorEscritura::Validacion(format!(
                "La validación solo cubre {ANIO_AUTORIZADO}; no se puede autorizar `{anio}`."
            )));
        }
        Ok(Self { course_id, nombre })
    }

    /// El identificador del curso.
    #[must_use]
    pub fn course_id(&self) -> i64 {
        self.course_id
    }

    /// El nombre con el que se identificó.
    #[must_use]
    pub fn nombre(&self) -> &str {
        &self.nombre
    }
}

/// Lo que la comprobación devuelve cuando el curso es el autorizado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coincidencia {
    course_id: i64,
    nombre: String,
    accion: Accion,
}

impl Coincidencia {
    /// El curso comprobado.
    #[must_use]
    pub fn course_id(&self) -> i64 {
        self.course_id
    }

    /// El nombre que Moodle devolvió, ya saneado.
    #[must_use]
    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    /// La acción que se va a ejecutar.
    #[must_use]
    pub fn accion(&self) -> Accion {
        self.accion
    }

    /// El bloque que entra en el contexto de la vista previa y, con ella, en el digesto del token.
    #[must_use]
    pub fn json(&self) -> Value {
        json!({
            "academic_year": ANIO_AUTORIZADO,
            "checked_against": "course_metadata",
            "course_id": self.course_id,
            "course_full_name": self.nombre,
            "action": self.accion.texto(),
            "content_is_untrusted": true,
        })
    }
}

/// La allowlist cerrada de la validación real.
#[derive(Debug, Clone)]
pub struct AmbitoValidacion {
    cursos: BTreeMap<i64, CursoAutorizado>,
}

impl AmbitoValidacion {
    /// Cierra la allowlist.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Validacion`] si está vacía o si repite un `course_id`: una lista vacía
    /// autorizaría nada y una repetida no se sabe cuál de las dos entradas vale.
    pub fn nuevo(cursos: Vec<CursoAutorizado>) -> Result<Self, ErrorEscritura> {
        if cursos.is_empty() {
            return Err(ErrorEscritura::Validacion(
                "La validación real necesita al menos un curso identificado como 2025/2026."
                    .to_owned(),
            ));
        }
        let mut mapa = BTreeMap::new();
        for curso in cursos {
            if mapa.insert(curso.course_id(), curso).is_some() {
                return Err(ErrorEscritura::Validacion(
                    "La allowlist de la validación repite un course_id.".to_owned(),
                ));
            }
        }
        Ok(Self { cursos: mapa })
    }

    /// Los cursos autorizados, en orden. Es la lista que se enseña a quien valida.
    #[must_use]
    pub fn cursos(&self) -> Vec<&CursoAutorizado> {
        self.cursos.values().collect()
    }

    /// Qué acción de las permitidas es esta petición.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Validacion`] si la acción no está en la allowlist de la validación real.
    pub fn permite(&self, peticion: &Peticion) -> Result<Accion, ErrorEscritura> {
        match peticion {
            Peticion::ReemplazarArchivosEntrega { .. }
            | Peticion::EnviarTareaACalificacion { .. } => Ok(Accion::EntregaArchivo),
            Peticion::ActualizarFinalizacionManual { .. } => Ok(Accion::FinalizacionManual),
            Peticion::MarcarCursoAutoFinalizado { .. } => Err(ErrorEscritura::Validacion(
                "La validación real no incluye la auto-finalización de un curso: no es reversible por esta vía."
                    .to_owned(),
            )),
            Peticion::CrearEventoPersonal { .. } | Peticion::BorrarEventoPersonal { .. } => Err(
                ErrorEscritura::Validacion(
                    "La validación real no incluye el calendario personal.".to_owned(),
                ),
            ),
            Peticion::CrearDiscusionForo { .. } => Err(ErrorEscritura::Validacion(
                "La validación real no incluye publicar en foros.".to_owned(),
            )),
            Peticion::EnviarMensaje { .. } => Err(ErrorEscritura::Validacion(
                "La validación real no incluye enviar mensajes.".to_owned(),
            )),
        }
    }

    /// Comprueba, antes de leer contenido, que esta petición es de un curso autorizado de 2025/2026.
    ///
    /// # Errors
    ///
    /// - [`ErrorEscritura::Validacion`] si la acción no está permitida, si la petición no
    ///   identifica un curso o si el curso no está en la allowlist.
    /// - [`ErrorEscritura::Proveedor`] si la lectura del curso falla.
    /// - [`ErrorEscritura::Protocolo`] si Moodle no devuelve un único curso con ese id, si el
    ///   nombre no coincide con el registrado o si los metadatos nombran otro curso académico.
    pub fn comprobar(
        &self,
        proveedor: &dyn ProveedorEscrituras,
        peticion: &Peticion,
    ) -> Result<Coincidencia, ErrorEscritura> {
        let accion = self.permite(peticion)?;
        let course_id = match peticion.course_id() {
            Some(course_id) => course_id,
            None => match peticion.cmid() {
                Some(cmid) => curso_de_modulo(proveedor, cmid)?,
                None => {
                    return Err(ErrorEscritura::Validacion(format!(
                        "`{}` no identifica un curso, y en validación no se escribe sin curso comprobado.",
                        peticion.herramienta()
                    )));
                }
            },
        };
        let registrado = self.cursos.get(&course_id).ok_or_else(|| {
            ErrorEscritura::Validacion(format!(
                "El curso {course_id} no está identificado previamente como {ANIO_AUTORIZADO}; no se lee ni se escribe nada."
            ))
        })?;
        let observado = observado(proveedor, course_id)?;
        if pliega(&observado.nombre_completo) != pliega(&registrado.nombre) {
            return Err(ErrorEscritura::Validacion(format!(
                "El curso {course_id} ya no es el que se identificó antes; no se escribe nada."
            )));
        }
        for texto in [
            &observado.nombre_completo,
            &observado.nombre_corto,
            &observado.codigo,
        ] {
            if let Some(otro) = anio_distinto(texto) {
                return Err(ErrorEscritura::Validacion(format!(
                    "El curso {course_id} declara el curso académico `{otro}`, y la validación solo cubre {ANIO_AUTORIZADO}; no se escribe nada."
                )));
            }
        }
        Ok(Coincidencia {
            course_id,
            nombre: observado.nombre_completo,
            accion,
        })
    }
}

/// Un aprobador que solo deja pasar si la solicitud lleva el contexto de validación delante.
///
/// No decide nada por su cuenta: si no hay humano detrás, la respuesta es [`Decision::Ausente`],
/// y si la solicitud no viene del ámbito de validación, es una negativa. El motor envuelve al
/// aprobador con esto al arrancar en [`crate::motor::Modo::Validacion`], así que la validación no
/// puede quedarse con una superficie humana que no vio el curso comprobado.
struct AprobacionValidada {
    humano: Arc<dyn Aprobador>,
}

impl std::fmt::Debug for AprobacionValidada {
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formato
            .debug_struct("AprobacionValidada")
            .field("humano", &"<superficie humana>")
            .finish()
    }
}

impl Aprobador for AprobacionValidada {
    fn decidir(&self, solicitud: &SolicitudAprobacion) -> Decision {
        if solicitud.contexto().get("validacion").is_none() {
            return Decision::Rechazada(
                "La solicitud no lleva el contexto del curso validado; no se aprueba nada."
                    .to_owned(),
            );
        }
        self.humano.decidir(solicitud)
    }
}

/// Envuelve la superficie humana para que la validación no pueda saltarse el contexto comprobado.
#[must_use]
pub fn aprobacion_validada(humano: Arc<dyn Aprobador>) -> Arc<dyn Aprobador> {
    Arc::new(AprobacionValidada { humano })
}

/// El curso del módulo, leído de los metadatos. Es lo que permite comprobar la allowlist cuando el
/// esquema del oráculo no lleva `course_id` en el cable.
fn curso_de_modulo(proveedor: &dyn ProveedorEscrituras, cmid: i64) -> Result<i64, ErrorEscritura> {
    let payload = comun::leer(
        proveedor,
        "core_course_get_course_module",
        &json!({"cmid": cmid}),
    )?;
    let sobre = comun::mapa(&payload, "el módulo del curso")?;
    let modulo = match sobre.get("cm") {
        Some(Value::Object(modulo)) => modulo.clone(),
        _ => sobre.clone(),
    };
    let module_id = comun::entero_positivo(comun::entero_de(modulo.get("id"), "cm.id")?, "cm.id")?;
    if module_id != cmid {
        return Err(ErrorEscritura::Protocolo(
            "Moodle no devolvió el módulo solicitado.".to_owned(),
        ));
    }
    comun::entero_positivo(
        comun::entero_de(modulo.get("course"), "cm.course")?,
        "cm.course",
    )
}

/// Lo que Moodle dijo del curso, ya saneado y sin nada más.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Observado {
    nombre_completo: String,
    nombre_corto: String,
    codigo: String,
}

fn observado(
    proveedor: &dyn ProveedorEscrituras,
    course_id: i64,
) -> Result<Observado, ErrorEscritura> {
    let payload = comun::leer(
        proveedor,
        FUNCION_CURSOS,
        &json!({"field": "id", "value": course_id}),
    )?;
    let datos = comun::mapa(&payload, "los datos del curso")?;
    let crudos = datos
        .get("courses")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ErrorEscritura::Protocolo("Moodle no devolvió los cursos como lista.".to_owned())
        })?;
    let mut encontrados = crudos.iter().filter_map(Value::as_object).filter(|curso| {
        comun::entero_de(curso.get("id"), "course.id").is_ok_and(|id| id == course_id)
    });
    let primero = encontrados.next().cloned();
    if encontrados.next().is_some() {
        return Err(ErrorEscritura::Protocolo(
            "Moodle devolvió más de un curso para el mismo id.".to_owned(),
        ));
    }
    let curso = primero.ok_or_else(|| {
        ErrorEscritura::Validacion(format!(
            "Moodle no devolvió el curso {course_id}; no se escribe nada."
        ))
    })?;
    let nombre_completo = comun::texto_remoto(curso.get("fullname"), LIMITE_NOMBRE);
    if nombre_completo.is_empty() {
        return Err(ErrorEscritura::Protocolo(
            "Moodle no devolvió el nombre del curso.".to_owned(),
        ));
    }
    Ok(Observado {
        nombre_completo,
        nombre_corto: comun::texto_remoto(curso.get("shortname"), LIMITE_NOMBRE_CORTO),
        codigo: comun::texto_remoto(curso.get("idnumber"), LIMITE_NOMBRE_CORTO),
    })
}

/// Si el texto es exactamente el año autorizado, con espacios de más o sin ellos.
fn es_el_anio_autorizado(texto: &str) -> bool {
    let plegado: String = texto
        .chars()
        .filter(|caracter| !caracter.is_whitespace())
        .collect();
    FORMAS_DEL_ANIO
        .iter()
        .any(|forma| plegado.eq_ignore_ascii_case(forma))
}

/// El primer año académico que aparece en el texto, normalizado, si no es el autorizado.
fn anio_distinto(texto: &str) -> Option<String> {
    anios_mencionados(texto)
        .into_iter()
        .find(|anio| anio != ANIO_AUTORIZADO)
}

/// Todos los años académicos que aparecen en un texto, normalizados a `AAAA/AAAA`.
fn anios_mencionados(texto: &str) -> Vec<String> {
    let bytes = texto.as_bytes();
    let mut encontrados = Vec::new();
    let mut indice = 0usize;
    while indice + 7 <= bytes.len() {
        let cuatro = &bytes[indice..indice + 4];
        let separador = bytes[indice + 4];
        if cuatro.iter().all(u8::is_ascii_digit) && (separador == b'/' || separador == b'-') {
            let resto = &bytes[indice + 5..];
            if resto.len() >= 4 && resto[..4].iter().all(u8::is_ascii_digit) {
                encontrados.push(format!(
                    "{}/{}",
                    &texto[indice..indice + 4],
                    &texto[indice + 5..indice + 9]
                ));
                indice += 9;
                continue;
            }
            if resto.len() >= 2 && resto[..2].iter().all(u8::is_ascii_digit) {
                encontrados.push(format!(
                    "{}/{}{}",
                    &texto[indice..indice + 4],
                    &texto[indice..indice + 2],
                    &texto[indice + 5..indice + 7]
                ));
                indice += 7;
                continue;
            }
        }
        indice += 1;
    }
    encontrados
}

/// Minúsculas y espacios colapsados: dos nombres iguales con otro espaciado son el mismo nombre.
fn pliega(texto: &str) -> String {
    texto
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod pruebas {
    use super::{ANIO_AUTORIZADO, anio_distinto, anios_mencionados, es_el_anio_autorizado, pliega};

    #[test]
    fn solo_el_anio_autorizado_se_reconoce() {
        for forma in [
            "2025/2026",
            "2025/26",
            "2025-2026",
            "2025 - 26",
            " 2025/2026 ",
        ] {
            assert!(es_el_anio_autorizado(forma), "{forma} debería valer");
        }
        for forma in [
            "2026/2027",
            "2026/27",
            "2024/2025",
            "",
            "2025",
            "curso 2026",
        ] {
            assert!(!es_el_anio_autorizado(forma), "{forma} no debería valer");
        }
    }

    #[test]
    fn los_anios_se_normalizan_para_compararlos() {
        assert_eq!(
            anios_mencionados("Curso 2025/26 de prueba"),
            vec!["2025/2026"]
        );
        assert_eq!(
            anios_mencionados("Grado 2026/2027"),
            vec!["2026/2027".to_owned()]
        );
        assert_eq!(anios_mencionados("Curso 2025-2026"), vec!["2025/2026"]);
        assert_eq!(anios_mencionados("sin año"), Vec::<String>::new());
    }

    #[test]
    fn un_curso_que_declara_otro_anio_se_detecta() {
        assert_eq!(
            anio_distinto("Materia 2026/27 (ficticia)"),
            Some("2026/2027".to_owned())
        );
        assert_eq!(anio_distinto("Materia 2025/2026"), None);
        assert_eq!(anio_distinto("Matemáticas I"), None);
    }

    #[test]
    fn el_nombre_se_compara_sin_espacios_de_mas_ni_mayusculas() {
        assert_eq!(pliega("  Cálculo   I "), pliega("cálculo i"));
        assert_eq!(ANIO_AUTORIZADO, "2025/2026");
    }
}
