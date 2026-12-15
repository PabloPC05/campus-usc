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

campus-ui-state ──────────────┐   (estados, textos, permisos, aprobación, teclado, contraste)
   ▲                          │
campus-ui-desktop ────────────┴   (la ventana: egui/eframe; depende solo de ui-state y JSON)
```

| Crate | Puede depender de | No puede depender de | Contiene |
| --- | --- | --- | --- |
| `campus-core` | `serde_json`, `rust_decimal`, `unicode-normalization`, `caseless` | nada del workspace, ni red, ni async, ni `rmcp` | dominio: texto, fechas, cursos, eventos, notas, simulación, saneado |
| `campus-auth` | `campus-core`, `serde_json`, `thiserror`, `reqwest` (rustls), `tokio` | `rmcp`, `campus-protocol` | el trait `TransporteCampus`, el transporte sintético, el transporte HTTP y la capa que sabe *cómo* se pide (paginación, clasificaciones, envoltorio de lectura, lecturas P1) |
| `campus-mail` | `campus-core`, `serde_json`, `thiserror` | `rmcp`, `tokio`, `campus-protocol`, cualquier cliente HTTP o de sockets | el contrato del motor de correo, los adaptadores IMAP/Graph sobre sus costuras, el saneado y el registro opt-in |
| `campus-transporte` | `campus-mail`, `serde_json`, `thiserror` | `rmcp`, `tokio`, `campus-protocol`, cualquier cliente TLS, HTTP o de sockets | el contrato del transporte: canal TLS, aplicación propia, costura de token de `#45`, envío de prueba y los dos adaptadores sobre ese canal |
| `campus-public` | `campus-core`, `serde_json`, `thiserror` | todo lo demás, incluido `rmcp` y cualquier cliente HTTP | fuentes públicas de la USC: lo que se lee sin sesión del alumno (horarios, exámenes, catálogo, iCalendar); si algo de aquí necesitara sesión, no estaría aquí |
| `campus-protocol` | `campus-core`, `campus-auth`, `campus-mail`, `serde_json`, `rust_decimal`, `thiserror` | `rmcp`, `tokio`, `campus-transporte` | el registro de herramientas, las entradas de `tools/list`, las 17 lecturas P1, el despacho y los mensajes de error del cable; y el contrato de `resources/list`, `resources/read`, `prompts/list` y `prompts/get` |
| `campus-ui` | `serde_json` | todo lo demás | bloques y filas para pintar una respuesta; es la costura de la futura ventana |
| `campus-cli` | `campus-core`, `campus-auth`, `campus-mail`, `campus-protocol`, `campus-ui`, `rmcp`, `tokio`, `serde_json` | `campus-transporte` (el binario no tiene transporte de correo) | el binario: adaptador `rmcp`, órdenes (`serve`, `manifest`, `call`, `doctor`) y el reloj inyectable |
| `campus-writes` | `campus-core`, `campus-auth`, `serde_json`, `thiserror`, `sha2`, `getrandom` | `rmcp`, `tokio`, `campus-protocol` | modelo de confirmación, aprobación humana, idempotencia, las dieciséis herramientas de los dos lotes de P2 y la allowlist 2025/2026 de la validación real; **no** está conectado al servidor |
| `campus-ui-state` | `serde_json` | todo lo demás, incluido `egui` | estados, textos del contrato, permisos, aprobación de escrituras, teclado y contraste |
| `campus-ui-desktop` | `campus-ui-state`, `serde_json`, `eframe` | `campus-core`, `campus-auth`, `campus-protocol`, `rmcp`, `tokio`, red | el binario `campus-usc-ui`: pinta la vista y habla con el motor por el contrato JSON |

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
- **`campus-ui-state` sin toolkit** es lo que permite probar los estados, el teclado, la
  aprobación y el contraste sin pantalla y sin GPU, y cambiar de toolkit sin tocar una palabra.
- **`campus-ui-desktop` sin dominio ni red** es lo que garantiza que la ventana no puede entrar en
  el Campus por su cuenta: solo pide órdenes a un programa y pinta lo que le contesten.

## `#![forbid(unsafe_code)]`

Los once crates lo llevan en su raíz. No hay ninguna excepción, ningún `#[allow]` y ninguna
dependencia con código `unsafe` propio (`rmcp`, `tokio`, `serde`, `reqwest` y `eframe` lo tienen
internamente; eso es otra discusión y va en `SECURITY.md`).

