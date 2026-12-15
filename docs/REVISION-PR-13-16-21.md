# Revisión de seguridad de los PR #13 y #16–#21

Revisión por diff y por ejecución local, sobre `ac71691` con el arnés de
`mcp/tests/seguridad`. Sin editar ramas ajenas, sin fusionar, sin desplegar y sin tocar el
Campus real. Severidades: **crítico** (publicar así es un incidente), **alto** (bloquea
publicación), **medio** (hay que cerrarlo antes de la beta), **bajo** (conviene), **info**.

Contexto útil: #13 (`integration/campus-feature-batch`, `f6ff8fe`) va por delante de la base
`ac71691` **sólo en documentación** (`REMOTO.md`, `ROADMAP.md`, `CHANGELOG.md`); el código que
prueba este arnés es exactamente su cabeza.

## #13 — Integración de #3–#12, #14 y #15

Es la base del arnés: 74 pruebas de seguridad en verde contra su código.

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F13-1 | medio | Un solo bearer para todo el despliegue: no identifica personas. Aísla la credencial por petición, no el token. Cualquiera con el bearer puede actuar como cualquier alumno cuya credencial conozca o adivine. Correcto para «mi servidor», insuficiente para multiusuario. |
| F13-2 | medio | `http_app` no limita peticiones no autenticadas: un bucle de 401 es gratis para el atacante y factura para el despliegue. `test_autorizacion.py` verifica que no hay cuota. |
| F13-3 | bajo | Los `resource_token` no están ligados a la cuenta que los recibió (AM-10). Con credencial válida para ese curso, otra cuenta puede usarlos; y si el token acaba en un registro, cualquiera. |
| F13-4 | info | `enable_dns_rebinding_protection=False` con justificación escrita (el bearer es la frontera). Aceptado, pero conviene que un proxy delante no confíe en `Host`. |

**Reproducir F13-2:**

```bash
cd mcp && ../.venv/bin/python -m pytest tests/seguridad/test_autorizacion.py -q
# y en un servidor real: for i in $(seq 1 500); do curl -s -o /dev/null -w '%{http_code}\n' \
#   https://<host>/mcp; done   # 500 respuestas 401, ninguna cuota
```

## #16 — `design/mcp-remoto` (MCP remoto móvil primero)

Buen trabajo de diseño: tokens por cuenta guardados como digest, revocación inmediata,
cuotas por cuenta, cabeceras de credencial **rechazadas** con 400 (no ignoradas), metadatos
RFC 9728 sin `authorization_servers` (no finge que el OAuth autoriza el Campus) y pruebas
propias. Hallazgos:

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F16-1 | alto (diseño) | `build_prototype_server()` publica **toda** la superficie de solo lectura y liga una sesión Moodle por cuenta en el servidor (`bind_request_credentials(..., moodle_session=account.credential)`). Es justo la arquitectura que `MCP_REMOTO.md` declara inaceptable y que `public_deployment.py` evita. Vale como prototipo con credenciales sintéticas; **no** puede ser la plantilla de producción. La vía publicable es la lista blanca `PUBLIC_TOOLS` (sólo `usc.gal`). |
| F16-2 | medio | `AccountRegistry.account_for_credential()` identifica la cuenta por búsqueda inversa con `==` y `create(credential=…)` permite duplicados: dos cuentas con la misma credencial hacen que `whoami` atribuya a la primera. Rechazar credenciales repetidas. |
| F16-3 | medio | La cuota se gasta **después** de validar el token: sin token no hay límite (mismo problema que F13-2, agravado porque este prototipo se piensa para un plan de 5 EUR). |
| F16-4 | bajo | `/healthz` publica el número de cuentas registradas. Innecesario en un endpoint público. |
| F16-5 | bajo | `_revoked` y `RateLimits._requests/_calls` crecen sin poda: con cuentas de larga vida, memoria. |
| F16-6 | bajo | `build_public_server()` hereda `_resource_manager` y `_prompt_manager` del servidor local: hoy son textos locales inofensivos, pero un recurso futuro que leyera el Campus se publicaría sin revisión. Lista blanca también para recursos. |
| F16-7 | info | Búsqueda de token por digest en un diccionario (no tiempo constante). Con 256 bits aleatorios no hay oráculo útil. |

**Reproducir F16-2** (código de la rama, sin red):

```python
from mcp_usc.remote_prototype import AccountRegistry
r = AccountRegistry()
r.create("ada", credential="misma-credencial")
r.create("bruno", credential="misma-credencial")
assert r.account_for_credential("misma-credencial").id == "ada"  # bruno queda inalcanzable
```

## #17 — `feat/mcpb-desktop` (MCPB de escritorio y exportación en iOS/iPadOS)

Prototipos en `prototipos/`, con workflow propio en tres sistemas y `permissions: contents:
read`.

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F17-1 | medio | `campus_export` filtra secretos con `detectar_secretos()` **heurístico** antes de entregar la carga al asistente: un token con formato inesperado pasa. La lista de patrones debe estar probada con ejemplos reales (cookie `MoodleSession`, `wstoken`, `Bearer`) y la pantalla debe decir que el contenido sale del dispositivo. |
| F17-2 | bajo | La carga exportada es un JSON con texto limpio de hasta 600 000 caracteres: es el punto exacto donde el material deja el móvil. Falta una confirmación explícita por archivo y un aviso de que se enviará al proveedor del modelo. |
| F17-3 | info | Los prototipos no tocan la sesión (comprobado en `mensajes.py`/`carga.py`: ninguna mención a cookies ni tokens). El workflow no publica artefactos. |

