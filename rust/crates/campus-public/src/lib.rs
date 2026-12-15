//! Fuentes públicas de la USC: lo que se lee sin sesión del alumno.
//!
//! Este crate es la fase 4 de `docs/MIGRATION-PRIORITIES.md` y no comparte estado con el
//! Campus: horarios, exámenes oficiales, catálogo de grados, planes de estudio y el iCalendar
//! son lecturas de web pública o de texto puro. No hay credenciales, ni cookies, ni llavero,
//! ni nada que identifique a nadie: si una función de aquí necesitara una sesión, no estaría
//! aquí.
//!
//! Módulos:
//!
//! - [`texto`] — plegado sin tildes, títulos de curso y la política de enlaces del Campus.
//! - [`html`] — un DOM mínimo con los selectores que usan los parsers del oráculo.
//! - [`url`] — la política de destinos: solo `https`, solo hosts de la USC, sin secretos.
//! - [`ics`] — RFC 5545 en texto puro, sin red y sin base de datos de husos horarios.
//! - [`cache`] — la política de la caché pública (TTL, tamaño, `stale-if-error`).
//! - [`web`] — líneas y enlaces legibles de una página pública, y el emparejado de búsqueda.
//! - [`catalogo`], [`planes`], [`examenes`], [`horarios`] — los cuatro parsers de la web
//!   pública, cada uno sobre su propio fixture.
//! - [`http`] — la costura de red: un trait síncrono y un cliente de loopback para pruebas.
//! - [`subcomandos`] — la CLI, escrita como funciones que `campus-cli` puede registrar.
//!
//! Nada de esto navega la web real: los fixtures son sintéticos y las pruebas hablan con un
//! servidor de loopback. Ver `docs/FUENTES-PUBLICAS.md`.

#![forbid(unsafe_code)]

pub mod cache;
pub mod catalogo;
pub mod examenes;
pub mod horarios;
pub mod html;
pub mod http;
pub mod ics;
pub mod planes;
mod sha1;
pub mod subcomandos;
pub mod texto;
pub mod url;
pub mod web;
