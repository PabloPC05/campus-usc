# Delta de la rama de correo (`rust/final-mail`) para el integrador

Esta rama cierra la fase de correo por el lado del transporte: lo que el motor ya sabía pedir ahora
tiene por dónde salir, con TLS verificado, y sigue sin tocar un buzón real. El detalle técnico está en
`docs/CORREO-TRANSPORTE.md` y `docs/CORREO-ENVIO.md`; aquí está lo que cambia **fuera** del crate, que
es poco y está contado línea a línea.

## 1. Delta en el workspace: dos ficheros y cuatro líneas de lock

`rust/Cargo.toml`, una dependencia de workspace nueva (fijada, y ya en el grafo por `reqwest`):

```diff
+# campus-mail: el transporte TLS del correo y el servidor de pruebas. `rustls` no se elige: es lo
+# que ya lleva `reqwest` en este workspace (`ring` incluido), así que fijarlo aquí no añade ni un
+# paquete al grafo. La pila TLS del sistema sigue prohibida (la CI la busca por nombre).
+rustls = { version = "=0.23.49", default-features = false, features = ["ring", "std"] }
```

`rust/Cargo.lock`: **cero paquetes nuevos**. La única entrada que cambia es la del propio miembro:

```diff
 [[package]]
 name = "campus-mail"
 version = "0.1.0"
 dependencies = [
   "campus-core",
+  "campus-writes",
+  "reqwest",
+  "rustls",
   "serde_json",
   "thiserror 2.0.21",
+  "tokio",
 ]
```

Que no entre ningún paquete nuevo es lo que hace que el binario siga siendo el mismo: `reqwest` con
`rustls` ya estaba por `campus-auth`, y `rustls` es su dependencia. La CI (`rust.yml`, `rust-dist.yml`)
comprueba además que no aparezca la pila TLS del sistema (`openssl`, `native-tls`, `hyper-tls`,
`schannel`, `security-framework`); esta rama no la añade.

`rust/crates/campus-mail/Cargo.toml`: `reqwest.workspace`, `tokio.workspace`,
`campus-writes = { path = "../campus-writes" }` y, como dependencia de pruebas, `rustls.workspace`.

**Por qué `campus-writes`**: el modelo de aprobación humana (`Aprobador`, `Decision`,
`SolicitudAprobacion`) y la regla de huella (`digesto_de`) son los mismos que usan las escrituras del
Campus. Duplicarlos aquí sería tener dos formas de decir «la persona dijo que sí» y dos digestos para
el mismo suceso. No hay ciclo: `campus-writes` depende de `campus-core` y `campus-auth`, no de
`campus-mail`.

## 2. Ficheros nuevos (todos de esta rama)

```
rust/crates/campus-mail/src/transporte/mod.rs
rust/crates/campus-mail/src/transporte/politica.rs
rust/crates/campus-mail/src/transporte/tls.rs
rust/crates/campus-mail/src/envio.rs
rust/crates/campus-mail/tests/graph_tls.rs
rust/crates/campus-mail/tests/envio_tls.rs
rust/crates/campus-mail/tests/comun/tls.rs
rust/fixtures/correo/tls/{ca,servidor,caducado,ajeno,intruso}.{der,clave.der}
rust/tools/correo-tls/generar-fixtures-tls.sh
rust/docs/CORREO-TRANSPORTE.md
rust/docs/CORREO-ENVIO.md
rust/docs/DELTA-MAIL.md            (este fichero)
```

## 3. Ficheros existentes que cambian, y por qué

| Fichero | Cambio | Por qué no se puede evitar |
| --- | --- | --- |
| `campus-mail/src/http.rs` | cuatro variantes nuevas en `HttpError` (`Politica`, `Redireccion`, `Limite`, `Peticion`) y dos párrafos de documentación | Un rechazo de la política y una redirección son cosas distintas de un fallo de red; el adaptador tiene que poder distinguirlas |
| `campus-mail/src/graph.rs` | dos `match` de `HttpError` con las variantes nuevas | Sin eso no compila; y la traducción al contrato es una decisión: destino no permitido y redirección son `sin_permiso` |
| `campus-mail/src/capacidad.rs` | `estado()` gana `transporte` y `envio`, y corrige la clave `red` | Decía «el árbol de dependencias no tiene cliente HTTP», que ya no es cierto. Un estado que miente es peor que no tenerlo |
| `campus-mail/src/lib.rs` | dos módulos y dos `pub use` | — |
| `campus-mail/tests/comun/mod.rs` | `pub mod tls;` | El servidor TLS de las pruebas vive ahí |
| `docs/CORREO-MOTOR.md` | la tabla de módulos y la sección «Cero red en reposo» | Afirmaban que no hay cliente HTTP en la biblioteca |
| `docs/CRATE-BOUNDARIES.md` | la fila de `campus-mail` y su viñeta | La frontera declarada decía «sin cliente HTTP ni de sockets» |
| `docs/PILOT.md` | una viñeta | Decía «ni `reqwest`, ni cliente HTTP de ninguna clase» del piloto entero |
| `docs/SECURITY.md` | el párrafo del correo | Decía que el correo no tiene transporte |

No se toca: `PARITY-LEDGER.md` (sus 100 filas las comprueba la CI), `fixtures/golden/`,
`campus-protocol`, `campus-cli`, `campus-ui*`, el paquete Python, el empaquetado ni el servidor MCP.
**Ninguna herramienta nueva** se publica con esta rama: el registro de capacidades sigue con
`correo_motor_estado` y nada más, y ahora dice la verdad sobre el transporte.

## 4. Lo que el integrador NO debe esperar todavía

- **Un buzón real.** Sigue cerrado: el consentimiento del tenant no está demostrado y no se ha pedido
  (ni se debe pedir desde el repositorio). `docs/CORREO-TRANSPORTE.md` §7 lo cuenta con las fuentes.
- **Herramientas de lectura o envío.** No se anuncian. Cuando se anuncien, el transporte ya está; lo
  que falta no es código, es permiso.
- **Una interfaz de aprobación.** `campus-ui-state` no pide envíos todavía. El aprobador es del
  integrador y este crate no cambia cuando exista.
- **Paridad con el oráculo en correo.** No se reclama: la única comparación es la del contrato, que
  ya existía.

## 5. Cómo comprobarlo

```bash
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
# y la guarda de dependencias de la CI, a mano:
cargo tree --workspace -e normal --prefix none | sort -u | grep -E '^(openssl|openssl-sys|native-tls|hyper-tls|schannel|security-framework) ' && echo "FALLO" || echo "sin pila TLS del sistema"
```

Las pruebas nuevas son 16 de TLS (`tests/graph_tls.rs`), 8 de envío (`tests/envio_tls.rs`) y 20
unitarias: 6 en `transporte/politica.rs`, 4 en `transporte/tls.rs` y 10 en `envio.rs`. Todas hablan con
`127.0.0.1`: ninguna sale de la máquina.
