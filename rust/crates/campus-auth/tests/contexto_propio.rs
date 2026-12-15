//! Estudio: leer el Campus **dentro de un contexto propio**, sin extensión y sin que la sesión salga.
//!
//! El estudio está en [`rust/docs/SESION-SIN-EXTENSION.md`](../../../docs/SESION-SIN-EXTENSION.md).
//! Este fichero es el prototipo mínimo que lo acompaña, y solo eso: no hay navegador de verdad, no
//! hay USC, y no hay ni un valor de sesión real en ninguna parte.
//!
//! Qué demuestra, y por qué contra un servidor ficticio en bucle local:
//!
//! - **La sesión no cruza la costura.** El contexto es el único que conoce el valor de sesión —aquí
//!   un valor de prueba inventado— y lo único que la aplicación recibe de vuelta es el cuerpo JSON
//!   de la lectura. No hay ningún tipo, campo ni método por el que el valor pueda salir del contexto.
//! - **La guarda de alcance va antes del contexto**, igual que en el corte vertical: un curso fuera
//!   de la lista 2025/2026 se rechaza sin que el contexto reciba nada, así que «cero peticiones» es
//!   una aserción sobre el servidor, no sobre el mensaje.
//! - **El contexto solo atiende la lectura declarada.** Una función nombrada por el cliente
//!   (`call_student_read` y compañía) no sale a la red: la costura la rechaza ella misma.
//! - **Sin contexto abierto no hay respaldo.** Cerrar el contexto deja la lectura en `SinSesion`; la
//!   función que lee no tiene otro camino por el que ir a buscar una credencial.
//! - **La rotación es del contexto, no de la aplicación.** Cuando el contexto cambia su sesión, la
//!   aplicación sigue leyendo igual y sigue sin ver el valor; la sesión anterior deja de valer en el
//!   servidor, que es lo que una rotación significa.
//! - **Una respuesta que intenta entregar material de sesión se rechaza.** Si el servidor contestara
//!   con un `sesskey` dentro del cuerpo, la lectura no se sirve, y el error nombra la clave, nunca
//!   el valor.
//! - **La sesión cerrada a mitad descarta la respuesta**, con el vigilante que ya existe
//!   ([`TransporteVigilado`]).
//!
//! Lo que **no** demuestra, y conviene no leer de más:
//!
//! - no hay navegador: el «contexto» es un doble que habla HTTP/1.1 a mano por `std::net`, así que
//!   nada de esto dice cómo se comporta Chrome, Firefox o Safari, ni cuánta memoria cuesta un
//!   navegador de verdad;
//! - no hay ninguna petición autenticada real, ni al Campus ni a ningún sitio: el servidor escucha
//!   en `127.0.0.1` y el contexto rechaza cualquier destino que no sea bucle local;
//! - no hay cookies: el valor de prueba viaja en una cabecera inventada porque lo que se estudia es
//!   la **costura**, no el medio de transporte de Moodle.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use campus_auth::generacion::Generaciones;
use campus_auth::vigia::TransporteVigilado;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use campus_core::alcance::{Alcance, FueraDeAlcance};
use serde_json::{Value, json};

/// El curso declarado: 2025/2026, inventado.
const CURSO: i64 = 91001;

/// El curso que está en marcha: no está en la lista y no debe ni nombrarse al servidor.
const CURSO_SIN_DECLARAR: i64 = 92001;

/// El valor de sesión del prototipo. **No es una credencial**: no abre nada, no viene de ningún
/// sitio y solo lo entiende el servidor de juguete de este fichero.
const SESION_DE_PRUEBA: &str = "valor-de-prueba-que-no-abre-nada";

/// El mismo, después de una rotación: también inventado.
const SESION_TRAS_LA_ROTACION: &str = "otro-valor-de-prueba-tras-rotar";

/// La cabecera inventada por la que viaja el valor de prueba. No es `Cookie` a propósito: aquí no
/// se estudia cómo viaja una cookie de Moodle, sino quién puede verla.
const CABECERA_DE_PRUEBA: &str = "x-sesion-de-prueba";

