# Auditoría independiente del piloto Rust

Lo que hay aquí es la comprobación de los dos PR del piloto **juntos**, que es lo que nadie
había hecho: el arnés de paridad (#44) y el binario (#43) nunca se habían ejecutado el uno
contra el otro. Esta auditoría no reescribe ninguno de los dos; añade el adaptador que faltaba
y mide.

- Base: `rust/pilot-core` en `4a1d2cd374adee30be34289eeaaa28e1998df5ac` (#43), más
  `origin/rust/parity-harness` en `27cdbfe` (#44) fusionado en esta rama.
- Oráculo: Python de #34 en `d2c58673ff52d3220eea55080fd35714eb9e3cab`, sin tocar.
- Binario auditado: `campus-mcp-rs`, 2 177 792 bytes, sha256 `55ab9421b0692195…`, Mach-O arm64.
- Nada de esto habla con la USC: el Campus es sintético, en `127.0.0.1`, y los tokens son
  `fixture-…`.

**Segunda pasada.** Las cuatro condiciones del §8 están cerradas o declaradas por escrito: la
primera medición dio 10 diferencias graves y 8 avisos, y las de esta rama dan **0 graves y 4
avisos**, los cuatro declarados en el ledger. Lo que se corrigió, con su prueba, está en §4bis;
lo que sigue abierto está en §8 y en §9, sin rebajar el listón.

## 1. El hallazgo que ordena todo lo demás: los dos PR no se hablan

`benchmarks/rust_parity/CONTRATO-PILOTO.md` §1 pide:

```text
pilot-core --transport stdio [--parity-mock --parity-upstream <url>]
```

El binario que existe no se llama así, no acepta esos argumentos y no abre ningún socket:

```text
$ campus-mcp-rs --transport stdio
orden desconocida: --transport        (código 64)

$ campus-mcp-rs --parity-mock --parity-upstream http://127.0.0.1:1
orden desconocida: --parity-mock      (código 64)
```

Ejecutado tal cual, el arnés de #44 contra el binario de #43 no dice «no hay piloto»: dice

```text
arnes.transporte_stdio.ErrorDeTransporte: el servidor cerró la salida durante 'initialize'
```

Es decir: el «piloto: no disponible» del informe de #44 no era que no hubiera binario. Era
que los dos lados del contrato nunca se encontraron. Dos defectos concretos lo causaban:

1. **Rutas de búsqueda distintas.** El arnés busca `rust/pilot-core/target/release/pilot-core`;
   el binario vive en `rust/target/release/campus-mcp-rs`.
2. **Ruta relativa sin resolver.** `PARIDAD_RUST_PILOTO=rust/target/release/…` —la forma que
   documenta el propio contrato— revienta con `FileNotFoundError`, porque `Piloto.abrir()`
   cambia el directorio de trabajo al del binario y la ruta relativa deja de resolverse.

`auditoria/adaptador.py` es la pieza que faltaba: descubre el binario real, comprueba que es
nativo (un guion de Python daría paridad falsa), lo arranca como lo que es —sin argumentos— y
publica sus capacidades ejecutándolo. No se ha tocado ni el arnés ni el piloto.

## 2. Tres correcciones de método, sin las cuales el número no significa nada

| problema del método anterior | corrección |
| --- | --- |
| Se comparaban las 100 herramientas del oráculo contra las 4 del piloto y salían 96 «graves» | **Superficie y alcance se miden aparte.** Publicar 4 de 100 es el alcance declarado, no una diferencia de paridad: se cuenta como cobertura. |
| El oráculo veía `sesion_ada.json` y el piloto sus fixtures compiladas: dos Campus distintos | **Un solo Campus sintético**, construido desde los payloads que el piloto lleva dentro (`rust/fixtures/synthetic/`) y despachando **por argumentos** (`inprogress`/`all`/`hidden`, paginación del timeline). |
| Los dos lados con relojes distintos: las fixtures son de 2025-12 y la máquina está en 2026-12, así que `list_pending_work` salía vacío en ambos | **El mismo instante en los dos lados** (`1_765_000_000`), fijado con `CAMPUS_USC_RS_AHORA` en el piloto y parcheando `datetime`/`time` en el proceso del oráculo. Sin esto, el caso mide el paso del calendario. |

Y una cuarta, que cambia la lectura de los resultados: **contenido y empaquetado se comparan
por separado**. El oráculo devuelve un bloque de texto por elemento y `structuredContent`; el
piloto, un bloque con un array. Comparar sólo el texto mezcla «¿los datos son los mismos?» con
«¿vienen envueltos igual?», y son dos preguntas con respuestas distintas.

Lo que **no** se puede comparar, y se dice en vez de inventarse: **los efectos**. El piloto no
abre ninguna conexión, así que su secuencia de peticiones al webservice no es observable desde
fuera. Un cero ahí habría parecido una diferencia; es un hueco.

## 3. Superficie: lo que se publica y lo que se declara

| qué | oráculo #34 | piloto #43 |
| --- | --- | --- |
| herramientas | 100 | 4 |
| recursos | 4 | 0 |
| prompts | 4 | 0 |
| bytes de `tools/list` | 60 926 | 2 970 |
| deriva de esquema en lo publicado | — | **0** |
| herramientas sobrantes o no declaradas | — | **0** |

Las cuatro herramientas publicadas —`get_my_grades`, `list_courses`, `list_pending_work`,
`simulate_grade`— tienen **el mismo `name`, `inputSchema`, `outputSchema`, `annotations` y
`description` byte a byte** que el oráculo. Eso está bien hecho: los JSON se copian del oráculo
y una prueba estática lo comprueba. Cobertura declarada: **4,0 %**.

Faltan recursos y prompts: un cliente que pida `resources/list` recibe vacío donde el Python
devuelve cuatro. No rompe a quien sólo use herramientas, pero es contrato, no adorno.

## 4. Diferencial: 19 casos, los dos servidores, el mismo Campus

19 casos aplicables (14 del corpus quedan fuera porque tocan herramientas no implementadas;
se listan, no se cuentan como fallo). Veredicto de la primera pasada: **10 diferencias graves,
8 avisos**. Veredicto de esta rama: **0 graves, 4 avisos** (§4bis).

| herramienta | casos | primera pasada | ahora |
| --- | --- | --- | --- |
| `get_my_grades` (sin args y con `course_id`) | 2 | contenido idéntico; sólo efectos no observables | igual |
| `simulate_grade` | 2 | contenido idéntico; validación declarada en el ledger (aviso) | igual, y el aviso ya está declarado de verdad |
| `list_courses` | 3 | contenido idéntico, sin `structuredContent`, otro empaquetado | igual en contenido, en bloques y en `structuredContent` |
| `list_pending_work` | 3 | contenido idéntico, mismo problema de empaquetado | igual en las tres cosas |
| sesión: sin token y con token inválido | 2 | **diferencia de comportamiento real** | **iguales**: los dos fallan cerrados, con el texto del oráculo |
| sondas de protocolo (8) | 8 | **iguales**: `-32602` para método desconocido, línea no-JSON, cancelación, cierre a media petición, 1 MiB, dos en vuelo | igual |

Lo que salió en la primera pasada, en orden de gravedad real:

1. **Sesión (grave, 6 diferencias).** Sin token, el oráculo contesta
   `No hay una sesión del Campus Virtual` y el piloto devuelve los cursos. Con un token que el
   Campus rechaza, el oráculo falla cerrado y el piloto también devuelve los cursos. No es un
   descuido de este PR: su transporte sintético siempre está autenticado, así que el camino de
   error de sesión **no existe** y no puede probarse. Es el hueco que la fase 2 tiene que
   cerrar antes de tocar la red: sin un `TransporteError` de sesión y su prueba, la primera
   herramienta conectada de verdad no sabrá distinguir «caducó» de «vacío».
2. **`structuredContent` ausente en `list_courses` y `list_pending_work` (grave, 4
   diferencias).** El contrato congelado declara `outputSchema` para las dos; el piloto
   responde sólo `content`. Un cliente que valide la salida contra el esquema declarado se
   queda sin nada que validar.
3. **Empaquetado del texto (aviso, 4).** Mismo contenido, distinta forma: el oráculo manda un
   bloque por elemento y el piloto un bloque con un array. Quien haga
   `json.loads(content[0].text)` obtiene una lista en Rust y **el primer curso** en Python.
4. **Validación de `simulate_grade` (aviso, 4).** Diferencia **declarada** en
   `rust/docs/PARITY-LEDGER.md`: el mensaje lo pone pydantic en el oráculo. Pero la declaración
   dice que «se usa el mensaje del oráculo para el caso equivalente» y en el cable el piloto
   contesta `parts necesita al menos una parte con su peso`: **la declaración no se cumple**.
   Eso es un defecto de documentación y está anotado como tal en `declaradas.py`.

## 4bis. Lo que se corrigió, y cómo consta

Cuatro huecos, cuatro arreglos localizados, y ninguno se declara cerrado sin una prueba que lo
pise:

| Hueco | Arreglo | Prueba que lo pisa |
| --- | --- | --- |
| El transporte sintético siempre estaba autenticado: el camino de error de sesión **no existía** | `campus_auth::sintetico::Credencial` (`Valida` / `Ausente` / `Rechazada`); `TransporteError::CredencialInvalida` con el texto del oráculo; estado leído de `USC_MOODLE_TOKEN`, la misma variable que usa el oráculo, en `campus-cli/src/sesion.rs` | tres pruebas por stdio (sin token, token que el Campus no conoce, sesión válida) y dos del transporte; el caso diferencial `sin-sesion-list-courses` y `token-invalido` pasan a `igual` |
| `structuredContent` ausente donde el contrato declara `outputSchema` | `Respuesta` lleva `bloques` y `estructurado`; el adaptador rellena `CallToolResult.structured_content` con `{"result": [...]}` | prueba por stdio que compara bloques y estructurado con el dorado, y una que exige que un error **no** lleve `structuredContent` |
| Empaquetado: un bloque con un array donde el oráculo manda uno por elemento | un bloque por elemento, con el texto que produce `FastMCP`; los dorados se generan llamando a `FastMCP.call_tool`, no a `json.dumps` de la lista | el dorado pasa a guardar `bloques` y `estructurado`, y la prueba de protocolo los compara uno a uno |
| `events.json` desordenado por `timesort`, con ids que no seguían al reloj | fixture regenerado en orden de `timesort` y con los ids alineados (`5001`…`5004`); dorados regenerados | dos pruebas del transporte: el timeline viene ordenado, y paginar por `aftereventid` avanza sin repetir ni saltarse eventos (antes, la segunda página salía vacía) |

Y un defecto de documentación, que era el aviso 4: el ledger decía que `simulate_grade` usaba
«el mensaje del oráculo para el caso equivalente» y no era cierto. **No se copia el texto de
pydantic** —incrusta un `repr` de Python de los argumentos del cliente, que una implementación
en Rust no puede reproducir sin reescribir el `repr` de Python—; el ledger ahora dice lo que
pasa. Ese aviso sigue ahí, medido y declarado, y no se disfraza de paridad.

Números medidos después de los arreglos: **19 casos, 0 graves, 4 avisos** (`igual_con_avisos`,
antes `con_diferencias`). Los cuatro avisos son las cuatro rutas del caso de validación de
`simulate_grade`, todas declaradas.

## 5. Fixtures: el Campus de mentira tampoco es fiel

Dos defectos que cambian resultados y que no son del producto. El primero está corregido; el
segundo sigue abierto y se queda a la vista:

- **`events.json` no estaba ordenado por `timesort`** (`[5002, 5004, 5001, 5003]`) **ni tenía
  ids que siguieran al reloj**: el evento más antiguo llevaba el id más alto. Moodle devuelve el
  timeline ordenado y pagina con `aftereventid`, así que el transporte heredaba un orden que
  Moodle no daría y la segunda página salía **vacía**. Corregido en el generador
  (`make_synthetic.py`) y en el fixture: orden por `timesort` e ids `5001`…`5004` en el mismo
  sentido. Dos pruebas nuevas fijan las dos propiedades para que no vuelvan.
- **El fixture del arnés no cubre lo que el piloto pide** (sigue abierto): le faltan
  `gradereport_overview_get_course_grades` y `core_calendar_get_calendar_event_by_id`. Es la
  única diferencia grave que queda en `auditoria.cli fixtures` (`fixture_del_arnes_incompleto`).
  No cambia ninguna medición porque el Campus de esta auditoría se construye desde los payloads
  del piloto, pero es cobertura que falta en #44 y se reporta como tal, no se parchea aquí.

Nota menor, también corregida: el comentario de `make_golden.py` decía
`1765000000 = 2025-12-15T10:26:40Z`; el instante real es `2025-12-06T05:46:40Z`.

## 6. Medido, con el mismo perfil en los dos lados

macOS arm64, 5 repeticiones, mismo Campus sintético, mismo reloj, mismo `ps`, 3 s de reposo
antes de leer memoria (la definición que publica #43, para que el número sea comparable).

| | oráculo Python (#34) | piloto Rust (#43+esta rama) | razón |
| --- | --- | --- | --- |
| arranque hasta `initialize` | 1 688 ms | 6 ms | ~281× |
| RSS en reposo | 79,8 MB | 2,7 MB | ~30× |
| `tools/list` mediana | 5,37 ms | 0,15 ms | ~36× |
| llamada a herramienta, mediana | 8,26 ms | 0,16 ms | ~52× |
| sesión de 20 llamadas | 176 ms | 5 ms | ~35× |
| RSS pico en esa sesión | 80,6 MB | 3,6 MB | ~22× |
| procesos hijos en reposo | 0 | 0 | — |
| tamaño en disco | 59 MB (intérprete + ruedas) | 2,1 MB (binario) | no comparable sin decidir qué cuenta |

Tanda de esta rama: `auditoria.cli medir --repeticiones 5`, misma máquina, mismo Campus
sintético, mismo reloj, misma definición de reposo (3 s) y el mismo `ps` en los dos lados. Los
números de arriba son de esa tanda, no de la primera.

Dos avisos sobre estos números, porque una tabla sin ellos se lee mal:

- **La máquina no está en reposo absoluto** (otras ramas del repositorio pueden estar
  compilando). Sirven para comparar los dos lados **dentro de la misma tanda**, no como valor
  absoluto: el «arranque» del oráculo se movió de 1 026 ms a 1 688 ms entre tandas sin que
  cambiara una línea suya.
- **«Reposo» significa lo mismo en los tres sitios o no significa nada.** Con 3 s de espera,
  `auditoria.cli medir` da 79,8 MB y `arnes.cli medir` dio 105,9 MB en la primera sesión. La
  diferencia está en cuándo se lee, no en el servidor. Cualquier comparación entre herramientas
  tiene que fijar la definición, y esta la fija.

## 7. Seguridad y dependencias

- **`unsafe` propio: ninguno.** Los cinco crates llevan `#![forbid(unsafe_code)]` y no hay una
  sola aparición de `unsafe` en `crates/*/src`.
- **Sin red ni credenciales en el piloto.** El árbol normal no arrastra `reqwest`, `hyper`,
  `rustls` ni `openssl`; el CI de #43 lo comprueba y esta auditoría lo confirma leyendo el
  código: las dos únicas lecturas de entorno son `CAMPUS_USC_RS_AHORA` (congelar el reloj) y
  `USC_MOODLE_TOKEN` (estado de sesión, con dos tokens `fixture-…` como únicos aceptados).
- **107 dependencias externas, todas con licencia permisiva** (MIT, Apache-2.0, BSD, Zlib,
  Unlicense; las dos `r-efi` son `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, disyuntiva con
  permisiva). Ninguna GPL-only, compatible con el MIT del repositorio.
- **`cargo audit` 0.23.0, base de RustSec con 1 651 avisos, 112 dependencias del lock:
  ninguna vulnerabilidad conocida.** Sale con código 0 y sin tabla de hallazgos.

## 8. Go / no-go

La decisión la calcula `auditoria.cli criterios()`, no la prosa. Con lo medido en esta rama
sale **«go con condiciones»**: ningún bloqueante, y cinco condiciones escritas.

- **Bloqueantes: ninguno.** No hay diferencias graves, lo publicado coincide con lo declarado,
  no hay herramientas sobrantes y el binario es nativo.
- **Condiciones:** 4 recursos y 4 prompts sin publicar; cobertura declarada 4 de 100; 4 avisos no
  graves (todos declarados en el ledger); efectos del piloto no observables.

Las cuatro que la primera pasada pedía están cerradas: `structuredContent` y empaquetado (§4bis),
el error de sesión con su prueba (§4bis), el orden del timeline (§5) y la declaración escrita de
`simulate_grade` (§4bis). La cuarta —recursos y prompts— queda **declarada por escrito y
medida**, no resuelta: el piloto no los sirve, y `auditoria.cli superficie` lo cuenta como
bloqueante de superficie (0 de 4 y 0 de 4) para que nadie lo confunda con paridad.

**Qué significa «go con condiciones», y qué no.** Significa que el piloto reproduce las cuatro
herramientas que publica contra el mismo Campus sintético. **No** significa que se pueda empezar
el flujo real: eso tiene sus propias puertas, más estrictas, en `PROTOCOLO-REAL.md` §1
(integración, sesión legítima de Pablo, catálogo de asignaturas 2025/2026 y aprobación humana por
acción). `fase_2_puede_empezar` es una casilla del criterio de paridad; la autorización para
tocar el Campus no la da este documento.

## 9. Lo que esta auditoría **no** ha verificado

- **Windows y Linux**: `rust-audit.yml` los ejecuta y la matriz reveló tres defectos que en
  macOS no se ven —`import resource`, el `socketpair` de `asyncio` contado como conexión real,
  y una ruta POSIX en una prueba—; los tres están corregidos y verificados en CI. Los números
  de §6, en cambio, son de una sola máquina macOS: no se extrapolan a los otros dos sistemas.
- **La USC de verdad**: ni una petición real, ni una credencial, ni un llavero, ni un perfil de
  navegador. Todo el Campus es sintético y está declarado. El protocolo para hacerlo está escrito
  en `PROTOCOLO-REAL.md` y **no se ha ejecutado**: no hay sesión de Pablo, ni catálogo de
  asignaturas, ni aprobaciones.
- **La integración de las ramas Rust**: `rust/consolidation` no está publicada; en local apunta
  al mismo commit que `rust/pilot-core` (`4a1d2cd`) y no tiene contenido propio. `origin/rust/…`
  publicadas son siete, y esta auditoría mide contra el piloto de #43, no contra la integración.
- **Los recursos y los prompts del oráculo**: se cuentan, no se comparan en contenido. Publicarlos
  o declararlos es trabajo de la superficie, no de esta prueba.
- **Los efectos del piloto**: no observables (§2). La paridad de peticiones al webservice queda
  sin verificar por diseño, no por falta de tiempo.
- **Las escrituras**: son 42 herramientas que el piloto no implementa; no hay nada que auditar
  todavía, y el modelo de confirmación no se ha portado.
- **La base de avisos de RustSec cambia a diario**: «sin vulnerabilidades conocidas» es el
  estado de hoy con 1 651 avisos cargados, no una garantía.
- **El resto de ramas**: se leen sus `Cargo.toml`, su registro y sus ficheros tocados
  (`auditoria.cli integracion`), pero no se ejecutan sus pruebas ni se revisa su código Python.
  La lectura estática de #43 y #45–#52, con lo que hay que decidir antes de mezclar, está en
  `REVISION-RAMAS.md`: dice, entre otras cosas, que #47 invierte la puerta de red de `rust.yml`
  y que #45 y #52 añaden lecturas de entorno, así que «sin red» y «una sola variable de entorno»
  valen para `4a1d2cd` y no para la integración.

## 10. Reproducirlo

```sh
cd rust && cargo build --release --locked

cd benchmarks/rust_parity
../../.venv/bin/python -m pytest tests -q          # 82 pruebas: arnés, auditoría y guardas
../../.venv/bin/python -m auditoria.cli capacidades # qué acepta el binario, ejecutándolo
../../.venv/bin/python -m auditoria.cli superficie
../../.venv/bin/python -m auditoria.cli fixtures
../../.venv/bin/python -m auditoria.cli diferencial
../../.venv/bin/python -m auditoria.cli medir --repeticiones 5
../../.venv/bin/python -m auditoria.cli todo       # todo lo anterior y el informe en markdown
```

Las guardas del flujo real no necesitan binario ni Campus:

```sh
../../.venv/bin/python -m pytest tests/test_guardas.py -q   # curso, catálogo y aprobación humana
```

## 11. Delta para el integrador

Lo que cambia respecto de `rust/independent-audit` en `ceb5b81`, en una lista que se pueda
accionar:

| Qué | Dónde | Qué tiene que hacer el integrador |
| --- | --- | --- |
| Seis diferencias graves de sesión cerradas | `rust/crates/campus-auth/src/{lib,sintetico}.rs`, `rust/crates/campus-cli/src/sesion.rs` | nada: el piloto falla cerrado, y la sesión real de la fase 2 entra por la misma costura (`Credencial`) |
| `structuredContent` y un bloque por elemento | `rust/crates/campus-protocol/src/despacho.rs`, `rust/crates/campus-cli/src/servidor.rs` | revisar que el cliente que consuma el piloto use `structuredContent` cuando exista, y `content[0]` como primer elemento |
| Dorados con `bloques` y `estructurado` | `rust/fixtures/golden/pilot_cases.json`, `rust/tools/python-oracle/make_golden.py` | regenerar sólo con `make_golden.py`; no editar a mano (la prueba de protocolo compara byte a byte) |
| `events.json` con orden e ids alineados | `rust/fixtures/synthetic/events.json`, `rust/tools/python-oracle/make_synthetic.py` | regenerar con `make_synthetic.py` y volver a generar dorados en el mismo commit |
| Capa nueva de guardas | `benchmarks/rust_parity/auditoria/guardas.py`, `tests/test_guardas.py` | nada: es la puerta del flujo real, y su catálogo (`guardas.json`) lo da Pablo |
| Protocolo real | `benchmarks/rust_parity/auditoria/PROTOCOLO-REAL.md` | no abrir la fase real hasta cumplir sus seis puertas |

**Lo que este delta no autoriza**: publicar una release, desplegar, tocar `main`, ni tocar las
ramas originales de Lisa. Todo sigue en el worktree aislado y en PR draft.

Los informes se escriben en `resultados/auditoria/` (no se versionan: se reproducen).
