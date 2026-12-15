//! Dominio puro del Campus USC, sin E/S, sin red y sin reloj.
//!
//! Este crate responde a una sola pregunta: *dados los mismos bytes de entrada, ¿producen
//! Rust y el oráculo Python el mismo JSON?* Por eso no hay `tokio`, ni `reqwest`, ni
//! `rmcp` aquí: todo lo que necesita red vive en `campus-auth`, y todo lo que habla MCP
//! vive en `campus-protocol`. Ver `docs/CRATE-BOUNDARIES.md`.
//!
//! Módulos:
//!
//! - [`alcance`] — qué cursos autoriza una persona para una lectura real y qué se rechaza.
//! - [`capacidades`] — la lista blanca de `call_student_read` y sus límites de argumentos.
//! - [`decimal`] — los números como los escribe una persona (`7,5`) y las claves de nombre.
//! - [`grades`] — la media ponderada de `simulate_grade`, con aritmética exacta.
//! - [`html`] — `html_to_text`, el mismo texto plano que saca el oráculo con BeautifulSoup.
//! - [`madrid`] — la hora de Madrid en ISO 8601, sin tzdb y con ventana declarada.
//! - [`domain`] — `normalise_course` y `normalise_event`.
//! - [`sanitise`] — `sanitise_result`: recorte, límites y redacción de secretos.
//! - [`lecturas`] — el saneado acotado de las lecturas P1 (`_sanitise_remote`, `_warnings`).

#![forbid(unsafe_code)]

pub mod alcance;
pub mod cambios;
pub mod capacidades;
pub mod decimal;
pub mod domain;
pub mod experiencia;
pub mod grades;
pub mod html;
pub mod lecturas;
pub mod madrid;
pub mod proyecto;
pub mod sanitise;
pub mod valores;

pub use decimal::SimulacionError;
