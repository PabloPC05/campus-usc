# Fuentes públicas: qué hay portado, qué no, y qué no demuestran las pruebas

Esta es la documentación de la línea de **fuentes públicas** de la fase 2: el crate
`campus-public` y su binario `campus-fuentes`. Cubre lo que el oráculo Python lee sin sesión
del alumno —horarios, exámenes oficiales, catálogo de grados, planes de estudio— más el
iCalendar, que no necesita ni red ni sesión. El mapa de las 100 herramientas sigue estando en
`PARITY-LEDGER.md`; aquí está el detalle de estas.

## Lo que este crate es y lo que no

Es:

- dominio de fuentes públicas **sin red**: un DOM mínimo, la política de destinos de la USC y
  los parsers de las cuatro páginas;
- **RFC 5545** en texto puro (`export_calendar_ics`), sin `zoneinfo` y sin reloj propio;
- la **caché pública** con TTL, tope de bytes y `stale-if-error`, separada de la descarga;
- una **CLI funcional** (`campus-fuentes`) con sus subcomandos, su autocompletado y su
  inventario, escrita para que `campus-cli` la registre con una línea.

No es:

- un cliente de la web real de la USC: **no hay TLS** (ver «La costura de red»);
- un lector de PDF (el oráculo usa `pypdf`; aquí no hay extractor);
- nada que necesite sesión, cookies, llavero o credenciales. Si una función de aquí las
  necesitara, no estaría aquí.

## Inventario de fuentes

| Fuente | Estado | Herramientas del ledger | Módulo del oráculo |
| --- | --- | --- | --- |
| iCalendar RFC 5545 | portado, con dorados | `export_calendar_ics` | `calendar_ics.py` |
| Caché pública | portada, con pruebas | (soporte de las P3) | `public_http_cache.py` |
| Lectura de página pública | portada, con dorados | `search_exam_dates`, `list_exam_sources` | `public_web.py` |
| Política de destinos | portada, con dorados | (transversal) | `security.py` |
| Catálogo de grados y códigos G | portado, con dorados | `list_usc_degrees`, `locate_usc_subject_codes`, `list_official_exam_degrees` | `degree_catalog.py`, `exam_catalog.py` |
| Planes de estudio | portado, con dorados | `list_official_exam_subjects` | `study_plans.py` |
| Horarios de clase | portado, con dorados | `list_degree_timetables`, `get_degree_class_timetable`, `get_my_class_timetable`, `get_my_subjects_timetable` | `class_timetables.py` |
| Calendario oficial de exámenes | portado, con dorados | `get_official_exam_dates`, `get_my_official_exam_schedule` | `exam_calendar.py`, `official_exams.py` |
| Transporte HTTPS a la USC | **pendiente**: solo loopback | — | — |
| PDF de convocatorias | **pendiente**: no hay extractor | `search_exam_dates` (parte PDF) | `pypdf` |
| Historial por identidad | **fuera de esta línea** | `list_campus_changes`, `save_campus_snapshot` | `change_history.py` |

Las filas marcadas como portadas tienen su módulo, su fixture y su prueba. Las que dicen
`pendiente` no se anuncian en ningún sitio: el inventario de la CLI (`campus-fuentes fuentes`)
las enseña como pendientes con su motivo, y una prueba comprueba que el aviso de los fixtures
sintéticos sigue ahí.

## Piezas portadas y con qué se prueban

| Módulo Rust | Oráculo | Prueba |
| --- | --- | --- |
| `ics` | `calendar_ics.py` | `tests/paridad_publica.rs` (momentos, nombres, uids, escapado, plegado, UTC, desfases, calendario completo) |
| `cache` | `public_http_cache.py` | unidad + `tests/paridad_publica.rs` (resúmenes) |
| `web` | `public_web.py` | `tests/paridad_publica.rs` (páginas, búsqueda, fechas) |
| `url` | `security.py` | `tests/paridad_publica.rs` (tabla de URLs) |
| `html` | (BeautifulSoup) | unidad en `src/html.rs` |
| `texto` | `campus_text.py` | unidad en `src/texto.rs` |
| `http` | `PublicUscClient.fetch`, `SafePublicHttpFetcher.get` | `tests/loopback.rs` |
| `catalogo` | `degree_catalog.py`, `exam_catalog.py` | `tests/paridad_catalogo.rs` |
| `planes` | `study_plans.py` | `tests/paridad_catalogo.rs` |
| `horarios` | `class_timetables.py` | `tests/paridad_horarios.rs` |
| `examenes` | `exam_calendar.py`, `official_exams.py` | `tests/paridad_examenes.rs` |
| `subcomandos` | `mcp_usc/cli.py` (órdenes) | `tests/cli.rs` |

