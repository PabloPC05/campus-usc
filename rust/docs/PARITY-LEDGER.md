# Ledger de paridad: las 100 herramientas del oráculo

Generado por `rust/tools/python-oracle/make_parity_ledger.py` a partir de
`rust/fixtures/golden/tools_manifest.json`, que es la lista de herramientas que devuelve
el servidor Python de este mismo repositorio. No se copia a mano: si el oráculo añade
una herramienta, este script falla y obliga a decidir su destino.

Total: **100** herramientas. Implementadas y despachadas: **37** (4 del piloto y 33 lecturas P1 de la fase 2).

| Prioridad | Cuántas | Qué significa |
| --- | --- | --- |
| P0 | 4 | Implementada y con paridad verificada contra el oráculo. |
| P1 | 34 | Lectura por webservice REST, sin ficheros ni escrituras: el mismo transporte del piloto. |
| P2 | 42 | Previsualización o escritura: necesita el modelo de confirmación y sesskey de formularios. |
| P3 | 20 | Depende de un módulo que el piloto no tiene (horarios, exámenes oficiales, web pública, caché en disco, ficheros del alumno o scraping con sesión). |

Dos superficies, a propósito:

- El **binario del piloto** anuncia cuatro herramientas, porque su transporte es
  sintético y solo conoce seis funciones webservice. Anunciar más sería prometer lo que
  ese transporte no puede servir.
- El **registro** (`campus-protocol::registro`) despacha las 37 implementadas. Un
  servidor con el transporte HTTP de la fase 2 las anuncia todas con una línea; ver
  `docs/HTTP-TRANSPORT.md`.

La única lectura P1 que queda sigue aquí para que la migración total
tenga un plan contable, no para prometerla: no tiene código todavía.

## P0 — Implementada y con paridad verificada contra el oráculo.

| Herramienta | Tipo | Crate destino | Descripción del oráculo |
| --- | --- | --- | --- |
| `get_my_grades` | lectura | implementada | Lee las calificaciones propias globales o de una materia; no registra visita al informe. |
| `list_courses` | lectura | implementada | Lista las materias del usuario. No modifica matrículas ni favoritos. |
| `list_pending_work` | lectura | implementada | Lista tareas, cuestionarios y acciones pendientes del Timeline de Moodle. |
| `simulate_grade` | lectura | implementada | Media ponderada con los pesos y las notas que supongas tú, y qué haría falta para llegar. |

## P1 — Lectura por webservice REST, sin ficheros ni escrituras: el mismo transporte del piloto.

