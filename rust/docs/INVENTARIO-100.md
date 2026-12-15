# Inventario de las 100 herramientas del oráculo, clasificadas

Este documento no es una lista escrita a mano: lo genera el inventario versionado
(`fixtures/inventario/inventario_100.json`) que a su vez calcula la prueba
`campus-protocol/tests/inventario.rs` con lo que el árbol tiene cargado. Si alguien implementa
una herramienta y no regenera, la prueba falla con el nombre delante.

Regenerar, después de cambiar la superficie:

```
cd rust && INVENTARIO_ACTUALIZAR=1 cargo test -p campus-protocol --test inventario
```

El oráculo es `mcp-usc` #34 (`d2c5867`), del que se copió `tools/list` en
`fixtures/golden/tools_manifest.json`: 100 herramientas, 77 con
`readOnlyHint: true` (54 lecturas y las 23 previsualizaciones, que no escriben pero preparan).

## Los tres estados, que no son lo mismo

| Pregunta | Qué significa | Cuántas |
| --- | --- | --- |
| **Implementada** | hay código en este árbol que sabe contestarla | 54 |
| **Registrada** | está en una tabla de despacho: una llamada por su nombre encuentra código | 54 |
| **Anunciada** | sale en el `tools/list` del binario: es la única que un cliente MCP ve | 4 |
| **Ausente** | no hay código | 46 |

De las 54 implementadas, 4 se anuncian (las cuatro del piloto) y
50 están implementadas y registradas pero **no** anunciadas: el binario del piloto lleva un
Campus sintético que solo contesta seis funciones webservice, y anunciar ahí `list_quizzes` sería
prometer lo que ese transporte no sirve. Un servidor con el transporte HTTP real las anuncia
cambiando una constante (`HERRAMIENTAS_ANUNCIADAS`) o con `Registro::por_entorno`.

Las 16 de escritura viven en `campus-writes`, con su propio registro y su propio catálogo
copiado del oráculo: implementadas y registradas allí, **fuera** del servidor MCP. Una prueba
comprueba que ninguna está en el registro del servidor.

## Las 4 que el binario anuncia hoy

- `get_my_grades`
- `list_courses`
- `list_pending_work`
- `simulate_grade`

## Las 38 implementadas en `campus-protocol` (4 del piloto y 34 lecturas P1)

Ver `docs/PARITY-LEDGER.md`, que se genera con `make_parity_ledger.py` y cubre las 34 lecturas P1.
La última en entrar es `read_course_resource`, con la descarga por bytes del transporte
(`TransporteCampus::descargar`), techo por llamada y redirecciones validadas salto a salto.

## Las 46 ausentes, agrupadas por lo que les falta

No es el orden del oráculo: es el reparto por trabajo pendiente. Ninguna se anuncia.

### Previsualización y ejecución de acciones genéricas (2)

```
preview_student_action
execute_student_action
```

### Foros y actividades Choice (escrituras y previsualizaciones) (8)

```
preview_reply_forum_post
reply_forum_post
preview_submit_choice_response
submit_choice_response
preview_cancel_choice_response
cancel_choice_response
preview_inspect_discussion_posts
inspect_discussion_posts
```

### Descarga de ficheros del curso al disco (plan, confirmación y nombres saneados) (2)

```
preview_download_course_files
download_course_files
```

### Entregas: estado, reapertura, guardado y reemplazo de archivos (9)

```
preview_inspect_submission_status
inspect_submission_status
check_submission_reopen
preview_save_online_submission
save_online_submission
preview_delete_submission_files
delete_submission_files
preview_remove_submission
remove_submission
```

### Fuentes públicas de la USC (horarios, exámenes oficiales, grados y planes) (12)

```
list_exam_sources
search_exam_dates
list_usc_degrees
list_degree_timetables
get_degree_class_timetable
get_my_class_timetable
get_my_subjects_timetable
locate_usc_subject_codes
list_official_exam_degrees
list_official_exam_subjects
get_official_exam_dates
get_my_official_exam_schedule
```

### Cuestionarios: página del intento y las seis de escritura (9)

```
get_quiz_attempt_page
preview_inspect_quiz_attempt
inspect_quiz_attempt
preview_start_quiz
start_quiz
preview_save_quiz_answers
save_quiz_answers
preview_finish_quiz
finish_quiz
```

### Cambios, instantáneas e iCalendar (4)

```
list_campus_changes
preview_save_campus_snapshot
save_campus_snapshot
export_calendar_ics
```

## Lo que este inventario no afirma

- **No afirma paridad** de las implementadas: eso lo dicen las pruebas diferenciales contra los
  dorados del oráculo (`p1_*_cases.json`), herramienta por herramienta, y el ledger.
- **No afirma que lo ausente sea fácil**: la previsualización y la escritura necesitan el modelo
  de confirmación, la idempotencia y el `sesskey` de formularios, y las fuentes públicas necesitan
  red propia con su caché.
- **No promete plazos.** Las implementadas se prueban con los dorados de su tanda (35, 22, 33, 26 y
  26 casos según el módulo); el arnés del piloto (`benchmarks/rust_parity`) cubre además las cuatro
  del piloto con 11 casos con resultado, 10 de error y 8 de protocolo.
