//! La CLI de las fuentes públicas, escrita para poder registrarse en `campus-cli`.
//!
//! Cada subcomando es una función que recibe sus argumentos ya separados y devuelve un
//! [`Salida`]: el texto y el código de salida. Así el integrador puede colgar esta CLI del
//! binario del piloto con dos líneas (`subcomandos::ejecutar` en el `match` de `ordenes.rs`),
//! sin tocar el servidor MCP ni el despacho.
//!
//! Nada de esto hace red: lee ficheros locales (fixtures, un JSON de entregas) y, como mucho,
//! levanta el cliente de loopback en las pruebas. `ics` y `simular` no abren ni un socket.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::process::ExitCode;

use campus_core::grades::{Parte, parte_desde_json, simular};
use serde_json::{Value, json};

use crate::{catalogo, examenes, horarios, ics, planes, web};

/// El nombre del binario.
pub const NOMBRE: &str = "campus-fuentes";
/// La versión que se anuncia.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// El código de salida de un error del usuario (mismo que `campus-mcp-rs`).
pub const USO: u8 = 64;
/// El código de salida de un fallo interno.
pub const INTERNO: u8 = 70;
/// El código de salida cuando la orden falla.
pub const FALLO: u8 = 1;

const AYUDA: &str = "\
campus-fuentes — fuentes públicas de la USC, sin sesión y sin red

Uso:
  campus-fuentes fuentes [--json|--humano]
                                inventario: qué fuente está portada y qué falta
  campus-fuentes ics [fichero|-] [--desde AAAA-MM-DD] [--hasta AAAA-MM-DD]
                     [--nombre TEXTO] [--descripcion TEXTO] [--limite N]
                     [--ahora SEGUNDOS] [--humano]
                                escribe un calendario iCalendar (RFC 5545) con las
                                entregas del JSON de entrada (o de la entrada estándar)
  campus-fuentes simular [json] [--humano]
                                media ponderada con las notas que supongas tú
  campus-fuentes buscar <fichero.html> [--consulta TEXTO] [--max N] [--humano]
                                líneas, enlaces y fragmentos con fecha de una página
                                guardada; no descarga nada
  campus-fuentes catalogo <fichero.html> [--url URL] [--humano]
                                catálogo público de titulaciones
  campus-fuentes planes <fichero.html> [--url URL] [--curso AAAA/AAAA] [--humano]
                                asignaturas de un plan de estudios
  campus-fuentes horarios <fichero.html> [--url URL] [--indice] [--humano]
                                centros de una titulación, o índice de horarios
  campus-fuentes semana <fichero.html> --url URL [--desde AAAA-MM-DD]
                        [--hasta AAAA-MM-DD] [--etiqueta TEXTO] [--humano]
                                sesiones de una semana de horario
  campus-fuentes examenes <fichero.html> [--plan ID] [--materia TEXTO] [--humano]
                                calendario oficial de exámenes
  campus-fuentes ficha <fichero.html> --url URL [--humano]
                                ficha oficial de una materia
  campus-fuentes completar <bash|zsh|fish>
                                guion de autocompletado, sin red
  campus-fuentes --help         esta ayuda
  campus-fuentes --version      la versión

Salida: JSON en stdout por defecto; `--humano` la pinta como texto de terminal. Los errores
van a stderr. Códigos: 0 bien, 1 la orden falló, 64 uso incorrecto, 70 fallo interno.

Esta CLI no navega la web de la USC, no abre el Campus y no lee credenciales: los parsers
trabajan sobre ficheros que ya tienes y el transporte de red es una costura aparte.";

/// Lo que produce una orden: su texto y su código de salida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Salida {
    /// Lo que va a stdout.
    pub texto: String,
    /// El código de salida.
    pub codigo: u8,
}

impl Salida {
    /// Una salida correcta.
    #[must_use]
    pub fn bien(texto: impl Into<String>) -> Self {
        Self {
            texto: texto.into(),
            codigo: 0,
        }
    }

    /// Una salida con error, que el llamante escribe en stderr.
    #[must_use]
    pub fn error(texto: impl Into<String>, codigo: u8) -> Self {
        Self {
            texto: texto.into(),
            codigo,
        }
    }
}

/// Ejecuta la orden que toque y devuelve el código de salida.
pub fn ejecutar(argumentos: &[String]) -> ExitCode {
    let salida = despachar(argumentos);
    if salida.codigo == 0 {
        println!("{}", salida.texto);
    } else {
        eprintln!("{}", salida.texto);
    }
    ExitCode::from(salida.codigo)
}

