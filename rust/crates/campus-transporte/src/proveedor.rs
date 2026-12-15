//! La aplicación propia: qué cliente pide el permiso, con qué alcance y con qué autoridad.
//!
//! Este módulo es la especificación de `#39` (`core/src/campus_usc_core/correo/ajustes.py`, en la
//! rama `desktop/outlook-usc`) pasada a tipos. La regla que la hace falta es una: **el permiso se
//! pide con la aplicación que registra el alumno, no con la de otro programa.** Un cliente público
//! ajeno —el de Thunderbird, el de Office, el de una CLI de Microsoft— tiene consentimiento en
//! algunos tenants y no en otros, y el consentimiento se pidió para ese programa, no para este.
//! Reutilizarlo no es un atajo: es usar un permiso que nadie dio para este código.
//!
//! Las reglas, con su motivo:
//!
//! - **Sin [`VARIABLE_CLIENT_ID`], o vacía, no hay proveedor.** No se trae un identificador por
//!   defecto, ni siquiera el de otro programa que «suele funcionar».
//! - **El identificador tiene que ser un GUID.** Es lo que Entra emite; cualquier otra cosa es un
//!   error de copia y se dice antes de intentar el flujo.
//! - **Se rechazan los cinco clientes públicos de otros programas** que documenta `#39`
//!   ([`CLIENTES_DE_OTROS`]): Thunderbird, Office, Azure CLI, Azure PowerShell y `OneDrive
//!   SyncEngine`. La lista es dato, no código: sale de `CLIENTES_DE_OTROS` en `ajustes.py` de `#39`
//!   y aquí se cita para que nadie tenga que fiarse de la memoria de quien la copió.
//! - **Con secreto de cliente no se sigue.** Esta aplicación es pública y usa PKCE; un
//!   `client_secret` en el entorno dice que alguien ha registrado un cliente confidencial, y eso no
//!   es lo que este crate sabe manejar. Se rechaza en vez de ignorarlo.
//! - **La vía es `imap` o `graph`, y es obligatoria.** Los alcances no son intercambiables: son
//!   otras cadenas y otro protocolo. Cualquier otro valor se rechaza con el valor dentro, y su
//!   ausencia no se rellena con `imap`: elegir la vía es elegir el permiso, y eso no se decide por
//!   omisión.
//! - **La autoridad no puede ser genérica.** `organizations`, `common` y `consumers` valen para
//!   cualquier tenant, y este permiso lo consiente el de la universidad: hay que nombrarlo. El GUID
//!   del tenant o su dominio sí valen.
//!
//! Este módulo **no registra aplicaciones, no pide tokens y no habla con Entra**. Lee una variable de
//! entorno y dice si con eso se puede empezar; nada más.

use std::fmt;

/// La variable con el identificador de la aplicación propia.
///
/// El nombre es el del oráculo (`#39`) a propósito: es el que un usuario ya tiene escrito en su
/// entorno, y cambiarlo obligaría a dos nombres para el mismo dato.
pub const VARIABLE_CLIENT_ID: &str = "MCP_USC_CORREO_CLIENT_ID";

/// La variable con el tenant de la universidad, que es la autoridad a la que se pide el token.
///
/// Se llama `TENANT` en `#39` porque lo que se guarda es el tenant; la autoridad completa
/// (`https://login.microsoftonline.com/<tenant>`) se compone con él y no se guarda.
pub const VARIABLE_AUTORIDAD: &str = "MCP_USC_CORREO_TENANT";

/// La variable con la vía de permiso delegado.
pub const VARIABLE_VIA: &str = "MCP_USC_CORREO_VIA";

/// La variable que no debe existir: un cliente público no tiene secreto.
pub const VARIABLE_SECRETO: &str = "MCP_USC_CORREO_CLIENT_SECRET";

/// `IMAP.AccessAsUser.All`, el alcance de lectura por IMAP.
pub const IMAP_LECTURA: &str = "https://outlook.office365.com/IMAP.AccessAsUser.All";

