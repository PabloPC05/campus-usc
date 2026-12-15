//! Paridad de los horarios públicos contra el dorado del oráculo Python.
//!
//! Cada prueba cubre una función del port y compara el valor —o el error, con su mensaje y su
//! categoría— con lo que devolvió `campus_usc_core.class_timetables` sobre los fixtures
//! sintéticos de `fixtures/public/`. El dorado lo escribe
//! `tools/python-oracle/make_public_horarios_goldens.py`; no hay red por ninguna parte.

use std::fs;

use campus_public::horarios::{
    Fecha, SemanaHorario, codigo_grupo, curso_academico_ajax, decodificar_comandos,
    edicion_titulacion, enlaces_semestres, es_ausencia_explicita, extraer_insercion,
    extraer_insercion_horario, indice_del_centro, normalizar_curso_academico,
    normalizar_nombre_titulacion, numero_semestre, parsear_horario, parsear_indice_horarios,
    parsear_pagina_titulacion, rango_horas, rango_semana, ruta_segura, semanas_horario, tipo_url,
};
use campus_public::texto::plegar;
use serde_json::Value;

/// El dorado, tal y como lo escribió el oráculo.
fn dorado() -> Value {
    let ruta = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/golden/publicos_horarios.json"
    );
    let texto = fs::read_to_string(ruta).expect("el dorado de horarios existe");
    serde_json::from_str(&texto).expect("el dorado de horarios es JSON")
}

/// Un fixture de página pública, tal cual.
fn fixture(nombre: &str) -> String {
    let ruta = format!(
        "{}/../../fixtures/public/{nombre}",
        env!("CARGO_MANIFEST_DIR")
    );
    fs::read_to_string(&ruta).unwrap_or_else(|error| panic!("falta el fixture {ruta}: {error}"))
}

/// El mismo JSON con las claves de los objetos ordenadas, para no depender del orden.
fn ordenar(valor: &Value) -> Value {
    match valor {
        Value::Object(mapa) => {
            let mut claves: Vec<&String> = mapa.keys().collect();
            claves.sort();
            let mut salida = serde_json::Map::new();
            for clave in claves {
                salida.insert(clave.clone(), ordenar(&mapa[clave]));
            }
            Value::Object(salida)
        }
        Value::Array(items) => Value::Array(items.iter().map(ordenar).collect()),
        otro => otro.clone(),
    }
}

/// Compara un caso del dorado con lo que devolvió el port.
///
/// El dorado guarda o `esperado` o `error` con su `categoria`; aquí se exige lo mismo, para que
/// un error que cambió de sitio no pase por bueno.
fn comprobar(caso: &Value, resultado: Result<Value, campus_public::horarios::ErrorHorario>) {
    match (caso.get("esperado"), resultado) {
        (Some(esperado), Ok(valor)) => assert_eq!(
            ordenar(&valor),
            ordenar(esperado),
            "el valor no coincide con el oráculo"
        ),
        (Some(esperado), Err(error)) => {
            panic!("el oráculo devolvió {esperado} y el port falló con «{error}»");
        }
        (None, Ok(valor)) => {
            panic!(
                "el oráculo falló con «{}» y el port devolvió {valor}",
                caso["error"]
            );
        }
        (None, Err(error)) => {
            assert_eq!(
                error.mensaje(),
                caso["error"].as_str().expect("el dorado trae el mensaje"),
                "el mensaje del error no coincide"
            );
            assert_eq!(
                error.categoria(),
                caso["categoria"]
                    .as_str()
                    .expect("el dorado trae la categoría"),
                "la categoría del error no coincide"
            );
        }
    }
}

/// Los elementos de un array del dorado.
fn casos(dorado: &Value, clave: &str) -> Vec<Value> {
    dorado[clave]
        .as_array()
        .unwrap_or_else(|| panic!("el dorado trae «{clave}»"))
        .clone()
}

