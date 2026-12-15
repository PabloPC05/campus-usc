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
//!
//! [`Capacidad`] y [`capacidades`] son el inventario de lo que este árbol tiene identificado. Cada
//! capacidad lleva su motivo y todas vienen apagadas: el registro no es una lista de deseos, es la
//! lista de lo que falta, para que nadie tenga que deducirlo leyendo el código.
//!
//! Esta fase no publica ninguna herramienta de lectura ni de envío: solo la de estado, porque no
//! hay consentimiento del proveedor demostrado ni canal TLS real, y anunciar una lectura o un envío
//! sería anunciar lo que no hay.

use serde_json::{Value, json};

/// La variable que enciende el módulo.
pub const VARIABLE: &str = "CAMPUS_USC_RS_CORREO";

/// El nombre de la única herramienta que este crate publica.
pub const HERRAMIENTA: &str = "correo_motor_estado";

/// La variable de `#39` que nombra la aplicación registrada. Aquí no se lee: solo se dice que
/// falta, porque sin ella no hay conexión.
const VARIABLE_APLICACION: &str = "MCP_USC_CORREO_CLIENT_ID";

/// El motivo de las capacidades que dependen de hablar con el proveedor.
///
/// Las dos cosas van juntas a propósito: sin consentimiento no hay permiso, y sin canal
/// criptográfico no hay por dónde pedirlo. Decir solo una de las dos dejaría la impresión de que
/// basta con arreglar la otra.
const MOTIVO_SIN_PROVEEDOR: &str =
    "no hay consentimiento del proveedor demostrado y no hay canal TLS real";

/// El motivo de las capacidades que el motor sí ejercita, pero solo contra datos sintéticos.
const MOTIVO_SOLO_SINTETICO: &str = "el motor la hace sobre datos sintéticos; el proveedor no";

/// El motivo de `transporte_tls`; se repite en el bloque `transporte` del estado.
const MOTIVO_TRANSPORTE: &str = "el contrato existe y el canal criptográfico no está implementado: falta una biblioteca TLS \
auditada, y eso es una decisión, no un olvido";

/// El motivo de `proveedor_propio`; se repite en el bloque `proveedor` del estado.
const MOTIVO_PROVEEDOR: &str = "no hay aplicación registrada: sin MCP_USC_CORREO_CLIENT_ID no se \
conecta, y el cliente de Thunderbird no se reutiliza";

/// Una capacidad de este árbol: qué es, si está disponible y por qué no lo está.
///
/// `disponible` es un dato del registro, no del deseo: para ponerlo a `true` hace falta una prueba
/// contra el proveedor, con su consentimiento, y hoy no existe ninguna. Mientras tanto el campo se
/// queda apagado y el motivo explica qué falta exactamente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capacidad {
    /// El nombre estable de la capacidad (`lectura`, `busqueda`, …), en minúsculas y sin espacios.
    pub nombre: &'static str,
    /// Si se puede ejercer de verdad en este árbol.
    pub disponible: bool,
    /// Qué falta, o sobre qué datos se ejerce. Nunca vacío.
    pub motivo: &'static str,
}

/// El inventario de capacidades, con su nombre y el motivo por el que están como están.
///
/// El orden es el de la conversación: primero lo que se leería, después lo que se buscaría, luego
/// el cuerpo y los adjuntos, después las escrituras, y al final las tres piezas que ni siquiera son
/// de este crate pero que el estado tiene que nombrar.
const REGISTRO: [(&str, &str); 9] = [
    ("lectura", MOTIVO_SIN_PROVEEDOR),
    (
        "busqueda",
        "la consulta se compone y el buzón no se toca: no hay consentimiento del proveedor \
demostrado y no hay canal TLS real",
    ),
    ("lectura_de_cuerpo", MOTIVO_SOLO_SINTETICO),
    ("adjuntos", MOTIVO_SOLO_SINTETICO),
    (
        "borrador",
        "hoy solo el motor sintético la simula, con aprobación humana ligada al contenido; el plan \
de prueba sin copias y con direcciones propias verificadas lo pone el transporte de esta fase \
(crates/campus-transporte::envio), y el contrato del motor no restringe destinatarios",
    ),
    (
        "envio",
        "hoy el envío solo puede ser simulado: la restricción de destinatarios, la ausencia de \
copias y la aprobación ligada al contenido son del transporte de esta fase (crates/campus-transporte, \
plan de prueba sin copias y con direcciones propias verificadas), no del contrato genérico del motor, \
que no restringe destinatarios",
    ),
    ("transporte_tls", MOTIVO_TRANSPORTE),
    ("proveedor_propio", MOTIVO_PROVEEDOR),
    (
        "llavero",
        "fuera de este crate: es el módulo de sesión de #45",
    ),
];