El transporte HTTP añade cuatro dependencias transitivas que conviene tener dichas: `hyper`,
`rustls` y `webpki-roots` para hablar, y nada de `openssl` ni `native-tls`. La CI comprueba las
dos cosas: que estén y que no esté la pila TLS del sistema.

## Mapa: módulo Python → crate

La columna «oráculo» es el fichero de `core/src/campus_usc_core/` que se está portando.

| Módulo del oráculo | Crate | Módulo Rust | Estado |
| --- | --- | --- | --- |
| `grade_simulation.py` | `campus-core` | `grades` | portado, con dorados |
| `domain.py` | `campus-core` | `domain` | portado, con dorados |
| `security.py` (`html_to_text`) | `campus-core` | `html` | portado, con dorados |
| `student_capabilities.py` (`sanitise_result`) | `campus-core` | `sanitise` | portado, con dorados |
| (huso de Madrid de `domain.py`) | `campus-core` | `madrid` | portado con ventana declarada |
| `student_capabilities.py` (tabla y validaciones) | `campus-core` | `capacidades` | portado; la tabla se copia del oráculo como fixture |
| `assignments.py` / `quizzes.py` (saneado y normalización) | `campus-core` | `lecturas` | portado, con dorados |
| `campus.py` (`list_courses`, `action_events`) | `campus-auth` | `servicio` | portado sobre el transporte sintético |
| `service.py` (`list_events`, `get_my_grades`) | `campus-auth` | `servicio` | portado |
| `campus.py` (cliente REST y AJAX real) | `campus-auth` | `http` | portado: política de destinos, REST con token, AJAX con sesión, techo de bytes y redacción |
| `service.py` (lecturas P1) | `campus-auth` | `lecturas` | 17 de las 34 (las de la tanda 1) |
| `service.py`, `collaboration.py`, `text_search.py` (tanda 2) | `campus-auth` | `calendario`, `mensajeria`, `contenidos`, `busqueda` | las 16 restantes, menos `read_course_resource`, que espera la descarga de ficheros |
| `resource_references.py`, `resource_text.py` | `campus-auth` | `ficheros` | referencias firmadas y extracción de texto, sin descargar |
| `student_capabilities.py` | `campus-auth` | `capacidades` | catálogo filtrado por categoría, acceso y disponibilidad |
| `project_info.py`, `experience.py` | `campus-core` | `proyecto`, `experiencia` | textos de recursos y prompts, sin red |
| `campus_changes.py` | `campus-core` | `cambios` | el diff de dos instantáneas, por identidad y sin disco |
| `change_history.py` (parte pura) | `campus-auth` | `historial` | identidad, ruta y contenido; la escritura no está |
| `session_state.py`, `credentials.py` (contrato) | `campus-auth` | `credencial` | **solo el contrato**: la fuente de credencial la implementa la fase 2 de autenticación |
| `session_auth.py`, `auth_flow.py`, `credentials.py`, `safari_*`, `system_browser.py` | `campus-auth` | — | **fase 2**: navegador, llavero y cookies |
| `session_state.py`, `disk_cache.py`, `private_file.py`, `settings.py` | `campus-auth` | — | **fase 2**: estado en disco |
| `mcp_usc/server.py` (esquemas y despacho) | `campus-protocol` | `herramientas`, `despacho`, `registro`, `p1` | despacho por registro; el inventario integrado de lecturas y escrituras portadas, y 4 anunciadas por el binario sintético |
| `mcp_usc/server.py` (`resources/list`, `resources/read`) | `campus-protocol` | `recursos` | 2 de los 4 recursos del oráculo, copiados de las fixtures; los otros 2, excluidos con motivo en `docs/RECURSOS-PROMPTS.md` |
| `mcp_usc/server.py` (`prompts/list`, `prompts/get`) | `campus-protocol` | `prompts` | los 4 prompts, con sus argumentos, sus defectos y sus validaciones |
| `mcp_usc/server.py` (resto de herramientas) | `campus-protocol` | — | ver `PARITY-LEDGER.md` |
| `mcp_usc/cli.py`, `diagnostics.py` | `campus-cli` | `ordenes` | parcial: `serve`, `manifest`, `call`, `doctor` |
| `confirmations.py` | `campus-writes` | `confirmacion`, `digesto` | portado, con digestos del oráculo |
| `activity_actions.py` | `campus-writes` | `acciones::finalizacion` | portado: dos pares `preview_*`/escritura |
| `contextual_actions.py` (eventos personales) | `campus-writes` | `acciones::calendario` | portado: dos pares `preview_*`/escritura |
| `contextual_actions.py` (`preview_create_forum_discussion`) | `campus-writes` | `acciones::foro` | portado: un par `preview_*`/escritura |
| `service.py` (`preview_message` / `send_message`) | `campus-writes` | `acciones::mensajes` | portado, con directorio de contactos propio |
| `assignments.py` + `local_files.py` (archivos y envío a calificación) | `campus-writes` | `acciones::entrega`, `adjuntos` | portado por digesto: dos pares `preview_*`/escritura |
| `contextual_actions.py` (`reply_forum_post`) y Choice | `campus-writes` | — | fuera de alcance: formulario con `sesskey` (foros) y sin encargo (Choice) |
| `quizzes.py` y las `*_quiz` del oráculo | `campus-writes` | `acciones::cuestionarios` | **bloqueadas** por diseño, sin seguridad probada |
| `calendar_ics.py` | `campus-core::calendar_ics` (nuevo) | — | fase 2: es generación de texto puro |
| `class_timetables.py`, `study_plans.py`, módulo `horarios` | `campus-schedules` (nuevo) | — | fase 4: depende de la web pública |
| `official_exams.py`, `exam_catalog.py`, `exam_calendar.py` | `campus-exams` (nuevo) | — | fase 4 |
| `degree_catalog.py`, `public_web.py`, `public_http_cache.py` | `campus-public` (nuevo) | — | fase 4: web pública y su caché |
| `change_history.py`, `campus_changes.py` | `campus-history` (nuevo) | — | fase 5: instantáneas en disco |
| `src/campus_usc/*` (CLI de terminal), `views/*` | `campus-cli` + `campus-ui` | — | fase 5, o no se migra |
| `campus_usc_core/correo/contrato.py` (#39) | `campus-mail` | `contrato` | portado, con prueba diferencial contra el original |
| `mcp_usc/correo.py` (#39, cinco herramientas de autenticación) | — | — | fuera de alcance: la autenticación no entra en el piloto |
| `onboarding/{engine,presenter,controller}.py` (la ventana de #40) | `campus-ui-state` + `campus-ui-desktop` | `estado`, `app` | portado el contrato y los estados; ver `UI-NATIVA.md` |
| `confirmations.py` (el diálogo de aprobación) | `campus-writes` (fase 3) | `permisos` en `campus-ui-state` | portado el diálogo y sus reglas, no el modelo de confirmación |
| `mcp_usc/http_app.py` (transporte HTTP) | — | — | no entra en el piloto |

Las cinco fases están ordenadas en `MIGRATION-PRIORITIES.md`.

## El transporte HTTP y el registro (fase 2)

`campus-auth::http` es el único sitio del workspace con red. Tres capas, de abajo arriba:
`PoliticaDestinos` (a quién se puede pedir), `ClienteHttp` (el motor async con sus dos caminos:
REST y AJAX) y `TransporteHttp` (la cara síncrona del trait, con su runtime en un hilo). El trait
`TransporteCampus` conserva su forma síncrona; solo gana dos métodos con implementación por
defecto (`metodo` y `estado`) para que los transportes que ya existen sigan compilando.

`campus-protocol::registro` es la costura para las herramientas de las demás fases: añadir una es
`Registro::del_piloto().con(...)`, sin editar `despacho.rs`. El detalle está en
[`HTTP-TRANSPORT.md`](HTTP-TRANSPORT.md).

## Dónde no se toca nada

- `rust/parity-harness/` es de la rama `rust/parity-harness`, con su propio workspace. Este
  workspace la **excluye** (`exclude = ["parity-harness"]`) para no reclamar sus miembros.
- El paquete Python no se modifica: ni `core/`, ni `mcp/`, ni `src/`, ni `constraints.txt`. Los
  scripts de `rust/tools/python-oracle/` solo lo leen.
- El workspace gana **una** dependencia externa en la fase 2 (`reqwest`), con su delta en
  `docs/HTTP-TRANSPORT.md`. Nada más de `Cargo.toml` cambia de versión.
- El empaquetado de las otras ramas (`DISTRIBUCION.md`, `instalar.*`, `.github/workflows/publicar.yml`)
  queda como está. El workflow de Rust es un fichero nuevo (`rust.yml`) que no toca al de Python.