/// El texto de un campo del caso.
fn texto<'a>(caso: &'a Value, clave: &str) -> &'a str {
    caso[clave]
        .as_str()
        .unwrap_or_else(|| panic!("el caso trae «{clave}»"))
}

/// La semana de referencia del dorado, con sus fechas ya leídas.
fn semana_de_referencia(valor: &Value) -> SemanaHorario {
    SemanaHorario {
        etiqueta: texto(valor, "label").to_owned(),
        inicio: Fecha::de_iso(texto(valor, "start_date")).expect("la fecha de inicio existe"),
        fin: Fecha::de_iso(texto(valor, "end_date")).expect("la fecha de fin existe"),
        url_endpoint: texto(valor, "endpoint_url").to_owned(),
    }
}

#[test]
fn el_plegado_de_un_titulo_es_el_del_oraculo() {
    for caso in casos(&dorado(), "plegado") {
        assert_eq!(plegar(texto(&caso, "entrada")), texto(&caso, "esperado"));
    }
}

#[test]
fn los_titulos_se_normalizan_igual() {
    for caso in casos(&dorado(), "nombres_titulacion") {
        assert_eq!(
            normalizar_nombre_titulacion(texto(&caso, "entrada")),
            texto(&caso, "esperado"),
            "título «{}»",
            texto(&caso, "entrada")
        );
    }
}

#[test]
fn la_edicion_del_titulo_es_la_del_oraculo() {
    for caso in casos(&dorado(), "ediciones") {
        let esperado = caso["esperado"]
            .as_u64()
            .map(|valor| u32::try_from(valor).expect("una edición cabe en u32"));
        assert_eq!(
            edicion_titulacion(texto(&caso, "entrada")),
            esperado,
            "título «{}»",
            texto(&caso, "entrada")
        );
    }
}

#[test]
fn los_rangos_de_horas_son_los_del_oraculo() {
    for caso in casos(&dorado(), "rangos_horas") {
        let esperado = caso["esperado"].as_array().map(|valores| {
            (
                valores[0].as_str().expect("hora de inicio").to_owned(),
                valores[1].as_str().expect("hora de fin").to_owned(),
            )
        });
        assert_eq!(
            rango_horas(texto(&caso, "entrada")),
            esperado,
            "texto «{}»",
            texto(&caso, "entrada")
        );
    }
}

#[test]
fn el_numero_de_semestre_es_el_del_oraculo() {
    for caso in casos(&dorado(), "numeros_semestre") {
        let esperado = caso["esperado"]
            .as_u64()
            .map(|valor| u32::try_from(valor).expect("un semestre cabe en u32"));
        assert_eq!(
            numero_semestre(&plegar(texto(&caso, "entrada"))),
            esperado,
            "etiqueta «{}»",
            texto(&caso, "entrada")
        );
    }
}

#[test]
fn los_codigos_de_grupo_son_los_del_oraculo() {
    for caso in casos(&dorado(), "codigos_grupo") {
        let esperado = caso["esperado"].as_str().map(str::to_owned);
        assert_eq!(
            codigo_grupo(texto(&caso, "entrada")),
            esperado,
            "texto «{}»",
            texto(&caso, "entrada")
        );
    }
}

#[test]
fn cada_ruta_tiene_el_tipo_de_url_del_oraculo() {
    for caso in casos(&dorado(), "tipos_url") {
        let resultado = tipo_url(texto(&caso, "entrada"))
            .map(|tipo| Value::String(tipo.como_texto().to_owned()));
        comprobar(&caso, resultado);
    }
}

#[test]
fn la_ruta_segura_es_la_del_oraculo() {
    for caso in casos(&dorado(), "rutas_seguras") {
        let resultado = ruta_segura(texto(&caso, "entrada")).map(Value::String);
        comprobar(&caso, resultado);
    }
}

