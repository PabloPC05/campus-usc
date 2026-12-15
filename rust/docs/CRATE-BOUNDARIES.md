# Límites entre crates, y a qué crate va cada módulo Python

Cinco crates, un solo sentido de dependencia. La regla que hace útil el reparto es una: **lo puro
no sabe de red, lo de red no sabe de MCP y lo de MCP no sabe de dominios que no sean suyos.**

```
campus-core  ──────────────┐   (dominio puro: sin E/S, sin async, sin red, sin reloj)
   ▲                       │
campus-auth ───────────────┤   (transporte + cómo se pide; depende de core)
   ▲                       │
campus-protocol ───────────┤   (contrato MCP: esquemas y despacho; depende de auth y core)
   ▲                       │
campus-cli ────────────────┴─► campus-ui   (presentación; depende solo de valores JSON)
```

| Crate | Puede depender de | No puede depender de | Contiene |
| --- | --- | --- | --- |
| `campus-core` | `serde_json`, `rust_decimal`, `unicode-normalization`, `caseless` | nada del workspace, ni red, ni async, ni `rmcp` | dominio: texto, fechas, cursos, eventos, notas, simulación, saneado |
| `campus-auth` | `campus-core`, `serde_json`, `thiserror`, `reqwest` (rustls), `tokio` | `rmcp`, `campus-protocol` | el trait `TransporteCampus`, el transporte sintético, el transporte HTTP y la capa que sabe *cómo* se pide (paginación, clasificaciones, envoltorio de lectura, lecturas P1) |
| `campus-protocol` | `campus-core`, `campus-auth`, `serde_json`, `rust_decimal`, `thiserror` | `rmcp`, `tokio` | las cuatro entradas de `tools/list`, el despacho y los mensajes de error del cable |
| `campus-ui` | `serde_json` | todo lo demás | bloques y filas para pintar una respuesta; es la costura de la futura ventana |
| `campus-cli` | los cuatro anteriores, `rmcp`, `tokio`, `serde_json` | — | el binario: adaptador `rmcp`, órdenes (`serve`, `manifest`, `call`, `doctor`) y el reloj inyectable |

## Lo que cada frontera compra

- **`campus-core` sin `rmcp`** es lo que permite probar el dominio contra el oráculo sin arrancar
  un servidor y sin que la versión del SDK pueda colarse en una comparación.
- **`campus-auth` con un trait síncrono** deja la puerta abierta a un transporte HTTP sin cambiar
  ni el dominio ni el contrato, y hace imposible que una herramienta se salte la costura.
- **`campus-protocol` sin `rmcp`** separa «qué se contesta» de «cómo se serializa»: si el SDK
  cambia de versión mayor, se toca un fichero, no el contrato.
- **`campus-ui` sin transporte** demuestra que la ventana futura no necesita el SDK ni el
  transporte: solo un JSON.

## `#![forbid(unsafe_code)]`

Los cinco crates lo llevan en su raíz. No hay ninguna excepción, ningún `#[allow]` y ninguna
dependencia con código `unsafe` propio (`rmcp`, `tokio`, `serde` y `reqwest` lo tienen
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
| `mcp_usc/server.py` (esquemas, despacho, recursos y prompts) | `campus-protocol` | `herramientas`, `despacho`, `registro`, `p1`, `recursos` | despacho por registro; 37 herramientas registradas, 4 anunciadas por el binario sintético; recursos y prompts como datos |
| `mcp_usc/server.py` (resto de herramientas) | `campus-protocol` | — | ver `PARITY-LEDGER.md` |
| `mcp_usc/cli.py`, `diagnostics.py` | `campus-cli` | `ordenes` | parcial: `serve`, `manifest`, `call`, `doctor` |
| `confirmations.py`, `contextual_actions.py`, `activity_actions.py` | `campus-writes` (nuevo) | — | **fase 3**: modelo de confirmación |
| `calendar_ics.py` | `campus-core::calendar_ics` (nuevo) | — | fase 2: es generación de texto puro |
| `class_timetables.py`, `study_plans.py`, módulo `horarios` | `campus-schedules` (nuevo) | — | fase 4: depende de la web pública |
| `official_exams.py`, `exam_catalog.py`, `exam_calendar.py` | `campus-exams` (nuevo) | — | fase 4 |
| `degree_catalog.py`, `public_web.py`, `public_http_cache.py` | `campus-public` (nuevo) | — | fase 4: web pública y su caché |
| `change_history.py`, `campus_changes.py` | `campus-history` (nuevo) | — | fase 5: instantáneas en disco |
| `src/campus_usc/*` (CLI de terminal), `views/*` | `campus-cli` + `campus-ui` | — | fase 5, o no se migra |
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
