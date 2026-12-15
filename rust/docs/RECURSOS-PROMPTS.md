# Recursos y prompts: lo que el piloto sirve, y lo que no

El oráculo Python anuncia tres capacidades MCP: `tools`, `resources` y `prompts`. El piloto Rust
solo anunciaba la primera. Este documento cuenta cómo se cerró esa parte del hueco de paridad, qué
se copió del oráculo y —esto es lo importante— **qué se dejó fuera y por qué**.

| Superficie | Oráculo | Piloto | Estado |
| --- | --- | --- | --- |
| Herramientas | 100 | 4 | sin cambios en esta línea |
| Recursos | 4 | **2** | `usc://safety`, `usc://workflows`; los otros dos, excluidos con motivo |
| Prompts | 4 | **4** | los cuatro, con sus argumentos y sus valores por defecto |

## De dónde sale el texto

Nada de esto se reescribió a mano. `rust/tools/python-oracle/make_recursos_prompts_goldens.py`
habla con el propio código Python del repositorio (no con la USC, no con la red) y copia a
`rust/fixtures/protocol/`:

| Fichero | Qué guarda |
| --- | --- |
| `recursos/lista.json` | las cuatro entradas de `resources/list` del oráculo, en su orden |
| `recursos/cuerpos.json` | el texto y el `mimeType` de los dos recursos servidos |
| `prompts/lista.json` | las cuatro entradas de `prompts/list`, con sus argumentos |
| `prompts/casos.json` | 28 llamadas reales a `prompts/get`: el texto que devuelve o el error con el que rechaza |

Los cuerpos salen de `core/src/campus_usc_core/experience.py` (`safety_guide`, `workflow_catalog` y
los cuatro constructores de prompt) y las descripciones de la superficie, de
`mcp/src/mcp_usc/server.py`. El cuerpo de un recurso es el que FastMCP pone en `contents[0].text`;
el de un prompt, el que pone en `messages[0].content.text`, con los valores ya interpolados.

Para regenerarlos, con un intérprete que tenga `mcp` y `pydantic` fijados por `constraints.txt`:

```bash
PYTHONPATH=core/src:src:mcp/src python3 rust/tools/python-oracle/make_recursos_prompts_goldens.py
```

El script comprueba que el oráculo sigue devolviendo los cuatro recursos y los cuatro prompts en el
mismo orden, y falla si alguno cambia de sitio.

## Los cuatro prompts: todos dentro

Los cuatro se sirven porque los cuatro son texto local: no leen una sesión, no miran una caché en
disco y no ejecutan ninguna herramienta. Se contestan igual con el Campus sintético encendido que
con el servidor cerrado, y hay una prueba que lo compara.

| Prompt | Argumentos | Valores por defecto |
| --- | --- | --- |
| `daily_briefing` | `days`, `include_archived` | `7`, `false` |
| `exam_planning` | `academic_year` (obligatorio) | — |
| `assignment_review` | `course_query`, `days` | `""` (que el texto convierte en «todas mis asignaturas»), `60` |
| `prepare_assignment_submission` | `assignment_id` (obligatorio), `intended_change` | —, `"revisar la entrega"` |

Un prompt es **consejo para el asistente**, no una afirmación sobre el inventario de este binario.
`exam_planning` habla de `get_my_official_exam_schedule`, que el piloto no tiene, y
`prepare_assignment_submission` habla de las `preview_*`: el asistente que las reciba pedirá una
herramienta que no está y el cliente le dirá que no existe. Eso es una limitación visible y
honesta. Un recurso que **afirma** «este servidor tiene 100 herramientas» es otra cosa, y es lo que
viene en el apartado siguiente.

### Validación: se copia el mensaje, no el envoltorio

El orden y el texto de las validaciones son los del oráculo, porque son texto del repositorio:

| Caso | Mensaje (idéntico al oráculo) |
| --- | --- |
| `days` fuera de `1..=90` | `days debe estar entre 1 y 90` |
| `academic_year` mal formado o no consecutivo | `academic_year debe tener formato consecutivo YYYY/YYYY` |
| `course_query` de más de 200 caracteres | `course_query no puede superar 200 caracteres` |
| `assignment_id` no positivo | `assignment_id debe ser un entero positivo` |
| `intended_change` en blanco | `intended_change no puede estar vacío` |
| `intended_change` de más de 2000 caracteres | `intended_change no puede superar 2000 caracteres` |
| falta un argumento obligatorio | `Missing required arguments: {'academic_year'}` |

Lo que **no** se copia es el envoltorio de pydantic, y el piloto ya declara esa divergencia para
las herramientas (`docs/PILOT.md`, «Mensajes de validación de forma de argumento»):

| Divergencia | Por qué | Qué hace Rust |
| --- | --- | --- |
| Código JSON-RPC del error | el oráculo contesta `-32602` para unas validaciones y `0` para otras, según por dónde las saque pydantic | siempre `-32602`, que es el código correcto para parámetros inválidos |
| Mensaje de un tipo equivocado | lo redacta pydantic en inglés y con su formato | `days tiene que ser un entero`, `include_archived tiene que ser booleano` |
| `academic_year` con dígitos no ASCII | el `\d` de Python acepta dígitos de otros alfabetos | solo dígitos ASCII; cualquier otra cosa es el mensaje de formato |
| Argumento de otro prompt | pydantic rechaza el que no conoce | también, con `argumento no reconocido para <prompt>: <clave>` |

`days` y `assignment_id` aceptan un número entero, un decimal exacto o el texto de un entero, como
la coerción suave de pydantic: el oráculo contesta lo mismo a `{"days": 7}` y a `{"days": "7"}`, y
hay un caso dorado para cada uno.

## Los dos recursos que se quedan fuera

