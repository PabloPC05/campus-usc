# Piloto Rust del Campus USC

Porción experimental, de solo lectura, del servidor MCP del Campus USC escrita en Rust. Cuatro
herramientas con paridad verificada contra el servidor Python de este mismo repositorio, sobre un
Campus **sintético**: sin red, sin credenciales y sin tocar la USC.

```bash
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio
./target/release/campus-mcp-rs doctor   # qué transporte, qué reloj, qué herramientas
./target/release/campus-usc-ui --demostracion   # la ventana nativa, con datos inventados
cargo test                              # paridad, stdio, dominio y la ventana sin abrirla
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
| [`docs/DISTRIBUTION.md`](docs/DISTRIBUTION.md) | el artefacto de los seis destinos: qué lleva, las 26 comprobaciones y qué está medido |
| [`docs/CLIENTES.md`](docs/CLIENTES.md) | los documentos de cliente y el `.mcpb`: qué declaran y qué no se promete |
| [`docs/UI-NATIVA.md`](docs/UI-NATIVA.md) | la ventana nativa: decisión medida, contrato y límites |
| [`docs/REFERENCES.md`](docs/REFERENCES.md) | referencias externas, licencias y revisiones fijadas |

## Los siete crates

```
campus-core        dominio puro: texto, fechas, cursos, eventos, notas, saneado
campus-auth        transporte inyectable, transporte sintético y la capa que sabe cómo se pide
campus-protocol    contrato MCP: esquemas copiados del oráculo y despacho
campus-ui          modelos de vista (sin toolkit) para la terminal
campus-cli         el binario MCP: adaptador rmcp, órdenes y reloj inyectable
campus-ui-state    estados, textos, permisos, aprobación, teclado y contraste (sin toolkit)
campus-ui-desktop  la ventana nativa (egui/eframe): se abre a demanda y no deja procesos
```

`#![forbid(unsafe_code)]` en los siete. Las dependencias directas van fijadas por versión exacta,
con `Cargo.lock` commiteado, y `cargo tree` no tiene ningún cliente HTTP.

## Los dorados

`fixtures/golden/` lo escribe el oráculo Python con
`tools/python-oracle/make_golden.py` y `make_micro_goldens.py`. Las pruebas de Rust los comparan byte
a byte, así que no hace falta Python para correr `cargo test`: hace falta Python para **regenerar**
los dorados, y eso está documentado en cada script.

## Lo que este directorio no es

No es un reemplazo del paquete Python, no anuncia las 100 herramientas y no autentica a nadie. Ver
`docs/PILOT.md` para el alcance exacto y `docs/SECURITY.md` para lo que queda fuera por diseño.
