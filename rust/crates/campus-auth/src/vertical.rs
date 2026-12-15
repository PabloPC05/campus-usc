//! La lectura **vertical**: una asignatura autorizada del curso 2025/2026, de principio a fin.
//!
//! Este módulo es el eslabón que faltaba entre las tres piezas que ya existían y que nadie había
//! unido: el alcance escrito a mano ([`campus_core::alcance::Alcance`]), la sesión con su generación
//! ([`Gestor`]) y el transporte que habla con el Campus ([`TransporteCampus`]). No abre ninguna
//! costura nueva y no inventa un camino paralelo: compone las tres y contesta con un documento.
//!
//! # El orden, y por qué ese orden
//!
//! 1. **El alcance, antes que nada.** `course_id` tiene que estar declarado en la autorización que
//!    escribió una persona. Un curso que no está no se consulta **ni para comprobar que existe**: la
//!    petición no llega a la red.
//! 2. **La generación, antes y después.** La lectura entera va dentro de
//!    [`Gestor::con_sesion`](crate::sesion::Gestor::con_sesion), que captura la generación antes de
//!    empezar y la vuelve a mirar al terminar. Si alguien cerró sesión por el medio, la respuesta se
//!    descarta con [`ErrorLectura::GeneracionCambiada`] en vez de devolverse.
//! 3. **La identidad, con la primera petición.** `core_webservice_get_site_info` dice de quién es la
//!    credencial. Si la sesión guardada decía una cuenta y el Campus dice otra, se aborta.
//! 4. **El curso académico, observado y comparado.** La ficha del curso tiene que decir 2025/2026,
//!    que es lo que dice la autorización. Si no lo dice o no se puede leer, se aborta
//!    ([`FueraDeAlcance::CursoAcademicoNoVerificable`]): el año no se deduce.
//! 5. **El contenido.** Una sola lectura de `core_course_get_contents`, la misma que el oráculo sirve
//!    como `list_course_contents`, ya saneada por [`crate::contenidos`].
//!
//! # Lo que este módulo no hace
//!
//! * **No lee el llavero**: pide la credencial al gestor, que es quien sabe dónde está.
//! * **No escribe en el Campus**: solo invoca funciones de lectura, y el modo de escritura ni se
//!   construye aquí.
//! * **No hay caída a nada**: sin declaración, sin sesión o sin poder verificar el año, falla
//!   cerrado con un código estable. No hay una rama que devuelva datos de mentira «para que la
//!   pantalla tenga algo».
//! * **No imprime ni serializa una credencial**: el resultado lleva el `user_id`, el curso y el
//!   contenido, y nada del secreto.

use std::sync::Arc;

use serde_json::{Value, json};

use campus_core::alcance::{Alcance, CursoAcademico, FueraDeAlcance};

use crate::TransporteCampus;
use crate::TransporteError;
use crate::contenidos::{self, MAX_PAGINA};
use crate::ficheros::Referencias;
use crate::reloj::Reloj;
use crate::sesion::{ErrorSesion, Estado, Gestor, SesionAutorizada};

/// La función de Moodle con la que se lee la ficha de un curso por su identificador.
pub const FUNCION_CURSO: &str = "core_course_get_courses_by_field";

/// El campo de la ficha del curso que declara el año, cuando el sitio lo expone.
pub const CAMPO_CURSO_ACADEMICO: &str = "courseacademicyear";

/// Los campos de la ficha del curso donde se busca el año cuando no hay campo propio.
const CAMPOS_CON_EL_ANIO: [&str; 3] = ["fullname", "shortname", "idnumber"];

/// Lo que la interfaz necesita saber de una asignatura antes de pedir su contenido.
///
/// Se compone **sin red**: sale de la autorización escrita y del estado de la sesión, y nada más.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preflight {
    /// El identificador declarado.
    pub course_id: i64,
    /// El curso académico que declaró la autorización (`2025/2026`).
    pub curso_academico: String,
    /// Cómo se llama en la autorización, no en el Campus.
    pub etiqueta: String,
    /// Si hay una credencial guardada que se pueda intentar.
    pub sesion: bool,
    /// Si con lo que hay se puede pedir la lectura ahora mismo.
    pub listo: bool,
    /// Qué falta, en palabras, cuando no se puede. `None` cuando está listo.
    pub pendiente: Option<String>,
}

