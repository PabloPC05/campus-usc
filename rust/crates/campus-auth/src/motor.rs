//! El motor por líneas JSON que conduce la ventana nativa (#51) y el documento `state` que pinta.
//!
//! El proceso se comporta como un filtro: lee una orden por línea de la entrada, escribe una
//! respuesta por línea en la salida y termina cuando la entrada se cierra. Ni daemon, ni hilo de
//! fondo, ni temporizador: si nadie lee, la tubería se llena y el proceso espera; si se cierra la
//! entrada, muere. Es lo que #51 necesita para no dejar nada vivo detrás de una ventana que se
//! cierra.
//!
//! # El transporte
//!
//! Entra un objeto por línea, `{"command": "…"}`. Las órdenes son siete y no hay más:
//!
//! | orden             | qué hace                                                        |
//! |-------------------|-----------------------------------------------------------------|
//! | `state`           | devuelve el documento, sin abrir nada ni pedir nada              |
//! | `log_in`          | [`Gestor::autorizar`]: el camino oficial, con consentimiento local |
//! | `reconnect`       | [`Gestor::renovar`]: la cuenta recordada                          |
//! | `log_out`         | [`Gestor::olvidar`]: borra la copia local                         |
//! | `install_browser` | no: esta distribución no descarga navegadores                     |
//! | `read_preflight`  | la asignatura declarada y la sesión, **sin red** (`course_id`)     |
//! | `read_course`     | la lectura vertical de esa asignatura, con la allowlist delante    |
//!
//! Las dos de lectura necesitan `{"command": "read_course", "course_id": 91001}`. La primera
//! contesta `{"type":"read","phase":"preflight","preflight":{…}}` y no toca la red; la segunda,
//! `{"type":"read","phase":"read","lectura":{…}}`. En los dos casos, un fallo es
//! `{"type":"error","code":…,"message":…,"action":…}` con el código estable de
//! [`crate::vertical::ErrorLectura`], y ninguna de las dos devuelve una credencial.
//!
//! Sale una línea por orden, siempre JSON compacto y siempre válido:
//!
//! * `{"type":"state","protocol":1,"state":{…}}` cuando la orden termina;
//! * `{"type":"error","code":"…","message":"…","action":"…"}` cuando no.
//!
//! Una línea que no es JSON, un JSON sin `command` o una orden que no es de las cinco se contestan
//! con un error (`orden_invalida`, `orden_invalida`, `orden_desconocida`) y el bucle sigue con la
//! línea siguiente: una línea mala no tumba al motor. Una línea en blanco también es una línea
//! mala: se contesta en vez de callarse, para que quien escribe sepa que aquello no era una orden.
//!
//! Si la entrada se cierra a media línea, lo que llegó se atiende igual: es una línea sin salto
//! final, no una línea que no existe.
//!
//! # Dos formas del mismo contrato, y por qué este módulo es la unión
//!
//! [`crate::contrato`] ya tenía el JSON de #40: `capacities`, `session`, `connections` y `error`.
//! Ese dialecto lo consume un cliente de datos y contesta «¿qué puedo hacer y dónde está la
//! credencial?», pero no dice qué pantalla pintar. #51 necesita lo otro: título, estado de
//! pantalla, explicación, acción principal y avisos, además de las dos filas.
//!
//! Así que conviven dos formas y este documento es la unión de las dos, no un tercer dialecto:
//! `session` es [`crate::contrato::sesion_json`] tal cual, `connections` es
//! [`crate::contrato::conexiones`] tal cual y los fallos son [`crate::contrato::error_json`] con un
//! `type` delante. Quien lea `session.credential` está leyendo `Origen::como_texto()`, y quien lea
//! una fila está leyendo las mismas palabras que lee la ventana de #40. Lo único que se añade aquí
//! es lo que #40 no tenía porque no había pantalla: `title`, `state`, `explanation`, `primary`,
//! `secondary`, `notices`, `methods`, `writes` y `campus_state`.
//!
//! # Invariantes que este módulo no rompe
//!
//! * **Ningún secreto sale.** `session.credential` es una ubicación (`keyring`, `private_file`,
//!   `environment`, `request`, `none`), nunca el valor: el documento no tiene ningún campo donde
//!   poner una cookie, un `sesskey` o un token. Los fallos son `{code, message, action}`, y el
//!   texto que llega a `explanation` y a `notices` es el de [`crate::contrato`] o una frase fija de
//!   este módulo.
//! * **`log_out` es local.** Este crate no tiene cliente HTTP: cerrar sesión borra la copia de este
//!   equipo (cookie y `sesskey`) y **no** se envía nada al Campus —ni una petición, ni una
//!   redirección, ni un «cerrar sesión» en Moodle—, porque la sesión del Campus se cierra donde se
//!   abrió. La pantalla lo dice con esas palabras en `explanation`.
//! * **Las dos conexiones son independientes.** Las filas vienen de [`crate::contrato`], que no
//!   deriva el estado del correo del del Campus ni al revés.
//! * **Un intento a la vez.** Mientras una orden está dentro del gestor, `intento_en_curso` vale
//!   `true` y el documento que se pidiera en ese momento sería `busy`, sin acción principal. En
//!   este protocolo nadie puede preguntar a mitad —una orden, una respuesta—, así que el `busy`
//!   solo lo ve quien llame a [`MotorDeSesion::documento`] desde dentro de un intento; la respuesta
//!   a la orden cuenta cómo quedó la sesión, no cómo empezó.
//! * **`reconnecting` no se inventa.** #51 lo prevé para la cuenta recordada; aquí
//!   [`Estado::Autorizando`] se llama `connecting` también durante [`Gestor::renovar`], porque el
//!   estado del gestor no distingue los dos intentos y no se añade una distinción que no tiene.

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::contrato::{self, EstadoCorreo};
use crate::reloj::{Reloj, RelojSistema};
use crate::sesion::{
    Ambito, Consentimiento, Disponibilidad, ErrorSesion, Estado, FlujoOficial, Gestor,
    SesionAutorizada,
};
use crate::vertical::{ErrorLectura, LecturaVertical};

