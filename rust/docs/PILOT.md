# Piloto Rust del Campus USC: alcance, límites y criterio de éxito

Este directorio es una migración **experimental** y **medible** de una porción del Campus USC
Python a Rust. No sustituye nada: el paquete Python sigue siendo el producto y el oráculo, con
su API intacta y sus 100 herramientas en su sitio. Lo que hay aquí es una porción funcional de
solo lectura que demuestra —con pruebas y números— si merece la pena seguir.

## Qué se implementa y qué no

Implementadas, con los mismos nombres, esquemas, resultados y mensajes de error que el oráculo:

| Herramienta | Qué hace |
| --- | --- |
| `list_courses` | Lista las materias del alumno. |
| `list_pending_work` | Tareas, cuestionarios y acciones pendientes del timeline. |
| `get_my_grades` | Calificaciones propias (globales o de una materia), saneadas. |
| `simulate_grade` | Media ponderada con los pesos que escribas tú; no lee nada. |

**No anunciadas** y por tanto invisibles en el cable: las otras 96. Un cliente que hable con este
servidor ve cuatro herramientas y nada más. El **registro**, en cambio, despacha ya 37: las cuatro
del piloto y 33 de las 34 lecturas P1 —falta `read_course_resource`, que espera la descarga de
ficheros—. `docs/PARITY-LEDGER.md` lleva la cuenta de las 100 con su prioridad y su crate destino,
y `crates/campus-protocol/tests/ledger.rs` falla si el documento y el registro se separan.

Además de herramientas, el servidor anuncia las otras dos capacidades MCP del oráculo:

| Superficie | Oráculo | Piloto | Cuáles |
| --- | --- | --- | --- |
| Recursos | 4 | 2 | `usc://safety` y `usc://workflows` |
| Prompts | 4 | 4 | `daily_briefing`, `exam_planning`, `assignment_review`, `prepare_assignment_submission` |

Son texto local con el texto del oráculo copiado carácter a carácter: no leen una sesión, no miran
una caché en disco y no ejecutan nada, así que contestan igual con el Campus sintético y sin él. Los
dos recursos que faltan —`usc://about` y `usc://compatibility`— se quedan **fuera a propósito**:
sus cuerpos son el inventario del proyecto Python, con sus 100 herramientas y su SDK `mcp-python`,
y servirlos desde aquí afirmaría cosas que este binario no hace. La razón larga y la consecuencia
está en `docs/RECURSOS-PROMPTS.md`.

Tampoco hay:

- autenticación real: ni inicio de sesión en el navegador, ni token REST, ni llavero, ni cookies;
- red: ni `reqwest`, ni `hyper`, ni cliente HTTP de ninguna clase, ni DNS. El transporte es un
  fixture compilado dentro del binario;
- escrituras: ni mensajes, ni entregas, ni cuestionarios, ni finalizaciones;
- interfaz gráfica de cliente: la ventana del piloto (`campus-usc-ui`, en `crates/campus-ui-desktop`)
  es **acceso y configuración** y nada más, documentada en `docs/UI-NATIVA.md`. No lista cursos, ni
  notas, ni tareas: nace en modo cerrado y en ese modo no ofrece ni un botón que necesite una sesión.

## Cómo se arranca

```bash
cd rust
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio (JSON-RPC por línea)
./target/release/campus-mcp-rs manifest # las cuatro herramientas y sus esquemas
./target/release/campus-mcp-rs doctor   # transporte, reloj y alcance
./target/release/campus-mcp-rs call simulate_grade '{"parts":[{"name":"A","weight":100,"grade":7}]}'
./target/release/campus-mcp-rs call list_courses --humano
```

Un cliente MCP lo lanza igual que lanza el servidor Python: sin argumentos, por stdio. La variable
`CAMPUS_USC_RS_AHORA` congela el reloj en segundos UTC; existe para las pruebas y para el arnés de
paridad, no para el uso normal.

## Dos modos, y el de por defecto está cerrado

| `CAMPUS_USC_RS_FIXTURES` | Transporte | Qué contesta |
| --- | --- | --- |
| ausente (o cualquier cosa que no sea un sí) | `campus-auth::sin_credencial::SinCredencial` | `SinSesion` en **todas** las llamadas, con el texto del oráculo |
| `1`, `si`, `sí`, `true`, `yes` | `campus-auth::sintetico::Sintetico` | el Campus inventado de las fixtures |

El defecto es el cerrado por una razón concreta: **no hay caída a datos sintéticos**. Si el binario
contestara el Campus de mentira sin que nadie lo pida, un cliente no tendría forma de distinguir
esos cursos de los suyos, y un «no hay sesión» se convertiría en una respuesta con datos. Las cuatro
herramientas se siguen anunciando —el oráculo también las anuncia sin sesión—, y las tres que leen
del Campus (`list_courses`, `list_pending_work`, `get_my_grades`) fallan cerradas con el mensaje del
oráculo hasta que hay credencial o hasta que alguien enciende el modo fixtures a propósito.

`simulate_grade` es la excepción, y no es un descuido: no lee nada. Calcula la media ponderada sobre
los números que le pasan, sin cuenta y sin red, igual que en el oráculo. Negarle eso no protegería
ningún dato; lo que no puede hacer en modo cerrado es leer del Campus, y no lo hace.

