# Corte vertical 2025/2026: una lectura, de la orden a la respuesta

Este documento describe **una sola cosa**: la primera lectura propia de un curso autorizado,
`list_course_contents`, recorriendo el camino completo —orden o servidor MCP → registro → guarda de
alcance → sesión autorizada → HTTP → respuesta— con una lista blanca explícita de identificador y
curso académico, y con el modo real **cerrado** mientras no exista un proveedor de sesión oficial.

No es una fase de funcionalidades. No hay escrituras, ni correo, ni mensajes, ni calendario, ni
cuestionarios, ni finalización de actividades. Lo que no está aquí no está porque no toca esta
tanda.

## Estado, dicho entero

| Pieza | Estado | Qué significa |
| --- | --- | --- |
| Guarda de alcance (una lista, `course_id` obligatorio) | hecho y probado | se rechaza antes de la red |
| Corte de la función nombrada (`call_student_read`) | hecho y probado | es un escape y no se atiende |
| Sesión → HTTP (el puente que faltaba) | hecho y probado | la sesión del gestor alimenta al cliente |
| Generación comprobada antes y después de la red | hecho y probado | la respuesta de una sesión cerrada se descarta |
| Corte completo contra un Moodle de `127.0.0.1` | hecho y probado | con llavero y sesión inyectados |
| Proveedor de sesión oficial (ventana de la USC) | **falta** | este binario no lo tiene |
| Lectura real contra el Campus | **bloqueada** | depende de lo anterior y de la autorización |

Lo que falta no es código de lectura: es el camino legítimo para obtener una sesión. Mientras no
exista, el binario no inventa sesiones ni cae a datos sintéticos: se cierra y lo dice.

## Qué hace exactamente la guarda

1. **Una lista escrita a mano.** `CAMPUS_USC_RS_ALCANCE` apunta a un JSON con
   `curso_maximo_autorizado` y una lista de `{course_id, curso_academico, etiqueta}`. Se carga con
   `campus_core::alcance::Alcance`: un `2026/2027` en la lista hace que **la lista entera** no cargue,
   así que no se puede «colar» el curso en marcha por error de tecleo.
2. **Sin curso declarado no hay lectura.** Toda herramienta que no esté clasificada como «no depende
   de ninguna asignatura» exige un `course_id` que esté en la lista. Sin curso, se rechaza: leer sin
   curso leería la matrícula que está en marcha.
3. **La función nombrada por el cliente no pasa.** `call_student_read` lleva en `function` la
   función webservice que quiera el cliente; ninguna lista de cursos acota eso. Se rechaza siempre.
4. **Nada de esto sale a la red.** La guarda va en el registro, antes de tocar el transporte, y las
   pruebas lo comprueban contando las peticiones que recibe el servidor ficticio, no leyendo el
   mensaje de error.

La lista `SIN_CURSO` y la lista `ESCAPES` son decisiones escritas: una herramienta nueva que no se
clasifique se rechaza hasta que alguien la clasifique a propósito.

## La sesión, y por qué se comprueba dos veces

- **Antes**: `FuenteDelGestor` pide la credencial en cada llamada y comprueba la generación antes de
  entregarla. Si la sesión cambió mientras se leía, no hay credencial y la petición ni sale.
- **Después**: `vigia::TransporteVigilado` captura la generación antes de la red y la compara al
  volver. Si cambió —sesión cerrada en otra ventana, renovada, otra cuenta—, la respuesta **se
  descarta** con `TransporteError::GeneracionCambiada` en vez de servirse con otra identidad.
- **Sin caché cruzada**: ni la identidad ni la credencial se guardan entre llamadas. Cada
  `identidad()` pregunta a quien envuelve.

## Los tres modos del binario

| `CAMPUS_USC_RS_VERTICAL` | Qué pasa |
| --- | --- |
| ausente | lo de siempre: cerrado, o fixtures con `CAMPUS_USC_RS_FIXTURES=1` |
| `pruebas` | corte vertical contra `http://127.0.0.1`: llavero de memoria, sesión inventada, guarda puesta |
| `1` | **no abre nada**: pide el modo real y se queda cerrado, con el motivo escrito |

`pruebas` necesita además `CAMPUS_USC_RS_ALCANCE` (la lista) y `CAMPUS_USC_RS_BASE` (el destino). El
destino solo se acepta si es bucle local: lo valida `PoliticaDestinos::bucle_local_de_pruebas`, que
rechaza cualquier otra cosa, así que ni con un guion mal escrito se puede hablar con la USC. La
sesión que se siembra se llama `sesion-sintetica-de-prueba` y el `userid` es `4242`; el llavero es
`LlaveroMemoria`, no el del sistema.

## Comandos de prueba, en local

Versión mínima: **rustc 1.88** (la del workspace, `rust-version = "1.88"`), con `--locked` para no
mover el árbol de dependencias. Probado con `cargo 1.100.1`.

