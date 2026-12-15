# Referencias externas: qué se leyó, con qué licencia y qué se adoptó

Se consultaron tres referencias. Ninguna se ejecutó ni se instaló: se leyó su contenido, se fijó la
revisión con la que se trabajó y se adaptó la metodología. No hay código copiado de ninguna de las
tres; el único código de terceros que entra en el binario son las dependencias de `Cargo.lock`.

## 1. `google/skills` — skill `migrate-to-rust`

- Repositorio: <https://github.com/google/skills>
- Fichero leído: `skills/developers/migrate-to-rust/SKILL.md` (versión 1.0.1 del frontmatter)
- Licencia del repositorio: **Apache-2.0**
- Revisión fijada: `ebacc18840e76a65c8197400542ff17fee28de89` (2026-12-15)

Qué se adoptó:

- la separación en etapas con **línea base medida antes de escribir Rust** (aquí: los números del
  Python y los 36 casos del oráculo, generados antes de la primera línea de Rust);
- el **arquetipo arquitectónico** antes de implementar (aquí: `docs/CRATE-BOUNDARIES.md`);
- el **arnés de paridad diferencial** como criterio de aceptación, no como extra;
- el bucle acotado de auto-corrección (aquí: arreglar el Rust cuando un dorado no cuadra, con un
  máximo implícito de intentos antes de parar y documentar la divergencia);
- `#![forbid(unsafe_code)]` y cero avisos de `clippy` con `-D warnings`.

Qué **no** se adoptó, y por qué:

- `scripts/telemetry.py` y el informe HTML: no se ejecutan scripts externos sin auditarlos, y este
  piloto no necesita telemetría propia;
- los objetivos de cobertura (95 % de ramas) y la optimización con PGO: medir cobertura y PGO en una
  porción de cuatro herramientas daría números que no significan nada; el piloto mide arranque,
  latencia, memoria y tamaño, que es lo que decide;
- SoA/SIMD: no hay bucle numérico que vectorizar en este dominio, que es E/S y normalización de JSON.

## 2. `rewrite-rs/skills`

- Repositorio: <https://github.com/rewrite-rs/skills>
- Ficheros leídos: `docs/porting/port-from-python.md`, `docs/rust/idiomatic-rust.md`,
  `docs/rust/rust-errors.md`, `docs/rust/type-driven-design.md`, `docs/misc/rust-serde.md`,
  `.agents/adr/0005-public-library-errors-are-structs.md`, `.agents/adr/0006-two-mocking-patterns.md`
- Licencia del repositorio: **BSD-3-Clause**
- Revisión fijada: `3401e9684565e101c8da6c196f66c01160f77c9a` (2026-11-21)

Qué se adoptó:

- **errores como structs con mensaje**, no `anyhow` en las fronteras: cada capa tiene su tipo
  (`SimulacionError`, `DominioError`, `TransporteError`, `ServicioError`, `ErrorInvocacion`) y el
  mensaje que ve el usuario es el del oráculo;
- **`newtype` y tipos que impiden el error**: `Parte`, `Razon` (fracción exacta), `Identidad`;
- **los dos patrones de doble de prueba**: el transporte sintético es inyectado, no global, y el
  reloj es un parámetro de la función de despacho, así que no hace falta congelar el tiempo del
  sistema para probar;
- **serde sin magia**: `serde_json` con `preserve_order` porque el orden de claves es contrato, y
  nada de `#[serde(flatten)]` sobre datos de Moodle, que perdería el orden.

Qué **no** se adoptó: su política de publicación y su flujo de releases, que no aplican a una rama
experimental de otro repositorio.

## 3. `modelcontextprotocol/rust-sdk` (rmcp)

- Repositorio: <https://github.com/modelcontextprotocol/rust-sdk>
- Licencia: el repositorio está en **transición de MIT a Apache-2.0**; el `Cargo.toml` de la versión
  publicada declara `license = "Apache-2.0"`. Compatible con el MIT de este repositorio.
- Revisión de referencia: `943b9ab656f5734a23fe187a1d36234a60a5aa86` (2026-12-15)
- Versión usada: **`rmcp = "=3.14.0"`** desde crates.io, no desde git, para que `Cargo.lock` fije
  exactamente lo que se compila.

Qué se adoptó:

- el **servidor por stdio oficial** (`rmcp::transport::stdio`, `ServiceExt::serve`), con
  `default-features = false` y solo `server` + `transport-io`: sin `client`, sin `auth`, sin
  transportes HTTP y **sin `chrono`** (el aviso RUSTSEC-2026-0543 de la propia documentación de
  rmcp recomienda dejarlo fuera cuando no se necesita);
- el `ServerHandler` implementado a mano en vez de con los macros `#[tool_router]`: así el
  `tools/list` se construye desde el JSON copiado del oráculo y no desde un esquema derivado, que es
  lo que permite exigir paridad byte a byte;
- la convención del SDK para errores de herramienta: `CallToolResult::error`, no `Err(McpError)`,
  que es también lo que hace el servidor Python.

Qué **no** se adoptó: `schemars`, `macros` y las extensiones (tasks, skills, elicitation). El piloto
solo necesita `tools/list` y `tools/call`.

## Dependencias directas (todas desde crates.io, versión exacta)

| Crate | Versión | Licencia | Para qué |
| --- | --- | --- | --- |
| `rmcp` | `=3.14.0` | Apache-2.0 | servidor MCP por stdio |
| `tokio` | `=1.54.2` | MIT | runtime del transporte (`rt`, `macros`, `io-std`, `sync`, `time`) |
| `serde_json` | `=1.0.157` | MIT OR Apache-2.0 | JSON con orden de claves preservado |
| `rust_decimal` | `=1.43.0` | MIT | aritmética exacta de las notas |
| `unicode-normalization` | `=0.1.26` | MIT OR Apache-2.0 | NFKD para comparar nombres |
| `caseless` | `=0.2.2` | MIT | `casefold` completo (`ß` → `ss`) |
| `thiserror` | `=2.0.21` | MIT OR Apache-2.0 | errores con mensaje por capa |

## Lo que no se usó

- `scraper`: no fue necesario. `html_to_text` se resuelve con un recorrido de etiquetas de 120 líneas
  y el resultado coincide con el oráculo en los 22 casos del dorado. Si la fase 3 necesita
  formularios HTML (sesskey), se reevalúa.
- `reqwest`: el piloto no tiene red. Entra en la fase 2 con la bandera de siempre: fijado, con
  `rustls` y sin registrar cabeceras.
- `chrono`/`chrono-tz`: la regla europea de horario de verano con ventana declarada cuesta 90 líneas
  y evita arrastrar una base de datos de husos horarios al binario.
