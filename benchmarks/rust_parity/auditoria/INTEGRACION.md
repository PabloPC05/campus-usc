# Integración: qué hay que tocar, en qué orden y cómo saber que no se rompió

Para quien fusione las ocho líneas. Está escrito para ejecutarse, no para leerse: cada punto
tiene un comando o una prueba que lo comprueba. Nada de esto se ha aplicado a ramas ajenas;
los cambios que van a `rust/pilot-core` (#43) y `rust/parity-harness` (#44) se describen como
parche, y en esta rama viven en `auditoria/`.

## 1. Deltas que hay que aplicar en cada rama (y por qué)

### #44 — arnés de paridad

| qué | dónde | por qué |
| --- | --- | --- |
| Resolver la ruta del piloto a absoluta | `arnes/piloto.py`, `_elegir_piloto` y `Piloto.buscar` | La invocación que documenta `CONTRATO-PILOTO.md` (`PARIDAD_RUST_PILOTO=rust/…/pilot-core`) falla con `FileNotFoundError`, porque `abrir()` hace `cwd=ruta.parent`. Una línea: `ruta = Path(argumento).expanduser().resolve()`. |
| Añadir los candidatos reales | `arnes/piloto.py`, `RUTAS_CANDIDATAS` | Busca `pilot-core`; el binario es `rust/target/release/campus-mcp-rs` (y `.exe`). |
| Aceptar la línea de órdenes real | `arnes/piloto.py`, `comando()` | Pasa `--transport stdio`; el binario no tiene esa orden y sale con código 64. O se cambia el contrato, o el binario la acepta: **hay que elegir**, y está escrito en `CONTRATO-PILOTO.md` §1. |
| Declarar los efectos como no observables | `arnes/ejecutar.py`, `_diferencias_de_efectos` | Compara la secuencia de peticiones; contra un piloto sin transporte HTTP, la diferencia es siempre «cero peticiones» y es falsa. |
| Separar superficie de alcance | `arnes/inventario.py`, `diferencias` | Marca `herramienta_faltante` grave a las 96 que el piloto declara no implementar. Como medida de cobertura está bien; como veredicto de paridad, no. |

Mientras no se apliquen, `auditoria/adaptador.py` cubre los cuatro primeros sin tocar el arnés.

### #43 — piloto

| qué | dónde | por qué |
| --- | --- | --- |
| `structuredContent` en `list_courses` y `list_pending_work` | `campus-protocol/src/despacho.rs` | Las dos declaran `outputSchema` y responden sólo `content` (4 diferencias graves). |
| Decidir el empaquetado del texto | `despacho.rs` | El oráculo manda un bloque por elemento; el piloto, un array en un bloque. `json.loads(content[0].text)` no da lo mismo. |
| Error de sesión y su prueba | `campus-auth` (trait) + fixtures | Sin token, el oráculo falla cerrado y el piloto devuelve datos (6 diferencias graves). Es el hueco de la fase 2. |
| Ordenar `events.json` por `timesort` y regenerar dorados | `rust/fixtures/synthetic/events.json`, `make_golden.py` | El timeline no está ordenado; el transporte lo hereda y la paginación por `aftereventid` no prueba nada. |
| Corregir el instante del comentario | `make_golden.py` | Dice `2025-12-15T10:26:40Z`; `1765000000` es `2025-12-06T05:46:40Z`. |
| Quitar `exclude = ["parity-harness"]` | `rust/Cargo.toml` | Excluye una ruta que no existe en ninguna de las dos ramas: o se crea, o se borra la línea. Los `members` sí existen todos. |

### #42 — banco de proceso completo

Ya corregido en esta rama (`benchmarks/mcp_proceso.py`), porque el fallo era real y de una
línea de fondo:

- `_importaciones()` construía un hijo con `import json, resource, sys, time`; **`resource` no
  existe en Windows**, así que el paso «Cost of importing the server» fallaba en
  `windows-latest` (los otros dos sistemas pasaban). Era el único fallo de la matriz.
- `_servidor()` hacía `import resource` en la primera línea del proceso hijo: el banco entero
  habría fallado también en Windows.
- Ahora hay un `pico_rss_mb()` portable: `resource` donde existe, `PeakWorkingSetSize` de
  `Win32_Process` en Windows, y `None` —no un número inventado— si la consulta falla.
- Y todas las llamadas a `subprocess.run(text=True)` llevan `encoding="utf-8"`:
  `text=True` decodifica con cp1252 en Windows y es la misma clase de fallo que ya apareció en
  #34.
- Y el registro de «conexiones reales» ignora **loopback**: en Windows, `asyncio` hace su
  autotubo con un `socketpair` que por debajo es una conexión TCP a `127.0.0.1`, así que el
  banco se denunciaba a sí mismo (`FUERA DE LÍMITE: conexiones reales: [('127.0.0.1', …)]`) en
  cada arranque. Es el mismo falso positivo que #34 ya documentó para `asyncio`.

Verificación local (macOS):

```text
$ python benchmarks/mcp_proceso.py --solo-importaciones 2
  import mcp_usc.server  939.4 ms · pico 74.2 MB · 697 módulos · 2 repeticiones

$ python benchmarks/mcp_proceso.py --reposo 3 --repeticiones 3 --descarga-mb 1 --check --json
  fallos: []
  arranque: initialize 970.6 ms · tools/list 997.4 ms · 100 herramientas
  cierre: código 0 · huérfanos [] · pico 88.5 MB
  descarga: 1 000 000 B en 13.3 ms · pico 97.5 MB
```

El workflow `recursos.yml` de #42 queda intacto: no había nada que cambiar en la matriz, sólo
en el código que ejecutaba.

## 2. Matriz de conflictos (medida, no supuesta)

`python -m auditoria.cli integracion` lee las ocho ramas con `git diff base...rama` y no hace
checkout de ninguna. Estado actual:

| rama | crates | publica | manifiesto | arnés | piloto |
| --- | --- | --- | --- | --- | --- |
| `stabilize/core-integration` | 0 | 0 | 0 | no | no |
| `rust/pilot-core` | 5 | 4 | 100 | no | sí |
| `rust/parity-harness` | 0 | 0 | 0 | sí | no |
| `desktop/chatgpt-installable` | 0 | 0 | 0 | no | no |
| `desktop/claude-installable` | 0 | 0 | 0 | no | no |
| `desktop/local-onboarding` | 0 | 0 | 0 | no | no |
| `desktop/low-resource` | 0 | 0 | 0 | no | no |
| `desktop/outlook-usc` | 0 | 0 | 0 | no | no |

- **Colisiones de nombre de crate: ninguna** (sólo hay crates en una rama).
- **`members` del workspace sin directorio: ninguno.** El único defecto del workspace es el
  `exclude` fantasma de `rust/Cargo.toml`.
- **Ficheros que cambian dos o más ramas** (donde el merge pedirá decisión):
  `CHANGELOG.md` (4 ramas: `chatgpt-installable`, `local-onboarding`, `low-resource`,
  `outlook-usc`) y `.github/workflows/ci.yml` (2: `local-onboarding`, `outlook-usc`).
  Ninguno es código del producto, pero los dos son conflictos garantizados si se fusionan sin
  leer.

## 3. Orden de fusión recomendado

1. `stabilize/core-integration` (#34) — es la base de todo lo demás; sin ella, nada de esto
   tiene dónde encajar.
2. `rust/pilot-core` (#43) — añade `rust/` y no toca Python.
3. `rust/parity-harness` (#44) — añade `benchmarks/rust_parity/` y tres `docs/`. No colisiona
   con #43 (conjuntos de ficheros disjuntos), y es lo que convierte el piloto en medible.
4. `desktop/low-resource` (#42) — toca `core/`, `ci/`, `benchmarks/` y un workflow propio.
5. Las otras cuatro `desktop/*` — cada una con su `CHANGELOG.md`, que es el conflicto a mano.
6. Esta rama (`rust/independent-audit`) al final: depende de #43 y #44 y añade el adaptador, la
   auditoría y el workflow propio.

## 4. Checklist del integrador

Antes de fusionar nada:

```sh
git fetch origin
python -m auditoria.cli integracion      # colisiones, exclude fantasma, ficheros compartidos
```

Después de cada fusión, en este orden:

```sh
# 1. El workspace sigue siendo coherente y el lock está al día
cd rust && cargo metadata --locked --format-version 1 > /dev/null && cargo build --release --locked

# 2. El producto no ha ganado red ni unsafe
cargo tree --workspace -e normal --prefix none | grep -E '^(reqwest|hyper|rustls|native-tls|openssl) ' && exit 1
grep -rn "unsafe" crates/*/src | grep -v "forbid(unsafe_code)" && exit 1

# 3. Las pruebas del piloto y del arnés
cargo test --workspace --locked
cd ../benchmarks/rust_parity && ../../.venv/bin/python -m pytest tests -q

# 4. La auditoría entera: si esto sale "no medido", el adaptador dejó de encontrar el binario
../../.venv/bin/python -m auditoria.cli todo

# 5. Dependencias: avisos conocidos y licencias
#    (cargo-audit 0.23.0, 2026-12-15: 1 651 avisos, 112 dependencias, ninguna vulnerable)
cargo install cargo-audit --locked && cargo audit --file rust/Cargo.lock
```

Reglas que evitan los conflictos de registro:

- **Un crate, un nombre.** Si dos ramas añaden `campus-algo`, gana el que tenga consumidores;
  el otro se renombra antes de fusionar. `integracion` lo detecta comparando el contenido de
  cada `Cargo.toml`.
- **El registro de herramientas es un dato, no código.** Una herramienta nueva entra por
  `rust/fixtures/protocol/tools/<nombre>.json` copiado del oráculo y se declara en
  `HERRAMIENTAS_IMPLEMENTADAS`. `auditoria.cli superficie` verifica que lo publicado coincide
  con lo declarado y con el contrato congelado.
- **El `Cargo.lock` lo toca uno.** Si dos ramas añaden dependencias, se fusiona primero una,
  se regenera el lock con `cargo update -p <crate> --precise`, y luego la otra. Un lock
  resuelto a mano es un lock que nadie ha compilado.
- **Cada workflow nuevo, su fichero.** `rust.yml`, `rust-parity.yml`, `recursos.yml` y
  `rust-audit.yml` son independientes a propósito; el único compartido es `ci.yml`, y lo tocan
  dos ramas.
- **`CHANGELOG.md` se resuelve al final, de una vez**, leyendo las cuatro entradas; fusionarlo
  cuatro veces a mano garantiza perder una.

## 5. Qué prueba cada cosa (para no confundir cobertura con paridad)

| prueba | qué garantiza | qué **no** garantiza |
| --- | --- | --- |
| `cargo test` (18) | dominio, protocolo por stdio y las 4 herramientas contra los dorados | que los dorados sean el cable: se generaron llamando a Python en proceso, no por MCP |
| `pytest benchmarks/rust_parity/tests` (49) | el arnés detecta diferencias, la auditoría mide lo que dice, los fixtures se revisan, el banco es portable | nada sobre la USC real |
| `auditoria.cli superficie` | lo publicado coincide con lo declarado y con el contrato congelado | que falten 96 herramientas: eso es alcance |
| `auditoria.cli diferencial` | los dos servidores coinciden en contenido, empaquetado y clase de error sobre el mismo Campus | los efectos del piloto (no observables) |
| `auditoria.cli fixtures` | el Campus de mentira se parece a Moodle | que Moodle real no cambie mañana |
| `auditoria.cli medir` | los dos lados con el mismo perfil, misma tanda | valores absolutos entre máquinas |
| `mcp_proceso.py --check` | el proceso completo cabe en los topes de su sistema | comparaciones entre sistemas (prohibidas a propósito) |