/// Las capacidades reales de este árbol, todas apagadas y todas con su motivo.
#[must_use]
pub fn capacidades() -> Vec<Capacidad> {
    REGISTRO
        .into_iter()
        .map(|(nombre, motivo)| Capacidad {
            nombre,
            // Ninguna pasa de aquí: no hay ni una prueba contra un proveedor con consentimiento.
            disponible: false,
            motivo,
        })
        .collect()
}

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
///
/// Las claves que ya estaban siguen con su nombre y su sentido: quitar una rompería a quien la lea
/// y renombrarla sería peor. Lo que se añade es el inventario de capacidades, el transporte, el
/// proveedor, el consentimiento y las condiciones del envío, para que la interfaz no tenga que
/// adivinar nada ni rellenar huecos.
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
        "capacidades": capacidades_json(),
        "transporte": {
            "vias": ["imap", "graph"],
            "tls": false,
            "motivo": MOTIVO_TRANSPORTE,
        },
        "proveedor": {
            "conectado": false,
            "via": "sin_decidir",
            "aplicacion_propia": false,
            "variable_aplicacion": VARIABLE_APLICACION,
            "cliente_reutilizado": "ninguno: no se reutiliza el cliente de Thunderbird ni el de \
    ningún otro programa",
            "motivo": MOTIVO_PROVEEDOR,
        },
        "consentimiento": "no_verificado",
        // Lo que sigue no son garantías del motor: el contrato de `campus-mail` admite `cc` y `cco`
        // en un borrador y no restringe destinatarios, y la firma del motor pide una aprobación por
        // acción pero no puede saber quién la emitió. La restricción de destinatarios y la
        // aprobación ligada al contenido las pone el transporte de esta fase, y aquí se dice de
        // quién es cada cosa.
        "envio": {
            "modo_prueba": true,
            "aprobacion": "la firma del motor ya exige una aprobación por acción; el transporte de \
    esta fase (crates/campus-transporte::envio) además la liga al contenido exacto y la gasta una sola \
    vez; ni una cosa ni la otra demuestran que la viera una persona distinta del proceso",
            "destinatarios": "los restringe el transporte de esta fase a direcciones propias \
    verificadas y sin copia; el contrato genérico del motor no restringe destinatarios",
            "alcance": "plan de prueba de crates/campus-transporte::envio: un destinatario propio \
    verificado, sin cc ni cco, asunto con [TEST], aprobación humana que se gasta al usarla y ejecutor \
    bloqueado; el borrador del contrato de campus-mail sigue admitiendo cc y cco",
        },
        "red": "ninguna: no hay biblioteca de red ni canal criptográfico; el árbol de \
    dependencias no tiene cliente HTTP, y el HTTP/1.1 que hay en campus-transporte es un contrato \
    que solo tiene dobles de prueba",
        "fixtures": "rust/fixtures/correo/correo_sintetico.json",
        "contrato": "portado de #39; la prueba diferencial compara el texto de cada rechazo",
        "secretos_expuestos": false,
    })
}

