//! La interfaz del módulo de correo: su estado y su pantalla de acceso.
//!
//! Aquí no hay toolkit, ni colores, ni botones: son las mismas [`Fila`]s que pinta la terminal y
//! que pintará la ventana futura. Las dos funciones se alimentan del JSON de
//! `correo_motor_estado` (lo escribe `campus_mail::capacidad::estado`) y de ningún otro sitio,
//! porque este crate solo depende de valores JSON: si la presentación necesitara el motor o el
//! SDK, esa frontera ya estaría rota.
//!
//! La regla que comparten las dos: **una fila no rellena un hueco**. Cuando el JSON no trae el dato,
//! la fila dice «no configurado»; lo único que esta capa pone de su cosecha son las palabras que
//! dicen qué falta, nunca un valor, y nunca una dirección.

use serde_json::Value;

use crate::{Bloque, Fila};

/// Lo que dice una fila cuando el JSON no trae el dato. No es un valor por defecto: es la
/// confesión de que no hay dato, y evita que una pantalla invente una vía o una autoridad.
const SIN_DATO: &str = "no configurado";

/// Las vías que esta pantalla sabe nombrar. Cualquier otra cosa se pinta como no configurada:
/// elegir por cuenta propia sería decidir algo que solo puede decidir el proveedor.
const VIAS: [&str; 2] = ["imap", "graph"];

/// El estado del motor tal y como lo publica `correo_motor_estado`.
///
/// Los bloques van en el orden en que se leen: el módulo, el transporte, el proveedor, el
/// consentimiento, la aprobación de escritura y, al final, una ficha por capacidad con el
/// motivo de las que no están disponibles. Si el valor no trae capacidades no se inventa
/// ninguna: se pintan los cinco bloques y ya está.
#[must_use]
pub fn correo_estado(valor: &Value) -> Vec<Bloque> {
    let mut salida = vec![
        bloque_modulo(valor),
        bloque_transporte(valor),
        bloque_proveedor(valor),
        bloque_consentimiento(valor),
        bloque_envio(valor),
    ];
    if let Some(capacidades) = valor.get("capacidades").and_then(Value::as_array) {
        salida.extend(capacidades.iter().map(bloque_capacidad));
    }
    salida
}

/// La pantalla de acceso y configuración, y nada más.
///
/// Es la única interfaz de esta fase, así que no mezcla el inventario de capacidades ni el
/// estado del motor: solo lo que hace falta para conectar —vía, autoridad, aplicación propia,
/// alcance mínimo, consentimiento, llavero y modo de prueba— y, en un bloque aparte, qué tiene
/// que hacer la persona. Los pasos se deducen de lo que falta en el propio JSON; si no falta
/// nada, lo dice en lugar de inventarse un paso.
#[must_use]
pub fn acceso(valor: &Value) -> Vec<Bloque> {
    let mut pantalla = Bloque::nuevo("Acceso y configuración");
    pantalla.filas.push(fila_via(valor));
    pantalla.filas.push(Fila {
        etiqueta: "autoridad".to_owned(),
        valor: dato(valor, &["autoridad", "proveedor.autoridad"]),
        aviso: None,
    });
    pantalla.filas.push(fila_aplicacion(valor));
    pantalla.filas.push(Fila {
        etiqueta: "alcance mínimo".to_owned(),
        valor: dato(
            valor,
            &["alcance", "alcance_minimo", "proveedor.alcance_minimo"],
        ),
        aviso: None,
    });
    pantalla.filas.push(fila_consentimiento(valor));
    pantalla.filas.push(Fila {
        etiqueta: "llavero".to_owned(),
        valor: dato(valor, &["llavero", "sesion.llavero"]),
        aviso: None,
    });
    pantalla.filas.push(fila_modo_prueba(valor));
    vec![pantalla, bloque_pasos(valor)]
}

fn bloque_modulo(valor: &Value) -> Bloque {
    let mut bloque = Bloque::nuevo("Estado del módulo")
        .con("módulo", dato(valor, &["modulo"]))
        .con("herramienta", dato(valor, &["herramienta"]))
        .con("motor", dato(valor, &["motor"]))
        .con("red", dato(valor, &["red"]));
    bloque.filas.push(fila_disponible(
        valor,
        "lectura",
        "lectura_disponible",
        "lectura_motivo",
    ));
    bloque.filas.push(fila_disponible(
        valor,
        "escritura",
        "escritura_disponible",
        "escritura_motivo",
    ));
    bloque
}

fn bloque_transporte(valor: &Value) -> Bloque {
    let mut bloque =
        Bloque::nuevo("Transporte").con("vías", dato(valor, &["transporte.vias", "vias"]));
    bloque.filas.push(fila_disponible(
        valor,
        "tls",
        "transporte.tls",
        "transporte.motivo",
    ));
    bloque
}