/// La misma orden, sin imprimir nada: es lo que usan las pruebas y el integrador.
#[must_use]
pub fn despachar(argumentos: &[String]) -> Salida {
    match argumentos.first().map(String::as_str) {
        None | Some("--help" | "-h" | "ayuda") => Salida::bien(AYUDA),
        Some("--version" | "-V") => Salida::bien(format!("{NOMBRE} {VERSION}")),
        Some("fuentes") => inventario(&argumentos[1..]),
        Some("ics") => calendario(&argumentos[1..]),
        Some("simular") => simulacion(&argumentos[1..]),
        Some("buscar") => busqueda(&argumentos[1..]),
        Some("catalogo") => catalogo(&argumentos[1..]),
        Some("planes") => planes(&argumentos[1..]),
        Some("horarios") => horarios(&argumentos[1..]),
        Some("semana") => semana(&argumentos[1..]),
        Some("examenes") => examenes(&argumentos[1..]),
        Some("ficha") => ficha(&argumentos[1..]),
        Some("completar") => completado(&argumentos[1..]),
        Some(otra) => Salida::error(format!("orden desconocida: {otra}\n\n{AYUDA}"), USO),
    }
}

// --- argumentos ---------------------------------------------------------------------------

/// Un valor de opción con nombre.
fn opcion<'a>(argumentos: &'a [String], nombre: &str) -> Option<&'a str> {
    let posicion = argumentos.iter().position(|item| item == nombre)?;
    argumentos.get(posicion + 1).map(String::as_str)
}

fn tiene(argumentos: &[String], nombre: &str) -> bool {
    argumentos.iter().any(|item| item == nombre)
}

/// Las opciones que no llevan valor detrás: si no se distinguen, `--humano` se comería el
/// fichero que viene después.
const OPCIONES_SIN_VALOR: [&str; 7] = [
    "--humano",
    "--json",
    "--help",
    "-h",
    "--version",
    "-V",
    "--indice",
];

fn posicionales(argumentos: &[String]) -> Vec<&str> {
    let mut salida = Vec::new();
    let mut saltar = false;
    for argumento in argumentos {
        if saltar {
            saltar = false;
            continue;
        }
        if argumento.starts_with("--") || argumento == "-h" || argumento == "-V" {
            let lleva_valor =
                !OPCIONES_SIN_VALOR.contains(&argumento.as_str()) && !argumento.contains('=');
            saltar = lleva_valor;
            continue;
        }
        salida.push(argumento.as_str());
    }
    salida
}

fn leer_fichero(ruta: &str) -> Result<String, String> {
    if ruta == "-" {
        let mut texto = String::new();
        std::io::stdin()
            .read_to_string(&mut texto)
            .map_err(|error| format!("no se pudo leer la entrada estándar: {error}"))?;
        return Ok(texto);
    }
    std::fs::read_to_string(ruta).map_err(|error| format!("no se pudo leer {ruta}: {error}"))
}

// --- fuentes ------------------------------------------------------------------------------

/// El inventario de las fuentes públicas: qué está portado, qué es parcial y qué falta.
#[must_use]
pub fn inventario(argumentos: &[String]) -> Salida {
    let humano = tiene(argumentos, "--humano");
    let documento = inventario_json();
    if humano {
        Salida::bien(inventario_texto(&documento))
    } else {
        match serde_json::to_string_pretty(&documento) {
            Ok(texto) => Salida::bien(texto),
            Err(error) => Salida::error(
                format!("no se pudo escribir el inventario: {error}"),
                INTERNO,
            ),
        }
    }
}

