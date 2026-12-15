//! El documento de estado, leído del contrato y nunca inventado.
//!
//! Las palabras de cada estado son las del contrato de #40: si aquí cambia una, la ventana dice
//! otra cosa que el motor y la persona lee dos verdades. Por eso están en un solo sitio y con
//! prueba propia.

use serde_json::Value;

/// El estado de la conexión con el Campus Virtual.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EstadoCampus {
    /// No hay sesión guardada en este equipo.
    #[default]
    Desconectado,
    /// Hay un intento en marcha con ventana.
    Conectando,
    /// Hay sesión guardada y sirve.
    Conectado,
    /// La sesión guardada ya no vale.
    Caducada,
    /// Se está probando la cuenta recordada, sin ventana.
    Reconectando,
    /// El último intento no terminó.
    Error,
}

impl EstadoCampus {
    /// La clave del contrato (`campus_state`).
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Desconectado => "disconnected",
            Self::Conectando => "connecting",
            Self::Conectado => "connected",
            Self::Caducada => "expired",
            Self::Reconectando => "reconnecting",
            Self::Error => "error",
        }
    }

    /// El par (valor, detalle) que se lee en la fila del Campus.
    #[must_use]
    pub fn texto(self) -> (&'static str, &'static str) {
        match self {
            Self::Desconectado => (
                "Sin conexión",
                "Todavía no hay ninguna sesión guardada en este equipo.",
            ),
            Self::Conectando => (
                "Conectando…",
                "Se está abriendo el acceso oficial. La contraseña se escribe en la web de la USC.",
            ),
            Self::Conectado => (
                "Conectado",
                "La sesión está guardada en el llavero de este equipo.",
            ),
            Self::Caducada => (
                "Sesión caducada",
                "La sesión guardada ya no vale. Vuelve a entrar para renovarla.",
            ),
            Self::Reconectando => (
                "Reconectando…",
                "Se está probando la cuenta recordada, sin abrir ventana.",
            ),
            Self::Error => (
                "No se pudo conectar",
                "El último intento no terminó. Vuelve a intentarlo.",
            ),
        }
    }

    /// Si el estado es un intento en marcha (y por tanto la acción principal está ocupada).
    #[must_use]
    pub fn en_marcha(self) -> bool {
        matches!(self, Self::Conectando | Self::Reconectando)
    }

    fn desde_clave(clave: &str) -> Option<Self> {
        Some(match clave {
            "disconnected" => Self::Desconectado,
            "connecting" => Self::Conectando,
            "connected" => Self::Conectado,
            "expired" => Self::Caducada,
            "reconnecting" => Self::Reconectando,
            "error" => Self::Error,
            _ => return None,
        })
    }
}

/// El estado de la conexión con el correo de la USC. Es de otro dueño y por eso no tiene
/// «conectando»: esta ventana no lo conecta, solo dice cómo está.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EstadoCorreo {
    /// Sin configurar. Es lo normal: el correo es opcional.
    #[default]
    NoConfigurado,
    /// El asistente de correo lo tiene conectado.
    Conectado,
    /// La sesión del correo caducó.
    Caducada,
    /// El correo no responde.
    Error,
}

impl EstadoCorreo {
    /// La clave del contrato.
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::NoConfigurado => "unavailable",
            Self::Conectado => "connected",
            Self::Caducada => "expired",
            Self::Error => "error",
        }
    }

    /// El par (valor, detalle) que se lee en la fila del correo.
    #[must_use]
    pub fn texto(self) -> (&'static str, &'static str) {
        match self {
            Self::NoConfigurado => (
                "No configurado (opcional)",
                "El correo de la USC se conecta desde tu asistente de correo, con su propio \
                 consentimiento. Esta ventana nunca pide ni guarda esa contraseña.",
            ),
            Self::Conectado => (
                "Conectado desde tu asistente de correo",
                "Esta ventana no guarda ninguna credencial del correo.",
            ),
            Self::Caducada => (
                "Sesión de correo caducada",
                "Vuelve a conectarlo desde tu asistente de correo; el Campus sigue funcionando igual.",
            ),
            Self::Error => (
                "El correo no responde",
                "Es independiente del Campus: lo que falle ahí no afecta a tu sesión del Campus.",
            ),
        }
    }

    fn desde_clave(clave: &str) -> Option<Self> {
        Some(match clave {
            "unavailable" => Self::NoConfigurado,
            "connected" => Self::Conectado,
            "expired" => Self::Caducada,
            "error" => Self::Error,
            _ => return None,
        })
    }
}

