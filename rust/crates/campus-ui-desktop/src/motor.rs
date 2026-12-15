//! De dónde sale el estado y a quién se le piden las órdenes.
//!
//! Es la costura estrecha con las otras líneas del piloto:
//!
//! * [`SinMotor`] es el modo cerrado, el de por defecto: no hay sesión, ni datos, ni red, y
//!   cualquier orden se rechaza diciéndolo. Es el mismo modo que el del servidor MCP cuando no se
//!   enciende `CAMPUS_USC_RS_FIXTURES`.
//! * [`Sintetico`] lee documentos de estado escritos a mano (`fixtures/*.json`) y contesta sin
//!   red, sin llavero y sin navegador. Es lo que usan las pruebas y la demostración.
//! * [`Proceso`] habla el contrato de líneas JSON de #40 (`docs/ONBOARDING-ESCRITORIO.md`) con un
//!   programa que se pasa por argumento. Ese programa es el que decide los estados, abre la
//!   ventana oficial y guarda la sesión: **aquí no hay ni una línea de eso**. La ventana no sabe
//!   entrar en el Campus; solo pide y pinta.
//!
//! En los tres casos la regla es la misma: un proceso por orden, que se cierra al responder. Ni
//! daemon, ni hilo de fondo, ni temporizador.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use campus_ui_state::{Documento, EstadoCampus, EstadoCorreo, Fallo};
use serde_json::{Value, json};

/// De dónde salen los estados y a quién se piden las órdenes.
pub trait Motor: std::fmt::Debug {
    /// El estado actual, sin abrir nada.
    fn consultar(&mut self) -> Result<Documento, Fallo>;

    /// Ejecuta una orden del contrato (`log_in`, `log_out`, `reconnect`, `install_browser`) y
    /// devuelve el estado que queda.
    fn ordenar(&mut self, orden: &str) -> Result<Documento, Fallo>;
}

/// El modo cerrado: no hay motor de acceso detrás.
///
/// Contesta siempre el documento cerrado —sin sesión, sin datos y sin ninguna acción que se pueda
/// pulsar— y **rechaza cualquier orden** con un fallo que se lee. No inventa estados ni siquiera
/// para `log_in`: un binario sin motor de acceso no puede fingir que entra.
#[derive(Debug, Clone, Copy, Default)]
pub struct SinMotor;

impl SinMotor {
    /// El motor cerrado.
    #[must_use]
    pub fn nuevo() -> Self {
        Self
    }
}

impl Motor for SinMotor {
    fn consultar(&mut self) -> Result<Documento, Fallo> {
        Ok(Documento::cerrado())
    }

    fn ordenar(&mut self, orden: &str) -> Result<Documento, Fallo> {
        Err(Fallo::propio(&format!(
            "Esta ventana está en modo cerrado: no hay motor de acceso que pueda hacer «{orden}». \
             No se ha cambiado nada y no se ha abierto ninguna ventana del navegador."
        )))
    }
}

/// El documento del Campus desconectado, tal como lo escribe el motor.
fn documento(clave: &str) -> Documento {
    let valor: Value = serde_json::from_str(clave).unwrap_or_else(|_| json!({}));
    Documento::desde_json(&valor)
}

const DESCONECTADO: &str = include_str!("../fixtures/estado_desconectado.json");
const CONECTANDO: &str = include_str!("../fixtures/estado_conectando.json");
const CONECTADO: &str = include_str!("../fixtures/estado_conectado.json");
const CADUCADO: &str = include_str!("../fixtures/estado_caducado.json");
const SIN_NAVEGADOR: &str = include_str!("../fixtures/estado_sin_navegador.json");

/// El estado actual de un motor sintético, y el que viene después de una orden.
///
/// Es una máquina de estados pequeña y determinista: `log_in` deja «Conectando…» y, en la
/// siguiente consulta, «Conectado». Sirve para ver y probar los estados de la ventana sin tocar
/// una cuenta, un navegador ni una red.
#[derive(Debug, Clone)]
pub struct Sintetico {
    actual: Documento,
    siguiente: Option<Documento>,
}

