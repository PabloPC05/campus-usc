# Lecturas con efecto: qué se ha demostrado y qué sigue siendo una hipótesis

El Campus se lee por HTTP y una lectura puede cambiar cosas en Moodle. Este documento
clasifica **por operación**, no por verbo, lo que el motor pide de verdad al Campus, y separa
dos cosas que suelen ir mezcladas en los comentarios del código:

- **Demostrado**: lo que el motor envía y en qué orden. Se prueba con `respx` sobre fixtures
  sintéticas y se puede reproducir en cualquier máquina
  (`mcp/tests/test_lecturas_con_efecto.py`).
- **Hipótesis**: lo que Moodle hace con esa petición (registrar la visita, marcar leído,
  activar la finalización). No se puede probar sin el Campus real, así que aquí no se afirma.

Base: `0926671` (cabeza de #13 / `integration/campus-feature-batch`). Ni una petición a
`cv.usc.es`: todo son páginas inventadas servidas por `respx`, y una URL no mockeada hace
fallar la prueba en vez de salir a la red.

## 1. El verbo no clasifica

| Forma de lectura | Petición real | Por qué el verbo engaña |
| --- | --- | --- |
| AJAX | `POST lib/ajax/service.php` con `info=<función>` | Todas las lecturas AJAX son `POST`: `mod_forum_get_discussion_posts` es un `POST` que solo lee |
| Página HTML | `GET <ruta permitida>` | Un `GET /mod/assign/view.php?action=deletedraft` **borra** un borrador |
| Descarga | `GET /pluginfile.php` | Es la única lectura que, por diseño, no abre ninguna actividad |

El motor ya no clasifica por verbo: `campus.py:1484-1492` marca como mutación un `GET` con
`action=deletedraft|removesubmission`, y como *lectura stateful* cualquier `GET` a
`/mod/assign/` o `/mod/quiz/`.

## 2. Matriz de efectos por operación

`Demostrado` cita la prueba que lo fija. `Hipótesis` es lo que queda abierto.

| Operación (servicio) | Superficie | Petición demostrada | Clase declarada | Efecto demostrado | Hipótesis pendiente |
| --- | --- | --- | --- | --- | --- |
| `inspect_my_grades(None)` | CLI `campus notas` | 1 `GET /grade/report/overview/index.php` | lectura stateful (token de un solo uso) | Vista previa = 0 peticiones; confirmada = 1 `GET`, 0 `POST`; params exactos | «Moodle registra la visita» |
| `inspect_my_grades(curso)` | CLI `campus notas <curso>` | 1 `GET /grade/report/user/index.php?id=` | lectura stateful | Ídem | Ídem |
| `inspect_forum_discussions` | CLI `campus foro` | 1 `GET /mod/forum/view.php?id=&p=` | lectura stateful | Ídem | Registra visita al foro; **«no marca ningún mensaje como leído» está sin probar** |
| `inspect_quiz_page` | CLI `campus cuestionario` | 1 `GET /mod/quiz/view.php?id=` | lectura stateful | Ídem, y un redirect **no se reintenta** (`CampusMutationOutcomeUnknown`) | Registra visita; no inicia intento |
| `inspect_submission_status` | MCP `inspect_submission_status` | **2** `GET /mod/assign/view.php` (`?action=editsubmission` y `?id=`) | lectura stateful | Las dos visitas ocurren bajo **un solo** token; la vista previa no abre nada | Vista y/o finalización |
| `inspect_quiz_attempt` | MCP `inspect_quiz_attempt` | 1 `GET /mod/quiz/attempt.php?attempt=&page=` | efecto (`WRITE`) | Un solo `GET` tras confirmar | Puede procesar el vencimiento del tiempo al abrir |
| `inspect_discussion_posts` | MCP `inspect_discussion_posts` | 1 `POST lib/ajax/service.php` `info=mod_forum_get_discussion_posts` | efecto (`WRITE`) | Vista previa = 0 peticiones; confirmada = 1 `POST` | «Puede marcar las publicaciones devueltas como leídas» |
| `list_discussion_posts` | MCP | **ninguna**: lanza `CampusCapabilityUnavailable` | — | No envía nada (`service.py:1839`) | — |
| `list_conversations` | MCP | **ninguna**: lanza `CampusCapabilityUnavailable` | — | No envía nada (`service.py:1760`) | «Moodle crea y marca favorita una conversación consigo mismo» |
| `conversation_with` | MCP | 1 `POST` `core_message_get_conversation_between_users` | lectura pura | 1 `POST`, sin token | «Leer no marca nada» |
| `list_messages` | MCP | 1 `POST` `core_message_get_messages` por página | lectura pura | Paginado; sin token | Ídem |
| `list_course_contents` (texto de etiquetas) | MCP | 1 `POST` `core_course_get_module` por lote de 50, solo en modo sesión | lectura pura | Un lote, sin abrir la página del curso (`service.py:2099`) | «No abre la página, luego no registra vista» |
| `download_course_files` (descarga directa) | MCP | `GET /pluginfile.php` | lectura stateful | Solo `pluginfile.php`; `fetch_file` rechaza cualquier otra ruta | — |
| `download_course_files` (abrir actividad) | MCP | `GET /mod/resource/view.php?id=&redirect=1` → `pluginfile.php` | lectura stateful | Una apertura por archivo nuevo; lo ya descargado no se reabre | Registra vista y puede activar finalización |
| Contexto de sesión (interno) | todas | 1 `GET /user/preferences.php` | (no es herramienta) | Se pide preferencias, **no** `/my/` | `/my/` dispara `dashboard_viewed` |

## 3. Lo que el motor ya evita (y está probado)

- **La vista previa no abre nada.** En las cuatro lecturas de página y en las tres
  inspecciones stateful, la vista previa devuelve un token y **cero** peticiones HTTP.
- **Una confirmación, un uso.** El token emitido para una acción solo se consume para esa
  acción (`_consume_action_confirmation` recibe la misma acción y el mismo payload).
- **Fuera de la lista no se pide nada.** `_READ_PAGES` (`session_forms.py:595`) y
  `_safe_form_url` (`campus.py:1425`) coinciden en las cuatro páginas; `/user/profile.php`,
  `/mod/forum/discuss.php`, `/course/view.php` o `/my/` fallan **antes** de leer la cookie.
- **Un redirect hacia el login es sesión caducada**, no un reintento: la página de login no
  se llega a pedir con la cookie vieja.
- **Un `GET` que muta no se da por bueno.** Con `action=deletedraft`, un timeout deja el
  resultado como desconocido y `do_not_retry=True`.
- **Descargas solo por `pluginfile.php`**, salvo la apertura explícita de la actividad.

## 4. Hallazgos

### F1 (medio) — «una vez» que son dos visitas

`inspect_submission_status` avisa «abrirá **una vez** la página de edición y la de la tarea»,
y envía **dos** `GET` a `/mod/assign/view.php` por cada confirmación
(`test_a_confirmed_submission_inspection_opens_the_assignment_page_twice`). No es un fallo de
seguridad —las dos visitas son las que el aviso describe—, pero un cliente que cuente
peticiones para el límite de carga verá el doble. **Recomendación**: decir «dos páginas» en el
aviso, o pedir la de edición solo si hace falta el formulario.

### F2 (bajo) — dos clases para el mismo patrón

Cuatro herramientas son «leer tocando Moodle» y se anuncian de dos maneras:

| Herramienta | `readOnlyHint` | `destructiveHint` |
| --- | --- | --- |
| `inspect_submission_status` | `false` | `false` (lectura stateful) |
| `download_course_files` | `false` | `false` (lectura stateful) |
| `inspect_discussion_posts` | `false` | **`true`** (efecto) |
| `inspect_quiz_attempt` | `false` | **`true`** (efecto) |

Ninguna se anuncia como lectura pura (eso es lo que exige la prueba
`test_no_tool_that_may_change_the_campus_is_advertised_as_read_only`), pero un cliente que
pinte en rojo las destructivas tratará distinto lo que el motor trata igual. **Recomendación**:
una sola clase `STATEFUL_READ` para las cuatro, o un campo `stateless_after` que diga qué
queda cambiado; decidirlo antes de publicar el endpoint remoto, porque cambia la interfaz.

### F3 (bajo) — dos capas de lista blanca

Las lecturas de página pasan por `_READ_PAGES` + `_safe_form_url`; `open_activity_file` usa
solo `_url` (`validate_usc_url`) y por eso puede pedir `/mod/folder/download_folder.php`, que
no está en la lista de formularios. Es deliberado (descargar una carpeta no es un formulario),
pero significa que «la lista blanca» no es una sola cosa. **Recomendación**: nombrarlas
distinto (`FORM_PATHS` / `DOWNLOAD_ENTRYPOINTS`) para que no se confundan al auditar.

### F4 (informativo) — CI verde no cubre la coherencia de versiones

En el run de #18 (`49515576646`) el job de Windows instaló `campus-usc==0.1.0` y
`campus-usc-horarios==0.1.0` junto a `mcp-usc==0.11.0`, y el paso «The four pieces share one
version and exact pins» **no aparece** en ese job. Ver §1 de `docs/REVISION-PR-13-16-21.md`
para el resto de la revisión de #18.

## 5. Pruebas de regresión

`mcp/tests/test_lecturas_con_efecto.py` (28 casos, sin red, sin datos reales):

| Qué fija | Casos |
| --- | --- |
| Una lectura de página es 1 `GET` a su ruta, 0 `POST`, con los params exactos | 4 |
| Fuera de la lista blanca no se pide nada | 5 |
| Cada una de las 4 lecturas de página: vista previa = 0 peticiones, confirmada = 1 | 4 |
| Un redirect a login es sesión caducada y no se sigue | 1 |
| Un `GET` a `/mod/quiz/` que redirige no se reintenta | 1 |
| Un `GET` con `action=deletedraft` es mutación, no lectura | 1 |
| La inspección de entrega confirmada abre la tarea dos veces | 1 |
| Una lectura AJAX es un `POST`: clasificar por función, no por verbo | 1 |
| La inspección stateful de un debate no se llama antes del token | 1 |
| Ninguna herramienta con efecto se anuncia como lectura pura | 1 |
| La lista blanca de lectura y la del gateway coinciden | 4 |
| El contexto de sesión usa preferencias y no `/my/` | 1 |
| Sin sesión, una lectura falla en cerrado | 2 |

Se comprobó que no son vacías: cambiando `inspect_discussion_posts` a `READ_ONLY` la prueba de
clasificación falla con el nombre de la herramienta.

## 6. Límites de esta evidencia

- Nada se ha ejecutado contra `cv.usc.es`: ni sesión, ni MFA, ni dispositivo, ni datos reales.
- Lo «demostrado» es el **comportamiento del motor** (verbo, ruta, número de peticiones,
  puerta de confirmación). Lo que Moodle hace con la petición sigue siendo hipótesis, y así
  está marcado en la matriz.
- Los tiempos frío/caliente de estas rutas no se midieron aquí: la medición reproducible vive
  en `benchmarks/rutas_calientes.py`, que mide el motor y la caché local, no el Campus.
- Un Moodle distinto (versión, plugins, finalización condicional) puede cambiar los efectos:
  el recurso `usc://compatibility` (`campus_usc_core/experience.py`) sigue siendo el sitio
  donde eso se declara.