/// `SMTP.Send`, el alcance de envío por IMAP/SMTP.
pub const IMAP_ENVIO: &str = "https://outlook.office365.com/SMTP.Send";

/// `Mail.Read`, el alcance de lectura por Graph.
pub const GRAPH_LECTURA: &str = "https://graph.microsoft.com/Mail.Read";

/// `Mail.Send`, el alcance de envío por Graph.
pub const GRAPH_ENVIO: &str = "https://graph.microsoft.com/Mail.Send";

/// Los clientes públicos que pertenecen a otro programa, tal como los documenta `#39`.
///
/// Son GUID válidos: lo que los descalifica no es su forma, es de quién son. Si aparece uno aquí, el
/// consentimiento que tenga vale para ese programa y no para este.
pub const CLIENTES_DE_OTROS: [&str; 5] = [
    // Thunderbird.
    "9e5f94bc-e8a4-4e73-b8be-63364c29d753",
    // Microsoft Office.
    "d3590ed6-52b3-4102-aeff-aad2292ab01c",
    // Azure CLI.
    "04b07795-8ddb-461a-bbee-02f9e1bf7b46",
    // Azure PowerShell.
    "1b730954-1685-4b74-9bfd-dac224a7b894",
    // OneDrive SyncEngine.
    "ab9b8c07-8f02-4f72-87fa-80105867a763",
];

/// Las autoridades que valen para cualquier tenant y por eso no se aceptan.
const AUTORIDADES_GENERICAS: [&str; 3] = ["organizations", "common", "consumers"];

/// La longitud máxima de un dominio, en bytes: la de un nombre de DNS.
const DOMINIO_MAXIMO: usize = 253;

/// Por dónde se pide el permiso delegado. No son intercambiables: cambian el protocolo y el alcance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Via {
    /// IMAP y SMTP sobre `outlook.office365.com`.
    Imap,
    /// Microsoft Graph.
    Graph,
}

impl Via {
    /// Todas, en el orden del contrato.
    pub const TODAS: [Self; 2] = [Self::Imap, Self::Graph];

    /// El nombre con el que viaja en la configuración.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Imap => "imap",
            Self::Graph => "graph",
        }
    }

    /// La vía con ese nombre, sin distinguir mayúsculas ni espacios de alrededor; `None` si no es
    /// ninguna de las dos.
    #[must_use]
    pub fn desde_texto(texto: &str) -> Option<Self> {
        Self::TODAS
            .into_iter()
            .find(|via| via.como_texto().eq_ignore_ascii_case(texto.trim()))
    }
}

impl fmt::Display for Via {
    fn fmt(&self, formateador: &mut fmt::Formatter<'_>) -> fmt::Result {
        formateador.write_str(self.como_texto())
    }
}

/// Para qué se pide el permiso. Cada uno se consiente aparte, y no hay uno de escritura del buzón.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Alcance {
    /// Leer el buzón.
    Lectura,
    /// Leer y enviar: no hay envío sin lectura en este contrato.
    Envio,
}

impl Alcance {
    /// Todas, en el orden del contrato.
    pub const TODOS: [Self; 2] = [Self::Lectura, Self::Envio];

    /// El nombre con el que viaja en la configuración.
    #[must_use]
    pub fn como_texto(self) -> &'static str {
        match self {
            Self::Lectura => "lectura",
            Self::Envio => "envio",
        }
    }
}

/// Los alcances mínimos de una vía para un alcance, en el orden en que se piden.
///
/// Es la función de `#39` (`ambitos`) escrita aparte para que la use también [`crate::token`], que
/// tiene que comparar lo concedido con lo mínimo sin construirse un proveedor.
#[must_use]
pub fn alcances(via: Via, alcance: Alcance) -> Vec<&'static str> {
    match (via, alcance) {
        (Via::Imap, Alcance::Lectura) => vec![IMAP_LECTURA],
        (Via::Imap, Alcance::Envio) => vec![IMAP_LECTURA, IMAP_ENVIO],
        (Via::Graph, Alcance::Lectura) => vec![GRAPH_LECTURA],
        (Via::Graph, Alcance::Envio) => vec![GRAPH_LECTURA, GRAPH_ENVIO],
    }
}