/// La versión del protocolo de líneas, la que viaja en cada respuesta `state`.
pub const PROTOCOLO: i64 = 1;

/// La clave de la orden en la línea de entrada.
const CLAVE_ORDEN: &str = "command";

/// Las cinco órdenes del contrato de #51, más las dos de la lectura vertical.
const ORDEN_ESTADO: &str = "state";
const ORDEN_ENTRAR: &str = "log_in";
const ORDEN_RECONECTAR: &str = "reconnect";
const ORDEN_SALIR: &str = "log_out";
const ORDEN_INSTALAR_NAVEGADOR: &str = "install_browser";
const ORDEN_PREFLIGHT: &str = "read_preflight";
const ORDEN_LEER: &str = "read_course";

/// El `type` de una respuesta, que es lo que #51 mira para decidir qué hacer con la línea.
const TIPO_ESTADO: &str = "state";
const TIPO_ERROR: &str = "error";
const TIPO_LECTURA: &str = "read";

/// La clave del argumento de las dos órdenes de lectura.
const CLAVE_CURSO: &str = "course_id";

/// La fase de una respuesta de lectura: el preflight (sin red) o la lectura (con red).
const FASE_PREFLIGHT: &str = "preflight";
const FASE_LECTURA: &str = "read";

/// Lo que se contesta cuando la lectura no está montada en este motor.
const CODIGO_SIN_ALCANCE: &str = "sin_alcance";
const TEXTO_LECTURA_SIN_ALCANCE: &str = "Este motor no tiene ninguna autorización de alcance \
cargada, así que no puede leer ninguna asignatura. No se ha hecho nada.";

/// Lo que se contesta cuando la orden no trae un `course_id` entero y positivo.
const CODIGO_CURSO_INVALIDO: &str = "curso_invalido";
const TEXTO_CURSO_INVALIDO: &str = "La orden de lectura necesita un «course_id» entero y positivo. \
No se ha hecho nada.";

/// Los dos códigos estables de las líneas que no llegan al gestor.
const CODIGO_ORDEN_DESCONOCIDA: &str = "orden_desconocida";
const CODIGO_ORDEN_INVALIDA: &str = "orden_invalida";