impl Default for Sintetico {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl Sintetico {
    /// Un motor sintético en el estado «sin conexión».
    #[must_use]
    pub fn nuevo() -> Self {
        Self {
            actual: documento(DESCONECTADO),
            siguiente: None,
        }
    }

    /// Un motor sintético con el documento que se le dé (para enseñar un estado concreto).
    #[must_use]
    pub fn con_documento(actual: Documento) -> Self {
        Self {
            actual,
            siguiente: None,
        }
    }

    /// El motor del estado caducado, para probar «reconectar».
    #[must_use]
    pub fn caducado() -> Self {
        Self::con_documento(documento(CADUCADO))
    }

    /// El motor con un intento en marcha, para enseñar cómo se ve mientras conecta.
    #[must_use]
    pub fn conectando() -> Self {
        Self::con_documento(documento(CONECTANDO))
    }

    /// El motor del equipo sin navegador, para probar la descarga.
    #[must_use]
    pub fn sin_navegador() -> Self {
        Self::con_documento(documento(SIN_NAVEGADOR))
    }
}

impl Motor for Sintetico {
    fn consultar(&mut self) -> Result<Documento, Fallo> {
        if let Some(siguiente) = self.siguiente.take() {
            self.actual = siguiente;
        }
        Ok(self.actual.clone())
    }

    fn ordenar(&mut self, orden: &str) -> Result<Documento, Fallo> {
        match orden {
            "log_in" => {
                self.actual = documento(CONECTANDO);
                self.siguiente = Some(documento(CONECTADO));
                Ok(self.actual.clone())
            }
            "log_out" => {
                self.actual = documento(DESCONECTADO);
                self.siguiente = None;
                Ok(self.actual.clone())
            }
            "reconnect" => {
                let mut reconectando = documento(CONECTANDO);
                reconectando.campus = EstadoCampus::Reconectando;
                self.actual = reconectando;
                self.siguiente = Some(documento(CONECTADO));
                Ok(self.actual.clone())
            }
            "install_browser" => Err(Fallo::desde_codigo("no_browser")),
            otra => Err(Fallo::propio(&format!(
                "El motor sintético no sabe hacer «{otra}»; esta ventana no la ha inventado."
            ))),
        }
    }
}

impl Sintetico {
    /// El estado del correo, para las pruebas de independencia.
    #[must_use]
    pub fn con_correo(mut self, correo: EstadoCorreo) -> Self {
        let indice = usize::from(self.actual.conexiones.len() > 1);
        if let Some(fila) = self.actual.conexiones.get_mut(indice) {
            let (valor, detalle) = correo.texto();
            valor.clone_into(&mut fila.valor);
            detalle.clone_into(&mut fila.detalle);
        }
        self
    }
}

/// Habla con un programa que implemente el contrato de líneas JSON de #40.
///
/// Un proceso por orden: se escribe una línea, se lee hasta la respuesta `state` y se cierra el
/// proceso. Si el programa contesta con un `error`, se traduce a [`Fallo`] con su código; si no
/// contesta, se dice que no contestó. Nunca se guarda nada de lo que conteste.
#[derive(Debug)]
pub struct Proceso {
    programa: PathBuf,
    argumentos: Vec<String>,
}

impl Proceso {
    /// El programa que implementa el contrato.
    #[must_use]
    pub fn nuevo(programa: PathBuf) -> Self {
        Self {
            programa,
            argumentos: Vec::new(),
        }
    }

    /// Argumentos fijos del programa (no del protocolo).
    #[must_use]
    pub fn con_argumentos(mut self, argumentos: Vec<String>) -> Self {
        self.argumentos = argumentos;
        self
    }