El piloto anuncia **dos** de los cuatro recursos del oráculo. Los otros dos no se anuncian, no se
sirven y su `resources/read` contesta un error que explica el motivo y remite a este documento.

| Recurso | Por qué no se sirve |
| --- | --- |
| `usc://about` | su cuerpo es `project_overview()`: el inventario del **proyecto Python**, con `tool_inventory.total = 100`, los 100 nombres de herramienta agrupados por capacidad y `mcp_surface.tools = 100`. Servido tal cual desde este binario, afirmaría que existen `send_message`, `submit_assignment` o `start_quiz`, que aquí no están; y reescribirlo con las cuatro de verdad no sería copiar el oráculo, sería inventar un cuerpo nuevo. |
| `usc://compatibility` | su cuerpo es `compatibility_overview()`: declara el SDK `mcp-python 1.29.x`, un intérprete `python >= 3.11`, la matriz de CI `3.11`/`3.13` y `tools: 100`. Aquí el SDK es `rmcp`, no hay Python y hay cuatro herramientas. |

La regla que decide no es «¿es texto local?» —los dos lo son— sino **«¿el cuerpo se puede servir sin
mentir sobre este binario?»**. Es la misma regla que ya aplican las instrucciones del saludo
(`crates/campus-cli/src/servidor.rs`, `instrucciones`) y la prueba
`la_orden_manifest_imprime_solo_las_cuatro_herramientas`, que existe justamente para que las 100
herramientas del oráculo no salgan por el cable.

### La consecuencia que hay que decir en voz alta

`usc://workflows` **sí** se sirve, y su cuerpo es el del oráculo carácter a carácter: dentro lleva
`resources: {about, safety, compatibility, workflows}`, los cuatro `uri` canónicos del proyecto. Un
cliente que lea ese catálogo y pida `usc://about` recibirá el error explicativo, no un cuerpo.

Se prefiere eso a las dos alternativas: reescribir el catálogo para quitarle dos entradas —que ya
no sería el texto del oráculo— o no servir el catálogo, que dejaría el piloto con un solo recurso.
Si el integrador prefiere lo contrario, el cambio es una constante
(`campus_protocol::recursos::SERVIDOS`), pero entonces `usc://workflows` deja de ser paridad.

## Dónde vive cada cosa

| Pieza | Fichero |
| --- | --- |
| Contrato de recursos | `crates/campus-protocol/src/recursos.rs` |
| Contrato de prompts y sus validaciones | `crates/campus-protocol/src/prompts.rs` |
| `capabilities` y los cuatro manejadores MCP | `crates/campus-cli/src/servidor.rs` |
| Entradas del saludo (`resources`, `prompts`) | `crates/campus-cli/src/servidor.rs`, `instrucciones` |
| `campus-mcp-rs manifest` | `crates/campus-cli/src/ordenes.rs` |

`campus-protocol` no conoce `rmcp`: expone el contrato en valores JSON y en texto, y es
`campus-cli` quien lo envuelve en los tipos del SDK. Así el contrato se prueba sin arrancar un
servidor y sin que una versión del SDK pueda colarse en una comparación.

## Las pruebas que lo fijan

| Prueba | Qué afirma |
| --- | --- |
| `paridad_recursos_prompts::la_lista_de_recursos_es_la_del_oraculo` | `uri`, `name`, `title`, `description` y `mimeType`, campo a campo, en el orden del oráculo |
| `paridad_recursos_prompts::los_recursos_excluidos_estan_declarados_y_no_se_sirven` | los dos excluidos existen en el oráculo, no se sirven, no se anuncian y tienen motivo |
| `paridad_recursos_prompts::los_cuerpos_son_los_del_oraculo` | el cuerpo de cada recurso servido, carácter a carácter, y su `mimeType` |
| `paridad_recursos_prompts::la_lista_de_prompts_es_la_del_oraculo` | nombre, título, descripción y argumentos con su `required`, en orden |
| `paridad_recursos_prompts::cada_caso_de_prompt_da_el_texto_o_el_error_del_oraculo` | los 28 casos: o el texto exacto, o el mensaje exacto |
| `paridad_recursos_prompts::todo_prompt_tiene_caso_sin_argumentos_y_su_descripcion` | cada prompt tiene su caso por defecto y como mucho un argumento obligatorio |
| `stdio::el_saludo_anuncia_recursos_y_prompts` | las capacidades por el cable, con la forma del oráculo |
| `stdio::los_recursos_se_listan_y_se_leen_por_stdio` | `resources/list` y `resources/read` contra el binario |
| `stdio::los_recursos_excluidos_se_explican_en_vez_de_fingirse` | el error de los dos excluidos y el de un `uri` inventado |
| `stdio::los_prompts_se_listan_y_se_renderean_por_stdio` | `prompts/list` y `prompts/get`, incluido que no se cuela `resultType` en un cliente 2025-06-18 |
| `stdio::los_argumentos_invalidos_de_un_prompt_se_rechazan` | los mensajes de validación por el cable |
| `stdio::recursos_y_prompts_no_dependen_del_modo_fixtures` | las dos ramas del binario contestan lo mismo |
| `stdio::el_manifiesto_publica_recursos_y_prompts_servidos` | `manifest` cuenta 4/2/4 y no arrastra el inventario del oráculo |

## Lo que esta línea no toca

- Las cuatro herramientas anunciadas, sus esquemas y sus respuestas.
- El modo cerrado por defecto y el interruptor `CAMPUS_USC_RS_FIXTURES`.
- El correo opt-in (`CAMPUS_USC_RS_CORREO`) y su herramienta de estado.
- El paquete Python: ni `core/`, ni `mcp/`, ni `src/`, ni `constraints.txt`.