```bash
cd rust

# 1. Todo el workspace, sin tocar el llavero ni la red (la guarda de aislamiento lo comprueba).
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# 2. El corte vertical, de punta a punta, contra el Moodle de 127.0.0.1 de la prueba.
cargo test -p campus-cli --test vertical_curso --locked -- --nocapture

# 3. La guarda de alcance y el escape, sobre el registro entero.
cargo test -p campus-protocol --test alcance --locked -- --nocapture

# 4. La generación comprobada antes y después de la red.
cargo test -p campus-auth vigia --locked -- --nocapture

# 5. A mano: qué arrancaría, sin arrancar nada (no lee el llavero ni hace red).
cargo run -p campus-cli --locked -- doctor
cargo run -p campus-cli --locked -- doctor --alcance /ruta/a/la/lista.json
```

Para montar el corte a mano hace falta un Moodle de mentira en `127.0.0.1`; lo más corto es usar el
que levanta la prueba (`crates/campus-cli/tests/vertical_curso.rs`, `MoodleLocal`) o cualquier
servidor de ficheros estáticos que devuelva el sobre AJAX de `fixtures/moodle/`:

```bash
export CAMPUS_USC_RS_VERTICAL=pruebas
export CAMPUS_USC_RS_ALCANCE=/ruta/a/la/lista.json
export CAMPUS_USC_RS_BASE=http://127.0.0.1:8123
cargo run -p campus-cli --locked -- call list_course_contents '{"course_id": 91001}'
```

Nunca se pone una credencial real en estas variables: en `pruebas` no se leen credenciales del
entorno ni del llavero.

## Lo que tiene que hacer Pablo antes de que esto sea una lectura real

Nada de esto se le pide por chat ni se deduce del Campus: es una lista que se escribe con los datos
delante.

1. **El identificador y el año de la asignatura, verificados por ti.** El `course_id` que se va a
   declarar y su curso académico (`2025/2026`), con la seguridad de que es esa asignatura y no la de
   este curso. Sin eso, el preflight queda pendiente: no se escribe una lista «provisional».
2. **La autorización de acceso**, cuando exista el camino legítimo: entrar tú, en tu equipo, por la
   ventana oficial. Hasta que exista ese proveedor, la lectura real está bloqueada por diseño.
3. **La auditoría sintética** posterior a este corte, a cargo de `rust/vertical-audit`, es la
   condición previa a cualquier prueba real. Este corte entrega el material para esa auditoría, no
   la lectura.

Si falta cualquiera de las tres, no se ejecuta nada real y se dice cuál falta.

## Lo que este corte no hace, y no va a hacer en esta fase

- No lee el llavero del sistema, ni lo escribe, ni lo prueba: en las pruebas el llavero es de
  memoria, y `tests/sin_llavero_real.rs` impide que una prueba vuelva a construirlo.
- No lee cookies ni tokens del navegador personal, no captura contraseñas, no suplanta OAuth, no
  automatiza MFA y no elude consentimiento.
- No contacta con la USC ni abre accesos remotos.
- No enumera cursos ni llama a métodos globales: no hay `list_courses` en el camino vertical.
- No escribe, no entrega, no envía, no finaliza, no toca el calendario y no abre cuestionarios.
- No hay datos personales ni secretos reales en fixtures, pruebas, logs ni documentos: los
  identificadores de la lista de ejemplo (`91001`) son inventados.

## Qué se puede afirmar, y con qué evidencia

Está probado, con `cargo test`:

- la lectura del curso declarado llega al `lib/ajax/service.php` de `127.0.0.1` con el `sesskey` de
  la sesión, la función `core_course_get_contents`, el `courseid` declarado y ninguna otra
  credencial;
- un curso no declarado, una lectura sin curso, la función nombrada por el cliente, una lista con
  `2026/2027` y el modo real cerrado producen **cero** peticiones al servidor ficticio;
- una redirección al login no se sigue, se lee como sesión caducada y no produce una segunda
  petición;
- el protocolo MCP, por stdio, aplica la misma guarda que la CLI: la llamada declarada contesta y la
  del curso en marcha devuelve error de herramienta sin llegar a la red;
- una respuesta que vuelve con la generación cambiada se descarta;
- el catálogo anunciado no crece: el binario sigue anunciando las cuatro del piloto. En el modo de
  pruebas, de esas cuatro la única lectura de curso que se sirve es `list_course_contents` —y solo
  del curso declarado—; el resto contesta el motivo de la guarda, y las instrucciones del saludo lo
  dicen. Se prefiere eso a un `tools/list` que cambie según el entorno: un catálogo que se mueve no
  es un contrato.

**No** está probado, y no se afirma: que esto funcione contra el Campus real. Falta el proveedor de
sesión oficial, falta la lista verificada por Pablo y falta la auditoría sintética posterior.
