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

---

# Delta para el integrador: la lectura vertical (acceso local + una asignatura)

Esta línea no añade crates ni dependencias: usa lo que la base ya tenía (`campus-auth` con
`reqwest`/`keyring`, `campus-core::alcance`) y une tres piezas que estaban sueltas. **No toca
`rust/Cargo.toml` ni `rust/Cargo.lock`.**

## 1. Ficheros nuevos

```
rust/crates/campus-auth/src/acceso.rs                 (el puente: token pegado + FuenteDeSesion)
rust/crates/campus-auth/src/vertical.rs               (la lectura: alcance, generación, contenido)
rust/crates/campus-auth/tests/acceso_local.rs         (7 pruebas)
rust/crates/campus-auth/tests/vertical.rs             (15 pruebas, incluido el bucle local)
rust/crates/campus-cli/tests/motor_lectura.rs         (11 pruebas del binario real con --pruebas)
rust/docs/ACCESO-SOPORTADO.md                         (el mecanismo, con fuentes)
rust/docs/DELTA-INTEGRADOR.md                         (esta sección)
```

## 2. Ficheros compartidos que cambian

| Fichero | Qué cambia | Riesgo de conflicto |
| --- | --- | --- |
| `crates/campus-auth/src/sesion.rs` | `Metodo::TokenPegado` (`pasted_rest_token`); `SesionObtenida` con `cuenta: Option<Cuenta>`, `sin_cuenta(...)` y `cuenta() -> Option<&Cuenta>`; `renovar` dice `not_renewable` cuando la sesión es un token | **alto**: es el fichero de la sesión, compartido con #47 y #40. El cambio es aditivo salvo el tipo de `cuenta`, que obliga a revisar las llamadas |
| `crates/campus-auth/src/flujo.rs` | la comprobación de cuenta espera `Some(esperada)`: una sesión sin cuenta no pasa esa puerta | bajo |
| `crates/campus-auth/src/contrato.rs` | `methods` incluye `pasted_rest_token` cuando la sesión guardada entró por ahí | bajo |
| `crates/campus-auth/src/motor.rs` | dos órdenes nuevas y el bloque `lectura`; `Atender` gana `atender_con` **con implementación por defecto** | medio: la ventana de #51 ignora campos que no conoce |
| `crates/campus-auth/src/http/politica.rs` | `DESTINO_CAMPUS` como constante pública | bajo |
| `crates/campus-core/src/alcance.rs` | `FueraDeAlcance::MaximoNoSoportado` y `Alcance::comprobar_tope`: el tope del fichero no puede pasar del que admite el programa | bajo, es aditivo |
| `crates/campus-auth/src/lib.rs` | módulos `acceso` y `vertical` | bajo |
| `crates/campus-cli/src/bin/campus-motor.rs` | `--guardar-token`, `--alcance`, `--doctor` con `sesion_entorno`, códigos 1/66/78 | medio |
| `crates/campus-auth/tests/flujo.rs`, `tests/soporte_idp/mod.rs` | tres aserciones adaptadas a `cuenta()` opcional | bajo |

## 3. El contrato con la ventana, campo por campo

`state` gana un bloque más (una ventana vieja lo ignora, como cualquier campo que no conozca):

```json
"lectura": {
  "declarados": 1,
  "curso_maximo": "2025/2026",
  "sesion": true,
  "listo": true,
  "pendiente": null
}
```

Las cinco claves están **siempre**, también cuando el motor arrancó sin `--alcance` (`declarados: 0`,
`curso_maximo: null`, `listo: false` y el motivo en `pendiente`): una ventana no tiene que saber cómo
se arrancó el motor para leer el bloque. `sesion` cuenta solo la credencial guardada en el equipo:
una sesión en `USC_MOODLE_SESSION` no la usa el transporte, así que no pone `listo` en `true`.

- `declarados`: cuántas asignaturas hay en la autorización de alcance. `0` cuando el motor arrancó
  sin `--alcance`, y entonces `pendiente` dice por qué no se lee.
- `curso_maximo`: el tope que declara la autorización, o `null`.
- `sesion` y `listo`: si hay credencial y si con lo que hay se puede leer ahora.
- `pendiente`: una frase, nunca un secreto, cuando `listo` es `false`.

Y dos órdenes nuevas, con el `course_id` como único argumento:

