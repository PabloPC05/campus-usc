# Piloto Rust del Campus USC

Porción experimental, de solo lectura, del servidor MCP del Campus USC escrita en Rust. Cuatro
herramientas con paridad verificada contra el servidor Python de este mismo repositorio, sobre un
Campus **sintético**: sin red, sin credenciales y sin tocar la USC.

```bash
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio
./target/release/campus-mcp-rs doctor   # qué transporte, qué reloj, qué herramientas
cargo test                              # 234 pruebas: paridad, stdio, dominio, correo y transporte
```

| Documento | Qué cuenta |
| --- | --- |
| [`docs/PILOT.md`](docs/PILOT.md) | alcance, criterio de éxito, divergencias conocidas |
| [`docs/PARITY-LEDGER.md`](docs/PARITY-LEDGER.md) | las 100 herramientas del oráculo, una a una |
| [`docs/CRATE-BOUNDARIES.md`](docs/CRATE-BOUNDARIES.md) | qué puede depender de qué y a qué crate va cada módulo |
| [`docs/PARITY-CONTRACT.md`](docs/PARITY-CONTRACT.md) | el contrato con `rust/parity-harness` |
| [`docs/MIGRATION-PRIORITIES.md`](docs/MIGRATION-PRIORITIES.md) | por dónde seguir, y cuándo parar |
| [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md) | arranque, latencia, memoria y tamaño, medidos |
| [`docs/SECURITY.md`](docs/SECURITY.md) | lo que este piloto no toca y cómo se garantiza |
| [`docs/CORREO-MOTOR.md`](docs/CORREO-MOTOR.md) | el motor de correo: contrato portado, adaptadores IMAP/Graph, saneado y lo que está bloqueado |
| [`docs/CORREO-INTEGRACION.md`](docs/CORREO-INTEGRACION.md) | cómo encaja el correo: el interruptor opt-in, las dos costuras y el delta del workspace |
| [`docs/CORREO-TRANSPORTE.md`](docs/CORREO-TRANSPORTE.md) | el transporte del correo: TLS, aplicación propia, token de `#45`, envío y lo que falta para hablar con un proveedor |
| [`docs/CORREO-AUDITORIA.md`](docs/CORREO-AUDITORIA.md) | modelo de amenazas, superficie de ataque y bloqueos con nombre |
| [`docs/CORREO-PRUEBA-REAL.md`](docs/CORREO-PRUEBA-REAL.md) | el plan de la prueba mínima de ida y vuelta, con sus prohibiciones |
| [`docs/CORREO-LICENCIA.md`](docs/CORREO-LICENCIA.md) | qué se reutiliza del motor privado y qué no, verificado con la API |
| [`docs/REFERENCES.md`](docs/REFERENCES.md) | referencias externas, licencias y revisiones fijadas |

## Los siete crates

```
campus-core      dominio puro: texto, fechas, cursos, eventos, notas, saneado
campus-auth      transporte inyectable, transporte sintético y la capa que sabe cómo se pide
campus-mail      el motor de correo: contrato portado, adaptadores IMAP/Graph sobre costuras, saneado
campus-transporte el transporte del correo: canal TLS inyectable, aplicación propia, token de #45, envío
campus-protocol  contrato MCP: esquemas copiados del oráculo y despacho
campus-ui        modelos de vista (sin toolkit) para la futura ventana
campus-cli       el binario: adaptador rmcp, órdenes y reloj inyectable
```

`#![forbid(unsafe_code)]` en los siete. Siete dependencias directas, todas fijadas, con
`Cargo.lock` commiteado; `campus-mail` y `campus-transporte` no añaden ninguna nueva.

## El correo, apagado por defecto

`campus-mail` implementa el motor de correo del contrato de `#39` —siete operaciones, alias de
carpeta, topes, `content_is_untrusted`, paginación y siete códigos de error— con adaptadores IMAP y
Graph sobre costuras inyectables. **No hay ruta a un buzón real**: el permiso del proveedor no está
demostrado, así que no se pide token, no se abre navegador y no se lee llavero. Con
`CAMPUS_USC_RS_CORREO=1` el servidor añade una sola herramienta, `correo_motor_estado`, que lo dice
tal cual —estado, transporte, proveedor, consentimiento, envío y una ficha por capacidad, todas
`disponible: false` con su motivo—; sin la variable, las cuatro herramientas de siempre.

`campus-transporte` añade el contrato del transporte y sus dobles: canal TLS implícito, aplicación
propia con alcance mínimo, costura de token del módulo de sesión de `#45`, envío de un mensaje de
prueba con aprobación ligada al contenido y direcciones propias verificadas, y los dos adaptadores
sobre ese canal. **No hay cliente TLS**: la costura está, la criptografía no, y por eso ningún
adaptador puede llegar a un servidor de verdad. Ver `docs/CORREO-TRANSPORTE.md`.

## Los dorados

`fixtures/golden/` lo escribe el oráculo Python con
`tools/python-oracle/make_golden.py` y `make_micro_goldens.py`. Las pruebas de Rust los comparan byte
a byte, así que no hace falta Python para correr `cargo test`: hace falta Python para **regenerar**
los dorados, y eso está documentado en cada script.

## Lo que este directorio no es

No es un reemplazo del paquete Python, no anuncia las 100 herramientas y no autentica a nadie. Ver
`docs/PILOT.md` para el alcance exacto y `docs/SECURITY.md` para lo que queda fuera por diseño.