fn bloque_proveedor(valor: &Value) -> Bloque {
    let mut bloque = Bloque::nuevo("Proveedor");
    bloque.filas.push(fila_disponible(
        valor,
        "conectado",
        "proveedor.conectado",
        "proveedor.motivo",
    ));
    bloque.filas.push(fila_via(valor));
    bloque.filas.push(fila_aplicacion(valor));
    bloque = bloque.con(
        "cliente reutilizado",
        dato(valor, &["proveedor.cliente_reutilizado"]),
    );
    bloque
}

fn bloque_consentimiento(valor: &Value) -> Bloque {
    Bloque {
        titulo: "Consentimiento".to_owned(),
        filas: vec![fila_consentimiento(valor)],
    }
}

fn bloque_envio(valor: &Value) -> Bloque {
    let mut bloque = Bloque::nuevo("Aprobación y envío");
    bloque.filas.push(fila_modo_prueba(valor));
    bloque = bloque.con("aprobación", dato(valor, &["envio.aprobacion"]));
    bloque = bloque.con("destinatarios", dato(valor, &["envio.destinatarios"]));
    // El alcance dice de quién es cada restricción; sin él la pantalla parece una garantía del
    // motor, y la garantía está en el transporte de esta fase.
    bloque.con("alcance", dato(valor, &["envio.alcance"]))
}

/// Una capacidad, con su motivo al lado: lo que no hay se dice en su propia ficha.
fn bloque_capacidad(capacidad: &Value) -> Bloque {
    let disponible = capacidad.get("disponible").and_then(Value::as_bool);
    let mut bloque = Bloque::nuevo(format!("Capacidad: {}", dato(capacidad, &["nombre"])));
    bloque.filas.push(Fila {
        etiqueta: "disponible".to_owned(),
        valor: si_no(disponible),
        aviso: None,
    });
    bloque.filas.push(Fila {
        etiqueta: "motivo".to_owned(),
        valor: dato(capacidad, &["motivo"]),
        // Un `disponible` ausente o falso se pinta como no disponible: la duda no se resuelve
        // a favor de lo que no está probado.
        aviso: match disponible {
            Some(true) => None,
            _ => Some("no disponible".to_owned()),
        },
    });
    bloque
}

/// Los pasos se deducen de los huecos del JSON. No hay texto fijo que finja un camino hecho.
fn bloque_pasos(valor: &Value) -> Bloque {
    let mut bloque = Bloque::nuevo("Para conectarlo");
    if !via_conocida(valor) {
        bloque.filas.push(paso(
            "vía",
            "elige imap o graph según lo que el proveedor permita",
        ));
    }
    if !es_si(valor, &["aplicacion_propia", "proveedor.aplicacion_propia"]) {
        bloque.filas.push(paso(
            "aplicación propia",
            "registra una aplicación propia y deja su identificador en \
MCP_USC_CORREO_CLIENT_ID",
        ));
    }
    if !hay_dato(valor, &["autoridad", "proveedor.autoridad"]) {
        bloque.filas.push(paso(
            "autoridad",
            "di qué autoridad del proveedor firma el consentimiento",
        ));
    }
    if !hay_dato(
        valor,
        &["alcance", "alcance_minimo", "proveedor.alcance_minimo"],
    ) {
        bloque.filas.push(paso(
            "alcance mínimo",
            "pide solo el alcance de lectura que el proveedor conceda",
        ));
    }
    if !consentimiento_verificado(valor) {
        bloque.filas.push(paso(
            "consentimiento",
            "consigue el consentimiento del proveedor: nadie lo ha verificado en este árbol",
        ));
    }
    if !hay_dato(valor, &["llavero", "sesion.llavero"]) {
        bloque.filas.push(paso(
            "llavero",
            "decide dónde se guarda el testigo: el llavero es del módulo de sesión, no de este \
crate",
        ));
    }
    if !es_si(valor, &["envio.modo_prueba", "modo_prueba"]) {
        bloque.filas.push(paso(
            "modo de prueba",
            "enciende el modo de prueba antes de escribir a nadie",
        ));
    }
    if bloque.filas.is_empty() {
        bloque.filas.push(paso(
            "nada pendiente",
            "esta pantalla tiene todo lo que pide; el consentimiento sigue siendo del proveedor",
        ));
    }
    bloque
}

/// Una fila de sí/no con su motivo al lado cuando la respuesta reconoce que no hay.
fn fila_disponible(valor: &Value, etiqueta: &str, ruta: &str, ruta_motivo: &str) -> Fila {
    let disponible = valor_booleano(valor, ruta);
    Fila {
        etiqueta: etiqueta.to_owned(),
        valor: si_no(disponible),
        aviso: match disponible {
            Some(false) => Some(dato(valor, &[ruta_motivo])),
            _ => None,
        },
    }
}