impl Preflight {
    /// El preflight como documento del contrato, sin secretos.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "course_id": self.course_id,
            "curso_academico": self.curso_academico,
            "etiqueta": self.etiqueta,
            "sesion": self.sesion,
            "listo": self.listo,
            "pendiente": self.pendiente,
        })
    }
}

/// Por qué una lectura vertical no se hizo o no se puede creer.
///
/// Todos los textos son fijos y sin datos del curso ni de la cuenta; el código es estable y es lo
/// que una interfaz compara.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorLectura {
    /// El curso no está en la autorización, o la autorización no dice el año que dice el Campus.
    FueraDeAlcance(FueraDeAlcance),
    /// No hay ninguna credencial guardada en este equipo.
    SinSesion,
    /// Había una y se revocó.
    Revocada,
    /// Había una y venció.
    Caducada,
    /// La sesión cambió mientras se leía: la respuesta es de una sesión cerrada y se descarta.
    GeneracionCambiada,
    /// La credencial está, pero el Campus la rechazó.
    CredencialRechazada,
    /// El llavero o el estado de la sesión no dejaron leer.
    Almacen(String),
    /// La respuesta del Campus no tiene la forma esperada.
    Protocolo(String),
    /// El transporte falló por otra razón.
    Transporte(TransporteError),
}

impl ErrorLectura {
    /// El código estable del contrato, sin datos y sin secretos.
    #[must_use]
    pub fn codigo(&self) -> &'static str {
        match self {
            Self::FueraDeAlcance(_) => "fuera_de_alcance",
            Self::SinSesion => "sin_sesion",
            Self::Revocada => "sesion_revocada",
            Self::Caducada => "sesion_caducada",
            Self::GeneracionCambiada => "generacion_cambiada",
            Self::CredencialRechazada => "credencial_rechazada",
            Self::Almacen(_) => "almacen",
            Self::Protocolo(_) => "protocolo",
            Self::Transporte(error) => codigo_del_transporte(error),
        }
    }

    /// Qué puede hacer la persona, en el vocabulario de acciones del resto del proyecto.
    #[must_use]
    pub fn accion(&self) -> &'static str {
        match self {
            Self::FueraDeAlcance(_) => "revisa_la_autorizacion_del_curso",
            Self::SinSesion | Self::Revocada => "consigue_una_credencial",
            Self::Caducada => "renueva_la_credencial",
            Self::GeneracionCambiada => "vuelve_a_pedir_la_lectura",
            Self::CredencialRechazada => "revisa_la_credencial",
            Self::Almacen(_) => "revisa_el_llavero",
            Self::Protocolo(_) => "revisa_la_respuesta_del_campus",
            Self::Transporte(_) => "revisa_la_conexion",
        }
    }

    /// El fallo como documento `{code, message, action}` del contrato.
    #[must_use]
    pub fn como_json(&self) -> Value {
        json!({
            "code": self.codigo(),
            "message": self.to_string(),
            "action": self.accion(),
        })
    }
}

impl std::fmt::Display for ErrorLectura {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FueraDeAlcance(error) => write!(formateador, "{error}"),
            Self::SinSesion => write!(
                formateador,
                "No hay ninguna credencial del Campus guardada en este equipo: la lectura no se ha \
                 intentado."
            ),
            Self::Revocada => write!(
                formateador,
                "La sesión de este equipo se revocó: no hay credencial que puedas prestar."
            ),
            Self::Caducada => write!(
                formateador,
                "La credencial guardada ha caducado: hay que conseguir otra antes de leer."
            ),
            Self::GeneracionCambiada => write!(
                formateador,
                "La sesión cambió mientras se leía, así que la respuesta es de una sesión cerrada y \
                 se ha descartado: vuelve a pedir la lectura."
            ),
            Self::CredencialRechazada => write!(
                formateador,
                "El Campus rechazó la credencial: o no vale, o no es de esta cuenta."
            ),
            Self::Almacen(detalle) => write!(formateador, "{detalle}"),
            Self::Protocolo(detalle) => write!(
                formateador,
                "La respuesta del Campus no tiene la forma esperada: {detalle}"
            ),
            Self::Transporte(error) => write!(formateador, "{error}"),
        }
    }
}