/// El inventario como JSON, que es lo que compara la prueba y lo que lee un agente.
#[must_use]
pub fn inventario_json() -> Value {
    json!({
        "servidor": NOMBRE,
        "version": VERSION,
        "nota": "Fuentes públicas de la USC: lecturas que no necesitan sesión del alumno.",
        "avisos": [
            "Los fixtures de este crate son sintéticos: pasar las pruebas no demuestra compatibilidad con la web real de la USC.",
            "No hay TLS: el único cliente de red habla HTTP en claro con 127.0.0.1 y es para pruebas.",
            "Ninguna orden de esta CLI navega la USC ni lee credenciales.",
        ],
        "fuentes": [
            {
                "clave": "ics",
                "titulo": "Calendario iCalendar (RFC 5545)",
                "estado": "portado",
                "herramientas": ["export_calendar_ics"],
                "detalle": "Texto puro, sin red y sin base de datos de husos horarios; Madrid con la regla europea desde 1996.",
                "pendiente": [],
            },
            {
                "clave": "cache",
                "titulo": "Caché pública con validadores",
                "estado": "portado",
                "herramientas": ["list_usc_degrees", "list_degree_timetables", "get_official_exam_dates"],
                "detalle": "TTL configurable, tope de entradas y de bytes, copia caducada solo ante fallo transitorio y siempre marcada.",
                "pendiente": ["persistencia en disco: es de campus-history, no de esta línea"],
            },
            {
                "clave": "web",
                "titulo": "Lectura de una página pública",
                "estado": "portado",
                "herramientas": ["search_exam_dates", "list_exam_sources"],
                "detalle": "Líneas visibles, enlaces a PDF y fragmentos con fecha; emparejado con el ratio de difflib del oráculo.",
                "pendiente": ["PDF: el oráculo usa pypdf y aquí no hay extractor"],
            },
            {
                "clave": "catalogo",
                "titulo": "Catálogo de grados y códigos G",
                "estado": "portado",
                "herramientas": ["list_usc_degrees", "locate_usc_subject_codes", "list_official_exam_degrees"],
                "detalle": "Catálogo público de titulaciones, códigos G de asignatura, curso académico y los perfiles de examen institucionales.",
                "pendiente": ["locate_usc_subject_codes recorre todas las titulaciones: es orquestación con el cliente HTTP"],
            },
            {
                "clave": "planes",
                "titulo": "Planes de estudio",
                "estado": "portado",
                "herramientas": ["list_official_exam_subjects", "locate_usc_subject_codes"],
                "detalle": "Cursos, semestres y asignaturas de un plan oficial, con la URL de cada ficha.",
                "pendiente": ["descubrir el endpoint del plan desde la página (discover_study_plan_endpoint) necesita el cliente", "la ficha del plan (parse_study_plan_sheet_html) no se ha portado"],
            },
            {
                "clave": "horarios",
                "titulo": "Horarios de clase",
                "estado": "portado",
                "herramientas": [
                    "list_degree_timetables",
                    "get_degree_class_timetable",
                    "get_my_class_timetable",
                    "get_my_subjects_timetable"
                ],
                "detalle": "Centros de una titulación, índice de horarios y tabla semanal de sesiones con grupo y aula.",
                "pendiente": ["descubrir el endpoint del curso (discover_timetable_year_endpoint) necesita el cliente", "caché de descubrimiento en disco"],
            },
            {
                "clave": "examenes",
                "titulo": "Calendario oficial de exámenes",
                "estado": "portado",
                "herramientas": [
                    "get_official_exam_dates",
                    "get_my_official_exam_schedule",
                    "list_official_exam_subjects",
                    "search_exam_dates"
                ],
                "detalle": "Convocatorias por asignatura y plan, con la ficha de la asignatura y sus franjas.",
                "pendiente": ["resolver la fecha por la ficha de la materia necesita el cliente HTTP", "los PDF de convocatorias: no hay extractor"],
            },
            {
                "clave": "red",
                "titulo": "Transporte HTTPS a la web de la USC",
                "estado": "pendiente",
                "herramientas": [],
                "detalle": "El trait FuenteHttp está definido y probado con loopback; el adaptador TLS es otra línea.",
                "pendiente": [
                    "cliente HTTPS con verificación de certificado y de host",
                    "pausa entre peticiones y reintento con Retry-After"
                ],
            },
            {
                "clave": "historial",
                "titulo": "Historial por identidad",
                "estado": "fuera de línea",
                "herramientas": ["list_campus_changes", "preview_save_campus_snapshot", "save_campus_snapshot"],
                "detalle": "Depende de la sesión del alumno y de instantáneas en disco: se coordina con la línea de auth y con campus-history.",
                "pendiente": ["decisión de privacidad sobre dónde vive la instantánea"],
            }
        ],
    })
}

fn inventario_texto(documento: &Value) -> String {
    let mut lineas = vec![format!(
        "{NOMBRE} {VERSION} — fuentes públicas de la USC (sin sesión, sin red)"
    )];
    if let Some(fuentes) = documento["fuentes"].as_array() {
        for fuente in fuentes {
            let clave = fuente["clave"].as_str().unwrap_or_default();
            let estado = fuente["estado"].as_str().unwrap_or_default();
            let titulo = fuente["titulo"].as_str().unwrap_or_default();
            lineas.push(format!("  {clave:<10} {estado:<15} {titulo}"));
        }
    }
    if let Some(avisos) = documento["avisos"].as_array() {
        lineas.push(String::new());
        for aviso in avisos {
            lineas.push(format!("· {}", aviso.as_str().unwrap_or_default()));
        }
    }
    lineas.join("\n")
}

// --- ics ----------------------------------------------------------------------------------