/// Qué se puede ofrecer en la pantalla, según lo que el motor sabe hacer en este equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EstadoPantalla {
    /// Hay ventana y hay pantalla: se ofrece entrar.
    #[default]
    Listo,
    /// Hay un intento en marcha: la acción principal está ocupada y se dice.
    Ocupado,
    /// No hay pantalla (un servidor): no se ofrece nada que necesite a una persona.
    SinPantalla,
    /// Hay pantalla pero no hay navegador: se ofrece descargar el de acceso.
    SinNavegador,
}

impl EstadoPantalla {
    fn desde_clave(clave: &str) -> Option<Self> {
        Some(match clave {
            "ready" => Self::Listo,
            "busy" => Self::Ocupado,
            "no_screen" => Self::SinPantalla,
            "no_browser" => Self::SinNavegador,
            _ => return None,
        })
    }
}

/// Cuál de las dos conexiones es una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdConexion {
    /// El Campus Virtual.
    Campus,
    /// El correo de la USC.
    Correo,
}

impl IdConexion {
    /// La clave del contrato (`id` de la fila).
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Campus => "campus",
            Self::Correo => "email",
        }
    }

    /// El título de la fila, que es también su nombre accesible.
    #[must_use]
    pub fn titulo(self) -> &'static str {
        match self {
            Self::Campus => "Campus Virtual",
            Self::Correo => "Correo de la USC",
        }
    }

    /// Si la conexión la lleva otro programa (y esta ventana solo la muestra).
    #[must_use]
    pub fn externa(self) -> bool {
        matches!(self, Self::Correo)
    }
}

/// El tono de una fila: lo que la cáscara usa para el color, nunca para decidir el texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tono {
    /// Ni bien ni mal: sin conexión, opcional.
    Neutro,
    /// Un intento en marcha.
    EnMarcha,
    /// Conectado.
    Bien,
    /// La sesión caducó.
    Caducado,
    /// Falló.
    Fallo,
}

/// Una de las dos conexiones, ya resuelta por el motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conexion {
    /// Cuál es.
    pub id: IdConexion,
    /// El estado ya traducido a tono.
    pub tono: Tono,
    /// La frase corta («Conectado», «Sin conexión»).
    pub valor: String,
    /// La explicación de una línea.
    pub detalle: String,
}

impl Conexion {
    /// El nombre accesible de la fila: título y valor juntos, que es lo que se lee de un tirón.
    #[must_use]
    pub fn nombre_accesible(&self) -> String {
        format!("{}: {}", self.id.titulo(), self.valor)
    }

    fn del_campus(estado: EstadoCampus) -> Self {
        let (valor, detalle) = estado.texto();
        Self {
            id: IdConexion::Campus,
            tono: tono_campus(estado),
            valor: valor.to_owned(),
            detalle: detalle.to_owned(),
        }
    }

    fn del_correo(estado: EstadoCorreo) -> Self {
        let (valor, detalle) = estado.texto();
        Self {
            id: IdConexion::Correo,
            tono: tono_correo(estado),
            valor: valor.to_owned(),
            detalle: detalle.to_owned(),
        }
    }

