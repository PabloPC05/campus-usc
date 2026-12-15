//! **Qué** se manda, sin decidir **quién** lo consigue.
//!
//! Este crate no abre un navegador, no lee llaveros, no guarda cookies y no hace `login`. Lo que
//! trae es el contrato que un proveedor autorizado —el agente de `campus-auth` de la fase 2, o el
//! arnés de pruebas— tiene que cumplir para que el transporte HTTP funcione:
//!
//! - [`FuenteDeCredencial`]: una sola función que devuelve la credencial vigente o dice que no
//!   hay. La llama el transporte en cada petición, así que respetar expiración y revocación es
//!   devolver `SinSesion` cuando toca, no borrar un fichero.
//! - [`Credencial`]: o un token REST de mínimo privilegio, o la cookie de una sesión con su
//!   contexto. Las dos variantes son opacas: `Debug` imprime `[REDACTED]` y no hay `Serialize`,
//!   así que un secreto no puede acabar en una respuesta de herramienta ni en un esquema MCP.
//! - [`ContextoSesion`]: lo que el motor de Moodle necesita de una sesión de navegador para hablar
//!   por AJAX (`sesskey` y `userid`). Lo produce quien sabe sacarlo del HTML; aquí solo se usa.
//!
//! El contexto es opaco *para el modelo*: ninguna herramienta lo devuelve, ninguna descripción lo
//! menciona y no tiene accessors públicos más allá del `userid`, que ya es un dato del alumno.

use std::fmt;

use crate::TransporteError;
use crate::redaccion::Secreto;

/// Lo que el motor AJAX de Moodle necesita de una sesión de navegador.
///
/// `sesskey` es el testigo que Moodle pone en el HTML de cualquier página con sesión y que exige
/// en `lib/ajax/service.php`; `user_id` es el `userid` que la misma página declara. Los dos los
/// saca el agente de autenticación, no este crate.
#[derive(Clone, PartialEq, Eq)]
pub struct ContextoSesion {
    sesskey: Secreto,
    user_id: i64,
    nombre_de_la_cuenta: String,
    nombre_del_sitio: String,
}

impl ContextoSesion {
    /// Un contexto de sesión ya resuelto por el proveedor autorizado.
    pub fn nuevo(sesskey: Secreto, user_id: i64) -> Self {
        Self {
            sesskey,
            user_id,
            nombre_de_la_cuenta: String::new(),
            nombre_del_sitio: String::new(),
        }
    }

    /// El mismo contexto, con los nombres que el HTML de Moodle declara.
    ///
    /// `auth_status` los devuelve como los devuelve el oráculo, y son lo único del contexto que
    /// sale hacia el usuario. Vienen del `usermenu` y de la cabecera del sitio; si el proveedor no
    /// los saca, se quedan vacíos en vez de inventarse.
    #[must_use]
    pub fn con_nombres(
        mut self,
        nombre_de_la_cuenta: impl Into<String>,
        nombre_del_sitio: impl Into<String>,
    ) -> Self {
        self.nombre_de_la_cuenta = nombre_de_la_cuenta.into();
        self.nombre_del_sitio = nombre_del_sitio.into();
        self
    }

    /// El nombre visible de la cuenta, o vacío si el proveedor no lo dio.
    #[must_use]
    pub fn nombre_de_la_cuenta(&self) -> String {
        self.nombre_de_la_cuenta.clone()
    }

    /// El nombre visible del sitio, o vacío si el proveedor no lo dio.
    #[must_use]
    pub fn nombre_del_sitio(&self) -> String {
        self.nombre_del_sitio.clone()
    }

    /// El `userid` de la cuenta. Es el único dato del contexto que se puede leer sin secreto.
    #[must_use]
    pub fn user_id(&self) -> i64 {
        self.user_id
    }

    /// La `sesskey`, solo para el parámetro de la URL del AJAX.
    pub(crate) fn sesskey(&self) -> &Secreto {
        &self.sesskey
    }
}

impl fmt::Debug for ContextoSesion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContextoSesion")
            .field("sesskey", &"[REDACTED]")
            .field("user_id", &self.user_id)
            .field("nombre_de_la_cuenta", &self.nombre_de_la_cuenta)
            .field("nombre_del_sitio", &self.nombre_del_sitio)
            .finish()
    }
}

/// Con qué se habla con el Campus.
#[derive(Clone, PartialEq, Eq)]
pub enum Credencial {
    /// Token de webservice de mínimo privilegio: el camino REST.
    TokenRest(Secreto),
    /// Cookie de sesión de navegador y su contexto: el camino AJAX del motor HTML.
    Sesion {
        /// La cookie de Moodle, tal cual la manda el navegador (`MoodleSession=…`).
        cookie: Secreto,
        /// El `sesskey` y el `userid` de esa sesión.
        contexto: ContextoSesion,
    },
}

impl Credencial {
    /// El modo con el que se va a hablar, sin el secreto: sirve para decidir y para probar.
    #[must_use]
    pub fn modo(&self) -> Modo {
        match self {
            Self::TokenRest(_) => Modo::Rest,
            Self::Sesion { .. } => Modo::Sesion,
        }
    }

