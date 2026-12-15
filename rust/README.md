# Piloto Rust del Campus USC

Porción experimental, de solo lectura, del servidor MCP del Campus USC escrita en Rust. Cuatro
herramientas con paridad verificada contra el servidor Python de este mismo repositorio, sobre un
Campus **sintético**: sin red, sin credenciales y sin tocar la USC.

```bash
cargo build --release
./target/release/campus-mcp-rs          # servidor MCP por stdio
./target/release/campus-mcp-rs doctor   # qué transporte, qué reloj, qué herramientas
cargo test                              # paridad, stdio, dominio, correo y la ventana sin abrirla
./target/release/campus-usc-ui --demostracion   # la ventana nativa, con datos inventados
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
| [`docs/SAFE-WRITES.md`](docs/SAFE-WRITES.md) | escrituras con confirmación: modelo, garantías y contrato de integración |
| [`docs/CORREO-MOTOR.md`](docs/CORREO-MOTOR.md) | el motor de correo: contrato portado, adaptadores IMAP/Graph, saneado y lo que está bloqueado |
| [`docs/CORREO-INTEGRACION.md`](docs/CORREO-INTEGRACION.md) | cómo encaja el correo: el interruptor opt-in, las dos costuras y el delta del workspace |
| [`docs/CORREO-TRANSPORTE.md`](docs/CORREO-TRANSPORTE.md) | el transporte del correo: TLS, aplicación propia, token de `#45`, envío y lo que falta para hablar con un proveedor |
| [`docs/CORREO-AUDITORIA.md`](docs/CORREO-AUDITORIA.md) | modelo de amenazas, superficie de ataque y bloqueos con nombre |
| [`docs/CORREO-PRUEBA-REAL.md`](docs/CORREO-PRUEBA-REAL.md) | el plan de la prueba mínima de ida y vuelta, con sus prohibiciones |
| [`docs/CORREO-LICENCIA.md`](docs/CORREO-LICENCIA.md) | qué se reutiliza del motor privado y qué no, verificado con la API |
| [`docs/UI-NATIVA.md`](docs/UI-NATIVA.md) | la ventana nativa: decisión medida, contrato y límites |
| [`docs/REFERENCES.md`](docs/REFERENCES.md) | referencias externas, licencias y revisiones fijadas |

## Los once crates

```
campus-core        dominio puro: texto, fechas, cursos, eventos, notas, saneado
campus-auth        transporte inyectable, transporte sintético y el transporte HTTP con su política
campus-mail        el motor de correo: contrato portado, adaptadores IMAP/Graph sobre costuras, saneado
campus-transporte  el transporte del correo: contrato de canal TLS, aplicación propia y envío, sin red
campus-public      fuentes públicas de la USC: lo que se lee sin sesión del alumno
campus-protocol    contrato MCP: registro de herramientas, esquemas copiados del oráculo y despacho
campus-ui          modelos de vista (sin toolkit) para la terminal
campus-ui-state    estados, textos, permisos, aprobación, teclado y contraste (sin toolkit)
campus-ui-desktop  la ventana nativa (egui/eframe): se abre a demanda y no deja procesos
campus-cli         el binario MCP: adaptador rmcp, órdenes y reloj inyectable
campus-writes      modelo de confirmación, aprobación humana, idempotencia, los dos lotes de P2 y la
                   allowlist 2025/2026 de la validación real; no está conectado al servidor y solo
                   corre contra el proveedor simulado
```

`#![forbid(unsafe_code)]` en los once. Las dependencias directas van fijadas por versión exacta,
con `Cargo.lock` commiteado, y `cargo tree` no tiene la pila TLS del sistema: el único cliente HTTP
es `reqwest` con `rustls` y las raíces dentro del binario.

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

`fixtures/golden/` lo escribe el oráculo Python con `tools/python-oracle/make_golden.py`,
`make_micro_goldens.py` y `capturar_cable.py`. Las pruebas de Rust los comparan byte a byte, así que
no hace falta Python para correr `cargo test`: hace falta Python para **regenerar** los dorados, y
eso está documentado en cada script. `cable_listas.json` no sale de una función del oráculo sino de
su cable: el script arranca el servidor Python por stdio y guarda el `tools/call` literal, que es lo
que dice cuántos bloques de `content` manda una herramienta que devuelve una lista.

## Lo que este directorio no es

La fase 2 está empezando en este mismo workspace: `campus-auth::http` es el transporte HTTP real
(REST y AJAX, con techo de bytes y política de destinos) y el registro despacha 33 lecturas P1 más
las cuatro del piloto. El **binario sigue anunciando cuatro**, porque su transporte es sintético.
El contrato, el delta de dependencias y lo que falta están en
[`docs/HTTP-TRANSPORT.md`](docs/HTTP-TRANSPORT.md).

No es un reemplazo del paquete Python, no anuncia las 100 herramientas y no autentica a nadie. Ver
`docs/PILOT.md` para el alcance exacto y `docs/SECURITY.md` para lo que queda fuera por diseño.
