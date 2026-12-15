//! Registro único: lo que se anuncia sale del mismo sitio que lo que se despacha.
//!
//! Cuatro afirmaciones, cada una con su caso:
//!
//! 1. Lo anunciado es **subconjunto** de lo despachable, y lo anunciado despacha de verdad (no
//!    contesta «Unknown tool»).
//! 2. Lo anunciado son cuatro y en el orden del manifiesto del oráculo.
//! 3. El correo es opt-in: apagado no se anuncia y no existe para el registro; encendido añade
//!    **una** herramienta que dice que la lectura está apagada.
//! 4. Un nombre desconocido da exactamente el texto del oráculo, sin inventarlo.

use campus_auth::sin_credencial::SinCredencial;
use campus_protocol::herramientas::{
    HERRAMIENTAS_ANUNCIADAS, HERRAMIENTAS_IMPLEMENTADAS, herramienta, herramientas,
    herramientas_con, herramientas_implementadas, herramientas_por_entorno, manifiesto,
};
use campus_protocol::registro::{Contexto, Registro};
use serde_json::Value;

fn nombres(entradas: &[Value]) -> Vec<String> {
    entradas
        .iter()
        .filter_map(|entrada| entrada["name"].as_str().map(str::to_owned))
        .collect()
}

fn registro() -> Registro {
    Registro::del_piloto()
}

#[test]
fn lo_anunciado_es_subconjunto_de_lo_despachable() {
    let registro = registro();
    let anunciadas = herramientas();
    assert_eq!(
        anunciadas.len(),
        HERRAMIENTAS_ANUNCIADAS.len(),
        "las constantes y las entradas de tools/list no coinciden en tamaño"
    );
    for nombre in nombres(anunciadas) {
        assert!(
            HERRAMIENTAS_IMPLEMENTADAS.contains(&nombre.as_str()),
            "{nombre} se anuncia y no está en las implementadas"
        );
        assert!(
            herramienta(&nombre).is_some(),
            "{nombre} se anuncia y no tiene entrada de tools/list implementada"
        );
        assert!(
            registro.contiene(&nombre),
            "{nombre} se anuncia y el registro no la despacha"
        );
        // Y despacha de verdad: sin sesión falla por sesión, no por desconocida.
        let transporte = SinCredencial::nuevo();
        let error = registro
            .invocar(
                &campus_protocol::Pedido {
                    nombre: &nombre,
                    argumentos: &Value::Null,
                },
                &Contexto {
                    transporte: &transporte,
                    ahora: 0,
                    alcance: None,
                },
            )
            .err()
            .unwrap_or_else(|| panic!("{nombre} sin sesión tenía que fallar"));
        assert!(
            !error.texto_wire().starts_with("Unknown tool:"),
            "{nombre} se anuncia y el registro contesta: {}",
            error.texto_wire()
        );
    }
}

#[test]
fn lo_anunciado_son_cuatro_y_en_el_orden_del_manifiesto() {
    assert_eq!(
        nombres(herramientas()),
        vec![
            "get_my_grades".to_owned(),
            "list_courses".to_owned(),
            "list_pending_work".to_owned(),
            "simulate_grade".to_owned(),
        ]
    );
    let manifiesto = manifiesto();
    let posiciones: Vec<usize> = nombres(herramientas())
        .iter()
        .map(|nombre| {
            manifiesto
                .iter()
                .position(|entrada| entrada["name"].as_str() == Some(nombre.as_str()))
                .unwrap_or_else(|| panic!("{nombre} no está en el manifiesto del oráculo"))
        })
        .collect();
    assert!(
        posiciones.windows(2).all(|par| par[0] < par[1]),
        "el orden anunciado no es el del oráculo: {posiciones:?}"
    );
    // Lo implementado también está en el manifiesto y no se sale de él.
    for nombre in HERRAMIENTAS_IMPLEMENTADAS {
        assert!(
            manifiesto
                .iter()
                .any(|entrada| entrada["name"].as_str() == Some(nombre)),
            "{nombre} está implementada y no existe en el oráculo"
        );
    }
    assert_eq!(
        herramientas_implementadas().len(),
        HERRAMIENTAS_IMPLEMENTADAS.len()
    );
}