/// La única función que el contexto atiende, la misma del corte vertical.
const FUNCION_DE_LECTURA: &str = "core_course_get_contents";

/// La lista buena: un curso, 2025/2026.
fn lista_buena() -> Alcance {
    Alcance::desde_json(
        &json!({
            "curso_maximo_autorizado": "2025/2026",
            "cursos": [
                {"course_id": CURSO, "curso_academico": "2025/2026", "etiqueta": "asignatura de prueba"}
            ],
        })
        .to_string(),
    )
    .expect("la lista del prototipo tiene la forma que pide el dominio")
}

static CONTADOR: AtomicU32 = AtomicU32::new(0);

/// Una carpeta temporal propia de cada prueba, borrada al terminar.
struct Carpeta {
    ruta: std::path::PathBuf,
}

impl Carpeta {
    fn nueva(etiqueta: &str) -> Self {
        let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
        let ruta = std::env::temp_dir().join(format!(
            "campus-contexto-{etiqueta}-{}-{unico}",
            std::process::id()
        ));
        std::fs::create_dir_all(&ruta).expect("carpeta temporal");
        Self { ruta }
    }
}

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.ruta);
    }
}

/// Una petición que el servidor de juguete recibió.
#[derive(Debug, Clone)]
struct Recibida {
    objetivo: String,
    cabeceras: Vec<(String, String)>,
}

impl Recibida {
    fn cabecera(&self, nombre: &str) -> Option<&str> {
        self.cabeceras
            .iter()
            .find(|(clave, _)| clave == nombre)
            .map(|(_, valor)| valor.as_str())
    }
}

/// Un Campus de fantasía en `127.0.0.1`: contesta por ruta y exige el valor de sesión que él
/// mismo custodia.
///
/// Es distinto del `MoodleFicticio` de `soporte/servidor.rs` por un motivo concreto: aquel contesta
/// un guion **en orden**, y aquí hace falta que decida **por la cabecera de sesión**, porque eso es
/// justo lo que se mira cuando el contexto rota su sesión.
struct CampusDeFantasia {
    puerto: u16,
    sesion: Arc<Mutex<String>>,
    entrega_sesion: Arc<AtomicBool>,
    peticiones: Arc<Mutex<Vec<Recibida>>>,
    parar: Arc<AtomicBool>,
    hilo: Option<std::thread::JoinHandle<()>>,
}

impl CampusDeFantasia {
    fn arrancar() -> Self {
        let escucha = TcpListener::bind("127.0.0.1:0").expect("no se pudo escuchar en 127.0.0.1");
        let puerto = escucha.local_addr().expect("dirección local").port();
        let sesion = Arc::new(Mutex::new(SESION_DE_PRUEBA.to_owned()));
        let entrega_sesion = Arc::new(AtomicBool::new(false));
        let peticiones = Arc::new(Mutex::new(Vec::new()));
        let parar = Arc::new(AtomicBool::new(false));

        let sesion_del_hilo = Arc::clone(&sesion);
        let entrega_del_hilo = Arc::clone(&entrega_sesion);
        let registro = Arc::clone(&peticiones);
        let bandera = Arc::clone(&parar);
        let hilo = std::thread::Builder::new()
            .name("campus-de-fantasia".to_owned())
            .spawn(move || {
                for conexion in escucha.incoming() {
                    if bandera.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut flujo) = conexion else {
                        continue;
                    };
                    let Some(pedido) = leer_peticion(&mut flujo) else {
                        continue;
                    };
                    if let Ok(mut lista) = registro.lock() {
                        lista.push(pedido.clone());
                    }
                    let respuesta = contestar(&pedido, &sesion_del_hilo, &entrega_del_hilo);
                    let _ = escribir_respuesta(&mut flujo, &respuesta);
                }
            })
            .expect("no se pudo crear el hilo del servidor de juguete");