/// El código con el que #51 decide si ofrece descargar un navegador. Se usa también como pantalla,
/// porque la pantalla de #51 y el motivo de #40 se llaman igual y así no hace falta una tabla.
const SIN_NAVEGADOR: &str = "no_browser";

/// Igual que [`SIN_NAVEGADOR`], para el equipo que no tiene dónde abrir una ventana.
const SIN_PANTALLA: &str = "no_screen";

/// Las pantallas restantes de #51 (`ready`, `busy`).
const LISTA: &str = "ready";
const OCUPADA: &str = "busy";

/// El título de la pantalla: el mismo que enseñan las cinco pantallas de #51.
const TITULO: &str = "Entrar en el Campus";

/// La frase que va encima de los botones cuando todavía no hay una sesión que usar.
const EXPLICACION_ENTRADA: &str =
    "La contraseña y el aviso del móvil se escriben en la web oficial de la USC, nunca aquí.";

/// Lo que se dice cuando cerrar sesión aquí es lo único que se hace.
const EXPLICACION_LOCAL: &str =
    "Cerrar la sesión de este equipo solo borra la copia local: no se envía nada al Campus.";

/// El aviso de que hay un intento en marcha.
const AVISO_OCUPADO: &str =
    "Hay un intento en marcha: espera a que termine antes de pedir otra cosa.";

/// El texto de la orden que este binario no puede cumplir.
const TEXTO_SIN_NAVEGADOR: &str = "Esta distribución no descarga navegadores: la ventana de acceso \
se abre en el navegador que ya tengas instalado (Chrome, Edge o Brave) y, si no hay ninguno, hay \
que entrar desde un equipo que lo tenga. No se ha descargado nada.";

/// El texto de una línea que no es una orden del protocolo.
const TEXTO_ORDEN_INVALIDA: &str = "La línea no es una orden de este protocolo: se espera un objeto \
JSON con la clave «command». No se ha hecho nada.";

/// El texto de una orden que este motor no conoce.
const TEXTO_ORDEN_DESCONOCIDA: &str = "No conozco esa orden. Las que hablan este protocolo son \
`state`, `log_in`, `reconnect`, `log_out` e `install_browser`. No se ha hecho nada.";

/// Quien atiende una orden y devuelve la respuesta ya resuelta.
///
/// Existe para poder probar el bucle de [`atender_lineas`] sin gestor, sin llavero y sin flujo: el
/// bucle no sabe nada de sesiones, solo de líneas.
pub trait Atender {
    /// La respuesta a una orden, ya como documento JSON.
    fn atender(&mut self, orden: &str) -> Value;

    /// La respuesta a una orden que además trae argumentos.
    ///
    /// Tiene implementación por defecto —la de [`Atender::atender`]— para que un motor que no lee
    /// argumentos siga compilando y contestando igual. El que sí los usa (la lectura vertical)
    /// reimplementa esta y no la otra.
    fn atender_con(&mut self, orden: &str, documento: &Value) -> Value {
        let _ = documento;
        self.atender(orden)
    }
}

/// Atiende órdenes por líneas hasta que la entrada se cierra.
///
/// Una orden por línea por la entrada, una respuesta por línea por la salida, y nada más: cuando
/// `read_line` devuelve cero, se devuelve `Ok(())` y no queda nada vivo.
///
/// # Errors
///
/// El error de lectura de la entrada o el de escritura de la salida. Una línea que no es una orden
/// **no** es un error de este bucle: se contesta con `orden_invalida` y se sigue.
pub fn atender_lineas<R: BufRead, W: Write>(
    atender: &mut dyn Atender,
    mut entrada: R,
    salida: &mut W,
) -> std::io::Result<()> {
    let mut linea = String::new();
    loop {
        linea.clear();
        if entrada.read_line(&mut linea)? == 0 {
            return Ok(());
        }
        // La respuesta se serializa con `to_writer` y no con `to_string`: una sola pasada, una sola
        // línea, y sin construir una cadena intermedia con el documento dentro.
        serde_json::to_writer(&mut *salida, &responder(atender, &linea))?;
        salida.write_all(b"\n")?;
        salida.flush()?;
    }
}