| Herramienta | Tipo | Crate destino | Descripción del oráculo |
| --- | --- | --- | --- |
| `describe_mcp_usc` | lectura | campus-core::proyecto (implementada) | Explica para qué sirve este MCP, sus límites y su modelo de seguridad, sin usar la red. |
| `auth_status` | lectura | campus-auth::lecturas (implementada) | Comprueba si la sesión local/token del Campus funciona, sin devolver secretos. |
| `list_student_capabilities` | lectura | campus-auth::capacidades (implementada) | Cataloga APIs de alumno permitidas y, con token REST, cuáles están habilitadas. |
| `call_student_read` | lectura | campus-auth::lecturas (implementada) | Ejecuta una función Moodle incluida explícitamente en la lista blanca de lecturas. |
| `get_my_profile` | lectura | campus-auth::lecturas (implementada) | Lee el perfil de la cuenta autenticada sin registrar una visita al perfil. |
| `get_my_preferences` | lectura | campus-auth::lecturas (implementada) | Lee preferencias propias; no cambia idioma, avisos ni configuración de mensajes. |
| `list_course_participants` | lectura | campus-auth::lecturas (implementada) | Lista únicamente los participantes que Moodle permite ver en una materia. |
| `list_my_groups` | lectura | campus-auth::lecturas (implementada) | Lista los grupos de la cuenta autenticada dentro de una materia. |
| `get_my_completion` | lectura | campus-auth::lecturas (implementada) | Consulta progreso y finalización propios sin marcar actividades como completadas. |
| `list_notifications` | lectura | campus-auth::lecturas (implementada) | Lista notificaciones sin marcarlas como leídas ni vaciar la cola de sesión. |
| `list_calendar_events` | lectura | campus-auth::calendario (implementada) | Lee todos los eventos visibles de un intervalo, no solo acciones del Timeline. |
| `list_my_badges` | lectura | campus-auth::lecturas (implementada) | Lista únicamente las insignias visibles de la cuenta autenticada. |
| `get_private_files_info` | lectura | campus-auth::lecturas (implementada) | Consulta cuotas y recuentos de archivos privados; no crea borradores ni descarga nada. |
| `get_quiz_attempt_review` | lectura | campus-auth::lecturas (implementada) | Lee la revisión permitida de un intento finalizado sin registrar una visita. |
| `get_quiz_best_grade` | lectura | campus-auth::lecturas (implementada) | Consulta la mejor calificación propia que Moodle permite mostrar para un cuestionario. |
| `list_upcoming_events` | lectura | campus-auth::calendario (implementada) | Lista próximos eventos accionables del calendario del Campus. |
| `get_work_item` | lectura | campus-auth::calendario (implementada) | Obtiene el detalle visible de un evento/tarea por su identificador Moodle. |
| `list_announcements` | lectura | campus-auth::mensajeria (implementada) | Lee avisos recientes de los foros de novedades/anuncios de las materias. |
| `list_conversations` | lectura | campus-auth::lecturas (implementada) | Compatibilidad: falla cerrado; usa list_messages para evitar un write oculto de Moodle. |
| `list_messages` | lectura | campus-auth::mensajeria (implementada) | Lee mensajes recibidos o enviados sin crear conversaciones ni marcarlos como leídos. |
| `list_conversation_messages` | lectura | campus-auth::mensajeria (implementada) | Lee mensajes y miembros visibles de una conversación; no envía ni borra nada. |
| `list_forums` | lectura | campus-auth::mensajeria (implementada) | Lista todos los foros visibles de las materias seleccionadas. |
| `list_forum_discussions` | lectura | campus-auth::mensajeria (implementada) | Lista discusiones de cualquier foro visible, no solo los anuncios. |
| `list_discussion_posts` | lectura | campus-auth::lecturas (implementada) | Bloqueada: Moodle puede marcar posts; usa el flujo inspect confirmado. |
| `list_course_contents` | lectura | campus-auth::contenidos (implementada) | Lista secciones, actividades, páginas, enlaces y archivos visibles de una materia. |
| `list_course_resources` | lectura | campus-auth::contenidos (implementada) | Lista archivos descargables y crea referencias locales seguras para leerlos. |
| `read_course_resource` | lectura | campus-auth::servicio | Descarga por HTTP una referencia reciente y extrae texto de PDF, Office o texto. |
| `list_assignments` | lectura | campus-auth::lecturas (implementada) | Lista tareas configuradas en Moodle, incluidos plazos y tipos de entrega. |
| `get_submission_status` | lectura | campus-auth::contenidos (implementada) | Consulta borrador, archivos, texto, feedback y permisos actuales de una entrega. |
| `search_message_contacts` | lectura | campus-auth::mensajeria (implementada) | Busca destinatarios de mensajería Moodle y devuelve IDs; no envía nada. |
| `list_quizzes` | lectura | campus-auth::lecturas (implementada) | Lista cuestionarios visibles, fechas, límites y configuración; no inicia intentos. |
| `list_quiz_attempts` | lectura | campus-auth::lecturas (implementada) | Lista los intentos propios de un cuestionario sin modificar su estado. |
| `get_quiz_attempt_summary` | lectura | campus-auth::calendario (falla cerrada) (implementada) | Bloqueada: Moodle puede procesar un timeout; usa el flujo inspect confirmado. |
| `search_campus_content` | lectura | campus-auth::busqueda (implementada) | Busca un texto en los nombres, secciones, descripciones y materiales de tus asignaturas. |

## P2 — Previsualización o escritura: necesita el modelo de confirmación y sesskey de formularios.