    /// La fila del Campus en modo cerrado. El valor es el mismo del contrato («Sin conexión»),
    /// porque es verdad; el detalle no promete una sesión que este binario no puede dar ni
    /// asegura que no exista: dice que aquí no hay quien la mire.
    fn cerrada_del_campus() -> Self {
        Self {
            id: IdConexion::Campus,
            tono: Tono::Neutro,
            valor: EstadoCampus::Desconectado.texto().0.to_owned(),
            detalle:
                "Este binario no trae motor de acceso: no hay ninguna sesión que enseñar aquí \
                      ni forma de crear una desde esta ventana."
                    .to_owned(),
        }
    }
}

fn tono_campus(estado: EstadoCampus) -> Tono {
    match estado {
        EstadoCampus::Desconectado => Tono::Neutro,
        EstadoCampus::Conectando | EstadoCampus::Reconectando => Tono::EnMarcha,
        EstadoCampus::Conectado => Tono::Bien,
        EstadoCampus::Caducada => Tono::Caducado,
        EstadoCampus::Error => Tono::Fallo,
    }
}

fn tono_correo(estado: EstadoCorreo) -> Tono {
    match estado {
        EstadoCorreo::NoConfigurado => Tono::Neutro,
        EstadoCorreo::Conectado => Tono::Bien,
        EstadoCorreo::Caducada => Tono::Caducado,
        EstadoCorreo::Error => Tono::Fallo,
    }
}

/// Una acción que el motor ofrece y la ventana puede pedir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accion {
    /// La clave del contrato (`log_in`, `log_out`, …). La ventana la reenvía tal cual.
    pub clave: String,
    /// Lo que se lee en el botón.
    pub texto: String,
}

impl Accion {
    /// Una acción nueva.
    #[must_use]
    pub fn nueva(clave: impl Into<String>, texto: impl Into<String>) -> Self {
        Self {
            clave: clave.into(),
            texto: texto.into(),
        }
    }
}

/// Dónde está guardado el secreto. Nunca el secreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UbicacionCredencial {
    /// En el llavero del sistema.
    Llavero,
    /// En un archivo privado, que esta distribución no usa.
    ArchivoPrivado,
    /// En una variable de entorno.
    Entorno,
    /// La pidió quien llamó, y no se guardó.
    Peticion,
    /// No hay ninguna.
    #[default]
    Ninguna,
}

impl UbicacionCredencial {
    fn desde_clave(clave: &str) -> Self {
        match clave {
            "keyring" => Self::Llavero,
            "private_file" => Self::ArchivoPrivado,
            "environment" => Self::Entorno,
            "request" => Self::Peticion,
            _ => Self::Ninguna,
        }
    }
}

/// Si las escrituras académicas están activadas. Se lee del motor; esta ventana no las enciende.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escrituras {
    /// Si están activadas.
    pub activas: bool,
    /// El título del bloque.
    pub titulo: String,
    /// La explicación del bloque.
    pub detalle: String,
}

impl Escrituras {
    /// El bloque de escrituras apagadas, con sus palabras.
    #[must_use]
    pub fn apagadas() -> Self {
        Self {
            activas: false,
            titulo: "Escrituras académicas desactivadas".to_owned(),
            detalle: "Esta instalación solo lee. Mensajes, entregas y cuestionarios no se tocan, \
                      y activarlo es una decisión aparte que no se toma desde esta pantalla."
                .to_owned(),
        }
    }

    /// El bloque de escrituras activadas, con sus palabras.
    #[must_use]
    pub fn activadas() -> Self {
        Self {
            activas: true,
            titulo: "Escrituras académicas activadas".to_owned(),
            detalle: "Cada escritura sigue pidiendo su vista previa y una confirmación nueva \
                      para esos parámetros exactos."
                .to_owned(),
        }
    }
}

impl Default for Escrituras {
    fn default() -> Self {
        Self::apagadas()
    }
}