## #18 — `feat/mcp-paridad` (herramientas de paridad)

Herramientas nuevas: `search_campus_content`, `list_campus_changes`,
`preview_save_campus_snapshot` + `save_campus_snapshot`, `simulate_grade`,
`export_calendar_ics`.

| ID | Sev. | Hallazgo | Verificación |
| --- | --- | --- | --- |
| F18-1 | info | `save_campus_snapshot` es la única escritura nueva y es **local**: exige `preview_*`, consume token ligado a `{days, max_courses, scope}`, comprueba la cuenta antes (`change_history.scope_for`) y escribe con `0600` en carpeta `0700`. Correcto. | Lectura de `server.py:1618` y `change_history.py:86` |
| F18-2 | bajo | `search_campus_content` devuelve fragmentos de material: hay que exigir `content_is_untrusted` y tope de longitud por acierto, como el resto. | Revisar `_hit_payload` |
| F18-3 | bajo | Estas herramientas deben entrar en el arnés (`mcp/tests/seguridad`) antes de publicar: hoy ninguna prueba de seguridad las llama. | — |

## #19 — `feat/web-presentacion` (web estática)

Buenas noticias: `web/sitio` no carga scripts de terceros, ni analítica, ni formularios que
envíen datos; `lista.js` es local (`localStorage`), y `sw.js` sólo precachea páginas
estáticas.

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F19-1 | medio | `descargas/index.html` publica `curl … raw.githubusercontent.com/…/main/instalar.sh \| sh` e `irm …/main/instalar.ps1 \| iex`. Es ejecución de lo que haya en `main` en ese momento: sin versión, sin hash, sin firma. Debe apuntar a un artefacto de release verificado (la maquinaria de #12 ya existe). |
| F19-2 | bajo | No hay CSP (ni `meta http-equiv` ni cabeceras; GitHub Pages no permite cabeceras). Con un service worker y contenido propio el riesgo es acotado, pero un `meta` con `default-src 'self'` es barato. |
| F19-3 | bajo | `lista.js` guarda texto libre en `localStorage` sin cifrar: si alguien pega ahí su cookie de sesión, queda en el navegador y en cualquier copia de seguridad. Aviso explícito en la página y nunca sugerir pegar credenciales. |
| F19-4 | info | `web/herramientas/comprobar_sitio.py` comprueba afirmaciones del sitio: buena idea; conviene que falle también por enlaces de descarga sin hash. |

## #20 — `feat/auth-unificada` (autenticación única)

La rama más sensible y, por lo leído, bien resuelta: la sesión de Safari es opt-in
(`options.safari` o `CAMPUS_SESION_SAFARI`), `CAMPUS_SIN_SAFARI=1` manda, el login real
ocurre en ventana aislada contra la página oficial (MFA incluido), no se guarda contraseña,
y cada login mueve la generación de sesión. `LoginResult.credential` es la **ubicación** del
secreto (llavero/fichero), no el secreto.

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F20-1 | bajo | `CAMPUS_SESION_SAFARI=1` como consentimiento permanente es más débil que un flag por ejecución: cualquier script con el entorno del usuario activa la lectura de cookies del navegador personal. Mantener la variable, pero exigir también intención explícita en la primera vez y decirlo en el estado. |
| F20-2 | bajo | Nada en el diff registra la cookie (grep de `logger`/`print`/`debug` en `auth_flow.py`: vacío), pero conviene una prueba que lo fije: un `caplog` que falle si aparece la sesión. |
| F20-3 | info | `mcp-usc session import` acepta una sesión pegada: correcto en el equipo propio; debe seguir rechazándose en un despliegue remoto (ya ocurre en #16). |

## #21 — `docs/acceso-movil` (límites del móvil)

Sólo documentación, y honesta: `MoodleSession` es `HttpOnly`, una web no puede leerla, un
login no se automatiza desde una página, y lo que no se ha verificado en un iPhone real está
marcado como pendiente.

| ID | Sev. | Hallazgo |
| --- | --- | --- |
| F21-1 | info | Sin hallazgos de seguridad en el texto. Recordatorio para la beta: la PWA nunca debe presentar el OAuth del conector como acceso al Campus (ya está escrito; que también esté en la pantalla). |

## Bloqueadores de publicación (resumen)

Los mismos de `docs/SEGURIDAD-MCP-REMOTO.md` §7, con lo que toca a estas ramas:

1. **PB-1** autorización de la USC — sin ella no hay acceso remoto al Campus, sólo al
   dispositivo del alumno.
2. **PB-2** ninguna sesión custodiada: F16-1 no puede llegar a producción.
3. **PB-3** arnés integrado y verde en la cabeza publicada.
4. **PB-7** límites por cuenta **y** globales: F13-2 y F16-3.
5. **PB-9** distribución verificable: F19-1.
6. **PB-12** revisión externa. Este informe es el punto de partida.