fn fila_via(valor: &Value) -> Fila {
    let crudo = primer_valor(valor, &["via", "proveedor.via", "transporte.via"])
        .and_then(Value::as_str)
        .map(|via| via.trim().to_ascii_lowercase());
    let (valor, aviso) = match crudo.as_deref() {
        Some(via) if VIAS.contains(&via) => (via.to_owned(), None),
        Some(_) => (
            SIN_DATO.to_owned(),
            Some("la respuesta no dice imap ni graph".to_owned()),
        ),
        None => (SIN_DATO.to_owned(), None),
    };
    Fila {
        etiqueta: "vía".to_owned(),
        valor,
        aviso,
    }
}

fn fila_aplicacion(valor: &Value) -> Fila {
    let propia = valor_booleano(valor, "aplicacion_propia")
        .or_else(|| valor_booleano(valor, "proveedor.aplicacion_propia"));
    Fila {
        etiqueta: "aplicación propia".to_owned(),
        valor: si_no(propia),
        aviso: match propia {
            Some(false) => Some("sin aplicación registrada no hay conexión posible".to_owned()),
            _ => None,
        },
    }
}

fn fila_consentimiento(valor: &Value) -> Fila {
    let crudo = dato(valor, &["consentimiento"]);
    let (valor, aviso) = match crudo.as_str() {
        "no_verificado" => (
            "no verificado".to_owned(),
            Some("nadie lo ha verificado: no se ha consultado al proveedor".to_owned()),
        ),
        SIN_DATO => (
            SIN_DATO.to_owned(),
            Some("nadie lo ha verificado: no se ha consultado al proveedor".to_owned()),
        ),
        _ => (crudo, None),
    };
    Fila {
        etiqueta: "consentimiento".to_owned(),
        valor,
        aviso,
    }
}

fn fila_modo_prueba(valor: &Value) -> Fila {
    let modo =
        valor_booleano(valor, "envio.modo_prueba").or_else(|| valor_booleano(valor, "modo_prueba"));
    Fila {
        etiqueta: "modo de prueba".to_owned(),
        valor: si_no(modo),
        aviso: match modo {
            Some(false) => Some("sin modo de prueba no se escribe a nadie".to_owned()),
            _ => None,
        },
    }
}

fn via_conocida(valor: &Value) -> bool {
    fila_via(valor).valor != SIN_DATO
}

fn consentimiento_verificado(valor: &Value) -> bool {
    !matches!(
        dato(valor, &["consentimiento"]).as_str(),
        "no_verificado" | SIN_DATO
    )
}

fn paso(etiqueta: &str, accion: &str) -> Fila {
    Fila {
        etiqueta: etiqueta.to_owned(),
        valor: accion.to_owned(),
        aviso: None,
    }
}

/// Un dato del JSON como texto. Un hueco no se rellena: dice «no configurado».
fn dato(valor: &Value, rutas: &[&str]) -> String {
    primer_valor(valor, rutas).map_or_else(|| SIN_DATO.to_owned(), texto_de)
}

/// Si el dato está y no es un hueco: es lo que decide si hace falta un paso.
fn hay_dato(valor: &Value, rutas: &[&str]) -> bool {
    primer_valor(valor, rutas).is_some_and(|encontrado| texto_de(encontrado) != SIN_DATO)
}

/// Si el dato es verdadero. Se escribe una vez y la usan la fila y el paso, para que la
/// pantalla y las instrucciones no puedan decir cosas distintas del mismo JSON.
fn es_si(valor: &Value, rutas: &[&str]) -> bool {
    primer_valor(valor, rutas).and_then(Value::as_bool) == Some(true)
}

/// El booleano de una ruta con puntos (`"envio.modo_prueba"`), si lo hay.
fn valor_booleano(valor: &Value, ruta: &str) -> Option<bool> {
    primer_valor(valor, &[ruta]).and_then(Value::as_bool)
}

/// El primer valor no nulo de una lista de rutas con puntos, en orden.
fn primer_valor<'a>(valor: &'a Value, rutas: &[&str]) -> Option<&'a Value> {
    for ruta in rutas {
        let mut actual = valor;
        let mut completa = true;
        for clave in ruta.split('.') {
            match actual.get(clave) {
                Some(siguiente) if !siguiente.is_null() => actual = siguiente,
                _ => {
                    completa = false;
                    break;
                }
            }
        }
        if completa {
            return Some(actual);
        }
    }
    None
}

fn texto_de(valor: &Value) -> String {
    match valor {
        Value::String(texto) => {
            let recortado = texto.trim();
            if recortado.is_empty() {
                SIN_DATO.to_owned()
            } else {
                recortado.to_owned()
            }
        }
        Value::Bool(cierto) => si_no(Some(*cierto)),
        Value::Array(elementos) => {
            let partes: Vec<String> = elementos.iter().map(texto_de).collect();
            if partes.is_empty() {
                SIN_DATO.to_owned()
            } else {
                partes.join(", ")
            }
        }
        Value::Null => SIN_DATO.to_owned(),
        otro => otro.to_string(),
    }
}

fn si_no(cierto: Option<bool>) -> String {
    match cierto {
        Some(true) => "sí".to_owned(),
        Some(false) => "no".to_owned(),
        None => SIN_DATO.to_owned(),
    }
}
