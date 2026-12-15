//! El alcance de una lectura real: qué cursos están declarados, quién lo declaró y qué se rechaza.
//!
//! Este módulo existe porque una prueba contra el Campus de verdad no puede decidir por su cuenta
//! qué curso es «el pasado». **La clasificación no se deduce de los datos**: la lista de cursos
//! autorizados la escribe una persona, con el identificador y el curso académico delante, y el
//! código solo comprueba pertenencia. Nada de aquí llama al Campus ni pide el catálogo de
//! matrículas para averiguar qué cursos hay: si un identificador no está en la lista, está fuera,
//! y si no se puede comprobar el curso académico de un curso declarado, se aborta.
//!
//! ## Las tres reglas
//!
//! 1. **Lista explícita.** Solo se lee un curso cuyo `course_id` aparezca en la declaración. Un
//!    `course_id` fuera de la lista no se consulta ni para comprobar si existe.
//! 2. **Curso académico declarado, no deducido.** Cada declaración dice a qué curso académico
//!    pertenece, y la declaración entera se rechaza al cargarla si ese curso está por encima del
//!    máximo autorizado. Así un fichero con `2026/2027` no se puede cargar «por error».
//! 3. **Sin verificación, no hay lectura.** Cuando una lectura devuelve el curso académico
//!    observado, se compara con el declarado; si no cuadra o no se puede leer, se aborta. El
//!    observado sirve para confirmar, nunca para decidir.
//!
//! En modo sintético ([`Alcance::vacio`]) no hay declaraciones y este módulo no se usa: las
//! pruebas del piloto siguen corriendo contra los fixtures compilados sin tocar nada de esto.

use std::collections::BTreeMap;
use std::fmt;

/// Un curso académico de la USC, escrito como `2025/2026`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CursoAcademico {
    inicio: u16,
}

impl CursoAcademico {
    /// Lee `2025/2026`, `2025-2026` o `2025/26`.
    ///
    /// # Errors
    ///
    /// [`ErrorAlcance::CursoAcademicoIlegible`] si no tiene la forma de un curso académico o si
    /// los dos años no son consecutivos.
    pub fn desde_texto(texto: &str) -> Result<Self, ErrorAlcance> {
        let limpio = texto.trim();
        let ilegible = || ErrorAlcance::CursoAcademicoIlegible {
            texto: limpio.to_owned(),
        };
        let (inicio, fin) = limpio.split_once(['/', '-']).ok_or_else(ilegible)?;
        let inicio: u16 = inicio.trim().parse().map_err(|_| ilegible())?;
        let fin: u16 = fin.trim().parse().map_err(|_| ilegible())?;
        let fin = if fin < 100 { 2000 + fin } else { fin };
        if fin != inicio.saturating_add(1) {
            return Err(ilegible());
        }
        if !(1900..=2999).contains(&inicio) {
            return Err(ilegible());
        }
        Ok(Self { inicio })
    }

    /// El año en que empieza: 2025 para `2025/2026`.
    #[must_use]
    pub fn inicio(&self) -> u16 {
        self.inicio
    }

    /// El año en que termina: 2026 para `2025/2026`.
    #[must_use]
    pub fn fin(&self) -> u16 {
        self.inicio.saturating_add(1)
    }

    /// `2025/2026`.
    #[must_use]
    pub fn a_texto(&self) -> String {
        format!("{}/{}", self.inicio, self.fin())
    }
}

impl fmt::Display for CursoAcademico {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.a_texto())
    }
}

/// Lo que una persona autorizó por escrito para un `course_id`.
///
/// La `etiqueta` es texto de la autorización —«asignatura A del curso pasado»—, no un dato leído
/// del curso: el nombre real de una asignatura no hace falta para saber si está autorizada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaracion {
    /// El identificador de Moodle, escrito a mano en la autorización.
    pub course_id: i64,
    /// El curso académico al que pertenece, declarado también a mano.
    pub curso_academico: CursoAcademico,
    /// Cómo se llama en la autorización.
    pub etiqueta: String,
}

