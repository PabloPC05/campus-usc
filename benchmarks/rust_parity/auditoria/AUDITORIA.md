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
se listan, no se cuentan como fallo). Veredicto: **10 diferencias graves, 8 avisos**.

| herramienta | casos | resultado |
| --- | --- | --- |
| `get_my_grades` (sin args y con `course_id`) | 2 | contenido idéntico; sólo efectos no observables |
| `simulate_grade` | 2 | contenido idéntico; validación declarada en el ledger (aviso) |
| `list_courses` | 3 | **contenido idéntico**, pero falta `structuredContent` y cambia el empaquetado |
| `list_pending_work` | 3 | **contenido idéntico**, mismo problema de empaquetado |
| sesión: sin token y con token inválido | 2 | **diferencia de comportamiento real** |
| sondas de protocolo (8) | 8 | **iguales**: `-32602` para método desconocido, línea no-JSON, cancelación, cierre a media petición, 1 MiB, dos en vuelo |

Lo que sale, en orden de gravedad real:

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

## 5. Fixtures: el Campus de mentira tampoco es fiel

Dos defectos que cambian resultados y que no son del producto:

- **`events.json` no está ordenado por `timesort`** (`[5002, 5004, 5001, 5003]` frente a
  `[5004, 5001, 5002, 5003]`). Moodle devuelve el timeline ordenado y pagina con
  `aftereventid`, que supone ids crecientes en el tiempo. El transporte del piloto recorre el
  fichero tal cual, así que **hereda un orden que Moodle no daría**, y los dorados de #43
  también. La paginación por `aftereventid` sobre datos desordenados no está probando nada.
- **El fixture del arnés no cubre lo que el piloto pide**: le faltan
  `gradereport_overview_get_course_grades` y `core_calendar_get_calendar_event_by_id`. Por eso
  hubo que construir el Campus desde los payloads del piloto en vez de reutilizar
  `sesion_ada.json`; sin eso, la diferencia que se ve es del fixture.

Nota menor: el comentario de `make_golden.py` dice `1765000000 = 2025-12-15T10:26:40Z`; es
`2025-12-06T05:46:40Z`. Nueve días de diferencia en la documentación de un instante que sí
importa.

## 6. Medido, con el mismo perfil en los dos lados