    fn hablar(&self, orden: &Value) -> Result<Documento, Fallo> {
        let mut hijo = Command::new(&self.programa)
            .args(&self.argumentos)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| Fallo::propio(&format!("No se pudo arrancar el motor: {error}")))?;
        let linea = format!("{orden}\n");
        if let Some(entrada) = hijo.stdin.as_mut() {
            // Si el motor ya cerró la entrada no se abandona aquí: puede haber contestado antes
            // de cerrarla, y la respuesta está en el tubo de salida. Se escribe lo que se pueda y
            // se lee de todas formas; si no hay respuesta, se dirá eso y no otra cosa.
            let _ = entrada.write_all(linea.as_bytes());
            let _ = entrada.flush();
        }
        let salida = hijo
            .stdout
            .take()
            .ok_or_else(|| Fallo::propio("El motor no dejó leer su salida."))?;
        let mut respuesta = None;
        for texto in BufReader::new(salida).lines().map_while(Result::ok) {
            if let Some(documento) = interpretar(&texto) {
                respuesta = Some(documento);
                break;
            }
        }
        // Un proceso por orden: se cierra aquí, conteste o no. No queda nada en segundo plano.
        let _ = hijo.kill();
        let _ = hijo.wait();
        respuesta.unwrap_or_else(|| {
            Err(Fallo::propio(
                "El motor terminó sin dar el estado. No se ha cambiado nada desde esta ventana.",
            ))
        })
    }
}

impl Motor for Proceso {
    fn consultar(&mut self) -> Result<Documento, Fallo> {
        self.hablar(&json!({ "command": "state" }))
    }

    fn ordenar(&mut self, orden: &str) -> Result<Documento, Fallo> {
        self.hablar(&json!({ "command": orden }))
    }
}