impl std::error::Error for ErrorLectura {}

/// El código estable de un fallo del transporte, sin inventar familias nuevas.
fn codigo_del_transporte(error: &TransporteError) -> &'static str {
    match error {
        TransporteError::SinSesion => "sin_sesion",
        TransporteError::CredencialRechazada => "credencial_rechazada",
        TransporteError::SesionCaducada => "sesion_caducada",
        TransporteError::IdentidadInvalida => "identidad_invalida",
        TransporteError::FuncionNoDisponible { .. } => "funcion_no_disponible",
        TransporteError::Protocolo(_) => "protocolo",
        TransporteError::DestinoNoPermitido => "destino_no_permitido",
        TransporteError::Configuracion(_) => "configuracion",
        TransporteError::Http { .. } => "http",
        TransporteError::Red => "red",
        TransporteError::RespuestaDemasiadoGrande => "respuesta_demasiado_grande",
    }
}

/// La lectura vertical de una asignatura autorizada.
pub struct LecturaVertical {
    transporte: Arc<dyn TransporteCampus>,
    alcance: Alcance,
    gestor: Arc<Gestor>,
    reloj: Arc<dyn Reloj>,
}

impl std::fmt::Debug for LecturaVertical {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("LecturaVertical")
            .field("declarados", &self.alcance.declaraciones().count())
            .field("curso_maximo", &self.alcance.maximo_autorizado())
            .finish_non_exhaustive()
    }
}

impl LecturaVertical {
    /// La lectura de un alcance, con el transporte y la sesión que se le den.
    #[must_use]
    pub fn nueva(
        transporte: Arc<dyn TransporteCampus>,
        alcance: Alcance,
        gestor: Arc<Gestor>,
        reloj: Arc<dyn Reloj>,
    ) -> Self {
        Self {
            transporte,
            alcance,
            gestor,
            reloj,
        }
    }

    /// El alcance con el que se construyó, para que la interfaz enseñe qué está declarado.
    #[must_use]
    pub fn alcance(&self) -> &Alcance {
        &self.alcance
    }

    /// Lo que la ventana necesita para enseñar la sección de lectura, sin red y sin secretos.
    ///
    /// Es lo que va dentro de `lectura` en el documento `state` del motor: cuántas asignaturas hay
    /// declaradas, cuál es el tope de curso académico, si hay credencial y qué falta si no la hay.
    #[must_use]
    pub fn resumen(&self) -> Value {
        let estado = self.gestor.estado();
        let sesion = estado == Estado::Conectada;
        let declarados = self.alcance.declaraciones().count();
        let pendiente = pendiente_para(declarados, &estado);
        let listo = sesion && declarados > 0;
        json!({
            "declarados": declarados,
            "curso_maximo": self.alcance.maximo_autorizado().map(|curso| curso.a_texto()),
            "sesion": sesion,
            "listo": listo,
            "pendiente": if listo { Value::Null } else { json!(pendiente) },
        })
    }

