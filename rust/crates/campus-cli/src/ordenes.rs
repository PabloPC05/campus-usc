//! Las órdenes del binario: `serve` (por defecto), `manifest`, `call`, `doctor`.
//!
//! El análisis de argumentos está escrito a mano porque son cuatro órdenes y una dependencia de
//! análisis de argumentos pesa más que ellas. Todo lo que imprime va a stdout salvo los errores,
//! que van a stderr: stdout queda limpio para el protocolo cuando se arranca como servidor.

use std::process::ExitCode;

use campus_protocol::despacho::{Pedido, invocar};
use serde_json::{Value, json};

use crate::acceso;
use crate::reloj;
use crate::servidor::ServidorCampus;

const AYUDA: &str = "\
campus-mcp-rs — servidor MCP del piloto Rust del Campus USC (solo lectura, Campus simulado)

Uso:
  campus-mcp-rs                 arranca el servidor MCP por stdio
  campus-mcp-rs serve           lo mismo, explícito
  campus-mcp-rs manifest        imprime las herramientas que se anuncian, en JSON
  campus-mcp-rs call <tool> [json] [--humano]
                                ejecuta una herramienta y escribe su respuesta
                                (`--humano` la pinta como texto de terminal)
  campus-mcp-rs doctor          dice con qué transporte y qué reloj arranca
  campus-mcp-rs doctor --alcance <fichero>
                                comprueba una autorización de validación y la resume,
                                sin leer nada y sin hablar con nadie
  campus-mcp-rs --help          esta ayuda

Variables de entorno:
  CAMPUS_USC_RS_FIXTURES=1        sirve el Campus sintético de las fixtures (por defecto: cerrado)
  CAMPUS_USC_RS_AHORA=<segundos>  congela el reloj (pruebas y arnés de paridad)

Por defecto **no hay sesión y no hay datos**: toda llamada falla cerrada con el mensaje del
oráculo. El Campus inventado solo se sirve en modo fixtures, y hay que pedirlo. No hace red, no
abre ventanas y no lee credenciales.";

/// Ejecuta la orden que toque y devuelve el código de salida.
pub(crate) fn ejecutar(argumentos: &[String]) -> ExitCode {
    match argumentos.first().map(String::as_str) {
        None | Some("serve") => servir(),
        Some("--help" | "-h" | "ayuda") => {
            println!("{AYUDA}");
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("{} {}", crate::servidor::NOMBRE, crate::servidor::VERSION);
            ExitCode::SUCCESS
        }
        Some("manifest") => manifiesto(),
        Some("call") => llamar(&argumentos[1..]),
        Some("doctor") => doctor(&argumentos[1..]),
        Some(otra) => {
            eprintln!("orden desconocida: {otra}\n\n{AYUDA}");
            ExitCode::from(64)
        }
    }
}

fn servir() -> ExitCode {
    let servidor = ServidorCampus::nuevo();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("no se pudo arrancar el runtime: {error}");
            return ExitCode::from(70);
        }
    };
    runtime.block_on(async move {
        use rmcp::ServiceExt;

        let (lector, escritor) = rmcp::transport::stdio();
        match servidor.serve((lector, escritor)).await {
            Ok(corriendo) => match corriendo.waiting().await {
                Ok(_) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("el servicio terminó con error: {error}");
                    ExitCode::from(70)
                }
            },
            // Un cliente puede arrancar el servidor y cerrarle la entrada sin saludar
            // (pasa al abrir y cerrar la ventana de configuración). Eso no es un fallo del
            // servidor: se sale con 0 y sin escribir en stdout.
            Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("no se pudo iniciar el protocolo: {error}");
                ExitCode::from(70)
            }
        }
    })
}

