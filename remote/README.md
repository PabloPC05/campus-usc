# Gateway MCP remoto (prototipo, datos ficticios)

Un solo servidor MCP remoto para campus-usc: **Streamable HTTP con el SDK oficial**, OAuth
propio del conector, identidad por `(proveedor, principal)`, escrituras con aprobación humana en
una superficie aparte y autenticada, y un estado transaccional con expiración. Nada de esto está desplegado,
no se contrata nada y **ninguna prueba ni ruta toca el Campus real**.

Este paquete consolida lo que había en dos prototipos: la base multiusuario de #24 (OAuth,
aislamiento, proveedor simulado) y la capa de escrituras de #25. El transporte REST `/v1/tools`
de #24 se sustituye por el transporte MCP estándar; el modo `engine` de #26 **no** se incorpora y
su interruptor se rechaza en el arranque (ver «Lo que se rechaza»).

## Qué hay

| Pieza | Fichero | Qué garantiza |
|---|---|---|
| Estado compartido | [`state.py`](src/campus_usc_remote/state.py) | Una sola interfaz transaccional con expiración: memoria o SQLite, **un nodo** |
| Contrato | [`contract.py`](src/campus_usc_remote/contract.py) | Identidad `(proveedor, principal)`; ninguna firma acepta sesión, cookie, token ni contraseña |
| Lectura simulada | [`simulated.py`](src/campus_usc_remote/simulated.py) | Fixtures ficticias filtradas por principal; sin red |
| Escritura simulada | [`provider.py`](src/campus_usc_remote/provider.py) | Propiedad del recurso y **compare-and-set** en la misma transacción |
| Inventario cerrado | [`inventory.py`](src/campus_usc_remote/inventory.py) | Cinco acciones declaradas; el resto no existe para el remoto |
| Adjuntos | [`attachments.py`](src/campus_usc_remote/attachments.py) | Conjunto declarado, digest independiente del orden, solo sintéticos |
| Tickets | [`tickets.py`](src/campus_usc_remote/tickets.py) | HMAC, claims con identificadores y digests, nonce de un solo uso, revocación re-verificada al gastar |
| Aprobación | [`approvals.py`](src/campus_usc_remote/approvals.py) | Consentimiento escrito **solo** por la superficie humana, ligado campo a campo |
| Superficie humana | [`human.py`](src/campus_usc_remote/human.py) | Frase por principal + sesión de cookie con CSRF; no es un token, el token no es una sesión y el token no abre sesión |
| Escrituras | [`writes.py`](src/campus_usc_remote/writes.py) | previsualizar → aprobar → aplicar; idempotencia que cubre los adjuntos |
| Auditoría | [`audit.py`](src/campus_usc_remote/audit.py) | Una fila por decisión, con expiración y lectura por principal, sin contenido del Campus |
| Gateway | [`gateway.py`](src/campus_usc_remote/gateway.py) | Un catálogo y un despacho; ninguna herramienta de aprobación |
| Transporte MCP | [`mcp_server.py`](src/campus_usc_remote/mcp_server.py) | Streamable HTTP, stateless, identidad resuelta por petición |
| OAuth | [`oauth.py`](src/campus_usc_remote/oauth.py), [`store.py`](src/campus_usc_remote/store.py), [`tokens.py`](src/campus_usc_remote/tokens.py) | PKCE S256, audiencia (RFC 8707), rotación, revocación por familia |
| App | [`app.py`](src/campus_usc_remote/app.py) | `/mcp`, `/humano/...`, endpoints OAuth y `/healthz`; los dos tipos de credencial no se mezclan |

## El orden de una escritura, y por qué ese orden

1. `preview_escritura` (herramienta MCP) resuelve la acción, valida el payload y el conjunto de
   adjuntos, lee la versión del recurso y **registra** una vista previa. No escribe nada y no
   crea consentimiento.
2. **La persona entra** en `/humano/entrar` con una **frase por principal** que el operador
   configura fuera del servidor (`REMOTE_HUMAN_PASSWORDS`, 12+ caracteres, comparada en tiempo
   constante). El token del conector no la lleva y no sirve aquí: sin la
   frase no hay sesión, y sin sesión no hay aprobación. La página de entrada **no enumera** quién
   puede aprobar (la identidad se escribe), la sesión queda ligada al digest de la frase con la que
   se abrió —rotarla cierra las sesiones vivas— y **no hay bloqueo por intentos**: cualquier límite
   que se dispare sin autenticar es un botón para negarle la aprobación a la única persona que
   puede darla. Los intentos fallidos se cuentan, para quien mire la superficie y para el
   despliegue que ponga el límite por origen en su proxy.
3. `POST /humano/aprobar` (cookie propia, CSRF) muestra esa vista previa con el **texto completo**
   y su digest; si la persona pulsa aprobar, se escribe una aprobación que repite principal,
   acción, payload, adjuntos, recurso, versión y huella de permisos.