```json
{"command": "read_preflight", "course_id": 91001}
{"type":"read","phase":"preflight","preflight":{"course_id":91001,"curso_academico":"2025/2026","etiqueta":"…","sesion":true,"listo":true,"pendiente":null}}

{"command": "read_course", "course_id": 91001}
{"type":"read","phase":"read","lectura":{"course_id":91001,"curso_academico":"2025/2026","user_id":4242,"metodo":"pasted_rest_token","curso":{…},"contenidos":{…},"writes":{"enabled":false}}}
```

Un fallo es el `{code, message, action}` de siempre con `"type":"error"` delante. Los códigos son
estables: `sin_alcance`, `curso_invalido`, `fuera_de_alcance`, `sin_sesion`, `sesion_revocada`,
`sesion_caducada`, `generacion_cambiada`, `credencial_rechazada`, `almacen`, `protocolo`, y los del
transporte (`red`, `http`, `funcion_no_disponible`, `destino_no_permitido`, …).

El preflight **no hace red**: es alcance y estado de la sesión, nada más. La lectura va entera dentro
de `Gestor::con_sesion`, así que la generación se captura antes y se compara después.

`LecturaVertical::nueva` devuelve `Result`: comprueba al construirse que el tope de curso académico
que declara la autorización no pasa del que soporta el programa (`Alcance::comprobar_tope`), porque
el tope lo escribe el propio fichero y por sí solo no acota nada. Si el fichero se lo sube, el binario
sale con 78 y no monta la lectura.

## 4. El modo del token, para quien empaquete la ventana

`campus-motor --guardar-token` lee **una línea de `stdin`** (nunca de `argv`), la valida, la guarda
en el almacén de siempre y termina. Contesta `{"type":"acceso","guardado":true,"metodo":
"pasted_rest_token","credential":"keyring","nota":…}` sin imprimir el valor, o
`{"type":"error","code":"token_invalido"|"needs_person",…}` con código de salida 1. Una ventana que
quiera ofrecerlo tiene que abrir ese proceso y escribirle el token por el tubo: no hay ninguna otra
entrada, y no la habrá, porque un argumento se lee desde `ps` y desde el historial.

Códigos de salida del binario: `0` bien, `1` el token no sirvió, `2` uso equivocado, `66` la
autorización de alcance no se pudo leer (`EX_NOINPUT`, el mismo criterio que
`campus-mcp-rs doctor --alcance`), `78` la autorización no vale (`EX_CONFIG`).

## 5. Conflictos previsibles al juntar

- **`sesion.rs`**: si otra línea toca `SesionObtenida` o `Metodo`, el choque es aquí. La forma nueva
  es `cuenta: Option<Cuenta>`; `nueva(...)` sigue aceptando una `Cuenta`, así que el código que ya
  existía solo cambia donde llamaba a `cuenta()` esperando una referencia.
- **`motor.rs`**: `orden_de` (privada) devuelve ahora el documento además de la orden, y `Atender`
  tiene un método nuevo con implementación por defecto. Un motor de otra línea sigue compilando.
- **`flujo.rs`**: la puerta de cuenta exige `Some(esperada)`. Si otra línea añade flujos sin cuenta,
  esto es lo que hay que leer antes de dar por buena una renovación.
- **`campus-motor.rs`**: los códigos de salida nuevos (66 y 78) son los mismos que ya usa
  `doctor --alcance` en el piloto; si el integrador unifica los dos binarios, esa tabla es la común.

## 6. Lo que esta línea NO trae

| Pieza | Estado | Por qué |
| --- | --- | --- |
| Flujo de ventana (`AbrirOficial`, `RecogerSesion`, `ValidarSesion`) | sigue bloqueado | es el camino B de `AUTH-SESION.md`: código nativo por plataforma y su auditoría |
| OAuth/OIDC propio | no existe | pedir un cliente que la USC no autorizó sería inventárselo |
| Escrituras | no | `writes.enabled` sigue en `false`: son de otra línea |
| Cookie de sesión pegada | no | esta rama solo acepta token; el `sesskey` y el AJAX son otra costura |
| Persistir una cookie rotada | no | `Gestor` no expone «sustituir el secreto de una sesión viva» |

## 7. Pruebas y CI

Ningún trabajo nuevo en los workflows. Lo que corre es lo de siempre:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Ninguna prueba de esta línea toca el llavero del sistema: `sin_llavero_real.rs` lo comprueba y las
nuevas usan `LlaveroMemoria` o el modo `--pruebas` del binario, que además no construye transporte
real. El único servidor que se abre es `127.0.0.1`.
