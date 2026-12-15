# Límites entre crates, y a qué crate va cada módulo Python

Cinco crates, un solo sentido de dependencia. La regla que hace útil el reparto es una: **lo puro
no sabe de red, lo de red no sabe de MCP y lo de MCP no sabe de dominios que no sean suyos.**

```
campus-core  ──────────────┐   (dominio puro: sin E/S, sin async, sin red, sin reloj)
   ▲                       │
campus-auth ───────────────┤   (transporte + cómo se pide; depende de core)
campus-mail ───────────────┤   (motor de correo: contrato y costuras; depende de core)
   ▲                       │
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
| `campus-auth` | `campus-core`, `serde_json`, `thiserror`, `reqwest` (rustls), `tokio`, `keyring` | `rmcp`, `campus-protocol` | el trait `TransporteCampus`, el transporte sintético, el HTTP y la capa que sabe *cómo* se pide (paginación, lecturas P1), más la sesión, el llavero, el acceso oficial y el motor de la ventana |
| `campus-mail` | `campus-core`, `serde_json`, `thiserror` | `rmcp`, `tokio`, `campus-protocol`, cualquier cliente HTTP o de sockets | el contrato del motor de correo, los adaptadores IMAP/Graph sobre sus costuras, el saneado y el registro opt-in |
| `campus-protocol` | `campus-core`, `campus-auth`, `campus-mail`, `serde_json`, `rust_decimal`, `thiserror` | `rmcp`, `tokio` | el registro de herramientas, las cuatro entradas de `tools/list` del piloto (más la del correo, opt-in), las 17 lecturas P1, el despacho y los mensajes de error del cable |
| `campus-public` | `campus-core`, `serde_json`, `reqwest` (rustls), `thiserror` | `rmcp`, `tokio`, `campus-auth` | catálogo, planes, horarios, exámenes e iCalendar de la web pública, con su caché |
| `campus-ui` | `serde_json` | todo lo demás | bloques y filas para pintar una respuesta; es la costura de la futura ventana |
| `campus-cli` | los cinco anteriores, `rmcp`, `tokio`, `serde_json` | — | los dos binarios: `campus-mcp-rs` (adaptador `rmcp`, órdenes `serve`, `manifest`, `call`, `doctor`) y `campus-motor` (protocolo de líneas JSON de #51), más el reloj inyectable |
| `campus-writes` | `campus-core`, `campus-auth`, `serde_json`, `thiserror`, `sha2`, `getrandom` | `rmcp`, `tokio`, `campus-protocol` | modelo de confirmación, aprobación humana, idempotencia y las ocho herramientas del lote 1 de P2; **no** está conectado al servidor |
| `campus-ui-state` | `serde_json` | todo lo demás, incluido `egui` | estados, textos del contrato, permisos, aprobación de escrituras, teclado y contraste |
| `campus-ui-desktop` | `campus-ui-state`, `serde_json`, `eframe` | `campus-core`, `campus-auth`, `campus-protocol`, `rmcp`, `tokio`, red | el binario `campus-usc-ui`: pinta la vista y habla con el motor por el contrato JSON |

La dependencia nueva de `campus-auth` es `keyring = "=3.6.3"`, declarada en el workspace con
`default-features = false` y un backend por plataforma. No es una crate de red: no abre sockets ni
cifra tráfico. Lo que entra detrás de ella está en [`SECURITY.md`](SECURITY.md), y el detalle de por
qué cada feature es la que es, en [`AUTH-SESION.md`](AUTH-SESION.md).

Sobre el recuento: son **trece** dependencias directas externas distintas en todo el workspace
(`rmcp`, `tokio`, `serde_json`, `rust_decimal`, `unicode-normalization`, `caseless`, `thiserror`,
`sha2`, `getrandom`, `reqwest`, `keyring`, `eframe` y `egui_kittest`, la última opcional y solo para
generar capturas), todas con versión exacta. El número por crate y por declaración lo cuenta la CI
sobre `cargo metadata`; aquí no se copia.
## Lo que cada frontera compra

- **`campus-core` sin `rmcp`** es lo que permite probar el dominio contra el oráculo sin arrancar
  un servidor y sin que la versión del SDK pueda colarse en una comparación.
- **`campus-auth` con un trait síncrono** deja la puerta abierta a un transporte HTTP sin cambiar
  ni el dominio ni el contrato, y hace imposible que una herramienta se salte la costura.
- **`campus-mail` sin cliente HTTP ni de sockets** es lo que permite probar el motor de correo contra
  un buzón sintético y un bucle local, y dejar la red para la fase que tenga permiso.
- **`campus-protocol` sin `rmcp`** separa «qué se contesta» de «cómo se serializa»: si el SDK
  cambia de versión mayor, se toca un fichero, no el contrato.
- **`campus-ui` sin transporte** demuestra que la ventana futura no necesita el SDK ni el
  transporte: solo un JSON.
- **`campus-ui-state` sin toolkit** es lo que permite probar los estados, el teclado, la
  aprobación y el contraste sin pantalla y sin GPU, y cambiar de toolkit sin tocar una palabra.
- **`campus-ui-desktop` sin dominio ni red** es lo que garantiza que la ventana no puede entrar en
  el Campus por su cuenta: solo pide órdenes a un programa y pinta lo que le contesten.

## `#![forbid(unsafe_code)]`