macOS arm64, 5 repeticiones, mismo Campus sintético, mismo reloj, mismo `ps`, 3 s de reposo
antes de leer memoria (la definición que publica #43, para que el número sea comparable).

| | oráculo Python (#34) | piloto Rust (#43) | razón |
| --- | --- | --- | --- |
| arranque hasta `initialize` | 1 026 ms | 7 ms | ~143× |
| RSS en reposo | 87,8 MB | 2,7 MB | ~32× |
| `tools/list` mediana | 5,18 ms | 0,17 ms | ~30× |
| llamada a herramienta, mediana | 11,48 ms | 0,14 ms | ~82× |
| sesión de 20 llamadas | 164,5 ms | 6,3 ms | ~26× |
| RSS pico en esa sesión | 88,3 MB | 3,4 MB | ~26× |
| procesos hijos en reposo | 0 | 0 | — |
| tamaño en disco | 59 MB (intérprete + ruedas) | 2,1 MB (binario) | no comparable sin decidir qué cuenta |

Dos avisos sobre estos números, porque una tabla sin ellos se lee mal:

- **La máquina estaba cargada** (otras ramas compilando en paralelo). Sirven para comparar los
  dos lados **dentro de la misma tanda**, no como valor absoluto. El `tools/list` de 5,18 ms
  no contradice el 1,4 ms publicado por #44 por una razón de diseño: son tandas distintas.
- **«Reposo» significa lo mismo en los tres sitios o no significa nada.** Con 3 s de espera,
  mi medición da 87,8 MB y coincide con los 87,4 MB publicados; `arnes.cli medir` dio 105,9 MB
  en esta misma sesión. La diferencia está en cuándo se lee, no en el servidor. Cualquier
  comparación entre herramientas tiene que fijar la definición.

## 7. Seguridad y dependencias

- **`unsafe` propio: ninguno.** Los cinco crates llevan `#![forbid(unsafe_code)]` y no hay una
  sola aparición de `unsafe` en `crates/*/src`.
- **Sin red ni credenciales en el piloto.** El árbol normal no arrastra `reqwest`, `hyper`,
  `rustls` ni `openssl`; el CI de #43 lo comprueba y esta auditoría lo confirma leyendo el
  código: la única lectura de entorno es `CAMPUS_USC_RS_AHORA`.
- **107 dependencias externas, todas con licencia permisiva** (MIT, Apache-2.0, BSD, Zlib,
  Unlicense; las dos `r-efi` son `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, disyuntiva con
  permisiva). Ninguna GPL-only, compatible con el MIT del repositorio.
- **`cargo audit` 0.23.0, base de RustSec con 1 651 avisos, 112 dependencias del lock:
  ninguna vulnerabilidad conocida.** Sale con código 0 y sin tabla de hallazgos.

## 8. Go / no-go

La decisión la calcula `auditoria.cli criterios()`, no la prosa. Hoy sale **no-go**:

- bloqueante: 10 diferencias graves en 19 casos diferenciales (las 6 de sesión y las 4 de
  `structuredContent`).
- condiciones: 4 recursos y 4 prompts sin publicar; cobertura 4/100 declarada; 8 avisos; efectos
  no observables.

**No es un no-go a la migración; es un no-go a decir que hay paridad.** Para pasar a
«go con condiciones» bastan cuatro cosas pequeñas y localizadas:

1. Devolver `structuredContent` en las herramientas que declaran `outputSchema`, y decidir el
   empaquetado del texto (un bloque por elemento, como el oráculo, o cambiar el contrato y
   decirlo).
2. Añadir al trait el error de sesión y una prueba con las fixtures de «sin token» y «token
   caducado»: hoy el piloto no puede fallar cerrado porque nunca se autentica.
3. Ordenar `events.json` por `timesort` (o regenerarlo ordenado) y volver a generar los dorados.
4. Publicar los 4 recursos y los 4 prompts, o declarar por escrito que el piloto no los sirve.

## 9. Lo que esta auditoría **no** ha verificado

- **Windows y Linux**: `rust-audit.yml` los ejecuta y la matriz reveló tres defectos que en
  macOS no se ven —`import resource`, el `socketpair` de `asyncio` contado como conexión real,
  y una ruta POSIX en una prueba—; los tres están corregidos y verificados en CI. Los números
  de §6, en cambio, son de una sola máquina macOS: no se extrapolan a los otros dos sistemas.
- **La USC de verdad**: ni una petición real, ni una credencial, ni un llavero, ni un perfil de
  navegador. Todo el Campus es sintético y está declarado.
- **Los efectos del piloto**: no observables (§2). La paridad de peticiones al webservice queda
  sin verificar por diseño, no por falta de tiempo.
- **Las escrituras**: son 42 herramientas que el piloto no implementa; no hay nada que auditar
  todavía, y el modelo de confirmación no se ha portado.
- **La base de avisos de RustSec cambia a diario**: «sin vulnerabilidades conocidas» es el
  estado de hoy con 1 651 avisos cargados, no una garantía.
- **El resto de ramas**: se leen sus `Cargo.toml`, su registro y sus ficheros tocados
  (`auditoria.cli integracion`), pero no se ejecutan sus pruebas ni se revisa su código Python.

## 10. Reproducirlo

```sh
cd rust && cargo build --release --locked

cd benchmarks/rust_parity
../../.venv/bin/python -m pytest tests -q          # 49 pruebas, incluidas las de esta auditoría
../../.venv/bin/python -m auditoria.cli capacidades # qué acepta el binario, ejecutándolo
../../.venv/bin/python -m auditoria.cli superficie
../../.venv/bin/python -m auditoria.cli fixtures
../../.venv/bin/python -m auditoria.cli diferencial
../../.venv/bin/python -m auditoria.cli medir --repeticiones 5
../../.venv/bin/python -m auditoria.cli todo       # todo lo anterior y el informe en markdown
```

Los informes se escriben en `resultados/auditoria/` (no se versionan: se reproducen).