/// La respuesta a una línea: a la orden, o el error de que aquello no era una orden.
fn responder(atender: &mut dyn Atender, linea: &str) -> Value {
    let Some((orden, documento)) = orden_de(linea) else {
        return error_propio(CODIGO_ORDEN_INVALIDA, TEXTO_ORDEN_INVALIDA);
    };
    atender.atender_con(&orden, &documento)
}

/// La orden de una línea y su documento, o `None` si la línea no es una orden.
fn orden_de(linea: &str) -> Option<(String, Value)> {
    let documento: Value = serde_json::from_str(linea.trim()).ok()?;
    let orden = documento.get(CLAVE_ORDEN)?.as_str()?.trim();
    if orden.is_empty() {
        return None;
    }
    Some((orden.to_owned(), documento))
}

/// Un fallo con la forma del contrato de #40 más el `type` del protocolo de #51.
fn error_propio(codigo: &str, mensaje: &str) -> Value {
    con_tipo_error(json!({
        "code": codigo,
        "message": mensaje,
        "action": "",
    }))
}

/// El `type` de una respuesta de error, delante de `{code, message, action}`.
///
/// Se reconstruye el objeto para que `type` vaya primero: un humano que mire la línea de la salida
/// lee antes qué es que por qué falló, y el orden no cambia nada de lo que consulta la ventana.
fn con_tipo_error(documento: Value) -> Value {
    let Value::Object(mapa) = documento else {
        return documento;
    };
    let mut con_tipo = serde_json::Map::new();
    con_tipo.insert("type".to_owned(), Value::from(TIPO_ERROR));
    for (clave, valor) in mapa {
        con_tipo.insert(clave, valor);
    }
    Value::Object(con_tipo)
}

/// El fallo de sesión como respuesta del protocolo.
fn respuesta_de_error(error: &ErrorSesion) -> Value {
    con_tipo_error(contrato::error_json(error))
}

/// El fallo de una lectura como respuesta del protocolo: `{code, message, action}` con su `type`.
fn lectura_de_error(error: &ErrorLectura) -> Value {
    con_tipo_error(error.como_json())
}

/// El `course_id` de una orden de lectura, si lo trae entero y positivo.
fn curso_de(documento: &Value) -> Option<i64> {
    documento
        .get(CLAVE_CURSO)
        .and_then(Value::as_i64)
        .filter(|curso| *curso > 0)
}

/// Una acción que la ventana puede pedir y lo que se lee en el botón.
fn accion(clave: &str, texto: &str) -> Value {
    json!({ "action": clave, "text": texto })
}

/// El motor de la sesión: el gestor, el flujo oficial, el correo, quién consintió y la lectura.
pub struct MotorDeSesion {
    gestor: Arc<Gestor>,
    flujo: Arc<dyn FlujoOficial>,
    correo: EstadoCorreo,
    por: String,
    intento_en_curso: bool,
    lectura: Option<Arc<LecturaVertical>>,
}

impl std::fmt::Debug for MotorDeSesion {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("MotorDeSesion")
            .field("gestor", &self.gestor)
            .field("correo", &self.correo)
            .field("por", &self.por)
            .field("intento_en_curso", &self.intento_en_curso)
            .finish_non_exhaustive()
    }
}

impl MotorDeSesion {
    /// El motor con su gestor, su flujo y la persona que consiente en este equipo.
    ///
    /// `por` vacío no es un error de construcción: es un motor que, al pedirle `log_in` o
    /// `reconnect`, contesta `needs_person`, porque sin persona no hay autorización local.
    #[must_use]
    pub fn nuevo(
        gestor: Arc<Gestor>,
        flujo: Arc<dyn FlujoOficial>,
        correo: EstadoCorreo,
        por: &str,
    ) -> Self {
        Self {
            gestor,
            flujo,
            correo,
            por: por.trim().to_owned(),
            intento_en_curso: false,
            lectura: None,
        }
    }

    /// El mismo motor con otro estado del correo: es otro proveedor y otra fila.
    #[must_use]
    pub fn con_correo(mut self, correo: EstadoCorreo) -> Self {
        self.correo = correo;
        self
    }

