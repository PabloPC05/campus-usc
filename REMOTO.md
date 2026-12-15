# Interfaces y dependencias del acceso remoto (coordinación)

Documento de **coordinación entre agentes**, no de producto: el «por qué» y el presupuesto están en
[`ROADMAP.md`](ROADMAP.md) (PR #15, commit `3ccd1dd`), y lo que hay desplegado es nada. Aquí se fija
únicamente **qué interfaz consume cada línea de trabajo**, **de qué depende** y **qué falta para que
su PR pueda integrarse** en `integration/campus-feature-batch` (PR #13).

Nada de esto se ha publicado, desplegado ni contratado, y ninguna prueba de este repositorio usa
cuentas reales: proveedor simulado y fixtures sintéticas.

## 1. La base que ya existe (y no se duplica)

Todo lo remoto consume esto; ninguna línea reimplementa motor, caché ni formato de respuesta.

| Qué | Dónde | Contrato |
|---|---|---|
| Servicio y cliente del Campus | `campus_usc_core.service.UscService`, `campus_usc_core.campus` | métodos por página, sin estado global; `AuthenticationRequired` con `code`/`action` |
| Resultado por fuente | [`sources.Result`](src/campus_usc/sources.py) y `sources.metadata` | `ok`, `age`, `truncated`, `refreshing`, `error`, `identity` |
| Sobre JSON uniforme | [`views.emit_json`](src/campus_usc/views/__init__.py), `--meta`/`--fresco` | `{ "meta": …, "datos": … }`; `datos` es exactamente lo de `--json` a secas |
| Caché por cuenta | [`store`](src/campus_usc/store.py) | `account_dir()`, `identity()`, `current_scope()`, `publish(operation, …)` |
| Generación de sesión | `campus_usc_core.session_state` | `generation()`, `bump()`, `changed_since()`; fichero, sin caché de `(mtime, size)` |
| Escrituras con confirmación | `campus_usc_core.confirmations.ActionConfirmationStore` | token de un solo uso ligado a `action` + `payload` (300 s, en memoria) |
| Acción genérica del alumno | `UscService.student_action(function, arguments, confirmation_token)` | lista cerrada `GENERIC_ACTIONS`; argumentos validados y ligados a la cuenta |
| Lectura pública de `usc.gal` | `campus_usc_core.public_web.PublicUscClient` | solo lectura, anónima, sin sesión |
| Distribución verificable | [`artefactos`](src/campus_usc/artefactos.py), [`upgrade`](src/campus_usc/upgrade.py) | versión exacta + manifiesto + `SHA256SUMS`; nada desde `main` |
| Transporte MCP local | `mcp_usc.http_app`, `mcp_usc.server` | `/mcp` exige `Authorization: Bearer` y responde 503 si no hay token configurado; 8 herramientas; escrituras solo con `MCP_USC_ALLOW_WRITES` en proceso persistente |
| Transporte MCP **remoto** | [`remote/src/campus_usc_remote`](remote/) | Streamable HTTP con el SDK oficial, OAuth propio del conector, identidad por `(proveedor, principal)` y estado transaccional; ver [`remote/README.md`](remote/README.md) |

Los dos transportes son procesos distintos y con identidades distintas: el local usa la sesión de
la máquina, el remoto **no puede** tenerla (se niega a arrancar en un host con credenciales del
Campus). Lo que comparten es el catálogo de formas normalizadas del motor, no un segundo cliente
de Moodle.

El estado remoto es **de un solo nodo** —memoria o SQLite—, con transacciones y expiración. Las
confirmaciones y las aprobaciones viven ahí, así que una plataforma serverless sigue sin poder
ofrecer escrituras, y no se promete multiinstancia: `state.describe()` dice `instancias: 1`.

## 2. Las ocho líneas: interfaz, dependencia y puerta

`gate` es lo que falta para integrar código de esa línea; sin `gate` cumplido no entra en #13.

| # | Línea | Interfaz que consume | Depende de | Gate |
|---|---|---|---|---|
| 1 | Acceso delegado USC | `session_state` + el contrato de login (§3.1) | — | un mecanismo autorizado y documentado; hoy **no existe** |
| 2 | Aislamiento multiusuario y OAuth | §1 completo + token por cuenta | 1 | **prototipado** en `remote/` (§5): auditoría de §3.4 y prueba «ningún camino lee una credencial de la petición», ambas ya presentes; sigue sin acceso real porque 1 está bloqueada |
| 3 | Infraestructura y coste | ninguna de código; mide §1 y el ASGI | 1, 2 | modelo de coste ≤ 5 EUR/mes verificado, sin contratar |
| 4 | Escrituras seguras | `student_action` + `confirmations` + `store.publish` | 1, 2 | **prototipado** en `remote/` con aprobación humana fuera del alcance del modelo, CAS y idempotencia con adjuntos (§5); falta la revisión independiente y el acceso real |
| 5 | Distribución ChatGPT | superficie pública + §3.2 | 2, 3 | términos y revisión de plataforma; instalación por cuenta y plan |
| 6 | Distribución Claude | superficie pública + §3.2 + metadatos del conector | 2, 3 | publicación compatible revisada; nunca presentar el OAuth del conector como autorización Moodle |
| 7 | Onboarding móvil | distribución de 5/6 + `ACCESO-MOVIL.md` | 5, 6 | criterio de la hoja de ruta: iPhone/iPad sin ordenador encendido |
| 8 | Auditoría independiente | todas las anteriores | 1–7 | informe reproducible; cierra esta tabla |

Presupuesto: objetivo **5 EUR/mes**, hosting estático gratis y Workers Paid solo si se justifica.
No se contrata ni se despliega desde este repositorio.

## 3. Interfaces que hay que cerrar (lo que se pide a cada agente)

### 3.1 Login (`auth_flow`, hoy en el CLI y el MCP)

Borrador en **#20** (`feat/auth-unificada`, `97b6ea4`, en revisión). La forma que el resto da por
hecha, y que no debe cambiar sin avisar a 1, 2, 4 y 7:

- `capabilities()` sin red: `window`, `system_browser`, `bundled_browser`, `screen`,
  `safari_exporter`/`safari_allowed`, `profile_remembers`, `silent_retry_pending`,
  `window_unavailable` (`no_browser`/`no_screen`), `methods`, `session`;
- `log_in(options) -> LoginResult` con `method`, identidad, `generation`, `credential`, `renewed`,
  `headless`, y `as_dict()` ya en JSON;
- `renew()`, `import_cookie()` y `log_out()` con la misma forma; fallos con `code` estable;
- cancelación cooperativa (`Event.is_set`), `headless` explícito y Safari solo con opt-in;
- ningún secreto en el resultado ni en los mensajes.

Mientras #20 no esté integrado, el orden de intentos vive en el CLI y el MCP tiene el suyo: es la
duplicación que esta interfaz elimina.

### 3.2 Superficie de lectura (paridad MCP)

Borrador en **#18** (`feat/mcp-paridad`, `c5ab8f2`, en revisión) y diseño en **#16**
(`design/mcp-remoto`, `9c9e6e7`). Regla: las herramientas nuevas son envoltorios finos sobre
`sources`/`UscService`, con el sobre de §1 y `truncated`/`error` explícitos. No se envuelve la CLI
ni se añade scraping propio.

### 3.3 Escrituras

Orden obligatorio, igual en CLI, MCP y remoto:

1. **previsualizar** (resuelve objeto, propietario, curso y alcance exactos);
2. **confirmar**: `ActionConfirmationStore.issue(action, payload)` devuelve el token de un uso;
3. **aplicar**: `student_action(...)` con el token; se consume y no se reutiliza.

Se comprueba la generación de sesión antes de aplicar (`changed_since`), y la publicación va con
`store.publish(store.operation(), …)`: una respuesta de otra cuenta o de otra sesión no escribe.

### 3.4 Propiedad de seguridad del remoto

Ningún camino del servidor lee una credencial de la petición: ni cabecera con cookie o token de
Moodle, ni parámetro de sesión, `sesskey` o contraseña en ninguna herramienta. Es una propiedad del
código, con prueba propia (la de #16 la enuncia así, y no pretende ser un detector de cookies). Si
alguna línea necesita una credencial, la respuesta es **no**: se rediseña la línea.

## 4. Grafo de dependencias

```
1 acceso delegado ─┬─> 2 aislamiento/OAuth ─┬─> 4 escrituras ─┐
                   │                        ├─> 5 ChatGPT ────┤
                   │                        ├─> 6 Claude ─────┼─> 7 onboarding móvil
                   └────────────> 3 coste ──┘                 │
8 auditoría independiente valida 1–7 y puede bloquear cualquiera
```

Ninguna línea 2–7 puede integrar código antes de que 1 tenga mecanismo autorizado; 3 y 8 no
dependen de código nuevo, solo de lo que ya hay en §1.

## 5. Estado de los PR de la hoja de ruta (comprobado hoy)

| PR | Cabeza | Estado | Qué le falta para integrarse en #13 |
|---|---|---|---|
| #15 | `3ccd1dd` | abierto, listo | **integrado** en esta actualización (documentación) |
| #16 | `9c9e6e7` | borrador | prototipo remoto: **no se integra hasta la auditoría (8)** |
| #17 | `2e36e4d` | borrador | revisión; depende del contrato de login (§3.1) |
| #18 | `c5ab8f2` | borrador, **en conflicto**, CI en rojo en Windows 3.11/3.14: `test_the_file_is_readable_only_by_its_owner` compara modos POSIX (438 vs 384) | rebase sobre #13, ese test adaptado a Windows, CI verde y revisión |
| #19 | `e06e825` | borrador | revisión; no es prototipo remoto, pero no se integra sin ella |
| #20 | `97b6ea4` | borrador, **en conflicto**, sin CI (GitHub no lanza workflows con conflictos) | rebase, CI verde y revisión |
| #21 | `28b3cda` | borrador | revisión; es documentación de la vía móvil |
| #24 | `c752cbb` | borrador, REST `/v1/tools` | **consolidado** en `stabilize/remote-unified`: su OAuth, aislamiento y proveedor simulado, con el transporte MCP estándar en lugar del REST |
| #25 | `076547c` | borrador | **consolidado** con los hallazgos de auditoría cerrados: TOCTOU, adjuntos en la idempotencia, aprobación server-side, prefijo de permiso obligatorio y auditoría sin pérdida |
| #26 | `81d3ef4` | borrador | **no se integra su modo `engine`** (identidad sintética sobre el motor real). Su `connector.json` sí encaja con el gateway único; ver [`remote/CONECTORES.md`](remote/CONECTORES.md) |

Motivo del «no» a #18 y #20 en esta integración: son borradores **sin revisión**, en conflicto con
la base, y #18 tiene CI en rojo. Integrarlos hoy sería fusionar ~4.900 líneas sin puerta y sin
poder resolver `app.py`/`auth.py` con garantías. Condición de entrada, para las dos: rebase sobre el
head de #13, CI completo en verde, revisión aprobada y las suites de §6 ejecutadas en el rebase.

## 6. Qué ejecuta el que integre (no negociable)

- `pytest tests`, `pytest` en `mcp/` y `pytest modulos/horarios/tests`;
- `ruff check` y `ruff format --check` sobre `core/src mcp/src mcp/tests src tests modulos
  instalar.py ci benchmarks`;
- `benchmarks/rutas_calientes.py`, `ci/comprobar_dependencias_internas.py`,
  `ci/comprobar_reproducibilidad.py` y `ci/probar_instalacion.py`;
- fixtures sintéticas, red de Moodle bloqueada y ninguna cuenta real, tampoco en el remoto.

## 7. Registro de dependencias (para reclamar o cerrar)

| Id | Dependencia | Dueño | Estado |
|---|---|---|---|
| R1 | mecanismo autorizado de acceso a Moodle | línea 1 | **bloqueada**: sin él no hay remoto privado |
| R2 | contrato `auth_flow` (§3.1) | #20 | en revisión |
| R3 | superficie de lectura remota (§3.2) | #18 | en revisión |
| R4 | escrituras con confirmación (§3.3) | línea 4 | **prototipo con aprobación humana separada**; falta revisión independiente |
| R5 | prueba de la propiedad «sin credenciales en la petición» (§3.4) | línea 2 | **hecha**: firma del contrato, cabecera rechazada con 400 y argumento rechazado en cualquier profundidad |
| R6 | modelo de coste ≤ 5 EUR/mes | línea 3 | diseño |
| R7 | distribución por plataforma (5 y 6) | líneas 5, 6 | bloqueada por R1 |
| R8 | informe de auditoría independiente | línea 8 | pendiente |

Cualquier agente que cierre una de estas interfaces lo anota aquí en su PR y avisa a los demás en
el cuerpo: este documento es el contrato, y cambiarlo sin decirlo rompe a quien lo consume.

## 8. Estado de la consolidación remota (rama `stabilize/remote-unified`)

Lo que hay, comprobado en local con `pytest remote/tests` (**271 pruebas**) y `ruff` limpio. Las
246 de la consolidación más las 25 de la sexta revisión independiente
(`remote/REVISION-6.md`), que encontró cuatro defectos —los cuatro corregidos aquí— y dejó
constancia de lo que sí aguanta:

| Propiedad | Cómo se sostiene |
|---|---|
| Un solo gateway MCP | `mcp_server.py` monta Streamable HTTP con el SDK; el REST `/v1/tools` de #24 desaparece |
| Identidad por principal **y** proveedor | El sujeto del token es `proveedor/principal` y el registro resuelve el par, no el id |
| Sin credenciales del Campus | Contrato sin parámetros de credencial, 400 por cabecera, rechazo de argumentos con forma de credencial, y ningún import del motor real (prueba por AST **y**, desde la revisión 6, tampoco al servir una identidad sintética en caliente) |
| Sin modo `engine` | `config.reject_engine_environment`: el arranque falla con las variables de #26 o con `USC_MOODLE_*` en el entorno |
| Consentimiento que el modelo no puede fabricar | `/humano/entrar` exige una frase por principal configurada fuera del servidor; la aprobación la escribe `/humano/aprobar` (cookie + CSRF) y las rutas humanas rechazan el bearer con 400 |
| Sin TOCTOU | `provider.apply(expected_version=…)` compara e incrementa en la misma transacción, y el resultado se contrasta: el almacén debe mostrar **exactamente +1** sobre lo aprobado |
| Idempotencia que no miente | La clave cubre payload **y** adjuntos; un rechazo previo al proveedor la deja usable (**también** en el modo no verificable, que hasta la revisión 6 la envenenaba 24 h con `unknown` ante un `Conflict`) |
| Un «no» no es un «no sé» | Una negativa declarada del proveedor viaja como negativa en los dos modos y libera la reserva; sólo lo que significa «no hubo respuesta» responde `outcome: unknown` + `do_not_retry`, y la aprobación gastada se retira en vez de seguir anunciándose |
| Revocación completa | El token deja de valer en la llamada siguiente, la familia muere con el refresh reutilizado, y «salir de todas partes» borra además los códigos sin canjear, que son lo que todavía podía acuñar una familia nueva (una petición de consentimiento pendiente no se puede barrer: no nombra a nadie hasta que se responde) |
| Atomicidad sólo donde se demuestra | El modo atómico exige que el proveedor declare el almacén por el que muta (`state_store`) y que el almacén muestre exactamente una versión más; el modo no verificable exige `allow_unverified_writes` explícito y está documentado como no desplegable |
| Fallos con código y sin fuga | Un proveedor que se cae o una auditoría llena responden `writes_not_available`; lo que escape al despacho responde `internal_error`; nunca viaja el mensaje interno, y la fila de auditoría entra en la misma transacción que la escritura |
| Logs sin credenciales | Redacción por fábrica global de registros: tokens con prefijo, `Bearer`, parámetros con nombre —incluida la confirmación de escritura— y el **sobre** de la confirmación por su forma (`eyJ…`), que es lo que el SDK deja en DEBUG con el `tools/call` entero |
| Límites que no se vuelven contra quien aprueba | **Sin bloqueo de intentos** (medido: los dos intentos de límite negaban la aprobación al dueño 357 de 360 veces), contador de fallos acotado, tope de 200 sesiones por principal, topos de auditoría **e** idempotencia por principal, 1 MiB de cuerpo en `/mcp` y 64 KiB en `/revoke`, página de entrada sin directorio |
| Estado honesto | Una interfaz transaccional con expiración; memoria o SQLite de un nodo; `instancias: 1`; y la serialización de un `check` con su acción medida con **dos procesos** sobre el mismo fichero |

Lo que **no** está hecho, y no se finge: no hay despliegue, no hay dominio, no hay acceso real
(R1 sigue bloqueada), no hay multiinstancia —ni se simula: dos máquinas sobre el mismo SQLite no
es un caso soportado— y el consentimiento sigue siendo una identidad ficticia elegida de una
lista, que es la costura que un despliegue real sustituye. Nada de esto certifica producción: la
revisión 6 es independiente del código que revisa, no de la institución.

