# Rust piloto: referencias externas y equivalentes de dependencias

Documento de investigación para el piloto de migración Python -> Rust del servidor MCP local
(`mcp-usc`, 100 herramientas declaradas en `TOOL_INVENTORY["total"]`, oráculo = implementación
Python actual). Licencia del repo: MIT.

Fecha de consulta: **2026-12-15** (UTC). Todo dato de esta página se leyó en esta sesión con
`curl` contra la API de GitHub, `raw.githubusercontent.com`, la API de crates.io, PyPI y
documentación oficial (ver [Fuentes consultadas](#fuentes-consultadas)). Lo que no se pudo
verificar aparece marcado como **no verificado** y se recoge en la
[última sección](#no-verificado).

## 0. Punto de partida (el oráculo Python)

Datos leídos del propio repo, necesarios para justificar cada equivalencia:

| Pieza Python | Dónde | Equivalente Rust a decidir |
| --- | --- | --- |
| `mcp==1.30.0` (SDK MCP) | `constraints.txt` | `rmcp` |
| `httpx==0.29.0` | `constraints.txt` | `reqwest` + `rustls` |
| `beautifulsoup4==4.15.0`, `soupsieve==2.10` | `constraints.txt` | `scraper` / `html5ever` |
| `pypdf==6.21.4` | `constraints.txt` | `pdf-extract` / `lopdf` |
| `keyring==25.7.0` | `constraints.txt` | `keyring` (+ `security-framework`, `windows-sys`) |
| `zoneinfo` + `tzdata==2026.6`, `MADRID = ZoneInfo("Europe/Madrid")` | `core/src/campus_usc_core/domain.py:5,9` | `chrono` + `chrono-tz` / `jiff` |
| `starlette`, `uvicorn`, `sse-starlette` | `constraints.txt` | sólo si el piloto expone HTTP |
| CLI (`project.scripts`, `click`) | `pyproject.toml` | `clap` |
| Sin GUI hoy (terminal) | — | `Slint` / `Tauri 2` / `Iced` |

Restricciones del producto Rust que gobiernan los veredictos: Rust idiomático,
`#![forbid(unsafe_code)]` en código propio, dependencias mínimas y fijadas por `Cargo.lock`,
sin OpenSSL si se puede, cero infraestructura, distribución gráfica en macOS/Windows/Linux.

---

## 1. Las tres referencias (revisiones fijadas)

| # | Repo | Commit (fijado) | Licencia verificada | Qué es |
| --- | --- | --- | --- | --- |
| 1 | `google/skills` | `ebacc18840e76a65c8197400542ff17fee28de89` | Apache-2.0 (GitHub `/license` y `LICENSE`; el árbol raíz no tiene fichero `NOTICE`) | Skill de agente que orquesta una migración completa a Rust seguro, con telemetría y PGO |
| 2 | `rewrite-rs/skills` | `3401e9684565e101c8da6c196f66c01160f77c9a` | BSD-3-Clause (`LICENSE`: "Copyright (c) 2026-Present, rewrite.rs"; GitHub: `BSD-3-Clause`) | 28 skills de criterio para escribir Rust idiomático y portar código |
| 3 | `modelcontextprotocol/rust-sdk` | `943b9ab656f5734a23fe187a1d36234a60a5aa86` | Transición MIT -> Apache-2.0; GitHub la marca **NOASSERTION**/"Other" | SDK oficial de MCP en Rust: crates `rmcp` y `rmcp-macros` |

Los tres commits existen y devolvieron contenido en esta sesión (listados de la API de GitHub y
ficheros crudos). No se clonó ningún repositorio ni se ejecutó código de terceros.

### 1.1 `google/skills` — skill `migrate-to-rust`

Contenido exacto de `skills/developers/migrate-to-rust/` en el commit fijado:

| Ruta | Tipo | Bytes | Qué es | ¿Lo ejecutamos? |
| --- | --- | --- | --- | --- |
| `SKILL.md` | fichero | 12.556 | Metodología (217 líneas). Frontmatter: `version: "1.0.1"`, `publisher: google`, `category: ApplicationDevelopment` | No se ejecuta: se lee y se adapta |
| `scripts/telemetry.py` | fichero | 42.399 | CLI de telemetría: `init`, `scan-codebase`, `start-bucket`, `log-opportunity`, `log-test-run`, `log-parity-run`, `log-benchmark`, `log-spotlight`, `set-story`, `render-infographic`; escribe `migration_telemetry.json` | **No** (script Python de terceros) |
| `references/pgo_and_telemetry_guide.md` | fichero | 17.673 | Estándares de ingeniería, especificación del blueprint de 6 secciones, recetas de telemetría y pipeline PGO/LLVM | No se ejecuta: se lee |
| `references/infographic_template.html` | fichero | 63.070 | Plantilla del informe HTML interactivo | **No** |

Metodología tal como está escrita en `SKILL.md`:

| Etapa | Qué manda hacer |
| --- | --- |
| Contrato de ejecución | (1) puerta de confirmación antes de compilar/ejecutar código ajeno; (2) progresión continua Stage 1 -> Stage 2; (3) **auto-reparación acotada a 5 iteraciones** (o 15 min/fase), registrando el fallo en vez de iterar sin fin |
| Stage 0 — baseline | Clonar/inspeccionar, `telemetry.py init` (bucket `discovery`), `scan-codebase --phase before`, compilar el legado en release y capturar salidas doradas + wall-clock + RSS pico (`legacy_baseline`) |
| Stage 1 — blueprint | Auditoría con `log-opportunity` (oportunidades y **bugs latentes** del legado) y blueprint de 6 secciones: censo y bugs, arquitectura destino con tabla de mapeo fichero/símbolo -> módulo Rust, ergonomía de API (antes/después), arnés de tests y estrategia de paridad, escalera de 4 benchmarks + PGO, hoja de ruta |
| Stage 2.1 — andamiaje | Workspace con `#![forbid(unsafe_code)]` en `src/lib.rs` y `src/main.rs`, <= 400 LOC por fichero, rustdoc completo con doc-tests |
| Stage 2.2 | Tipos de dominio y kernels SoA/SIMD, benchmarks `safe_rust` y `soa_simd` |
| Stage 2.3 — crucible | `cargo test --all-targets`, `cargo test --doc`, `cargo clippy --all-targets`; unit + doc + `proptest`; objetivo >= 95 % de cobertura de ramas, 0 warnings; hasta 5 iteraciones de auto-reparación |
| Stage 2.4 — paridad A/B | Arnés diferencial sobre N semillas deterministas, épsilon documentado (`--max-abs-error`), bisección del primer paso divergente, hasta 5 iteraciones |
| Stage 2.5 — PGO | `-Cprofile-generate` -> `llvm-profdata merge` -> `-Cprofile-use` + `lto = "fat"`; revalidar tests y paridad sobre el binario PGO; log `pgo_lto` |
| Cierre | Censo final (`scan-codebase --phase after`), spotlight antes/después, relato en primera persona e infografía HTML |

Observación de encaje: la skill está pensada para cargas numéricas (C++/Fortran/SoA/SIMD, épsilon
de coma flotante, PRNG determinista). Nuestro servidor es I/O-bound (JSON-RPC sobre stdio/HTTP,
HTML y PDF), así que las piezas de SIMD y PGO no son el eje del piloto. La parte reutilizable es la
*secuencia* (baseline -> blueprint -> implementación -> crucible -> paridad), la puerta de
confirmación y el tope de iteraciones.

### 1.2 `rewrite-rs/skills` — 28 skills de criterio

Estructura en el commit fijado: `skills/{rust,porting,workflow,misc}` (más `in-progress/`, que el
README excluye de la copia manual). Hay exactamente **28** `SKILL.md` en el árbol recursivo.

| Bucket | Skill | Propósito (descripción del `SKILL.md`/README) |
| --- | --- | --- |
| rust | `idiomatic-rust` | Rust que se lee como Rust, sin ceremonia |
| rust | `ownership-not-clone` | Ownership y borrowing en vez de `clone`, `Rc`, `RefCell` |
| rust | `rust-errors` | `Result` en vez de `unwrap`; tipos de error accionables |
| rust | `type-driven-design` | Hacer ilegales los estados ilegales |
| rust | `rust-api-design` | Superficie pública, diseño de traits, semver |
| rust | `async-rust` | Runtimes, cotas `Send`, cancelación, trabajo bloqueante |
| rust | `unsafe-rust` | Justificar y verificar `unsafe` con Miri |
| rust | `rust-performance` | Perfilar primero; flags de codegen como último 5 % |
| rust | `rust-concurrency` | Hilos, canales, locks y atómicos según carga |
| rust | `rust-observability` | Eventos estructurados con campos, spans, sin secretos en logs |
| rust | `rust-docs` | Doc comments como contrato + doctests que corren |
| porting | `port-to-rust` | **Contrato de paridad**, secuencia de fases y prueba diferencial |
| porting | `port-from-python` | Mapeo Python->Rust y la frontera PyO3 (`MAPPING.md`, `BOUNDARY.md`) |
| porting | `port-from-typescript` | Mapeo TS/JS, napi-rs y wasm |
| porting | `port-from-go` | Goroutines, canales, interfaces, error values |
| porting | `port-from-java` | Jerarquías -> enums, excepciones -> `Result` |
| porting | `port-from-cpp` | RAII, punteros inteligentes, plantillas, `cxx` |
| porting | `port-from-c` | Punteros, unions, frontera `bindgen` |
| workflow | `rust-testing` | Tests que fallan cuando cambia el comportamiento, paridad incluida |
| workflow | `rust-code-review` | Revisión en dos ejes (estándares y especificación) de un diff Rust |
| workflow | `setup-rust-skills` | Lint, formato y postura del proyecto registrada (user-invoked) |
| workflow | `rust-skills-map` | Enrutador: qué skill posee cada decisión (user-invoked) |
| misc | `rust-supply-chain` | Avisos, licencias y duplicados de dependencias, cada uno con decisión (`DENY.md`) |
| misc | `rust-macros` | Macros como último recurso, `macro_rules!` primero |
| misc | `rust-serde` | Serde como frontera validante entre wire format y tipo de dominio |
| misc | `rust-ffi` | Frontera FFI traductora, sin pánicos que la crucen |
| misc | `setup-rust-ci` | Workflow de GitHub Actions que ejecuta lo mismo que local |
| misc | `setup-rust-pre-commit` | Hooks rápidos de formato y lint; la puerta queda en CI |

Lo reutilizable para nuestro caso, en concreto:

| Idea de `port-to-rust` | Por qué encaja |
| --- | --- |
| "Un port es un movimiento que preserva comportamiento y nada más" | Los cambios de comportamiento y las mejoras van en commits separados; si no, el arnés diferencial no distingue regresión de mejora |
| Contrato de paridad escrito antes del código (`PARITY-CONTRACT.md`) | Define unidad de paridad (para nosotros: respuesta JSON-RPC por herramienta), diferencias aceptables (orden de claves, formato numérico, tiempos) y las inaceptables |
| Cinco fases: inventario y costura, caracterizar, portar hoja primero, correr ambos, cortar y borrar | Encaja con el "strangler" a nivel de proceso: el servidor Python sigue respondiendo mientras el Rust cubre herramienta a herramienta |
| Tres estados finales (A reemplazo, B núcleo Rust con binding, C andamiaje) | Elegimos **A**: binario Rust, costura = proceso/protocolo; nada de PyO3 |
| "Phase 2 caracteriza el comportamiento que existe, bugs incluidos" | El oráculo es el Python actual, no el Python deseado |
| Trampas de `port-from-python` | Ancho de enteros (`i64` vs `int`), `//`/`%` (usar `div_euclid`/`rem_euclid`), `str` vs `bytes`, truthiness, excepciones -> `Result` |

`evals/` contiene casos de evaluación, pero el propio README dice que **no hay resultados de
benchmark publicados**; no se usan como evidencia de eficacia.

### 1.3 `modelcontextprotocol/rust-sdk` — `rmcp`

| Dato | Valor verificado |
| --- | --- |
| `LICENSE` (12.227 B) | Texto de transición: el proyecto pasa de MIT a Apache-2.0; el código nuevo y las contribuciones de especificación son Apache-2.0; las contribuciones de documentación son CC-BY-4.0; las contribuciones MIT sin consentimiento de relicencia **siguen siendo MIT** |
| Metadatos | GitHub `.license.spdx_id = NOASSERTION`, `.license.name = Other`; el `Cargo.toml` del workspace declara `license = "Apache-2.0"`; crates.io para `rmcp 3.14.0` da `Apache-2.0` |
| Crates del repo | `crates/rmcp` y `crates/rmcp-macros` (más `examples/*` y `conformance` como miembros del workspace) |
| Versión / edición / MSRV | `3.14.0`, `edition = "2024"`, `rust-version = "1.88"` |
| Dependencias base declaradas | `tokio`, `serde`, `serde_json` (README, "Third Dependencies") y `schemars` para JSON Schema 2020-12 |

Transportes que ofrece (tabla del README, con la feature de Cargo que los activa):

| Transporte | Feature(s) | Nota |
| --- | --- | --- |
| **stdio** | `transport-io` (cliente y servidor) | `stdin`/`stdout`; la forma estándar de lanzar servidores MCP locales como procesos hijo |
| Proceso hijo (cliente) | `transport-child-process` | Lanza el binario servidor y habla por su stdio |
| **Streamable HTTP** (servidor) | `transport-streamable-http-server` | Expone un servicio Tower montable en cualquier router `axum`/`hyper` |
| Streamable HTTP (cliente) | `transport-streamable-http-client-reqwest` | Cliente HTTP sobre `reqwest` |
| Worker / en proceso | `transport-worker` | Para incrustar y testear sin I/O real |

Puntos que condicionan el piloto:

- **HTTP+SSE legado (`2024-11-05`) es un no-objetivo deliberado**: el SDK apunta a las revisiones
  `2025-11-25` y `2026-07-28` y no incluye transporte HTTP+SSE de dos extremos. Si el servidor
  Python (`mcp==1.30.0`) hablara esa revisión, habría diferencia de superficie, no de
  implementación.
- `tokio` figura en `[dependencies]` de `crates/rmcp` **sin `optional`** (features `sync`,
  `macros`, `rt`, `time`): usar `rmcp` implica arrastrar `tokio`.
- Features por defecto: `base64`, `chrono`, `macros`, `server`, `skill-digest` (es decir, `chrono`
  entra por defecto; el resto de transportes y `auth`, `schemars`, `reqwest` son opt-in).
- `DEPENDENCY_POLICY.md`: todo lo que no necesita todo el mundo va detrás de una feature "para que
  los builds de los consumidores queden ligeros"; requisitos con caret; MSRV subir es *breaking*.
- El README (1.945 líneas) cubre tools, resources, prompts, sampling, elicitation, roots, logging,
  completions, subscriptions, tareas largas, caché, paginación (tope de 64 páginas) y negociación
  de versión de protocolo: es la referencia de comportamiento observable para el arnés A/B.

---

## 2. Equivalentes de dependencias (datos de crates.io)

Convención de las tablas: **versión** = última estable en crates.io el 2026-12-15; **licencia** =
campo SPDX del crate en crates.io; **deps directas** = número de dependencias normales **no
opcionales** declaradas en crates.io para esa versión exacta (métrica de "peso" reproducible;
las **transitivas no están verificadas**: crates.io no las expone y `lib.rs` respondió 403).

### 2.1 Núcleo: runtime, serialización, MCP

| Necesidad | Crate | Versión | Licencia | MSRV | Deps directas | Plataformas | Veredicto |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Runtime async | `tokio` | 1.54.2 (2026-12-11) | MIT | 1.85 | 1 | macOS/Windows/Linux | **Sí**. Es la base de `rmcp` y `reqwest`; viene igualmente |
| Alternativa sin runtime (stdio) | bucle propio JSON-RPC con `serde_json` | — | — | — | — | multiplataforma | **Sí, como plan B**: un servidor MCP stdio es un bucle bloqueante leer-línea/responder-línea; renuncias al SDK oficial y a la conformidad |
| Alternativa de runtime | `smol` 2.0.2 / `async-std` 1.13.2 | — | — | — | — | — | **No**: `async-std` está marcado en crates.io como "Deprecated in favor of `smol`", y `rmcp` depende de `tokio` de forma no opcional |
| Serialización | `serde` | 1.0.230 (2026-12-08) | MIT OR Apache-2.0 | 1.71 | 1 | todas | **Sí**, con `derive` |
| JSON | `serde_json` | 1.0.157 (2026-12-07) | MIT OR Apache-2.0 | 1.71 | 5 | todas | **Sí** |
| MCP | `rmcp` | 3.14.0 (2026-12-14) | Apache-2.0 | 1.88 | 15 | todas | **Sí**, con `default-features = false` + `server` + `transport-io` y `Cargo.lock` |
| Macros MCP | `rmcp-macros` | 3.14.0 (2026-12-14) | Apache-2.0 | 1.88 | — | todas | Sí, sólo si se instrumentan las 100 herramientas con `#[tool]` |

Nota de encaje: elegir `rmcp` fija `tokio`, `serde`, `serde_json`, `thiserror`, `futures`,
`indexmap`, `tracing`, `tokio-util`, `pin-project-lite`, `percent-encoding`,
`unicode-general-category`, `unicode-normalization` (dependencias no opcionales del crate) y, con
`server`, también `schemars`, `pastey` y `uuid`. Es el precio de que el protocolo no sea código
propio; todo lo demás del piloto debería ser `serde` + biblioteca estándar.

### 2.2 HTTP cliente y TLS

| Necesidad | Crate | Versión | Licencia | MSRV | Deps directas | Plataformas | Veredicto |
| --- | --- | --- | --- | --- | --- | --- | --- |
| HTTP cliente | `reqwest` | 0.13.5 (2026-09-08) | MIT OR Apache-2.0 | 1.85.0 | 21 | mac/Win/Linux (+wasm) | **Sí**. En 0.13 la feature `default-tls` **es `rustls`** (no `native-tls`): OpenSSL no entra por defecto |
| TLS | `rustls` | 0.23.49 (2026-12-11) | Apache-2.0 OR ISC OR MIT | 1.71 | — | todas | **Sí** |
| Verificación de plataforma | `rustls-platform-verifier` | 0.7.1 (2026-09-24) | MIT OR Apache-2.0 | — | — | mac/Win/Linux | Entra con la feature `rustls` de `reqwest` |
| Proveedor criptográfico | `aws-lc-rs` | 1.20.0 (2026-12-12) | ISC AND (Apache-2.0 OR ISC) | — | — | todas | Aceptable con matices (ver abajo). En builds **no FIPS**: "CMake is never required", "Bindgen is never required" (bindings pregenerados); NASM sólo aplica a Windows x86/x86-64 y `rustls` activa `aws-lc-rs/prebuilt-nasm` |
| Proveedor alternativo | `ring` | 0.17.14 (2025-03-11) | Apache-2.0 AND ISC | — | — | todas | Alternativa vía `rustls` feature `ring` si se quiere evitar `aws-lc-sys` |
| HTTP cliente sin runtime | `ureq` | 3.6.0 (2026-12-05) | MIT OR Apache-2.0 | 1.85 | 5 | todas | **Plan B** para un binario sin `tokio`; con `rustls` es opt-in |

Peso de `reqwest`, con lo verificado: 21 dependencias directas no opcionales (incluye `hyper`,
`hyper-util`, `tokio`, `tower`, `tower-http`, `url`, `bytes`, `http`). Es el crate más "caro" del
conjunto después de la GUI. Si el piloto sólo necesita hablar con un Moodle, conviene valorar
`ureq` (5 deps directas) o incluso `reqwest` sin `http2`/`system-proxy` (features `default` =
`default-tls, charset, http2, system-proxy`).

### 2.3 HTML y PDF

| Necesidad | Crate | Versión | Licencia | MSRV | Deps directas | Veredicto |
| --- | --- | --- | --- | --- | --- | --- |
| HTML + selectores CSS (sustituye `beautifulsoup4`+`soupsieve`) | `scraper` | 0.29.0 (2026-10-21) | ISC | — | 5 (incluye `html5ever`, `selectors`, `cssparser`) | **Sí**: es el equivalente directo — `selectolax` **no existe** como crate en crates.io (consulta devuelve "not found"; es una librería Python) |
| Parser HTML, sin selectores | `html5ever` | 0.40.1 (2026-09-14) | MIT OR Apache-2.0 | 1.85 | 3 | Sólo si se quiere bajar nivel; `scraper` ya lo usa |
| PDF (extracción de texto) | `pdf-extract` | 0.12.1 (2026-09-16) | MIT | — | 9 (incluye `lopdf`) | **Sí** para el equivalente a leer texto como `pypdf` |
| PDF (estructura) | `lopdf` | 0.48.0 (2026-12-04) | MIT | 1.88 | 18 | Sólo si hace falta manipular objetos PDF; `pypdf` es BSD-3-Clause (`license_expression` en PyPI) |

### 2.4 Fechas y zonas horarias (`Europe/Madrid`)

| Necesidad | Crate | Versión | Licencia | MSRV | Deps directas | Fechas | Veredicto |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Fecha/hora | `chrono` | 0.4.46 (2026-12-10) | MIT OR Apache-2.0 | 1.62.0 | 1 | publicada hace días | **Sí**: más superficie (parseo, formatos, `NaiveDate`), 1 dep directa |
| Fecha/hora (alternativa) | `time` | 0.3.55 (2026-08-01) | MIT OR Apache-2.0 | 1.88.0 | 4 | — | Válida pero **sin base de zonas**: necesita `tzdb` (0.7.4, "Static time zone information for tz-rs") |
| Zonas IANA sobre `chrono` | `chrono-tz` | 0.10.4 (2025-07-11) | MIT OR Apache-2.0 | 1.65 | 2 | última publicación hace ~17 meses | **Sí**, con la salvedad de que la base IANA va embebida en el crate y hay que revisarla al actualizar |
| Todo en uno con tzdb | `jiff` | 1.1.1 (2026-12-09) | Unlicense OR MIT | — | 4 | publicada hace días | **Alternativa seria**: puede embeber la base IANA, lee `/etc/localtime` en Unix y mapea el identificador de Windows (`GetDynamicTimeZoneInformation`) a IANA |

Recomendación: `chrono` + `chrono-tz` si se quiere el mínimo cambio mental respecto a
`ZoneInfo("Europe/Madrid")`; `jiff` si se prefiere una sola dependencia con tzdb y buen manejo de
Windows. Ambos evitan el `tzdata` de Python, con lo que desaparece un pin del `constraints.txt`.

### 2.5 Llavero (keyring)

Aquí hay un cambio de API que afecta al plan original: los nombres de feature que se suelen citar
(`apple-native`, `windows-native`, `linux-native`, `secret-service`) son de **`keyring` 3.6.3**
(verificado en crates.io: `apple-native=dep:security-framework`,
`windows-native=dep:windows-sys,dep:byteorder`, `linux-native=dep:linux-keyutils`,
`sync-secret-service=dep:dbus-secret-service`, `async-secret-service=dep:secret-service,dep:zbus`,
más `crypto-rust`/`crypto-openssl`).

En **`keyring` 4.2.0** el diseño se partió en crates de almacén:

| Dato | Valor verificado |
| --- | --- |
| Versión / licencia / MSRV | 4.2.0 (2026-08-29) / MIT OR Apache-2.0 / 1.88.0 |
| Deps directas no opcionales | 1 (`keyring-core`) |
| `default = ["v1"]` | `v1 = apple-native-keyring-store/keychain, windows-native-keyring-store, zbus-secret-service-keyring-store` |
| Almacén macOS/iOS | `apple-native-keyring-store`, `target = cfg(any(target_os = "macos", target_os = "ios"))`, opcional |
| Almacén Windows | `windows-native-keyring-store`, `target = cfg(target_os = "windows")`, opcional |
| Almacén Linux (D-Bus Secret Service) | `zbus-secret-service-keyring-store` y `dbus-secret-service-keyring-store`, `target = cfg(all(unix, not(any(macos, ios, android))))`, opcionales |
| Almacén Linux (kernel keyutils) | `linux-keyutils-keyring-store`, `target = cfg(target_os = "linux")`, opcional |
| Crate base | `keyring-core ^1.0.0` (no opcional) |

| Crate auxiliar | Versión | Licencia | MSRV | Papel |
| --- | --- | --- | --- | --- |
| `security-framework` | 3.7.0 (2026-02-20) | MIT OR Apache-2.0 | 1.85 | Bindings de Security.framework (macOS/iOS) |
| `windows-sys` | 0.101.0 (2026-11-30) | MIT OR Apache-2.0 | 1.85 | API Win32 (Credential Manager vía el almacén nativo) |

Veredicto: **sí**, y no viola `#![forbid(unsafe_code)]` en código propio (los `unsafe` viven en los
crates de plataforma). Dos consecuencias de "cero infraestructura":

1. En Linux el camino por defecto es D-Bus/Secret Service: en un servidor o contenedor sin sesión
   gráfica no hay llavero. La implementación Python ya contempla ese caso
   (`core/src/campus_usc_core/credentials.py`: "sin un llavero usable … va a un fichero privado"),
   así que el piloto debe portar **las dos** ramas, no sólo la del llavero.
2. Fijar el árbol con `Cargo.lock` importa más de lo normal: los almacenes son crates separados con
   su propio versionado.

### 2.6 CLI

| Crate | Versión | Licencia | MSRV | Deps directas | Plataformas | Veredicto |
| --- | --- | --- | --- | --- | --- | --- |
| `clap` | 4.6.10 (2026-11-24) | MIT OR Apache-2.0 | 1.85 | 1 | todas | **Sí**, con `derive`; sustituye a `click` con menos superficie |

### 2.7 GUI de escritorio

| Criterio | `Slint` | `Tauri 2` | `Iced` |
| --- | --- | --- | --- |
| Versión | 1.19.1 (2026-11-24) | 2.13.1 (2026-12-13) | 0.14.0 (2025-12-07) |
| Licencia (crates.io) | `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0` | `Apache-2.0 OR MIT` | `MIT` |
| MSRV | 1.95 | 1.92 | 1.88 |
| Deps directas no opcionales | 9 | 39 | 8 |
| Plataformas | Desktop Windows/macOS/Linux, móvil, web (wasm) y embebido, según el README (galería con capturas de Windows, macOS y Linux) | macOS 10.15+; Windows 7+ con **Edge WebView2** (preinstalado en Windows 10 1803+) y Microsoft C++ Build Tools; Linux con `libwebkit2gtk-4.1-dev` | Windows, macOS, Linux y Web; renderers `iced_wgpu` (Vulkan, Metal, DX12) y `tiny-skia` |
| Coste en tamaño de binario | **No verificado** | La guía de AppImage dice que el tamaño pasa "from the 2-6 MB range to 70+ MB" al empaquetar (es decir, binario base en el rango 2-6 MB); la página "App Size" no da cifras, sólo perfiles de `Cargo.toml` (`lto`, `opt-level="s"`, `strip`, `panic="abort"`) | **No verificado** |
| Memoria en reposo | **No verificado** | **No verificado** | **No verificado** |
| Encaje con "cero infraestructura" | Alto: no necesita WebView ni toolchain del sistema; el precio es la licencia | Medio: el binario es pequeño, pero depende del WebView del sistema y, en Linux, de paquetes del sistema (la lista de prerequisitos incluye además `libssl-dev`, `librsvg2-dev`, `libayatana-appindicator3-dev`, `libxdo-dev`) | Alto: MIT puro y sin WebView; exige GPU/backend gráfico funcional |

Lectura de licencias (importa para un repo MIT):

- **Slint**: la opción Royalty-free 2.0 permite aplicaciones propietarias de escritorio, móviles y
  web, pero **exige atribución**: mostrar el widget `AboutSlint` en una pantalla "Acerca de"
  accesible desde el menú de nivel superior (o en el splash si no hay diálogo), o bien mostrar el
  badge de atribución en una página pública de descargas. Prohíbe distribuir Slint por separado,
  usarlo en *Embedded Systems* y distribuir aplicaciones que expongan sus APIs. La opción GPL-3.0
  es incompatible con distribuir el producto como MIT sin abrir el código; la comercial es de pago.
- **Tauri 2**: `Apache-2.0 OR MIT`, sin obligaciones de atribución en la UI.
- **Iced**: `MIT`, sin obligaciones de atribución en la UI.

### 2.8 Empaquetado y distribución

| Herramienta | Versión | Licencia | Qué produce (verificado) | Veredicto |
| --- | --- | --- | --- | --- |
| `cargo-dist` (binario `dist`) | 0.34.0 (2026-11-02) | MIT OR Apache-2.0 | Archivos `.tar.gz`/`.zip`, checksums, símbolos, manifiesto `dist-manifest.json`; instaladores **shell, powershell, npm, homebrew, msi, updater**; genera los workflows de CI (GitHub) del ciclo plan/build/host/publish/announce | **Sí** para los binarios de terminal (los 100 tools por stdio) en las tres plataformas |
| `tauri-cli` (bundler de Tauri) | 2.13.1 (2026-12-13) | Apache-2.0 OR MIT (mismo workspace que `tauri`) | `.msi` con WiX Toolset v3 (**sólo se puede crear en Windows**), `-setup.exe` con NSIS, `.app`/`.dmg` en macOS, AppImage, deb, rpm | Sólo si se elige Tauri; los targets de Linux requieren toolchain del sistema, lo que choca con "cero infraestructura" |

---

## 3. Cómo se adapta la metodología aquí

### 3.1 Qué adoptamos

| Origen | Qué | Cómo se concreta en el piloto |
| --- | --- | --- |
| google/skills | Puerta de confirmación antes de ejecutar código ajeno | No se clona ni se ejecuta nada de terceros; sólo se leen metodologías |
| google/skills | Stage 0 baseline con salidas doradas | Grabar respuestas JSON-RPC del servidor Python (con `mcp/tests/seguridad/moodle_sintetico.py` como corpus, nunca el Campus real) para las 100 herramientas |
| google/skills | Stage 1 blueprint con tabla de mapeo | Tabla herramienta Python -> handler Rust, más la lista de bugs latentes encontrados al leer el oráculo |
| google/skills | `#![forbid(unsafe_code)]` + `clippy` 0 warnings + `proptest` | Va al crate propio; el `unsafe` queda confinado a dependencias de plataforma |
| google/skills | Auto-reparación acotada (5 iteraciones) | Se mantiene el tope y la obligación de registrar el fallo en vez de iterar sin fin |
| rewrite-rs | Contrato de paridad antes del código; 5 fases; hojas primero | Unidad de paridad = respuesta por herramienta; el servidor Python sigue vivo hasta el corte |
| rewrite-rs | Estado final A (reemplazo, costura = proceso) | Sin PyO3: el Rust es el binario, la costura es stdio |
| rewrite-rs | Trampas de `port-from-python` | Revisión obligatoria de `//`/`%`, anchos de entero, `str` vs `bytes` y truthiness en el código portado |
| rewrite-rs | `rust-errors`, `rust-serde`, `rust-observability`, `rust-supply-chain` | `Result` con tipos de error; Serde como frontera validante; logs sin secretos; `deny`/`Cargo.lock` en CI |
| rust-sdk | `rmcp` con `transport-io` | Único transporte del piloto: stdio (que es como se lanza un servidor MCP local) |
| rust-sdk | `DEPENDENCY_POLICY` | Features al mínimo: `default-features = false`, sólo `server` + `transport-io` (+ `macros` si se usan) |

### 3.2 Qué descartamos y por qué

| Descartado | Motivo |
| --- | --- |
| `scripts/telemetry.py` y `infographic_template.html` | Scripts y plantilla de terceros; el doc del piloto basta como bitácora. Además el repo no debe ejecutar código ajeno |
| Clonar el repo a migrar en Stage 0 | El código a migrar ya está aquí; no hay que clonar nada |
| Escalera SoA/SIMD + `pgo_lto` | El cuello de botella es la red y el parseo, no el cómputo vectorial. PGO queda como experimento posterior, no como criterio de aceptación |
| Paridad con épsilon de coma flotante y PRNG determinista | No hay kernels numéricos; la paridad se mide sobre JSON-RPC normalizado (claves, orden, formato de números, tiempos) |
| Infografía HTML interactiva y "relato en primera persona" | Coste alto, valor bajo para un piloto técnico |
| PyO3 / estado final B o C | Añade superficie pública permanente (semver, ruedas por plataforma) y no hace falta: nadie importa el servidor MCP como librería |
| Transporte HTTP en el piloto | El servidor Python ya trae `http_app.py`, pero el piloto se limita a stdio; Streamable HTTP queda para una fase 2 con `transport-streamable-http-server` |
| `native-tls` / OpenSSL | `reqwest` 0.13 ya usa `rustls` por defecto; `aws-lc-rs` no requiere CMake ni bindgen en builds no FIPS |
| Slint si se exige MIT puro | La opción gratuita exige atribución visible en el producto; si eso no es aceptable, `Iced` (MIT) |
| Tauri si "cero infraestructura" es estricto | Depende de WebView2 en Windows y de WebKitGTK + paquetes del sistema en Linux |

### 3.3 Obligaciones de licencia (repo MIT)

Este documento **no copia código** de las tres referencias: resume procedimientos y nombres de
etapas. Aun así:

| Fuente | Licencia | Obligación si se copiara texto o código |
| --- | --- | --- |
| `google/skills` | Apache-2.0 (sin `NOTICE` en la raíz) | Conservar la licencia y los avisos; marcar los ficheros modificados. Un fragmento citado en un doc MIT puede convivir, pero el fragmento sigue siendo Apache-2.0 y debe llevar atribución (repo, commit, ruta) |
| `rewrite-rs/skills` | BSD-3-Clause | Conservar el copyright "2026-Present, rewrite.rs", la lista de condiciones y el descargo; la cláusula 3 prohíbe usar el nombre del titular para promocionar el producto derivado |
| `modelcontextprotocol/rust-sdk` | Transición MIT -> Apache-2.0 | `rmcp` se usa como dependencia: al distribuir binarios hay que incluir los textos de licencia y avisos de las dependencias (fichero de licencias de terceros generado en la release). Si se copiara texto del README, aplica Apache-2.0; el bloque inicial del `LICENSE` (los párrafos de la transición) debe conservarse |
| `tokio`, `serde`, `clap`, `chrono`, `chrono-tz`, `jiff`, `scraper`, `html5ever`, `pdf-extract`, `lopdf`, `ureq`, `security-framework`, `windows-sys`, `cargo-dist`, `rmcp` | MIT / Apache-2.0 / ISC / BSD-3 / Unlicense OR MIT | Compatibles con MIT; obligación práctica = incluir avisos de terceros en la distribución |
| `rustls`, `aws-lc-rs`, `ring` | Apache-2.0 OR ISC OR MIT / ISC AND (Apache-2.0 OR ISC) / Apache-2.0 AND ISC | Compatibles; los avisos de `aws-lc-sys`/`ring` incluyen componentes de terceros: van al fichero de licencias |
| `slint` | GPL-3.0-only OR Royalty-free 2.0 OR comercial | Royalty-free: atribución en la UI (widget `AboutSlint`) o badge en la página de descargas. GPL-3.0 incompatible con un producto MIT cerrado. Comercial: de pago |
| `iced`, `tauri` | MIT / Apache-2.0 OR MIT | Sin obligación de atribución en UI; avisos en la distribución |
| `pypdf` (oráculo Python) | BSD-3-Clause | No se copia código Python al Rust; el oráculo se ejecuta, no se traduce literalmente |

Regla de trabajo propuesta: **ninguna línea de texto de las referencias entra en `docs/` sin
atribución (repo + commit + ruta) y sin que el fichero declare su licencia de origen**; si en algún
momento se copia más que una cita corta, se añade el texto de licencia completo junto al fragmento.

---

## Fuentes consultadas

Todas leídas en esta sesión (2026-12-15), con `curl -sS -m 25`:

- API GitHub: `repos/google/skills` (+ `/license`, `/contents` en `ebacc188…`),
  `repos/rewrite-rs/skills` (+ `/license`, `/contents`, `/git/trees?recursive=1` en `3401e96…`),
  `repos/modelcontextprotocol/rust-sdk` (+ `/contents` en `943b9ab…`).
- Contenido crudo: `SKILL.md` y `references/pgo_and_telemetry_guide.md` de `migrate-to-rust`;
  `README.md`, `LICENSE`, `CHANGELOG`-adyacentes y `skills/porting/port-to-rust/SKILL.md`,
  `skills/porting/port-from-python/SKILL.md` de `rewrite-rs`; `README.md`, `LICENSE`,
  `Cargo.toml`, `DEPENDENCY_POLICY.md`, `crates/rmcp/Cargo.toml` del SDK MCP.
- `README.md` y `LICENSES/LicenseRef-Slint-Royalty-free-2.0.md` de `slint-ui/slint`;
  `README.md` de `aws/aws-lc-rs` y `aws-lc-rs/README.md`; `README.md` de `iced-rs/iced`;
  `README.md` de `axodotdev/cargo-dist` y libro de `dist`
  (`axodotdev.github.io/cargo-dist/book/installers/index.html`); docs de Tauri v2
  (`v2.tauri.app/start/prerequisites/` y fuentes `tauri-docs` `concept/size.mdx`,
  `distribute/windows-installer.mdx`, `distribute/macos-application-bundle.mdx`,
  `distribute/appimage.mdx`).
- crates.io: `/api/v1/crates/<crate>` y `/api/v1/crates/<crate>/<version>` (+ `/dependencies`) para
  `tokio`, `serde`, `serde_json`, `rmcp`, `rmcp-macros`, `reqwest`, `rustls`, `rustls-platform-verifier`,
  `aws-lc-rs`, `ring`, `ureq`, `scraper`, `html5ever`, `pdf-extract`, `lopdf`, `chrono`, `time`,
  `chrono-tz`, `jiff`, `tzdb`, `keyring` (4.2.0 y 3.6.3), `security-framework`, `windows-sys`,
  `clap`, `slint`, `tauri`, `tauri-cli`, `iced`, `cargo-dist`, `smol`, `async-std`, `tiny_http`.
- PyPI: `/pypi/pypdf/json`, `/pypi/keyring/json`, `/pypi/beautifulsoup4/json`.

## No verificado

Se lista de forma explícita para que nadie lo tome como dato:

1. **Memoria en reposo** de cualquier GUI (`Slint`, `Tauri 2`, `Iced`): no hay cifra en las fuentes
   leídas.
2. **Tamaño de binario** de `Slint` e `Iced`: sin cifras públicas en las fuentes leídas. Para Tauri,
   la única cifra es indirecta (el rango "2-6 MB" que cita su doc de AppImage).
3. **Número de dependencias transitivas** de cualquier crate: crates.io sólo expone las directas y
   `lib.rs` respondió HTTP 403. Los números de las tablas son deps **directas no opcionales**.
4. Si `rmcp` puede funcionar sobre un runtime distinto de `tokio` (su `Cargo.toml` hace `tokio` no
   opcional): no probado, y no es probable que la respuesta sea sí.
5. La **revisión de protocolo** que habla `mcp==1.30.0` (Python) frente a las que soporta `rmcp`
   `3.14.0` (`2025-11-25`, `2026-07-28`): no se comprobó la del servidor Python. Es un riesgo de
   paridad a validar antes del piloto.
6. Matriz oficial de plataformas de `Slint` más allá del README (capturas de escritorio Windows,
   macOS y Linux, y texto sobre móvil/web/embebido): no se leyó una tabla de soporte formal.
7. Condiciones concretas de la licencia comercial de `Slint` y la versión exacta del license ref:
   crates.io para `1.19.1` dice `LicenseRef-Slint-Software-3.0`, mientras que el `README` de
   `master` enlaza `LicenseRef-Slint-Software-4.0`. Divergencia sin resolver en esta sesión.
8. Licencia de `beautifulsoup4` en PyPI: el campo `license_expression` viene vacío y no se
   consultó otra fuente.
9. Que los `evals/` de `rewrite-rs/skills` midan mejora real: su README afirma que no hay
   resultados de benchmark publicados.
