# Escrituras remotas: adaptador, contrato y límites

Estado: **prototipo con proveedor simulado**. Nada de esto escribe en Moodle, ni accede a
`cv.usc.es`, ni contiene sesiones, contraseñas, cookies, tokens ni datos de estudiantes.
Las escrituras reales siguen deshabilitadas por diseño y este documento explica dónde
está exactamente la puerta y qué hace falta para abrirla.

- Código: [`core/src/campus_usc_core/remote_writes/`](core/src/campus_usc_core/remote_writes/)
- Pruebas: [`mcp/tests/test_remote_writes_*.py`](mcp/tests/) (63 pruebas, sin red)
- Relacionado: fase 7 de [ROADMAP.md](ROADMAP.md), y [DISTRIBUCION.md](DISTRIBUCION.md) para
  el empaquetado.

## 1. Qué es y qué no es

Es la **capa de política** que una superficie remota necesita antes de escribir en nombre
de un alumno: inventario cerrado de acciones, confirmación explícita ligada a todo,
idempotencia, concurrencia, revocación, permisos granulares y resultado incierto.

No es un segundo motor. El inventario nombra la corrutina que ya existe en
`UscService` (`create_forum_discussion`, `submit_assignment`, …) y el proveedor la
ejecuta. El adaptador no sabe nada de Moodle: no hay HTTP, ni scraping, ni sesión, ni
segundo camino de escritura.

El único proveedor conectado es `SimulatedWriteProvider`, un campus ficticio en memoria
(curso 101, foro 2001, entrega 4001). `RemoteWriteAdapter` **rechaza cualquier otro
proveedor** comparando el tipo exacto, no un atributo ni una bandera de configuración. Un
subclase con `simulated = True` también se rechaza; hay una prueba para eso.

## 2. Inventario de acciones existentes

17 entradas: las 14 escrituras reales del motor y las 3 de cuestionario, presentes pero
bloqueadas. La tabla está en [`inventory.py`](core/src/campus_usc_core/remote_writes/inventory.py)
y una prueba la contrasta con el motor:

| Acción | Permiso | Recurso estable | Destructiva |
|---|---|---|---|
| `progreso.marcar_actividad` | `campus.write.completion` | `course:{id}/cm:{id}` | no |
| `progreso.completar_curso` | `campus.write.completion` | `course:{id}` | no |
| `calendario.crear_evento` | `campus.write.calendar` | `calendar:self` | no |
| `calendario.eliminar_evento` | `campus.write.calendar` | `calendar:event:{id}` | sí |
| `foro.nueva_discusion` | `campus.write.forum` | `course:{id}/forum:{id}` | no |
| `foro.responder` | `campus.write.forum` | `…/forum:{id}/post:{id}` | no |
| `eleccion.responder` | `campus.write.choice` | `course:{id}/choice:{id}` | no |
| `eleccion.retirar` | `campus.write.choice` | `course:{id}/choice:{id}` | sí |
| `entrega.guardar_texto` | `campus.write.assignment` | `assignment:{id}` \| `course_module:{id}` | no |
| `entrega.reemplazar_archivos` | `campus.write.assignment` | igual (con adjuntos) | no |
| `entrega.borrar_archivos` | `campus.write.assignment` | igual | sí |
| `entrega.enviar` | `campus.write.assignment` | igual | no |
| `entrega.retirar` | `campus.write.assignment` | igual | sí |
| `mensaje.enviar` | `campus.write.message` | `user:{id}` | no |
| `cuestionario.iniciar` | — | — | **bloqueada** |
| `cuestionario.guardar_respuestas` | — | — | **bloqueada** |
| `cuestionario.entregar` | — | — | **bloqueada** |

Los cuestionarios están en la tabla precisamente para que la negativa sea una decisión
escrita y no un olvido: automatizar un cuestionario evaluado es hacer la evaluación.

`WRITE_EXCLUSIONS` explica las otras corrutinas del motor que piden confirmación y no son
escrituras remotas (inspecciones que solo marcan estado de lectura, descarga al disco del
cliente, el despachador genérico). La prueba
`test_every_engine_write_is_inventoried_or_explicitly_excluded` falla si el motor gana una
escritura nueva sin decisión.

El recurso se construye **solo con identificadores numéricos validados**. Renombrar un
hilo, traducir un curso o editar el enunciado no mueve la escritura de recurso.

## 3. Confirmación explícita, independiente del contenido no confiable

Secuencia, siempre contra el simulador:

