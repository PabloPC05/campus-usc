//! La interfaz del correo: lo que pinta el estado y lo que pinta la pantalla de acceso.
//!
//! Todo el JSON de estas pruebas es sintético y del dominio reservado `.test`. No hay ninguna
//! dirección real, ningún identificador de cliente y ninguna llamada a nada: estas pruebas
//! comprueban qué se pinta, y una fila inventada —una vía, una autoridad, una dirección— es
//! exactamente lo que tienen que cazar.

use campus_ui::Bloque;
use campus_ui::correo::{acceso, correo_estado};
use serde_json::{Value, json};

const SIN_DATO: &str = "no configurado";

/// El estado tal y como lo publica `correo_motor_estado`, copiado a mano para que esta prueba no
/// dependa del crate del motor: `campus-ui` solo ve un JSON y eso es parte del contrato.
fn estado_sintetico() -> Value {
    json!({
        "modulo": "correo_usc_rust",
        "herramienta": "correo_motor_estado",
        "motor": "sintetico",
        "lectura_disponible": false,
        "lectura_motivo": "el permiso del proveedor no está demostrado",
        "escritura_disponible": false,
        "escritura_motivo": "guardar y enviar solo están simulados",
        "red": "ninguna",
        "transporte": {
            "vias": ["imap", "graph"],
            "tls": false,
            "motivo": "no hay canal criptográfico",
        },
        "proveedor": {
            "conectado": false,
            "via": "sin_decidir",
            "aplicacion_propia": false,
            "variable_aplicacion": "MCP_USC_CORREO_CLIENT_ID",
            "cliente_reutilizado": "ninguno",
            "motivo": "sin aplicación registrada no se conecta",
        },
        "consentimiento": "no_verificado",
        "envio": {
            "modo_prueba": true,
            "aprobacion": "la exige el transporte de esta fase, ligada al contenido exacto",
            "destinatarios": "los restringe el transporte de esta fase; el contrato no restringe \
    destinatarios",
            "alcance": "plan de prueba sin copias y con direcciones propias verificadas",
        },
        "capacidades": [
            {
                "nombre": "lectura",
                "disponible": false,
                "motivo": "no hay consentimiento del proveedor demostrado y no hay canal TLS real",
            },
            {
                "nombre": "envio",
                "disponible": false,
                "motivo": "hoy el envío solo puede ser simulado",
            },
            {
                "nombre": "llavero",
                "disponible": false,
                "motivo": "fuera de este crate: es el módulo de sesión de #45",
            },
        ],
    })
}

fn bloque<'a>(bloques: &'a [Bloque], titulo: &str) -> &'a Bloque {
    bloques
        .iter()
        .find(|bloque| bloque.titulo == titulo)
        .unwrap_or_else(|| {
            panic!(
                "no hay bloque «{titulo}»; los que hay son {:?}",
                bloques
                    .iter()
                    .map(|bloque| bloque.titulo.as_str())
                    .collect::<Vec<_>>()
            )
        })
}

fn fila<'a>(bloque: &'a Bloque, etiqueta: &str) -> &'a campus_ui::Fila {
    bloque
        .filas
        .iter()
        .find(|fila| fila.etiqueta == etiqueta)
        .unwrap_or_else(|| {
            panic!(
                "el bloque «{}» no tiene la fila «{etiqueta}»; tiene {:?}",
                bloque.titulo,
                bloque
                    .filas
                    .iter()
                    .map(|fila| fila.etiqueta.as_str())
                    .collect::<Vec<_>>()
            )
        })
}