Los diez crates lo llevan en su raíz. No hay ninguna excepción, ningún `#[allow]` y ninguna
dependencia con código `unsafe` propio (`rmcp`, `tokio`, `serde`, `reqwest`, `eframe` y `keyring` lo
tienen internamente; eso es otra discusión y va en `SECURITY.md`). Los permisos de Windows, que es lo
que en otros sitios se resuelve con llamadas al sistema, se cierran aquí lanzando `icacls` con
`std::process::Command`.

El transporte HTTP añade cuatro dependencias transitivas que conviene tener dichas: `hyper`,
`rustls` y `webpki-roots` para hablar, y nada de `openssl` ni `native-tls`. El llavero añade la suya
por plataforma: `security-framework` en macOS, `windows-sys` en Windows y `dbus-secret-service` con
`linux-keyutils` en Linux, todas detrás de `cfg(target_os)`. La CI comprueba las dos mitades: que el
llavero y su backend estén, y que la pila TLS del sistema no esté.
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
| `service.py` (lecturas P1) | `campus-auth` | `lecturas` | 17 de las 34; el resto en `docs/HTTP-TRANSPORT.md` |
| `credentials.py`, `session_state.py` (contrato) | `campus-auth` | `credencial` | el contrato de credencial que pide el transporte HTTP |
| `credentials.py` | `campus-auth` | `almacen`, `archivo`, `cerrojo`, `llavero`, `permisos` | portado: dos almacenes, migración por marca de tiempo, llavero del sistema y política estricta |
| `session_state.py` | `campus-auth` | `generacion` | portado: contador durable más `nonce` |
| `session_auth.py` (almacenar, olvidar, revocar, `sesskey`) | `campus-auth` | `sesion` | portado en todo lo que no es HTTP |
| `session_auth.py` (validar contra Moodle) | `campus-auth` | `sesion::ValidarSesion` | la costura; la implementación es del transporte |
| `auth_flow.py` (ventana oficial, perfil aislado) | `campus-auth` | `flujo` | costura completa; el proveedor real sigue bloqueado |
| `auth_flow.py` (`safari_*`, exportador) | — | — | **fuera a propósito**: no se lee el navegador de nadie |
| `system_browser.py` | — | — | del adaptador inyectado, no de este crate |
| `private_file.py` | `campus-auth` | `archivo` | portado, con la escritura atómica de #34 |
| `settings.py` | `campus-auth` | `almacen::directorio_config` | parcial: la carpeta de configuración (`appauthor=False`) y las variables del almacén. Los timeouts, las raíces de subida y descarga, la caché pública y el canal y perfil de navegador siguen en Python |
| `disk_cache.py` | — | — | **fase 2**: no portado |
| `mcp_usc/server.py` (esquemas y despacho) | `campus-protocol` | `herramientas`, `despacho`, `registro`, `p1` | despacho por registro; 21 herramientas registradas, 4 anunciadas por el binario sintético || `mcp_usc/server.py` (resto de herramientas) | `campus-protocol` | — | ver `PARITY-LEDGER.md` |
| `mcp_usc/cli.py`, `diagnostics.py` | `campus-cli` | `ordenes` | parcial: `serve`, `manifest`, `call`, `doctor` |
| `confirmations.py` | `campus-writes` | `confirmacion`, `digesto` | portado, con digestos del oráculo |
| `activity_actions.py` | `campus-writes` | `acciones::finalizacion` | portado: dos pares `preview_*`/escritura |
| `contextual_actions.py` (eventos personales) | `campus-writes` | `acciones::calendario` | portado: dos pares `preview_*`/escritura |
| `contextual_actions.py` (foros, Choice), `service.py` (mensajería) | `campus-writes` | — | pendiente: lote 2 |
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