    /// El mismo motor con la lectura vertical montada: el alcance escrito a mano y su transporte.
    ///
    /// Sin esto, el motor sigue contestando `state` y las cinco órdenes de la ventana, y las dos de
    /// lectura fallan con [`TEXTO_LECTURA_SIN_ALCANCE`]: no hay ninguna asignatura declarada.
    #[must_use]
    pub fn con_lectura(mut self, lectura: Arc<LecturaVertical>) -> Self {
        self.lectura = Some(lectura);
        self
    }

    /// El documento `state` resuelto, sin secretos.
    ///
    /// Es exactamente lo que lee `Documento::desde_json` de #51: un campo que falte cae allí a su
    /// valor seguro y un campo que sobre se ignora, así que este documento puede crecer sin romper
    /// una ventana vieja.
    ///
    /// Componer el documento pregunta al almacén dónde está la credencial —una vez por cada helper
    /// de [`crate::contrato`] que se reutiliza— y no escribe nada: `state` no abre ventanas, no
    /// toca la red y no cambia la sesión.
    #[must_use]
    pub fn documento(&self) -> Value {
        let estado = self.gestor.estado_con(self.intento_en_curso);
        let disponibilidad = self.flujo.disponibilidad();
        let conexiones = contrato::conexiones(&self.gestor, self.correo);
        let capacidades = contrato::capacidades(
            &self.gestor,
            Arc::as_ref(&self.flujo),
            self.intento_en_curso,
        );
        let detalle = detalle_del_campus(&conexiones);
        json!({
            "title": TITULO,
            "state": self.pantalla(&disponibilidad),
            "explanation": explicacion(&estado, &detalle),
            "primary": self.principal(&estado, &disponibilidad),
            "secondary": self.secundarias(&estado, &disponibilidad),
            "notices": self.avisos(&disponibilidad),
            // `methods` es el de #40 tal cual: la lista de caminos que este equipo puede ofrecer.
            // La ventana de #51 no lo pinta —lo ignora, como cualquier campo que no conozca— y las
            // pantallas de esa rama lo llevan, así que se traduce en vez de desaparecer.
            "methods": capacidades["methods"].clone(),
            "session": contrato::sesion_json(&self.gestor),
            "writes": json!({ "enabled": false }),
            "campus_state": estado.como_texto(),
            "connections": conexiones,
            // La sección de lectura vertical, tal y como la pinta la ventana: cuántas asignaturas hay
            // declaradas, cuál es el tope de curso académico y qué falta si no se puede leer. Sin
            // lectura montada se dice eso mismo, en vez de un `false` que parecería otra cosa.
            "lectura": self.resumen_de_lectura(),
        })
    }

    /// Lo que la ventana necesita de la lectura, sin red: el resumen del alcance o el motivo por el
    /// que este motor no lee.
    fn resumen_de_lectura(&self) -> Value {
        match self.lectura.as_ref() {
            Some(lectura) => lectura.resumen(),
            None => json!({
                "declarados": 0,
                "curso_maximo": Value::Null,
                // La forma del bloque es la misma con y sin autorización: una ventana no tiene que
                // saber si el motor se arrancó con `--alcance` para leer el campo.
                "sesion": self.gestor.estado() == Estado::Conectada,
                "listo": false,
                "pendiente": TEXTO_LECTURA_SIN_ALCANCE,
            }),
        }
    }

    /// La respuesta de un preflight: el documento del contrato con su fase delante.
    fn respuesta_de_preflight(&self, documento: &Value) -> Value {
        let Some(lectura) = self.lectura.as_ref() else {
            return error_propio(CODIGO_SIN_ALCANCE, TEXTO_LECTURA_SIN_ALCANCE);
        };
        let Some(curso) = curso_de(documento) else {
            return error_propio(CODIGO_CURSO_INVALIDO, TEXTO_CURSO_INVALIDO);
        };
        match lectura.preflight(curso) {
            Ok(preflight) => json!({
                "type": TIPO_LECTURA,
                "phase": FASE_PREFLIGHT,
                "preflight": preflight.como_json(),
            }),
            Err(error) => lectura_de_error(&error),
        }
    }

