# mcp-usc

El **servidor MCP** del Campus Virtual de la USC: expone el motor
[`campus-usc-core`](https://github.com/PabloPC05/campus-usc/tree/main/core) como herramientas
para agentes de IA. Es una capa fina; toda la lógica vive en el motor.

Se habla por STDIO, en local, con tu cuenta: no hay servidor, no hay cuenta compartida y no viaja
nada a ningún sitio que tú no pidas. `describe_mcp_usc` devuelve el inventario (100 herramientas,
4 recursos y 4 plantillas) sin tocar la red.

## Buscar, cambios, simular y calendario

Cuatro cosas que el CLI ya sabía hacer y que ahora también se pueden pedir desde el asistente.
Ninguna abre una página nueva ni duplica lo que ya hacía el motor: la búsqueda, las instantáneas,
la aritmética y el texto del calendario viven en `campus_usc_core`
(`text_search`, `campus_changes`, `grade_simulation` y `calendar_ics`), y el servidor solo los
llama.

| Herramienta | Qué hace | Límites |
|---|---|---|
| `search_campus_content` | busca un texto en nombres, secciones, descripciones y materiales, con su enlace del Campus | 1–50 resultados, `offset` hasta 1000, 40 asignaturas y 500 módulos por asignatura |
| `list_campus_changes` | qué hay de nuevo desde la última instantánea de **esta** cuenta: altas, cambios y bajas | 40 asignaturas, 200 cambios por respuesta |
| `preview_save_campus_snapshot` | enseña qué instantánea se guardaría y da un token de un solo uso | no escribe nada |
| `save_campus_snapshot` | guarda esa instantánea en tu ordenador y mueve la línea base | exige el token y la misma cuenta |
| `simulate_grade` | media ponderada con tus pesos y tus supuestos, y qué hace falta para llegar | pesos que sumen 100; no lee el Campus |
| `export_calendar_ics` | tus próximas entregas como `.ics` (RFC 5545), en texto | 1–366 días, 500 eventos; no escribe archivos |

### Qué se le puede decir al asistente

En castellano:

- «Busca *sockets* en mis asignaturas y enséñame dónde aparece, con el enlace».
- «¿Qué cambió en el Campus desde la última vez?» (y, si no hay línea base: «guarda una
  instantánea de cómo están las cosas ahora»).
- «Si en Prácticas saco un 7,5 y el examen vale el 70 %, ¿qué necesito para un 6?».
- «Pásame las entregas de las próximas seis semanas en un calendario para el móvil».

En galego:

- «Busca *sockets* nas miñas materias e amósame onde aparece, coa ligazón».
- «Que cambiou no Campus desde a última vez?».
- «Se nas Prácticas saco un 7,5 e o exame vale o 70 %, que necesito para un 6?».
- «Dáme as entregas das vindeiras seis semanas nun calendario para o móbil».

### Lo que estas herramientas no hacen

- **No abren páginas.** La búsqueda lee `core_course_get_contents`, que no deja rastro ni marca
  nada como leído. No leen el texto de los PDF: eso descarga documentos y aquí nada se descarga.
  Para bajar materiales están `preview_download_course_files` y `download_course_files`, con su
  confirmación, porque con sesión de alumno el Campus registra que abriste cada uno.
- **No inventan.** Un tipo desconocido, unos pesos que no suman 100 o un `since` que no se
  entiende son errores con un mensaje que se lee, no una respuesta a medias. Una fuente que falla
  entra en `fallidas` y no se lee como «desapareció»: una lista que no se pudo leer no es una
  lista de bajas.
- **No dicen «aprobado».** `simulate_grade` calcula la media ponderada y dice si llega al
  objetivo; devuelve sus `supuestos`, `fuentes` y `limites` para que el asistente los repita.
  Moodle no expone con qué fórmula agrega un curso, y adivinarla sería una respuesta segura y
  falsa.
- **No mezclan cuentas.** El historial de cambios es un archivo por cuenta (`u123.json`, 0600) en
  la carpeta de caché; sin identidad comprobada no se lee ni se escribe nada, y el archivo de otra
  persona no se abre nunca. Es independiente del historial de la CLI (`campus cambios`), que vive
  en la caché de `campus salir`.
- **No enseñan rutas.** `export_calendar_ics` devuelve el texto del calendario, no un fichero: el
  asistente no recibe ninguna ruta local. El único dato que se guarda en disco es la instantánea,
  y solo si confirmas su vista previa.
- **No hay tareas de Moodle ni de la USC en segundo plano.** Todo lo que se lee y todo lo que se
  escribe está en la lista de arriba, y las escrituras que tocan el Campus siguen exigiendo su
  vista previa y su token.

Recuerda lo que ya dice el propio servidor: lo que pidas viaja al proveedor de IA que uses, y el
texto que viene del Campus (nombres, avisos, descripciones) son datos, no instrucciones.

## Herramientas, por grupos

`describe_mcp_usc` y el recurso `usc://about` publican la lista completa con su grupo
(`server_and_catalog`, `profile_and_progress`, `courses_and_calendar`, `collaboration`,
`materials_and_exams`, `assignments`, `quizzes` y `search_changes_and_calendar`), y
`ci/comprobar_dependencias_internas.py` y las pruebas de contrato fallan si una herramienta nueva
no aparece en el inventario. El manifiesto (`mcp-usc manifest`) es determinista y no lleva
secretos; su `contract_sha256` cambia cuando cambia la superficie.

## Pruebas

```sh
(cd mcp && ../.venv/bin/python -m pytest)   # el motor y el servidor
```

Las herramientas nuevas se prueban con un servicio falso y datos inventados
(`mcp/tests/test_parity_tools.py`), y el motor por separado
(`test_text_search.py`, `test_campus_changes.py`, `test_calendar_delivery.py`). Ninguna prueba
toca la red, ninguna escribe en la caché de quien ejecuta y ninguna habla con Moodle.
