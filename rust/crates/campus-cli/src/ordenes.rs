//! Las órdenes del binario: `serve` (por defecto), `manifest`, `call`, `doctor`, `acceso`, `salir`.
//!
//! El análisis de argumentos está escrito a mano porque son seis órdenes y una dependencia de
//! análisis de argumentos pesa más que ellas. Todo lo que imprime va a stdout salvo los errores,
//! que van a stderr: stdout queda limpio para el protocolo cuando se arranca como servidor.
//!
//! Ninguna orden imprime el valor de una credencial. El token del modo acceso entra por la entrada
//! estándar (nunca por un argumento, que quedaría en el historial y en la lista de procesos) y solo
//! se dice dónde se guardó y con qué generación.

use std::process::ExitCode;

use campus_auth::almacen::Origen;
use campus_auth::http::politica::DESTINO_CAMPUS;
use campus_auth::sesion::Gestor;
use campus_protocol::despacho::{Pedido, invocar};
use serde_json::{Value, json};

use crate::acceso::{self, Puesta};
use crate::reloj;
use crate::servidor::ServidorCampus;

const AYUDA: &str = "\ncampus-mcp-rs — servidor MCP del piloto Rust del Campus USC (solo lectura)

Uso:
  campus-mcp-rs                 arranca el servidor MCP por stdio
  campus-mcp-rs serve           lo mismo, explícito
  campus-mcp-rs manifest        imprime las herramientas que se anuncian, en JSON
  campus-mcp-rs call <tool> [json] [--humano]
                                ejecuta una herramienta y escribe su respuesta
                                (`--humano` la pinta como texto de terminal)
  campus-mcp-rs doctor          dice con qué transporte, qué sesión y qué reloj arranca
  campus-mcp-rs acceso          guarda en este equipo un token REST de mínimo privilegio
                                (se lee de la entrada estándar; nunca de un argumento)
  campus-mcp-rs salir           borra la sesión del Campus de este equipo
  campus-mcp-rs --help          esta ayuda

Variables de entorno:
  CAMPUS_USC_RS_FIXTURES=1        sirve el Campus sintético de las fixtures (por defecto: cerrado)
  CAMPUS_USC_RS_AHORA=<segundos>  congela el reloj (pruebas y arnés de paridad)

Hay tres modos y se eligen solos, en este orden: **fixtures** si la variable está puesta;
**acceso** si hay una credencial guardada en este equipo con `campus-mcp-rs acceso`; y si no,
**cerrado**. El Campus inventado solo se sirve en modo fixtures, y hay que pedirlo: el modo cerrado
no cae nunca a datos sintéticos. Una sesión que venga del entorno (`USC_MOODLE_SESSION`) no se usa.

No abre ventanas, no lee cookies del navegador, no pide contraseñas y no habla con ningún proveedor
de identidad. En modo acceso habla con `https://cv.usc.es` y con nada más; en los otros dos, con
nada.";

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
        Some("doctor") => doctor(),
        Some("acceso") => acceso(),
        Some("salir") => salir(),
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
    let puesta = acceso::preparar();
    ExitCode::from(manifiesto_de(&puesta))
}