La ventana (`campus-usc-ui`) usa los mismos dos modos, les añade el de motor externo y también nace
cerrada: `--demostracion` para las fixtures, `--motor PROGRAMA` para el contrato de #40.

`campus-mcp-rs doctor` dice cuál está puesto, `campus-mcp-rs manifest` lo publica en
`server.source` (`closed` o `synthetic`), y las instrucciones del servidor cambian con el modo: en
producción dicen que no hay sesión, no que haya un Campus sintético. Hay pruebas de las dos ramas en
`crates/campus-cli/tests/stdio.rs`, contra el binario, por stdio.

## El Campus sintético

El piloto elige **inyección de transporte** entre las dos opciones que admite el encargo, en vez de
levantar un servidor HTTP local: así el binario no lleva ningún cliente ni servidor de red, y un
`cargo tree` lo demuestra en lugar de confiar en la disciplina de quien llame. Un transporte HTTP
contra un endpoint fijo sintético es la fase 2 y entra por el mismo trait, sin tocar el dominio ni el
contrato.

`campus-auth::sintetico` contesta seis funciones webservice con fixtures escritos a mano
(`rust/fixtures/synthetic/`), con el mismo ruido que Moodle: HTML en los nombres, entidades sin
escapar, ids como cadenas, `null` donde falta el dato, descripciones de 480 caracteres que hay que
recortar. La cuenta sintética es siempre la 4242 y no existe en ningún sitio.

Nada de eso sale de la USC, de un navegador, de un llavero ni de un correo. Ver `docs/SECURITY.md`.

## Criterio de éxito del piloto

El piloto merece la pena si, y solo si:

1. **Paridad comprobada**: las cuatro herramientas devuelven el mismo valor que el oráculo para
   los mismos argumentos, incluidos los errores, y en el cable los mismos bloques de `content`.
   Lo comprueba `crates/campus-protocol/tests/paridad_piloto.rs` contra 36 casos generados por el
   oráculo más 6 capturas del cable (`fixtures/golden/cable_listas.json`, medidas arrancando el
   servidor Python por stdio), y `crates/campus-core/tests/micro_paridad.rs` contra los dorados de
   las piezas sueltas (HTML, horas de Madrid, claves, números, saneado).
2. **Protocolo correcto por stdio**: saludo, `tools/list`, `tools/call`, stdout limpio y salida
   ordenada al cerrar la entrada. Lo comprueban las dieciséis pruebas de `crates/campus-cli/tests/stdio.rs`
   contra el binario compilado, incluida la negociación de versión con las tres revisiones del
   protocolo con las que hablan los clientes actuales.
3. **Coste medido**: arranque, latencia, memoria y tamaño, comparados con el Python.
   Ver `docs/BENCHMARKS.md`: 2,29 ms frente a 257 ms de arranque, 4 MiB frente a 91 MiB de memoria.
4. **Riesgo acotado**: `#![forbid(unsafe_code)]` en los once crates, dependencias fijadas y
   contadas, sin red y sin credenciales. Ver `docs/CRATE-BOUNDARIES.md`.

Lo que el piloto **no** puede demostrar todavía: que la autenticación real, las sesiones y las
escrituras con confirmación se porten sin perder garantías. Eso es la fase 2 y se decide después de
leer estos números.

## Divergencias conocidas con el oráculo

Están anotadas también en `docs/PARITY-LEDGER.md`. Ninguna afecta a los casos de uso reales:

| Divergencia | Por qué | Qué hace Rust |
| --- | --- | --- |
| Horas de Madrid antes de 1996 | España cambió de regla en 1996; portar la base de datos de husos cuesta cientos de KiB y no hay dato de Moodle tan viejo | devuelve `null` en vez de inventar el desfase |
| Mensajes de validación de forma de argumento | los produce pydantic con texto propio | usa el mensaje del oráculo para el caso equivalente («parts necesita al menos una parte…») |
| `html_to_text` con entidades HTML5 exóticas | se portó la tabla de entidades que aparecen en el Campus | deja el `&nombre;` tal cual, igual que hace `html.unescape` con un nombre que no conoce |
| `numero("1_000")` | Python acepta guiones bajos en `Decimal` desde 3.6 | lo rechaza como número inválido |
| Recodificación de URL al sanear | se replica `urlencode` para los parámetros que se redactan | mismo resultado en los casos probados; un `%XX` raro puede normalizarse distinto |

## Mapa de la documentación

- `PARITY-LEDGER.md` — las 100 herramientas, una a una, con prioridad y crate destino.
- `RECURSOS-PROMPTS.md` — los recursos y prompts MCP: qué se copia del oráculo, qué se queda fuera
  y por qué.
- `CRATE-BOUNDARIES.md` — qué puede depender de qué, y a qué crate va cada módulo Python.
- `PARITY-CONTRACT.md` — el contrato con `rust/parity-harness`.
- `MIGRATION-PRIORITIES.md` — por dónde seguir si el piloto se aprueba.
- `BENCHMARKS.md` — los números y cómo repetirlos.
- `SECURITY.md` — lo que este piloto no toca y por qué.
- `REFERENCES.md` — las referencias externas, con licencia y revisión fijada.
- `VALIDACION.md` — el procedimiento mínimo de lectura segura para el agente de validación.
- `INTEGRACION-50.md` — qué junta la línea de fuentes públicas y esta, y el fallo DST de #50.