fn calendario(argumentos: &[String]) -> Salida {
    let humano = tiene(argumentos, "--humano");
    let posicionales = posicionales(argumentos);
    let ruta = posicionales.first().copied().unwrap_or("-");
    let texto = match leer_fichero(ruta) {
        Ok(texto) => texto,
        Err(error) => return Salida::error(error, FALLO),
    };
    let entrada: Value = match serde_json::from_str(&texto) {
        Ok(valor) => valor,
        Err(error) => {
            return Salida::error(format!("la entrada no es JSON válido: {error}"), USO);
        }
    };
    let items = match entrada {
        Value::Array(items) => items,
        Value::Object(ref mapa) if mapa.contains_key("events") => {
            mapa["events"].as_array().cloned().unwrap_or_default()
        }
        Value::Object(ref mapa) if mapa.contains_key("eventos") => {
            mapa["eventos"].as_array().cloned().unwrap_or_default()
        }
        otro => {
            return Salida::error(
                format!(
                    "la entrada tiene que ser una lista de entregas o un objeto con «events»: llegó {}",
                    tipo_de(&otro)
                ),
                USO,
            );
        }
    };
    let dias = match (rango(argumentos, "--desde"), rango(argumentos, "--hasta")) {
        (Ok(desde), Ok(hasta)) => (desde, hasta),
        (Err(error), _) | (_, Err(error)) => return Salida::error(error, USO),
    };
    let limite = opcion(argumentos, "--limite")
        .map(str::parse::<usize>)
        .transpose();
    let limite = match limite {
        Ok(Some(valor)) => valor,
        Ok(None) => 500,
        Err(_) => return Salida::error("--limite tiene que ser un número entero", USO),
    };
    let ahora = match ahora_de(argumentos) {
        Ok(valor) => valor,
        Err(error) => return Salida::error(error, USO),
    };
    let nombre = opcion(argumentos, "--nombre").unwrap_or("Campus USC");
    let descripcion = opcion(argumentos, "--descripcion").unwrap_or_default();
    let eventos = ics::eventos_de_entrega(Some(&items), dias.0, dias.1, limite);
    let texto = ics::calendario(&eventos, nombre, descripcion, ahora);
    if humano {
        Salida::bien(format!(
            "{} evento(s) entre {} y {}, {} bytes de iCalendar",
            eventos.len(),
            fecha_de(dias.0),
            fecha_de(dias.1),
            texto.len()
        ))
    } else {
        Salida::bien(texto)
    }
}

fn tipo_de(valor: &Value) -> &'static str {
    match valor {
        Value::Null => "null",
        Value::Bool(_) => "booleano",
        Value::Number(_) => "número",
        Value::String(_) => "texto",
        Value::Array(_) => "lista",
        Value::Object(_) => "objeto",
    }
}

/// `--desde`/`--hasta` en días desde 1970-01-01; por defecto, hoy y dentro de un año.
fn rango(argumentos: &[String], nombre: &str) -> Result<i64, String> {
    let Some(valor) = opcion(argumentos, nombre) else {
        let ahora = reloj_de_pared();
        return Ok(if nombre == "--desde" {
            ahora / 86_400
        } else {
            ahora / 86_400 + 365
        });
    };
    ics::momento_de_texto(&format!("{valor}T00:00:00"))
        .map(|instante| instante.dia())
        .ok_or_else(|| format!("{nombre} tiene que ser una fecha AAAA-MM-DD: llegó {valor:?}"))
}

fn fecha_de(dias: i64) -> String {
    let (anio, mes, dia) = campus_core::madrid::civil_de_dias(dias);
    format!("{anio:04}-{mes:02}-{dia:02}")
}

/// `--ahora` o el reloj del sistema, en segundos desde la época.
fn ahora_de(argumentos: &[String]) -> Result<i64, String> {
    match opcion(argumentos, "--ahora") {
        Some(valor) => valor
            .parse::<i64>()
            .map_err(|_| format!("--ahora tiene que ser un entero de segundos: llegó {valor:?}")),
        None => Ok(reloj_de_pared()),
    }
}

/// El reloj del sistema. Es la única lectura de reloj de la CLI y no la usa ningún cálculo
/// del dominio: solo rellena `DTSTAMP`.
fn reloj_de_pared() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duracion| {
            i64::try_from(duracion.as_secs()).unwrap_or(i64::MAX)
        })
}

// --- simular ------------------------------------------------------------------------------