        Self {
            puerto,
            sesion,
            entrega_sesion,
            peticiones,
            parar,
            hilo: Some(hilo),
        }
    }

    fn peticiones(&self) -> Vec<Recibida> {
        self.peticiones
            .lock()
            .map(|lista| lista.clone())
            .unwrap_or_default()
    }

    /// La rotación, del lado del servidor: a partir de aquí la sesión anterior ya no vale.
    fn rotar(&self) {
        if let Ok(mut valor) = self.sesion.lock() {
            SESION_TRAS_LA_ROTACION.clone_into(&mut valor);
        }
    }

    /// Hace que la lectura conteste con un `sesskey` dentro del cuerpo: el caso del proveedor que
    /// intenta entregar material de sesión en la respuesta.
    fn entregar_sesion_en_el_cuerpo(&self, si: bool) {
        self.entrega_sesion.store(si, Ordering::SeqCst);
    }
}

impl Drop for CampusDeFantasia {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::SeqCst);
        // Una conexión de más para desbloquear el `accept` y que el hilo termine.
        let _ = TcpStream::connect(("127.0.0.1", self.puerto));
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

/// Una respuesta del servidor de juguete.
struct Contestacion {
    estado: u16,
    cuerpo: String,
}

fn leer_peticion(flujo: &mut TcpStream) -> Option<Recibida> {
    let copia = flujo.try_clone().ok()?;
    let mut lector = BufReader::new(copia);
    let mut linea_de_peticion = String::new();
    lector.read_line(&mut linea_de_peticion).ok()?;
    let objetivo = linea_de_peticion
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    if objetivo.is_empty() {
        return None;
    }
    let mut cabeceras = Vec::new();
    loop {
        let mut linea = String::new();
        if lector.read_line(&mut linea).ok()? == 0 {
            break;
        }
        let limpia = linea.trim_end();
        if limpia.is_empty() {
            break;
        }
        if let Some((clave, valor)) = limpia.split_once(':') {
            cabeceras.push((clave.trim().to_lowercase(), valor.trim().to_owned()));
        }
    }
    Some(Recibida {
        objetivo,
        cabeceras,
    })
}

fn contestar(
    pedido: &Recibida,
    sesion: &Arc<Mutex<String>>,
    entrega_sesion: &Arc<AtomicBool>,
) -> Contestacion {
    let ruta = pedido.objetivo.split('?').next().unwrap_or_default();
    let esperado = sesion.lock().map(|valor| valor.clone()).unwrap_or_default();
    if pedido.cabecera(CABECERA_DE_PRUEBA) != Some(esperado.as_str()) {
        return Contestacion {
            estado: 401,
            cuerpo: json!({"error": "la sesion de prueba no vale"}).to_string(),
        };
    }
    match ruta {
        "/quien-soy" => Contestacion {
            estado: 200,
            cuerpo: json!({"userid": 4242}).to_string(),
        },
        "/lib/ajax/service.php" => {
            let curso = pedido
                .objetivo
                .split_once("courseid=")
                .and_then(|(_, resto)| resto.split('&').next())
                .and_then(|numero| numero.parse::<i64>().ok());
            if curso != Some(CURSO) {
                return Contestacion {
                    estado: 404,
                    cuerpo: json!({"error": "curso desconocido"}).to_string(),
                };
            }
            if entrega_sesion.load(Ordering::SeqCst) {
                // Un proveedor que devuelve material de sesión en el cuerpo: lo que la lectura
                // tiene que rechazar.
                return Contestacion {
                    estado: 200,
                    cuerpo: json!({
                        "titulo": "asignatura sintetica",
                        "sesskey": "sesskey-de-prueba-que-no-debe-llegar",
                        "modulos": ["tema 1"],
                    })
                    .to_string(),
                };
            }
            Contestacion {
                estado: 200,
                cuerpo: json!({
                    "titulo": "asignatura sintetica",
                    "modulos": ["tema 1", "tema 2"],
                })
                .to_string(),
            }
        }
        _ => Contestacion {
            estado: 404,
            cuerpo: json!({"error": "ruta desconocida"}).to_string(),
        },
    }
}

