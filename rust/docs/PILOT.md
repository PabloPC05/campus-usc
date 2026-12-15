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

**No implementadas** y por tanto **no anunciadas**: las otras 96. Un cliente que hable con este
servidor ve cuatro herramientas y nada más. `docs/PARITY-LEDGER.md` lleva la cuenta de las 100
con su prioridad y su crate destino.

Tampoco hay:

- autenticación real: ni inicio de sesión en el navegador, ni token REST. El llavero del sistema
  **sí** está implementado (`keyring`, con un backend por plataforma) y la cookie y su `sesskey`
  tienen su sitio en él, pero ningún binario de esta distribución obtiene una sesión que guardar: el
  adaptador de acceso está bloqueado a propósito y contesta `no_flow`. Los detalles, en
  `docs/AUTH-SESION.md` y `docs/LOGIN-OFICIAL.md`;
- red: ni `reqwest`, ni `hyper`, ni cliente HTTP de ninguna clase, ni DNS. El transporte es un
  fixture compilado dentro del binario. La biblioteca no abre ningún socket; las pruebas de
  `campus-auth` levantan un «Moodle» de juguete en `127.0.0.1`, y eso es loopback, sin TLS y sin salir
  del equipo;
- escrituras: ni mensajes, ni entregas, ni cuestionarios, ni finalizaciones. `writes.enabled` va en
  `false` porque las escrituras son de otra fase, no porque falte encender un interruptor;
- interfaz gráfica: hay modelos de vista en `campus-ui` y un motor de sesión en `campus-motor`, y
  nada que pinte todavía.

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

## Tres modos, y el de por defecto está cerrado

| `CAMPUS_USC_RS_FIXTURES` | credencial en el almacén | Transporte | Qué contesta |
| --- | --- | --- | --- |
| ausente (o cualquier cosa que no sea un sí) | no | `campus-auth::sin_credencial::SinCredencial` | `SinSesion` en **todas** las llamadas, con el texto del oráculo |
| ausente | sí (`campus-mcp-rs acceso`) | `campus-auth::http::TransporteHttp` | el Campus de verdad, solo por `https://cv.usc.es` |
| `1`, `si`, `sí`, `true`, `yes` | da igual | `campus-auth::sintetico::Sintetico` | el Campus inventado de las fixtures |

El defecto es el cerrado por una razón concreta: **no hay caída a datos sintéticos**. Si el binario
contestara el Campus de mentira sin que nadie lo pida, un cliente no tendría forma de distinguir
esos cursos de los suyos, y un «no hay sesión» se convertiría en una respuesta con datos. Las cuatro
herramientas se siguen anunciando —el oráculo también las anuncia sin sesión—, y las tres que leen
del Campus (`list_courses`, `list_pending_work`, `get_my_grades`) fallan cerradas con el mensaje del
oráculo hasta que hay credencial o hasta que alguien enciende el modo fixtures a propósito.

`simulate_grade` es la excepción, y no es un descuido: no lee nada. Calcula la media ponderada sobre
los números que le pasan, sin cuenta y sin red, igual que en el oráculo. Negarle eso no protegería
ningún dato; lo que no puede hacer en modo cerrado es leer del Campus, y no lo hace.

El tercer modo es el **acceso local**: el alumno pega un token REST de mínimo privilegio con
`campus-mcp-rs acceso` (se lee de la entrada estándar, nunca de un argumento) y el binario habla con
el Campus con esa credencial, solo por `https://cv.usc.es`. No hay navegador, ni cookies del
navegador de nadie, ni llavero del sistema, ni OAuth, ni MFA: lo que hay es un token que una persona
ya tenía. `campus-mcp-rs salir` la borra. Como el modo se decide por lo que hay en el almacén de este
equipo, **fixtures manda**: con la variable puesta no se construye ni un cliente HTTP, para que
quien mide la paridad no acabe haciendo tráfico real por tener una sesión guardada. Y una sesión que
venga del entorno (`USC_MOODLE_SESSION`) no se usa: la pone cualquiera.

`campus-mcp-rs doctor` dice cuál está puesto —y, en modo acceso, **no** pregunta al Campus—,
`campus-mcp-rs manifest` lo publica en `server.source` (`closed`, `access` o `synthetic`), y las
instrucciones del servidor cambian con el modo: en producción dicen que no hay sesión, no que haya
un Campus sintético. Hay pruebas de las tres ramas en `crates/campus-cli/tests/stdio.rs`, contra el
binario, por stdio. El contrato de la credencial y lo que queda bloqueado están en
`docs/ACCESO-LOCAL.md`.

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

1. **Paridad comprobada**: las cuatro herramientas devuelven el mismo texto que el oráculo para
   los mismos argumentos, incluidos los errores. Lo comprueba `crates/campus-protocol/tests/paridad_piloto.rs`
   contra 36 casos generados por el oráculo, y `crates/campus-core/tests/micro_paridad.rs` contra
   los dorados de las piezas sueltas (HTML, horas de Madrid, claves, números, saneado).
2. **Protocolo correcto por stdio**: saludo, `tools/list`, `tools/call`, stdout limpio y salida
   ordenada al cerrar la entrada. Lo comprueban las siete pruebas de `crates/campus-cli/tests/stdio.rs`
   contra el binario compilado, incluida la negociación de versión con las tres revisiones del
   protocolo con las que hablan los clientes actuales.
3. **Coste medido**: arranque, latencia, memoria y tamaño, comparados con el Python.
   Ver `docs/BENCHMARKS.md`: 2,29 ms frente a 257 ms de arranque, 4 MiB frente a 91 MiB de memoria.
4. **Riesgo acotado**: `#![forbid(unsafe_code)]` en los diez crates, dependencias fijadas y
   contadas (trece directas externas distintas, una opcional, todas con versión exacta y
   `Cargo.lock` commiteado),
   sin credenciales reales en el binario y sin que ningún crate abra un socket salvo el transporte
   HTTP, que va con `rustls` y su política de destinos. Ver `docs/CRATE-BOUNDARIES.md` y
   `docs/SECURITY.md`.
Lo que el piloto **no** puede demostrar todavía: que el acceso oficial real funcione, porque el
proveedor está bloqueado y ninguna pieza habla con un navegador; ni que las escrituras con
confirmación se porten sin perder garantías. Las sesiones y el llavero ya están portados, y lo que se
ha probado de ellos —y lo que no— está en `docs/AUTH-SESION.md`.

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
- `CRATE-BOUNDARIES.md` — qué puede depender de qué, y a qué crate va cada módulo Python.
- `PARITY-CONTRACT.md` — el contrato con `rust/parity-harness`.
- `MIGRATION-PRIORITIES.md` — por dónde seguir si el piloto se aprueba.
- `BENCHMARKS.md` — los números y cómo repetirlos.
- `SECURITY.md` — lo que este piloto no toca y por qué.
- `AUTH-SESION.md` — sesión y credenciales: el llavero, el acceso oficial y lo que sigue bloqueado.
- `LOGIN-OFICIAL.md` — qué hace la aplicación al entrar, qué haces tú y qué no hace nadie.
- `AUDIT-AUTH.md` — la ejecución real de la suite y los hallazgos de la auditoría de `campus-auth`.
- `REFERENCES.md` — las referencias externas, con licencia y revisión fijada.
