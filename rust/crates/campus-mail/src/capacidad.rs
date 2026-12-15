//! El registro opt-in: apagado, este crate no publica nada.
//!
//! El módulo de correo del piloto **no se enciende solo**. Ni al instalar, ni al arrancar, ni porque
//! un cliente lo pida: se enciende con una variable de entorno, y mientras no esté puesta el
//! servidor publica exactamente las mismas herramientas que antes.
//!
//! Lo que se publica al encenderlo es **una** herramienta de estado, y es una decisión, no un
//! olvido: el permiso del proveedor no está demostrado, así que no hay ninguna herramienta de
//! lectura que anunciar. [`estado`] lo dice con esas palabras y con `lectura_disponible: false`.
//! Una herramienta que dijera lo contrario estaría anunciando lo que no hay, que es justo lo que
//! este repositorio no hace.
//!
//! El nombre es `correo_motor_estado` y **no** es el `correo_usc_estado` del servidor Python: aquel
//! habla de una sesión y un llavero que aquí no existen. No se reclama paridad con él.

use serde_json::{Value, json};

/// La variable que enciende el módulo.
pub const VARIABLE: &str = "CAMPUS_USC_RS_CORREO";

/// El nombre de la única herramienta que este crate publica.
pub const HERRAMIENTA: &str = "correo_motor_estado";

/// Si el módulo está encendido en este proceso.
#[must_use]
pub fn activa() -> bool {
    activa_con(std::env::var(VARIABLE).ok().as_deref())
}

/// Si un valor de la variable enciende el módulo.
///
/// Acepta lo mismo que el resto del proyecto: `1`, `si`, `sí`, `true`, `yes`, sin distinguir
/// mayúsculas ni espacios. Cualquier otra cosa —incluida una variable vacía— no enciende nada.
#[must_use]
pub fn activa_con(valor: Option<&str>) -> bool {
    let Some(valor) = valor else {
        return false;
    };
    matches!(
        valor.trim().to_lowercase().as_str(),
        "1" | "si" | "sí" | "true" | "yes"
    )
}

/// Las entradas de `tools/list` que añade este crate. Vacío si está apagado.
#[must_use]
pub fn herramientas() -> Vec<Value> {
    if activa() {
        herramientas_con(true)
    } else {
        Vec::new()
    }
}

/// Las entradas de `tools/list`, sin depender del entorno: sirve para probar las dos ramas.
#[must_use]
pub fn herramientas_con(activo: bool) -> Vec<Value> {
    if !activo {
        return Vec::new();
    }
    vec![json!({
        "name": HERRAMIENTA,
        "description": "Dice, sin red y sin devolver secretos, si el motor de correo del piloto \
    está encendido, qué puede hacer y qué le falta para poder leer un buzón real. En este piloto la \
    lectura está apagada a propósito: el permiso lo tiene que consentir el proveedor y no está \
    demostrado. No lee mensajes, no envía nada y no guarda tokens.",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "additionalProperties": false,
            "title": "correo_motor_estadoArguments",
        },
        "annotations": {
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false,
        },
    })]
}

/// El estado del motor, con lo que se puede y lo que no.
#[must_use]
pub fn estado() -> Value {
    json!({
        "modulo": "correo_usc_rust",
        "herramienta": HERRAMIENTA,
        "motor": "sintetico",
        "lectura_disponible": false,
        "lectura_motivo": "el permiso del proveedor no está demostrado: el motor solo se ha \
    probado contra un buzón sintético y un HTTP de bucle local",
        "escritura_disponible": false,
        "escritura_motivo": "no hay motor de escritura; guardar y enviar solo están simulados, \
    detrás de una aprobación humana",
        "proveedor_real": {
            "autorizado": false,
            "acciones_prohibidas": [
                "pedir un token",
                "abrir un navegador",
                "leer un buzón",
                "enviar correo",
                "usar el consentimiento de otro programa",
            ],
        },
        "transporte": {
            "implementado": true,
            "detalle": "HTTPS con rustls y las raíces dentro del binario; redirecciones sin seguir; \
    el token no sale de su dominio; tope de bytes por respuesta",
            "hosts": ["graph.microsoft.com"],
            "bucle_local_de_pruebas": "https con CA sintética, solo en las pruebas",
            "conexiones_en_reposo": 0,
            "buzon_real": false,
            "buzon_real_motivo": "el consentimiento del proveedor lo tiene que dar un administrador \
    del tenant; no está demostrado y no se ha pedido",
        },
        "envio": {
            "disponible": false,
            "motivo": "el transporte de envío existe y se prueba contra un servidor de laboratorio, \
    pero un buzón real sigue necesitando el consentimiento del tenant",
            "aprobaciones": "dos, una para el borrador y otra para el envío, atadas al contenido \
    exacto y de un solo uso",
            "modo_de_prueba": "remitente propio y destinatarios propios verificados por una persona; \
    sin Cc ni Cco",
            "idempotencia": "registro persistente; un envío ambiguo no se reintenta",
        },
        "red": "ninguna conexión en reposo; el transporte solo habla cuando se le pide y con la \
    política de destinos delante",
        "fixtures": "rust/fixtures/correo/correo_sintetico.json",
        "contrato": "portado de #39; la prueba diferencial compara el texto de cada rechazo",
        "secretos_expuestos": false,
    })
}