```
preview  →  vista previa + token opaco + digest del resumen   (no escribe nada)
confirm  →  la persona aprueba el resumen que emitió el servidor
execute  →  un único envío al proveedor
```

El ticket vive en [`tickets.py`](core/src/campus_usc_core/remote_writes/tickets.py): JSON
canónico firmado con HMAC-SHA256 y una clave que el cliente nunca ve. Sus *claims* solo
contienen identificadores y digests, nunca un título, un mensaje ni un enunciado, y ligan:

1. **principal** (`tenant`/`subject`) — un ticket de otra persona no vale;
2. **acción exacta** y su permiso;
3. **payload** canónico (digest) y **adjuntos** (digest del conjunto);
4. **recurso estable** y la **versión** vista en la vista previa;
5. **huella de los permisos** que autorizaron la vista previa;
6. **expiración** (30–300 s) y **nonce de un solo uso**;
7. `ticket_id` **revocable**.

Por qué esto no se puede satisfacer con contenido del Campus: un texto de un foro, una
descripción de tarea o una web pueden repetirse en el prompt todo lo que quieran, pero no
pueden producir una firma ni el digest del resumen que generó el servidor. Además,
`Approval` exige un canal explícito:

- `user_direct` es el único admitido;
- `content`, `resource_text`, `attachment`, `web`, `model`, `tool_output` se rechazan
  nombrándolos, para que la negativa se lea en la auditoría y no parezca un fallo;
- `shown_digest` debe coincidir con el resumen del servidor: si la superficie no pintó ese
  resumen, no puede afirmar que la persona lo aprobó.

**Límite honesto:** el adaptador no puede comprobar qué píxeles vio una persona. Lo que
garantiza es que el token nace en el servidor, va firmado, está ligado a un resumen
concreto y no se puede fabricar ni reutilizar. Un cliente que parafrasee el resumen en
lugar de pintarlo rompe esa garantía por su cuenta; por eso el contrato con la superficie
(el punto 8) exige pintarlo tal cual.

## 4. Idempotencia, concurrencia y resultado incierto

- **Idempotencia**: una `(principal, acción, idempotency_key)` produce como mucho una
  llamada al proveedor. Repetir con la misma clave y mismos parámetros devuelve el
  resultado guardado (`replayed: true`); con otros parámetros es `409`. Las negativas se
  reproducen tal cual, sin reintentar.
- **Concurrencia**: un cerrojo por `(principal, recurso)` mientras hay una escritura en
  vuelo, más la comprobación de versión del recurso. Si el recurso se movió entre la vista
  previa y la confirmación → `409` y **no se envía nada**; la clave de idempotencia se
  libera para que el conflicto no sea un callejón sin salida.
- **Resultado incierto**: si el proveedor aplica la escritura y se pierde la respuesta, la
  respuesta es `outcome: "unknown"` con `do_not_retry: true` y
  `request_may_have_been_sent: true`. Reintentar con la misma clave vuelve a decir
  «incierto» sin escribir otra vez. Solo `reconcile()` pregunta al proveedor qué pasó.
- **Revocación**: `revoke_ticket`, `revoke_principal` (retira tickets pendientes y
  permisos) y la huella de permisos, que detecta revocaciones ocurridas entre la vista
  previa y la ejecución (`authorization_changed`).
- **Auditoría**: [`audit.py`](core/src/campus_usc_core/remote_writes/audit.py) apunta
  decisión, principal, acción, recurso, ticket y clave, con digests; **no** guarda el
  cuerpo de los mensajes ni contenido de adjuntos.

## 5. Adjuntos sintéticos

Solo `SyntheticAttachment` (marcador `provenance="synthetic"`), y con límites comprobados
antes de que exista la confirmación: 5 archivos, 1 MiB por archivo, 4 MiB por envío,
cuota de 20 MiB por principal, extensiones `pdf/txt/md/png/jpg/jpeg`, nombres validados
(sin rutas, sin `..`, sin caracteres de control, sin nombres ocultos, sin duplicados). El
digest del conjunto va en el ticket: cambiar un byte invalida la confirmación.

Subir archivos reales requiere revisión de seguridad y otro camino; mientras tanto la
negativa es explícita.

## 6. Coste

El adaptador no añade inferencia del mantenedor, ni servicio externo, ni almacenamiento
propio: son estructuras en memoria y comparaciones de hashes. En el objetivo de 5 EUR/mes,
el gasto sigue estando donde ya estaba (hosting del MCP remoto y el límite del plan del
asistente que usa el alumno), no aquí. Lo que sí cuesta en Workers es el estado durable
(punto 8): tickets, idempotencia y auditoría necesitan KV/D1 o equivalente, y eso hay que
medirlo antes de prometer cifras.

