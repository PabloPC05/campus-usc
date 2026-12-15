//! Paridad del calendario de exámenes y de las piezas puras de `official_exams`.
//!
//! Los dorados los escribe `rust/tools/python-oracle/make_public_examenes_goldens.py` ejecutando
//! el Python de este repositorio sobre los fixtures sintéticos de `rust/fixtures/public/`. Si
//! algo aquí falla, el port se ha desviado del oráculo: se arregla el Rust, no el dorado, y las
//! diferencias conscientes se anotan en el informe y en `docs/PARITY-LEDGER.md`.
//!
//! Los fixtures están escritos a mano: no salen de usc.gal y no demuestran compatibilidad con la
//! web real de la USC.

use std::path::PathBuf;

use campus_public::examenes::{
    CalendarioExamenes, ErrorFuente, FichaAsignatura, FranjaExamen, LlamadaExamen, MateriaExamen,
    TipoError, TipoRecurso, combinar_resultados, curso_ajax, descifrar_endpoint, extraer_inserto,
    firma_llamadas, fusionar_llamadas, llamadas_de_ficha, parsear_calendario, parsear_ficha,
    planes_anteriores, serializar_llamadas, sin_llamadas_duplicadas, validar_url_calendario,
    validar_url_ficha,
};
use serde_json::Value;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn dorado() -> Value {
    let ruta = fixtures().join("golden/publicos_examenes.json");
    let texto = std::fs::read_to_string(&ruta)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", ruta.display()));
    serde_json::from_str(&texto).expect("el dorado no es JSON válido")
}

fn leer_fixture(documento: &Value, clave: &str) -> String {
    let ruta = documento["fixtures"][clave]
        .as_str()
        .expect("el dorado nombra el fixture");
    let completa = fixtures().join(ruta);
    std::fs::read_to_string(&completa)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", completa.display()))
}

fn casos(documento: &Value, seccion: &str) -> Vec<Value> {
    documento[seccion]
        .as_array()
        .unwrap_or_else(|| panic!("{seccion} tiene que ser una lista"))
        .clone()
}

