# Medir el piloto sin engañarse

Una migración a Rust se justifica por eficiencia o no se justifica. Eso obliga a medir lo
mismo en los dos lados, en la misma máquina, con el mismo método, y a publicar los números
aunque no gusten.

El código que lo hace es `benchmarks/rust_parity/arnes/medir.py`; se ejecuta con
`python -m arnes.cli medir`.

## 1. Las ocho métricas y su definición

| métrica | definición exacta | cómo |
|---|---|---|
| arranque frío | del `exec` a la primera respuesta de `initialize`, primer proceso de la tanda | reloj de pared alrededor del proceso |
| arranque caliente | lo mismo, mediana de los procesos siguientes de la misma tanda | ídem, caché de disco ya tibia |
| RSS en reposo | memoria residente tras el saludo y 3 s sin peticiones | `ps -o rss=` o `WorkingSet64` |
| CPU en reposo | tiempo de CPU del proceso / tiempo de pared durante esos 3 s | `ps -o time=` |
| latencia mediana | mediana de 30 `tools/list` seguidos por el transporte real | el mismo cliente JSON-RPC |
| latencia p95 | percentil 95 de esos 30 | ídem |
| memoria pico | máximo de los muestreos durante la carga de latencia | muestreo por petición |
| tamaño en disco | piloto: el binario; Python: `site-packages` más el intérprete | suma de tamaños |
| procesos | procesos vivos del árbol del servidor tras el saludo | `ps --ppid` |

Cuatro decisiones que se ven en la tabla y no en un titular:

1. **La latencia se mide con la misma petición en los dos lados.** `tools/list` es puro cálculo
   y no toca la red, así que compara servidores, no la latencia de Moodle.
2. **La memoria pico se muestrea, no se adivina.** En macOS y Linux, `ru_maxrss` de hijos se
   contamina entre procesos (`wait` acumula el máximo), así que se muestrea el proceso vivo.
3. **El tamaño no es el mismo tipo de número en los dos lados.** El de Python incluye el
   intérprete; el del piloto es un binario que necesita el sistema operativo. Se publican
   juntos porque es lo que ocupa cada instalación, y la nota va al pie.
4. **El «frío» no es frío del todo.** Bajar la caché del sistema exige root y no se pide:
   «frío» significa primer proceso de la tanda. Un arranque realmente frío sería peor en los
   dos lados, y probablemente peor para Python en proporción.

## 2. Protocolo de ejecución

```sh
cd benchmarks/rust_parity
../../.venv/bin/python -m arnes.cli medir --piloto <ruta al binario> --repeticiones 5
```

* Misma máquina, misma sesión, sin otros procesos pesados; portátil enchufado y sin
  `cargo build` en paralelo.
* 5 repeticiones; se publica la mediana de las de arranque caliente y el primero como frío.
* 3 s de reposo antes de leer RSS y CPU: por debajo de eso se mide el arranque, no el reposo.
* 30 peticiones de latencia: suficiente para una mediana estable, corto para no calentar la
  máquina de forma distinta entre lados.
* El resultado se guarda en `resultados/mediciones.json` (no se versiona).

## 3. Línea base del oráculo (medida, no estimada)

macOS arm64 (Darwin 25, Apple Silicon), CPython 3.14.9, `mcp` 1.30.0, 3 repeticiones:

| métrica | oráculo Python |
|---|---|
| arranque frío | 226,4 ms |
| arranque caliente (mediana) | 230,0 ms |
| RSS en reposo | 87,4 MB |
| CPU en reposo | 0,0 % |
| procesos | 1 |
| latencia `tools/list` mediana | 1,4 ms |
| latencia `tools/list` p95 | 1,8 ms |
| memoria pico | 88,2 MB |
| tamaño en disco | 66,3 MB |

Contrato que ese servidor publica: 100 herramientas, 4 recursos, 4 prompts, 60 926 bytes de
`tools/list`.

Estos números son de una máquina y una tanda. Sirven para dos cosas: fijar el listón y
detectar regresiones del propio arnés. No son una promesa de nada.

## 4. Qué decidiría el resultado

Umbrales propuestos en [`RUST-PILOTO-PLAN.md`](RUST-PILOTO-PLAN.md), sección 5: arranque frío
y RSS en reposo por debajo de la mitad del oráculo, latencia no peor, y tamaño instalado o
mejor o con razón escrita.

Y el caso incómodo, que también hay que decidir antes de medir: si el piloto baja el arranque a
40 ms pero tarda un año en portar las 23 herramientas con efecto, la ganancia para quien usa
la herramienta a diario (una llamada, un resultado) puede no compensar el coste. Por eso las
fases 1 y 2 miden, y la decisión de seguir se toma con las dos cosas: números y trabajo que
queda.

## 5. Lo que no se mide aquí

* **La GUI.** Memoria en reposo y arranque de una ventana Slint/Tauri/Iced son otra medida, y
  no hay GUI todavía. Decidir la GUI con estos números sería un error.
* **CPU en reposo y procesos en Windows.** El módulo lo deja vacío y lo dice; se puede hacer
  con `Get-Process`, pero no se ha hecho y no se finge.
* **Red real.** Todo va contra el Moodle sintético: el tiempo de Moodle no entra en la
  comparación, y hace bien, porque no es culpa de ninguno de los dos lados.
* **TLS, DNS y primer byte.** Se miden servidores, no redes.
* **Consumo en una máquina modesta de verdad.** El protocolo es el mismo; los números hay que
  repetirlos allí antes de decidir por el alumnado con un portátil de 2015.