4. `escribir` (herramienta MCP) verifica ticket, aprobación, nonce, huella de permisos,
   idempotencia y **aplica** con `expected_version`: ticket, consentimiento, nonce, mutación,
   liquidación y **la fila de auditoría** son una sola transacción, así que o pasa todo o no pasa
   nada — incluido el caso de que el registro de auditoría esté lleno, que rechaza la escritura con
   `writes_not_available` en vez de aplicar algo que nadie podrá rastrear.

La frase se guarda como HMAC con el `ticket_secret` del despliegue, no como un `sha256` suelto: el
estado es un fichero que sobrevive a reinicios, y de él no se pueden adivinar las frases de nadie.
Los fallos de intento se cuentan en un cubo compartido para los nombres que no pueden aprobar, así
que llenar el almacén de nombres inventados no apaga el contador.

### Los dos modos de escritura, sin prometer de más

La atomicidad del punto 4 no es un valor por defecto: es lo que el proveedor **declara**. El
simulado expone `state_store` apuntando al mismo almacén, y por eso su `apply` anida en la
transacción del servicio. Un proveedor que no lo declara (o declara otro) se sirve por el camino
`unknown`: la reserva se escribe como `unknown` **antes** de llamar, un intento interrumpido queda
así y el reintento responde `do_not_retry`. Ese camino es honesto, y estas son sus consecuencias,
que conviene leer juntas:

- `unknown` es para lo que de verdad no se sabe: un proveedor que no contesta. Una negativa que el
  proveedor **declara** (`Conflict` por una versión que se movió, `Forbidden`, `PayloadInvalid`…)
  no es un resultado incierto, es un no-write cierto, y sale como el código que es —igual que en
  el modo atómico— liberando la clave de idempotencia y retirando la aprobación ya gastada. La
  revisión 6 lo encontró al revés y lo dejó así;
- no hay reconciliación automática: `unknown` es terminal hasta que caduca el TTL, y sólo una
  comprobación contra el proveedor podría moverlo;
- volver a aprobar con **clave nueva** sí vuelve a aplicar, porque es una escritura nueva: por eso
  el reintento correcto es *no* reintentar;
- `transactional_provider=True` sobre un proveedor que no demuestra compartir el almacén es un
  `ValueError` en la construcción, no una promesa silenciosa; y un proveedor que no comparte el
  almacén exige `allow_unverified_writes=True` explícito, porque ahí este servidor **no puede
  comprobar** que la escritura ocurrió: sólo preguntar y anotar la respuesta;
- la declaración se **revisa en cada escritura** y, dentro de la transacción, se comprueba que el
  almacén muestra **exactamente una versión más** que la que aprobó una persona: ni la misma
  (no hubo escritura aquí) ni dos más (se cambió más de lo pedido). En el modo no verificado la
  misma regla se aplica a lo que el proveedor declara.

No hay ninguna herramienta, argumento ni ruta accesible al modelo que pueda aprobar: la
aprobación sólo la escribe un formulario con una cookie que se abrió probando una frase. Esa es
la propiedad que la auditoría de #25 encontró ausente, y aquí es estructural. La primera versión
de este paquete **no** la tenía (su formulario aceptaba el principal sin acreditar nada); lo
encontró la revisión independiente y está cerrado con las pruebas de
[`test_human_surface.py`](tests/test_human_surface.py).

## Lo que se rechaza, y dónde está el rechazo

