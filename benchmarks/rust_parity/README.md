# Arnés de paridad: Python (#34) como oráculo, Rust como piloto

Este directorio no es producto. Es un banco de pruebas que habla con el servidor MCP de
Python **tal cual está** (#34) y con un futuro binario Rust `rust/pilot-core`, y compara lo
que ambos publican y lo que ambos contestan. Sirve para decidir si una migración merece la
pena y, si se hace, para no romper el contrato por el camino.

Lo que este arnés **no** hace: no toca `campus_usc_core`, no toca `mcp_usc`, no crea un
workspace Rust, no necesita red, no abre llaveros y no lee perfiles personales.

## Cómo se ejecuta

```sh
# una vez: entorno con el oráculo (#34) instalado
uv venv .venv --python 3.14
uv pip install --python .venv/bin/python -c constraints.txt -e "./core[dev]"
uv pip install --python .venv/bin/python -c constraints.txt "mcp>=1.29,<2"
uv pip install --python .venv/bin/python -c constraints.txt --no-deps -e ./mcp -e .

cd benchmarks/rust_parity
../../.venv/bin/python -m arnes.cli congelar     # fija el contrato (sólo al cambiarlo)
../../.venv/bin/python -m arnes.cli verificar    # ejecuta el corpus y compara
../../.venv/bin/python -m arnes.cli medir        # arranque, memoria, latencia y tamaño
../../.venv/bin/python -m arnes.cli contrato      # sólo el contrato, en segundos
```

Y las pruebas del propio arnés:

```sh
.venv/bin/python -m pytest benchmarks/rust_parity/tests -q
```

Cuando exista el piloto, se le pasa la ruta (o se deja en `rust/pilot-core/target/release/`):

```sh
../../.venv/bin/python -m arnes.cli verificar --piloto ../rust/pilot-core/target/release/pilot-core
```

## Qué compara, y con qué criterio

Tres niveles, cada uno con su severidad, porque no todo lo distinto es igual de grave:

| nivel | qué | severidad |
|---|---|---|
| contrato | las 100 herramientas, sus esquemas, sus anotaciones, 4 recursos y 4 prompts | grave |
| clase de respuesta | resultado / error de herramienta / error JSON-RPC, la familia del error y el campo que nombra | grave |
| efectos | qué funciones del webservice se pidieron, en qué orden y con qué token (huella) | grave |
| prosa | el texto literal del error o de la descripción | informativo o aviso |

Reglas que impiden que el arnés se mienta a sí mismo:

* **Vacío no es igual.** Si los dos lados no devuelven nada, el caso sale `vacio_en_oraculo`
  y cuenta como grave: no se midió, aunque el resultado sea «coinciden».
* **El corpus se comprueba contra el oráculo.** Cada caso declara qué espera (`espera`). Si
  el oráculo no lo cumple, el caso sale `expectativa_incumplida`: o el caso está mal escrito
  o el oráculo cambió, y las dos cosas hay que mirarlas.
* **Sin piloto no hay paridad.** Con el piloto ausente, todos los casos salen
  `no_medido_sin_piloto` y el veredicto es `no_medido`, nunca `igual`.
* **La superficie del piloto se ancla aparte.** Comparar casos no ve lo que no existe: por
  eso el piloto se compara también contra el contrato congelado, y una herramienta que
  falta sale como `herramienta_faltante` grave (probado con un piloto de tres herramientas:
  97 faltantes, 113 diferencias graves, salida 1).

## El corpus

* `casos/*.json`: 21 casos escritos a mano (resultados, fechas, UTF-8, nulos, seguridad,
  errores, paginación) y 8 sondas de protocolo (sin saludo, basura, método inexistente,
  cancelación, cierre a media petición, 1 MiB, dos en vuelo).
* Casos derivados: uno por cada herramienta del inventario, sacado de `inputSchema` (100
  hoy). Si una herramienta gana o pierde un parámetro, esto se entera solo.
* `fixtures/sesion_ada.json`: un Moodle sintético con una alumna inventada. Fuerza los
  bordes que rompen un porte: entidades HTML, acentos gallegos, CJK, marcas combinantes,
  `null`, epoch 0, 29 de febrero, el borde de 2038 y los dos cambios de hora de 2026 en
  `Europe/Madrid` (incluida la hora ambigua de octubre).
* `datos/inventario_python34.json`: el contrato congelado, capturado del servidor real,
  con su huella SHA-256.

Los esquemas **no** declaran `minimum`/`maximum` en los enteros, así que los bordes de
paginación no se pueden derivar del esquema: hoy hay dos casos escritos a mano (`days=0`,
`limit=1000`). Es una limitación conocida, no un olvido.

## Medido en este árbol (macOS, CPython 3.14.9, mcp 1.30.0)

Contrato del oráculo en #34: 100 herramientas, 4 recursos, 4 prompts, 60 926 bytes de
`tools/list`, huella `97196a35…`. El reparto por anotación es el del repositorio: 77 de
solo lectura y 23 con efecto.

Última tanda de mediciones del oráculo (3 repeticiones, `medir`):

| métrica | oráculo Python |
|---|---|
| arranque frío | 226 ms |
| arranque caliente (mediana) | 230 ms |
| RSS en reposo | 87,4 MB |
| CPU en reposo | 0,0 % |
| procesos | 1 |
| latencia `tools/list` (mediana / p95) | 1,4 / 1,8 ms |
| memoria pico (muestreo) | 88,2 MB |
| tamaño en disco | 66,3 MB (`site-packages` + intérprete) |

Son números de una máquina y de una tanda; el protocolo y sus límites están en
[`docs/RUST-PILOTO-MEDICIONES.md`](../../docs/RUST-PILOTO-MEDICIONES.md). El tamaño del
oráculo y el de un binario no son el mismo tipo de número y el informe lo dice.

## Ficheros

| ruta | qué es |
|---|---|
| `arnes/transporte_stdio.py` | cliente JSON-RPC por stdio, sin depender del SDK de Python |
| `arnes/upstream.py` | Moodle sintético en 127.0.0.1 dirigido por JSON, con registro de peticiones |
| `arnes/lanzador.py` | arranca el oráculo redirigiendo `cv.usc.es` al sintético |
| `arnes/oraculo.py`, `arnes/piloto.py` | cómo se arranca cada lado; el piloto tiene que ser un binario nativo |
| `arnes/inventario.py` | captura y compara el contrato |
| `arnes/comparar.py` | normalización, diferencia profunda y clasificación |
| `arnes/ejecutar.py` | corpus, ejecución agrupada y veredictos |
| `arnes/protocolo.py` | sondas de protocolo y cancelación |
| `arnes/medir.py` | mediciones apples-to-apples |
| `arnes/informe.py`, `arnes/cli.py` | informe (JSON y markdown) y puerta de entrada |
| `CONTRATO-PILOTO.md` | lo que el piloto tiene que cumplir para poder compararse |

El código de salida de `verificar` es 1 si hay diferencias graves, una expectativa
incumplida o un caso vacío. La ausencia de piloto no es un fallo: es un informe que lo dice.