fn manifiesto() -> ExitCode {
    let documento = json!({
        "server": {
            "name": crate::servidor::NOMBRE,
            "version": crate::servidor::VERSION,
            "transport": "stdio",
            "source": if acceso::modo_fixtures() { "synthetic" } else { "closed" },
        },
        "tools": campus_protocol::herramientas_por_entorno(),
    });
    match serde_json::to_string_pretty(&documento) {
        Ok(texto) => {
            println!("{texto}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("no se pudo escribir el manifiesto: {error}");
            ExitCode::from(70)
        }
    }
}

fn llamar(resto: &[String]) -> ExitCode {
    let humano = resto.iter().any(|argumento| argumento == "--humano");
    let posicionales: Vec<&String> = resto
        .iter()
        .filter(|argumento| !argumento.starts_with("--"))
        .collect();
    let Some(nombre) = posicionales.first().map(|nombre| nombre.as_str()) else {
        eprintln!("falta el nombre de la herramienta\n\n{AYUDA}");
        return ExitCode::from(64);
    };
    let argumentos: Value = match posicionales.get(1) {
        None => Value::Object(serde_json::Map::new()),
        Some(texto) => match serde_json::from_str(texto) {
            Ok(valor) => valor,
            Err(error) => {
                eprintln!("los argumentos no son JSON válido: {error}");
                return ExitCode::from(64);
            }
        },
    };
    let transporte = acceso::transporte();
    let pedido = Pedido {
        nombre,
        argumentos: &argumentos,
    };
    match invocar(&pedido, transporte.as_ref(), reloj::ahora()) {
        Ok(respuesta) => {
            if humano {
                for bloque in bloques(nombre, &respuesta.valor) {
                    println!("{}", bloque.texto());
                    println!();
                }
            } else {
                println!("{}", respuesta.texto);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", error.texto_wire());
            ExitCode::from(1)
        }
    }
}

/// Los bloques de presentación de `campus-ui`, que es lo que una ventana futura pintará.
fn bloques(nombre: &str, valor: &Value) -> Vec<campus_ui::Bloque> {
    match nombre {
        "list_courses" => campus_ui::cursos(valor),
        "list_pending_work" => campus_ui::pendientes(valor),
        "get_my_grades" => campus_ui::notas(valor),
        "simulate_grade" => campus_ui::simulacion(valor),
        _ => Vec::new(),
    }
}

fn doctor(resto: &[String]) -> ExitCode {
    let ruta_alcance = match resto {
        [] => None,
        [bandera, ruta] if bandera == "--alcance" => Some(ruta.as_str()),
        [otra, ..] => {
            eprintln!("orden desconocida para doctor: {otra}\n\n{AYUDA}");
            return ExitCode::from(64);
        }
    };
    if let Some(ruta) = ruta_alcance {
        return resumir_alcance(ruta);
    }
    let transporte = acceso::transporte();
    let identidad = transporte.identidad();
    let descripcion = if acceso::modo_fixtures() {
        "transporte: sintético (fixtures, sin red, sin credenciales)"
    } else {
        "transporte: cerrado (sin sesión, toda llamada falla cerrada)"
    };
    let mut lineas = vec![
        descripcion.to_owned(),
        format!("reloj: {}", reloj::ahora()),
        format!(
            "herramientas: {} de las 100 del oráculo",
            campus_protocol::HERRAMIENTAS_IMPLEMENTADAS.len()
        ),
        format!(
            "identidades: {}",
            identidad.map_or_else(|error| error.to_string(), |quien| quien.user_id.to_string())
        ),
    ];
    for nombre in campus_protocol::HERRAMIENTAS_IMPLEMENTADAS {
        lineas.push(format!("  - {nombre}"));
    }
    for linea in lineas {
        println!("{linea}");
    }
    ExitCode::SUCCESS
}

/// Lee una autorización de alcance y dice lo que abre, sin abrir nada.
///
/// Esto existe porque el modo de validación se aprueba leyendo el fichero que lo autoriza: si el
/// tope está mal o se coló el curso que está en marcha, se ve aquí y no dentro de una lectura.
fn resumir_alcance(ruta: &str) -> ExitCode {
    let texto = match std::fs::read_to_string(ruta) {
        Ok(texto) => texto,
        Err(error) => {
            eprintln!("no se pudo leer {ruta}: {error}");
            return ExitCode::from(66);
        }
    };
    let alcance = match campus_core::alcance::Alcance::desde_json(&texto) {
        Ok(alcance) => alcance,
        // 78 es EX_CONFIG: el fichero se ha leído y no vale.
        Err(error) => {
            eprintln!("la autorización no vale: {error}");
            return ExitCode::from(78);
        }
    };
    println!("transporte: sintético (esta orden no lee nada ni habla con nadie)");
    match alcance.maximo_autorizado() {
        Some(maximo) => println!("curso académico máximo autorizado: {maximo}"),
        None => println!("curso académico máximo autorizado: (ninguno)"),
    }
    let declaraciones: Vec<String> = alcance
        .declaraciones()
        .map(|declaracion| {
            format!(
                "  - curso {} · {} · {}",
                declaracion.course_id, declaracion.curso_academico, declaracion.etiqueta
            )
        })
        .collect();
    println!("cursos declarados: {}", declaraciones.len());
    for linea in declaraciones {
        println!("{linea}");
    }
    println!(
        "lecturas sin curso declarado: rechazadas ({} herramientas no dependen de una asignatura)",
        campus_protocol::alcance::SIN_CURSO.len()
    );
    ExitCode::SUCCESS
}
