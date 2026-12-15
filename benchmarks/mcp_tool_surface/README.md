# La superficie del MCP, medida

Qué hay hoy en `mcp-usc`, qué añade #18, y qué pasaría si la misma capacidad se publicara como
nueve módulos en vez de cien herramientas. Todo lo que hay aquí se ejecuta en local, sin red y
sin datos reales: fixtures sintéticas, ids inventados y ningún acceso al Campus.

Lo que **no** hay aquí: ninguna tasa de acierto de un modelo. No se ha ejecutado ningún LLM ni
se ha llamado a una API de pago, así que no se publica ninguna cifra de acierto. Lo que se mide
es la superficie —bytes, esquemas, efectos, cuántas decisiones pide y si su texto distingue— y
eso sí es reproducible.

## Qué hay en este directorio

| Fichero | Qué es |
| --- | --- |
| `superficie.py` | Inventario de la superficie real, leído de `build_manifest()`. Tabla, `--json`, `--md` y comprobación de paridad. |
| `variante_modular.json` | La hipótesis: 9 módulos, 26 operaciones, cada una con las herramientas explícitas que resuelve. |
| `variante.py` | Prototipo de adaptador: traduce `(módulo, operación, argumentos)` a la herramienta explícita y aplica las guardas. No registra nada en `server.py`. |
| `nuevas_18.json` | Las 6 herramientas de #18 copiadas de su manifiesto, con commit, para poder medir 100 sin fusionar nada. |
| `tareas.json` | 40 tareas sintéticas con las herramientas que las resuelven. |
| `benchmark.py` | Las tres estrategias, medidas. `--verificar` falla si algo deja de cumplirse. |
| `../../mcp/tests/test_superficie_modular.py` | Los invariantes que no se negocian: paridad, ids estables, confirmación, sin red. |

```bash
python3 benchmarks/mcp_tool_surface/superficie.py        # inventario, con paridad al final
python3 benchmarks/mcp_tool_surface/benchmark.py         # tabla comparativa
python3 benchmarks/mcp_tool_surface/benchmark.py --json  # para comparar dos ejecuciones
python3 benchmarks/mcp_tool_surface/benchmark.py --verificar
```

## El inventario: 94 hoy, 100 con #18

El recuento no se mantiene a mano: sale de `build_manifest()`, que es el contrato que el
servidor ya publica. Con la proyección de #18 son 100 registros y **ninguno se queda sin
módulo**. El efecto de cada herramienta se clasifica por sus anotaciones, no por su nombre,
porque es lo que un cliente lee:

| efecto | cuántas | anotaciones | qué significa |
| --- | --- | --- | --- |
| `lectura` | 54 | readOnly, idempotente | repetirla da lo mismo |
| `vista_previa` | 23 | readOnly, **no** idempotente | no cambia nada, pero es el paso obligatorio antes de una escritura |
| `lectura_con_efecto` | 3 | no readOnly, no destructiva | deja rastro (vista, completion) sin borrar nada |
| `escritura` | 20 | destructiva, no idempotente | cambia el Campus |

El detalle que importa: las 23 vistas previas se anuncian `readOnlyHint=True`. Un cliente que
solo mire esa pista las deja correr sin preguntar, y una vista previa **no** es una lectura
cualquiera: es el paso que el servidor exige antes de escribir. Las cuatro combinaciones que
aparecen no son casualidad: el servidor las declara con cuatro constantes (`READ_ONLY`,
`PREVIEW`, `STATEFUL_READ`, `WRITE`) en `mcp/src/mcp_usc/server.py`, y este inventario clasifica
con esas constantes, nunca con el nombre de la herramienta.

## Las tres estrategias

- **explícitas**: las 100 herramientas tal cual, con su esquema completo. Es lo que hay hoy.
- **módulos**: 9 herramientas (`campus_sesion`… `campus_buscar`), cada una con un enum cerrado
  de operaciones y, cuando la operación agrupa varias herramientas, un enum cerrado de
  herramienta. El nombre de la operación es estable (`trabajo.entregar`) y no se renombra.
- **descubrimiento**: 2 herramientas (`campus_catalogo`, `campus_operacion`) y el catálogo se
  pide cuando hace falta.

## Resultados

Medidos en un Mac con CPython 3.14; los bytes son exactos y deterministas, las latencias son
medianas de 15 repeticiones y por eso dependen de la máquina.

| estrategia | herramientas | operaciones | bytes de `tools/list` | extra | tokens≈ | listar (ms) | cobertura | decisiones/paso | llamadas/tarea |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| explícitas | 100 | 100 | 60 799 | 0 | 15 200 | 1,03 | 1,00 | 1,00 | 1,30 |
| módulos | 9 | 26 | 20 558 | 0 | 5 140 | 0,11 | 1,00 | 2,94 | 1,30 |
| descubrimiento | 2 | 26 | 893 | 6 529 | 224 | 0,005 | 1,00 | 1,94 | 2,30 |