/// La aplicación con la que se pide el permiso: identificador, autoridad y vía.
///
/// No lleva el token ni sabe pedirlo. Lo único que sabe es qué se le va a pedir al tenant y con qué
/// alcance, que es justo lo que hay que poder revisar antes de pedirlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proveedor {
    client_id: String,
    autoridad: String,
    via: Via,
}

impl Proveedor {
    /// El proveedor que dicen las variables de entorno.
    ///
    /// # Errors
    ///
    /// Lo mismo que [`Proveedor::con`], más [`ErrorProveedor::ViaDesconocida`] si
    /// [`VARIABLE_VIA`] trae algo que no es `imap` ni `graph`, [`ErrorProveedor::Falta`] con
    /// [`VARIABLE_VIA`] si no trae nada —no hay vía por defecto— y
    /// [`ErrorProveedor::SecretoDeCliente`] si [`VARIABLE_SECRETO`] tiene valor.
    pub fn desde_entorno() -> Result<Self, ErrorProveedor> {
        Self::desde_lector(|nombre| std::env::var(nombre).ok())
    }

    /// El proveedor que dice ese lector de variables.
    ///
    /// Existe para poder probar la lectura del entorno sin tocar el entorno del proceso, que en
    /// Rust 2024 es `unsafe` y en una batería de pruebas es una carrera entre hilos. El binario usa
    /// [`Proveedor::desde_entorno`]; las pruebas, esto.
    ///
    /// # Errors
    ///
    /// Las mismas que [`Proveedor::desde_entorno`].
    pub fn desde_lector(leer: impl Fn(&str) -> Option<String>) -> Result<Self, ErrorProveedor> {
        let client_id = leer(VARIABLE_CLIENT_ID).unwrap_or_default();
        // La falta de identificador se dice antes que nada: sin él no hay nada más que revisar.
        let client_id = validar_client_id(&client_id)?;
        if leer(VARIABLE_SECRETO).is_some_and(|valor| !valor.trim().is_empty()) {
            return Err(ErrorProveedor::SecretoDeCliente);
        }
        // La vía no tiene valor por defecto. Elegir IMAP por omisión sería tomar aquí una decisión
        // de alcance —con qué permiso se pide el token— que nadie ha tomado, y el documento la da
        // por obligatoria: si falta, falta.
        let via = match leer(VARIABLE_VIA).map(|valor| valor.trim().to_owned()) {
            Some(valor) if !valor.is_empty() => {
                Via::desde_texto(&valor).ok_or(ErrorProveedor::ViaDesconocida { valor })?
            }
            _ => {
                return Err(ErrorProveedor::Falta {
                    variable: VARIABLE_VIA,
                });
            }
        };
        let autoridad = validar_autoridad(leer(VARIABLE_AUTORIDAD).as_deref())?;
        Ok(Self {
            client_id,
            autoridad,
            via,
        })
    }

    /// Un proveedor con esos datos, validados como si vinieran del entorno.
    ///
    /// La validación está aquí y no solo en [`Proveedor::desde_entorno`] porque quien construya uno
    /// a mano no puede saltarse la regla de «ningún cliente de otro programa».
    ///
    /// # Errors
    ///
    /// [`ErrorProveedor::Falta`] si el identificador está vacío o no se da la autoridad,
    /// [`ErrorProveedor::NoEsIdentificador`] si no es un GUID,
    /// [`ErrorProveedor::ClienteDeOtroPrograma`] si es uno de [`CLIENTES_DE_OTROS`],
    /// [`ErrorProveedor::AutoridadGenerica`] o [`ErrorProveedor::AutoridadInvalida`] según la
    /// autoridad.
    pub fn con(client_id: &str, autoridad: Option<&str>, via: Via) -> Result<Self, ErrorProveedor> {
        Ok(Self {
            client_id: validar_client_id(client_id)?,
            autoridad: validar_autoridad(autoridad)?,
            via,
        })
    }