#[test]
fn el_indice_del_centro_es_el_del_oraculo() {
    for caso in casos(&dorado(), "indices_centro") {
        let resultado = indice_del_centro(texto(&caso, "entrada")).map(Value::String);
        comprobar(&caso, resultado);
    }
}

#[test]
fn el_curso_academico_se_normaliza_como_en_el_oraculo() {
    for caso in casos(&dorado(), "cursos_academicos") {
        let resultado = normalizar_curso_academico(texto(&caso, "entrada")).map(Value::String);
        comprobar(&caso, resultado);
    }
}

#[test]
fn la_pagina_de_titulacion_da_el_titulo_y_los_centros_del_oraculo() {
    let pagina = &dorado()["pagina_titulacion"];
    let html = fixture("horario_grado.html");
    comprobar(
        pagina,
        parsear_pagina_titulacion(&html, texto(pagina, "url")).map(|(titulo, centros)| {
            serde_json::json!([
                titulo,
                centros
                    .iter()
                    .map(campus_public::horarios::CentroTitulacion::diccionario_publico)
                    .collect::<Vec<_>>(),
            ])
        }),
    );
    for caso in casos(pagina, "errores") {
        comprobar(
            &caso["caso"],
            parsear_pagina_titulacion(texto(&caso, "html"), texto(pagina, "url")).map(
                |(titulo, centros)| {
                    serde_json::json!([
                        titulo,
                        centros
                            .iter()
                            .map(campus_public::horarios::CentroTitulacion::diccionario_publico)
                            .collect::<Vec<_>>(),
                    ])
                },
            ),
        );
    }
    let incorrecta = &pagina["url_incorrecta"];
    comprobar(
        &incorrecta["caso"],
        parsear_pagina_titulacion(&html, texto(incorrecta, "url")).map(|_| Value::Null),
    );
}

#[test]
fn el_indice_de_horarios_da_las_paginas_del_oraculo() {
    let indice = &dorado()["indice_horarios"];
    let html = fixture("horario_indice.html");
    comprobar(
        indice,
        parsear_indice_horarios(&html, texto(indice, "url")).map(|entradas| {
            serde_json::json!(
                entradas
                    .iter()
                    .map(campus_public::horarios::PaginaHorario::diccionario_publico)
                    .collect::<Vec<_>>()
            )
        }),
    );
    for caso in casos(indice, "errores") {
        comprobar(
            &caso["caso"],
            parsear_indice_horarios(texto(&caso, "html"), texto(indice, "url")).map(|entradas| {
                serde_json::json!(
                    entradas
                        .iter()
                        .map(campus_public::horarios::PaginaHorario::diccionario_publico)
                        .collect::<Vec<_>>()
                )
            }),
        );
    }
    let incorrecta = &indice["url_incorrecta"];
    comprobar(
        &incorrecta["caso"],
        parsear_indice_horarios(&html, texto(incorrecta, "url")).map(|_| Value::Null),
    );
}

#[test]
fn la_semana_da_las_sesiones_del_oraculo() {
    let semana = &dorado()["semana"];
    let html = fixture("horario_semana.html");
    let referencia = semana_de_referencia(&semana["referencia"]);
    assert_eq!(
        ordenar(&referencia.diccionario_publico()),
        ordenar(&semana["referencia"])
    );
    let sesiones = |html: &str, url: &str, semana: &SemanaHorario| {
        parsear_horario(html, url, semana).map(|sesiones| {
            serde_json::json!(
                sesiones
                    .iter()
                    .map(campus_public::horarios::SesionClase::diccionario_publico)
                    .collect::<Vec<_>>()
            )
        })
    };
    comprobar(semana, sesiones(&html, texto(semana, "url"), &referencia));
    for caso in casos(semana, "errores") {
        comprobar(
            &caso["caso"],
            sesiones(texto(&caso, "html"), texto(semana, "url"), &referencia),
        );
    }
    let fuera = &semana["fuera_de_semana"];
    let corta = semana_de_referencia(&fuera["semana"]);
    comprobar(
        &fuera["caso"],
        sesiones(&html, texto(semana, "url"), &corta),
    );
    let incorrecta = &semana["url_incorrecta"];
    comprobar(
        &incorrecta["caso"],
        sesiones(&html, texto(incorrecta, "url"), &referencia),
    );
}