/// Por qué una lectura queda fuera del alcance autorizado.
///
/// Los textos evitan cualquier dato del curso: el identificador es el de la lista, y el resto sale
/// de la autorización o de la comparación, nunca del contenido leído.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FueraDeAlcance {
    /// No hay ninguna declaración cargada.
    SinDeclaraciones,
    /// El curso no está en la lista, así que no se consulta ni para comprobar que existe.
    CursoNoDeclarado {
        /// El identificador que se pidió leer.
        course_id: i64,
    },
    /// La lectura pedía «todos los cursos» y leería el curso que está en marcha.
    ListaSinCursos,
    /// La lectura no dice a qué curso pertenece.
    CursoAcademicoNoVerificable {
        /// El identificador declarado.
        course_id: i64,
    },
    /// La lectura dice un curso académico distinto del declarado.
    CursoAcademicoDistinto {
        /// El identificador declarado.
        course_id: i64,
        /// Lo que dice la autorización.
        declarado: CursoAcademico,
        /// Lo que dice la lectura.
        observado: String,
    },
    /// La autorización fija un tope de curso académico que esta fase no admite.
    ///
    /// El tope lo declara el propio fichero, así que por sí solo no acota nada: un fichero que se
    /// declare `2026/2027` cumpliría su propia regla. Quien carga la autorización dice cuál es el
    /// máximo que **soporta** el programa, y esta comprobación es la que impide que un fichero suba
    /// ese límite por su cuenta.
    MaximoNoSoportado {
        /// El tope que declara el fichero.
        declarado: CursoAcademico,
        /// El tope que admite esta fase.
        soportado: CursoAcademico,
    },
}

impl fmt::Display for FueraDeAlcance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SinDeclaraciones => {
                write!(
                    formatter,
                    "no hay ningún curso declarado para validar: no se lee nada"
                )
            }
            Self::CursoNoDeclarado { course_id } => {
                write!(
                    formatter,
                    "el curso {course_id} no está declarado para la validación"
                )
            }
            Self::ListaSinCursos => write!(
                formatter,
                "la lectura no dice qué cursos: sin cursos declarados no se lee nada"
            ),
            Self::CursoAcademicoNoVerificable { course_id } => write!(
                formatter,
                "la lectura del curso {course_id} no declara el curso académico y no se puede validar"
            ),
            Self::CursoAcademicoDistinto {
                course_id,
                declarado,
                observado,
            } => write!(
                formatter,
                "el curso {course_id} dice ser {observado} y la autorización dice {declarado}: no se lee"
            ),
            Self::MaximoNoSoportado {
                declarado,
                soportado,
            } => write!(
                formatter,
                "la autorización fija {declarado} como curso máximo y esta fase solo admite {soportado}"
            ),
        }
    }
}

impl std::error::Error for FueraDeAlcance {}

/// Por qué no se pudo cargar una autorización.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorAlcance {
    /// El fichero no es JSON o no tiene la forma esperada.
    Forma {
        /// Qué falta o qué sobra, sin volcar el fichero.
        motivo: String,
    },
    /// Un curso académico no se puede leer.
    CursoAcademicoIlegible {
        /// El texto tal y como venía.
        texto: String,
    },
    /// La autorización incluye un curso académico que no está autorizado.
    CursoAcademicoNoAutorizado {
        /// El identificador declarado.
        course_id: i64,
        /// Lo que declara el fichero.
        declarado: CursoAcademico,
        /// El tope que fija la propia autorización.
        maximo: CursoAcademico,
    },
    /// Un mismo curso aparece dos veces con cursos académicos distintos.
    DeclaracionRepetida {
        /// El identificador repetido.
        course_id: i64,
    },
    /// El fichero no dice qué curso académico es el máximo autorizado.
    SinMaximoAutorizado,
}

impl fmt::Display for ErrorAlcance {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forma { motivo } => write!(
                formatter,
                "la autorización de alcance no es válida: {motivo}"
            ),
            Self::CursoAcademicoIlegible { texto } => write!(
                formatter,
                "«{texto}» no es un curso académico (se espera, por ejemplo, 2025/2026)"
            ),
            Self::CursoAcademicoNoAutorizado {
                course_id,
                declarado,
                maximo,
            } => write!(
                formatter,
                "el curso {course_id} declara {declarado} y el máximo autorizado es {maximo}"
            ),
            Self::DeclaracionRepetida { course_id } => {
                write!(formatter, "el curso {course_id} está declarado dos veces")
            }
            Self::SinMaximoAutorizado => write!(
                formatter,
                "la autorización no dice cuál es el curso académico máximo autorizado"
            ),
        }
    }
}

impl std::error::Error for ErrorAlcance {}

/// La lista de cursos autorizados, con su curso académico y el tope que la propia lista fija.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Alcance {
    permitidos: BTreeMap<i64, Declaracion>,
    maximo: Option<CursoAcademico>,
}

impl Alcance {
    /// El alcance del piloto: ninguno. Es lo que usan las pruebas sintéticas y el servidor sin
    /// autorización explícita, y por eso la guarda no llega a mirar nada.
    #[must_use]
    pub fn vacio() -> Self {
        Self::default()
    }