Los tokens son una estimación declarada (un byte de cada cuatro, hacia arriba), no un
tokenizador: sirven para comparar estas tres filas entre sí, no para hablar de precios ni de
modelos. «Cobertura» es la paridad: la proporción de las 100 herramientas a las que la variante
llega. Sale 1,00 o el programa falla.

**Bytes.** Los módulos publican un tercio (34 %) de lo que publican las herramientas
explícitas, y el descubrimiento un 1,5 % más una consulta al catálogo de 6 529 bytes. Esto es lo
único que la variante modular arregla de verdad: el coste de contexto de saber qué hay.

**Decisiones.** Publicar menos nombres no reduce las decisiones, las mueve. Con 100 nombres hay
una elección (el nombre). Con 9 módulos hay dos (módulo y operación) y una tercera cuando la
operación agrupa diez herramientas (`trabajo.entregar`): 2,94 de media. El descubrimiento baja a
1,94 porque el catálogo ya viene con `módulo.operación` escrito, pero paga una llamada más por
conversación (2,30 de media).

**Latencia.** Un milisegundo como mucho en el caso peor, y el servidor real ya tarda eso en
publicar su contrato. A esta escala la latencia no decide nada: los bytes sí.

### ¿El texto distingue lo que hay que elegir?

Esta parte no adivina qué candidato ganaría una tarea: cada tarea de `tareas.json` declara qué
herramienta la resuelve, y se compara la puntuación del candidato correcto con la del mejor de
sus rivales. Hay tres desenlaces y son distintos a propósito:

- **distinguida**: el correcto puntúa más que cualquier rival en todos sus pasos,
- **colisión**: alguien puntúa igual o más; el texto no separa dos candidatos,
- **sin señal**: el correcto no puntúa nada porque la pregunta no usa vocabulario del dominio.

| estrategia | tareas | distinguidas | colisión | sin señal | rivales (media) |
| --- | --- | --- | --- | --- | --- |
| explícitas | 40 | 17 | 22 | 1 | 2,85 |
| módulos | 40 | 34 | 5 | 1 | 1,15 |
| descubrimiento | 40 | 28 | 10 | 2 | 1,53 |

Con 100 nombres planos, el texto separa el candidato correcto en 17 de 40 tareas, y de media
2,85 candidatos puntúan al menos como el correcto. Con 9 módulos, en 34 de 40 y 1,15 rivales.
Dicho claro: **la primera decisión es mucho más fácil con módulos; la fina no desaparece, se
mueve al enum**, y ahí el texto disponible es el `resumen` de la operación, que el JSON Schema no
transporta por valor (un `enum` no lleva descripción). Por eso el descubrimiento, que sí lleva
`módulo.operación` y su resumen en el catálogo, queda entre los dos.

La colisión más repetida de la superficie explícita es estructural: cada pareja
`preview_X` / `X` comparte la descripción palabra por palabra y solo se distingue por un prefijo
que ninguna pregunta usa. No es un fallo del servidor —el prefijo es el contrato— pero sí es
cierto que la superficie no se distingue sola: el cliente tiene que conocer la convención.

**Calidad del instrumento.** Se informa aparte cuántas veces un resolvedor léxico ingenuo elige
la herramienta declarada: 24/40 en explícitas, 34/40 en módulos, 28/40 en descubrimiento. Es una
cota de la medida, no del servidor: si el resolvedor acierta poco, sus empates valen menos. La
tabla de vocabulario bilingüe (nombres en inglés, prosa en castellano) está declarada entera en
`benchmark.py` y no se ajusta por tarea.

## La variante modular, en concreto

9 módulos, 26 operaciones, 100 herramientas alcanzadas. Las operaciones no son 25 porque la
pasarela genérica del alumno tiene una lectura y una escritura, y una escritura sin su vista
previa en la misma operación rompe la regla que el servidor exige: `sesion.alumno` (leer) y
`sesion.alumno_accion` (escribir). Retirar esa pasarela —que los módulos dejan redundante— daría
25, pero eso sí rompería clientes y no entra en este PR.

Tres costes medidos, que no se esconden:

1. **13 parámetros chocan de tipo dentro de su módulo** (`course_id`, `limit`, `page`,
   `quiz_id`, `responses`, `subject`, `semester`…). Una operación agrupa herramientas con
   esquemas distintos, así que la unión publica `anyOf` y la obligatoriedad real solo se puede
   comprobar en tiempo de llamada, contra el esquema de destino. Eso es lo que hace
   `variante.despachar`.
2. **Los esquemas de argumentos son anchos**: `campus_comunicacion` publica 30 propiedades
   porque une seis herramientas. Parte del ahorro de bytes se paga en ruido de esquema.
