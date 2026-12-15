# Contrato de integración: cómo encaja el correo en el piloto

Este documento es para quien integre `crates/campus-mail` en el workspace, en el servidor o en la
rama de otro. Dice qué cambia fuera del crate —que es poco y está contado línea a línea—, qué
interruptor enciende la capacidad, dónde están las dos costuras por las que algún día entrará un
transporte real autorizado, y qué decisiones siguen sin tomarse.

## Lo que cambia fuera de `crates/campus-mail`

| Fichero | Cambio | Por qué no se puede evitar |
| --- | --- | --- |
| `rust/Cargo.toml` | una línea: `"crates/campus-mail"` en `members` | Un crate nuevo tiene que ser miembro del workspace |
| `rust/crates/campus-protocol/Cargo.toml` | una línea: `campus-mail = { path = "../campus-mail" }` | El protocolo es quien decide qué se anuncia |
| `rust/crates/campus-protocol/src/herramientas.rs` | `herramientas()` pasa a llamar a `herramientas_con(activa())`; se añade `herramientas_con(bool)` | Es la forma de que el opt-in sea una rama y no un `if` con efectos colaterales |
| `rust/crates/campus-protocol/src/despacho.rs` | 13 líneas al principio de `invocar`: si la herramienta es del módulo de correo, se despacha ahí | El despacho tenía un `match` cerrado; el correo no es una de las cuatro |
| `rust/crates/campus-protocol/src/lib.rs` | añade `herramientas_con` y `herramientas_por_entorno` a los `pub use` | Para poder probar las dos ramas sin variable de entorno |
| `rust/crates/campus-cli/src/{ordenes,servidor}.rs` | una línea en cada uno: el catálogo sale de `herramientas_por_entorno()` | El entorno se lee en el binario, no en la biblioteca: así una prueba no depende de la máquina |
| `rust/crates/campus-cli/tests/stdio.rs` | `env_remove("CAMPUS_USC_RS_CORREO")` al arrancar el binario | Una prueba que afirma el catálogo por defecto tiene que fijar el entorno por defecto |
| `rust/README.md`, `rust/docs/{CRATE-BOUNDARIES,SECURITY}.md` | texto: el sexto crate, el inventario y la fila del correo | Los tres documentos afirma­ban «cinco crates» y «no hay cliente de correo» |
| `rust/fixtures/correo/` | tres ficheros nuevos (fixtures de `#39`, dorado del contrato, procedencia) | Son datos de prueba, no código |
| `rust/tools/correo-paridad/make_golden.py` | un script nuevo | Regenera el dorado desde el oráculo sin copiarlo a mano |

**`Cargo.lock` gana la entrada del miembro nuevo y nada más**: un `[[package]] campus-mail` con sus
tres dependencias internas y una línea en `campus-protocol`. **Ninguna dependencia externa nueva**, y
`cargo test --locked` lo confirma. El diff completo son 10 líneas y está en el PR.

No se toca: `rust/docs/PARITY-LEDGER.md` (tiene que seguir con 100 filas y lo comprueba la CI),
`rust/fixtures/golden/` (los dorados del oráculo), el paquete Python, el empaquetado de escritorio ni
nada de las otras ramas. Del workflow de Rust solo cambia el número del comentario, porque los
documentos de este repositorio no pueden decir un recuento que ya no es el real.

## El interruptor

| Dato | Valor |
| --- | --- |
| Variable | `CAMPUS_USC_RS_CORREO` |
| Valores que encienden | `1`, `si`, `sí`, `true`, `yes` (sin distinguir mayúsculas) |
| Estado por defecto | **apagado**; el servidor publica las mismas cuatro herramientas de siempre |
| Herramienta que añade | `correo_motor_estado`, y ninguna más |
| Anotaciones | `readOnlyHint: true`, `openWorldHint: false` (no abre ninguna conexión) |

La variable se lee **una vez** por proceso (el `LazyLock` del catálogo). Es deliberado: un catálogo
que cambia a mitad de sesión no es un catálogo.

`correo_motor_estado` **no es** el `correo_usc_estado` de `#39`. Aquel habla de una sesión, un
llavero y una cuenta conectada que este piloto no tiene; este dice `lectura_disponible: false` y por
qué. No se reclama paridad con el oráculo, y una prueba comprueba que la herramienta no está en su
manifiesto de 100.

## Las dos costuras

Todo transporte real entra por aquí, y por aquí solo. Ninguna de las dos existe todavía porque no hay
permiso: lo que hay son implementaciones sintéticas y de bucle local.

### `http::ConexionHttp` — para Graph

```rust
pub trait ConexionHttp: Send + Sync {
    fn enviar(&self, pedido: &PedidoHttp) -> Result<RespuestaHttp, HttpError>;
}
```

Lo que tiene que hacer una implementación real: mandar el pedido con sus cabeceras (incluida la
`Authorization` que ya viene puesta), respetar tiempos de espera, devolver el estado y las cabeceras
sin interpretarlas, y **no registrar la cabecera `Authorization`**. `RespuestaHttp::retry_after` ya
lee `Retry-After` como entero; una fecha HTTP devuelve `None` a propósito.

El adaptador de Graph ya traduce estados, pagina con `@odata.nextLink` y codifica `$filter`/`$search`;
añadir `reqwest` es escribir 40 líneas en un crate nuevo, no tocar `campus-mail`. Cuando eso pase, la
CI dejará de poder exigir «cero red» en el árbol de dependencias: esa es una decisión de la fase, no
de este crate.

### `imap::CanalImap` — para IMAP

```rust
pub trait CanalImap: Send + Sync {
    fn mandar(&self, orden: &str) -> Result<String, ImapError>;
}
```