    /// El preflight de una asignatura: **nada de red**, solo la autorización y la sesión.
    ///
    /// # Errors
    ///
    /// [`ErrorLectura::FueraDeAlcance`] si el curso no está declarado o la autorización está vacía.
    pub fn preflight(&self, course_id: i64) -> Result<Preflight, ErrorLectura> {
        let declaracion = self
            .alcance
            .comprobar(course_id)
            .map_err(ErrorLectura::FueraDeAlcance)?;
        let estado = self.gestor.estado();
        let sesion = estado == Estado::Conectada;
        let pendiente = pendiente_para(1, &estado);
        Ok(Preflight {
            course_id,
            curso_academico: declaracion.curso_academico.a_texto(),
            etiqueta: declaracion.etiqueta.clone(),
            sesion,
            listo: sesion,
            pendiente: if sesion { None } else { Some(pendiente) },
        })
    }

    /// Lee el contenido de una asignatura autorizada, de principio a fin.
    ///
    /// # Errors
    ///
    /// [`ErrorLectura`]: el alcance antes que nada, después la sesión y su generación, después lo que
    /// conteste el Campus. Ninguno de los fallos lleva un secreto ni datos del curso.
    pub fn leer(&self, course_id: i64) -> Result<Value, ErrorLectura> {
        // La puerta del alcance va **antes** de cualquier otra cosa: ni una petición para un curso
        // que una persona no declaró.
        self.alcance
            .comprobar(course_id)
            .map_err(ErrorLectura::FueraDeAlcance)?;
        // `con_sesion` captura la generación, deja leer y la vuelve a mirar: una respuesta de una
        // sesión que ya no existe no se devuelve.
        self.gestor
            .con_sesion(|sesion| self.leer_con_sesion(course_id, sesion))
            .map_err(map_error_de_sesion)?
    }

    /// La lectura con la sesión ya capturada: identidad, ficha del curso y contenido.
    fn leer_con_sesion(
        &self,
        course_id: i64,
        sesion: &SesionAutorizada,
    ) -> Result<Value, ErrorLectura> {
        let cuenta_de_la_sesion = sesion.cuenta().map(|cuenta| cuenta.user_id);
        let identidad = self
            .transporte
            .identidad()
            .map_err(ErrorLectura::Transporte)?;
        if let Some(esperada) = cuenta_de_la_sesion
            && esperada != identidad.user_id
        {
            // La credencial guardada decía una cuenta y el Campus dice otra: es la sesión de otra
            // persona y no se lee con ella.
            return Err(ErrorLectura::CredencialRechazada);
        }
        let curso = self.curso_autorizado(course_id)?;
        // El reloj es el del resto del programa y la lectura solo lo usa para marcar las referencias
        // de recursos: se trunca a segundos enteros a propósito.
        #[allow(clippy::cast_possible_truncation)]
        let ahora = self.reloj.ahora() as i64;
        let contenido = contenidos::contenidos(
            self.transporte.as_ref(),
            course_id,
            None,
            0,
            MAX_PAGINA,
            &Referencias::de_proceso(),
            ahora,
        )
        .map_err(|error| ErrorLectura::Protocolo(error.mensaje()))?;
        Ok(json!({
            "course_id": course_id,
            "curso_academico": self
                .alcance
                .comprobar(course_id)
                .map(|declaracion| declaracion.curso_academico.a_texto())
                .unwrap_or_default(),
            "user_id": identidad.user_id,
            "metodo": sesion.metodo().map(crate::sesion::Metodo::como_texto),
            "curso": {
                "fullname": campo_de_texto(&curso, "fullname"),
                "shortname": campo_de_texto(&curso, "shortname"),
                "idnumber": campo_de_texto(&curso, "idnumber"),
            },
            "contenidos": contenido,
            "writes": { "enabled": false },
        }))
    }