/// El registro como lo lee la interfaz: una lista de objetos, ni más ni menos que campos.
fn capacidades_json() -> Value {
    Value::Array(
        capacidades()
            .into_iter()
            .map(|capacidad| {
                json!({
                    "nombre": capacidad.nombre,
                    "disponible": capacidad.disponible,
                    "motivo": capacidad.motivo,
                })
            })
            .collect(),
    )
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
    fn encendido_publica_exactamente_correo_motor_estado() {
        let nombres: Vec<String> = herramientas_con(true)
            .iter()
            .filter_map(|entrada| entrada["name"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(nombres, vec!["correo_motor_estado".to_owned()]);
        assert!(
            herramientas_con(false).is_empty(),
            "apagado no se anuncia ni la de estado"
        );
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
    fn el_registro_de_capacidades_esta_completo_y_todas_vienen_apagadas_con_motivo() {
        let registro = capacidades();
        let nombres: Vec<&str> = registro.iter().map(|capacidad| capacidad.nombre).collect();
        assert_eq!(
            nombres,
            vec![
                "lectura",
                "busqueda",
                "lectura_de_cuerpo",
                "adjuntos",
                "borrador",
                "envio",
                "transporte_tls",
                "proveedor_propio",
                "llavero",
            ],
            "una capacidad que falte aquí es una capacidad que la interfaz no podrá contar"
        );
        for capacidad in &registro {
            assert!(
                !capacidad.disponible,
                "«{}» no puede estar disponible: no hay prueba contra el proveedor",
                capacidad.nombre
            );
            assert!(
                !capacidad.motivo.trim().is_empty(),
                "«{}» viene sin motivo, y un motivo vacío no explica nada",
                capacidad.nombre
            );
        }
    }

    #[test]
    fn el_estado_lleva_capacidades_transporte_proveedor_consentimiento_y_envio() {
        let estado = estado();
        // Lo que ya estaba no se ha ido: si alguien renombra una clave, esta prueba lo dice.
        for clave in [
            "modulo",
            "herramienta",
            "motor",
            "lectura_disponible",
            "lectura_motivo",
            "escritura_disponible",
            "escritura_motivo",
            "proveedor_real",
            "red",
            "fixtures",
            "contrato",
            "secretos_expuestos",
        ] {
            assert!(
                estado.get(clave).is_some(),
                "el estado ha perdido la clave «{clave}»"
            );
        }
        let capacidades_json = estado["capacidades"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert_eq!(capacidades_json.len(), capacidades().len());
        for capacidad in &capacidades_json {
            for clave in ["nombre", "disponible", "motivo"] {
                assert!(
                    capacidad.get(clave).is_some(),
                    "una capacidad del estado viene sin «{clave}»"
                );
            }
            assert_eq!(capacidad["disponible"], json!(false));
            assert!(
                capacidad["motivo"]
                    .as_str()
                    .is_some_and(|motivo| !motivo.trim().is_empty()),
                "el motivo de una capacidad del estado no puede ser vacío"
            );
        }
        assert_eq!(estado["transporte"]["tls"], json!(false));
        assert_eq!(estado["transporte"]["vias"], json!(["imap", "graph"]));
        assert_eq!(estado["proveedor"]["conectado"], json!(false));
        assert_eq!(estado["proveedor"]["aplicacion_propia"], json!(false));
        assert_eq!(estado["consentimiento"], json!("no_verificado"));
        assert_eq!(estado["envio"]["modo_prueba"], json!(true));
        for clave in ["aprobacion", "destinatarios", "alcance"] {
            assert!(
                estado["envio"].get(clave).is_some(),
                "el bloque de envío viene sin «{clave}»"
            );
        }
    }

    #[test]
    fn el_envio_dice_que_la_restriccion_es_del_transporte_y_no_del_contrato() {
        let estado = estado();
        let envio = estado["envio"]
            .as_object()
            .expect("el bloque de envío es un objeto");
        let texto = |clave: &str| {
            envio
                .get(clave)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("el bloque de envío no trae «{clave}» como texto"))
                .to_owned()
        };
        for clave in ["aprobacion", "destinatarios", "alcance"] {
            assert!(
                texto(clave).contains("transporte"),
                "«{clave}» tiene que decir que la restricción es del transporte de esta fase"
            );
        }
        assert!(
            texto("destinatarios").contains("no restringe destinatarios"),
            "los destinatarios no los restringe el contrato del motor: {:?}",
            texto("destinatarios")
        );
        assert!(
            texto("aprobacion").contains("firma del motor ya exige"),
            "la firma del motor sí pide aprobación; lo que el transporte añade es ligarla: {:?}",
            texto("aprobacion")
        );
        assert!(
            texto("aprobacion").contains("demuestran que la viera una persona"),
            "la aprobación no puede leerse como garantía de quién la emitió: {:?}",
            texto("aprobacion")
        );
        assert!(
            texto("alcance").contains("campus-transporte") && texto("alcance").contains("cc"),
            "el alcance tiene que nombrar el plan de prueba y la copia que el contrato sí admite"
        );
        // Las dos frases viejas prometían como si fueran del motor: no pueden volver sin que falle.
        assert_ne!(
            texto("destinatarios"),
            "solo direcciones propias verificadas"
        );
        assert_ne!(texto("aprobacion"), "obligatoria");

        let motivo = |nombre: &str| {
            capacidades()
                .into_iter()
                .find(|capacidad| capacidad.nombre == nombre)
                .map(|capacidad| capacidad.motivo.to_owned())
                .unwrap_or_default()
        };
        for nombre in ["envio", "borrador"] {
            let motivo = motivo(nombre);
            assert!(
                motivo.contains("transporte") && motivo.contains("contrato"),
                "el motivo de «{nombre}» tiene que atribuir la restricción al transporte y decir \
qué hace el contrato: {motivo:?}"
            );
            assert!(
                !motivo.contains("requiere aprobación humana ligada al contenido, modo de prueba"),
                "el motivo de «{nombre}» no puede presentar la restricción como si fuera del motor"
            );
        }
        assert!(
            motivo("envio").contains("no restringe destinatarios"),
            "el motivo del envío tiene que decir que el contrato no restringe destinatarios"
        );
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
    fn el_estado_no_lleva_direcciones_ni_identificadores_de_cliente() {
        let texto = estado().to_string();
        // Una arroba en el estado solo podría venir de una dirección de correo: no hay ninguna.
        assert!(
            !texto.contains('@'),
            "el estado no puede llevar ninguna dirección de correo"
        );
        for forma in ["client_secret", "password", "contraseña", "secret="] {
            assert!(!texto.contains(forma), "el estado lleva «{forma}»");
        }
        // El nombre de la variable de #39 sí se nombra —es lo que falta, no un secreto—, pero
        // ningún valor con pinta de identificador.
        let sin_variable = texto.replace(VARIABLE_APLICACION, "");
        assert!(
            !sin_variable.to_ascii_lowercase().contains("client_id"),
            "fuera del nombre de la variable no hay identificador de cliente"
        );
        assert!(
            !contiene_uuid(&texto),
            "el estado no puede llevar un identificador con forma de UUID"
        );
    }

    /// Busca el patrón 8-4-4-4-12 en hexadecimal: es la forma que tienen los identificadores de
    /// cliente y los identificadores de tenant de los proveedores.
    fn contiene_uuid(texto: &str) -> bool {
        let bytes = texto.as_bytes();
        let grupos = [8usize, 4, 4, 4, 12];
        let mut inicio = 0usize;
        while inicio + 36 <= bytes.len() {
            let mut cursor = inicio;
            let mut cuadra = true;
            for (indice, largo) in grupos.iter().enumerate() {
                if indice > 0 {
                    cuadra = bytes.get(cursor) == Some(&b'-');
                    cursor += 1;
                }
                if !cuadra {
                    break;
                }
                let fin = cursor + largo;
                let Some(tramo) = bytes.get(cursor..fin) else {
                    cuadra = false;
                    break;
                };
                if !tramo.iter().all(u8::is_ascii_hexdigit) {
                    cuadra = false;
                    break;
                }
                cursor = fin;
            }
            if cuadra {
                return true;
            }
            inicio += 1;
        }
        false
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
