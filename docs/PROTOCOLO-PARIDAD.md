# Protocolo de paridad: el servidor Python de referencia y el piloto de Rust

Este documento es el contrato que hace que los números del piloto de Rust
(`rust/pilot-core`, arnés `rust/parity-harness`) y los del servidor Python de este
repositorio sean comparables. Sin él, dos implementaciones se miden distinto, se
presentan cifras que no significan lo mismo y la comparación se vuelve propaganda.

La regla que resume todo lo demás: **se compara lo mismo o no se compara**. Un piloto de
cuatro herramientas no se enfrenta a las cien del servidor completo, ni en una tabla, ni en
un titular, ni «por herramienta» para que salga mejor.

## 1. Qué se considera «la misma cosa»

| Elemento | Referencia (Python) | Piloto (Rust) | Obligatorio |
| --- | --- | --- | --- |
| Transporte | stdio, JSON-RPC 2.0, un mensaje por línea | igual | sí |
| Handshake | `initialize` → `notifications/initialized` → `tools/list` | igual | sí |
| Versión de protocolo | `2025-11-25` (negociada, se informa la que conteste) | la suya, informada | sí |
| Superficie | 100 herramientas expuestas | las que exponga, informadas | se informa siempre |
| Consultas ejercitadas | `ci/perfiles/paridad.json` | el mismo fichero | sí |
| Campus | `mcp/tests/seguridad/moodle_sintetico.py` | el mismo guion sintético | sí para nivel B |
| Descarga grande | 20 MB, `apuntes-grande.txt` sintético | mismos 20 MB | sí para nivel B |
| Ventana de reposo | 60 s a mano, 30 s en CI | igual | sí |
| Repeticiones por consulta | 20 a mano, 10 en CI | igual | sí |
| Cierre | cerrar `stdin` y esperar | igual | sí |

`ci/perfiles/paridad.json` es el fichero compartido: cuatro consultas (`describe_mcp_usc`,
`auth_status`, `list_courses`, `list_course_contents`). El piloto no tiene que implementar
las cien; tiene que implementar **esas cuatro** para que la comparación signifique algo.
Si el piloto implementa otras, se cambia el perfil —uno solo— para los dos lados, nunca
uno por lado.

## 2. Dos niveles, y no se mezclan

**Nivel B — con red sintética.** El servidor Python se mide así: el banco sustituye el
transporte HTTP de `httpx` dentro del proceso, de modo que las peticiones al Campus
sintético no abren ni un socket. Es la única forma de medir consultas, descarga, token
revocado y cancelación sin tocar `cv.usc.es`, y de paso demuestra que en arranque y
listado no hay red no solicitada.

**Nivel A — sin red.** Un binario de fuera no se puede interceptar desde Python. Con
`--comando`, el banco mide lo que no necesita red: arranque en frío hasta `initialize` y
`tools/list`, superficie expuesta, memoria y CPU en reposo, árbol de procesos, cierre y dos
clientes simultáneos. Las fases de red **no se ejecutan** y el informe lo dice en
`cierre.verificaciones_no_aplicables` en vez de dar por bueno lo que nadie comprobó.

Un piloto que quiera nivel B tiene que traer su propio Campus sintético y servir los mismos
bytes. Mientras no lo traiga, su comparación es de nivel A, y así se publica: comparar un
nivel A de Rust con un nivel B de Python daría al piloto una ventaja que no ha ganado.

## 3. Cómo se ejecutan los dos lados

Referencia, con el perfil de paridad:

```bash
python3 benchmarks/mcp_proceso.py \
  --perfil ci/perfiles/paridad.json \
  --etiqueta "python-referencia" \
  --reposo 60 --repeticiones 20 --descarga-mb 20 \
  --json > informe-python.json
```

Piloto, mismo banco, mismo perfil:

```bash
python3 benchmarks/mcp_proceso.py \
  --comando "ruta/al/binario-mcp-usc-rs --stdio" \
  --perfil ci/perfiles/paridad.json \
  --etiqueta "rust-piloto" \
  --reposo 60 --repeticiones 20 \
  --json > informe-rust.json
```

Y la comparación, que se niega a cruzar lo que no es comparable:

```bash
python3 benchmarks/mcp_proceso.py --comparar informe-python.json informe-rust.json
```

`--comparar` devuelve código 2 y no imprime tabla si:

* los dos informes vienen de sistemas operativos distintos (RSS, working set y PSS no son
  la misma magnitud);
* uno es nivel A y el otro nivel B;
* exponen distinto número de herramientas (100 contra 4);
* ejercitaron perfiles distintos.

Ese último caso es el que evita el autoengaño: si alguien mide el piloto con su propio
perfil de dos herramientas y lo compara con las cien del servidor, el banco se niega.

## 4. Qué se informa, siempre

Cada informe lleva, sin que nadie tenga que recordarlo:

* `superficie.expuestas` y `superficie.ejercitadas`, y el `comando` medido;
* `metricas.memoria` con el nombre real de la magnitud de ese sistema, y
  `metricas.pss` diciendo si está disponible o no;
* `entorno.carga_media` y `entorno.fiable`: una medida tomada con la máquina cargada se
  marca como tal, porque la memoria en reposo de un proceso quieto baja cuando el sistema
  le comprime las páginas (se ha visto el mismo servidor entre 14,7 MB y 91,5 MB según la
  carga, sin cambiar una línea);
* `cierre.verificaciones_no_aplicables`, con lo que no se pudo comprobar.

## 5. Lo que este protocolo no decide

No decide si merece la pena migrar. Eso necesita, además de estos números, el coste de
mantener dos implementaciones, la paridad de las 100 herramientas, y el reparto por
sistema operativo: Python corre igual en macOS, Windows y Linux sin compilar nada, y un
binario de Rust hay que construirlo y firmarlo por plataforma y arquitectura. Este
documento sólo garantiza que, cuando se comparen, se comparen cosas iguales.

## 6. Estado de los dos lados

Al escribir esto, `rust/pilot-core` y `rust/parity-harness` están en el mismo commit base
(`d2c5867`) sin código todavía. Este protocolo y `ci/perfiles/paridad.json` existen para
que, cuando lo haya, la primera medición ya sea comparable: el banco ya acepta `--comando`
y ya se niega a comparar superficies distintas.