fn escribir_respuesta(flujo: &mut TcpStream, contestacion: &Contestacion) -> std::io::Result<()> {
    let respuesta = format!(
        "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        contestacion.estado,
        contestacion.cuerpo.len(),
        contestacion.cuerpo
    );
    flujo.write_all(respuesta.as_bytes())?;
    flujo.flush()
}

/// El contexto propio: el único que conoce el valor de sesión.
///
/// Lo que la aplicación puede pedirle es `TransporteCampus`, y nada más: **no hay ningún método que
/// devuelva el valor**. Es la propiedad que este prototipo quiere tener por forma de tipo en vez de
/// por disciplina.
struct ContextoPropio {
    base: String,
    sesion: Mutex<String>,
    abierto: AtomicBool,
    peticiones_de_la_aplicacion: Mutex<Vec<String>>,
    /// Cuando está, el contexto cierra (o renueva) la sesión al terminar de contestar: la carrera
    /// que el vigilante tiene que notar.
    generaciones: Option<Arc<Generaciones>>,
}

impl std::fmt::Debug for ContextoPropio {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Ni el valor de sesión ni la base: lo que no se imprime no se filtra a un registro.
        formateador
            .debug_struct("ContextoPropio")
            .field("abierto", &self.abierto.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl ContextoPropio {
    /// Un contexto sobre el Campus de juguete.
    fn nuevo(campus: &CampusDeFantasia) -> Self {
        Self::en("127.0.0.1", campus.puerto).expect("el Campus de juguete está en bucle local")
    }

    /// Un contexto contra `host:puerto`. Solo bucle local: no hay parámetro para otra cosa.
    fn en(host: &str, puerto: u16) -> Result<Self, TransporteError> {
        if host != "127.0.0.1" {
            return Err(TransporteError::DestinoNoPermitido);
        }
        Ok(Self {
            base: format!("http://{host}:{puerto}"),
            sesion: Mutex::new(SESION_DE_PRUEBA.to_owned()),
            abierto: AtomicBool::new(true),
            peticiones_de_la_aplicacion: Mutex::new(Vec::new()),
            generaciones: None,
        })
    }

    /// La misma rotación, pero del lado del contexto: cambia su valor de prueba.
    fn rotar_su_sesion(&self) {
        if let Ok(mut valor) = self.sesion.lock() {
            SESION_TRAS_LA_ROTACION.clone_into(&mut valor);
        }
    }

    /// Cambia el valor que el contexto custodia, sin rotación: sirve para tener uno atrasado.
    fn con_sesion(mut self, valor: &str) -> Self {
        self.sesion = Mutex::new(valor.to_owned());
        self
    }

    /// Cierra el contexto: la persona cerró la ventana, o el perfil ya no está.
    fn cerrar(&self) {
        self.abierto.store(false, Ordering::SeqCst);
    }

    /// Cierra la sesión al contestar, para ejercitar el vigilante.
    fn cerrar_al_responder(mut self, generaciones: Arc<Generaciones>) -> Self {
        self.generaciones = Some(generaciones);
        self
    }

    fn peticiones_de_la_aplicacion(&self) -> Vec<String> {
        self.peticiones_de_la_aplicacion
            .lock()
            .map(|lista| lista.clone())
            .unwrap_or_default()
    }

    /// Habla con el Campus **desde dentro del contexto** y devuelve solo el cuerpo.
    ///
    /// Ni las cabeceras de la respuesta ni el valor de sesión salen de aquí: lo que vuelve es el
    /// cuerpo, y nada más.
    fn pedir(&self, ruta: &str) -> Result<String, TransporteError> {
        if !self.abierto.load(Ordering::SeqCst) {
            return Err(TransporteError::SinSesion);
        }
        let valor = self
            .sesion
            .lock()
            .map(|sesion| sesion.clone())
            .map_err(|_| TransporteError::SinSesion)?;
        let direccion = self
            .base
            .strip_prefix("http://")
            .ok_or(TransporteError::DestinoNoPermitido)?;
        let mut flujo = TcpStream::connect(direccion).map_err(|_| TransporteError::SinSesion)?;
        let peticion = format!(
            "GET {ruta} HTTP/1.1\r\nHost: {direccion}\r\n{CABECERA_DE_PRUEBA}: {valor}\r\nConnection: close\r\n\r\n"
        );
        flujo
            .write_all(peticion.as_bytes())
            .map_err(|_| TransporteError::SinSesion)?;
        let mut crudo = String::new();
        flujo
            .read_to_string(&mut crudo)
            .map_err(|_| TransporteError::Protocolo("no se pudo leer la respuesta".to_owned()))?;
        let (cabeceras, cuerpo) = crudo
            .split_once("\r\n\r\n")
            .ok_or_else(|| TransporteError::Protocolo("respuesta sin cabeceras".to_owned()))?;
        let estado = cabeceras
            .lines()
            .next()
            .and_then(|linea| linea.split_whitespace().nth(1))
            .and_then(|codigo| codigo.parse::<u16>().ok())
            .ok_or_else(|| TransporteError::Protocolo("respuesta sin estado".to_owned()))?;
        if let Some(generaciones) = &self.generaciones {
            // Entre el envío y la respuesta, la sesión cambió: es lo que el vigilante mira.
            generaciones.nueva_generacion("prueba: la sesion cambio al responder");
        }
        match estado {
            200 => Ok(cuerpo.to_owned()),
            401 | 403 => Err(TransporteError::CredencialRechazada),
            _ => Err(TransporteError::Protocolo(format!(
                "el contexto devolvio HTTP {estado}"
            ))),
        }
    }
}

impl TransporteCampus for ContextoPropio {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let cuerpo = self.pedir("/quien-soy")?;
        let valor: Value = serde_json::from_str(&cuerpo)
            .map_err(|_| TransporteError::Protocolo("identidad que no es JSON".to_owned()))?;
        let user_id = valor
            .get("userid")
            .and_then(Value::as_i64)
            .filter(|numero| *numero > 0)
            .ok_or(TransporteError::IdentidadInvalida)?;
        Ok(Identidad { user_id })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        // El contexto atiende una función y solo una. Lo demás no se convierte en una petición.
        if funcion != FUNCION_DE_LECTURA {
            return Err(TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            });
        }
        let curso = argumentos
            .get("courseid")
            .and_then(Value::as_i64)
            .ok_or_else(|| TransporteError::Protocolo("falta courseid".to_owned()))?;
        if let Ok(mut lista) = self.peticiones_de_la_aplicacion.lock() {
            lista.push(format!("{funcion} courseid={curso}"));
        }
        let cuerpo = self.pedir(&format!("/lib/ajax/service.php?courseid={curso}"))?;
        serde_json::from_str(&cuerpo)
            .map_err(|_| TransporteError::Protocolo("respuesta que no es JSON".to_owned()))
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::SesionHttp
    }
}

