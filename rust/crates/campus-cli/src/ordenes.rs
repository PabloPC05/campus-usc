//! Las órdenes del binario: `serve` (por defecto), `manifest`, `call`, `doctor`.
//!
//! El análisis de argumentos está escrito a mano porque son cuatro órdenes y una dependencia de
//! análisis de argumentos pesa más que ellas. Todo lo que imprime va a stdout salvo los errores,
//! que van a stderr: stdout queda limpio para el protocolo cuando se arranca como servidor.

use std::process::ExitCode;

use campus_protocol::despacho::{Pedido, invocar_con_alcance};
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
  campus-mcp-rs call <tool> [json] [--humano] [--acceso]
                                ejecuta una herramienta y escribe su respuesta
                                (`--humano` la pinta como texto de terminal; `--acceso` añade la
                                pantalla de acceso y configuración, solo con la herramienta del
                                correo)
  campus-mcp-rs doctor          dice con qué transporte y qué reloj arranca
  campus-mcp-rs doctor --alcance <fichero>
                                comprueba una autorización de validación y la resume,
                                sin leer nada y sin hablar con nadie
  campus-mcp-rs --help          esta ayuda

Variables de entorno:
  CAMPUS_USC_RS_FIXTURES=1        sirve el Campus sintético de las fixtures (por defecto: cerrado)
  CAMPUS_USC_RS_AHORA=<segundos>  congela el reloj (pruebas y arnés de paridad)
  CAMPUS_USC_RS_CORREO=1          enciende la herramienta de estado del correo
  CAMPUS_USC_RS_ALCANCE=<fichero> lista de cursos autorizados (2025/2026). Con ella puesta, toda
                                  lectura de curso que no esté declarada, o sin curso, se rechaza
                                  antes de salir a la red
  CAMPUS_USC_RS_VERTICAL=pruebas  corte vertical completo contra un Moodle de 127.0.0.1, con
                                  llavero y sesión inyectados (necesita ALCANCE y BASE; no lee el
                                  llavero de nadie ni sale de bucle local)
  CAMPUS_USC_RS_VERTICAL=1        pide el modo real y lo deja cerrado: este binario no tiene
                                  proveedor de sesión oficial
  CAMPUS_USC_RS_BASE=<url>        destino del modo de pruebas; solo se acepta http://127.0.0.1

Por defecto **no hay sesión y no hay datos**: toda llamada falla cerrada con el mensaje del
oráculo. El Campus inventado solo se sirve en modo fixtures, y hay que pedirlo. El modo real está
cerrado por falta de proveedor de sesión oficial, y se dice en cada llamada en vez de caer a un
Campus de mentira. No abre ventanas y no lee credenciales.";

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
    let herramientas = campus_protocol::herramientas_por_entorno();
    let recursos = campus_protocol::recursos::anunciados();
    let prompts = campus_protocol::prompts::anunciados();
    let documento = json!({
        "server": {
            "name": crate::servidor::NOMBRE,
            "version": crate::servidor::VERSION,
            "transport": "stdio",
            "source": acceso::acceso().modo.nombre(),
        },
        // El manifiesto dice lo que el binario anuncia, no lo que el oráculo tiene: cuatro
        // herramientas, dos de sus cuatro recursos y sus cuatro prompts. Las 100 herramientas del
        // oráculo y los dos recursos que enumeran su inventario no salen de aquí.
        "counts": {
            "tools": herramientas.len(),
            "resources": recursos.len(),
            "prompts": prompts.len(),
        },
        "tools": herramientas,
        "resources": recursos,
        "prompts": prompts,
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
    // La pantalla de acceso y configuración es la única interfaz de esta fase, y sin esta bandera
    // solo la verían las pruebas. No inventa nada: se pinta con lo que el estado ya publica.
    let acceso = resto.iter().any(|argumento| argumento == "--acceso");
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
    let elegido = acceso::acceso();
    let pedido = Pedido {
        nombre,
        argumentos: &argumentos,
    };
    // Con lista de cursos autorizados, la guarda de alcance va en la misma llamada: no hay una
    // versión de esta orden que se salte la comprobación.
    match invocar_con_alcance(
        &pedido,
        elegido.transporte.as_ref(),
        reloj::ahora(),
        elegido.alcance.as_deref(),
    ) {
        Ok(respuesta) => {
            if humano {
                for bloque in bloques(nombre, &respuesta.valor) {
                    println!("{}", bloque.texto());
                    println!();
                }
                // `--acceso` es la pantalla del correo: con otra herramienta no se pinta, porque
                // pintaría siete filas de «no configurado» que no significan nada.
                if acceso && nombre == "correo_motor_estado" {
                    for bloque in campus_ui::correo::acceso(&respuesta.valor) {
                        println!("{}", bloque.texto());
                        println!();
                    }
                }
            } else {
                println!("{}", respuesta.bloques.join("\n"));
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
        // La herramienta del correo solo existe con el módulo encendido, pero cuando llega aquí
        // llega como cualquier otra: el binario no sabe nada del motor, solo pinta sus bloques.
        "correo_motor_estado" => campus_ui::correo::correo_estado(valor),
        _ => Vec::new(),
    }
}

fn doctor(resto: &[String]) -> ExitCode {
    let ruta_alcance = match resto {
        [] => None,
        [bandera, ruta] if bandera == "--alcance" => Some(ruta.as_str()),
        [otra, ..] => {
            eprintln!(
                "orden desconocida para doctor: {otra}

{AYUDA}"
            );
            return ExitCode::from(64);
        }
    };
    if let Some(ruta) = ruta_alcance {
        return resumir_alcance(ruta);
    }
    // El transporte es el que el binario sirve de verdad, no uno sintético de conveniencia: si no
    // hay credencial, `doctor` dice «cerrado» porque es lo que contesta a cualquier llamada.
    let acceso = acceso::acceso();
    let identidad = acceso.transporte.identidad();
    let mut lineas = vec![
        format!("transporte: {}", acceso.modo.descripcion()),
        match &acceso.alcance {
            Some(alcance) => format!(
                "alcance: {} curso(s) declarado(s), máximo {}",
                alcance.declaraciones().count(),
                alcance
                    .maximo_autorizado()
                    .map_or_else(|| "(ninguno)".to_owned(), |maximo| maximo.to_string())
            ),
            None => "alcance: sin lista de cursos (no hay guarda de alcance puesta)".to_owned(),
        },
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
    println!("transporte: (esta orden no lee nada ni habla con nadie)");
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
