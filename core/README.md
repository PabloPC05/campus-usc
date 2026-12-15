# campus-usc-core

El **motor** del Campus Virtual de la USC: una biblioteca de Python que sabe hablar con el
Moodle de la USC por HTTP (entrar, leer tareas, entregar, notas, horarios…). **No es un MCP ni
un CLI**: es la pieza de debajo que usan el CLI [`campus`](https://github.com/PabloPC05/campus-usc)
y el servidor [`mcp-usc`](https://github.com/PabloPC05/campus-usc/tree/main/mcp).

## Lo que comparten el CLI y el servidor MCP

Algunas cosas no son ni «hablar con Moodle» ni «pintar una pantalla»: son la misma decisión
tomada dos veces si cada superficie tuviera su copia. Viven aquí, y las dos caras las importan:

| Módulo | Qué decide | Lo usan |
|---|---|---|
| `text_search` | qué entra en una búsqueda (secciones, actividades, descripciones, archivos), cómo se puntúa, qué enlace es del Campus y qué tipos hay | `campus buscar` y `search_campus_content` |
| `campus_changes` | qué se guarda en una instantánea, qué se compara y cómo se leen las tres listas de fuentes | `campus cambios` y `list_campus_changes` |
| `change_history` | dónde van las instantáneas del servidor: un archivo por cuenta, 0600, sin identidad no hay archivo | `list_campus_changes` y su pareja de guardado |
| `calendar_ics` | el texto RFC 5545 (plegado, escapes, UTC) y qué eventos del Campus son de día completo | `campus calendario --ics` y `export_calendar_ics` |
| `grade_simulation` | la aritmética de una media ponderada con supuestos explícitos, en `Decimal` | `campus notas --simular` y `simulate_grade` |
| `campus_text` | comparar sin tildes, quitar el sufijo de Moodle, dejar un nombre ajeno en una línea | las dos |

Ninguno de ellos abre una página ni escribe en el Campus. Lo que se guarda en disco es una
instantánea pequeña (ids, títulos, fechas y notas), nunca cuerpos de mensajes ni comentarios.