    /// La ficha del curso, comprobada contra la autorización: un solo curso y el año que toca.
    fn curso_autorizado(&self, course_id: i64) -> Result<Value, ErrorLectura> {
        let argumentos = json!({ "field": "id", "value": course_id });
        let payload = self
            .transporte
            .invocar(FUNCION_CURSO, &argumentos)
            .map_err(ErrorLectura::Transporte)?;
        let cursos = payload
            .get("courses")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                ErrorLectura::Protocolo("la ficha del curso no trae una lista «courses»".to_owned())
            })?;
        let [curso] = cursos.as_slice() else {
            return Err(ErrorLectura::Protocolo(format!(
                "la ficha del curso trae {} cursos y se esperaba uno solo",
                cursos.len()
            )));
        };
        if curso.get("id").and_then(Value::as_i64) != Some(course_id) {
            return Err(ErrorLectura::Protocolo(
                "la ficha del curso no es del curso que se pidió".to_owned(),
            ));
        }
        let observado = curso_academico_observado(curso);
        self.alcance
            .comprobar_curso_academico(course_id, observado.as_deref())
            .map_err(ErrorLectura::FueraDeAlcance)?;
        Ok(curso.clone())
    }
}

/// El año que declara la ficha del curso: su campo propio o, si no lo hay, el que aparezca en sus
/// metadatos. Devuelve `None` cuando no hay ninguno, y entonces la lectura se aborta: no se supone.
#[must_use]
pub fn curso_academico_observado(curso: &Value) -> Option<String> {
    let declarado = curso
        .get(CAMPO_CURSO_ACADEMICO)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|texto| !texto.is_empty());
    if declarado.is_some() {
        return declarado.map(str::to_owned);
    }
    CAMPOS_CON_EL_ANIO.iter().find_map(|campo| {
        curso
            .get(*campo)
            .and_then(Value::as_str)
            .and_then(anio_en_texto)
    })
}

/// El primer curso académico que aparece escrito en un texto (`2025/2026`, `2025-26`, `2025 / 2026`).
///
/// Se hace a mano y no con una expresión regular porque este crate no arrastra una: son quince
/// líneas y el caso es uno.
#[must_use]
pub fn anio_en_texto(texto: &str) -> Option<String> {
    let caracteres: Vec<char> = texto.chars().collect();
    let mut inicio = 0;
    while inicio + 3 < caracteres.len() {
        if !caracteres[inicio..inicio + 4]
            .iter()
            .all(char::is_ascii_digit)
        {
            inicio += 1;
            continue;
        }
        let inicio_del_anio: u32 = caracteres[inicio..inicio + 4]
            .iter()
            .collect::<String>()
            .parse()
            .ok()?;
        if !(1900..=2999).contains(&inicio_del_anio) {
            inicio += 1;
            continue;
        }
        let mut siguiente = inicio + 4;
        while siguiente < caracteres.len() && caracteres[siguiente] == ' ' {
            siguiente += 1;
        }
        if siguiente >= caracteres.len() || !matches!(caracteres[siguiente], '/' | '-') {
            inicio += 1;
            continue;
        }
        siguiente += 1;
        while siguiente < caracteres.len() && caracteres[siguiente] == ' ' {
            siguiente += 1;
        }
        let resto = &caracteres[siguiente..];
        let digitos = resto
            .iter()
            .take_while(|caracter| caracter.is_ascii_digit())
            .count();
        if !(2..=4).contains(&digitos) {
            inicio += 1;
            continue;
        }
        let fin = siguiente + digitos;
        return Some(caracteres[inicio..fin].iter().collect::<String>());
    }
    None
}

/// El texto de un campo de la ficha, o `None` si no está.
fn campo_de_texto(curso: &Value, nombre: &str) -> Value {
    match curso.get(nombre).and_then(Value::as_str) {
        Some(texto) => json!(texto),
        None => Value::Null,
    }
}

/// Qué le falta a este equipo para poder leer, en una frase, a partir del estado de la sesión.
fn pendiente_para(declarados: usize, estado: &Estado) -> String {
    if declarados == 0 {
        return "No hay ninguna asignatura declarada en la autorización de alcance: no se lee nada."
            .to_owned();
    }
    match estado {
        Estado::Conectada => {
            "La sesión está guardada y la asignatura declarada: se puede leer.".to_owned()
        }
        Estado::Caducada => {
            "La sesión guardada ya no vale: hay que conseguir otra credencial antes de leer."
                .to_owned()
        }
        Estado::Revocada => {
            "La sesión de este equipo se revocó: hay que conseguir otra credencial.".to_owned()
        }
        Estado::Autorizando => {
            "Hay un intento de acceso en marcha: espera a que termine antes de leer.".to_owned()
        }
        Estado::Error { .. } => {
            "El último intento de acceso no terminó: no queda credencial que usar.".to_owned()
        }
        Estado::SinSesion => {
            "No hay ninguna credencial guardada en este equipo: consigue una antes de leer."
                .to_owned()
        }
    }
}