    /// El identificador de la aplicación propia.
    #[must_use]
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// La autoridad: el tenant de la universidad, o una de las genéricas (que se rechazan al
    /// construir, así que aquí solo puede haber una concreta).
    #[must_use]
    pub fn autoridad(&self) -> &str {
        &self.autoridad
    }

    /// La vía por la que se pide.
    #[must_use]
    pub fn via(&self) -> Via {
        self.via
    }

    /// Los alcances mínimos para ese alcance, en orden: lectura y, si es envío, lectura y envío.
    ///
    /// Nunca incluye escritura del buzón ni buzones compartidos: `#39` no los pide porque no hay
    /// motor que los use, y un permiso que no se usa no se pide.
    #[must_use]
    pub fn alcances(&self, alcance: Alcance) -> Vec<&'static str> {
        alcances(self.via, alcance)
    }
}

/// Por qué no hay proveedor.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorProveedor {
    /// Falta una variable sin la que no se puede empezar.
    #[error(
        "falta {variable}: el correo solo usa la aplicación que hayas registrado tú, y este crate \
         no trae ninguna"
    )]
    Falta {
        /// El nombre de la variable que falta.
        variable: &'static str,
    },
    /// El identificador no tiene la forma de un identificador de aplicación.
    #[error(
        "ese identificador no es un GUID: tiene que ser el identificador de la aplicación que hayas \
         registrado tú en Microsoft Entra"
    )]
    NoEsIdentificador,
    /// El identificador es de otro programa y su consentimiento no cubre este.
    #[error(
        "ese identificador de cliente es de otro programa (por ejemplo, el de Thunderbird): su \
         consentimiento vale para ese programa, no para este. Registra tu propia aplicación y pon \
         su identificador."
    )]
    ClienteDeOtroPrograma,
    /// Hay un secreto de cliente donde no debe haberlo.
    #[error(
        "esta aplicación es pública y usa PKCE: con {VARIABLE_SECRETO} no se sigue. Borra esa \
         variable del entorno."
    )]
    SecretoDeCliente,
    /// La vía no es ninguna de las dos.
    #[error("vía desconocida: {valor}. Usa imap o graph.")]
    ViaDesconocida {
        /// El valor que se leyó.
        valor: String,
    },
    /// La autoridad vale para cualquier tenant, y este permiso lo da uno concreto.
    #[error(
        "la autoridad no puede ser genérica ({VARIABLE_AUTORIDAD} = organizations, common o \
         consumers): el permiso lo consiente el tenant de tu universidad, y hay que nombrarlo"
    )]
    AutoridadGenerica,
    /// La autoridad no es ni un tenant ni un dominio.
    #[error(
        "la autoridad no vale: tiene que ser el identificador del tenant de tu universidad o su \
         dominio (por ejemplo, usc.es)"
    )]
    AutoridadInvalida,
}

impl ErrorProveedor {
    /// Un texto corto y estable por variante, para que una interfaz lo traduzca ella misma.
    ///
    /// El detalle (qué variable, qué valor) va en [`std::fmt::Display`], nunca un secreto.
    #[must_use]
    pub fn como_texto(&self) -> &'static str {
        match self {
            Self::Falta { .. } => "falta una variable",
            Self::NoEsIdentificador => "el identificador no es un GUID",
            Self::ClienteDeOtroPrograma => "el identificador es de otro programa",
            Self::SecretoDeCliente => "hay un secreto de cliente",
            Self::ViaDesconocida { .. } => "vía desconocida",
            Self::AutoridadGenerica => "la autoridad es genérica",
            Self::AutoridadInvalida => "la autoridad no vale",
        }
    }
}

/// Un identificador de aplicación propio: un GUID que no sea de otro programa.
fn validar_client_id(valor: &str) -> Result<String, ErrorProveedor> {
    let limpio = valor.trim();
    if limpio.is_empty() {
        return Err(ErrorProveedor::Falta {
            variable: VARIABLE_CLIENT_ID,
        });
    }
    if !es_guid(limpio) {
        return Err(ErrorProveedor::NoEsIdentificador);
    }
    if CLIENTES_DE_OTROS
        .iter()
        .any(|ajeno| ajeno.eq_ignore_ascii_case(limpio))
    {
        return Err(ErrorProveedor::ClienteDeOtroPrograma);
    }
    Ok(limpio.to_owned())
}