## 7. Modo de empleo (simulador)

```bash
cd mcp && python -m pytest tests/test_remote_writes_inventory.py tests/test_remote_writes_confirmation.py \
  tests/test_remote_writes_integrity.py tests/test_remote_writes_attachments.py
```

```python
from campus_usc_core.remote_writes import (
    Approval, AuthorizationService, Principal, RemoteWriteAdapter, SimulatedWriteProvider,
)

principal = Principal("sim", "student-1")
authorizer = AuthorizationService()
authorizer.grant(principal, "campus.write.forum", "course:101")
adapter = RemoteWriteAdapter(SimulatedWriteProvider(), authorizer=authorizer)

payload = {"course_id": 101, "forum_id": 2001, "subject": "Duda", "message": "¿Entra el tema 3?"}
vista = await adapter.preview(principal, "foro.nueva_discusion", payload)
resultado = await adapter.execute(
    principal,
    "foro.nueva_discusion",
    payload,
    confirmation_token=vista["confirmation_token"],
    approval=Approval("user_direct", vista["preview_id"], vista["summary_digest"]),
    idempotency_key="req-0001-foro",
)
```

## 8. Contrato con la rama multiusuario

Esta rama (`remote/write-safety`) **no** implementa autenticación, tenants, OAuth ni
hosting. La rama `remote/multiuser` sí. Para no duplicar motor ni pisarse:

**Ficheros de esta rama** (propuesta de cambios por PR contra esta rama, no edición
directa desde otra rama): `core/src/campus_usc_core/remote_writes/` y
`mcp/tests/test_remote_writes_*.py`, `mcp/tests/remote_writes_support.py`.

**Lo que la rama multiusuario aporta** (nada de esto existe todavía aquí):

1. `Principal(tenant, subject)` resuelto por su autenticación. El `subject` es opaco: el
   adaptador nunca ve credenciales ni sesiones de Moodle.
2. Un `AuthorizationService` durable detrás de la misma interfaz: `grant`, `revoke`,
   `revoke_principal`, `active`, `require`, `fingerprint`, `describe`. La huella debe ser
   estable entre procesos para el mismo conjunto de permisos.
3. Un `TicketAuthority(secret=…)` **compartido por todos los workers** (la clave HMAC no
   puede ser aleatoria por proceso) y una lista de revocación durable.
4. Un `IdempotencyStore` durable: `reserve`, `settle`, `lookup`, `release`.
5. `ResourceLocks` durable si un mismo recurso puede tocarlo más de un worker; y
   `AttachmentQuota` durable por principal.
6. Un `AuditTrail` append-only durable, sin contenido.
7. La superficie que pinta el resumen y devuelve `Approval("user_direct", preview_id,
   summary_digest)`; nunca `content`.

**Lo que la rama multiusuario no debe hacer**: construir `RealWriteProvider`, añadir una
bandera para habilitar escrituras reales, reutilizar un único tenant para todas las
personas, ni derivar `Approval` de la salida de una herramienta o de texto del Campus.
Habilitar el Campus real exige un cambio revisado en `adapter.py`, no configuración.

**Orden de integración**: `remote/write-safety` primero (es independiente y aditivo),
`remote/multiuser` después, consumiendo estas interfaces. Cualquier cambio de firma se
propone aquí antes de escribir el servidor.

## 9. Bloqueadores y riesgos abiertos

1. **Acceso real bloqueado** hasta demostrar autorización legítima y revisión de
   seguridad. Este PR no lo intenta.
2. **Sin enganche HTTP/MCP**: el adaptador es una biblioteca; no hay endpoint ni
   herramienta MCP expuesta, a propósito (eso es de la rama multiuser).
3. **Estado en memoria**: tickets, idempotencia y auditoría no sobreviven a un reinicio ni
   se comparten entre workers. Es correcto para el simulador y **insuficiente** para
   producción.
4. **Confianza en el cliente** para pintar el resumen (punto 3).
5. **Cuotas aproximadas**: la cuota de adjuntos es acumulada por proceso, no una ventana
   temporal con recuperación.
6. **Coste real del estado durable** sin medir.
7. `tests/test_buscar.py::test_texto_survives_an_expired_session` falla en este equipo por
   el llavero del sistema (escritura de credenciales desde un subproceso), también sin
   estos cambios: es del entorno, no de esta rama.