Recuento: **135 pruebas** en el crate (52 de unidad, 13 de paridad del ics, 8 de loopback, 15 de
CLI, 10 del catálogo y los planes, 21 de horarios y 16 de exámenes), con 189 casos de dorado en
horarios, 119 en exámenes y los de `public_cases.json` en ics, páginas, búsqueda, URLs y caché.

## Qué queda fuera de cada parser, con su motivo

Ningún parser descarga nada: reciben el HTML ya guardado. Todo lo que en el oráculo hace la
petición, la caché o el reloj se queda en la capa de red, que aquí es un trait.

| Módulo | Fuera, y por qué |
| --- | --- |
| `catalogo` | `UscDegreeCatalogClient` y `fetch_catalog` (red y caché); `locate_subject_codes` (recorre todas las titulaciones: orquestación con cliente); `DegreeSubjectSearch` y su persistencia (estado en disco) |
| `planes` | `UscStudyPlanClient` (red); `discover_study_plan_endpoint` (necesita descargar la página); `parse_study_plan_sheet_html` (necesita el texto plano con jerarquía que este DOM no expone) |
| `horarios` | `UscClassTimetableClient` entero (red, caché de descubrimiento en disco, concurrencia); `discover_timetable_year_endpoint` (valida una respuesta ya descargada por el cliente) |
| `examenes` | `UscExamCalendarClient` (red y caché); la resolución por ficha (`_fill_from_subject_sheets`, `_resolve_candidate`); `StudentSubjectSearch` y su persistencia |
| todos | `search_exam_dates` en su parte de PDF: el oráculo usa `pypdf` y aquí no hay extractor |

## Cómo se prueba

```bash
cd rust
cargo test -p campus-public                     # unidad + paridad + loopback + CLI
cargo clippy -p campus-public --all-targets -- -D warnings
```

Los dorados se regeneran con el oráculo del repositorio (necesita el entorno de
`constraints.txt`; no toca la red):

```bash
PYTHONPATH=core/src python3 rust/tools/python-oracle/make_public_goldens.py
```

El servidor de loopback (`http::ServidorLoopback`) sirve los mismos bytes que un fixture desde
`127.0.0.1`, admite cambiar una ruta en caliente y apunta cada petición: con eso se prueba la
revalidación condicional (`If-None-Match` → 304) y la copia degradada ante un 500, sin salir de
la máquina.

## Lo que estas pruebas NO demuestran

- **No demuestran compatibilidad con la web real de la USC.** Todos los HTML son sintéticos y
  están escritos a mano para ejercitar los selectores que usa el oráculo. Una página real con
  otro marcado puede romper el parser y ninguna prueba de aquí se enteraría.
- **No demuestran que la política de destinos baste** para un cliente que navegue de verdad:
  aquí no hay TLS ni resolución de nombres.
- **No cubren PDF.** `search_exam_dates` en el oráculo lee PDF con `pypdf`; la parte de PDF de
  esa herramienta queda sin portar y así se dice en el inventario.

## Divergencias conocidas

| Qué | Motivo | Qué hace Rust |
| --- | --- | --- |
| Microsegundos en un instante | el instante tiene precisión de segundo | se trunca; solo cambia el orden entre dos eventos del mismo segundo |
| Fechas de Madrid fuera de 1996–2200 | `campus_core::madrid` declara esa ventana y no inventa el desfase histórico | `momento()` devuelve `None` donde el oráculo devolvería la hora con la regla antigua |
| Tesauro de entidades HTML | se porta la tabla de 60 entidades que aparecen en la USC, no la HTML5 entera | una entidad desconocida se queda como está, igual que `html.unescape` |
| `\w` de la búsqueda | se usan letras y números Unicode, sin la tabla de `regex` | mismo resultado en los casos probados |
| Pausa de cortesía entre documentos | el oráculo duerme 250 ms entre peticiones | la pausa es del cliente, no del parser: se pasa como parámetro |
| `\d` de Python es Unicode | los patrones de rutas y códigos exigen cifras ASCII | un `is-type-٢٠٤١١` o un `rowspan="٣"` se rechazan en vez de aceptarse |
| `int()` acepta `3_0` | los guiones bajos numéricos son de Python | `rowspan="3_0"` da «rowspan no numérico» |
| `NaN`/`Infinity` en un JSON AJAX | `json.loads` los admite y `serde_json` no | la respuesta se rechaza como JSON inválido |
| Un `<template>` de Vue | `get_text` de BeautifulSoup excluye su texto | el DOM lo lee como texto normal; ningún fixture lo ejercita |
| Una semana que cruza a un 29 de febrero | el oráculo deja escapar el `ValueError` de `datetime` | devuelve «semana con fecha no válida» |
| `_normalise_label` pliega con `casefold`→`NFKD` | el port usa `NFKD`→`casefold` | solo cambia con ligaduras mayúsculas raras en una cabecera |
| Comparar una firma con oportunidades mezcladas (`null` y texto) | Python lanza `TypeError` | el port ordena `null` antes que cualquier texto |