Lo que tiene que hacer una implementación real: mantener la sesión, poner la etiqueta de la orden,
leer la respuesta **entera** —incluidos los literales `{n}`, que no son líneas— hasta la línea
etiquetada, y autenticar con XOAUTH2 sobre TLS. El adaptador ya compone `SELECT`, `UID SEARCH`, `UID
FETCH` con `BODY.PEEK`, y pagina por `UID`.

Un canal real que se equivoque leyendo literales romperá el análisis de MIME de una forma que las
pruebas sintéticas no ven: por eso el canal de las pruebas es un socket de verdad con literales de
verdad, y no una función que devuelve cadenas.

## Lo que la interfaz tiene que dar al motor

| Qué | Cómo entra | Qué garantiza el motor |
| --- | --- | --- |
| La cuenta | `Grafo::nuevo(…, cuenta)` o `Imap::nuevo(…, cuenta)` | La pone en cada mensaje; un `id` de otra cuenta no se traduce en una orden |
| El token de acceso | `http::TokenAcceso::nuevo(...)` | Solo viaja en `Authorization`; `Debug` imprime `[redactado]` |
| La aprobación de una escritura | `motor::AprobacionHumana::emitir(ACCION_…)` | Se compara por acción y **se gasta**: una segunda llamada falla |

El motor **no** pide tokens, no abre navegadores, no lee llaveros y no guarda nada en disco salvo un
adjunto que se le pida explícitamente y en un directorio que se le dé.

## Decisiones que siguen sin tomarse (y no las puede tomar este crate)

1. **El consentimiento del tenant.** Sin él, un motor perfecto no lee nada. No se ha consultado la
   política de la USC y no se ha hecho ningún acceso: figura como **no verificada**.
2. **La aplicación propia.** `#39` exige una aplicación registrada por el alumno
   (`MCP_USC_CORREO_CLIENT_ID`). Este piloto no registra nada y no reutiliza el cliente de
   Thunderbird ni el de ningún otro programa.
3. **IMAP o Graph.** Las dos vías están implementadas; cuál se habilita depende de lo que el tenant
   permita.
4. **Dónde vive el token.** La fase que tenga permiso tendrá que decidir si el llavero del sistema es
   suficiente en las tres plataformas (macOS, Windows, Linux) y con qué nombre de backend.
5. **El cortafuegos de imágenes remotas.** Aquí no se piden imágenes nunca, que es la política más
   barata y la más segura. Si algún día se pintan, hace falta el filtro de rangos privados —el de la
   auditoría de `#39`— y no está escrito.

## Cómo se comprueba que esto sigue en pie

```bash
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo tree --workspace -e normal | grep -E '^(reqwest|hyper|openssl|native-tls|rustls) '   # nada
git diff Cargo.lock | grep '^+name'                                                          # campus-mail y campus-transporte
python3 tools/correo-paridad/make_golden.py   # regenera el dorado desde la rama de #39
```

Pruebas del crate, por lo que cubren:

| Fichero | Qué cubre |
| --- | --- |
| `src/**` (unitarias) | contrato, codificaciones, SHA-1, hilo, búsqueda, saneado, MIME, adjuntos, Graph, IMAP, sintético, opt-in |
| `tests/contrato_diferencial.rs` | 94 casos contra el texto exacto del `contrato.py` de `#39` (con una divergencia declarada), la copia de las fixtures y su procedencia comprobada con SHA-1 |
| `tests/graph_loopback.rs` | Graph contra un HTTP de `127.0.0.1`: carpetas, paginación, lectura saneada, adjunto a disco, `429`/`401`, cero conexiones en reposo |
| `tests/imap_loopback.rs` | IMAP contra un socket de `127.0.0.1`: órdenes, literales, paginación por `UID`, `BODY.PEEK`, hilo, y que escribir no está disponible |
| `../campus-protocol/tests/correo_opt_in.rs` | apagado son cuatro herramientas; encendido son cinco; la quinta no está en el manifiesto del oráculo |
| `../campus-transporte/tests/{tls_politica,envio,adaptadores_tls}.rs` y sus unitarias | el transporte: canal TLS, aplicación propia, token, envío y los dos adaptadores sobre el canal. Ver `CORREO-TRANSPORTE.md` |

Estado en esta rama (macOS arm64, Rust 1.100.1): `fmt` limpio, `clippy` con `-D warnings` limpio,
`cargo test --workspace --locked` **250 pruebas, 0 fallos** con el módulo apagado **y también con
`CAMPUS_USC_RS_CORREO=1`**. El reparto, medido: 114 del crate de correo (94 unitarias, 7
diferenciales, 6 de Graph en bucle local, 6 de IMAP en bucle local y 1 doc-test), 108 del transporte
(35 unitarias, 11 de política TLS, 32 de envío y 30 de adaptadores), 8 del CLI, 6 de `campus-core`,
6 de `campus-ui`, 3 de opt-in y 5 de paridad del protocolo. Árbol de dependencias sin clientes de
red y `Cargo.lock` con una sola entrada nueva por crate. Windows y Linux los comprueba la matriz de
CI; aquí solo hay toolchain de macOS.

## Lo que este crate no hace, dicho para que no se lea de más

- No lee correo real: no hay permiso demostrado y no hay transporte real. El contrato del transporte,
  con lo que sí hay y lo que falta, está en `CORREO-TRANSPORTE.md`.
- No envía ni guarda borradores: solo el motor sintético los simula, con aprobación humana.
- No guarda tokens, ni cookies, ni sesiones.
- No promete compatibilidad con el tenant de ninguna universidad: las pruebas son sintéticas y de
  bucle local, y una prueba sintética no prueba un proveedor.