    /// La respuesta de una lectura: el documento con el contenido, o el fallo con su código.
    fn respuesta_de_lectura(&mut self, documento: &Value) -> Value {
        let Some(lectura) = self.lectura.as_ref().map(Arc::clone) else {
            return error_propio(CODIGO_SIN_ALCANCE, TEXTO_LECTURA_SIN_ALCANCE);
        };
        let Some(curso) = curso_de(documento) else {
            return error_propio(CODIGO_CURSO_INVALIDO, TEXTO_CURSO_INVALIDO);
        };
        // Leer es un intento más: mientras dura, el documento que se pidiera sería `busy`.
        self.intento_en_curso = true;
        let resultado = lectura.leer(curso);
        self.intento_en_curso = false;
        match resultado {
            Ok(leido) => json!({
                "type": TIPO_LECTURA,
                "phase": FASE_LECTURA,
                "lectura": leido,
            }),
            Err(error) => lectura_de_error(&error),
        }
    }

    /// La pantalla: `busy` si hay un intento, la que pida el flujo si no puede abrirse, `ready`.
    ///
    /// Un motivo que #51 no tiene como pantalla propia (`no_flow`, por ejemplo) deja la pantalla en
    /// `ready` y la razón en `notices`: hay pantalla, y lo que falta se dice al intentarlo.
    fn pantalla(&self, disponibilidad: &Disponibilidad) -> &'static str {
        if self.intento_en_curso {
            return OCUPADA;
        }
        if disponibilidad.disponible {
            return LISTA;
        }
        match disponibilidad.motivo.trim() {
            SIN_NAVEGADOR => SIN_NAVEGADOR,
            SIN_PANTALLA => SIN_PANTALLA,
            _ => LISTA,
        }
    }

    /// La acción principal, o `null` si no hay nada que ofrecer.
    fn principal(&self, estado: &Estado, disponibilidad: &Disponibilidad) -> Value {
        match self.pantalla(disponibilidad) {
            OCUPADA | SIN_PANTALLA => Value::Null,
            SIN_NAVEGADOR => accion(ORDEN_INSTALAR_NAVEGADOR, "Descargar el navegador de acceso"),
            _ => match estado {
                Estado::Conectada => accion(ORDEN_SALIR, "Cerrar la sesión de este equipo"),
                Estado::Caducada => accion(ORDEN_RECONECTAR, "Reconectar con la cuenta recordada"),
                Estado::SinSesion | Estado::Revocada | Estado::Error { .. } => {
                    accion(ORDEN_ENTRAR, "Entrar en el Campus")
                }
                Estado::Autorizando => Value::Null,
            },
        }
    }

    /// Las acciones secundarias, en orden.
    fn secundarias(&self, estado: &Estado, disponibilidad: &Disponibilidad) -> Value {
        let pantalla = self.pantalla(disponibilidad);
        if matches!(pantalla, OCUPADA | SIN_PANTALLA | SIN_NAVEGADOR) {
            return json!([]);
        }
        match estado {
            Estado::Caducada => json!([
                accion(ORDEN_ENTRAR, "Volver a entrar"),
                accion(ORDEN_SALIR, "Cerrar la sesión de este equipo"),
            ]),
            _ => json!([]),
        }
    }

    /// Los avisos: lo que hay que decir sin ocupar el sitio de la explicación.
    fn avisos(&self, disponibilidad: &Disponibilidad) -> Value {
        let mut avisos: Vec<String> = Vec::new();
        if self.intento_en_curso {
            avisos.push(AVISO_OCUPADO.to_owned());
        }
        if !disponibilidad.disponible {
            let detalle = disponibilidad.detalle.trim();
            let motivo = disponibilidad.motivo.trim();
            avisos.push(if detalle.is_empty() {
                format!("Este equipo no puede abrir el acceso oficial ({motivo}).")
            } else {
                detalle.to_owned()
            });
        }
        json!(avisos)
    }

    /// El consentimiento de la persona que conduce este motor, fechado ahora.
    fn consentimiento(&self) -> Option<Consentimiento> {
        Consentimiento::local(&self.por, RelojSistema.ahora(), Ambito::Campus)
    }

    /// La respuesta `state` con el documento de ahora.
    fn respuesta_de_estado(&self) -> Value {
        json!({
            "type": TIPO_ESTADO,
            "protocol": PROTOCOLO,
            "state": self.documento(),
        })
    }

    /// Ejecuta un intento con el consentimiento local y marca el rato que dura.
    ///
    /// La sesión que devuelve el gestor no se guarda aquí: su secreto ya está donde tiene que
    /// estar —el llavero o el archivo privado— y este motor no necesita copiarlo para contestar.
    /// Por eso el resultado se mira y se descarta.
    fn con_intento(
        &mut self,
        ejecutar: impl FnOnce(
            &Gestor,
            &dyn FlujoOficial,
            &Consentimiento,
        ) -> Result<SesionAutorizada, ErrorSesion>,
    ) -> Value {
        let Some(consentimiento) = self.consentimiento() else {
            return respuesta_de_error(&ErrorSesion::SinAutorizacionLocal);
        };
        self.intento_en_curso = true;
        let resultado = ejecutar(&self.gestor, Arc::as_ref(&self.flujo), &consentimiento);
        // Se apaga antes de construir el documento: lo que se contesta es cómo quedó la sesión.
        self.intento_en_curso = false;
        match resultado {
            Ok(_) => self.respuesta_de_estado(),
            Err(error) => respuesta_de_error(&error),
        }
    }

    /// `log_out`: borra la copia local y no habla con nadie.
    fn salir(&mut self) -> Value {
        self.intento_en_curso = false;
        match self.gestor.olvidar() {
            Ok(()) => self.respuesta_de_estado(),
            Err(error) => respuesta_de_error(&error),
        }
    }
}