3. **La descripción de cada operación vive en la prosa del módulo**, no en el valor del enum.

Lo que sí se conserva, y está comprobado por test:

- **paridad**: cada herramienta viva está en exactamente una operación, y la variante no declara
  ninguna que no exista (cuando #18 se fusione, las seis pasan a estar vivas sin tocar nada);
- **ids estables**: `modulo.operacion` está escrito en el test; renombrar uno falla a propósito;
- **confirmación de escrituras**: el adaptador rechaza cualquier herramienta con efecto
  `escritura` o `lectura_con_efecto` que no traiga su `confirmation_token` — el real del
  servidor, no uno inventado—, y toda escritura se alcanza desde una operación que contiene su
  vista previa;
- **sin red**: construir el inventario y los esquemas no abre un socket (test con `socket`
  parcheado);
- **compatibilidad**: `server.py` no se toca. El contrato del servidor sigue siendo
  `94 herramientas / 4 recursos / 4 prompts` con el mismo `contract_sha256`
  (`16b8f8f9…`) antes y después de este trabajo.

## Compatibilidad con ChatGPT y Claude

Lo que se puede afirmar desde los artefactos, sin haber abierto ninguno de los dos clientes:

- Las tres estrategias son MCP estándar: `tools/list` con `inputSchema` JSON Schema, `enum`
  cerrado, `anyOf` para los tipos que chocan. Nada de esto es extensión propietaria.
- El coste de las explícitas es de **contexto**: 60 799 bytes de esquemas. Si un cliente inyecta
  todos los esquemas en el prompt, eso son unos 15 200 tokens estimados por conversación, antes
  de la primera pregunta. Si el cliente hace carga diferida de herramientas (algunos lo hacen),
  el ahorro se reduce a lo que tarde en decidir; no se ha verificado cuál hace qué.
- Las **anotaciones** (`readOnlyHint` y compañía) son pistas del protocolo: unos clientes las
  usan para aprobar sin preguntar y otros las ignoran. Que las 23 vistas previas se declaren
  `readOnly` es correcto por semántica (no escriben) y arriesgado en la práctica (son el paso
  obligatorio previo a escribir): un cliente que auto-apruebe lecturas dejará pasar vistas
  previas, que es lo deseado, pero no debe memorizarlas como idempotentes. No se ha verificado
  el comportamiento concreto de cada cliente.
- **No verificado en cliente real**: ni el número de herramientas que cada uno acepta, ni cómo
  presenta un enum de 26 valores, ni si trunca descripciones. Cualquier afirmación así sería
  inventada y no está en este documento.

## Recomendación

1. **No cambiar la superficie por defecto ahora.** El servidor publica 94 herramientas con
   paridad CLI/MCP y un contrato determinista; la variante modular ahorra dos tercios de bytes
   pero mueve la decisión fina a un enum sin descripciones y ancho de esquema. El ahorro es real
   y el coste también.
2. **Si se adopta, que sea como segunda cara, no como sustituto**: mantener `tools/*` explícitas
   —hay clientes y documentación que las nombran— y añadir `campus_<módulo>` encima del mismo
   motor. Es lo que el prototipo ya demuestra que se puede hacer sin duplicar nada: `despachar`
   devuelve la herramienta explícita y sus argumentos.
3. **Antes de publicar la variante, arreglar el texto**: dar a cada operación una descripción
   que el cliente pueda ver (no cabe en el enum, así que va en la descripción del módulo, ya
   hecho) y revisar las parejas `preview_X`/`X`, que son la colisión más frecuente.
4. **Medir con un modelo, cuando se pueda y se quiera pagar**, el banco ya está: las 40 tareas y
   las tres superficies son el mismo input para cualquier cliente. Ese experimento sí daría una
   tasa de acierto; este documento no la tiene.

## Bloqueadores y lo que no se ha verificado

- **#18 no está fusionado.** Las 6 herramientas nuevas se miden desde su manifiesto en el commit
  `c5ab8f2`, guardadas en `nuevas_18.json` con esa procedencia. Si esa rama cambia antes de
  fusionarse, la proyección queda desfasada (el test lo detecta en cuanto las seis aparezcan
  vivas).
- **Ningún cliente real probado** (ChatGPT, Claude Desktop, Claude Code). Todo lo de la sección
  anterior es lectura del protocolo y de los artefactos.
- **Sin modelo ejecutado**: no hay tasas de acierto, y las de «texto distingue» no son un
  sustituto.
- **Latencias de una máquina**: los bytes son deterministas, los milisegundos no. No hay
  presupuesto de latencia en CI para esto porque a esta escala no distingue nada.
- **`python3` del sistema no sirve**: el banco necesita `campus-usc-core` y `mcp-usc`
  instalados. Se ejecutó en un entorno local con los dos en editable, sin tocar `server.py`.