| Herramienta | Tipo | Crate destino | Descripción del oráculo |
| --- | --- | --- | --- |
| `preview_student_action` | lectura | campus-protocol::despacho + campus-writes | Previsualiza una acción estudiantil permitida; no la ejecuta ni cambia estado. |
| `execute_student_action` | escritura | campus-protocol::despacho + campus-writes | Ejecuta la acción Moodle exacta aprobada mediante una previsualización reciente. |
| `preview_update_activity_completion_status_manually` | lectura | campus-protocol::despacho + campus-writes | Comprueba un módulo propio con finalización manual; no cambia su estado. |
| `update_activity_completion_status_manually` | escritura | campus-protocol::despacho + campus-writes | Marca o desmarca la finalización manual del módulo propio confirmado. |
| `preview_mark_course_self_completed` | lectura | campus-protocol::despacho + campus-writes | Comprueba si Moodle permite auto-completar el curso; no cambia el progreso. |
| `mark_course_self_completed` | escritura | campus-protocol::despacho + campus-writes | Marca como completado el curso propio confirmado por Moodle y el usuario. |
| `preview_create_personal_calendar_event` | lectura | campus-protocol::despacho + campus-writes | Previsualiza un evento personal; no crea ni modifica nada en Moodle. |
| `create_personal_calendar_event` | escritura | campus-protocol::despacho + campus-writes | Crea el evento personal exacto confirmado mediante una vista previa reciente. |
| `preview_delete_personal_calendar_event` | lectura | campus-protocol::despacho + campus-writes | Verifica propietario y alcance antes de borrar un evento personal; no lo borra. |
| `delete_personal_calendar_event` | escritura | campus-protocol::despacho + campus-writes | Borra solo el evento personal o serie exactos aprobados en la vista previa. |
| `preview_create_forum_discussion` | lectura | campus-protocol::despacho + campus-writes | Resuelve foro, permisos y audiencia; no publica la discusión ni envía avisos. |
| `create_forum_discussion` | escritura | campus-protocol::despacho + campus-writes | Publica la discusión sin adjuntos aprobada para el foro y audiencia exactos. |
| `preview_reply_forum_post` | lectura | campus-protocol::despacho + campus-writes | Previsualiza una respuesta pública sin adjuntos y comprueba su audiencia. |
| `reply_forum_post` | escritura | campus-protocol::despacho + campus-writes | Publica la respuesta pública exacta aprobada mediante una vista previa reciente. |
| `preview_submit_choice_response` | lectura | campus-protocol::despacho + campus-writes | Resuelve textos visibles a opciones Choice; no guarda ninguna respuesta. |
| `submit_choice_response` | escritura | campus-protocol::despacho + campus-writes | Guarda únicamente las opciones Choice exactas aprobadas en la vista previa. |
| `preview_cancel_choice_response` | lectura | campus-protocol::despacho + campus-writes | Previsualiza retirar todas las respuestas Choice de la cuenta actual; no cambia nada. |
| `cancel_choice_response` | escritura | campus-protocol::despacho + campus-writes | Retira solo las respuestas Choice propias aprobadas en la vista previa reciente. |
| `preview_inspect_discussion_posts` | lectura | campus-protocol::despacho + campus-writes | Previsualiza abrir posts; no consulta la discusión ni cambia su lectura. |
| `inspect_discussion_posts` | escritura | campus-protocol::despacho + campus-writes | Lee posts confirmados; Moodle puede marcarlos como leídos y registrar seguimiento. |
| `preview_inspect_submission_status` | lectura | campus-protocol::despacho + campus-writes | Previsualiza inspeccionar una entrega por sesion sin abrir su pagina. |
| `inspect_submission_status` | lectura con efecto | campus-protocol::despacho + campus-writes | Abre una vez la entrega confirmada; Moodle puede registrar vista/completion. |
| `preview_save_online_submission` | lectura | campus-protocol::despacho + campus-writes | Previsualiza el reemplazo del texto online; nunca modifica la entrega. |
| `save_online_submission` | escritura | campus-protocol::despacho + campus-writes | Reemplaza el texto online por el contenido exacto previamente confirmado. |
| `preview_replace_submission_files` | lectura | campus-protocol::despacho + campus-writes | Valida y previsualiza el reemplazo completo de archivos; no sube nada. |
| `replace_submission_files` | escritura | campus-protocol::despacho + campus-writes | Sube y reemplaza el conjunto de archivos exacto previamente confirmado. |
| `preview_delete_submission_files` | lectura | campus-protocol::despacho + campus-writes | Previsualiza la eliminación de todos los archivos; conserva el texto online. |
| `delete_submission_files` | escritura | campus-protocol::despacho + campus-writes | Elimina todos los archivos de una entrega editable tras confirmación. |
| `preview_submit_assignment` | lectura | campus-protocol::despacho + campus-writes | Previsualiza el envío para calificación; nunca bloquea ni entrega el borrador. |
| `submit_assignment` | escritura | campus-protocol::despacho + campus-writes | Envía para calificación el borrador previamente revisado y confirmado. |
| `preview_remove_submission` | lectura | campus-protocol::despacho + campus-writes | Previsualiza la eliminación destructiva de toda una entrega editable. |
| `remove_submission` | escritura | campus-protocol::despacho + campus-writes | Elimina una entrega completa si la versión y permisos de Moodle lo permiten. |
| `preview_message` | lectura | campus-protocol::despacho + campus-writes | Previsualiza un mensaje Moodle y crea un token; nunca realiza el envío. |
| `send_message` | escritura | campus-protocol::despacho + campus-writes | Envía el mensaje exacto previsualizado; exige aprobación humana y token de un solo uso. |
| `preview_inspect_quiz_attempt` | lectura | campus-protocol::despacho + campus-writes | Previsualiza abrir un intento; no lo abre ni procesa su temporizador. |
| `inspect_quiz_attempt` | escritura | campus-protocol::despacho + campus-writes | Abre la vista confirmada; Moodle puede procesar el vencimiento y cambiar el intento. |
| `preview_start_quiz` | lectura | campus-protocol::despacho + campus-writes | Previsualiza el inicio de un intento; nunca activa el cuestionario ni su temporizador. |
| `start_quiz` | escritura | campus-protocol::despacho + campus-writes | Inicia el intento previsualizado; puede activar inmediatamente un temporizador. |
| `preview_save_quiz_answers` | lectura | campus-protocol::despacho + campus-writes | Previsualiza campos y valores exactos; nunca guarda respuestas en el intento. |
| `save_quiz_answers` | escritura | campus-protocol::despacho + campus-writes | Guarda las respuestas exactas ya previsualizadas sin finalizar el intento. |
| `preview_finish_quiz` | lectura | campus-protocol::despacho + campus-writes | Previsualiza la finalización irreversible de un intento; nunca lo envía. |
| `finish_quiz` | escritura | campus-protocol::despacho + campus-writes | Finaliza el intento exacto ya previsualizado; normalmente es irreversible. |