    /// Carga una autorización escrita a mano.
    ///
    /// El JSON tiene esta forma, y `curso_maximo_autorizado` es obligatorio a propósito: es la
    /// única línea que separa «el curso pasado» de «el curso que está en marcha».
    ///
    /// ```json
    /// {
    ///   "curso_maximo_autorizado": "2025/2026",
    ///   "cursos": [
    ///     {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura A"}
    ///   ]
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorAlcance`] si falta el tope, si una entrada no tiene la forma esperada, si un curso
    /// académico no se puede leer o si una declaración se pasa del tope.
    pub fn desde_json(texto: &str) -> Result<Self, ErrorAlcance> {
        let valor: serde_json::Value =
            serde_json::from_str(texto).map_err(|error| ErrorAlcance::Forma {
                motivo: error.to_string(),
            })?;
        let maximo = valor
            .get("curso_maximo_autorizado")
            .and_then(serde_json::Value::as_str)
            .ok_or(ErrorAlcance::SinMaximoAutorizado)
            .and_then(CursoAcademico::desde_texto)?;
        let cursos = valor
            .get("cursos")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| ErrorAlcance::Forma {
                motivo: "falta la lista «cursos»".to_owned(),
            })?;
        let mut permitidos: BTreeMap<i64, Declaracion> = BTreeMap::new();
        for entrada in cursos {
            let course_id = entrada
                .get("course_id")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| ErrorAlcance::Forma {
                    motivo: "hay un curso sin «course_id» entero".to_owned(),
                })?;
            if course_id <= 0 {
                return Err(ErrorAlcance::Forma {
                    motivo: "hay un «course_id» que no es positivo".to_owned(),
                });
            }
            let declarado = entrada
                .get("curso_academico")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ErrorAlcance::Forma {
                    motivo: format!("el curso {course_id} no dice su curso académico"),
                })
                .and_then(CursoAcademico::desde_texto)?;
            if declarado > maximo {
                return Err(ErrorAlcance::CursoAcademicoNoAutorizado {
                    course_id,
                    declarado,
                    maximo,
                });
            }
            let etiqueta = entrada
                .get("etiqueta")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let declaracion = Declaracion {
                course_id,
                curso_academico: declarado,
                etiqueta,
            };
            if permitidos.insert(course_id, declaracion).is_some() {
                return Err(ErrorAlcance::DeclaracionRepetida { course_id });
            }
        }
        Ok(Self {
            permitidos,
            maximo: Some(maximo),
        })
    }

    /// El tope que declara la autorización, si la hay.
    #[must_use]
    pub fn maximo_autorizado(&self) -> Option<CursoAcademico> {
        self.maximo
    }

    /// Si un curso está declarado. No pregunta nada al Campus.
    #[must_use]
    pub fn contiene(&self, course_id: i64) -> bool {
        self.permitidos.contains_key(&course_id)
    }

    /// Las declaraciones, en orden de identificador.
    pub fn declaraciones(&self) -> impl Iterator<Item = &Declaracion> {
        self.permitidos.values()
    }

    /// Si no hay nada declarado.
    #[must_use]
    pub fn esta_vacio(&self) -> bool {
        self.permitidos.is_empty()
    }

    /// El guardián de pertenencia: se llama **antes** de pedir contenido al Campus.
    ///
    /// # Errors
    ///
    /// [`FueraDeAlcance::SinDeclaraciones`] si la lista está vacía y
    /// [`FueraDeAlcance::CursoNoDeclarado`] si el identificador no está en ella.
    pub fn comprobar(&self, course_id: i64) -> Result<&Declaracion, FueraDeAlcance> {
        if self.permitidos.is_empty() {
            return Err(FueraDeAlcance::SinDeclaraciones);
        }
        self.permitidos
            .get(&course_id)
            .ok_or(FueraDeAlcance::CursoNoDeclarado { course_id })
    }

    /// Comprueba una lista de cursos: ninguna puede quedar fuera, y la lista vacía se rechaza
    /// porque una lectura sin cursos declarados leería todo lo que hay.
    ///
    /// # Errors
    ///
    /// Las mismas que [`Alcance::comprobar`], más `CursoNoDeclarado` para el primero que falte.
    pub fn comprobar_lista(&self, course_ids: &[i64]) -> Result<(), FueraDeAlcance> {
        if self.permitidos.is_empty() {
            return Err(FueraDeAlcance::SinDeclaraciones);
        }
        if course_ids.is_empty() {
            return Err(FueraDeAlcance::ListaSinCursos);
        }
        for course_id in course_ids {
            self.comprobar(*course_id)?;
        }
        Ok(())
    }

    /// Comprueba que el tope que declara la autorización no pasa del que admite el programa.
    ///
    /// El tope del fichero acota los cursos **del fichero**, no el programa: un fichero que declare
    /// `2026/2027` como máximo y un curso de `2026/2027` cumple su propia regla. Esta comprobación es
    /// la que pone el límite de fuera, y por eso todo el que cargue una autorización para leer tiene
    /// que llamarla con el tope que soporta.
    ///
    /// # Errors
    ///
    /// [`FueraDeAlcance::SinDeclaraciones`] si la autorización no declara ningún tope, y
    /// [`FueraDeAlcance::MaximoNoSoportado`] si el suyo pasa del permitido.
    pub fn comprobar_tope(&self, soportado: CursoAcademico) -> Result<(), FueraDeAlcance> {
        let Some(declarado) = self.maximo else {
            return Err(FueraDeAlcance::SinDeclaraciones);
        };
        if declarado > soportado {
            return Err(FueraDeAlcance::MaximoNoSoportado {
                declarado,
                soportado,
            });
        }
        Ok(())
    }

    /// Confirma que lo que la lectura dice del curso académico coincide con la autorización.
    ///
    /// Sirve después de leer la cabecera de la asignatura —el `courseacademicyear` o el nombre
    /// corto, que son metadatos del propio curso— para no seguir leyendo un curso que cambió de
    /// año. Si el dato no está o no se puede leer, aborta: no se supone.
    ///
    /// # Errors
    ///
    /// [`FueraDeAlcance::CursoAcademicoNoVerificable`] si `observado` viene vacío y
    /// [`FueraDeAlcance::CursoAcademicoDistinto`] si no coincide con lo declarado.
    pub fn comprobar_curso_academico(
        &self,
        course_id: i64,
        observado: Option<&str>,
    ) -> Result<(), FueraDeAlcance> {
        let declaracion = self.comprobar(course_id)?;
        let Some(texto) = observado.map(str::trim).filter(|texto| !texto.is_empty()) else {
            return Err(FueraDeAlcance::CursoAcademicoNoVerificable { course_id });
        };
        let Ok(visto) = CursoAcademico::desde_texto(texto) else {
            return Err(FueraDeAlcance::CursoAcademicoNoVerificable { course_id });
        };
        if visto != declaracion.curso_academico {
            return Err(FueraDeAlcance::CursoAcademicoDistinto {
                course_id,
                declarado: declaracion.curso_academico,
                observado: texto.to_owned(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTORIZACION: &str = r#"{
      "curso_maximo_autorizado": "2025/2026",
      "cursos": [
        {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura A"},
        {"course_id": 91002, "curso_academico": "2025-2026", "etiqueta": "asignatura B"}
      ]
    }"#;

    const CON_EL_CURSO_EN_MARCHA: &str = r#"{
      "curso_maximo_autorizado": "2025/2026",
      "cursos": [
        {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
      ]
    }"#;

    #[test]
    fn el_tope_del_fichero_no_puede_subir_el_del_programa() {
        let soportado = CursoAcademico::desde_texto("2025/2026").unwrap();
        let pasado = Alcance::desde_json(AUTORIZACION).expect("la autorización es válida");
        assert_eq!(pasado.comprobar_tope(soportado), Ok(()));

        // Un fichero que se declare 2026/2027 cumple su propia regla; el programa no lo admite.
        let en_marcha = Alcance::desde_json(
            r#"{
              "curso_maximo_autorizado": "2026/2027",
              "cursos": [
                {"course_id": 92001, "curso_academico": "2026/2027", "etiqueta": "curso en marcha"}
              ]
            }"#,
        )
        .expect("el fichero es válido para sí mismo");
        assert_eq!(
            en_marcha.comprobar_tope(soportado),
            Err(FueraDeAlcance::MaximoNoSoportado {
                declarado: CursoAcademico::desde_texto("2026/2027").unwrap(),
                soportado,
            })
        );
        assert!(
            format!("{}", en_marcha.comprobar_tope(soportado).unwrap_err()).contains("2025/2026"),
            "el mensaje dice cuál es el tope que se admite"
        );

        let vacio = Alcance::vacio();
        assert_eq!(
            vacio.comprobar_tope(soportado),
            Err(FueraDeAlcance::SinDeclaraciones)
        );
    }

    #[test]
    fn un_curso_academico_se_lee_en_las_tres_formas_que_se_escriben() {
        for texto in ["2025/2026", "2025-2026", "2025/26", " 2025 / 2026 "] {
            let curso = CursoAcademico::desde_texto(texto).expect(texto);
            assert_eq!(curso.inicio(), 2025, "{texto}");
            assert_eq!(curso.fin(), 2026, "{texto}");
            assert_eq!(curso.a_texto(), "2025/2026", "{texto}");
        }
        for texto in [
            "",
            "2025",
            "2025/2027",
            "curso",
            "2025/2026/2027",
            "1799/1800",
        ] {
            assert!(
                CursoAcademico::desde_texto(texto).is_err(),
                "«{texto}» no es un curso académico"
            );
        }
    }

    #[test]
    fn la_autorizacion_del_curso_pasado_se_carga_y_solo_abre_lo_que_declara() {
        let alcance = Alcance::desde_json(AUTORIZACION).expect("la autorización es válida");
        assert_eq!(alcance.declaraciones().count(), 2);
        assert_eq!(
            alcance.maximo_autorizado(),
            Some(CursoAcademico::desde_texto("2025/2026").unwrap())
        );
        assert!(alcance.contiene(91001));
        assert!(!alcance.contiene(92001));
        assert_eq!(
            alcance
                .comprobar(91001)
                .map(|declaracion| declaracion.etiqueta.clone()),
            Ok("asignatura A".to_owned())
        );
        assert_eq!(
            alcance.comprobar(92001),
            Err(FueraDeAlcance::CursoNoDeclarado { course_id: 92001 })
        );
    }

    #[test]
    fn el_curso_en_marcha_no_se_puede_declarar_ni_por_error() {
        let error = Alcance::desde_json(CON_EL_CURSO_EN_MARCHA)
            .expect_err("2026/2027 está por encima del tope autorizado");
        assert!(matches!(
            error,
            ErrorAlcance::CursoAcademicoNoAutorizado {
                course_id: 92001,
                ..
            }
        ));
    }

    #[test]
    fn sin_tope_autorizado_no_se_carga_nada() {
        let texto = r#"{"cursos": [{"course_id": 1, "curso_academico": "2025/2026"}]}"#;
        assert_eq!(
            Alcance::desde_json(texto),
            Err(ErrorAlcance::SinMaximoAutorizado)
        );
    }

    #[test]
    fn una_lista_sin_cursos_no_abre_nada_y_la_vacia_tampoco() {
        let vacio = Alcance::vacio();
        assert_eq!(
            vacio.comprobar(91001),
            Err(FueraDeAlcance::SinDeclaraciones)
        );
        let alcance = Alcance::desde_json(AUTORIZACION).unwrap();
        // Una lectura de «todos mis cursos» no tiene nada que comprobar y leería el curso en
        // marcha: se queda fuera igual que un curso no declarado.
        assert_eq!(
            alcance.comprobar_lista(&[]),
            Err(FueraDeAlcance::ListaSinCursos)
        );
        assert_eq!(
            alcance.comprobar_lista(&[91001, 92001]),
            Err(FueraDeAlcance::CursoNoDeclarado { course_id: 92001 })
        );
    }

    #[test]
    fn el_curso_academico_observado_confirma_pero_no_decide() {
        let alcance = Alcance::desde_json(AUTORIZACION).unwrap();
        assert_eq!(
            alcance.comprobar_curso_academico(91001, Some("2025/2026")),
            Ok(())
        );
        // Si el curso dice ser el que está en marcha, se para: no se relee con la etiqueta puesta.
        assert_eq!(
            alcance.comprobar_curso_academico(91001, Some("2026/2027")),
            Err(FueraDeAlcance::CursoAcademicoDistinto {
                course_id: 91001,
                declarado: CursoAcademico::desde_texto("2025/2026").unwrap(),
                observado: "2026/2027".to_owned(),
            })
        );
        for ilegible in [None, Some(""), Some("   "), Some("segundo cuatrimestre")] {
            assert_eq!(
                alcance.comprobar_curso_academico(91001, ilegible),
                Err(FueraDeAlcance::CursoAcademicoNoVerificable { course_id: 91001 }),
                "{ilegible:?}"
            );
        }
        // Y un curso que no está declarado no llega ni a compararse.
        assert_eq!(
            alcance.comprobar_curso_academico(92001, Some("2025/2026")),
            Err(FueraDeAlcance::CursoNoDeclarado { course_id: 92001 })
        );
    }
}