| Rechazo | Dónde |
|---|---|
| Modo `engine` (#26): herramientas reales con identidad sintética | [`config.reject_engine_environment`](src/campus_usc_remote/config.py); el arranque falla con `REMOTE_ALLOW_ENGINE`, `REMOTE_ENGINE_MODE`, `MCP_USC_CONNECTOR_MODE=engine`… |
| Arrancar en un host con credenciales del Campus | mismo módulo: `USC_MOODLE_SESSION`, `USC_MOODLE_TOKEN`, `USC_CREDENTIALS_FILE`… son un error de configuración |
| Importar el motor real | [`test_no_engine.py`](tests/test_no_engine.py) recorre el AST: solo se admite `campus_usc_core.domain` |
| Proveedor no ficticio | [`isolation.PrincipalRegistry`](src/campus_usc_remote/isolation.py) exige `fictitious is True` |
| Permisos que se autoconceden | No existe `grant(...)` en ejecución: los permisos son configuración y un prefijo de recurso vacío es un error de construcción |
| Escrituras por defecto | `writes_enabled=False`; activarlas exige `ticket_secret` de 32+ caracteres **y** al menos una frase en `human_passwords` |
| Aprobar con el token | Las rutas `/humano/*` responden 400 a cualquier `Authorization` (no lo ignoran: lo rechazan) |
| Mensajes de un proveedor en el resultado | El límite del despacho sustituye el texto por uno propio, fijo por código: el código viaja, la frase no |

## Pruebas

```bash
.venv/bin/python -m pytest remote/tests          # 246 pruebas
.venv/bin/python -m ruff check remote/src remote/tests
.venv/bin/python -m ruff format --check remote/src remote/tests
```

Todas las pruebas usan fixtures sintéticas y el cliente **oficial** del SDK sobre un transporte
ASGI en proceso: `initialize`, `tools/list` y `tools/call` de verdad, sin abrir un socket.

| Prueba | Qué intenta romper |
|---|---|
| `test_gateway.py` | catálogo, scopes, herramientas desconocidas, credencial del Campus como cabecera y como argumento, cookie contra bearer |
| `test_writes_approval.py` | que el modelo pueda aprobar; aprobación de otro principal, de otro payload, de otros adjuntos, de otro recurso; un solo uso; caducidad; CSRF; texto completo en la página |
| `test_writes_toctou.py` | escritura ajena entre vista previa y ejecución; dos ejecuciones simultáneas del mismo ticket; liberación del nonce tras conflicto |
| `test_writes_idempotency.py` | reuso de clave con otros adjuntos u otro payload; clave liberada tras rechazo; espacio de claves por principal |
| `test_human_surface.py` | frase obligatoria, mismo mensaje para todos los fallos, frase de otro principal, **ningún bloqueo que excluya al dueño**, rotación que cierra sesiones, página sin directorio, caducidad, bearer rechazado, cookie sin acceso a `/mcp` |
| `test_writes_reconciliation.py` | resultado incierto de un proveedor remoto (`unknown`, no reintento), atomicidad del simulado **y de quién la declara**, topes por principal en auditoría e idempotencia, historia por principal |
| `test_error_surface.py` | lo que ve el cliente del SDK cuando el proveedor falla, miente, no dice qué versión escribió, o la auditoría está llena: `writes_not_available` o `internal_error`, sin mensaje interno y sin escritura a medias; `/healthz` responde 503 cuando el almacén falla |
| `test_state.py` | commit/rollback, anidamiento, expiración en lectura, barrido, persistencia real de SQLite, `instancias: 1` |
| `test_revision_independiente.py` | la sexta revisión, escrita desde fuera del paquete: 25 negativas que contrastan las afirmaciones de arriba, no la suite del autor —transporte, identidad, OAuth, revocación, consentimiento por otra persona, CSRF, adjuntos, límites, redacción, digest con clave, dos procesos sobre un fichero, y el «no» que no puede confundirse con un «no sé»—; cuatro de ellas fallan en `73e459e` (ver `REVISION-6.md`) |
| `test_no_engine.py` | los cuatro niveles de rechazo del motor y de un host con credenciales |
| `test_oauth_flow.py`, `test_audience.py`, `test_expiration.py`, `test_revocation.py`, `test_isolation.py`, `test_concurrency.py`, `test_sensitive_logs.py`, `test_config.py`, `test_contract.py` | el contrato OAuth de #24, con el sujeto ahora `proveedor/principal` |

## Límites, dichos sin adornos

- **Una instancia.** El estado es un proceso (memoria) o un fichero (SQLite, `BEGIN IMMEDIATE`)
  en **un nodo**. Dos máquinas con el mismo fichero no es un despliegue soportado: no hay
  coordinación distribuida, ni líder, ni replicación. Si se quiere multiinstancia, el backend del
  estado es lo que hay que sustituir, y los llamadores no cambian.
- **Sin acceso real.** R1 de [`REMOTO.md`](../REMOTO.md) sigue bloqueada: no hay mecanismo
  autorizado para el acceso real, así que este servidor no puede leer ni escribir el Campus.
- **Sin desplegar.** No hay fichero de despliegue, ni dominio, ni credenciales de terceros. El
  `connector.json` de [`manifiestos/`](manifiestos) apunta a `example.invalid` a propósito.
- **El login es ficticio.** [`identity.py`](src/campus_usc_remote/identity.py) elige un estudiante
  inventado y la frase de `/humano/entrar` la pone el operador: es la costura que un despliegue
  real debe sustituir por el login de la universidad, y es la única. Una frase no es un factor
  fuerte (no hay segundo factor ni recuperación; rotarla sí cierra las sesiones abiertas); por eso
  este servidor **no** escribe nada real.
- **El rechazo de cabeceras de credencial es por nombre**, no un detector de cookies: es la
  defensa documentada de #16 y no pretende ser más.

## Coordinación con los demás paquetes

| Trabajo | Relación |
|---|---|
| #16 diseño del MCP remoto | Implementa su superficie de lectura; **no** usa su `RemoteGateway` (era una segunda frontera de autenticación) |
| #23 paquete ChatGPT | Su `mcp.json` debe apuntar al **mismo** `/mcp` con `oauth_dcr`; ver [`CONECTORES.md`](CONECTORES.md) |
| #26 conector Claude | Su `connector.json` encaja sin cambios de identidad; su modo `engine` se rechaza aquí |
| #20 login unificado | No se consume: este servidor no abre navegador ni sesión del Campus |
| #18 paridad MCP local | Sin cambios: el servidor local sigue siendo otro proceso, con su propia sesión |