fn textos(bloques: &[Bloque]) -> String {
    bloques
        .iter()
        .map(Bloque::texto)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn el_estado_pinta_modulo_transporte_proveedor_consentimiento_y_aprobacion() {
    let bloques = correo_estado(&estado_sintetico());
    let titulos: Vec<&str> = bloques
        .iter()
        .map(|bloque| bloque.titulo.as_str())
        .collect();
    assert_eq!(
        &titulos[..5],
        [
            "Estado del módulo",
            "Transporte",
            "Proveedor",
            "Consentimiento",
            "Aprobación y envío",
        ],
        "el orden de los bloques es el de lectura: módulo, transporte, proveedor, consentimiento y \
aprobación"
    );

    let modulo = bloque(&bloques, "Estado del módulo");
    assert_eq!(fila(modulo, "módulo").valor, "correo_usc_rust");
    assert_eq!(fila(modulo, "herramienta").valor, "correo_motor_estado");
    assert_eq!(fila(modulo, "motor").valor, "sintetico");
    assert_eq!(fila(modulo, "lectura").valor, "no");
    assert_eq!(
        fila(modulo, "lectura").aviso.as_deref(),
        Some("el permiso del proveedor no está demostrado"),
        "el motivo de la lectura tiene que viajar pegado a la fila"
    );
    assert_eq!(fila(modulo, "escritura").valor, "no");

    let transporte = bloque(&bloques, "Transporte");
    assert_eq!(fila(transporte, "vías").valor, "imap, graph");
    assert_eq!(fila(transporte, "tls").valor, "no");
    assert_eq!(
        fila(transporte, "tls").aviso.as_deref(),
        Some("no hay canal criptográfico")
    );

    let proveedor = bloque(&bloques, "Proveedor");
    assert_eq!(fila(proveedor, "conectado").valor, "no");
    assert_eq!(
        fila(proveedor, "conectado").aviso.as_deref(),
        Some("sin aplicación registrada no se conecta")
    );
    assert_eq!(fila(proveedor, "aplicación propia").valor, "no");
    assert_eq!(
        fila(proveedor, "vía").valor,
        SIN_DATO,
        "«sin_decidir» no es una vía"
    );
    assert_eq!(fila(proveedor, "cliente reutilizado").valor, "ninguno");

    let consentimiento = bloque(&bloques, "Consentimiento");
    assert_eq!(
        fila(consentimiento, "consentimiento").valor,
        "no verificado"
    );
    assert!(
        fila(consentimiento, "consentimiento").aviso.is_some(),
        "un consentimiento sin verificar tiene que advertirse"
    );

    let envio = bloque(&bloques, "Aprobación y envío");
    assert_eq!(fila(envio, "modo de prueba").valor, "sí");
    // La pantalla atribuye la restricción a quien la pone: si alguien la volviera a pintar como
    // garantía del motor, esta prueba lo dice.
    assert!(
        fila(envio, "aprobación").valor.contains("transporte"),
        "la aprobación la exige el transporte de esta fase, no el motor"
    );
    assert!(
        fila(envio, "destinatarios").valor.contains("transporte"),
        "los destinatarios los restringe el transporte de esta fase"
    );
    assert_eq!(
        fila(envio, "alcance").valor,
        "plan de prueba sin copias y con direcciones propias verificadas"
    );
}

#[test]
fn hay_una_ficha_por_capacidad_y_ninguna_se_pinta_como_disponible() {
    let bloques = correo_estado(&estado_sintetico());
    let fichas: Vec<&Bloque> = bloques
        .iter()
        .filter(|bloque| bloque.titulo.starts_with("Capacidad: "))
        .collect();
    assert_eq!(
        fichas.len(),
        3,
        "el estado trae tres capacidades y se pintan tres"
    );
    assert_eq!(
        fichas
            .iter()
            .map(|ficha| ficha.titulo.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Capacidad: lectura",
            "Capacidad: envio",
            "Capacidad: llavero"
        ]
    );
    for ficha in &fichas {
        assert_eq!(
            fila(ficha, "disponible").valor,
            "no",
            "«{}» no puede pintarse como disponible",
            ficha.titulo
        );
        assert_eq!(
            fila(ficha, "motivo").aviso.as_deref(),
            Some("no disponible"),
            "la ficha de «{}» tiene que llevar su aviso",
            ficha.titulo
        );
        assert!(
            !fila(ficha, "motivo").valor.trim().is_empty()
                && fila(ficha, "motivo").valor != SIN_DATO,
            "la ficha de «{}» viene sin motivo y un motivo vacío no explica nada",
            ficha.titulo
        );
    }
    assert!(
        !textos(&bloques)
            .lines()
            .any(|linea| linea.contains("disponible: sí")),
        "ninguna línea del estado puede decir que algo está disponible"
    );
}

#[test]
fn una_capacidad_sin_dato_no_se_pinta_como_disponible() {
    // Sin el campo `disponible` y sin motivo: la duda no se resuelve a favor de lo que no consta.
    let valor = json!({
        "capacidades": [
            {"nombre": "lectura"},
            {"nombre": "borrador", "disponible": false},
        ],
    });
    let bloques = correo_estado(&valor);
    let fichas: Vec<&Bloque> = bloques
        .iter()
        .filter(|bloque| bloque.titulo.starts_with("Capacidad: "))
        .collect();
    assert_eq!(fichas.len(), 2);
    for ficha in &fichas {
        assert_ne!(
            fila(ficha, "disponible").valor,
            "sí",
            "«{}» no puede pintarse como disponible",
            ficha.titulo
        );
        assert_eq!(fila(ficha, "motivo").valor, SIN_DATO);
        assert_eq!(
            fila(ficha, "motivo").aviso.as_deref(),
            Some("no disponible")
        );
    }
    assert_eq!(
        fila(fichas[0], "disponible").valor,
        SIN_DATO,
        "sin el campo `disponible` la fila no se rellena"
    );
    assert_eq!(
        fila(fichas[1], "disponible").valor,
        "no",
        "un `disponible: false` explícito se pinta como «no»"
    );
}

#[test]
fn el_acceso_pinta_las_siete_filas_de_la_pantalla() {
    let completo = json!({
        "via": "imap",
        "autoridad": "autoridad-sintetica.test",
        "aplicacion_propia": true,
        "alcance_minimo": ["Mail.Read"],
        "consentimiento": "verificado",
        "llavero": "llavero-del-sistema",
        "envio": {"modo_prueba": true},
    });
    let bloques = acceso(&completo);
    let titulos: Vec<&str> = bloques
        .iter()
        .map(|bloque| bloque.titulo.as_str())
        .collect();
    assert_eq!(titulos, vec!["Acceso y configuración", "Para conectarlo"]);

    let pantalla = bloque(&bloques, "Acceso y configuración");
    let etiquetas: Vec<&str> = pantalla
        .filas
        .iter()
        .map(|fila| fila.etiqueta.as_str())
        .collect();
    assert_eq!(
        etiquetas,
        vec![
            "vía",
            "autoridad",
            "aplicación propia",
            "alcance mínimo",
            "consentimiento",
            "llavero",
            "modo de prueba",
        ]
    );
    assert_eq!(fila(pantalla, "vía").valor, "imap");
    assert_eq!(
        fila(pantalla, "autoridad").valor,
        "autoridad-sintetica.test"
    );
    assert_eq!(fila(pantalla, "aplicación propia").valor, "sí");
    assert_eq!(fila(pantalla, "alcance mínimo").valor, "Mail.Read");
    assert_eq!(fila(pantalla, "consentimiento").valor, "verificado");
    assert_eq!(fila(pantalla, "llavero").valor, "llavero-del-sistema");
    assert_eq!(fila(pantalla, "modo de prueba").valor, "sí");

    let pasos = bloque(&bloques, "Para conectarlo");
    assert_eq!(
        pasos.filas.len(),
        1,
        "con todo configurado el bloque no inventa pasos: {pasos:?}"
    );
    assert_eq!(pasos.filas[0].etiqueta, "nada pendiente");
}

#[test]
fn un_dato_ausente_dice_no_configurado_y_no_se_inventa_ni_una_direccion() {
    let bloques = acceso(&json!({"envio": {"modo_prueba": true}}));
    let pantalla = bloque(&bloques, "Acceso y configuración");
    for etiqueta in [
        "vía",
        "autoridad",
        "aplicación propia",
        "alcance mínimo",
        "consentimiento",
        "llavero",
    ] {
        assert_eq!(
            fila(pantalla, etiqueta).valor,
            SIN_DATO,
            "«{etiqueta}» no viene en el JSON y no se puede rellenar"
        );
    }
    assert_eq!(
        fila(pantalla, "modo de prueba").valor,
        "sí",
        "lo que sí viene se pinta tal cual"
    );

    // Sin dato, todo son pasos: uno por cada hueco, y ninguno inventado de más.
    let pasos = bloque(&bloques, "Para conectarlo");
    let etiquetas: Vec<&str> = pasos
        .filas
        .iter()
        .map(|fila| fila.etiqueta.as_str())
        .collect();
    assert_eq!(
        etiquetas,
        vec![
            "vía",
            "aplicación propia",
            "autoridad",
            "alcance mínimo",
            "consentimiento",
            "llavero",
        ]
    );

    let texto = textos(&bloques).to_ascii_lowercase();
    assert!(
        !texto.contains('@'),
        "la pantalla no puede llevar ninguna dirección de correo, y menos aún inventada"
    );
    assert!(
        !texto.contains("http"),
        "la pantalla no inventa una URL de autorización"
    );

    // Un valor que no es un objeto tampoco revienta ni se rellena.
    for raro in [Value::Null, json!("texto"), json!([1, 2])] {
        let bloques = acceso(&raro);
        let pantalla = bloque(&bloques, "Acceso y configuración");
        assert_eq!(fila(pantalla, "vía").valor, SIN_DATO);
        assert_eq!(fila(pantalla, "autoridad").valor, SIN_DATO);
    }
}

#[test]
fn la_via_desconocida_no_se_elige_por_su_cuenta() {
    let bloques = acceso(&json!({"via": "pop3", "envio": {"modo_prueba": true}}));
    let pantalla = bloque(&bloques, "Acceso y configuración");
    assert_eq!(fila(pantalla, "vía").valor, SIN_DATO);
    assert_eq!(
        fila(pantalla, "vía").aviso.as_deref(),
        Some("la respuesta no dice imap ni graph"),
        "una vía que no es imap ni graph no se convierte en una: se avisa"
    );
    let pasos = bloque(&bloques, "Para conectarlo");
    assert!(
        pasos.filas.iter().any(|fila| fila.etiqueta == "vía"),
        "una vía imposible sigue siendo un paso pendiente"
    );
}