#[test]
fn los_comandos_ajax_son_los_del_oraculo() {
    for caso in casos(&dorado(), "comandos") {
        let resultado = decodificar_comandos(texto(&caso, "entrada").as_bytes())
            .map(|comandos| serde_json::to_value(comandos).expect("los comandos son JSON"));
        comprobar(&caso, resultado);
    }
}

#[test]
fn la_insercion_del_filtro_es_la_del_oraculo() {
    for caso in casos(&dorado(), "inserciones") {
        let resultado = extraer_insercion(
            texto(&caso, "entrada").as_bytes(),
            "#course-detail-controller",
        )
        .map(Value::String);
        comprobar(&caso, resultado);
    }
}

#[test]
fn la_insercion_del_horario_es_la_del_oraculo() {
    for caso in casos(&dorado(), "inserciones_horario") {
        let resultado =
            extraer_insercion_horario(texto(&caso, "entrada").as_bytes()).map(Value::String);
        comprobar(&caso, resultado);
    }
}

#[test]
fn el_curso_academico_de_la_respuesta_ajax_es_el_del_oraculo() {
    for caso in casos(&dorado(), "cursos_ajax") {
        let resultado = curso_academico_ajax(texto(&caso, "entrada").as_bytes())
            .map(|anio| anio.map_or(Value::Null, Value::String));
        comprobar(&caso, resultado);
    }
}

#[test]
fn la_ausencia_de_datos_explicita_es_la_del_oraculo() {
    for caso in casos(&dorado(), "ausencias_explicitas") {
        let resultado = es_ausencia_explicita(texto(&caso, "entrada").as_bytes()).map(Value::Bool);
        comprobar(&caso, resultado);
    }
}

#[test]
fn los_semestres_son_los_del_oraculo() {
    for caso in casos(&dorado(), "semestres") {
        let resultado = enlaces_semestres(texto(&caso, "entrada").as_bytes(), texto(&caso, "base"))
            .map(|semestres| {
                Value::Object(
                    semestres
                        .into_iter()
                        .map(|(numero, (etiqueta, endpoint))| {
                            (
                                numero.to_string(),
                                serde_json::json!({"etiqueta": etiqueta, "endpoint": endpoint}),
                            )
                        })
                        .collect(),
                )
            });
        comprobar(&caso, resultado);
    }
}

#[test]
fn las_semanas_son_las_del_oraculo() {
    for caso in casos(&dorado(), "semanas") {
        let semestre = u32::try_from(caso["semestre"].as_u64().expect("hay semestre"))
            .expect("el semestre cabe en u32");
        let resultado = semanas_horario(
            texto(&caso, "entrada").as_bytes(),
            texto(&caso, "base"),
            "2025/2026",
            semestre,
        )
        .map(|semanas| {
            serde_json::json!(
                semanas
                    .iter()
                    .map(campus_public::horarios::SemanaHorario::diccionario_publico)
                    .collect::<Vec<_>>()
            )
        });
        comprobar(&caso, resultado);
    }
}

#[test]
fn los_rangos_de_semana_son_los_del_oraculo() {
    for caso in casos(&dorado(), "rangos_semana") {
        let semestre = u32::try_from(caso["semestre"].as_u64().expect("hay semestre"))
            .expect("el semestre cabe en u32");
        let resultado = rango_semana(texto(&caso, "etiqueta"), texto(&caso, "curso"), semestre)
            .map(|(inicio, fin)| serde_json::json!([inicio.isoformat(), fin.isoformat()]));
        comprobar(&caso, resultado);
    }
}
