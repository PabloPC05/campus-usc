# Límites entre crates, y a qué crate va cada módulo Python

Siete crates, un solo sentido de dependencia. La regla que hace útil el reparto es una: **lo puro
no sabe de red, lo de red no sabe de MCP y lo de MCP no sabe de dominios que no sean suyos.**

```
campus-core  ──────────────┐   (dominio puro: sin E/S, sin async, sin red, sin reloj)
   ▲                       │
campus-auth ───────────────┤   (transporte + cómo se pide; depende de core)
campus-mail ───────────────┤   (motor de correo: contrato y costuras; depende de core)
   ▲                       │
campus-transporte ─────────┤   (transporte del correo: TLS, proveedor, token y envío; depende de mail)
campus-protocol ───────────┤   (contrato MCP: esquemas y despacho; depende de auth y core)
   ▲                       │
campus-cli ────────────────┴─► campus-ui   (presentación; depende solo de valores JSON)
```

| Crate | Puede depender de | No puede depender de | Contiene |
| --- | --- | --- | --- |
| `campus-core` | `serde_json`, `rust_decimal`, `unicode-normalization`, `caseless` | nada del workspace, ni red, ni async, ni `rmcp` | dominio: texto, fechas, cursos, eventos, notas, simulación, saneado |
| `campus-auth` | `campus-core`, `serde_json`, `thiserror` | `rmcp`, `campus-protocol` | el trait `TransporteCampus`, el transporte sintético y la capa que sabe *cómo* se pide (paginación, clasificaciones, envoltorio de lectura) |
| `campus-mail` | `campus-core`, `serde_json`, `thiserror` | `rmcp`, `tokio`, `campus-protocol`, cualquier cliente HTTP o de sockets | el contrato del motor de correo, los adaptadores IMAP/Graph sobre sus costuras, el saneado y el registro opt-in |
| `campus-transporte` | `campus-mail`, `serde_json`, `thiserror` | `rmcp`, `tokio`, `campus-protocol`, cualquier cliente TLS, HTTP o de sockets | el contrato del transporte: canal TLS, aplicación propia, costura de token de `#45`, envío de prueba y los dos adaptadores sobre ese canal |
| `campus-protocol` | `campus-core`, `campus-auth`, `campus-mail`, `serde_json`, `rust_decimal`, `thiserror` | `rmcp`, `tokio`, `campus-transporte` | las cuatro entradas de `tools/list` (más la del correo, opt-in), el despacho y los mensajes de error del cable |
| `campus-ui` | `serde_json` | todo lo demás | bloques y filas para pintar una respuesta; es la costura de la futura ventana |
| `campus-cli` | `campus-core`, `campus-auth`, `campus-mail`, `campus-protocol`, `campus-ui`, `rmcp`, `tokio`, `serde_json` | `campus-transporte` (el binario no tiene transporte de correo) | el binario: adaptador `rmcp`, órdenes (`serve`, `manifest`, `call`, `doctor`) y el reloj inyectable |

## Lo que cada frontera compra

- **`campus-core` sin `rmcp`** es lo que permite probar el dominio contra el oráculo sin arrancar
  un servidor y sin que la versión del SDK pueda colarse en una comparación.
- **`campus-auth` con un trait síncrono** deja la puerta abierta a un transporte HTTP sin cambiar
  ni el dominio ni el contrato, y hace imposible que una herramienta se salte la costura.
- **`campus-mail` sin cliente HTTP ni de sockets** es lo que permite probar el motor de correo contra
  un buzón sintético y un bucle local, y dejar la red para la fase que tenga permiso.
- **`campus-transporte` sin biblioteca TLS** deja la criptografía fuera de un crate que solo tiene
  que decidir por dónde y qué se envía; la costura `SesionTls` es una sola y el día que entre una
  biblioteca auditada no se toca ni el motor ni el protocolo. Y el protocolo no depende de este
  crate: el estado del módulo describe el transporte sin poder construirlo.
- **`campus-protocol` sin `rmcp`** separa «qué se contesta» de «cómo se serializa»: si el SDK
  cambia de versión mayor, se toca un fichero, no el contrato.
- **`campus-ui` sin transporte** demuestra que la ventana futura no necesita el SDK ni el
  transporte: solo un JSON.