/// El documento de estado completo, ya sin secretos y con las dos filas siempre presentes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documento {
    /// El título de la pantalla.
    pub titulo: String,
    /// Qué se puede ofrecer.
    pub pantalla: EstadoPantalla,
    /// La explicación de encima de los botones.
    pub explicacion: String,
    /// La acción principal, si hay una.
    pub principal: Option<Accion>,
    /// Las acciones secundarias, en orden.
    pub secundarias: Vec<Accion>,
    /// Los avisos, en orden y sin repetir.
    pub avisos: Vec<String>,
    /// El estado del Campus.
    pub campus: EstadoCampus,
    /// Las dos conexiones: Campus primero, correo después. Nunca una sola.
    pub conexiones: Vec<Conexion>,
    /// El bloque de escrituras.
    pub escrituras: Escrituras,
    /// Si hay sesión guardada.
    pub sesion_guardada: bool,
    /// Dónde está guardada (ubicación, no valor).
    pub credencial: UbicacionCredencial,
}

impl Default for Documento {
    fn default() -> Self {
        Self::cargando()
    }
}

impl Documento {
    /// Lo que se pinta antes de la primera respuesta del motor.
    #[must_use]
    pub fn cargando() -> Self {
        Self {
            titulo: "Entrar en el Campus".to_owned(),
            pantalla: EstadoPantalla::Listo,
            explicacion: String::new(),
            principal: None,
            secundarias: Vec::new(),
            avisos: vec!["Leyendo el estado de este equipo…".to_owned()],
            campus: EstadoCampus::Desconectado,
            conexiones: vec![
                Conexion::del_campus(EstadoCampus::Desconectado),
                Conexion::del_correo(EstadoCorreo::NoConfigurado),
            ],
            escrituras: Escrituras::apagadas(),
            sesion_guardada: false,
            credencial: UbicacionCredencial::Ninguna,
        }
    }

    /// El documento del modo cerrado: el de por defecto del binario.
    ///
    /// No es «cargando» ni un estado del motor: es lo que hay cuando **no hay motor de acceso**.
    /// Por eso no trae ninguna acción —ni entrar, ni reconectar, ni descargar nada—, porque
    /// ninguna de ellas se podría cumplir desde aquí, y lo dice con todas las letras. Las dos
    /// conexiones siguen estando, en su orden, porque son dos hechos y no una oferta: no hay sesión
    /// del Campus y el correo es opcional.
    #[must_use]
    pub fn cerrado() -> Self {
        Self {
            titulo: "Campus USC".to_owned(),
            pantalla: EstadoPantalla::Listo,
            explicacion: "Lo único que se puede hacer desde aquí es leer cómo va la credencial y \
                          dónde vive. Entrar, reconectar y descargar el navegador de acceso \
                          necesitan el motor de acceso, y este binario no lo trae: por eso no hay \
                          ni un botón para pedirlos."
                .to_owned(),
            principal: None,
            secundarias: Vec::new(),
            avisos: vec![
                "Modo cerrado: es el modo por defecto del piloto, el mismo que el del servidor MCP \
                 cuando no se enciende CAMPUS_USC_RS_FIXTURES."
                    .to_owned(),
            ],
            campus: EstadoCampus::Desconectado,
            conexiones: vec![
                Conexion::cerrada_del_campus(),
                Conexion::del_correo(EstadoCorreo::NoConfigurado),
            ],
            escrituras: Escrituras::apagadas(),
            sesion_guardada: false,
            credencial: UbicacionCredencial::Ninguna,
        }
    }

    /// La fila del Campus.
    #[must_use]
    pub fn campus_fila(&self) -> &Conexion {
        &self.conexiones[0]
    }

    /// La fila del correo.
    #[must_use]
    pub fn correo_fila(&self) -> &Conexion {
        &self.conexiones[1]
    }

    /// La acción que responde a Intro cuando no hay foco explícito.
    #[must_use]
    pub fn accion_principal(&self) -> Option<&Accion> {
        self.principal.as_ref()
    }