/// Lo que la aplicación entiende por «leer un curso». Ni un campo para la sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lectura {
    titulo: String,
    modulos: Vec<String>,
}

/// Por qué no se pudo leer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ErrorDeLectura {
    FueraDeAlcance(FueraDeAlcance),
    Transporte(TransporteError),
    /// El contexto devolvió material de sesión en el cuerpo: no se sirve.
    RespuestaConMaterialDeSesion(String),
    Forma,
}

impl std::fmt::Display for ErrorDeLectura {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FueraDeAlcance(error) => write!(formateador, "{error}"),
            Self::Transporte(error) => write!(formateador, "{error}"),
            Self::RespuestaConMaterialDeSesion(clave) => write!(
                formateador,
                "la respuesta trae «{clave}», que es material de sesion: no se sirve"
            ),
            Self::Forma => write!(formateador, "la respuesta no tiene la forma esperada"),
        }
    }
}

/// La guarda de alcance, antes de tocar el contexto, y la lectura, dentro del contexto.
fn leer_contenidos(
    transporte: &dyn TransporteCampus,
    alcance: &Alcance,
    curso: i64,
) -> Result<Lectura, ErrorDeLectura> {
    alcance
        .comprobar(curso)
        .map_err(|error| ErrorDeLectura::FueraDeAlcance(error.clone()))?;
    let valor = transporte
        .invocar(FUNCION_DE_LECTURA, &json!({ "courseid": curso }))
        .map_err(ErrorDeLectura::Transporte)?;
    if let Some(clave) = clave_de_sesion(&valor) {
        return Err(ErrorDeLectura::RespuestaConMaterialDeSesion(clave));
    }
    let titulo = valor
        .get("titulo")
        .and_then(Value::as_str)
        .ok_or(ErrorDeLectura::Forma)?
        .to_owned();
    let modulos = valor
        .get("modulos")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .ok_or(ErrorDeLectura::Forma)?;
    Ok(Lectura { titulo, modulos })
}