## `#![forbid(unsafe_code)]`

Los siete crates lo llevan en su raíz. No hay ninguna excepción, ningún `#[allow]` y ninguna
dependencia con código `unsafe` propio (`rmcp`, `tokio` y `serde` lo tienen internamente; eso es
otra discusión y va en `SECURITY.md`).

## Mapa: módulo Python → crate

La columna «oráculo» es el fichero de `core/src/campus_usc_core/` que se está portando.

| Módulo del oráculo | Crate | Módulo Rust | Estado |
| --- | --- | --- | --- |
| `grade_simulation.py` | `campus-core` | `grades` | portado, con dorados |
| `domain.py` | `campus-core` | `domain` | portado, con dorados |
| `security.py` (`html_to_text`) | `campus-core` | `html` | portado, con dorados |
| `student_capabilities.py` (`sanitise_result`) | `campus-core` | `sanitise` | portado, con dorados |
| (huso de Madrid de `domain.py`) | `campus-core` | `madrid` | portado con ventana declarada |
| `campus.py` (`list_courses`, `action_events`) | `campus-auth` | `servicio` | portado sobre el transporte sintético |
| `service.py` (`list_events`, `get_my_grades`) | `campus-auth` | `servicio` | portado |
| `campus.py` (cliente REST real) | `campus-auth` | — | **fase 2**: necesita token y sesión |
| `session_auth.py`, `auth_flow.py`, `credentials.py`, `safari_*`, `system_browser.py` | `campus-auth` | — | **fase 2**: navegador, llavero y cookies |
| `session_state.py`, `disk_cache.py`, `private_file.py`, `settings.py` | `campus-auth` | — | **fase 2**: estado en disco |
| `mcp_usc/server.py` (esquemas y despacho) | `campus-protocol` | `herramientas`, `despacho` | portado para cuatro herramientas |
| `mcp_usc/server.py` (resto de herramientas) | `campus-protocol` | — | ver `PARITY-LEDGER.md` |
| `mcp_usc/cli.py`, `diagnostics.py` | `campus-cli` | `ordenes` | parcial: `serve`, `manifest`, `call`, `doctor` |
| `confirmations.py`, `contextual_actions.py`, `activity_actions.py` | `campus-writes` (nuevo) | — | **fase 3**: modelo de confirmación |
| `calendar_ics.py` | `campus-core::calendar_ics` (nuevo) | — | fase 2: es generación de texto puro |
| `class_timetables.py`, `study_plans.py`, módulo `horarios` | `campus-schedules` (nuevo) | — | fase 4: depende de la web pública |
| `official_exams.py`, `exam_catalog.py`, `exam_calendar.py` | `campus-exams` (nuevo) | — | fase 4 |
| `degree_catalog.py`, `public_web.py`, `public_http_cache.py` | `campus-public` (nuevo) | — | fase 4: web pública y su caché |
| `change_history.py`, `campus_changes.py` | `campus-history` (nuevo) | — | fase 5: instantáneas en disco |
| `src/campus_usc/*` (CLI de terminal), `views/*` | `campus-cli` + `campus-ui` | — | fase 5, o no se migra |
| `campus_usc_core/correo/contrato.py` (#39) | `campus-mail` | `contrato` | portado, con prueba diferencial contra el original |
| `mcp_usc/correo.py` (#39, cinco herramientas de autenticación) | — | — | fuera de alcance: la autenticación no entra en el piloto |
| `mcp_usc/http_app.py` (transporte HTTP) | — | — | no entra en el piloto |

Las cinco fases están ordenadas en `MIGRATION-PRIORITIES.md`.

## Dónde no se toca nada

- `rust/parity-harness/` es de la rama `rust/parity-harness`, con su propio workspace. Este
  workspace la **excluye** (`exclude = ["parity-harness"]`) para no reclamar sus miembros.
- El paquete Python no se modifica: ni `core/`, ni `mcp/`, ni `src/`, ni `constraints.txt`.
- El empaquetado de las otras ramas (`DISTRIBUCION.md`, `instalar.*`, `.github/workflows/publicar.yml`)
  queda como está. El workflow de Rust es un fichero nuevo (`rust.yml`) que no toca al de Python.