/// El tenant, o el dominio del tenant, con la regla del oráculo.
fn validar_autoridad(bruto: Option<&str>) -> Result<String, ErrorProveedor> {
    let Some(bruto) = bruto else {
        return Err(ErrorProveedor::Falta {
            variable: VARIABLE_AUTORIDAD,
        });
    };
    let limpio = bruto.trim();
    if limpio.is_empty() {
        return Err(ErrorProveedor::Falta {
            variable: VARIABLE_AUTORIDAD,
        });
    }
    // La barra final se perdona, como en el oráculo: es la que se cuela al escribir una URL.
    let limpio = limpio.trim_end_matches('/');
    if AUTORIDADES_GENERICAS
        .iter()
        .any(|generica| generica.eq_ignore_ascii_case(limpio))
    {
        return Err(ErrorProveedor::AutoridadGenerica);
    }
    if es_guid(limpio) || es_dominio(limpio) {
        return Ok(limpio.to_owned());
    }
    Err(ErrorProveedor::AutoridadInvalida)
}

/// Si el texto tiene la forma de un GUID: 36 bytes, guiones en su sitio y hexadecimal en el resto.
fn es_guid(texto: &str) -> bool {
    let bytes = texto.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(indice, byte)| {
        if matches!(indice, 8 | 13 | 18 | 23) {
            *byte == b'-'
        } else {
            byte.is_ascii_hexdigit()
        }
    })
}