/// La primera clave del JSON que huele a material de sesión, por su nombre.
///
/// Devuelve la **clave**, nunca el valor: un nombre de campo no es un secreto y el valor sí.
fn clave_de_sesion(valor: &Value) -> Option<String> {
    const SOSPECHOSAS: [&str; 4] = ["sesskey", "cookie", "session", "token"];
    match valor {
        Value::Object(mapa) => {
            for (clave, contenido) in mapa {
                let nombre = clave.to_lowercase();
                if SOSPECHOSAS.iter().any(|sospecha| nombre.contains(sospecha)) {
                    return Some(clave.clone());
                }
                if let Some(encontrada) = clave_de_sesion(contenido) {
                    return Some(encontrada);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(clave_de_sesion),
        _ => None,
    }
}

#[test]
fn la_lectura_ocurre_dentro_del_contexto_y_no_devuelve_ninguna_credencial() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);

    let lectura = leer_contenidos(&contexto, &lista_buena(), CURSO).expect("la lectura cabe");

    assert_eq!(
        lectura,
        Lectura {
            titulo: "asignatura sintetica".to_owned(),
            modulos: vec!["tema 1".to_owned(), "tema 2".to_owned()],
        }
    );
    // Lo único que la aplicación pidió al contexto: la función y el curso. Nada más.
    assert_eq!(
        contexto.peticiones_de_la_aplicacion(),
        vec![format!("{FUNCION_DE_LECTURA} courseid={CURSO}")]
    );
    // El servidor vio una petición, y el valor de sesión lo puso el contexto.
    let peticiones = campus.peticiones();
    assert_eq!(peticiones.len(), 1);
    assert_eq!(
        peticiones[0].cabecera(CABECERA_DE_PRUEBA),
        Some(SESION_DE_PRUEBA)
    );
    // Y el valor no aparece en nada de lo que la aplicación llegó a tener.
    assert!(!format!("{lectura:?}").contains(SESION_DE_PRUEBA));
    assert!(!lectura.titulo.contains(SESION_DE_PRUEBA));
}

#[test]
fn un_curso_fuera_de_la_lista_2025_2026_no_llega_ni_al_contexto() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);

    let error = leer_contenidos(&contexto, &lista_buena(), CURSO_SIN_DECLARAR)
        .expect_err("ese curso no está declarado");

    assert_eq!(
        error,
        ErrorDeLectura::FueraDeAlcance(FueraDeAlcance::CursoNoDeclarado {
            course_id: CURSO_SIN_DECLARAR
        })
    );
    assert_eq!(contexto.peticiones_de_la_aplicacion(), Vec::<String>::new());
    assert!(
        campus.peticiones().is_empty(),
        "no debe salir ni una petición"
    );
}

#[test]
fn una_funcion_que_el_contexto_no_atiende_no_sale_a_la_red() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);

    let error = contexto
        .invocar(
            "call_student_read",
            &json!({"function": "core_user_get_users", "arguments": {}}),
        )
        .expect_err("el contexto no atiende funciones nombradas por el cliente");

    assert_eq!(
        error,
        TransporteError::FuncionNoDisponible {
            funcion: "call_student_read".to_owned()
        }
    );
    assert!(campus.peticiones().is_empty());
}