/// De un fallo del gestor a uno de la lectura, sin perder de qué se trataba.
fn map_error_de_sesion(error: ErrorSesion) -> ErrorLectura {
    match error {
        ErrorSesion::SinSesion => ErrorLectura::SinSesion,
        ErrorSesion::Revocada => ErrorLectura::Revocada,
        ErrorSesion::Caducada => ErrorLectura::Caducada,
        ErrorSesion::GeneracionCambiada => ErrorLectura::GeneracionCambiada,
        otro => ErrorLectura::Almacen(otro.to_string()),
    }
}

/// El año máximo que una autorización puede declarar en esta fase.
#[must_use]
pub fn curso_maximo_por_defecto() -> Option<CursoAcademico> {
    CursoAcademico::desde_texto("2025/2026").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_anio_en_texto_se_lee_en_las_formas_que_se_escriben() {
        assert_eq!(
            anio_en_texto("Matemáticas 2025/2026").as_deref(),
            Some("2025/2026")
        );
        assert_eq!(
            anio_en_texto("Materia 2025-26 aula 3").as_deref(),
            Some("2025-26")
        );
        assert_eq!(
            anio_en_texto("Grado 2025 / 2026").as_deref(),
            Some("2025 / 2026")
        );
        assert_eq!(anio_en_texto("Materia sin año"), None);
        assert_eq!(anio_en_texto("1799/1800"), None);
        assert_eq!(anio_en_texto("2025/"), None);
        assert_eq!(anio_en_texto("2025/12345"), None);
    }

    #[test]
    fn el_anio_de_la_ficha_usa_su_campo_y_si_no_esta_los_metadatos() {
        let con_campo =
            json!({"id": 1, "courseacademicyear": "2025/2026", "fullname": "Otra 2024/2025"});
        assert_eq!(
            curso_academico_observado(&con_campo).as_deref(),
            Some("2025/2026")
        );
        let sin_campo = json!({"id": 1, "fullname": "Otra 2024/2025", "shortname": "x"});
        assert_eq!(
            curso_academico_observado(&sin_campo).as_deref(),
            Some("2024/2025".to_owned()).as_deref()
        );
        let sin_nada = json!({"id": 1, "fullname": "Sin año"});
        assert_eq!(curso_academico_observado(&sin_nada), None);
    }

    #[test]
    fn los_codigos_de_error_son_estables_y_sin_datos() {
        let fuera = ErrorLectura::FueraDeAlcance(FueraDeAlcance::CursoNoDeclarado { course_id: 7 });
        assert_eq!(fuera.codigo(), "fuera_de_alcance");
        assert_eq!(fuera.accion(), "revisa_la_autorizacion_del_curso");
        let documento = fuera.como_json();
        assert_eq!(documento["code"], json!("fuera_de_alcance"));
        assert!(
            documento["message"]
                .as_str()
                .is_some_and(|texto| !texto.is_empty())
        );
        assert_eq!(ErrorLectura::SinSesion.codigo(), "sin_sesion");
        assert_eq!(
            ErrorLectura::Transporte(TransporteError::Red).codigo(),
            "red"
        );
        assert_eq!(
            ErrorLectura::GeneracionCambiada.codigo(),
            "generacion_cambiada"
        );
    }

    #[test]
    fn el_curso_maximo_por_defecto_es_el_curso_pasado() {
        assert_eq!(
            curso_maximo_por_defecto().map(|curso| curso.a_texto()),
            Some("2025/2026".to_owned())
        );
    }
}