## P3 — Depende de un módulo que el piloto no tiene (horarios, exámenes oficiales, web pública, caché en disco, ficheros del alumno o scraping con sesión).

| Herramienta | Tipo | Crate destino | Descripción del oráculo |
| --- | --- | --- | --- |
| `preview_download_course_files` | lectura | campus-files | Prepara descargar los archivos de una materia a la carpeta local; no descarga nada. |
| `download_course_files` | lectura con efecto | campus-files (escribe en el disco del alumno) | Descarga los archivos confirmados; con sesión, Moodle registra que se abrieron. |
| `check_submission_reopen` | lectura | campus-writes (necesita el estado del envío) | Comprueba si el alumno puede seguir editando; nunca usa privilegios de profesor. |
| `list_exam_sources` | lectura | campus-exams | Muestra calendarios oficiales integrados y páginas/PDF configuradas por el usuario. |
| `search_exam_dates` | lectura | campus-exams | Busca evidencias de fechas en páginas/PDF oficiales USC y conserva URL/página. |
| `list_usc_degrees` | lectura | campus-public (web pública de la USC) | Lista las titulaciones actuales enlazadas por el catálogo público oficial USC. |
| `list_degree_timetables` | lectura | campus-schedules | Descubre horarios oficiales por curso desde la página USC de una titulación. |
| `get_degree_class_timetable` | lectura | campus-schedules | Consulta el horario de la titulación elegida y agrega sus centros sin mezclar planes. |
| `get_my_class_timetable` | lectura | campus-schedules (módulo horarios + web USC) | Consulta el horario usando el perfil académico local, sin pedir sus identificadores. |
| `get_my_subjects_timetable` | lectura | campus-schedules | Horario semanal solo de mis asignaturas, de cualquier curso o grado USC. |
| `locate_usc_subject_codes` | lectura | campus-public | Localiza códigos G exactos en los planes oficiales de todos los grados actuales. |
| `list_official_exam_degrees` | lectura | campus-exams | Lista las ediciones y crosswalks institucionales admitidos para resolver exámenes. |
| `list_official_exam_subjects` | lectura | campus-exams | Descubre códigos y fichas desde los planes oficiales del curso académico exacto. |
| `get_official_exam_dates` | lectura | campus-exams | Fechas oficiales de examen de materias de cualquier grado USC por código G y curso. |
| `get_my_official_exam_schedule` | lectura | campus-exams (calendario oficial) | Fechas oficiales de examen de las materias de mis cursos Moodle, de cualquier grado. |
| `get_quiz_attempt_page` | lectura | campus-pages (scraping de HTML con sesión) | Bloqueada: Moodle puede cambiar el intento al leer; usa el flujo inspect confirmado. |
| `list_campus_changes` | lectura | campus-history (instantáneas en disco) | Qué hay de nuevo desde la última instantánea guardada de tu cuenta: altas, cambios y bajas. |
| `preview_save_campus_snapshot` | lectura | campus-history | Enseña qué instantánea se guardaría y sus parámetros; no escribe nada ni envía nada fuera. |
| `save_campus_snapshot` | lectura con efecto | campus-history | Guarda la instantánea previsualizada para esta cuenta y mueve la línea base; solo local. |
| `export_calendar_ics` | lectura | campus-core::calendar_ics (RFC 5545, sin red) | Devuelve tus próximas entregas como un calendario iCalendar (RFC 5545), en texto. |

