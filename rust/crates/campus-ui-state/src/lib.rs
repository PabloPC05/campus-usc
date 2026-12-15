//! Los estados de la interfaz, sin toolkit.
//!
//! Este crate existe para que la ventana **no decida nada**: qué estados hay, qué se dice en
//! cada uno, qué se puede pulsar, qué permisos rigen, cuándo caduca una petición de escritura,
//! qué tecla mueve el foco y cuánto contraste tiene cada color. Todo eso se prueba aquí, sin
//! pantalla, sin GPU y sin red; la cáscara gráfica (crate `campus-ui-desktop`) solo pinta.
//!
//! La forma del estado es la del contrato que ya existe en el repositorio
//! (`docs/ONBOARDING-ESCRITORIO.md`, PR #40): un documento JSON con `title`, `state`,
//! `explanation`, `primary`, `secondary`, `notices`, `writes`, `session`, `campus_state` y
//! `connections`. Aquí se lee ese documento y no se inventa ninguno: si falta un dato se cae al
//! valor seguro, y si llega un campo nuevo se ignora en vez de romper.
//!
//! Dos invariantes que el resto del crate no puede romper:
//!
//! * **Nada de secretos.** No hay ningún campo que pueda llevar una cookie, una contraseña ni
//!   un token; `credential` es la *ubicación* del secreto (`keyring`, `private_file`…), no su
//!   valor. Un documento que traiga un secreto no lo propaga: `Documento` no tiene dónde
//!   ponerlo.
//! * **Campus y correo son dos conexiones independientes.** Siempre hay dos filas, siempre en
//!   ese orden, y el estado de una nunca se deriva del de la otra.
//!
//! Y una regla que vale para todo el crate: **los modos son la verdad del binario**, no una
//! preferencia ([`Modo`]). El de por defecto es el cerrado y no ofrece nada que necesite una
//! sesión; el de fixtures es una demostración y lo dice en la ventana; el de motor solo refleja lo
//! que contesta un programa aparte. La pantalla de [`configuracion`] no necesita sesión en ninguno
//! de los tres y por eso está siempre.

#![forbid(unsafe_code)]

pub mod configuracion;
pub mod estado;
pub mod fallos;
pub mod modo;
pub mod permisos;
pub mod teclado;
pub mod tema;
pub mod vista;

pub use configuracion::{Bloque, Configuracion, Conocimiento};
pub use estado::{
    Accion, Conexion, Documento, Escrituras, EstadoCampus, EstadoCorreo, EstadoPantalla,
    IdConexion, Tono, UbicacionCredencial,
};
pub use fallos::{Arreglo, Fallo};
pub use modo::Modo;
pub use permisos::{Bandeja, Decision, IdPeticion, Momento, Peticion, Veredicto, Veto};
pub use teclado::{AccionTecla, ClaveSecundaria, Foco, IdFoco, Tecla};
pub use tema::{Color, Paleta, Rol, Tema};
pub use vista::{Boton, Entrada, FilaVista, Pantalla, RolBoton, Vista, foco_de};