/// Ejecuta la herramienta si es la de este crate y el módulo está encendido.
///
/// Devuelve `None` cuando la herramienta no es de aquí **o** cuando el módulo está apagado: en los
/// dos casos, para el servidor es una herramienta que no existe.
#[must_use]
pub fn despachar(nombre: &str, argumentos: &Value) -> Option<Result<Value, String>> {
    despachar_con(activa(), nombre, argumentos)
}

/// Ejecuta la herramienta con el interruptor dado, sin mirar el entorno.
#[must_use]
pub fn despachar_con(
    activo: bool,
    nombre: &str,
    argumentos: &Value,
) -> Option<Result<Value, String>> {
    if nombre != HERRAMIENTA || !activo {
        return None;
    }
    if !argumentos.is_null()
        && !argumentos
            .as_object()
            .is_some_and(serde_json::Map::is_empty)
    {
        return Some(Err("correo_motor_estado no toma argumentos".to_owned()));
    }
    Some(Ok(estado()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn apagado_no_publica_nada_y_encendido_publica_una_sola_cosa() {
        assert_eq!(herramientas_con(false).len(), 0);
        let activas = herramientas_con(true);
        assert_eq!(activas.len(), 1);
        assert_eq!(activas[0]["name"], json!(HERRAMIENTA));
        assert_eq!(
            activas[0]["inputSchema"]["additionalProperties"],
            json!(false)
        );
        // Sin red: la anotación lo dice, y no es un detalle de estilo.
        assert_eq!(activas[0]["annotations"]["openWorldHint"], json!(false));
        assert_eq!(activas[0]["annotations"]["readOnlyHint"], json!(true));
    }

    #[test]
    fn el_interruptor_acepta_lo_mismo_que_el_resto_del_proyecto() {
        for encendido in [
            "1", "si", "SI", "sí", "Sí", "sÍ", "SÍ", "true", "TRUE", " Yes ",
        ] {
            assert!(
                activa_con(Some(encendido)),
                "{encendido} tendría que encender"
            );
        }
        for apagado in ["", "0", "no", "false", "quizá"] {
            assert!(
                !activa_con(Some(apagado)),
                "{apagado} no tendría que encender"
            );
        }
        assert!(!activa_con(None));
    }

    #[test]
    fn el_estado_no_promete_lo_que_no_hay_ni_ensena_secretos() {
        let estado = estado();
        assert_eq!(estado["lectura_disponible"], json!(false));
        assert_eq!(estado["escritura_disponible"], json!(false));
        assert_eq!(estado["proveedor_real"]["autorizado"], json!(false));
        assert_eq!(estado["secretos_expuestos"], json!(false));
        let texto = estado.to_string();
        for prohibido in ["access_token", "Bearer ", "refresh_token", "eyJ", "@usc.es"] {
            assert!(!texto.contains(prohibido), "el estado lleva «{prohibido}»");
        }
    }

    #[test]
    fn una_herramienta_ajena_no_se_despacha() {
        // Sin mirar el entorno: esta prueba no puede depender de cómo esté la máquina.
        assert!(despachar_con(true, "list_courses", &json!({})).is_none());
        assert!(
            despachar_con(false, HERRAMIENTA, &json!({})).is_none(),
            "apagado no despacha"
        );
        assert!(despachar_con(true, HERRAMIENTA, &json!({})).is_some());
    }

    #[test]
    fn los_argumentos_del_estado_estan_cerrados() {
        assert_eq!(
            despachar_con(true, HERRAMIENTA, &json!({"cuenta": "alumno@usc.test"})),
            Some(Err("correo_motor_estado no toma argumentos".to_owned()))
        );
        assert!(despachar_con(true, HERRAMIENTA, &json!({})).is_some_and(|r| r.is_ok()));
        assert!(despachar_con(true, HERRAMIENTA, &Value::Null).is_some_and(|r| r.is_ok()));
        assert!(despachar_con(false, HERRAMIENTA, &json!({})).is_none());
    }
}
