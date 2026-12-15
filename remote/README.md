# Prototipo multiusuario del MCP remoto (fase 7)

Base de prototipo para un servicio remoto que atienda a **varios estudiantes a la vez** sin
custodiar nada suyo: OAuth estándar del conector, separación estricta por principal, y un
contrato de proveedor que **no tiene por dónde** pedir una credencial universitaria.

Esto no es la fase 7 terminada. Es la parte que se puede construir y probar hoy, con datos
ficticios, mientras el acceso real sigue bloqueado por los motivos de
[`MCP_REMOTO.md`](../../MCP_REMOTO.md) (PR #16): la única credencial que existe para el Campus es
una cookie de sesión que necesita a una persona delante y que este proyecto no va a centralizar.

## Lo que hay, en una tabla

| Pieza | Fichero | Qué garantiza |
|---|---|---|
| Contrato de proveedor | [`contract.py`](src/campus_usc_remote/contract.py) | Lectura y escritura separadas; ninguna firma acepta sesión, cookie, token ni contraseña |
| Proveedor simulado | [`simulated.py`](src/campus_usc_remote/simulated.py) | Datos ficticios, filtrados por principal, sin red y sin Moodle |
| Registro y caché | [`isolation.py`](src/campus_usc_remote/isolation.py) | Principal desconocido → error; la caché se namespacea por principal y audiencia o falla |
| Almacén de concesiones | [`store.py`](src/campus_usc_remote/store.py) | Códigos y tokens guardados **solo** como SHA-256; un solo uso; familias que mueren juntas |
| Servidor de autorización | [`oauth.py`](src/campus_usc_remote/oauth.py) | PKCE S256, audiencia (RFC 8707), scopes cerrados, expiración, rotación y revocación |
| Costura de identidad | [`identity.py`](src/campus_usc_remote/identity.py) | Único punto que un despliegue real debe sustituir; aquí son estudiantes inventados |
| Verificación de tokens | [`tokens.py`](src/campus_usc_remote/tokens.py) | Falla cerrado y no distingue motivos en la respuesta |
| Aplicación ASGI | [`app.py`](src/campus_usc_remote/app.py) | Endpoints OAuth, consentimiento sin scripts y puerta de solo lectura |

Los endpoints OAuth (metadatos RFC 8414, `/authorize`, `/token`, registro RFC 7591 y revocación
RFC 7009) los sirve la librería mantenida `mcp`, que ya es dependencia del servidor local. Aquí
está el *provider* que hay detrás, no una segunda implementación del protocolo.

## El contrato, en una frase

`ReadProvider` recibe el `Principal` y devuelve **sus** datos o un error; `WriteProvider`
recibe un `WriteIntent` ya aceptado por la política. Ni un método de ninguno de los dos tiene un
parámetro llamado `session`, `cookie`, `token`, `password` o `sesskey`, y una prueba recorre
todas las firmas para que siga siendo verdad. La propiedad que se sostiene no es «filtramos
cabeceras raras»: es que **no hay ningún camino por el que una credencial del Campus entre en
este proceso**.

## Coordinación con las otras piezas

Cada rama toca sus ficheros; esta no edita las demás y las demás no necesitan editar estas.

| Trabajo | Dónde vive | Relación con este prototipo |
|---|---|---|
| **Escrituras** (agente de escrituras) | `remote/src/campus_usc_remote/writes.py`, sus pruebas | Implementa `WriteProvider` y se pasa en `create_app(writes=...)`. La política (scope `campus.escritura`, confirmación de un solo uso, sin Moodle) se queda aquí y no cambia |
| Diseño y bloqueador | `MCP_REMOTO.md` (PR #16) | Este trabajo implementa su punto 3 sin reabrir sus decisiones |
| Transporte MCP del conector | paquetes de #17–#19 | Se apoyan en `Gateway.dispatch(principal, scopes, tool, arguments)`; aquí no hay un segundo MCP |
| Login de fase 2 | `campus_usc_core.auth_flow` (PR #20) | No se consume: este prototipo no abre navegador ni sesión |
| Móvil | `ACCESO-MOVIL.md` (PR #21) | Nada de esto exige un ordenador encendido, y nada promete leer el Campus |

Lo único que este paquete comparte con el resto son los tipos normalizados del motor
(`campus_usc_core.domain`): el proveedor simulado devuelve la forma que el motor ya devuelve, en
vez de un modelo paralelo.

## Qué se prueba, y con qué

Todo con datos ficticios y en proceso: `pytest` dentro de `remote/` — **126 pruebas**.

| Prueba | Qué intenta romper |
|---|---|
| `test_contract.py` | Que alguien añada un parámetro de credencial o un método sin principal |
| `test_config.py` | Arrancar con HTTP fuera de loopback, sin audiencia, con scopes inventados o sin identidad |
| `test_oauth_flow.py` | PKCE ausente o incorrecta, cliente no registrado, scope no concedido, código reutilizado |
| `test_audience.py` | Usar un token emitido para otra audiencia (y el token sin `resource`) |
| `test_expiration.py` | Access y refresh caducados; reloj que avanza |
| `test_revocation.py` | Revocar y seguir entrando; revocar el refresh y que el access siga vivo; rotación reutilizada |
| `test_isolation.py` | Dos principales, tokens cruzados, curso de otro, caché compartida |
| `test_concurrency.py` | Peticiones intercaladas de dos principales y canje simultáneo del mismo código |
| `test_sensitive_logs.py` | Que un token, un código o un secreto de cliente acabe en un log, también desde un logger hijo, y en `repr()` de los objetos |
| `test_gateway.py` | Herramientas desconocidas, escrituras (incluido un intento de colar una sesión como argumento), cabeceras de sesión del Campus, `Infinity` en los números |

## Lo que cambió tras una revisión independiente

Se pidió a un revisor aparte que intentara refutar estas propiedades con código, no con prosa.
Aguantaron el aislamiento, PKCE, audiencia, rotación, revocación y el gate de escritura. Lo que
no aguantó está corregido aquí, con su prueba:

* **La redacción de secretos no se aplicaba.** `addFilter` en `logging.getLogger("campus_usc_remote")`
  no ve los registros de `campus_usc_remote.app` ni `…tokens`: Python aplica filtros en el logger
  emisor y en los handlers, nunca en los ancestros. Ahora se instala una *factoría de registros*
  (`logging.setLogRecordFactory`), que reescribe cada registro al crearse. Además la regla cubre
  JSON entrecomillado (`"access_token": "…"`), `Cookie:`, `sesskey`, `x-usc-moodle-session` y un
  token suelto `ars_…`.
* **El POST de consentimiento no tenía defensa cross-site.** Se rechaza `Sec-Fetch-Site:
  cross-site` y un `Origin` que no sea el nuestro (403, sin código). Hoy la identidad es ficticia;
  el día que `identity.py` mire una sesión real, sin esto un POST de otro sitio emitiría un código
  a nombre de la víctima.
* **`/authorize` crecía sin límite** y nadie llamaba a `sweep()`. Ahora hay tope por cliente (20) y
  global, se barren los caducados en cada inserción y se responde `temporarily_unavailable` en vez
  de asignar más memoria.
* **Los argumentos de `entregar` llegaban íntegros al `WriteProvider`.** Hay lista blanca de
  argumentos y se rechaza cualquier clave con forma de credencial, además de un valor que parezca
  una sesión del Campus: el `WriteProvider` no puede recibir lo que la política no ha visto.
* **`1e400` en un número era un 500.** Ahora es un 400.
* **`repr(TokenPair)` imprimía los tokens.** Ya no.

## Configuración, y por qué falla cerrada

`RemoteConfig.from_environment()` lee `REMOTE_ISSUER_URL`, `REMOTE_RESOURCE_URL`,
`REMOTE_SCOPES`, los TTL y `REMOTE_ALLOW_SIMULATED_IDENTITIES`. Se niega a construir si falta el
emisor o la audiencia, si no comparten origen, si la URL no es HTTPS (salvo loopback), si un
scope no está en el conjunto conocido o si los TTL se salen de rango. Las identidades sintéticas
están **desactivadas por defecto**: sin una aserción de identidad real, `create_app` no arranca.

## Cómo se ejecuta

```bash
cd remote
python -m pytest            # pruebas, con datos ficticios
python -m campus_usc_remote --check
```

No hay `--serve`. Servir esto a alguien exige la revisión de seguridad, la respuesta
institucional y la decisión de despliegue que este trabajo no toma.

## Bloqueadores y límites (sin adornos)

0. **El almacén es de un proceso** y el tope de `/authorize` es una defensa local: no sustituye a
   un almacén compartido ni a un rate limit de borde.
1. **El acceso real sigue bloqueado.** Nada aquí lee `cv.usc.es` ni puede: no hay credencial que
   este servicio pueda obtener legítimamente. El prototipo lo demuestra en vez de esquivarlo.
2. **El OAuth es nuestro, no del Campus.** Identifica al cliente (Claude, ChatGPT, la PWA) ante
   nuestro servidor; no otorga permisos en Moodle y no se presenta como si lo hiciera.
3. **Un solo proceso.** Clientes, códigos y revocaciones viven en memoria: dos réplicas no se
   ven. Un despliegue real necesita un almacén compartido (Durable Object, Redis, SQLite) y eso
   cambia el modelo de coste.
4. **El secreto de cliente se guarda en claro en memoria** porque el autenticador de la librería
   compara en tiempo constante contra el valor registrado. Un servidor real guardaría un hash
   (Argon2) y usaría su propio handler de `/token`. Los *tokens* y *códigos* sí se guardan solo
   como digest.
5. **Sin revisión de seguridad externa** y sin autorización institucional. El PR queda en draft.
6. **Coste**: el objetivo de 0–5 EUR/mes se mantiene porque no se contrata ni se despliega nada;
   el análisis de plataformas está en `MCP_REMOTO.md` y no se repite aquí.