## Los módulos de `campus-auth`, uno a uno

El crate tiene veintiún módulos y una regla: los que tocan el exterior —el disco, el llavero del
sistema, la red, el reloj y el generador de azar— lo hacen detrás de una costura, y los demás
componen.

| Módulo | Qué es | Toca el exterior |
| --- | --- | --- |
| `almacen` | dónde va la credencial, con su política y su migración | sí: disco y llavero (inyectado) |
| `archivo` | escritura atómica y privada de un fichero | sí: disco |
| `llavero` | el llavero del sistema, por `keyring` | sí: `keyring` |
| `permisos` | `0600`/`0700` en Unix y el cierre de la ACL con `icacls` | sí: sistema de archivos y `icacls` |
| `cerrojo` | cerrojo entre procesos para los dos ficheros que se reescriben, con `confirmar_apartado`: un cerrojo abandonado se aparta y se confirma, y uno ajeno se devuelve sin borrarlo | sí: disco |
| `generacion` | contador más `nonce` de la sesión, durable | sí: disco |
| `sesion` | el estado, el consentimiento local, el cerrojo del estado y el contrato con el transporte | sí: el cerrojo `<config>/sesion.json.lock` |
| `flujo` | el acceso oficial interactivo, con las tres piezas inyectadas | no |
| `contrato` | el JSON de #40 que lee la interfaz | no |
| `motor` | el protocolo de líneas JSON de #51 y el documento de estado | no |
| `fuente` | la credencial que pide el transporte HTTP | no |
| `credencial` | de dónde sale esa credencial | no |
| `redaccion` | borra el valor de cualquier mensaje antes de que llegue a una persona | no |
| `secreto` | el tipo que no se imprime | no |
| `reloj` | el reloj inyectable | sí: la hora del sistema, si se usa el real |
| `azar` | bytes para nombres temporales | sí: el generador del sistema |
| `servicio` | la capa que sabe *cómo* se pide, sobre el transporte | no |
| `lecturas` | las 17 lecturas P1 sobre `servicio` | no |
| `http` | el transporte HTTP real, con su política de destinos | sí: red |
| `sin_credencial` | el transporte que contesta «no hay sesión» y no toca nada | no |
| `sintetico` | el transporte de fixtures | no |

`campus-auth` no depende de `rmcp`, y por eso `campus-motor` puede hablar su protocolo sin arrastrar
el SDK: el binario de la ventana enlaza el crate de autenticación, no el servidor MCP.
## Dónde no se toca nada

- `rust/parity-harness/` es de la rama `rust/parity-harness`, con su propio workspace. Este
  workspace la **excluye** (`exclude = ["parity-harness"]`) para no reclamar sus miembros.
- El paquete Python no se modifica: ni `core/`, ni `mcp/`, ni `src/`, ni `constraints.txt`. Los
  scripts de `rust/tools/python-oracle/` solo lo leen.
- El workspace gana **una** dependencia externa en la fase 2 (`reqwest`), con su delta en
  `docs/HTTP-TRANSPORT.md`. Nada más de `Cargo.toml` cambia de versión.
- El empaquetado de las otras ramas (`DISTRIBUCION.md`, `instalar.*`, `.github/workflows/publicar.yml`)
  queda como está. El workflow de Rust es un fichero nuevo (`rust.yml`) que no toca al de Python.