impl Atender for MotorDeSesion {
    fn atender_con(&mut self, orden: &str, documento: &Value) -> Value {
        match orden {
            ORDEN_PREFLIGHT => self.respuesta_de_preflight(documento),
            ORDEN_LEER => self.respuesta_de_lectura(documento),
            _ => self.atender(orden),
        }
    }

    fn atender(&mut self, orden: &str) -> Value {
        match orden {
            ORDEN_ESTADO => self.respuesta_de_estado(),
            ORDEN_ENTRAR => self.con_intento(|gestor, flujo, consentimiento| {
                gestor.autorizar(flujo, consentimiento)
            }),
            ORDEN_RECONECTAR => self
                .con_intento(|gestor, flujo, consentimiento| gestor.renovar(flujo, consentimiento)),
            ORDEN_SALIR => self.salir(),
            ORDEN_INSTALAR_NAVEGADOR => error_propio(SIN_NAVEGADOR, TEXTO_SIN_NAVEGADOR),
            _ => error_propio(CODIGO_ORDEN_DESCONOCIDA, TEXTO_ORDEN_DESCONOCIDA),
        }
    }
}

/// El detalle de la fila del Campus, que es una sola tabla de palabras: la de [`crate::contrato`].
fn detalle_del_campus(conexiones: &Value) -> String {
    conexiones
        .get(0)
        .and_then(|fila| fila.get("detail"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// La frase de encima de los botones, con lo que hay que saber del estado.
///
/// El cierre local se dice en tres de los cinco estados: con sesión, porque es lo que va a hacer el
/// botón que hay debajo; sin sesión —que es como queda la pantalla justo después de `log_out` y en
/// un equipo recién instalado—, porque acaba de ocurrir o va a ocurrir y no se envía nada fuera; y
/// revocada, porque es exactamente lo que pasó.
fn explicacion(estado: &Estado, detalle: &str) -> String {
    match estado {
        Estado::Conectada | Estado::Revocada => format!("{detalle} {EXPLICACION_LOCAL}"),
        Estado::SinSesion => format!("{EXPLICACION_ENTRADA} {detalle} {EXPLICACION_LOCAL}"),
        Estado::Caducada | Estado::Autorizando | Estado::Error { .. } => {
            format!("{EXPLICACION_ENTRADA} {detalle}")
        }
    }
}
