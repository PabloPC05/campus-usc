# Delta para el integrador: la línea de fuentes públicas

Esta línea añade **un crate** (`rust/crates/campus-public`) y **ningún cambio** en los cinco del
piloto, en el paquete Python ni en el servidor MCP compartido. Lo que hay que juntar es poco y
está todo aquí.

## 1. Delta en el workspace

`rust/Cargo.toml`, una línea dentro de `members`:

```diff
 members = [
   "crates/campus-core",
   "crates/campus-auth",
   "crates/campus-protocol",
   "crates/campus-ui",
   "crates/campus-cli",
+  "crates/campus-public",
 ]
```

`rust/Cargo.lock`, una sola entrada nueva y **cero dependencias externas nuevas**: el crate usa
`campus-core`, `serde_json`, `rust_decimal`, `unicode-normalization` y `caseless`, que ya estaban
fijados.

```toml
[[package]]
name = "campus-public"
version = "0.1.0"
dependencies = ["campus-core", "caseless", "rust_decimal", "serde_json", "unicode-normalization"]
```

## 2. Ficheros nuevos (todos de esta línea)

```
rust/crates/campus-public/Cargo.toml
rust/crates/campus-public/src/{lib,texto,html,url,sha1,ics,cache,web,http,subcomandos,main}.rs
rust/crates/campus-public/src/{catalogo,planes,horarios,examenes}.rs
rust/crates/campus-public/tests/{paridad_publica,loopback,cli}.rs
rust/fixtures/golden/public_cases.json
rust/fixtures/public/*.html                      (fixtures sintéticos)
rust/tools/python-oracle/make_public_goldens.py
rust/docs/FUENTES-PUBLICAS.md
rust/docs/DELTA-INTEGRADOR.md                    (este fichero)
```

Nada de esto pisa un fichero existente salvo la línea de `members` del punto 1. Los documentos
compartidos (`PARITY-LEDGER.md`, `MIGRATION-PRIORITIES.md`, `CRATE-BOUNDARIES.md`, `README.md`)
**no** se editan aquí a propósito: si el integrador quiere que el ledger cuente estas
herramientas, el cambio es del generador (`make_parity_ledger.py`), no de este crate.

## 3. Registrar la CLI en `campus-cli` (opcional, dos líneas)

El binario `campus-fuentes` funciona solo. Para colgarlo del binario del piloto, en
`crates/campus-cli/src/ordenes.rs`:

```diff
         Some("doctor") => doctor(),
+        Some("fuentes") | Some("ics") | Some("simular") | Some("buscar") | Some("completar") => {
+            campus_public::subcomandos::ejecutar(argumentos)
+        }
         Some(otra) => { … }
```

y la dependencia en `crates/campus-cli/Cargo.toml`:

```toml
campus-public = { path = "../campus-public" }
```

`subcomandos::ejecutar` imprime y devuelve `ExitCode`, igual que `ordenes::ejecutar`, y no toca
el servidor MCP: stdout sigue limpio cuando se arranca como servidor porque esta rama solo se
alcanza si el primer argumento es uno de los cinco.

Si el integrador prefiere no tocar `campus-cli`, el binario se empaqueta aparte. El `rust.yml`
actual solo copia `campus-mcp-rs` a `dist/`; añadir `campus-fuentes` es una línea más en el paso
«Empaquetar el binario» y no cambia nada del resto.

## 4. Lo que el integrador NO debe esperar todavía

| Pieza | Estado | Por qué |
| --- | --- | --- |
| Cliente HTTPS a la USC | pendiente | TLS, verificación de host y pausa entre peticiones: línea propia |
| Lectura de PDF de convocatorias | pendiente | el oráculo usa `pypdf`; aquí no hay extractor |
| `locate_usc_subject_codes` | pendiente | recorre todas las titulaciones: necesita el cliente HTTP |
| Resolución de exámenes por ficha | pendiente | `_fill_from_subject_sheets` descarga cada ficha |
| Persistencia de búsquedas | pendiente | `StudentSubjectSearch` guarda en disco |
| Historial por identidad | fuera de esta línea | depende de la sesión del alumno (coordinar con auth) y de instantáneas en disco (`campus-history`) |
| Anuncio de herramientas en el servidor MCP | **no se toca** | el servidor del piloto anuncia cuatro herramientas; esta línea no añade ninguna al cable |

## 5. Pruebas y CI

El crate entra en lo que ya corre el workflow:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
```

Y pasa el guardián de dependencias de red del propio workflow: el árbol normal de
`campus-public` no incluye `reqwest`, `hyper`, `openssl`, `native-tls` ni `rustls`.

Lo único que no está cubierto por el workflow tal cual es el empaquetado del binario nuevo
(punto 3) y la comprobación del inventario en CI, que se puede añadir como paso:

```bash
cargo run --release -p campus-public --bin campus-fuentes -- fuentes
```

## 6. Conflictos previsibles

- **`rust/Cargo.toml` y `rust/Cargo.lock`**: cualquier otra línea que añada un miembro toca la
  misma lista. El conflicto es de una línea; el orden de `members` da igual.
- **`rust/docs/`**: esta línea solo añade dos ficheros con nombre propio.
- **`rust/fixtures/golden/`**: `public_cases.json` es nuevo; los demás dorados son del piloto.
- **Los cuatro parsers** (`catalogo`, `planes`, `horarios`, `examenes`) vinieron de tres ramas de
  esta misma línea y ya están en el crate; el punto de unión fue `src/lib.rs`, que los declara
  desde el primer commit. `horarios` y `planes` reutilizan los ayudantes de texto y de ruta de
  `catalogo`, que es el único orden de dependencia entre ellos.