/// El manifiesto de una puesta concreta, ya escrito. Devuelve el código de salida.
///
/// `server.source` dice el modo **que quedó puesto**, no el que se pidió: si el transporte de
/// acceso no se pudo preparar, dice `closed`, que es lo que de verdad está sirviendo.
fn manifiesto_de(puesta: &Puesta) -> u8 {
    let documento = json!({
        "server": {
            "name": crate::servidor::NOMBRE,
            "version": crate::servidor::VERSION,
            "transport": "stdio",
            "source": puesta.modo.fuente(),
            "detail": puesta.detalle,
        },
        "tools": campus_protocol::herramientas_por_entorno(),
    });
    match serde_json::to_string_pretty(&documento) {
        Ok(texto) => {
            println!("{texto}");
            0
        }
        Err(error) => {
            eprintln!("no se pudo escribir el manifiesto: {error}");
            70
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

fn doctor() -> ExitCode {
    let puesta = acceso::preparar();
    for linea in lineas_de_doctor(&puesta, reloj::ahora()) {
        println!("{linea}");
    }
    ExitCode::SUCCESS
}

/// Lo que cuenta `doctor`, en líneas y sin secretos.
///
/// En modo acceso **no pregunta al Campus**: leer la identidad sería una petición de red que nadie
/// pidió al ejecutar un diagnóstico. Lo que se cuenta de la sesión es lo que ya está en este equipo
/// (estado, dónde está la credencial, método y generación).
fn lineas_de_doctor(puesta: &Puesta, ahora: i64) -> Vec<String> {
    let mut lineas = vec![
        puesta.modo.descripcion().to_owned(),
        format!("reloj: {ahora}"),
        format!(
            "herramientas: {} de las 100 del oráculo",
            campus_protocol::HERRAMIENTAS_IMPLEMENTADAS.len()
        ),
    ];
    if puesta.detalle.is_empty() {
        lineas.push("detalle: —".to_owned());
    } else {
        lineas.push(format!("detalle: {}", puesta.detalle));
    }
    let gestor = Gestor::desde_entorno();
    let sesion = gestor.metadatos();
    let origen = gestor.almacen().donde(campus_auth::almacen::CLAVE_SESION);
    lineas.push(format!(
        "sesión: {} · credencial: {} · método: {} · generación: {}",
        gestor.estado().como_texto(),
        origen.como_texto(),
        sesion
            .metodo
            .map_or("—", campus_auth::sesion::Metodo::como_texto),
        gestor.generaciones().actual().epoca
    ));
    match sesion.cuenta {
        Some(cuenta) => lineas.push(format!("cuenta: {}", cuenta.user_id)),
        None => lineas.push("cuenta: —".to_owned()),
    }
    if puesta.modo.hace_red() {
        lineas.push(format!(
            "red: solo {DESTINO_CAMPUS}, y solo cuando una herramienta lo pide (doctor no pregunta)"
        ));
    } else {
        lineas.push("red: ninguna".to_owned());
    }
    for nombre in campus_protocol::HERRAMIENTAS_IMPLEMENTADAS {
        lineas.push(format!("  - {nombre}"));
    }
    lineas
}

fn acceso() -> ExitCode {
    match leer_y_guardar() {
        Ok(resumen) => {
            println!("{resumen}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(65)
        }
    }
}

/// Lee el token de la entrada estándar y lo guarda. Devuelve el resumen para leer, ya sin secreto.
///
/// Se lee de la entrada y **nunca** de un argumento: un token en `argv` acaba en el historial del
/// shell y en la lista de procesos de cualquiera que mire.
fn leer_y_guardar() -> Result<String, acceso::ErrorDeEntrada> {
    use std::io::BufRead as _;

    let mut linea = String::new();
    let leidos = std::io::stdin()
        .lock()
        .read_line(&mut linea)
        .map_err(|_| acceso::ErrorDeEntrada::Entrada)?;
    if leidos == 0 {
        return Err(acceso::ErrorDeEntrada::Entrada);
    }
    let gestor = Gestor::desde_entorno();
    let sesion = acceso::entrar(&gestor, &linea, reloj::ahora())?;
    Ok(acceso::resumen_de_entrada(
        &sesion,
        gestor.almacen().donde(campus_auth::almacen::CLAVE_SESION),
    ))
}

fn salir() -> ExitCode {
    let gestor = Gestor::desde_entorno();
    match acceso::salir(&gestor) {
        Ok(()) => {
            let origen: Origen = gestor.almacen().donde(campus_auth::almacen::CLAVE_SESION);
            println!(
                "sesión cerrada en este equipo: no queda credencial ({}). La generación ahora es \
                 {}.",
                origen.como_texto(),
                gestor.generaciones().actual().epoca
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error} (código: {})", error.codigo());
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acceso::Modo;

    #[test]
    fn el_doctor_dice_el_modo_y_no_pregunta_al_campus() {
        let puesta = acceso::preparar();
        let lineas = lineas_de_doctor(&puesta, 1_765_000_000);
        assert!(
            lineas[0].starts_with("transporte: "),
            "la primera línea dice el transporte: {lineas:?}"
        );
        assert!(lineas.iter().any(|linea| linea.starts_with("sesión: ")));
        // `doctor` no hace red: no hay ninguna identidad pedida al Campus.
        assert!(
            !lineas.iter().any(|linea| linea.starts_with("identidades:")),
            "{lineas:?}"
        );
        for nombre in campus_protocol::HERRAMIENTAS_IMPLEMENTADAS {
            assert!(lineas.iter().any(|linea| linea.ends_with(nombre)));
        }
    }

    #[test]
    fn el_destino_del_producto_esta_en_un_solo_sitio() {
        // Si mañana cambia la URL del Campus, se cambia en la política; estas tres frases la
        // nombran y una prueba tiene que notar si se quedan atrás.
        assert_eq!(DESTINO_CAMPUS, "https://cv.usc.es");
        assert!(crate::servidor::instrucciones_para(Modo::Acceso).contains(DESTINO_CAMPUS));
        let puesta = acceso::preparar();
        let lineas = lineas_de_doctor(&puesta, 1_765_000_000);
        assert!(
            lineas
                .iter()
                .any(|linea| linea.contains(DESTINO_CAMPUS) || linea == "red: ninguna"),
            "{lineas:?}"
        );
    }

    #[test]
    fn la_ayuda_cuenta_las_tres_formas_de_arrancar_y_las_dos_ordenes_de_sesion() {
        for pieza in [
            "fixtures",
            "acceso",
            "cerrado",
            "CAMPUS_USC_RS_FIXTURES",
            "entrada estándar",
        ] {
            assert!(
                AYUDA.contains(pieza),
                "la ayuda tiene que nombrar «{pieza}»"
            );
        }
    }
}