## Divergencias conocidas de las cuatro implementadas

Ninguna afecta a un caso de uso real del Campus, y todas están probadas en
`crates/campus-core/tests/micro_paridad.rs` o en la suite de protocolo.

El **empaquetado del texto** no está en esta tabla porque ya no diverge: cuando una
herramienta devuelve una lista, el oráculo manda un bloque de `content` por elemento y
el piloto hace lo mismo desde que se midió el cable de verdad
(`rust/tools/python-oracle/capturar_cable.py`, guardado en
`rust/fixtures/golden/cable_listas.json`). Antes el piloto mandaba el array en un solo
bloque, que es lo que `json.dumps` del valor daría, pero no lo que FastMCP escribe.

| Qué | Motivo | Qué hace Rust |
| --- | --- | --- |
| Horas de Madrid anteriores a 1996 | España cambió de regla ese año y portar la base de datos de husos horarios cuesta cientos de KiB | devuelve `null` en vez de inventar el desfase (`desde` 1996, `hasta` 2200) |
| Campo obligatorio ausente o de tipo equivocado (`parts`, `course_id`, `days`) | el mensaje lo produce pydantic en el oráculo | **no se copia**: el piloto contesta su propio mensaje, con la misma clase de error, la misma familia y el mismo campo. El del oráculo incrusta un `repr` de Python de los argumentos que envió el cliente (`input_value={'scale': 10}`), que una implementación en Rust no puede reproducir sin reescribir el `repr` de Python. Diferencia declarada y medida: sale como aviso en la prueba diferencial, no como grave |
| Entidades HTML5 que no aparecen en el Campus | se portó la tabla de las que sí aparecen | deja el `&nombre;` tal cual |
| Guiones bajos en un número (`1_000`) | Python los acepta en `Decimal` desde 3.6 | lo rechaza como número inválido |
| Recodificación de URL al sanear con `%XX` raros | se replica `urlencode` para los parámetros redactados | mismo resultado en los casos probados |