#[test]
fn con_el_contexto_cerrado_la_lectura_falla_sin_red_y_sin_otro_camino() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);
    contexto.cerrar();

    let error = leer_contenidos(&contexto, &lista_buena(), CURSO).expect_err("no hay contexto");

    assert_eq!(
        error,
        ErrorDeLectura::Transporte(TransporteError::SinSesion)
    );
    assert!(campus.peticiones().is_empty());
}

#[test]
fn la_rotacion_es_del_contexto_y_la_aplicacion_no_ve_ningun_valor() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);

    let antes = leer_contenidos(&contexto, &lista_buena(), CURSO).expect("la primera lectura cabe");

    // Rota el servidor y el contexto, cada uno por su lado, como pasaría al renovar la sesión.
    campus.rotar();
    contexto.rotar_su_sesion();

    let despues = leer_contenidos(&contexto, &lista_buena(), CURSO).expect("la segunda también");

    assert_eq!(antes, despues);
    // Ni el valor de antes ni el de después aparecen en lo que la aplicación tiene.
    assert!(!format!("{antes:?}{despues:?}").contains(SESION_DE_PRUEBA));
    assert!(!format!("{antes:?}{despues:?}").contains(SESION_TRAS_LA_ROTACION));

    // Y la rotación fue de verdad: un contexto con el valor viejo ya no vale en el servidor.
    let atrasado = ContextoPropio::nuevo(&campus).con_sesion(SESION_DE_PRUEBA);
    let rechazo = leer_contenidos(&atrasado, &lista_buena(), CURSO)
        .expect_err("la sesión anterior ya no vale");
    assert_eq!(
        rechazo,
        ErrorDeLectura::Transporte(TransporteError::CredencialRechazada)
    );
}

#[test]
fn una_respuesta_que_intenta_entregar_la_sesion_se_rechaza() {
    let campus = CampusDeFantasia::arrancar();
    let contexto = ContextoPropio::nuevo(&campus);
    campus.entregar_sesion_en_el_cuerpo(true);

    let error = leer_contenidos(&contexto, &lista_buena(), CURSO)
        .expect_err("un cuerpo con material de sesión no se sirve");

    assert_eq!(
        error,
        ErrorDeLectura::RespuestaConMaterialDeSesion("sesskey".to_owned())
    );
    // El error nombra la clave y no el valor, que es lo que no puede salir ni en un mensaje.
    let texto = error.to_string();
    assert!(texto.contains("sesskey"));
    assert!(!texto.contains("sesskey-de-prueba-que-no-debe-llegar"));
}

#[test]
fn cerrar_la_sesion_a_mitad_descarta_la_lectura_en_vuelo() {
    let campus = CampusDeFantasia::arrancar();
    let carpeta = Carpeta::nueva("vigia");
    let generaciones = Arc::new(Generaciones::en(carpeta.ruta.join("generacion.json")));
    let contexto = ContextoPropio::nuevo(&campus).cerrar_al_responder(Arc::clone(&generaciones));
    let vigilado = TransporteVigilado::nuevo(
        Arc::new(contexto) as Arc<dyn TransporteCampus>,
        Arc::clone(&generaciones),
    );

    let error = leer_contenidos(&vigilado, &lista_buena(), CURSO)
        .expect_err("la sesión cambió mientras volaba la respuesta");

    assert_eq!(
        error,
        ErrorDeLectura::Transporte(TransporteError::GeneracionCambiada)
    );
    // La respuesta llegó a pedirse: lo que se descarta es lo que vuelve, no la petición.
    assert_eq!(campus.peticiones().len(), 1);
}

#[test]
fn el_contexto_solo_habla_con_bucle_local() {
    let error = ContextoPropio::en("campusvirtual.usc.es", 443)
        .expect_err("un contexto no puede apuntar fuera de 127.0.0.1");
    assert_eq!(error, TransporteError::DestinoNoPermitido);
}
