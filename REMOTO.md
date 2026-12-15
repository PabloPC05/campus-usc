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
| Transporte MCP | `mcp_usc.http_app`, `mcp_usc.server` | `/mcp` exige `Authorization: Bearer` y responde 503 si no hay token configurado; 8 herramientas; escrituras solo con `MCP_USC_ALLOW_WRITES` en proceso persistente |

Hoy el transporte es **de un solo proceso**: las confirmaciones viven en memoria, y por eso una
plataforma serverless no puede ofrecer escrituras. Cualquier diseño remoto parte de ese límite.

## 2. Las ocho líneas: interfaz, dependencia y puerta

`gate` es lo que falta para integrar código de esa línea; sin `gate` cumplido no entra en #13.

| # | Línea | Interfaz que consume | Depende de | Gate |
|---|---|---|---|---|
| 1 | Acceso delegado USC | `session_state` + el contrato de login (§3.1) | — | un mecanismo autorizado y documentado; hoy **no existe** (§3.5, `ACCESO-DELEGADO.md`) |
| 2 | Aislamiento multiusuario y OAuth | §1 completo + token por cuenta | 1 | auditoría de §3.4 y prueba «ningún camino lee una credencial de la petición» |
| 3 | Infraestructura y coste | ninguna de código; mide §1 y el ASGI | 1, 2 | modelo de coste ≤ 5 EUR/mes verificado, sin contratar |
| 4 | Escrituras seguras | `student_action` + `confirmations` + `store.publish` | 1, 2 | §3.3 con previsualización y token de un uso probados en simulado |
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

### 3.5 Proveedor simulado (línea 1 → agente remoto 2)

Definido en **`ACCESO-DELEGADO.md`** (rama `docs/acceso-delegado`), con las fuentes de la
investigación. Resumen de lo que obliga:

- **`ProveedorDelegado`**: `catalogo()` sin red, `autorizar/canjear/renovar/revocar/introspeccionar`
  y `leer/previsualizar/aplicar`. Los nombres de operación son los del catálogo del motor.
- **Scopes** derivados del catálogo real, no inventados: categoría × acceso, con
  `escritura.destructiva` **aparte**, y confirmación por operación (espejo de `ActionConfirmationStore`).
- **Cifras reales de la documentación 5.3**: access 1 h, refresh 1 mes, secreto 1 año, token personal
  de 7 días a 1 año. El simulado usa esas, no otras inventadas.
- **Once errores tipados** con el mismo `code` en CLI, MCP y remoto, y **ocho invariantes** con prueba
  propia (sin contraseña, sin cookie, revocar corta la siguiente llamada, renovar no amplía scopes,
  destructiva con confirmación, aislamiento, registros sin contenido, todo sintético y sin red).
- **Prohibido**: *client credentials* (actúa como administrador del sitio, lo dice la propia
  documentación de Moodle), ROPC, *device code* como atajo y cualquier exportación de sesión.

Lo que la investigación deja claro y conviene no olvidar al planificar: la REST API nueva de Moodle
solo cubre **una parte** del producto en 5.3, así que «paridad completa» por esa vía **no existe
todavía ni en teoría**; la vía con cobertura real es el servicio web clásico, que exige que el sitio
lo habilite. Ambas cosas están en `ACCESO-DELEGADO.md` §2.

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
| #20 | `fe00841` | borrador, **rebasado sobre esta base** y sin conflictos; CI lanzado | revisión y CI verde |
| #21 | `28b3cda` | borrador | revisión; es documentación de la vía móvil |
| #22 | `c033a60` | borrador | revisión; documentación de la línea 1 y contrato del proveedor simulado (`ACCESO-DELEGADO.md`) |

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
| R1 | mecanismo autorizado de acceso a Moodle | línea 1 | **bloqueada**: sin él no hay remoto privado. Investigación cerrada y contrato simulado listo en `ACCESO-DELEGADO.md` (§3.5) |
| R2 | contrato `auth_flow` (§3.1) | #20 | en revisión |
| R3 | superficie de lectura remota (§3.2) | #18 | en revisión |
| R4 | escrituras con confirmación (§3.3) | línea 4 | diseño |
| R5 | prueba de la propiedad «sin credenciales en la petición» (§3.4) | línea 2 | diseño |
| R6 | modelo de coste ≤ 5 EUR/mes | línea 3 | diseño |
| R7 | distribución por plataforma (5 y 6) | líneas 5, 6 | bloqueada por R1 |
| R8 | informe de auditoría independiente | línea 8 | pendiente |

Cualquier agente que cierre una de estas interfaces lo anota aquí en su PR y avisa a los demás en
el cuerpo: este documento es el contrato, y cambiarlo sin decirlo rompe a quien lo consume.