fn textos(valor: &Value) -> Vec<String> {
    valor
        .as_array()
        .map(|elementos| {
            elementos
                .iter()
                .filter_map(|elemento| elemento.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn tipo_del_oraculo(caso: &Value) -> TipoError {
    match caso["tipo_error"]
        .as_str()
        .expect("el caso trae tipo_error")
    {
        "ExamCalendarParseError" => TipoError::Esquema,
        "UnsafeUrlError" => TipoError::Url,
        "ValueError" => TipoError::Valor,
        "ExamCalendarError" => TipoError::Calendario,
        otro => panic!("clase de error desconocida en el dorado: {otro}"),
    }
}

fn comprobar_error<T>(resultado: Result<T, ErrorFuente>, caso: &Value) {
    let esperado = caso["error"].as_str().expect("el caso trae error");
    match resultado {
        Ok(_) => panic!("se esperaba el error «{esperado}» y no hubo ninguno"),
        Err(error) => {
            assert_eq!(error.mensaje(), esperado, "mensaje del caso {caso}");
            assert_eq!(
                error.tipo(),
                tipo_del_oraculo(caso),
                "clase del caso {caso}"
            );
        }
    }
}

fn materias_a_json(materias: &[MateriaExamen]) -> Value {
    Value::Array(materias.iter().map(MateriaExamen::a_json).collect())
}

fn plan_de_caso(caso: &Value) -> Option<String> {
    match &caso["plan_id"] {
        Value::Null => None,
        Value::String(texto) => Some(texto.clone()),
        numero => Some(numero.to_string()),
    }
}

fn llamada_de_json(valor: &Value) -> LlamadaExamen {
    LlamadaExamen {
        semestre: valor["semester"].as_str().unwrap_or_default().to_owned(),
        oportunidad: valor["opportunity"].as_str().unwrap_or_default().to_owned(),
        fecha_hora: valor["date_time"].as_str().unwrap_or_default().to_owned(),
        aulas: textos(&valor["rooms"]),
        grupos: textos(&valor["groups"]),
    }
}

fn ficha_de_json(valor: &Value) -> FichaAsignatura {
    FichaAsignatura {
        url_fuente: String::new(),
        titulo: String::new(),
        curso: None,
        semestre: valor["semester"].as_str().map(str::to_owned),
        franjas: valor["exam_slots"]
            .as_array()
            .map(|franjas| {
                franjas
                    .iter()
                    .map(|franja| FranjaExamen {
                        fecha_hora: franja["date_time"].as_str().unwrap_or_default().to_owned(),
                        aulas: textos(&franja["rooms"]),
                        grupos: textos(&franja["groups"]),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        codigo: None,
    }
}

fn firma_a_json(firma: &[Vec<Value>]) -> Value {
    Value::Array(
        firma
            .iter()
            .map(|tripleta| Value::Array(tripleta.clone()))
            .collect(),
    )
}

#[test]
fn el_dorado_cubre_todas_las_piezas_del_port() {
    let documento = dorado();
    let secciones = [
        "urls_calendario",
        "urls_ficha",
        "descubrir_endpoint",
        "extraer_inserto",
        "curso_ajax",
        "calendario_completo",
        "fichas",
        "llamadas_calendario",
        "llamadas_ficha",
        "firmas",
        "fusiones",
        "sin_duplicadas",
        "combinados",
        "planes_anteriores",
    ];
    let mut total = 0_usize;
    for seccion in secciones {
        let cuantos = casos(&documento, seccion).len();
        assert!(cuantos > 0, "la sección {seccion} está vacía");
        total += cuantos;
    }
    let calendario = &documento["parse_exam_calendar_html"];
    total += calendario["filtros"].as_array().expect("filtros").len();
    total += calendario["errores"].as_array().expect("errores").len();
    total += calendario["argumentos"]
        .as_array()
        .expect("argumentos")
        .len();
    assert!(total >= 60, "el dorado se ha quedado corto: {total} casos");
}

#[test]
fn el_calendario_reproduce_al_oraculo() {
    let documento = dorado();
    let calendario = leer_fixture(&documento, "calendario");
    let parsear = &documento["parse_exam_calendar_html"];

    for caso in casos(parsear, "filtros") {
        let plan = plan_de_caso(&caso);
        let nombre = caso["subject_name"].as_str();
        let materias = parsear_calendario(&calendario, plan.as_deref(), nombre)
            .unwrap_or_else(|error| panic!("filtro {caso} falló: {error}"));
        assert_eq!(
            materias_a_json(&materias),
            caso["esperado"],
            "filtro plan={plan:?} nombre={nombre:?}"
        );
    }

    for caso in casos(parsear, "errores") {
        let html = caso["html"]
            .as_str()
            .map_or_else(|| calendario.clone(), str::to_owned);
        let resultado = parsear_calendario(&html, None, None);
        if caso["error"].is_null() {
            let materias = resultado.unwrap_or_else(|error| panic!("{caso}: {error}"));
            assert_eq!(materias_a_json(&materias), caso["esperado"], "html: {html}");
        } else {
            comprobar_error(resultado, &caso);
        }
    }

    for caso in casos(parsear, "argumentos") {
        let plan = plan_de_caso(&caso);
        let nombre = caso["subject_name"].as_str();
        comprobar_error(
            parsear_calendario(&calendario, plan.as_deref(), nombre),
            &caso,
        );
    }
}

#[test]
fn las_urls_de_calendario_se_clasifican_igual() {
    let documento = dorado();
    for caso in casos(&documento, "urls_calendario") {
        let url = caso["url"].as_str().expect("el caso trae url");
        let resultado = validar_url_calendario(url);
        if caso["error"].is_null() {
            let tipo = resultado.unwrap_or_else(|error| panic!("{url}: {error}"));
            let esperado = caso["esperado"].as_str().expect("esperado del caso");
            let obtenido = match tipo {
                TipoRecurso::Pagina => "page",
                TipoRecurso::Ajax => "ajax",
            };
            assert_eq!(obtenido, esperado, "tipo de {url}");
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn las_urls_de_ficha_se_validan_igual() {
    let documento = dorado();
    for caso in casos(&documento, "urls_ficha") {
        let url = caso["url"].as_str().expect("el caso trae url");
        let resultado = validar_url_ficha(url);
        if caso["error"].is_null() {
            assert_eq!(resultado.ok(), Some(()), "se esperaba válida: {url}");
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn el_enlace_del_curso_se_descubre_igual() {
    let documento = dorado();
    for caso in casos(&documento, "descubrir_endpoint") {
        let pagina = caso["pagina"].as_str().expect("el caso trae página");
        let url = caso["url"].as_str().expect("el caso trae url");
        let curso = caso["curso"].as_str().expect("el caso trae curso");
        let resultado = descifrar_endpoint(pagina, url, curso);
        if caso["error"].is_null() {
            assert_eq!(
                resultado.ok().as_deref(),
                caso["esperado"].as_str(),
                "endpoint del curso {curso}"
            );
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn la_respuesta_ajax_se_interpreta_igual() {
    let documento = dorado();
    let calendario = leer_fixture(&documento, "calendario");
    for caso in casos(&documento, "extraer_inserto") {
        let carga = caso["carga"].as_str().map_or_else(
            || {
                format!(
                    r##"[{{"command":"UpdateAcademicCourse","value":"Curso 2025/2026"}},
                        {{"command":"insert","selector":"#schedules-exams-calendar","data":{}}}]"##,
                    serde_json::to_string(&calendario).expect("el fixture es texto")
                )
            },
            str::to_owned,
        );
        let resultado = extraer_inserto(&carga);
        if caso["error"].is_null() {
            let esperado = if caso["esperado_igual_al_fixture"].is_string() {
                calendario.clone()
            } else {
                caso["esperado"].as_str().unwrap_or_default().to_owned()
            };
            assert_eq!(
                resultado.unwrap_or_else(|error| panic!("{carga}: {error}")),
                esperado
            );
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn el_curso_de_drupal_se_lee_igual() {
    let documento = dorado();
    for caso in casos(&documento, "curso_ajax") {
        let carga = serde_json::to_string(&caso["comandos"]).expect("los comandos son JSON");
        let resultado = curso_ajax(&carga);
        if caso["error"].is_null() {
            assert_eq!(
                resultado.ok().unwrap_or_default().as_deref(),
                caso["esperado"].as_str(),
                "curso de {carga}"
            );
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn la_cadena_pura_del_calendario_coincide() {
    let documento = dorado();
    for caso in casos(&documento, "calendario_completo") {
        let esperado = &caso["esperado"];
        let endpoint = descifrar_endpoint(
            caso["pagina"].as_str().expect("página"),
            caso["url"].as_str().expect("url"),
            caso["curso"].as_str().expect("curso"),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let carga = format!(
            r##"[{{"command":"UpdateAcademicCourse","value":"Curso {}"}},
                {{"command":"insert","selector":"#schedules-exams-calendar","data":{}}}]"##,
            caso["curso"].as_str().expect("curso"),
            serde_json::to_string(&leer_fixture(&documento, "calendario")).expect("texto")
        );
        let plan = plan_de_caso(&caso);
        let materias = parsear_calendario(
            &extraer_inserto(&carga).expect("inserto"),
            plan.as_deref(),
            caso["subject_name"].as_str(),
        )
        .expect("materias");
        let calendario = CalendarioExamenes {
            curso: curso_ajax(&carga).expect("curso"),
            url_endpoint: endpoint,
            materias,
        };
        assert_eq!(calendario.a_json(), *esperado);
    }
}

#[test]
fn las_fichas_reproducen_al_oraculo() {
    let documento = dorado();
    for caso in casos(&documento, "fichas") {
        let html = caso["html"].as_str().expect("el caso trae html");
        let url = caso["url"].as_str().expect("el caso trae url");
        let resultado = parsear_ficha(html, url);
        if caso["error"].is_null() {
            let ficha = resultado.unwrap_or_else(|error| panic!("{url}: {error}"));
            assert_eq!(ficha.a_json(), caso["esperado"], "ficha de {url}");
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn las_llamadas_del_calendario_se_serializan_igual() {
    let documento = dorado();
    for caso in casos(&documento, "llamadas_calendario") {
        let curso = caso["curso"].as_str().expect("el caso trae curso");
        let llamadas: Vec<LlamadaExamen> = caso["llamadas"]
            .as_array()
            .expect("llamadas")
            .iter()
            .map(llamada_de_json)
            .collect();
        let resultado = serializar_llamadas(&llamadas, curso);
        if caso["error"].is_null() {
            assert_eq!(
                Value::Array(resultado.unwrap_or_else(|error| panic!("{error}"))),
                caso["esperado"],
                "curso {curso}"
            );
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn las_llamadas_de_la_ficha_se_serializan_igual() {
    let documento = dorado();
    for caso in casos(&documento, "llamadas_ficha") {
        let curso = caso["curso"].as_str().expect("el caso trae curso");
        let ficha = ficha_de_json(&caso["ficha"]);
        let resultado = llamadas_de_ficha(&ficha, curso);
        if caso["error"].is_null() {
            assert_eq!(
                Value::Array(resultado.unwrap_or_else(|error| panic!("{error}"))),
                caso["esperado"],
                "ficha {caso}"
            );
        } else {
            comprobar_error(resultado, &caso);
        }
    }
}

#[test]
fn las_firmas_y_las_fusiones_coinciden() {
    let documento = dorado();
    for caso in casos(&documento, "firmas") {
        let llamadas = caso["llamadas"].as_array().expect("llamadas").clone();
        assert_eq!(
            firma_a_json(&firma_llamadas(&llamadas)),
            caso["esperado"],
            "firma de {caso}"
        );
    }
    for caso in casos(&documento, "fusiones") {
        let conjuntos: Vec<Vec<Value>> = caso["conjuntos"]
            .as_array()
            .expect("conjuntos")
            .iter()
            .map(|conjunto| conjunto.as_array().cloned().unwrap_or_default())
            .collect();
        assert_eq!(
            Value::Array(fusionar_llamadas(&conjuntos)),
            caso["esperado"],
            "fusión de {caso}"
        );
    }
}

#[test]
fn la_candidata_compacta_coincide() {
    let documento = dorado();
    for caso in casos(&documento, "sin_duplicadas") {
        assert_eq!(
            sin_llamadas_duplicadas(&caso["candidato"]),
            caso["esperado"],
            "candidata {caso}"
        );
    }
}

#[test]
fn los_resultados_por_codigo_coinciden() {
    let documento = dorado();
    for caso in casos(&documento, "combinados") {
        let codigo = caso["codigo"].as_str().expect("el caso trae código");
        let resultados = caso["resultados"].as_array().expect("resultados").clone();
        let incompletas = caso["fuentes_incompletas"]
            .as_bool()
            .expect("el caso dice si las fuentes están incompletas");
        assert_eq!(
            combinar_resultados(codigo, &resultados, incompletas),
            caso["esperado"],
            "combinación de {codigo} con incompletas={incompletas}"
        );
    }
}

#[test]
fn una_asignatura_sin_ficha_no_inventa_llamadas() {
    // Sin candidatas no hay nada que combinar: el oráculo deja las listas vacías y lo dice en el
    // estado. El «not_published_or_not_found» de una candidata suelta lo pone
    // `_resolve_candidate`, que necesita el cliente HTTP y no se porta.
    let vacio = combinar_resultados("G1012107", &[], false);
    assert_eq!(vacio["status"], "not_found_in_study_plans");
    assert_eq!(vacio["calls"], Value::Array(Vec::new()));
    assert_eq!(vacio["candidates"], Value::Array(Vec::new()));
    assert_eq!(
        combinar_resultados("G1012107", &[], true)["status"],
        "source_changed_or_unavailable"
    );

    // Y una ficha sin tabla de exámenes no aporta franjas: no se adivinan desde el nombre.
    let documento = dorado();
    let sin_tabla = casos(&documento, "fichas")
        .into_iter()
        .find(|caso| caso["esperado"]["title"] == "Sen exámenes")
        .expect("el dorado trae una ficha sin tabla de exámenes");
    assert_eq!(
        sin_tabla["esperado"]["exam_slots"],
        Value::Array(Vec::new())
    );
    let ficha = parsear_ficha(
        sin_tabla["html"].as_str().expect("html"),
        sin_tabla["url"].as_str().expect("url"),
    )
    .expect("la ficha se lee");
    assert_eq!(ficha.franjas, Vec::new());
    assert_eq!(
        llamadas_de_ficha(&ficha, "2025/2026").expect("sin franjas"),
        Vec::<Value>::new()
    );
    assert_eq!(ficha.codigo, None);
}

#[test]
fn los_planes_anteriores_coinciden() {
    let documento = dorado();
    for caso in casos(&documento, "planes_anteriores") {
        let bases = caso["bases"].as_array().expect("bases").clone();
        let conocidas = textos(&caso["conocidas"]);
        assert_eq!(
            Value::Array(planes_anteriores(&bases, &conocidas)),
            caso["esperado"],
            "planes anteriores de {caso}"
        );
    }
}
