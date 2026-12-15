# Auditoría remota independiente (#16 y #24–#28)

Fase de estabilización dirigida. Base **#13 `0926671`** (SHA real comprobado:
`092667105b710e26a26735c91b5ce0d2e8615b4b`). Trabajo hecho en la rama `stabilize/remote-audit`
y su worktree; no se ha tocado `main`, ni ramas ajenas, ni PR existentes, ni se ha fusionado,
publicado ni desplegado nada.

## 1. Qué se auditó y qué no

| PR | Rama | SHA auditado | Alcance |
|---|---|---|---|
| #16 | `design/mcp-remoto` | `605084b` | `remote_prototype.py`, `public_deployment.py`, `MCP_REMOTO.md` |
| #24 | `remote/multiuser` | `c752cbb` | `remote/src/campus_usc_remote/` (contrato, identidad, aislamiento, OAuth, almacén) |
| #25 | `remote/write-safety` | `076547c` | `core/src/campus_usc_core/remote_writes/` (adaptador, tickets, idempotencia, adjuntos) |
| #26 | `remote/claude-package` | `81d3ef4` | `mcp_usc/claude_connector.py`, manifiestos, `REMOTO-CLAUDE.md` |
| #27 | `remote/infra` | `866c03e` | `infra/`, `INFRA_REMOTO.md`, `modelo.py` |
| #28 | `remote/security-review` | `4819f36` | `docs/SEGURIDAD-MCP-REMOTO.md`, `mcp/tests/seguridad/` |

