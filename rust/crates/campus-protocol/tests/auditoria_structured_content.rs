//! Auditoría independiente de `structuredContent`: cuándo sale, con qué forma y si valida.
//!
//! El contrato es corto y se puede comprobar sin creerse nada: **una herramienta que declara
//! `outputSchema` contesta `structuredContent` y ese valor valida contra su esquema; una que no lo
//! declara, no lo contesta.** El oráculo envuelve el resultado en `{"result": …}`, y el texto de
//! `content[0].text` sigue siendo el valor sin envolver.
//!
//! Esta prueba no se fía del despacho: recorre las entradas de `tools/list`, invoca cada
//! herramienta con argumentos válidos, inválidos y vacíos, y valida el `structuredContent` con un
//! validador propio del subconjunto de JSON Schema que usan los esquemas del piloto. Si un esquema
//! estrena una palabra que el validador no cubre, la prueba **falla** en vez de pasar en silencio.

use campus_auth::TransporteCampus;
use campus_auth::sin_credencial::SinCredencial;
use campus_auth::sintetico::Sintetico;
use campus_protocol::despacho::{ErrorInvocacion, Respuesta};
use campus_protocol::herramientas::{herramienta, herramientas, herramientas_implementadas};
use campus_protocol::registro::{Contexto, Registro};
use campus_protocol::{Pedido, invocar};
use serde_json::{Value, json};

/// El reloj congelado de los dorados del oráculo: 2025-12-15T10:26:40Z.
const AHORA: i64 = 1_765_000_000;

fn despachar(
    registro: &Registro,
    transporte: &dyn TransporteCampus,
    nombre: &str,
    argumentos: &Value,
) -> Result<Respuesta, ErrorInvocacion> {
    registro.invocar(
        &Pedido { nombre, argumentos },
        &Contexto {
            transporte,
            ahora: AHORA,
            alcance: None,
        },
    )
}