/// Una línea del contrato, traducida. Lo que no sea `state` ni `error` se ignora: así un motor
/// que añada líneas nuevas no rompe esta ventana.
fn interpretar(linea: &str) -> Option<Result<Documento, Fallo>> {
    let valor: Value = serde_json::from_str(linea.trim()).ok()?;
    match valor.get("type")?.as_str()? {
        "state" => {
            let estado = valor.get("state")?;
            Some(Ok(Documento::desde_json(estado)))
        }
        "error" => {
            let codigo = valor
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("motor_error");
            Some(Err(Fallo::desde_codigo(codigo)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use campus_ui_state::EstadoCampus;

    #[test]
    fn el_motor_sintetico_pasa_por_conectando_y_llega_a_conectado() {
        let mut motor = Sintetico::nuevo();
        assert_eq!(
            motor.consultar().map(|d| d.campus),
            Ok(EstadoCampus::Desconectado)
        );
        assert_eq!(
            motor.ordenar("log_in").map(|d| d.campus),
            Ok(EstadoCampus::Conectando)
        );
        assert_eq!(
            motor.consultar().map(|d| d.campus),
            Ok(EstadoCampus::Conectado)
        );
    }

    #[test]
    fn reconectar_pasa_por_reconectando_y_salir_desconecta() {
        let mut motor = Sintetico::caducado();
        assert_eq!(
            motor.consultar().map(|d| d.campus),
            Ok(EstadoCampus::Caducada)
        );
        assert_eq!(
            motor.ordenar("reconnect").map(|d| d.campus),
            Ok(EstadoCampus::Reconectando)
        );
        assert_eq!(
            motor.consultar().map(|d| d.campus),
            Ok(EstadoCampus::Conectado)
        );
        assert_eq!(
            motor.ordenar("log_out").map(|d| d.campus),
            Ok(EstadoCampus::Desconectado)
        );
    }

    #[test]
    fn una_orden_que_el_motor_sintetico_no_conoce_no_inventa_un_estado() {
        let mut motor = Sintetico::nuevo();
        let error = motor.ordenar("publicar_notas").expect_err("no la conoce");
        assert_eq!(error.codigo, "interfaz");
        assert!(error.explicacion.contains("publicar_notas"));
    }

    #[test]
    fn instalar_el_navegador_solo_propone_la_descarga_si_falta() {
        let mut motor = Sintetico::sin_navegador();
        let fallo = motor
            .ordenar("install_browser")
            .expect_err("no hay descarga sintética");
        assert_eq!(fallo.codigo, "no_browser");
        assert_eq!(
            fallo.arreglo,
            Some(campus_ui_state::Arreglo::DescargarNavegador)
        );
    }

    #[test]
    fn el_modo_cerrado_no_tiene_sesion_ni_acepta_ordenes() {
        let mut motor = SinMotor::nuevo();
        let documento = motor.consultar().expect("el modo cerrado contesta siempre");
        assert_eq!(documento.campus, EstadoCampus::Desconectado);
        assert_eq!(documento.conexiones.len(), 2);
        assert!(documento.principal.is_none());
        assert_eq!(documento.secundarias.len(), 0);
        assert!(!documento.sesion_guardada);
        for orden in ["log_in", "log_out", "reconnect", "install_browser"] {
            let fallo = motor.ordenar(orden).expect_err("no hay motor de acceso");
            assert_eq!(fallo.codigo, "interfaz");
            assert!(fallo.explicacion.contains(orden), "{}", fallo.explicacion);
        }
        // Y después de intentarlo, el estado no ha cambiado: nada de «conectando» fingido.
        let despues = motor.consultar().expect("sigue contestando");
        assert_eq!(despues, documento);
    }

    #[test]
    fn el_modo_cerrado_contesta_el_mismo_documento_sin_leer_nada() {
        let primero = SinMotor::nuevo().consultar();
        let segundo = SinMotor::nuevo().consultar();
        assert_eq!(primero, segundo);
        let texto = format!("{primero:?}");
        for prohibido in ["MoodleSession", "wstoken", "cookie", "/Users/"] {
            assert!(
                !texto.contains(prohibido),
                "el documento cerrado lleva {prohibido}"
            );
        }
    }

    #[test]
    fn las_lineas_del_contrato_se_interpretan_y_lo_demas_se_ignora() {
        let estado = interpretar(r#"{"type":"state","state":{"campus_state":"connected"}}"#);
        assert!(matches!(estado, Some(Ok(_))));
        let fallo = interpretar(r#"{"type":"error","code":"busy","message":"espera"}"#);
        assert!(matches!(fallo, Some(Err(_))));
        assert!(interpretar(r#"{"type":"status","text":"Probando"}"#).is_none());
        assert!(interpretar("no es json").is_none());
        assert!(interpretar(r#"{"type":"desconocido"}"#).is_none());
    }

    /// Un programa que termina sin escribir nada: la peor respuesta posible del motor. Se usa el
    /// intérprete de cada sistema para que la prueba diga lo mismo en los tres.
    #[cfg(unix)]
    fn programa_mudo() -> (PathBuf, Vec<String>) {
        (
            PathBuf::from("/bin/sh"),
            vec!["-c".to_owned(), "exit 0".to_owned()],
        )
    }

    /// Lo mismo en Windows, con su intérprete de órdenes.
    #[cfg(windows)]
    fn programa_mudo() -> (PathBuf, Vec<String>) {
        let interprete = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned());
        (
            PathBuf::from(interprete),
            vec!["/C".to_owned(), "exit 0".to_owned()],
        )
    }

    #[test]
    fn un_motor_que_no_contesta_da_un_fallo_y_no_deja_proceso() {
        let (programa, argumentos) = programa_mudo();
        let mut motor = Proceso::nuevo(programa).con_argumentos(argumentos);
        let fallo = motor.consultar().expect_err("no hay respuesta");
        assert_eq!(fallo.codigo, "interfaz");
        assert!(
            fallo.explicacion.contains("sin dar el estado"),
            "{}",
            fallo.explicacion
        );
    }

    #[test]
    fn un_motor_que_no_se_puede_arrancar_lo_dice_y_no_inventa_un_estado() {
        let mut motor = Proceso::nuevo(PathBuf::from("motor-que-no-existe-en-ningun-sistema"));
        let fallo = motor.consultar().expect_err("no se puede arrancar");
        assert_eq!(fallo.codigo, "interfaz");
        assert!(
            fallo.explicacion.contains("No se pudo arrancar el motor"),
            "{}",
            fallo.explicacion
        );
    }

    #[test]
    fn las_fixtures_no_llevan_secretos_ni_datos_reales() {
        for fixture in [DESCONECTADO, CONECTANDO, CONECTADO, CADUCADO, SIN_NAVEGADOR] {
            let documento = documento(fixture);
            let texto = format!("{documento:?}");
            for prohibido in ["cookie", "password", "wstoken", "MoodleSession", "@usc.es"] {
                assert!(!texto.contains(prohibido), "la fixture lleva {prohibido}");
            }
            assert_eq!(documento.conexiones.len(), 2);
        }
    }
}