Método: lectura del código del SHA fijado (no de la rama, que puede moverse), más un arnés
sintético propio en `auditoria/` que ejecuta 19 invariantes sobre esos snapshots, más tres
revisiones delegadas acotadas (#16, #27, #28) cuyas afirmaciones de peso he comprobado yo.

**No se ha accedido al Campus real, ni a llaveros, sesiones, datos o credenciales reales.** Ni
una petición de red: todo son proveedores simulados, fixtures inventadas y `git archive` local.
No se contrató nada, no se desplegó nada y **no se certifica ningún despliegue**.

Comprobado en esta sesión con el arnés (`python -m pytest auditoria/tests -q`: 8 pasan, 11
`xfail` estricto). Lo delegado que no pude reproducir va marcado como tal.

## 2. Resumen

| ID | Hallazgo | Severidad | Estado |
|---|---|---|---|
| A-01 | La confirmación de una escritura se puede fabricar con la respuesta del preview | **alta** | CONFIRMADO |
| A-02 | La versión del recurso se comprueba fuera del cerrojo y nadie la hace cumplir al escribir | media | CONFIRMADO |
| A-03 | La identidad de idempotencia no cubre los adjuntos: un envío distinto se responde «aplicado» y no se envía | media | CONFIRMADO |
| A-04 | La clave de idempotencia no se separa por principal en el proveedor: la escritura de otro principal se descarta como duplicada | media | CONFIRMADO |
| A-05 | La cuota de adjuntos se mira antes de escribir y se cobra después: se sobrepasa en concurrencia | baja | CONFIRMADO |
| A-06 | Un ticket se gasta una vez **por proceso**: con la clave HMAC compartida, cada worker lo acepta | media | CONFIRMADO |
| A-07 | #24 declara `WriteProvider.apply` síncrono; #25 exige `preview`/`execute` asíncronos con ticket, aprobación y huella | media | CONFIRMADO |
| A-08 | #24 no lee con el motor: define un contrato de lectura propio alimentado por fixtures | media | CONFIRMADO |
| A-09 | #26 en modo `engine` publica las 50 herramientas reales y resuelve credenciales locales, con OAuth de consentimiento automático | **alta** (mecanismo) / potencial (exposición) | CONFIRMADO |
| A-10 | El «entorno sintético» de #27 no conecta el motor con su simulador; la política de URL ni siquiera lo admitiría | media | CONFIRMADO |
| A-11 | La imagen de #27 usa bases flotantes y `--find-links` con caída a PyPI | baja | CONFIRMADO |
| B-01 | #16: dos cuentas con la misma credencial producen identidad cruzada silenciosa | media | CONFIRMADO |
| B-02 | #16: la cuota de llamadas sólo la gasta `whoami`; el resto de herramientas no la tocan | media | CONFIRMADO |
| B-03 | #16: `revoke()` es una bandera; el digest del token sigue resolviendo a la cuenta revocada | media | CONFIRMADO |
| B-04 | #16: su invariante «no se acepta la sesión del alumno» sólo vale en el módulo que no se despliega | media | CONFIRMADO |
| B-05 | #16: el servidor público no tiene autenticación ni cuota | media | POTENCIAL (revisión delegada) |
| C-01 | #28: la prueba de «nada privado en la caché» no se ejecuta nunca (carpeta vacía) | media | CONFIRMADO |
| C-02 | #28: la única prueba de aislamiento de red es circular y el parche usa `setdefault` | media | POTENCIAL (revisión delegada) |
| C-03 | #28: el arnés no tiene ni un `caplog`, y el documento da AM-03 por «Cubierto» | media | CONFIRMADO |
| C-04 | #28: el simulador no autentica por cookie, así que AM-12 pasa por el motivo equivocado | media | POTENCIAL (revisión delegada) |
| D-01 | #27: dos celdas de la tabla de abuso no salen del modelo (Cloud Run y 6.000/min) | media | CONFIRMADO (ejecutado) |
| D-02 | #27: el contenedor 24/7 omite la CPU y la cifra del documento no tiene función que la respalde | media | POTENCIAL (revisión delegada) |
| D-03 | #27: el documento dice que el despliegue no recibe sesión Moodle y el app público sí la acepta | media | CONFIRMADO |

## 3. Hallazgos confirmados por el arnés

### A-01 · La confirmación la puede fabricar el modelo · alta · CONFIRMADO

`core/src/campus_usc_core/remote_writes/adapter.py:621` (`_check_approval`), `:637` y el
`return` de `preview` en `:234-253`.

`Approval` son tres cadenas —`channel`, `confirmation_id`, `shown_digest`— y las tres viajan
en la respuesta que el cliente acaba de recibir: `preview_id`, `summary_digest` y
`confirmation_token`. `_check_approval` comprueba que el canal sea literalmente
`"user_direct"`, que el id coincida con el ticket y que el digest coincida con el resumen. No
hay firma de persona, ni nonce de persona, ni canal atestiguado: el «canal» es un campo que
escribe el llamante. En una superficie MCP el llamante **es** el modelo, así que un prompt
inyectado en el texto de un foro puede pedir «confirma y ejecuta» y el modelo tiene todos los
datos para construirlo. El propio `ESCRITURAS_REMOTAS.md` §9.4 admite «confianza en el cliente
para pintar el resumen», pero el docstring del módulo afirma lo contrario («no puede producir
una firma»), y esa frase es la que se leería como garantía.

Evidencia (`escrituras_aprobacion`): `campos_de_Approval = [channel, confirmation_id,
shown_digest]`, `lo_que_el_cliente_recibe = [confirmation_token, preview_id, summary_digest]`,
`escrituras_en_el_campus_ficticio = 1` tras fabricar la aprobación sin ninguna persona.

Arreglo: el consentimiento tiene que vivir fuera del alcance del modelo. Mínimo: que el
`Approval` lo emita un componente que hable con la persona (una pantalla o una confirmación por
un canal propio) y que el adaptador verifique una prueba que el modelo no pueda producir —
un secreto de dispositivo, un nonce de un solo uso entregado al humano, o el estado de la
sesión del humano en el servidor. Mientras eso no exista, el resumen debe presentarse como
«aprobación declarada por el cliente», no como confirmación humana.

### A-02 · TOCTOU: la versión se revisa antes del cerrojo · media · CONFIRMADO

`adapter.py:357` (lectura de versión) frente a `:364` (`async with self._locks.hold(...)`), y
`concurrency.py:35` (cerrojo por `(principal, recurso)`, *fail-fast*, sin escritura
condicional en `provider.py:139-183`).

Lo que sí se sostiene: dos escrituras del **mismo** principal sobre el mismo recurso no se
solapan (`mismo_principal_sin_solape` pasa: `ResourceConflict`, una sola escritura). Lo que se
rompe: la comprobación de versión ocurre fuera del cerrojo y el cerrojo no es compartido entre
principales, y el proveedor acepta la escritura aunque la versión haya cambiado. Intercalado
demostrado: Luis lee versión 3, Ana escribe (4), Luis entra en su propio cerrojo y escribe
(5). Resultado: `escrituras_sobre_el_recurso = 2`, y Luis reporta `resource_version = 5`
habiendo confirmado sobre la 3.

Arreglo: tomar el cerrojo **antes** de leer la versión y volver a comprobarla dentro, con el
cerrojo indexado por recurso (no por principal) para recursos compartidos; y que el proveedor
haga la escritura condicional (If-Match/versión esperada) en vez de fiarse del adaptador.

### A-03 · Idempotencia sin adjuntos · media · CONFIRMADO

`adapter.py:293` (la reserva recibe `payload_digest(action, clean)`) frente a
`attachments.py:127` (`attachment_digest`, que existe pero no entra ahí) e
`idempotency.py:96` (conflicto sólo si cambia `request_digest`).

Secuencia demostrada: envío con `uno.txt` y clave `ana-entrega-0002` → aplicado. Segundo envío
con `dos.txt` y **la misma clave** → `ok: true`, `outcome: "applied"`, `replayed: true`,
`escrituras = 1`, y el campus sigue con `uno.txt`. El alumno ve «enviado» de un envío que no
existe. Arreglo: que la reserva cubra `payload_digest + attachment_digest` (y, si se quiere ser
estricto, la versión del recurso) y que un cambio en cualquiera de los dos sea conflicto.

### A-04 · La clave de idempotencia no está separada por principal · media · CONFIRMADO

`provider.py:145` y `:179`: el proveedor simulado indexa por `idempotency_key` a secas; el
adaptador le pasa la clave del cliente tal cual (`adapter.py:404`).

Demostrado: Luis escribe con la clave `clave-elegida-por-el-cliente`; Ana usa la misma clave (la
elige el cliente, así que es trivial) y su escritura **no llega al campus**: respuesta
`ok: true`, `outcome: "duplicate"`, `do_not_retry: false`, y en el proveedor una sola escritura,
la de Luis. Además el detalle del resultado de Luis se copia a la respuesta de Ana.

Arreglo: el adaptador debe pasar al proveedor una clave con espacio de nombres
(`f"{principal.key}:{key}"`) o el contrato del proveedor debe exigir el principal. Es un fallo
de contrato, no sólo del simulador: cualquier implementación que indexe por la clave del cliente
hereda el mismo comportamiento.

### A-05 · Cuota de adjuntos: comprobar y actuar · baja · CONFIRMADO

`adapter.py:421` cobra la cuota **después** de que el proveedor aplique, y `preview`/`execute`
comprueban `remaining` antes (`adapter.py:191`, `:285`). Con cuota de 3 MiB y dos envíos
simultáneos de 2 MiB (recursos distintos, ambos pasan la comprobación antes de que nadie cobre):
las dos escrituras se aplican y el principal queda con 4 MiB consumidos, 1 MiB por encima.
Arreglo: reservar la cuota de forma atómica antes de tocar el proveedor y liberar lo no usado.

### A-06 · Un ticket se gasta una vez por proceso · media · CONFIRMADO

`tickets.py:180` (`consume`) y `:189`: los nonces usados viven en un diccionario del proceso. El
propio módulo recomienda compartir la clave HMAC entre workers («una clave aleatoria por proceso»
no vale) y una lista de revocación durable; con eso, el mismo token se verifica y se consume en
el worker A y otra vez en el worker B. Demostrado: `segundo_worker` aceptó el ticket.

Arreglo: el registro de nonces gastados tiene que ser durable y compartido (o el ticket debe
llevar un nonce que el proveedor consuma de forma atómica con la escritura). Mientras no lo
haya, `single-use` significa «una vez por instancia», y así debe decirlo el documento.

### A-07 · Contrato de escritura incompatible entre #24 y #25 · media · CONFIRMADO

`remote/src/campus_usc_remote/contract.py:98` y `:108` (`WriteProvider.apply(principal,
intent, *, confirmation_id)`, síncrono, sin adjuntos, sin idempotencia, sin caducidad, sin
huella de permisos) frente a `adapter.py:175` (`preview`) y `:266` (`execute`, ambas
corrutinas, con ticket, aprobación, adjuntos y clave de idempotencia).

`#24` no tiene flujo de escritura (su `SimulatedWrites` siempre rechaza), así que hoy no hay
daño: el problema es de integración. Si se fusionan los dos tal cual, o se reescribe el
protocolo de #24 o aparece un segundo camino de escritura, que es exactamente lo que el encargo
prohíbe. Arreglo: que #24 publique el contrato de #25 (`preview`/`execute` + ticket) y que su
capa de autenticación aporte `Principal`, `AuthorizationService` y el `TicketAuthority`
compartido. El §8 de `ESCRITURAS_REMOTAS.md` ya describe ese reparto: falta que el código de
#24 lo cumpla.

### A-08 · #24 no lee con el motor · media · CONFIRMADO

`remote/src/campus_usc_remote/simulated.py:12` es la **única** importación del motor en todo el
paquete (`normalise_course`, `normalise_event`), y los datos salen de `fixtures.py`. El
`ReadProvider` devuelve «la forma del motor», pero nada del motor lee Moodle por ahí: no hay
cliente REST, no hay sesión, no hay scraping. Es una superficie de lectura paralela.

No es un fallo de seguridad —el aislamiento por principal funciona, ver §4— pero invalida la
lectura fuerte de «no duplicar motor» y explica por qué #24 no puede servir datos reales sin una
pieza que no existe. Arreglo: convertir el motor en el proveedor de lectura (una adaptación
sobre `UscService` con principal por petición) o declarar en el documento que el servidor
multiusuario es un prototipo de forma y no una vía de datos.

### A-09 · #26: modo `engine` con OAuth sintético publica el motor y usa credenciales locales · alta (mecanismo) · CONFIRMADO

`mcp/src/mcp_usc/claude_connector.py:355-357` copia las herramientas de
`build_http_server(allow_writes=False)`; `http_app.py:207` publica toda herramienta anotada
`READ_ONLY`; `settings.py:41` y `credentials.py:171,180` resuelven la credencial de la petición,
luego el entorno y luego **el llavero del sistema**.

Medido en el arnés: el modo `demo` publica 3 herramientas ficticias; el modo `engine` publica
**50**, entre ellas `get_my_grades`, `list_messages`, `list_conversation_messages`,
`list_notifications`, `get_my_profile`, `get_private_files_info` y `read_course_resource`. Sin
credencial ligada a la petición, `CredentialStore.get("moodle-session")` consulta el llavero
(`consultas_al_llavero_del_sistema = ["moodle-session"]`) y el motor apunta por defecto a
`https://cv.usc.es`. El OAuth del conector es de **consentimiento automático** para un único
sujeto ficticio, y admite registro de clientes con redirección a loopback.

Conclusión: `--mode engine` convierte el conector en «las lecturas privadas de la cuenta del
operador, detrás de un OAuth que no identifica a nadie». Lo que impide publicarlo es
configuración, no código: `claude_connector.py:379` exige `MCP_USC_CONNECTOR_PUBLIC=1` para
escuchar fuera de loopback, y el SDK exige además una URL HTTPS; con las dos cosas
(`PUBLIC=1`, `MCP_USC_CONNECTOR_BASE_URL=https://…`) el arnés comprueba que arranca en
`0.0.0.0:8765` con el modo `engine`. La guarda existe (`fuera_de_loopback_exige_bandera` pasa),
pero es una variable de entorno.

Además, el propio texto de instrucciones del modo `engine` afirma «no accede al Campus de
nadie», que es falso en ese modo. Arreglo: o el modo `engine` deja de existir en el conector, o
publica sólo herramientas que no resuelvan credenciales locales (clasificadas por capacidad, no
por anotación), y el texto de instrucciones dice la verdad. Hoy no hay ninguna prueba que
ejecute el modo `engine` más allá de `tools/list`.

### A-10 · #27: el entorno «sintético» no apunta al simulador · media · CONFIRMADO

`infra/compose.yaml:20-27`: el servicio `mcp` declara `MCP_AUTH_TOKEN`, `MCP_USC_STATE_SECRET`,
`MCP_USC_ALLOW_WRITES` y `USC_CACHE_DIR`, pero **no** `USC_MOODLE_URL`; el `depends_on:
simulador` (`:42-44`) no cambia a qué host se llama. El motor usa su valor por defecto
(`settings.py:81`: `https://cv.usc.es`). Y aunque se configurara, no serviría: la política de
destinos (`core/src/campus_usc_core/security.py:21-36`) exige `https`, puerto 443 y host de
`usc.es`/`usc.gal`, así que `http://simulador:8081` se rechaza (`el_motor_acepta_el_simulador`
falla con las tres candidatas). Se refuta, por tanto, «el simulador es el sustituto del Campus
en todo este PR» (`INFRA_REMOTO.md:194-198`).

Arreglo: fijar `USC_MOODLE_URL` apuntando al simulador y añadir la excepción de política para
ese host **sólo** en el entorno sintético (con bandera explícita), o declarar que el entorno
lee las páginas públicas reales de solo lectura y quitar el simulador del compose.

### A-11 · #27: cadena de suministro de la imagen · baja · CONFIRMADO

`infra/Dockerfile:11` y `:27` usan `python:3.13-slim` sin digest (dos veces) y `:42` instala con
`--find-links /ruedas mcp-usc campus-usc-core`, lo que permite caer a un índice para los dos
nombres internos; `constraints.txt` fija versiones pero no lleva hashes. Arreglo: fijar por
`@sha256:`, instalar las dos ruedas por ruta y usar `--require-hashes` para el resto.

## 4. Lo que se sostiene (sin adornos)

- **Autorización granular de #25**: permisos por scope y prefijo de recurso, denegar por
  defecto, huella de permisos recalculada antes de escribir; una revocación entre preview y
  ejecución se convierte en `AuthorizationChanged` (lectura + prueba de la rama).
- **Aislamiento de #24**: `PrincipalRegistry` sin cuenta por defecto, `PrincipalCache` con
  espacio de nombres por principal y audiencia, `ResourceNotFound` indistinguible entre «no
  existe» y «no es tuyo», y `PrincipalTokenVerifier` que falla cerrado ante principal
  desconocido. Demostrado en `aislamiento_entre_principales`.
- **OAuth de #24**: `resource` obligatorio (RFC 8707), PKCE S256, códigos de un solo uso
  ligados al cliente, refresh con rotación y muerte de la familia al reutilizarlo, tokens
  guardados como digest, revocación inmediata, topes de pendientes y de códigos.
- **Auditoría sin contenido de #25**: decisiones, identificadores y digests; ni un mensaje del
  alumno (`auditoria_sin_contenido` pasa).
- **Adjuntos sintéticos**: allowlist de extensiones, validación de nombre en vez de saneado,
  límites por fichero y por conjunto, digest del conjunto ligado al ticket, y `provenance`
  obligatorio.
- **#26 modo `demo`**: datos inventados, manifiestos sin secretos, registro de clientes
  restringido a la URL de Claude y loopback, clientes siempre públicos, revocación activa.
- **#16**: token guardado sólo como SHA-256 y mostrado una vez, `repr` sin secreto, credencial en
  `ContextVar` con `reset`, rechazo 400 de cabeceras de sesión en el prototipo, y sin SSRF en
  sus herramientas públicas.

## 5. Revisión delegada (comprobada por muestreo)

### #16 — `605084b`

- **B-01 · media · CONFIRMADO (verificado por mí)**: `create()` sólo valida el id
  (`remote_prototype.py:119-138`) y `account_for_credential()` (`:146-151`) devuelve la primera
  coincidencia. Dos cuentas con la misma credencial → el token de una responde como la otra.
  Arreglo: índice inverso por digest con rechazo.
- **B-02 · media · CONFIRMADO (verificado)**: `spend_call` sólo se usa en `:214` (`whoami`); el
  resto de herramientas no gastan cuota de llamadas, contra lo que dice el docstring `:15` y
  `MCP_REMOTO.md:465`.
- **B-03 · media · CONFIRMADO (verificado)**: `revoke()` (`:154-157`) sólo añade a `_revoked` y
  **no** borra el digest, así que `account_for_token()` sigue devolviendo la cuenta; la única
  comprobación está en `:313`. Arreglo: borrar el digest y forzar `None` por construcción.
- **B-04 · media · CONFIRMADO (verificado)**: el prototipo rechaza `x-usc-moodle-session`
  (`remote_prototype.py:76`), pero el artefacto que sí se despliega (`mcp/vercel.json` →
  `api/index.py` → `http_app.ProtectedMCPApp`) la **acepta** y la liga a la petición
  (`http_app.py:280` y `:296`). Son dos políticas opuestas y el documento presenta como garantía la que
  no se sirve.
- **B-05 · media · POTENCIAL (delegado)**: `public_deployment.py:42-49` devuelve el `FastMCP`
  crudo, sin autenticación ni cuota, contra `usc.gal`.

### #28 — `4819f36`

- **C-01 · media · CONFIRMADO (verificado con una sonda)**: `test_cache.py:63-75` recorre
  `USC_CACHE_DIR` tras tres lecturas privadas; la carpeta existe y **tiene 0 ficheros**, así que
  el `assert` del bucle no se ejecuta nunca. La fila AM-03/PB-6 del documento («nada de datos
  privados en la carpeta de caché») no está respaldada.
- **C-02 · media · POTENCIAL (delegado)**: `test_autorizacion.py:169-176` llama a
  `campus.handler()` directamente, no a través de un cliente, y el parche de red usa
  `kwargs.setdefault("transport", …)` (`conftest.py:32`): un sitio de llamada que pase su propio
  transporte se escapa en silencio. AM-17 «Cubierto por construcción» es más de lo que hay.
- **C-03 · media · CONFIRMADO (verificado)**: no hay ni un `caplog` en los 8 ficheros de
  `mcp/tests/seguridad/`, y AM-03 incluye «fuga a logs» como cubierto.
- **C-04 · media · POTENCIAL (delegado)**: el simulador sólo autentica por `wstoken`/`token`
  (`moodle_sintetico.py:136-147`), así que «una cookie inventada no compra nada» pasa porque no
  hay ruta que autentique por cookie; AM-12 queda sin camino real que probar.
- Menores (delegado): afirmación de una prueba de cuota que no existe, recuento de tests de la
  tabla §5.2 que no cuadra, tres asserts que no pueden fallar y `test_multiusuario.py:67-82`
  repartiendo trabajo con hilos sobre un solo `TestClient` (no fuerza solape real).
- El marco es honesto en lo importante: se declara «no una auditoría externa» y acota el «sin
  hallazgos de severidad alta» a la base `ac71691`. Lo que no sostiene es el «Cubierto» de
  AM-03/AM-17.

### #27 — `866c03e`

- **D-01 · media · CONFIRMADO (ejecuté `modelo.py`)**: la tabla §6 no sale del modelo en dos
  celdas. Con 60/min sin tope diario, Cloud Run factura 2,592 M − 2 M incluidas ≈ 0,24 USD ≈
  **0,218 EUR**, no los 4,29 EUR que pone la fila (ese 4,29 sale del modelo con 120/min); y
  6.000/min son **259.200.000** peticiones al mes, no 25.920.000 (diez veces menos).
- **D-02 · media · POTENCIAL (delegado)**: el contenedor 24/7 (6,71 USD ≈ 6,17 EUR) omite la CPU
  y no hay función en `modelo.py` que lo calcule; con las tarifas del propio documento la cifra
  sube a ≈9,5 USD.
- **D-03 · media · CONFIRMADO (verificado)**: `INFRA_REMOTO.md:190-193` dice que el despliegue no
  recibe la sesión Moodle; `http_app.py:280` la acepta y la liga por petición.
- Menores (delegado): `/healthz` y `/` sin auth con versión y modo, `ingress: all`, cuotas
  recomendadas que no están implementadas en ningún manifiesto, token y secreto como variables
  de entorno, el simulador escuchando en `0.0.0.0` pese a su docstring, y `..:/app:ro` montando
  el repositorio entero.

## 6. Bloqueadores

1. **A-01**: sin una confirmación que el modelo no pueda fabricar, ninguna escritura remota —ni
   simulada— demuestra la propiedad que el proyecto dice tener. Es el bloqueador principal de
   #25 y de cualquier fusión de #25 con #24.
2. **A-07/A-08**: #24 y #25 no encajan; fusionar ambos crea dos caminos de escritura y dos de
   lectura, justo lo que el encargo prohíbe.
3. **A-09**: `--mode engine` del conector no puede existir en una rama que se pueda publicar sin
   una revisión de seguridad explícita; hoy lo único que lo separa de internet es una variable
   de entorno.
4. **A-02/A-03/A-04/A-06**: los cuatro son «el adaptador cree que ha hecho algo que no ha hecho»
   (una escritura sobre datos viejos, un envío que no se envió, una escritura ajena descartada,
   un ticket reutilizable por worker). Cada uno necesita su prueba de regresión antes de tocar
   datos reales.

## 7. Recomendación

- **No fusionar** #24/#25/#26 en `integration/campus-feature-batch` en su estado actual. Sí
  fusionar #28 y #27 **como documentación y arnés**, corrigiendo las afirmaciones de
  «Cubierto» que el código no sostiene y las celdas de coste.
- **Orden mínimo**: (1) contrato único de escritura y de lectura; (2) confirmación fuera del
  alcance del modelo (A-01) y no reutilizable entre workers (A-06); (3) identidad de
  idempotencia completa y por principal (A-03/A-04); (4) versión comprobada dentro del cerrojo
  con escritura condicional (A-02); (5) decidir el destino del modo `engine` (A-09).
- La revisión del **conjunto integrado** queda para después, como estaba previsto; este informe
  no la sustituye y no certifica ningún despliegue.

## 8. Qué no se verificó

- No se ejecutó la superficie HTTP completa de #24 (`app.py`, `oauth.py`): el arnés cubre su
  contrato, su aislamiento y su almacén, no su servidor. Su OAuth se leyó, no se atacó.
- No se construyó la imagen de #27 ni se arrancaron contenedores; los hallazgos D-01/D-02 son
  aritmética sobre el propio modelo y sobre los manifiestos.
- No se ejecutó la suite completa de #28 (sólo `test_cache.py`, y con una sonda aparte) porque el
  entorno de auditoría no es el suyo; los huecos de C-02/C-04 son lectura de código.
- No se esperó a CI. Un CI verde no habría cambiado ninguno de estos hallazgos: son de
  comportamiento, y el arnés los reproduce en local en segundos.
- No se accedió a GitHub para refrescar nada: los SHA auditados son los locales, que coinciden
  con `headRefOid` de cada PR en el momento de empezar. Si alguna rama se mueve, el arnés falla
  con «no se pudo extraer el snapshot» en vez de auditar otra cosa.

## 9. Cómo reproducirlo

```bash
python -m pytest auditoria/tests -q          # 8 pasan, 11 xfail (los hallazgos de este informe)
python -m auditoria.pruebas.escrituras_carreras   # requiere el PYTHONPATH que pone lote.py
```

`auditoria/lote.py` extrae cada SHA con `git archive` a un directorio temporal, ejecuta cada
controlador en un subproceso y comprueba que lo importado viene del snapshot y no del checkout
instalado: si el `PYTHONPATH` está mal, el controlador se niega a informar antes que medir otro
árbol.
