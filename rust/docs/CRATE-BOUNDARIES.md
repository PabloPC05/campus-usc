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
| `campus-auth` | `campus-core`, `serde_json`, `thiserror`, `keyring` | `rmcp`, `campus-protocol`, `tokio`, cualquier crate de red | el trait `TransporteCampus`, el transporte sintético, la capa que sabe *cómo* se pide (paginación, clasificaciones, envoltorio de lectura), la sesión y su credencial |
| `campus-protocol` | `campus-core`, `campus-auth`, `serde_json`, `rust_decimal`, `thiserror` | `rmcp`, `tokio` | las cuatro entradas de `tools/list`, el despacho y los mensajes de error del cable |
| `campus-ui` | `serde_json` | todo lo demás | bloques y filas para pintar una respuesta; es la costura de la futura ventana |
| `campus-cli` | los cuatro anteriores, `rmcp`, `tokio`, `serde_json` | — | los dos binarios: `campus-mcp-rs` (adaptador `rmcp`, órdenes `serve`, `manifest`, `call`, `doctor`) y `campus-motor` (protocolo de líneas JSON de #51), más el reloj inyectable |

La dependencia nueva de `campus-auth` es `keyring = "=3.6.3"`, declarada en el workspace con
`default-features = false` y un backend por plataforma. No es una crate de red: no abre sockets ni
cifra tráfico. Lo que entra detrás de ella está en [`SECURITY.md`](SECURITY.md), y el detalle de por
qué cada feature es la que es, en [`AUTH-SESION.md`](AUTH-SESION.md).

Sobre el recuento: la tabla de arriba cuenta **declaraciones por crate**, que son **catorce entradas
externas** —lo que cuenta la CI—. Como paquetes distintos son **ocho**, porque `serde_json` aparece
en cuatro crates, `rust_decimal` en dos y `thiserror` en dos.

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
dependencia con código `unsafe` propio (`rmcp`, `tokio`, `serde` y `keyring` lo tienen internamente;
eso es otra discusión y va en `SECURITY.md`). Los permisos de Windows, que es lo que en otros sitios
se resuelve con llamadas al sistema, se cierran aquí lanzando `icacls` con `std::process::Command`.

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
| `campus.py` (cliente REST real) | `campus-auth` | — | **fase 2**: necesita token y sesión; es la rama `rust/academic-http` (#47) |
| `credentials.py` | `campus-auth` | `almacen`, `archivo`, `cerrojo`, `llavero`, `permisos` | portado: dos almacenes, migración por marca de tiempo, llavero del sistema |
| `session_state.py` | `campus-auth` | `generacion` | portado |
| `session_auth.py` (almacenar, olvidar, revocar, `sesskey`) | `campus-auth` | `sesion` | portado en todo lo que no es HTTP |
| `session_auth.py` (validar contra Moodle) | — | — | **fuera**: es HTTP, y es del transporte |
| `auth_flow.py` (ventana oficial, perfil aislado) | `campus-auth` | `flujo` | costura completa; el proveedor real sigue bloqueado |
| `auth_flow.py` (`safari_*`, exportador) | — | — | **fuera a propósito**: no se lee el navegador de nadie |
| `system_browser.py` | — | — | del adaptador inyectado, no de este crate |
| `private_file.py` | `campus-auth` | `archivo` | portado, con la escritura atómica de #34 |
| `settings.py` | `campus-auth` | `almacen::directorio_config` | parcial: la carpeta de configuración (`appauthor=False`) y las variables del almacén. Los timeouts, las raíces de subida y descarga, la caché pública y el canal y perfil de navegador siguen en Python |
| `disk_cache.py` | — | — | **fase 2**: no portado |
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
| `mcp_usc/http_app.py` (transporte HTTP) | — | — | no entra en el piloto |

Las cinco fases están ordenadas en `MIGRATION-PRIORITIES.md`.

## Los módulos de `campus-auth`, uno a uno

El crate tiene dieciséis módulos y una regla: los que tocan el exterior —el disco, el llavero del
sistema, el reloj y el generador de azar— lo hacen detrás de una costura, y los demás componen.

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
| `secreto` | el tipo que no se imprime | no |
| `reloj` | el reloj inyectable | sí: la hora del sistema, si se usa el real |
| `azar` | bytes para nombres temporales | sí: el generador del sistema |
| `servicio` | la capa que sabe *cómo* se pide, sobre el transporte | no |
| `sintetico` | el transporte de fixtures | no |

`campus-auth` no depende de red ni de `rmcp`, y por eso `campus-motor` puede hablar su protocolo sin
arrastrar el SDK: el binario de la ventana enlaza el crate de autenticación, no el servidor MCP.

## Dónde no se toca nada

- `rust/parity-harness/` es de la rama `rust/parity-harness`, con su propio workspace. Este
  workspace la **excluye** (`exclude = ["parity-harness"]`) para no reclamar sus miembros.
- El paquete Python no se modifica: ni `core/`, ni `mcp/`, ni `src/`, ni `constraints.txt`.
- El empaquetado de las otras ramas (`DISTRIBUCION.md`, `instalar.*`, `.github/workflows/publicar.yml`)
  queda como está. El workflow de Rust es un fichero nuevo (`rust.yml`) que no toca al de Python.