### Hallazgo que no es de esta línea

`campus_core::madrid::ultimo_domingo` calcula el último domingo de marzo y de octubre **un día
tarde**: resta `weekday` en vez de `(weekday + 1) % 7`. Consecuencia: en la ventana de 24 horas
que va de la 01:00 UTC del último domingo de marzo a la del lunes siguiente, y en la simétrica
de octubre, `isoformat` devuelve una hora con un desfase de una hora. Comprobado contra
`zoneinfo`:

| Instante | Madrid real | Fórmula del piloto |
| --- | --- | --- |
| 2026-03-29 12:00Z | +2 h | +1 h (cree que el verano empieza el 30) |
| 2026-10-25 12:00Z | +1 h | +2 h (cree que el verano acaba el 26) |

No se toca aquí porque `campus-core` no es de esta línea: el arreglo es una expresión
(`(dia_semana + 1) % 7`) y en este crate está aplicado y cubierto por los dorados de `ics`.

## La costura de red

`http::FuenteHttp` es un trait síncrono de una función, como `campus_auth::TransporteCampus` en
el piloto. Lo que existe es `ClienteLoopback`:

- habla HTTP/1.1 en claro **solo con `127.0.0.1`**, y lo dice con un error propio cuando la URL
  es buena pero necesita TLS;
- no manda cookies ni `Authorization` aunque se las pasen;
- acota el cuerpo mientras lee (`max_bytes`), no después;
- fija el host antes de la primera petición y no sigue una redirección a otro host.

Lo que falta para la web real es un adaptador HTTPS (verificación de certificado y de host,
`rustls` o equivalente) y la pausa entre peticiones. Eso es distribución y revisión propias, no
un detalle escondido en este módulo.

## La CLI

```bash
campus-fuentes --help
campus-fuentes fuentes                       # inventario en JSON (o --humano)
campus-fuentes ics entregas.json --desde 2026-01-01 --hasta 2026-12-31 --ahora 1765000000
campus-fuentes simular '{"parts":[{"name":"Prácticas","weight":30,"grade":7.5}]}'
campus-fuentes buscar pagina.html --consulta "examen redes" --max 3
campus-fuentes catalogo catalogo.html
campus-fuentes planes plan.html --url https://www.usc.gal/gl/course/20872/study-plan-by-course/2026
campus-fuentes horarios grado.html --url https://www.usc.gal/gl/estudos/graos/titulacions/<slug>
campus-fuentes horarios indice.html --indice
campus-fuentes semana semana.html --url <endpoint AJAX> --desde 2026-02-09 --hasta 2026-02-13
campus-fuentes examenes calendario.html [--plan 19955] [--materia "Redes"]
campus-fuentes ficha ficha.html --url <ficha oficial de la materia>
campus-fuentes completar bash
```

Los cuatro parsers leen un fichero que ya tienes y validan la ruta de la fuente, así que
`planes`, `horarios`, `semana` y `ficha` aceptan `--url`; `catalogo` y `examenes` tienen una URL
institucional por defecto y `semana`/`ficha` la exigen porque son recursos por curso y por
materia. Sin `--url`, el error dice qué forma tiene la URL que falta.

Salida JSON por defecto, `--humano` para texto de terminal. Códigos: 0 bien, 1 la orden falló,
64 uso incorrecto, 70 fallo interno. `ics` y `simular` no abren ningún socket; `buscar` lee un
fichero local; `completar` escribe un guion de shell.

La CLI está escrita como funciones ([`subcomandos::despachar`]) además del binario, para que
`campus-cli` la registre sin duplicar el análisis de argumentos: ver
`docs/DELTA-INTEGRADOR.md`.
