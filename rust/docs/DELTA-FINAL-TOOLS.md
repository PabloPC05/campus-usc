# Delta para el integrador: la línea final de herramientas

Rama `rust/final-tools`, PR draft contra `integration/rust-base` (`#54`, base `876c615`).
No es una entrega nueva desde cero: **junta dos que ya existían** y añade la pieza de
descarga que faltaba para que la última lectura P1 se pueda registrar.

## Qué se reutiliza, y de dónde

| Entrega | Commit | Qué aporta aquí |
| --- | --- | --- |
| `#59` (`rust/academic-completion`) | `29a64b0` | las 34 lecturas P1, `alcance`, `cambios`, `historial`, los recursos y prompts MCP |
| `#55` (`rust/writes-completion`) | `79ed65f` | las 16 de escritura, el lote 2 y la allowlist 2025/2026 |
| `#50` (`rust/cli-public`) | `981d5fb` | `campus-public`, que ya está en la base |

Las dos primeras se aplicaron como parche en tres vías contra su propia base
(`3120432` para `#59`, `3951be6` para `#55`), no fusionando árboles: las dos líneas
salen de antes de la consolidación y un merge arrastraría borrados de ficheros que la
base ya tenía.

## Conflictos resueltos a mano, y por qué así

1. **`campus-auth/src/lib.rs`**: las dos listas de módulos se **suman**. La base tenía
   `almacen`, `archivo`, `azar`, `cerrojo`, `contrato`, `generacion`; `#59` trae
   `busqueda`, `calendario`, `capacidades`, `contenidos`, `ficheros`, `historial`.
2. **`campus-protocol/src/despacho.rs`**: se conserva `Registro::por_entorno()` de la
   base (el registro que mira los interruptores del entorno) y se le añade
   `alcance: None`, que es el campo nuevo de `#59`. En el binario, `None` es el modo
   sintético; un servidor de validación pasa `Some(&alcance)`.
3. **`campus-cli/src/ordenes.rs`**: `doctor` gana `--alcance <fichero>` de `#59` pero
   mantiene `acceso::transporte()` de la base (los tres modos de acceso de `#58`), en
   vez del `Sintetico::nuevo()` de la línea de `#59`, que se habría comido el modo real.
4. **`campus-core/src/madrid.rs`**: se queda **la base**. `#59` traía su propia versión
   del arreglo del último domingo; la base lo corrigió en `b56e845` y sus pruebas
   pasan. Reescribirlo habría sido cambiar una regla ya probada por otra equivalente.
5. **`rust/README.md` y `docs/CRATE-BOUNDARIES.md`**: se queda la tabla de la base (que
   conoce los diez crates) con la fila de `campus-writes` de `#55` (dieciséis
   herramientas y allowlist).
6. **`docs/SECURITY.md`**: se suman las dos secciones. La de dependencias que se queda
   es la de `#59`, porque la base ya lleva `reqwest` con `rustls` desde `#47` y la
   antigua decía lo contrario.

## Lo que se añade de verdad (no viene de ninguna de las dos)

- `crates/campus-auth/src/http/cliente.rs`: `descargar(url, max_bytes)` con lectura por
  trozos, techo por llamada y redirecciones validadas salto a salto
  (`MAX_REDIRECCIONES = 3`).
- `crates/campus-auth/src/http/sincrono.rs`: el trabajo `Descargar` para la cara
  síncrona del transporte.
- `crates/campus-auth/src/lib.rs`: `TransporteCampus::descargar` con implementación por
  defecto que devuelve `DescargaNoDisponible`, y las variantes
  `FicheroDemasiadoGrande` y `DescargaNoDisponible` de `TransporteError`.
- `crates/campus-auth/src/ficheros.rs`: `validar_limites`, para rechazar topes
  imposibles **antes** de pedir el fichero.
- `crates/campus-protocol/src/p1.rs`: la herramienta `read_course_resource`, con
  `HERRAMIENTAS_IMPLEMENTADAS` de 37 a 38.
- `crates/campus-protocol/tests/inventario.rs` y `fixtures/inventario/inventario_100.json`:
  el inventario calculado de las 100.
- `docs/INVENTARIO-100.md`: el documento, generado desde el inventario.

## Lo que el integrador tiene que decidir

1. **Quién anuncia.** El binario sigue anunciando cuatro herramientas
   (`HERRAMIENTAS_ANUNCIADAS`). Las 38 implementadas se sirven por el registro, pero un
   cliente MCP solo ve las anunciadas. Anunciar las 38 es cambiar esa constante cuando
   el transporte del binario sea el HTTP real; con el sintético sería prometer lo que no
   contesta.
2. **El propietario del módulo de idempotencia.** `#55` trae `campus-writes::idempotencia`
   en memoria del proceso (`idempotencia.rs`, 305 líneas). La idempotencia que sobrevive
   a un reinicio y a dos procesos es un módulo con dueño único y no está hecha: el
   integrador decide si vive en `campus-writes` o en `campus-core` antes de que dos
   líneas lo escriban a la vez.
3. **El alcance en el binario.** `Contexto.alcance` es `None` en todo el árbol salvo en
   las pruebas de `campus-protocol/tests/alcance.rs`. El fichero de allowlist y su
   bloqueo de 2026/2027 están implementados y probados; conectarlos al arranque del
   binario es una línea, y es del integrador porque cambia el modo de producción.

## Cómo comprobarlo sin la USC

```text
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked --offline
cargo test --workspace --locked --offline
```

670 pruebas, ninguna con red salvo el bucle local de `127.0.0.1` en las pruebas de
transporte y correo. Nada de esto habla con el Campus, ni pide credenciales, ni abre un
navegador.
