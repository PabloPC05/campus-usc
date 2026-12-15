# Piloto Rust del Campus USC

Porción experimental, de solo lectura, del servidor MCP del Campus USC escrita en Rust. Cuatro
herramientas con paridad verificada contra el servidor Python de este mismo repositorio, sobre un
Campus **sintético**: sin red, sin credenciales y sin tocar la USC.

```bash
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio
./target/release/campus-mcp-rs doctor   # qué transporte, qué reloj, qué herramientas
cargo test                              # las pruebas del workspace
./target/release/campus-motor           # motor de sesión por líneas JSON (ventana nativa)
./target/release/campus-motor --doctor  # llavero compilado, política, protocolo y flujo
./target/release/campus-usc-ui          # la ventana nativa, que pide el estado a ese motor
./target/release/campus-usc-ui --demostracion   # la ventana con datos inventados, sin motor```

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
| [`docs/SAFE-WRITES.md`](docs/SAFE-WRITES.md) | escrituras con confirmación: modelo, garantías y contrato de integración |
| [`docs/CORREO-MOTOR.md`](docs/CORREO-MOTOR.md) | el motor de correo: contrato portado, adaptadores IMAP/Graph, saneado y lo que está bloqueado |
| [`docs/CORREO-INTEGRACION.md`](docs/CORREO-INTEGRACION.md) | cómo encaja el correo: el interruptor opt-in, las dos costuras y el delta del workspace |
| [`docs/CORREO-LICENCIA.md`](docs/CORREO-LICENCIA.md) | qué se reutiliza del motor privado y qué no, verificado con la API |
| [`docs/UI-NATIVA.md`](docs/UI-NATIVA.md) | la ventana nativa: decisión medida, contrato y límites |
| [`docs/AUTH-SESION.md`](docs/AUTH-SESION.md) | sesión y credenciales: el llavero nativo, el acceso oficial y lo que sigue bloqueado |
| [`docs/LOGIN-OFICIAL.md`](docs/LOGIN-OFICIAL.md) | qué hace la aplicación al entrar, qué haces tú y qué no hace nadie |
| [`docs/AUDIT-AUTH.md`](docs/AUDIT-AUTH.md) | la ejecución y los hallazgos de la auditoría de `campus-auth` || [`docs/REFERENCES.md`](docs/REFERENCES.md) | referencias externas, licencias y revisiones fijadas |

## Los diez crates

```
campus-core        dominio puro: texto, fechas, cursos, eventos, notas, saneado
campus-auth        transporte inyectable, sintético y HTTP, sesión, llavero nativo y acceso oficial
campus-mail        el motor de correo: contrato portado, adaptadores IMAP/Graph sobre costuras, saneado
campus-protocol    contrato MCP: registro de herramientas, esquemas copiados del oráculo y despacho
campus-public      fuentes públicas: catálogo, planes, horarios, exámenes e iCalendar
campus-ui          modelos de vista (sin toolkit) para la terminal
campus-ui-state    estados, textos, permisos, aprobación, teclado y contraste (sin toolkit)
campus-ui-desktop  la ventana nativa (egui/eframe): se abre a demanda y no deja procesos
campus-cli         los dos binarios: el adaptador rmcp y `campus-motor`, con su reloj inyectable
campus-writes      modelo de confirmación, aprobación humana, idempotencia y el lote 1 de P2; no
                   está conectado al servidor y solo corre contra el proveedor simulado
```

`#![forbid(unsafe_code)]` en los diez. Las dependencias directas van fijadas por versión exacta, con
`Cargo.lock` commiteado, y el árbol normal no lleva la pila TLS del sistema: el único cliente HTTP es
`reqwest` con `rustls` y las raíces dentro del binario. El llavero entra con `keyring = "=3.6.3"` y un
backend por plataforma (Keychain, Administrador de credenciales, Secret Service con keyutils), con
`crypto-rust` para que OpenSSL no aparezca en el lock.

Lo que la CI comprueba del árbol, medido y no prometido: trece dependencias directas externas
distintas (`rmcp`, `tokio`, `serde_json`, `rust_decimal`, `unicode-normalization`, `caseless`,
`thiserror`, `sha2`, `getrandom`, `reqwest`, `keyring`, `eframe` y `egui_kittest`, esta última
opcional y solo para generar capturas), todas con versión exacta, y un `Cargo.lock` que pasa de 509 a
560 entradas con el llavero y sus backends: los 10 paquetes del workspace y el resto externos.
## Los dorados

`fixtures/golden/` lo escribe el oráculo Python con
`tools/python-oracle/make_golden.py` y `make_micro_goldens.py`. Las pruebas de Rust los comparan byte
a byte, así que no hace falta Python para correr `cargo test`: hace falta Python para **regenerar**
los dorados, y eso está documentado en cada script.

El número de pruebas se cuenta, no se copia de este fichero:
`grep -rho '#\[test\]\|#\[tokio::test\]' crates/ | wc -l`. `docs/AUDIT-AUTH.md` recoge la salida
real de una ejecución de la rama de autenticación antes de consolidarse; la cifra de esta rama es la
del último `cargo test --workspace --locked`, no la de ese documento.

## Lo que este directorio no es

La fase 2 está empezando en este mismo workspace: `campus-auth::http` es el transporte HTTP real
(REST y AJAX, con techo de bytes y política de destinos) y el registro despacha 17 lecturas P1 más
las cuatro del piloto. El **binario sigue anunciando cuatro**, porque su transporte es sintético.
El contrato, el delta de dependencias y lo que falta están en
[`docs/HTTP-TRANSPORT.md`](docs/HTTP-TRANSPORT.md).

No es un reemplazo del paquete Python, no anuncia las 100 herramientas y no autentica a nadie: el
acceso oficial está bloqueado a propósito y `campus-motor` contesta `no_flow` si se le pide entrar.
Ver `docs/PILOT.md` para el alcance exacto, `docs/LOGIN-OFICIAL.md` para el reparto de
responsabilidades del acceso y `docs/SECURITY.md` para lo que queda fuera por diseño.