fn simulacion(argumentos: &[String]) -> Salida {
    let humano = tiene(argumentos, "--humano");
    let posicionales = posicionales(argumentos);
    let entrada = match posicionales.first() {
        Some(texto) => (*texto).to_owned(),
        None => match leer_fichero("-") {
            Ok(texto) => texto,
            Err(error) => return Salida::error(error, FALLO),
        },
    };
    let valor: Value = match serde_json::from_str(&entrada) {
        Ok(valor) => valor,
        Err(error) => {
            return Salida::error(format!("los argumentos no son JSON válido: {error}"), USO);
        }
    };
    let Some(partes) = valor.get("parts").and_then(Value::as_array) else {
        return Salida::error("faltan las partes: {\"parts\": [...]}", USO);
    };
    let mut leidas: Vec<Parte> = Vec::new();
    for (indice, parte) in partes.iter().enumerate() {
        match parte_desde_json(indice, parte) {
            Ok(leida) => leidas.push(leida),
            Err(error) => return Salida::error(error.mensaje().to_owned(), FALLO),
        }
    }
    let objetivo = decimal_de(valor.get("target").or_else(|| valor.get("objetivo")), "5");
    let escala = decimal_de(valor.get("scale").or_else(|| valor.get("escala")), "10");
    let decimales = valor
        .get("decimals")
        .or_else(|| valor.get("decimales"))
        .and_then(Value::as_u64)
        .map_or(2, |valor| u32::try_from(valor).unwrap_or(2));
    match simular(leidas, objetivo, escala, decimales) {
        Ok(resultado) => {
            if humano {
                Salida::bien(resultado.informe())
            } else {
                match serde_json::to_string_pretty(&Value::Object(resultado.to_dict())) {
                    Ok(texto) => Salida::bien(texto),
                    Err(error) => Salida::error(
                        format!("no se pudo escribir el resultado: {error}"),
                        INTERNO,
                    ),
                }
            }
        }
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn decimal_de(valor: Option<&Value>, por_defecto: &str) -> rust_decimal::Decimal {
    let texto = valor.map_or_else(
        || por_defecto.to_owned(),
        |valor| match valor {
            Value::String(texto) => texto.clone(),
            otro => otro.to_string(),
        },
    );
    campus_core::decimal::numero_de_texto(&texto, "objetivo")
        .unwrap_or_else(|_| rust_decimal::Decimal::new(5, 0))
}

// --- buscar -------------------------------------------------------------------------------

fn busqueda(argumentos: &[String]) -> Salida {
    let humano = tiene(argumentos, "--humano");
    let posicionales = posicionales(argumentos);
    let Some(ruta) = posicionales.first() else {
        return Salida::error(
            "falta el fichero HTML: campus-fuentes buscar <fichero.html> [--consulta TEXTO]",
            USO,
        );
    };
    let contenido = match std::fs::read(ruta) {
        Ok(contenido) => contenido,
        Err(error) => return Salida::error(format!("no se pudo leer {ruta}: {error}"), FALLO),
    };
    let consulta = opcion(argumentos, "--consulta").unwrap_or_default();
    let maximo = match opcion(argumentos, "--max").map(str::parse::<usize>) {
        Some(Ok(valor)) => valor,
        Some(Err(_)) => return Salida::error("--max tiene que ser un número entero", USO),
        None => 8,
    };
    let pagina = web::lineas_y_enlaces(&contenido);
    let terminos = web::terminos_de_busqueda(consulta);
    let fragmentos = web::fragmentos(&pagina.lineas, &terminos, maximo, true);
    let documento = json!({
        "fuente": ruta,
        "consulta": consulta,
        "terminos": terminos,
        "lineas": pagina.lineas.len(),
        "enlaces": pagina.enlaces,
        "fragmentos": fragmentos,
        "content_is_untrusted": true,
    });
    if humano {
        let mut lineas = vec![format!(
            "{} línea(s), {} enlace(s), {} fragmento(s) en {ruta}",
            pagina.lineas.len(),
            pagina.enlaces.len(),
            fragmentos.len()
        )];
        for fragmento in &fragmentos {
            lineas.push(format!("  · {fragmento}"));
        }
        Salida::bien(lineas.join("\n"))
    } else {
        match serde_json::to_string_pretty(&documento) {
            Ok(texto) => Salida::bien(texto),
            Err(error) => Salida::error(
                format!("no se pudo escribir el resultado: {error}"),
                INTERNO,
            ),
        }
    }
}

// --- parsers de la web pública -------------------------------------------------------------
//
// Los cuatro parsers trabajan sobre un fichero que ya tienes: no descargan nada. La URL de la
// fuente se pasa con `--url` porque el oráculo valida la ruta (idioma, centro, plan, semana) y
// sin ella no hay forma de saber de qué página es el HTML.

/// La URL por defecto de cada fuente: las institucionales que el propio oráculo cita.
const URL_CATALOGO: &str = "https://www.usc.gal/gl/estudos/graos";
const URL_PLAN: &str = "https://www.usc.gal/gl/course/20872/study-plan-by-course/19955";
const URL_TITULACION: &str = "https://www.usc.gal/gl/estudos/graos/enxenaria-arquitectura/dobre-grao-enxenaria-informatica-matematicas-0";
const URL_INDICE: &str =
    "https://www.usc.gal/gl/centro/escola-tecnica-superior-enxenaria/horarios/cursos";

fn leer_html(argumentos: &[String], orden: &str) -> Result<(String, bool), Salida> {
    let humano = tiene(argumentos, "--humano");
    let posicionales = posicionales(argumentos);
    let Some(ruta) = posicionales.first() else {
        return Err(Salida::error(
            format!("falta el fichero HTML: campus-fuentes {orden} <fichero.html> [--url URL]"),
            USO,
        ));
    };
    let contenido = std::fs::read_to_string(ruta)
        .map_err(|error| Salida::error(format!("no se pudo leer {ruta}: {error}"), FALLO))?;
    Ok((contenido, humano))
}

fn url_de(argumentos: &[String], por_defecto: &str) -> String {
    opcion(argumentos, "--url").map_or_else(|| por_defecto.to_owned(), str::to_owned)
}

fn respuesta(valor: &Value, humano: bool) -> Salida {
    if humano {
        return Salida::bien(resumen_humano(valor));
    }
    match serde_json::to_string_pretty(valor) {
        Ok(texto) => Salida::bien(texto),
        Err(error) => Salida::error(
            format!("no se pudo escribir el resultado: {error}"),
            INTERNO,
        ),
    }
}

/// Un resumen genérico: cada lista con su número y los escalares tal cual.
///
/// Es lo que se enseña con `--humano` cuando no hay una pantalla propia; el JSON es la
/// respuesta buena y no se toca.
fn resumen_humano(valor: &Value) -> String {
    fn recorrer(valor: &Value, sangria: usize, lineas: &mut Vec<String>) {
        let relleno = " ".repeat(sangria);
        match valor {
            Value::Array(items) => {
                for (indice, item) in items.iter().take(10).enumerate() {
                    lineas.push(format!("{relleno}{}.", indice + 1));
                    recorrer(item, sangria + 2, lineas);
                }
                if items.len() > 10 {
                    lineas.push(format!("{relleno}… y {} más", items.len() - 10));
                }
            }
            Value::Object(mapa) => {
                for (clave, interno) in mapa {
                    match interno {
                        Value::Array(items) => {
                            lineas.push(format!("{relleno}{clave}: {} elemento(s)", items.len()));
                        }
                        Value::Object(_) => {
                            lineas.push(format!("{relleno}{clave}:"));
                            recorrer(interno, sangria + 2, lineas);
                        }
                        Value::String(texto) => {
                            lineas.push(format!("{relleno}{clave}: {texto}"));
                        }
                        Value::Null => lineas.push(format!("{relleno}{clave}: —")),
                        otro => lineas.push(format!("{relleno}{clave}: {otro}")),
                    }
                }
            }
            otro => lineas.push(format!("{relleno}{otro}")),
        }
    }
    let mut lineas = Vec::new();
    recorrer(valor, 0, &mut lineas);
    lineas.join("\n")
}

fn catalogo(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "catalogo") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    let url = url_de(argumentos, URL_CATALOGO);
    match catalogo::parsear_catalogo(&html, &url) {
        Ok(grados) => respuesta(&grados.public_dict(), humano),
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn planes(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "planes") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    let url = url_de(argumentos, URL_PLAN);
    let curso = opcion(argumentos, "--curso");
    match planes::parsear_plan_estudios(&html, &url, curso) {
        Ok(asignaturas) => {
            let valor = Value::Array(
                asignaturas
                    .iter()
                    .map(planes::AsignaturaPlan::public_dict)
                    .collect(),
            );
            respuesta(&valor, humano)
        }
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn horarios(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "horarios") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    if tiene(argumentos, "--indice") {
        let url = url_de(argumentos, URL_INDICE);
        return match horarios::parsear_indice_horarios(&html, &url) {
            Ok(paginas) => respuesta(
                &Value::Array(
                    paginas
                        .iter()
                        .map(horarios::PaginaHorario::diccionario_publico)
                        .collect(),
                ),
                humano,
            ),
            Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
        };
    }
    let url = url_de(argumentos, URL_TITULACION);
    match horarios::parsear_pagina_titulacion(&html, &url) {
        Ok((titulo, centros)) => respuesta(
            &json!({
                "source_url": url,
                "degree": titulo,
                "centers": centros
                    .iter()
                    .map(horarios::CentroTitulacion::diccionario_publico)
                    .collect::<Vec<_>>(),
                "content_is_untrusted": true,
            }),
            humano,
        ),
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn semana(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "semana") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    let Some(url) = opcion(argumentos, "--url") else {
        return Salida::error(
            "falta --url: el endpoint AJAX de la semana (la página de la que guardaste el HTML)",
            USO,
        );
    };
    let desde = match opcion(argumentos, "--desde") {
        Some(texto) => match horarios::Fecha::de_iso(texto) {
            Some(fecha) => fecha,
            None => {
                return Salida::error(
                    format!("--desde tiene que ser una fecha AAAA-MM-DD: llegó {texto:?}"),
                    USO,
                );
            }
        },
        None => {
            return Salida::error("falta --desde con el primer día de la semana", USO);
        }
    };
    let fin = match opcion(argumentos, "--hasta") {
        Some(texto) => match horarios::Fecha::de_iso(texto) {
            Some(fecha) => fecha,
            None => {
                return Salida::error(
                    format!("--hasta tiene que ser una fecha AAAA-MM-DD: llegó {texto:?}"),
                    USO,
                );
            }
        },
        None => desde,
    };
    let etiqueta = opcion(argumentos, "--etiqueta").map_or_else(
        || format!("{} a {}", desde.isoformat(), fin.isoformat()),
        str::to_owned,
    );
    let semana = horarios::SemanaHorario {
        etiqueta,
        inicio: desde,
        fin,
        url_endpoint: url.to_owned(),
    };
    match horarios::parsear_horario(&html, url, &semana) {
        Ok(sesiones) => respuesta(
            &json!({
                "source_url": url,
                "week": semana.diccionario_publico(),
                "sessions": sesiones
                    .iter()
                    .map(horarios::SesionClase::diccionario_publico)
                    .collect::<Vec<_>>(),
                "content_is_untrusted": true,
            }),
            humano,
        ),
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn examenes(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "examenes") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    let plan = opcion(argumentos, "--plan");
    let materia = opcion(argumentos, "--materia");
    match examenes::parsear_calendario(&html, plan, materia) {
        Ok(materias) => respuesta(
            &Value::Array(
                materias
                    .iter()
                    .map(examenes::MateriaExamen::a_json)
                    .collect(),
            ),
            humano,
        ),
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

fn ficha(argumentos: &[String]) -> Salida {
    let (html, humano) = match leer_html(argumentos, "ficha") {
        Ok(par) => par,
        Err(salida) => return salida,
    };
    let Some(url) = opcion(argumentos, "--url") else {
        return Salida::error(
            "falta --url: la ficha tiene que ser una URL oficial de materia, del tipo \
             /gl/estudos/<titulación>/20AAAAAA/<asignatura>",
            USO,
        );
    };
    match examenes::parsear_ficha(&html, url) {
        Ok(ficha) => respuesta(&ficha.a_json(), humano),
        Err(error) => Salida::error(error.mensaje().to_owned(), FALLO),
    }
}

// --- completado ---------------------------------------------------------------------------

/// Los subcomandos que se completan.
pub const SUBCOMANDOS: [&str; 11] = [
    "fuentes",
    "ics",
    "simular",
    "buscar",
    "catalogo",
    "planes",
    "horarios",
    "semana",
    "examenes",
    "ficha",
    "completar",
];

fn completado(argumentos: &[String]) -> Salida {
    let posicionales = posicionales(argumentos);
    match posicionales.first().copied() {
        Some("bash") => Salida::bien(completado_bash()),
        Some("zsh") => Salida::bien(completado_zsh()),
        Some("fish") => Salida::bien(completado_fish()),
        Some(otro) => Salida::error(format!("shell desconocida: {otro} (bash, zsh o fish)"), USO),
        None => Salida::error("falta la shell: completar <bash|zsh|fish>", USO),
    }
}

fn completado_bash() -> String {
    format!(
        r#"_campus_fuentes() {{
    local actual previo
    actual="${{COMP_WORDS[COMP_CWORD]}}"
    previo="${{COMP_WORDS[COMP_CWORD-1]}}"
    case "$previo" in
        completar) COMPREPLY=($(compgen -W "bash zsh fish" -- "$actual")); return 0 ;;
        --shell|--consulta|--nombre|--descripcion|--ahora|--limite|--desde|--hasta|--max)
            return 0 ;;
    esac
    if [[ "$actual" == -* ]]; then
        COMPREPLY=($(compgen -W "--help --version --humano --json --consulta --max --desde --hasta --nombre --descripcion --limite --ahora" -- "$actual"))
        return 0
    fi
    COMPREPLY=($(compgen -W "{subcomandos}" -- "$actual"))
    COMPREPLY+=($(compgen -f -- "$actual"))
}}
complete -F _campus_fuentes {nombre}
"#,
        subcomandos = SUBCOMANDOS.join(" "),
        nombre = NOMBRE
    )
}

fn completado_zsh() -> String {
    format!(
        r#"#compdef {nombre}
_{nombre}() {{
    local -a ordenes
    ordenes=({subcomandos})
    _arguments \
        '1:orden:({subcomandos})' \
        '*:fichero:_files' \
        '--humano[salida de terminal]' \
        '--json[salida JSON]'
}}
_{nombre} "$@"
"#,
        nombre = NOMBRE,
        subcomandos = SUBCOMANDOS.join(" ")
    )
}

fn completado_fish() -> String {
    let mut lineas = vec![format!(
        "complete -c {} -f -n '__fish_use_subcommand' -a '{}'",
        NOMBRE,
        SUBCOMANDOS.join(" ")
    )];
    let mut opciones = BTreeMap::new();
    opciones.insert("humano", "salida de terminal");
    opciones.insert("json", "salida JSON");
    opciones.insert("consulta", "términos de búsqueda");
    opciones.insert("max", "fragmentos como mucho");
    opciones.insert("desde", "primer día AAAA-MM-DD");
    opciones.insert("hasta", "último día AAAA-MM-DD");
    opciones.insert("ahora", "segundos desde la época");
    for (nombre, descripcion) in opciones {
        lineas.push(format!(
            "complete -c {NOMBRE} -l {nombre} -d '{descripcion}'"
        ));
    }
    lineas.join("\n")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn argumentos(texto: &str) -> Vec<String> {
        texto.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn sin_argumentos_ensena_la_ayuda() {
        let salida = despachar(&[]);
        assert_eq!(salida.codigo, 0);
        assert!(salida.texto.contains("campus-fuentes"));
    }

    #[test]
    fn una_orden_desconocida_sale_con_64() {
        let salida = despachar(&argumentos("volar"));
        assert_eq!(salida.codigo, USO);
        assert!(salida.texto.contains("orden desconocida"));
    }

    #[test]
    fn el_inventario_dice_lo_que_esta_y_lo_que_falta() {
        let salida = despachar(&argumentos("fuentes"));
        assert_eq!(salida.codigo, 0);
        let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
        let claves: Vec<&str> = documento["fuentes"]
            .as_array()
            .expect("fuentes es lista")
            .iter()
            .filter_map(|fuente| fuente["clave"].as_str())
            .collect();
        assert!(claves.contains(&"ics"));
        assert!(claves.contains(&"red"));
        let avisos = documento["avisos"].as_array().expect("avisos es lista");
        assert!(
            avisos
                .iter()
                .any(|aviso| aviso.as_str().unwrap_or_default().contains("sintéticos")),
            "el inventario tiene que avisar de que los fixtures son sintéticos"
        );
        let ics = documento["fuentes"]
            .as_array()
            .expect("lista")
            .iter()
            .find(|fuente| fuente["clave"] == json!("ics"))
            .expect("hay entrada de ics");
        assert_eq!(ics["estado"], json!("portado"));
    }

    #[test]
    fn el_completado_no_necesita_red_ni_ficheros() {
        for shell in ["bash", "zsh", "fish"] {
            let salida = despachar(&argumentos(&format!("completar {shell}")));
            assert_eq!(salida.codigo, 0, "completar {shell}");
            assert!(salida.texto.contains(NOMBRE));
            assert!(salida.texto.contains("ics"));
        }
        assert_eq!(despachar(&argumentos("completar tcsh")).codigo, USO);
        assert_eq!(despachar(&argumentos("completar")).codigo, USO);
    }

    #[test]
    fn simular_reutiliza_el_dominio_del_piloto() {
        let salida = despachar(&argumentos(
            r#"simular {"parts":[{"name":"Prácticas","weight":30,"grade":7.5},{"name":"Examen","weight":70}]}"#,
        ));
        assert_eq!(salida.codigo, 0, "{}", salida.texto);
        let documento: Value = serde_json::from_str(&salida.texto).expect("JSON válido");
        assert_eq!(documento["tipo"], json!("simulacion_notas"));
    }

    #[test]
    fn simular_avisa_de_un_json_que_no_sirve() {
        assert_eq!(despachar(&argumentos("simular {no es json}")).codigo, USO);
        assert_eq!(
            despachar(&argumentos(r#"simular {"parts":[]}"#)).codigo,
            FALLO
        );
    }
}