/// Valida contra el subconjunto de JSON Schema que usan los `outputSchema` del piloto.
///
/// Cubre `type`, `properties`, `required`, `items`, `additionalProperties` y `enum`, más las
/// palabras que no cambian nada (`title`, `description`, `default`). Cualquier otra hace fallar la
/// prueba: un esquema nuevo no puede pasar sin revisar.
fn validar(esquema: &Value, valor: &Value, ruta: &str) -> Result<(), String> {
    let Some(objeto) = esquema.as_object() else {
        return Err(format!("{ruta}: el esquema no es un objeto JSON"));
    };
    for palabra in objeto.keys() {
        match palabra.as_str() {
            "type"
            | "properties"
            | "required"
            | "items"
            | "additionalProperties"
            | "enum"
            | "title"
            | "description"
            | "default" => {}
            otra => {
                return Err(format!(
                    "{ruta}: el validador de la auditoría no cubre la palabra «{otra}»"
                ));
            }
        }
    }
    if let Some(tipos) = objeto.get("type") {
        let tipos: Vec<&str> = match tipos {
            Value::String(uno) => vec![uno.as_str()],
            Value::Array(lista) => lista.iter().filter_map(Value::as_str).collect(),
            _ => return Err(format!("{ruta}: «type» no es texto ni lista")),
        };
        let casa = tipos.iter().any(|tipo| casa_el_tipo(tipo, valor));
        if !casa {
            return Err(format!(
                "{ruta}: el valor es {valor} y el esquema pide uno de {tipos:?}"
            ));
        }
    }
    if let Some(Value::Array(permitidos)) = objeto.get("enum")
        && !permitidos.contains(valor)
    {
        return Err(format!(
            "{ruta}: {valor} no está entre los valores permitidos {permitidos:?}"
        ));
    }
    match valor {
        Value::Object(mapa) => {
            if let Some(Value::Array(obligatorias)) = objeto.get("required") {
                for clave in obligatorias {
                    let Some(clave) = clave.as_str() else {
                        return Err(format!("{ruta}: «required» trae algo que no es texto"));
                    };
                    if !mapa.contains_key(clave) {
                        return Err(format!("{ruta}: falta la clave obligatoria «{clave}»"));
                    }
                }
            }
            let propiedades = objeto.get("properties").and_then(Value::as_object);
            let admite_extras = objeto.get("additionalProperties") != Some(&Value::Bool(false));
            for (clave, contenido) in mapa {
                match propiedades.and_then(|propiedades| propiedades.get(clave)) {
                    Some(esquema_hijo) => {
                        validar(esquema_hijo, contenido, &format!("{ruta}.{clave}"))?;
                    }
                    None if admite_extras => {}
                    None => {
                        return Err(format!(
                            "{ruta}: la clave «{clave}» no está declarada y no se admiten extras"
                        ));
                    }
                }
            }
            if let Some(propiedades) = propiedades {
                for (clave, esquema_hijo) in propiedades {
                    if let Some(contenido) = mapa.get(clave) {
                        validar(esquema_hijo, contenido, &format!("{ruta}.{clave}"))?;
                    }
                }
            }
        }
        Value::Array(elementos) => {
            if let Some(esquema_hijo) = objeto.get("items") {
                for (indice, elemento) in elementos.iter().enumerate() {
                    validar(esquema_hijo, elemento, &format!("{ruta}[{indice}]"))?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn casa_el_tipo(tipo: &str, valor: &Value) -> bool {
    match tipo {
        "object" => valor.is_object(),
        "array" => valor.is_array(),
        "string" => valor.is_string(),
        "boolean" => valor.is_boolean(),
        "null" => valor.is_null(),
        "number" => valor.is_number(),
        "integer" => valor.as_i64().is_some() || valor.as_u64().is_some(),
        _ => false,
    }
}

fn nombre_de(entrada: &Value) -> &str {
    entrada
        .get("name")
        .and_then(Value::as_str)
        .expect("toda entrada de tools/list trae nombre")
}

#[test]
fn cada_herramienta_que_declara_output_schema_estructura_y_valida() {
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    let mut declaradas = 0_usize;
    let mut sin_declarar = 0_usize;
    for entrada in herramientas_implementadas() {
        let nombre = nombre_de(entrada);
        let esquema = entrada.get("outputSchema");
        match despachar(&registro, &transporte, nombre, &json!({})) {
            Ok(respuesta) => {
                if let Some(esquema) = esquema {
                    declaradas += 1;
                    let estructurado = respuesta.estructurado.as_ref().unwrap_or_else(|| {
                        panic!("{nombre} declara outputSchema y no contesta structuredContent")
                    });
                    validar(esquema, estructurado, nombre)
                        .unwrap_or_else(|fallo| panic!("{fallo}"));
                } else {
                    sin_declarar += 1;
                    assert!(
                        respuesta.estructurado.is_none(),
                        "{nombre} no declara outputSchema y contesta structuredContent"
                    );
                }
            }
            // Una herramienta que no contesta no tiene nada que validar, pero tampoco puede
            // colar un `structuredContent` por otro lado: `Err` no lleva respuesta.
            Err(error) => assert!(
                !error.texto_wire().starts_with("Unknown tool:"),
                "{nombre} se anuncia o se implementa y el registro no la despacha"
            ),
        }
    }
    assert!(
        declaradas >= 2,
        "esperaba que al menos dos herramientas contestaran con esquema de salida: {declaradas}"
    );
    assert!(
        sin_declarar >= 2,
        "esperaba al menos dos sin esquema de salida: {sin_declarar}"
    );
}

#[test]
fn las_dos_que_declaran_envuelven_el_valor_en_result_y_el_texto_sigue_sin_envolver() {
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    let casos: Vec<(&str, Value)> = vec![
        ("list_courses", json!({})),
        ("list_courses", json!({"include_archived": true})),
        ("list_courses", json!({"include_archived": false})),
        ("list_courses", json!({"include_archived": "sí"})),
        ("list_pending_work", json!({})),
        (
            "list_pending_work",
            json!({"days": 30, "limit": 5, "include_overdue": false}),
        ),
        ("list_pending_work", json!({"days": 366, "limit": 100})),
    ];
    for (nombre, argumentos) in casos {
        let respuesta = despachar(&registro, &transporte, nombre, &argumentos)
            .unwrap_or_else(|error| panic!("{nombre} con {argumentos}: {}", error.texto_wire()));
        let estructurado = respuesta
            .estructurado
            .as_ref()
            .unwrap_or_else(|| panic!("{nombre} con {argumentos} no contesta structuredContent"));
        let mapa = estructurado
            .as_object()
            .unwrap_or_else(|| panic!("{nombre}: structuredContent no es un objeto"));
        assert_eq!(
            mapa.len(),
            1,
            "{nombre}: structuredContent trae claves de más: {:?}",
            mapa.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            mapa.get("result"),
            Some(&respuesta.valor),
            "{nombre}: structuredContent.result no es el valor de la respuesta"
        );
        // El esquema pide `result: array`, así que el valor tiene que ser una lista.
        assert!(
            respuesta.valor.is_array(),
            "{nombre}: el esquema pide una lista y el valor no lo es"
        );
        // Y el texto de `content[0].text` es el valor **sin** envolver, como en los dorados.
        let del_texto: Value = serde_json::from_str(&respuesta.texto)
            .unwrap_or_else(|error| panic!("{nombre}: el texto no es JSON: {error}"));
        assert_eq!(del_texto, respuesta.valor);
        assert!(
            del_texto.get("result").is_none(),
            "{nombre}: el texto del cable no se envuelve"
        );
        let entrada = herramienta(nombre).expect("está implementada");
        validar(
            entrada
                .get("outputSchema")
                .expect("declara esquema de salida"),
            estructurado,
            nombre,
        )
        .unwrap_or_else(|fallo| panic!("{fallo}"));
    }
}

#[test]
fn las_que_no_declaran_output_schema_no_contestan_structured_content() {
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    let casos: Vec<(&str, Value)> = vec![
        ("get_my_grades", json!({})),
        ("get_my_grades", json!({"course_id": 101})),
        (
            "simulate_grade",
            json!({"parts": [{"name": "A", "weight": 100, "grade": 7}]}),
        ),
        (
            "simulate_grade",
            json!({"parts": [{"name": "A", "weight": 60, "grade": 8}, {"name": "B", "weight": 40}], "scale": 10}),
        ),
    ];
    for (nombre, argumentos) in casos {
        let entrada = herramienta(nombre).expect("está implementada");
        assert!(
            entrada.get("outputSchema").is_none(),
            "{nombre} declara outputSchema en el oráculo y esta prueba asumía que no"
        );
        let respuesta = despachar(&registro, &transporte, nombre, &argumentos)
            .unwrap_or_else(|error| panic!("{nombre} con {argumentos}: {}", error.texto_wire()));
        assert!(
            respuesta.estructurado.is_none(),
            "{nombre} no declara outputSchema y contesta structuredContent"
        );
        // El texto sigue siendo el JSON del oráculo, sin envoltorio de `outputSchema`.
        //
        // Ojo con `get_my_grades`: su resultado **sí** trae una clave `result` en la raíz, porque
        // es el sobre que devuelve el oráculo (`function`, `category`, `result`,
        // `content_is_untrusted`). No es el envoltorio del protocolo y por eso no se puede deducir
        // `structuredContent` mirando el texto: hay que mirar el `outputSchema`, que es lo que
        // hace el registro. Aquí se comprueba que el despacho no confunde una cosa con la otra.
        let valor: Value = serde_json::from_str(&respuesta.texto)
            .unwrap_or_else(|error| panic!("{nombre}: el texto no es JSON: {error}"));
        assert_eq!(valor, respuesta.valor);
        if nombre == "simulate_grade" {
            assert!(
                valor.get("result").is_none(),
                "simulate_grade: el texto del cable no se envuelve"
            );
        }
    }
}

#[test]
fn un_error_no_puede_llevar_structured_content_ni_en_las_que_lo_declaran() {
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    let invalidos: Vec<(&str, Value)> = vec![
        ("list_pending_work", json!({"days": 0})),
        ("list_pending_work", json!({"days": 400})),
        ("list_pending_work", json!({"limit": "muchos"})),
        ("list_pending_work", json!({"course_ids": "101"})),
        ("simulate_grade", json!({"parts": []})),
        ("simulate_grade", json!({})),
        (
            "simulate_grade",
            json!({"parts": [{"name": "A", "weight": 0, "grade": 7}]}),
        ),
        ("get_my_grades", json!({"course_id": "no"})),
        ("get_my_grades", json!({"course_id": -1})),
    ];
    for (nombre, argumentos) in invalidos {
        let error = despachar(&registro, &transporte, nombre, &argumentos)
            .err()
            .unwrap_or_else(|| panic!("{nombre} con {argumentos} tenía que fallar"));
        assert!(
            error
                .texto_wire()
                .starts_with(&format!("Error executing tool {nombre}: ")),
            "el mensaje de error no lleva el prefijo del oráculo: {}",
            error.texto_wire()
        );
    }
    // Con el transporte cerrado, las dos que declaran tampoco estructuran: el error no tiene
    // respuesta y no hay `structuredContent` que validar.
    let cerrado = SinCredencial::nuevo();
    for nombre in ["list_courses", "list_pending_work", "get_my_grades"] {
        let error = despachar(&registro, &cerrado, nombre, &json!({}))
            .err()
            .unwrap_or_else(|| panic!("{nombre} sin sesión tenía que fallar"));
        assert_eq!(
            error.texto_wire(),
            format!(
                "Error executing tool {nombre}: No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
            )
        );
    }
}

#[test]
fn argumentos_vacios_o_de_otra_forma_no_rompen_el_contrato() {
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    for argumentos in [
        Value::Null,
        json!({}),
        json!([1, 2, 3]),
        json!("hola"),
        json!(0),
        json!(false),
    ] {
        for entrada in herramientas() {
            let nombre = nombre_de(entrada);
            match despachar(&registro, &transporte, nombre, &argumentos) {
                Ok(respuesta) => {
                    let esquema = entrada.get("outputSchema");
                    assert_eq!(
                        respuesta.estructurado.is_some(),
                        esquema.is_some(),
                        "{nombre} con {argumentos}: structuredContent no cuadra con outputSchema"
                    );
                    if let Some(esquema) = esquema {
                        validar(
                            esquema,
                            respuesta.estructurado.as_ref().expect("hay"),
                            nombre,
                        )
                        .unwrap_or_else(|fallo| panic!("{fallo}"));
                    }
                }
                Err(error) => assert!(
                    error
                        .texto_wire()
                        .starts_with(&format!("Error executing tool {nombre}: ")),
                    "{nombre} con {argumentos}: {}",
                    error.texto_wire()
                ),
            }
        }
    }
}

#[test]
fn el_despacho_publico_y_el_registro_dicen_lo_mismo_de_structured_content() {
    // La puerta que usa el binario (`despacho::invocar`) y la tabla (`Registro`) tienen que
    // contestar lo mismo: si divergen, lo que se prueba aquí no es lo que llega al cable.
    let transporte = Sintetico::nuevo();
    let registro = Registro::del_piloto();
    for (nombre, argumentos) in [
        ("list_courses", json!({})),
        ("list_pending_work", json!({})),
        ("get_my_grades", json!({})),
        (
            "simulate_grade",
            json!({"parts": [{"name": "A", "weight": 100, "grade": 7}]}),
        ),
    ] {
        let por_la_puerta = invocar(
            &Pedido {
                nombre,
                argumentos: &argumentos,
            },
            &transporte,
            AHORA,
        )
        .unwrap_or_else(|error| panic!("{nombre}: {}", error.texto_wire()));
        let por_la_tabla = despachar(&registro, &transporte, nombre, &argumentos)
            .unwrap_or_else(|error| panic!("{nombre}: {}", error.texto_wire()));
        assert_eq!(por_la_puerta, por_la_tabla, "{nombre}");
    }
}