    /// Lee el documento del contrato. Un campo que falta cae a su valor seguro; uno que sobra se
    /// ignora. Un secreto que llegue por error no tiene dónde quedarse.
    #[must_use]
    pub fn desde_json(valor: &Value) -> Self {
        let campus = texto(valor, "campus_state")
            .as_deref()
            .and_then(EstadoCampus::desde_clave)
            .unwrap_or_default();
        let pantalla = texto(valor, "state")
            .as_deref()
            .and_then(EstadoPantalla::desde_clave)
            .unwrap_or_default();
        let sesion = valor.get("session");
        let sesion_guardada = sesion
            .and_then(|sesion| sesion.get("present"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let credencial = sesion
            .and_then(|sesion| sesion.get("credential"))
            .and_then(Value::as_str)
            .map_or(
                UbicacionCredencial::Ninguna,
                UbicacionCredencial::desde_clave,
            );
        let escrituras = valor
            .get("writes")
            .and_then(|escrituras| escrituras.get("enabled"))
            .and_then(Value::as_bool)
            .map_or_else(Escrituras::apagadas, |activas| {
                if activas {
                    Escrituras::activadas()
                } else {
                    Escrituras::apagadas()
                }
            });
        Self {
            titulo: texto(valor, "title").unwrap_or_else(|| Documento::cargando().titulo),
            pantalla,
            explicacion: texto(valor, "explanation").unwrap_or_default(),
            principal: accion_de(valor.get("primary")),
            secundarias: valor
                .get("secondary")
                .and_then(Value::as_array)
                .map(|lista| {
                    lista
                        .iter()
                        .filter_map(|accion| accion_de(Some(accion)))
                        .collect()
                })
                .unwrap_or_default(),
            avisos: avisos_de(valor),
            campus,
            conexiones: conexiones_de(valor, campus),
            escrituras,
            sesion_guardada,
            credencial,
        }
    }
}

fn accion_de(valor: Option<&Value>) -> Option<Accion> {
    let valor = valor?;
    let clave = valor.get("action")?.as_str()?;
    let texto = valor.get("text")?.as_str()?;
    Some(Accion::nueva(clave, texto))
}

fn avisos_de(valor: &Value) -> Vec<String> {
    let mut avisos: Vec<String> = Vec::new();
    if let Some(lista) = valor.get("notices").and_then(Value::as_array) {
        for aviso in lista.iter().filter_map(Value::as_str) {
            let aviso = aviso.trim();
            if !aviso.is_empty() && !avisos.iter().any(|previo| previo == aviso) {
                avisos.push(aviso.to_owned());
            }
        }
    }
    avisos
}

/// Las dos filas. Si el documento no las trae, se construyen del estado del Campus y del correo,
/// que es lo que hace el motor cuando las omite; nunca se devuelve una sola fila.
fn conexiones_de(valor: &Value, campus: EstadoCampus) -> Vec<Conexion> {
    let mut filas = Vec::new();
    let documentadas = valor.get("connections").and_then(Value::as_array);
    for id in [IdConexion::Campus, IdConexion::Correo] {
        let fila = documentadas
            .and_then(|lista| {
                lista
                    .iter()
                    .find(|fila| fila.get("id").and_then(Value::as_str) == Some(id.clave()))
            })
            .and_then(|fila| fila_documentada(fila, id));
        filas.push(fila.unwrap_or_else(|| {
            if id == IdConexion::Campus {
                Conexion::del_campus(campus)
            } else {
                Conexion::del_correo(EstadoCorreo::NoConfigurado)
            }
        }));
    }
    filas
}

fn fila_documentada(fila: &Value, id: IdConexion) -> Option<Conexion> {
    let estado = fila.get("state")?.as_str()?;
    let tono = match id {
        IdConexion::Campus => tono_campus(EstadoCampus::desde_clave(estado)?),
        IdConexion::Correo => tono_correo(EstadoCorreo::desde_clave(estado)?),
    };
    let (valor, detalle) = match id {
        IdConexion::Campus => EstadoCampus::desde_clave(estado)?.texto(),
        IdConexion::Correo => EstadoCorreo::desde_clave(estado)?.texto(),
    };
    Some(Conexion {
        id,
        tono,
        valor: texto(fila, "value").unwrap_or_else(|| valor.to_owned()),
        detalle: texto(fila, "detail").unwrap_or_else(|| detalle.to_owned()),
    })
}

fn texto(valor: &Value, clave: &str) -> Option<String> {
    valor.get(clave).and_then(Value::as_str).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn documento_completo() -> Value {
        json!({
            "title": "Entrar en el Campus",
            "state": "ready",
            "explanation": "La contraseña se escribe en la web oficial.",
            "primary": {"action": "log_in", "text": "Entrar en el Campus"},
            "secondary": [{"action": "log_out", "text": "Cerrar la sesión de este equipo"}],
            "notices": ["La primera vez siempre abre la ventana oficial.", "La primera vez siempre abre la ventana oficial."],
            "methods": ["browser_window"],
            "session": {"present": false, "credential": "keyring", "generation": {}},
            "writes": {"enabled": false, "title": "da igual", "detail": "da igual"},
            "campus_state": "disconnected",
            "connections": [
                {"id": "campus", "title": "Campus Virtual", "state": "disconnected", "value": "Sin conexión", "detail": "Todavía no hay ninguna sesión guardada en este equipo.", "external": false},
                {"id": "email", "title": "Correo de la USC", "state": "unavailable", "value": "No configurado (opcional)", "detail": "El correo se conecta desde tu asistente.", "external": true}
            ]
        })
    }

    #[test]
    fn un_documento_completo_se_lee_entero() {
        let documento = Documento::desde_json(&documento_completo());
        assert_eq!(documento.titulo, "Entrar en el Campus");
        assert_eq!(documento.pantalla, EstadoPantalla::Listo);
        assert_eq!(documento.campus, EstadoCampus::Desconectado);
        assert_eq!(
            documento
                .principal
                .as_ref()
                .map(|accion| accion.clave.as_str()),
            Some("log_in")
        );
        assert_eq!(documento.secundarias.len(), 1);
        assert_eq!(documento.credencial, UbicacionCredencial::Llavero);
        assert!(!documento.escrituras.activas);
        assert_eq!(documento.conexiones.len(), 2);
    }

    #[test]
    fn las_dos_conexiones_son_independientes_y_siempre_dos() {
        let mut valor = documento_completo();
        valor["campus_state"] = json!("connected");
        valor["connections"] = json!([]);
        let documento = Documento::desde_json(&valor);
        assert_eq!(documento.campus_fila().valor, "Conectado");
        assert_eq!(documento.correo_fila().valor, "No configurado (opcional)");
        assert_eq!(documento.correo_fila().tono, Tono::Neutro);
        assert!(documento.correo_fila().id.externa());
    }

    #[test]
    fn un_correo_roto_no_cambia_el_estado_del_campus() {
        let mut valor = documento_completo();
        valor["campus_state"] = json!("connected");
        valor["connections"][0]["state"] = json!("connected");
        valor["connections"][1]["state"] = json!("error");
        let documento = Documento::desde_json(&valor);
        assert_eq!(documento.campus_fila().tono, Tono::Bien);
        assert_eq!(documento.correo_fila().tono, Tono::Fallo);
        assert_eq!(documento.campus, EstadoCampus::Conectado);
    }

    #[test]
    fn un_aviso_repetido_se_dice_una_vez() {
        let documento = Documento::desde_json(&documento_completo());
        assert_eq!(documento.avisos.len(), 1);
    }

    #[test]
    fn un_campo_que_sobra_se_ignora_y_uno_que_falta_cae_al_valor_seguro() {
        let valor = json!({
            "title": "Entrar en el Campus",
            "inventado_por_una_version_futura": [1, 2, 3],
            "state": "estado_que_no_existe"
        });
        let documento = Documento::desde_json(&valor);
        assert_eq!(documento.pantalla, EstadoPantalla::Listo);
        assert_eq!(documento.campus, EstadoCampus::Desconectado);
        assert_eq!(documento.conexiones.len(), 2);
        assert!(!documento.escrituras.activas);
    }

    #[test]
    fn un_secreto_que_llegue_por_error_no_se_propaga() {
        let mut valor = documento_completo();
        valor["session"]["cookie"] = json!("MoodleSession=secreto123");
        valor["session"]["password"] = json!("no-deberia-estar-aqui");
        valor["token"] = json!("wstoken=secreto123");
        let documento = Documento::desde_json(&valor);
        let resumen = format!("{:?}", documento.conexiones)
            + &documento.titulo
            + &documento.explicacion
            + &documento.avisos.join(" ");
        assert!(!resumen.contains("secreto123"), "{resumen}");
        assert!(!resumen.contains("no-deberia-estar-aqui"));
    }

    #[test]
    fn un_documento_vacio_no_rompe_la_ventana() {
        let documento = Documento::desde_json(&json!({}));
        assert_eq!(documento.titulo, "Entrar en el Campus");
        assert_eq!(documento.conexiones.len(), 2);
        assert!(documento.principal.is_none());
    }

    #[test]
    fn las_claves_del_contrato_van_y_vuelven() {
        for estado in [
            EstadoCampus::Desconectado,
            EstadoCampus::Conectando,
            EstadoCampus::Conectado,
            EstadoCampus::Caducada,
            EstadoCampus::Reconectando,
            EstadoCampus::Error,
        ] {
            assert_eq!(EstadoCampus::desde_clave(estado.clave()), Some(estado));
        }
        for estado in [
            EstadoCorreo::NoConfigurado,
            EstadoCorreo::Conectado,
            EstadoCorreo::Caducada,
            EstadoCorreo::Error,
        ] {
            assert_eq!(EstadoCorreo::desde_clave(estado.clave()), Some(estado));
        }
        assert!(EstadoCampus::desde_clave("inventado").is_none());
        assert!(EstadoCorreo::desde_clave("inventado").is_none());
    }

    #[test]
    fn el_documento_cerrado_no_ofrece_ninguna_accion_y_lo_dice() {
        let documento = Documento::cerrado();
        assert!(
            documento.principal.is_none(),
            "sin motor no se ofrece entrar"
        );
        assert_eq!(documento.secundarias.len(), 0);
        assert!(!documento.escrituras.activas);
        assert!(!documento.sesion_guardada);
        assert_eq!(documento.credencial, UbicacionCredencial::Ninguna);
        assert_eq!(documento.campus, EstadoCampus::Desconectado);
        assert_eq!(documento.conexiones.len(), 2);
        assert_eq!(documento.campus_fila().valor, "Sin conexión");
        assert_eq!(documento.correo_fila().valor, "No configurado (opcional)");
        assert_eq!(documento.campus_fila().tono, Tono::Neutro);
        let avisos = documento.avisos.join(" ");
        assert!(avisos.contains("Modo cerrado"), "{avisos}");
        assert!(
            documento
                .campus_fila()
                .detalle
                .contains("no trae motor de acceso"),
            "{}",
            documento.campus_fila().detalle
        );
    }

    #[test]
    fn el_documento_cerrado_no_lleva_secretos_ni_rutas() {
        let texto = format!("{:?}", Documento::cerrado());
        for prohibido in ["MoodleSession", "wstoken", "cookie", "/Users/", "C:\\Users"] {
            assert!(
                !texto.contains(prohibido),
                "el documento cerrado lleva {prohibido}"
            );
        }
    }

    #[test]
    fn el_nombre_accesible_de_una_fila_lleva_titulo_y_valor() {
        let fila = Conexion::del_campus(EstadoCampus::Caducada);
        assert_eq!(fila.nombre_accesible(), "Campus Virtual: Sesión caducada");
    }
}