/// Si el texto tiene la forma de un dominio: alfanumérico en los extremos, letras, dígitos, guiones
/// y puntos dentro, y al menos un punto.
fn es_dominio(texto: &str) -> bool {
    let Some(&primero) = texto.as_bytes().first() else {
        return false;
    };
    let Some(&ultimo) = texto.as_bytes().last() else {
        return false;
    };
    if texto.len() > DOMINIO_MAXIMO || !texto.contains('.') {
        return false;
    }
    primero.is_ascii_alphanumeric()
        && ultimo.is_ascii_alphanumeric()
        && texto
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Un GUID con la forma correcta que no está en la lista de otros programas.
    const PROPIO: &str = "0b7c1f5a-2d34-4c8e-9a10-5f6b7c8d9e01";

    #[test]
    fn sin_identificador_no_hay_proveedor_y_se_dice() {
        let error = Proveedor::desde_lector(|_| None);
        assert_eq!(
            error,
            Err(ErrorProveedor::Falta {
                variable: VARIABLE_CLIENT_ID
            })
        );
        // Vacío es lo mismo que ausente, y con espacios también.
        for vacio in ["", "   "] {
            assert_eq!(
                Proveedor::con(vacio, Some("usc.test"), Via::Imap),
                Err(ErrorProveedor::Falta {
                    variable: VARIABLE_CLIENT_ID
                })
            );
        }
        if let Err(fallo) = Proveedor::con("", None, Via::Imap) {
            assert!(fallo.to_string().contains(VARIABLE_CLIENT_ID));
            assert_eq!(fallo.como_texto(), "falta una variable");
        }
    }

    #[test]
    fn un_identificador_que_no_es_un_guid_se_rechaza() {
        for raro in [
            "no-soy-un-guid",
            "0b7c1f5a2d344c8e9a105f6b7c8d9e01",
            "0b7c1f5a-2d34",
        ] {
            assert_eq!(
                Proveedor::con(raro, Some("usc.test"), Via::Imap),
                Err(ErrorProveedor::NoEsIdentificador)
            );
        }
    }

    #[test]
    fn los_cinco_clientes_de_otros_programas_se_rechazan() {
        for ajeno in CLIENTES_DE_OTROS {
            assert_eq!(
                Proveedor::con(ajeno, Some("usc.test"), Via::Imap),
                Err(ErrorProveedor::ClienteDeOtroPrograma),
                "{ajeno} es de otro programa"
            );
            // Y en mayúsculas, que es como se pega a veces.
            assert_eq!(
                Proveedor::con(&ajeno.to_uppercase(), Some("usc.test"), Via::Imap),
                Err(ErrorProveedor::ClienteDeOtroPrograma)
            );
        }
        // La lista tiene los cinco que documenta #39: si alguien la recorta, esto lo dice.
        assert_eq!(CLIENTES_DE_OTROS.len(), 5);
        assert!(
            CLIENTES_DE_OTROS.contains(&"9e5f94bc-e8a4-4e73-b8be-63364c29d753"),
            "falta el de Thunderbird"
        );
    }

    #[test]
    fn con_secreto_de_cliente_no_se_sigue() {
        let entero = |nombre: &str| match nombre {
            VARIABLE_CLIENT_ID => Some(PROPIO.to_owned()),
            VARIABLE_AUTORIDAD => Some("usc.test".to_owned()),
            VARIABLE_VIA => Some("imap".to_owned()),
            VARIABLE_SECRETO => Some("este-no-es-un-secreto-real".to_owned()),
            _ => None,
        };
        assert_eq!(
            Proveedor::desde_lector(entero),
            Err(ErrorProveedor::SecretoDeCliente)
        );
        // Un secreto vacío es un secreto que no está.
        let vacio = |nombre: &str| match nombre {
            VARIABLE_CLIENT_ID => Some(PROPIO.to_owned()),
            VARIABLE_AUTORIDAD => Some("usc.test".to_owned()),
            VARIABLE_VIA => Some("imap".to_owned()),
            VARIABLE_SECRETO => Some("  ".to_owned()),
            _ => None,
        };
        assert!(Proveedor::desde_lector(vacio).is_ok());
    }

    #[test]
    fn una_via_desconocida_se_rechaza_con_su_valor() {
        let lector = |nombre: &str| match nombre {
            VARIABLE_CLIENT_ID => Some(PROPIO.to_owned()),
            VARIABLE_AUTORIDAD => Some("usc.test".to_owned()),
            VARIABLE_VIA => Some("pop3".to_owned()),
            _ => None,
        };
        assert_eq!(
            Proveedor::desde_lector(lector),
            Err(ErrorProveedor::ViaDesconocida {
                valor: "pop3".to_owned()
            })
        );
        // Y se acepta escrita como sea, que es lo que hace un humano.
        for (texto, esperada) in [("IMAP", Via::Imap), (" graph ", Via::Graph)] {
            assert_eq!(Via::desde_texto(texto), Some(esperada));
        }
        assert_eq!(Via::desde_texto("smtp"), None);
    }

    #[test]
    fn la_via_es_obligatoria_y_su_ausencia_se_dice() {
        // Una decisión de alcance no se toma por omisión: sin `MCP_USC_CORREO_VIA` no hay proveedor,
        // aunque todo lo demás esté. Antes se asumía imap, que es elegir el permiso por el usuario.
        for sin_via in [None, Some(""), Some("   ")] {
            let lector = move |nombre: &str| match nombre {
                VARIABLE_CLIENT_ID => Some(PROPIO.to_owned()),
                VARIABLE_AUTORIDAD => Some("usc.test".to_owned()),
                VARIABLE_VIA => sin_via.map(str::to_owned),
                _ => None,
            };
            let error = Proveedor::desde_lector(lector);
            assert_eq!(
                error,
                Err(ErrorProveedor::Falta {
                    variable: VARIABLE_VIA
                }),
                "sin vía ({sin_via:?}) no hay proveedor"
            );
            if let Err(fallo) = error {
                assert!(fallo.to_string().contains(VARIABLE_VIA), "{fallo}");
                assert_eq!(fallo.como_texto(), "falta una variable");
            }
        }
        // Con la vía puesta, el mismo entorno da proveedor.
        let con_via = |nombre: &str| match nombre {
            VARIABLE_CLIENT_ID => Some(PROPIO.to_owned()),
            VARIABLE_AUTORIDAD => Some("usc.test".to_owned()),
            VARIABLE_VIA => Some("graph".to_owned()),
            _ => None,
        };
        assert_eq!(
            Proveedor::desde_lector(con_via)
                .as_ref()
                .map(Proveedor::via),
            Ok(Via::Graph)
        );
    }

    #[test]
    fn una_autoridad_generica_se_rechaza_porque_el_permiso_es_de_un_tenant() {
        for generica in AUTORIDADES_GENERICAS {
            assert_eq!(
                Proveedor::con(PROPIO, Some(generica), Via::Imap),
                Err(ErrorProveedor::AutoridadGenerica),
                "{generica} vale para cualquier tenant"
            );
            assert_eq!(
                Proveedor::con(PROPIO, Some(&generica.to_uppercase()), Via::Graph),
                Err(ErrorProveedor::AutoridadGenerica)
            );
        }
        // Sin autoridad no hay a quién pedírselo.
        assert_eq!(
            Proveedor::con(PROPIO, None, Via::Imap),
            Err(ErrorProveedor::Falta {
                variable: VARIABLE_AUTORIDAD
            })
        );
    }

    #[test]
    fn una_autoridad_que_no_es_un_tenant_ni_un_dominio_se_rechaza() {
        for rara in [
            "usc",
            "https://login.microsoftonline.com/usc.es",
            "usc .es",
            "-usc.es",
        ] {
            assert_eq!(
                Proveedor::con(PROPIO, Some(rara), Via::Imap),
                Err(ErrorProveedor::AutoridadInvalida),
                "«{rara}» no es un tenant ni un dominio"
            );
        }
        // El GUID del tenant sí vale, y el dominio también, con su barra final perdonada.
        assert!(
            Proveedor::con(
                PROPIO,
                Some("0b7c1f5a-2d34-4c8e-9a10-5f6b7c8d9e01"),
                Via::Imap
            )
            .is_ok()
        );
        assert_eq!(
            Proveedor::con(PROPIO, Some("usc.test/"), Via::Imap)
                .as_ref()
                .map(Proveedor::autoridad),
            Ok("usc.test")
        );
    }

    #[test]
    fn un_guid_propio_con_autoridad_explicita_da_el_alcance_minimo_en_orden() {
        let proveedor = Proveedor::con(PROPIO, Some("usc.test"), Via::Imap);
        let proveedor = proveedor.as_ref();
        assert_eq!(proveedor.map(Proveedor::client_id), Ok(PROPIO));
        assert_eq!(proveedor.map(Proveedor::autoridad), Ok("usc.test"));
        assert_eq!(proveedor.map(Proveedor::via), Ok(Via::Imap));
        assert_eq!(
            proveedor.map(|p| p.alcances(Alcance::Lectura)),
            Ok(vec![IMAP_LECTURA])
        );
        assert_eq!(
            proveedor.map(|p| p.alcances(Alcance::Envio)),
            Ok(vec![IMAP_LECTURA, IMAP_ENVIO])
        );

        let grafo = Proveedor::con(PROPIO, Some("usc.test"), Via::Graph);
        assert_eq!(
            grafo.as_ref().map(|p| p.alcances(Alcance::Lectura)),
            Ok(vec![GRAPH_LECTURA])
        );
        assert_eq!(
            grafo.as_ref().map(|p| p.alcances(Alcance::Envio)),
            Ok(vec![GRAPH_LECTURA, GRAPH_ENVIO])
        );
    }

    #[test]
    fn los_alcances_no_llevan_escritura_ni_buzones_compartidos() {
        for via in Via::TODAS {
            for alcance in Alcance::TODOS {
                for cadena in alcances(via, alcance) {
                    assert!(!cadena.contains("ReadWrite"), "{cadena}");
                    assert!(!cadena.contains("Shared"), "{cadena}");
                    assert!(!cadena.contains("MailboxSettings"), "{cadena}");
                }
            }
        }
        assert_eq!(Alcance::Envio.como_texto(), "envio");
    }
}
