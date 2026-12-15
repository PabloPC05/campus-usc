# Benchmarks del piloto: números medidos, no estimados

Medido con `rust/tools/bench/medir.py` el 2026-12-15 en un Mac con Apple Silicon (darwin/arm64),
Rust 1.100.1 y Python 3.15.2, con el mismo cliente hablando por stdio con los dos servidores y
el mismo Campus sintético. Los números crudos salen del script; esta página los resume.

## Comparación, mismas cuatro herramientas

| Medida | Rust (`campus-mcp-rs`) | Python (`mcp_usc`) | Diferencia |
| --- | --- | --- | --- |
| Arranque hasta responder `initialize` (mediana) | **2,29 ms** | 257,20 ms | ~112× menos |
| Arranque más rápido medido | 1,66 ms | 251,57 ms | ~151× menos |
| `simulate_grade` (mediana) | **0,090 ms** | 0,401 ms | ~4,5× menos |
| `list_courses` (mediana) | 0,062 ms | 0,514 ms | ~8,3× menos |
| `list_pending_work` (mediana) | 0,106 ms | 0,508 ms | ~4,8× menos |
| `get_my_grades` (mediana) | 0,036 ms | 0,494 ms | ~13,7× menos |
| Memoria residente en reposo | **4,0 MiB** | 90,9 MiB | ~22× menos |
| CPU en 3 s de reposo | 0,000 s | 0,000 s | igual (ninguno de los dos hace nada) |
| Binario / intérprete | 2,18 MiB (un fichero) | Python 3.15.2 + 30 paquetes | — |

## Qué mide cada cosa y cómo

- **Arranque**: cinco procesos nuevos, cada uno recibe `initialize` y se mide hasta la respuesta.
  Es lo que espera un cliente antes de poder hablar. Cinco repeticiones es poco para una cola
  larga; el mínimo y la mediana se parecen mucho, que es la señal de que no hay cola.
- **Latencia de llamada**: 30 `tools/call` por herramienta sobre el mismo proceso ya saludado,
  con `time.perf_counter()` alrededor de la escritura y la lectura de la línea. Incluye el
  trabajo del servidor y el viaje por la tubería, no el del cliente.
- **Memoria**: `ps -o rss=` a los 1,5 s de estar vivo y tras haber contestado. En Linux y macOS
  `ps` da KiB; en Windows el script no mide memoria y lo dice (`rss_kb: null`).
- **CPU en reposo**: diferencia de `ps -o cputime=` en una ventana de 3 s sin peticiones. Cero
  en los dos: ninguno tiene hilos de fondo, temporizadores ni conexiones abiertas.
- **Tamaño**: el binario release, con `lto = "thin"`, `codegen-units = 1`, `panic = "abort"` y
  `strip = "symbols"`. Sin esos ajustes el fichero ronda los 4 MiB.

Todo esto es **con datos sintéticos**: el lado Python habla con un gateway falso que devuelve
fixtures, así que la comparación mide el andamiaje (arranque, protocolo, normalización) y no la
red. Con el Campus real, los dos tardarían lo que tarde Moodle y estas diferencias se diluirían;
lo que no se diluye es la memoria y el arranque.

## Reproducirlo

```bash
cd rust
cargo build --release
python3 tools/bench/medir.py --json /tmp/bench.json            # las dos partes
python3 tools/bench/medir.py --sin-python                      # solo Rust
```

Para la parte Python hace falta el entorno fijado por `constraints.txt` y `PYTHONPATH` con
`core/src`, `src` y `mcp/src`; el script los pone si se ejecuta desde el repositorio.

## Lo que estos números no dicen

- No dicen nada sobre la fase 2 (sesión real, REST con token, formularios con sesskey): ahí el
  coste lo pone la red y el riesgo lo pone la autenticación.
- La memoria de Rust crece con el tamaño de la respuesta más grande, como la de Python; lo que
  cambia es la base (4 MiB frente a 90 MiB).
- Las latencias por debajo de 0,1 ms están cerca del ruido de medida del propio script.
