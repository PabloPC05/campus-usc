# Piloto Rust del Campus USC

Porción experimental, de solo lectura, del servidor MCP del Campus USC escrita en Rust. Cuatro
herramientas con paridad verificada contra el servidor Python de este mismo repositorio, sobre un
Campus **sintético**: sin red, sin credenciales y sin tocar la USC.

```bash
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio
./target/release/campus-mcp-rs doctor   # qué transporte, qué reloj, qué herramientas
./target/release/campus-motor           # motor de sesión por líneas JSON (ventana nativa)
./target/release/campus-motor --doctor  # llavero compilado, política, protocolo y flujo
cargo test                              # las pruebas del workspace
```

## Los dos binarios

| Binario | Qué es | Habla con la USC |
| --- | --- | --- |
| `campus-mcp-rs` | el servidor MCP por stdio: cuatro herramientas sobre el transporte sintético | no |
| `campus-motor` | el motor de sesión que conduce la ventana nativa: una orden JSON por línea, una respuesta por línea, y termina cuando la entrada se cierra | no |

`campus-motor` entiende cinco órdenes —`state`, `log_in`, `reconnect`, `log_out` e
`install_browser`— y contesta `{"type":"state","protocol":1,"state":{…}}` o
`{"type":"error","code":…,"message":…,"action":…}`. No es un daemon: un proceso por orden. Con
`--pruebas` usa un llavero en memoria y un directorio temporal, para que la CI no lea el llavero de
nadie. El contrato completo está en [`docs/AUTH-SESION.md`](docs/AUTH-SESION.md).

## Documentos

| Documento | Qué cuenta |
| --- | --- |
| [`docs/PILOT.md`](docs/PILOT.md) | alcance, criterio de éxito, divergencias conocidas |
| [`docs/PARITY-LEDGER.md`](docs/PARITY-LEDGER.md) | las 100 herramientas del oráculo, una a una |
| [`docs/CRATE-BOUNDARIES.md`](docs/CRATE-BOUNDARIES.md) | qué puede depender de qué y a qué crate va cada módulo |
| [`docs/PARITY-CONTRACT.md`](docs/PARITY-CONTRACT.md) | el contrato con `rust/parity-harness` |
| [`docs/MIGRATION-PRIORITIES.md`](docs/MIGRATION-PRIORITIES.md) | por dónde seguir, y cuándo parar |
| [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) | arranque, latencia, memoria y tamaño, medidos |
| [`docs/SECURITY.md`](docs/SECURITY.md) | lo que este piloto no toca y cómo se garantiza |
| [`docs/AUTH-SESION.md`](docs/AUTH-SESION.md) | sesión y credenciales: el llavero nativo, el acceso oficial y lo que sigue bloqueado |
| [`docs/LOGIN-OFICIAL.md`](docs/LOGIN-OFICIAL.md) | qué hace la aplicación al entrar, qué haces tú y qué no hace nadie |
| [`docs/AUDIT-AUTH.md`](docs/AUDIT-AUTH.md) | la ejecución real y los hallazgos de la auditoría de `campus-auth` |
| [`docs/REFERENCES.md`](docs/REFERENCES.md) | referencias externas, licencias y revisiones fijadas |

## Los cinco crates

```
campus-core      dominio puro: texto, fechas, cursos, eventos, notas, saneado
campus-auth      transporte inyectable, transporte sintético, sesión y credenciales
campus-protocol  contrato MCP: esquemas copiados del oráculo y despacho
campus-ui        modelos de vista (sin toolkit) para la futura ventana
campus-cli       los binarios: adaptador rmcp, órdenes, reloj inyectable y campus-motor
```

`#![forbid(unsafe_code)]` en los cinco. Ocho dependencias directas externas **distintas**, todas
fijadas, con `Cargo.lock` commiteado: `rmcp`, `tokio`, `serde_json`, `rust_decimal`,
`unicode-normalization`, `caseless`, `thiserror` y `keyring`. Son catorce **entradas** si se cuenta
cada declaración de cada crate, que es lo que cuenta la CI. La última entró con la fase de sesión y
es el llavero del sistema operativo, con un backend por plataforma; su cadena lleva `Cargo.lock` de
112 a 217 paquetes (212 externos y 5 del workspace). No hay ninguna crate de red.

## Los dorados

`fixtures/golden/` lo escribe el oráculo Python con
`tools/python-oracle/make_golden.py` y `make_micro_goldens.py`. Las pruebas de Rust los comparan byte
a byte, así que no hace falta Python para correr `cargo test`: hace falta Python para **regenerar**
los dorados, y eso está documentado en cada script.

El número de pruebas se cuenta, no se copia de este fichero: `grep -rho '#\[test\]\|#\[tokio::test\]'
crates/ | wc -l` da **147** en el workspace, **127** de ellas en `campus-auth`. Ejecutadas son **144**
(**124** de `campus-auth`), porque tres son de Windows y no se compilan en macOS. La ejecución y su
reparto por binario están en [`docs/AUDIT-AUTH.md`](docs/AUDIT-AUTH.md), que es el único documento que
recoge salida real de comandos: `cargo test --workspace --locked` sale con código 0, 144 en verde y 0
en rojo.

## Lo que este directorio no es

No es un reemplazo del paquete Python, no anuncia las 100 herramientas y no autentica a nadie: el
acceso oficial está bloqueado a propósito y `campus-motor` contesta `no_flow` si se le pide entrar.
Ver `docs/PILOT.md` para el alcance exacto, `docs/LOGIN-OFICIAL.md` para el reparto de
responsabilidades del acceso y `docs/SECURITY.md` para lo que queda fuera por diseño.