#[test]
fn el_correo_no_se_anuncia_apagado_y_al_encenderlo_es_una_sola_herramienta() {
    let apagado = nombres(&herramientas_con(false));
    assert_eq!(apagado, nombres(herramientas()));
    assert!(
        !apagado.iter().any(|nombre| nombre == "correo_motor_estado"),
        "el correo se anuncia con el interruptor apagado: {apagado:?}"
    );
    assert!(
        !registro().contiene("correo_motor_estado"),
        "el correo está en el registro del piloto: no es opt-in"
    );

    let mut encendido = herramientas_con(true);
    assert_eq!(
        encendido.len(),
        apagado.len() + 1,
        "encender el correo no añade exactamente una herramienta"
    );
    assert_eq!(
        encendido
            .last()
            .and_then(|entrada| entrada["name"].as_str()),
        Some("correo_motor_estado"),
        "la herramienta del correo no va al final del catálogo"
    );
    let entrada = encendido.pop().expect("hay al menos una");
    assert!(
        entrada.get("outputSchema").is_none(),
        "la herramienta del correo declara esquema de salida: entonces tendría que estructurar"
    );
    let descripcion = entrada["description"].as_str().expect("tiene descripción");
    assert!(
        descripcion.contains("apagada"),
        "la descripción no dice que la lectura está apagada: {descripcion}"
    );
    assert_eq!(entrada["annotations"]["openWorldHint"], Value::Bool(false));
}

#[test]
fn lo_que_publica_el_binario_es_una_de_las_dos_listas_conocidas() {
    // `herramientas_por_entorno` mira el entorno del proceso, así que esta prueba no fija el
    // resultado: exige que sea una de las dos listas buenas y nunca una mezcla a medias.
    let publicado = nombres(&herramientas_por_entorno());
    assert!(
        publicado == nombres(&herramientas_con(false))
            || publicado == nombres(&herramientas_con(true)),
        "el binario publica un catálogo que no es ni el apagado ni el encendido: {publicado:?}"
    );
}

#[test]
fn un_nombre_desconocido_da_exactamente_el_texto_del_oraculo() {
    let registro = registro();
    let transporte = SinCredencial::nuevo();
    let largo = "a".repeat(300);
    let desconocidos = [
        "list_campus_changes",
        "",
        " ",
        "list_courses ",
        "List_Courses",
        "correo_motor_estado",
        "list_courses\u{0}",
        "💥",
        largo.as_str(),
    ];
    for nombre in desconocidos {
        let error = registro
            .invocar(
                &campus_protocol::Pedido {
                    nombre,
                    argumentos: &Value::Null,
                },
                &Contexto {
                    transporte: &transporte,
                    ahora: 0,
                    alcance: None,
                },
            )
            .err()
            .unwrap_or_else(|| panic!("«{nombre}» no está registrada y contestó"));
        assert_eq!(
            error.texto_wire(),
            format!("Unknown tool: {nombre}"),
            "el texto del nombre desconocido no es el del oráculo"
        );
    }
}

#[test]
fn un_nombre_conocido_nunca_contesta_el_texto_de_desconocido() {
    let registro = registro();
    let transporte = SinCredencial::nuevo();
    for nombre in HERRAMIENTAS_IMPLEMENTADAS {
        // `simulate_grade` no usa el transporte, así que contesta; las demás fallan por sesión.
        // Lo que se comprueba es que ninguna —ni con argumentos nulos— cae en «Unknown tool».
        let resultado = registro.invocar(
            &campus_protocol::Pedido {
                nombre,
                argumentos: &Value::Null,
            },
            &Contexto {
                transporte: &transporte,
                ahora: 0,
                alcance: None,
            },
        );
        if let Err(error) = resultado {
            assert!(
                !error.texto_wire().starts_with("Unknown tool:"),
                "{nombre} está implementada y contesta como desconocida"
            );
        }
    }
}