    /// El `userid` conocido sin pedir nada, si la credencial es una sesión.
    #[must_use]
    pub fn user_id_conocido(&self) -> Option<i64> {
        match self {
            Self::TokenRest(_) => None,
            Self::Sesion { contexto, .. } => Some(contexto.user_id()),
        }
    }
}

impl fmt::Debug for Credencial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TokenRest(_) => formatter.write_str("Credencial::TokenRest([REDACTED])"),
            Self::Sesion { contexto, .. } => formatter
                .debug_struct("Credencial::Sesion")
                .field("cookie", &"[REDACTED]")
                .field("contexto", contexto)
                .finish(),
        }
    }
}

/// Los dos motores del oráculo: el webservice REST y el AJAX del propio Moodle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// `webservice/rest/server.php` con `wstoken`: lo que hace el oráculo con token.
    Rest,
    /// `lib/ajax/service.php` con `sesskey`: lo que hace con una sesión de navegador.
    Sesion,
}

/// De dónde sale la credencial vigente en cada petición.
///
/// Implementarlo es lo único que hay que hacer para conectar una fuente real. Se llama en cada
/// llamada al Campus **y** en cada reintento, así que una credencial caducada durante la petición
/// se detecta sin reiniciar el proceso.
pub trait FuenteDeCredencial: Send + Sync {
    /// La credencial vigente, o el motivo por el que no hay ninguna.
    ///
    /// # Errors
    ///
    /// [`TransporteError::SinSesion`] cuando no hay credencial guardada, y
    /// [`TransporteError::CredencialRechazada`] cuando la que hay ya no vale.
    fn credencial(&self) -> Result<Credencial, TransporteError>;
}

/// Una fuente que siempre contesta lo mismo: para pruebas y para el arnés de paridad.
#[derive(Debug, Clone)]
pub struct CredencialFija {
    credencial: Credencial,
}

impl CredencialFija {
    /// Una fuente con una credencial ya resuelta.
    #[must_use]
    pub fn nueva(credencial: Credencial) -> Self {
        Self { credencial }
    }

    /// Una fuente con un token REST, que es el caso más corto de escribir en una prueba.
    #[must_use]
    pub fn con_token(token: impl Into<String>) -> Self {
        Self::nueva(Credencial::TokenRest(Secreto::nuevo(token)))
    }

    /// Una fuente con una sesión de navegador ficticia.
    #[must_use]
    pub fn con_sesion(cookie: impl Into<String>, sesskey: impl Into<String>, user_id: i64) -> Self {
        Self::nueva(Credencial::Sesion {
            cookie: Secreto::nuevo(cookie),
            contexto: ContextoSesion::nuevo(Secreto::nuevo(sesskey), user_id),
        })
    }
}

impl FuenteDeCredencial for CredencialFija {
    fn credencial(&self) -> Result<Credencial, TransporteError> {
        Ok(self.credencial.clone())
    }
}

/// La fuente de un `campus` recién instalado: no hay nada y se dice igual que el oráculo.
#[derive(Debug, Clone, Copy, Default)]
pub struct SinCredencial;

impl FuenteDeCredencial for SinCredencial {
    fn credencial(&self) -> Result<Credencial, TransporteError> {
        Err(TransporteError::SinSesion)
    }
}

/// La fuente del arnés: la primera vez hay sesión y después no, para probar la revocación.
///
/// Existe para que la prueba de «la credencial caducó a mitad» no necesite dormir ni tocar el
/// reloj: se pide la credencial tantas veces como haga falta y la segunda ya falla.
#[derive(Debug)]
pub struct CredencialQueCaduca {
    credencial: Credencial,
    usos: std::sync::Mutex<usize>,
}

impl CredencialQueCaduca {
    /// Una fuente que contesta `usos` veces y luego dice que no hay sesión.
    #[must_use]
    pub fn nueva(credencial: Credencial, usos: usize) -> Self {
        Self {
            credencial,
            usos: std::sync::Mutex::new(usos),
        }
    }
}

impl FuenteDeCredencial for CredencialQueCaduca {
    fn credencial(&self) -> Result<Credencial, TransporteError> {
        let mut usos = self.usos.lock().map_err(|_| TransporteError::SinSesion)?;
        match usos.checked_sub(1) {
            Some(restantes) => {
                *usos = restantes;
                drop(usos);
                Ok(self.credencial.clone())
            }
            None => Err(TransporteError::SinSesion),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_credencial_no_imprime_su_secreto() {
        let credencial = Credencial::Sesion {
            cookie: Secreto::nuevo("MoodleSession=secreta"),
            contexto: ContextoSesion::nuevo(Secreto::nuevo("sesskey-secreta"), 4242),
        };
        let texto = format!("{credencial:?}");
        assert!(!texto.contains("secreta"));
        assert!(texto.contains("4242"));
    }

    #[test]
    fn una_fuente_sin_sesion_contesta_lo_que_el_oraculo() {
        let error = SinCredencial.credencial().expect_err("no hay sesión");
        assert_eq!(
            error.to_string(),
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
        );
    }

    #[test]
    fn la_credencial_que_caduca_deja_de_contestar() {
        let fuente = CredencialQueCaduca::nueva(Credencial::TokenRest(Secreto::nuevo("t")), 1);
        assert!(fuente.credencial().is_ok());
        assert!(fuente.credencial().is_err());
    }
}
