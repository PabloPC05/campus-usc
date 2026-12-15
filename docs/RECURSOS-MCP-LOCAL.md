# Recursos del MCP local: lo que ocupa, lo que quema y lo que no se puede medir

Este documento responde a una pregunta concreta: cuánto cuesta tener `mcp-usc` corriendo en
el ordenador de un estudiante, y qué se puede bajar sin romper nada. Todo lo que sigue son
medidas de este repositorio, no estimaciones, salvo donde se dice explícitamente que es una
estimación. El banco que las produce es
[`benchmarks/mcp_proceso.py`](../benchmarks/mcp_proceso.py) y el protocolo para comparar
con otra implementación está en [PROTOCOLO-PARIDAD.md](PROTOCOLO-PARIDAD.md).

## 1. Qué es «el motor» y qué es «cada cliente»

Son dos cosas distintas y conviene no mezclarlas al hablar de soporte:

* **El motor (`mcp-usc`)**: un servidor MCP por **stdio estándar**, JSON-RPC 2.0, un mensaje
  por línea. Es Python ≥ 3.11 y no necesita compilar, firmar ni instalar nada específico de
  cada sistema. Funciona igual en macOS, Windows y Linux, en arm64 y en x64.
* **Cada cliente de escritorio**: ChatGPT Desktop, Claude Desktop, Codex, un editor. Cada uno
  tiene su forma de dar de alta un servidor local (su JSON, su menú, su ruta), y eso es
  soporte **del cliente**, no del motor. Un cliente nuevo no cambia el motor; como mucho,
  cambia el documento de instalación.

Esta separación es la razón por la que Linux no es «un extra»: el motor no distingue. Lo que
sí distingue es el navegador que se abre para el login (el del sistema) y las dependencias
opcionales, que se instalan por separado.

## 2. Cómo se mide

El banco lanza el servidor como lo lanza un cliente real (proceso nuevo, stdio, `initialize`
y `tools/list` de verdad) y lee del sistema operativo lo que hace:

| Qué | Cómo | Dónde |
| --- | --- | --- |
| Arranque en frío | `spawn` → respuesta a `initialize` → respuesta a `tools/list` | los tres sistemas |
| Memoria en reposo | muestreo periódico del árbol de procesos durante 60 s | los tres sistemas |
| PSS | `/proc/<pid>/smaps_rollup` | **solo Linux** |
| CPU en reposo | tiempo de CPU acumulado del árbol, delta sobre la ventana | los tres sistemas |
| Cambios de contexto | `/proc/<pid>/status` | **solo Linux** |
| Procesos hijos | `ps` (POSIX) o `Win32_Process` (Windows) | los tres sistemas |
| Consultas, descarga, token revocado, cancelación | JSON-RPC real contra un Campus sintético | **solo nivel B** (ver abajo) |
| Pico de memoria | `ru_maxrss` del propio proceso + muestreo a 50 ms | los tres sistemas |

Nada de esto toca `cv.usc.es`, ni una credencial real, ni una app instalada: el Campus es
`mcp/tests/seguridad/moodle_sintetico.py` (dos alumnas ficticias), el `HOME` es un directorio
temporal y el transporte HTTP se intercepta dentro del proceso. La validación no se relaja:
lo interceptado es el transporte, así que `validate_usc_url` sigue exigiendo `https` y
`*.usc.es`, y **cualquier conexión real que ocurriera se registraría como fallo**.

### Dos niveles que no se mezclan

* **Nivel B** (servidor de este repositorio): se puede interceptar el HTTP, así que se miden
  también las fases con red simulada.
* **Nivel A** (`--comando`, cualquier binario de fuera): no se puede interceptar desde
  Python, así que solo se miden arranque, reposo, árbol, cierre y dos clientes. El informe
  escribe en `cierre.verificaciones_no_aplicables` lo que no se comprobó, en vez de dar por
  bueno lo que nadie miró.

## 3. Medidas reales

### 3.1 La máquina

* **Mac de este informe**: Apple M5, 10 núcleos, 24 GB, macOS 25.6.0 (Darwin), arm64,
  Python 3.14.10. Carga media 2,4–3,7 durante la medida (el banco la registra y marca
  `fiable: true`).
* **No medido aquí**: Windows y Linux. Sus presupuestos existen y su trabajo de CI está
  escrito (`.github/workflows/recursos.yml`, matriz macOS arm64 / macOS x64 / Linux x64 /
  Windows x64), pero los números de esas plataformas los dará el CI, no este documento.

### 3.2 Antes y después, en el mismo Mac y seguidas

La mejora aplicada en esta rama: `pypdf` (y con él `cryptography`, su backend Rust) se
importa cuando de verdad hay que leer un PDF, no al arrancar. Medido con el mismo banco, una
medida detrás de otra, con carga parecida:

| Medida | Antes | Después | Cambio |
| --- | --- | --- | --- |
| Arranque hasta `tools/list` | 276,0 ms | 245,9 ms | −10,9 % |
| Arranque hasta `initialize` | 272,6 ms | 242,8 ms | −10,9 % |
| Import del servidor (proceso aislado) | 283,1 ms | 225,2 ms | −20,5 % |
| **Memoria en reposo (RSS)** | **91,6 MB** | **80,5 MB** | **−12,1 %** |
| Pico del proceso | 91,7 MB | 80,3 MB | −12,4 % |
| Pico con descarga de 20 MB | 176,2 MB | 162,9 MB | −7,5 % |
| Dos clientes a la vez | 183,1 MB | 161,0 MB | −12,1 % |
| CPU en reposo | 0,0 % de un núcleo | 0,0 % | igual |
| p95 de consulta | 0,9 ms | 1,2 ms | ruido (escala sub-milisegundo) |
| Cierre (cerrar `stdin`) | 73,4 ms | 71,0 ms | igual |
| Módulos cargados | 801 | 713 | −88 |

Comprobado además en el proceso: `pypdf` presente antes, ausente después; `cryptography`
igual. Repetido con 12 procesos aislados (mediana): import 247,4 → 222,4 ms y pico
85,1 → 73,6 MB. Esa es la cifra que no se deja engañar por la carga de la máquina, porque el
pico de un proceso que nace y muere no se puede comprimir.

### 3.3 Reposo, arranque y árbol, en cifras absolutas (después)

* **Arranque**: 246 ms hasta tener las 100 herramientas listadas. Por debajo del segundo, con
  margen. Ojo: la **primera** ejecución con la caché de disco fría tarda ~1,8 s solo en
  importar; en un arranque normal, con el sistema ya caliente, son ~0,25 s.
* **CPU en reposo**: 0,0 % de un núcleo durante 60 s. El proceso está bloqueado leyendo la
  entrada estándar: no hay sondeo, ni cron, ni keepalive, ni daemon.
* **Procesos del árbol**: 1 (el propio servidor). Ningún Chromium, ninguna GUI, `playwright`
  no se importa.
* **Red no solicitada**: 0 conexiones registradas durante arranque y listado.
* **Cierre**: 71 ms, código 0, ningún huérfano.
* **Consultas con el Campus sintético**: p50 ~0,9 ms, p95 ~1,2 ms.
* **Descarga de 20 MB**: 71–258 ms según carga, con pico de 162,9 MB (el archivo entra en
  memoria porque hay que extraer su texto; el camino ya descarga en streaming con tope).
* **Token revocado**: 12–23 ms y error explícito, sin fuga de memoria entre llamadas.
* **Cancelación**: la petición cancelada no deja el servidor sordo; sigue contestando y con
  las 100 herramientas.
* **Dos clientes**: 161 MB en total (dos servidores, uno por cliente). Es el coste real de
  tener dos clientes abiertos a la vez.

### 3.4 De dónde salen los 80,5 MB

Medido importando por grupos, en un intérprete limpio, después del cambio:

| Grupo | RSS acumulado | Aporte |
| --- | --- | --- |
| Python vacío | 13,4 MB | 13,4 |
| + `httpx` (y `httpcore`) | 32,5 MB | 9,2 |
| + `bs4` (y `soupsieve`) | 34,8 MB | 2,3 |
| + SDK oficial (`mcp.server.fastmcp`: pydantic, pydantic-core, jsonschema, starlette, uvicorn) | 60,5 MB | 25,7 |
| + motor (`campus_usc_core`) | 68,2 MB | 7,7 |
| Sirviendo (esquemas de 100 herramientas, asignador) | ~80 MB | ~12 |

`pypdf` + `cryptography` eran 13,3 MB de ese total y ya no están al arrancar.

## 4. Objetivos: qué se cumple y qué no

| Objetivo aspiracional | Realidad | ¿Se cumple? |
| --- | --- | --- |
| Arranque < 1 s | 246 ms (≈1,8 s con caché de disco fría) | **sí**, en caliente |
| CPU ~0 en reposo | 0,0 % | **sí** |
| 0 Chromium/GUI en reposo | 1 proceso, sin navegador | **sí** |
| 0 red no solicitada al arrancar/listar | 0 conexiones | **sí** |
| RSS 30–60 MB en reposo | 80,5 MB | **no** |
| < 100 MB leyendo | 80,5 MB en reposo, 162,9 MB con un PDF de 20 MB | sí en reposo, no en descarga |

No se alcanza el objetivo de 30–60 MB, y no es por el código de este repositorio: el suelo
medido de las piezas es 68,2 MB antes de servir nada. De ese suelo, 25,7 MB son el **SDK
oficial de MCP** y 13,4 MB el propio intérprete. Para bajar de 60 MB habría que quitar el SDK
oficial o `pydantic`/`jsonschema`, y eso no es «ahorrar recursos»: es cambiar el contrato del
protocolo. Los cuellos, por orden de tamaño:

1. **SDK oficial (25,7 MB)**: pydantic-core y jsonschema. Vienen con la conformidad.
2. **Intérprete (13,4 MB)**: irreducible en Python.
3. **Sirviendo (≈12 MB)**: los esquemas de 100 herramientas y el asignador.
4. **httpx (9,2 MB)**: necesario para hablar con el Campus.
5. **Motor (7,7 MB)**: 24 000 líneas de lógica Moodle.

Un objetivo honesto para esta arquitectura es **~78 MB en reposo** y **< 100 MB leyendo sin
PDF**; el PDF grande es aparte, porque su texto hay que extraerlo en memoria. Si algún día
hace falta bajar de 60 MB de verdad, la conversación es sobre el punto 1, no sobre este
código.

## 5. Lo que no se mide, y por qué

* **PSS en macOS**: hace falta `task_for_pid` con privilegios. Se informa RSS y se dice.
* **PSS en Windows**: Windows no expone PSS. Se informa working set.
* **Cambios de contexto en macOS**: sin `powermetrics` (root). No disponibles.
* **Cambios de contexto en Windows**: no hay contador por proceso sin contadores de
  rendimiento. No disponibles.
* **Memoria en reposo con la máquina cargada**: no es fiable, y se marca. En este Mac, con
  carga 6, el **mismo** servidor dio 14,7 MB de mediana y 80,5 MB de máximo: macOS comprime
  y reclama las páginas de un proceso quieto. Por eso el informe lleva `entorno.carga_media` y
  `entorno.fiable`, y por eso la comparación antes/después de arriba se hizo con carga
  parecida y se apoya en el pico de un proceso corto, que no se puede comprimir.
* **Windows y Linux**: no medidos en esta sesión. Su CI está escrito y sus presupuestos son
  **primera calibración**, holgados a propósito (ver `LIMITES_POR_SISTEMA` en el banco), a la
  espera de que el CI dé números propios y se puedan apretar con datos.
* **La ruta de Windows del banco** (working set vía `Win32_Process`) no se ha ejecutado aquí:
  la ejecutará `windows-latest`. Hasta entonces es código sin probar, y así se declara.

## 6. Comparar entre sistemas: prohibido

RSS, working set y PSS no son la misma magnitud. `--comparar` devuelve código 2 y se niega si
los dos informes vienen de sistemas distintos, si son de niveles distintos, si exponen
distinto número de herramientas o si ejercitaron perfiles distintos. Es la misma regla que
impide presentar un piloto de cuatro herramientas contra las cien de aquí.

## 7. Alternativas, con lo que se sabe

Ninguna de estas se ha hecho; se documentan porque la decisión de no hacerlas también es un
resultado.

* **SDK oficial frente a una implementación ligera.** El suelo medido de motor + `httpx` +
  `bs4` + intérprete, sin SDK, es **32,6 MB**; un servidor JSON-RPC a mano ahorraría del orden
  de 25 MB y ~90 ms de arranque. Lo que se perdería: negociación de versión, cancelación,
  validación de los esquemas de 100 herramientas y el resto de conformidad que el SDK ya
  cumple. No se hace sin números de paridad, y por eso existe
  [PROTOCOLO-PARIDAD.md](PROTOCOLO-PARIDAD.md).
* **Python frente a Go o Rust.** Solo tendría sentido si el ahorro fuera real y medido en los
  tres sistemas. Rust tiene un piloto autorizado en `rust/pilot-core`; sus números llegarán
  por el mismo banco y el mismo perfil, y hasta entonces no hay comparación. En contra, de
  entrada: un binario hay que construirlo, firmarlo y distribuirlo por plataforma y
  arquitectura (macOS arm64/x64, Windows x64, Linux x64), mientras que el motor Python es el
  mismo archivo en los tres.
* **Swift.** Descartado como vía principal: sería exclusivo de macOS y dejaría fuera Windows y
  Linux, que son soporte obligatorio. Si algún día hay una app nativa de macOS, será una
  interfaz sobre este mismo motor, no un motor aparte.
* **GUI y dependencias portables.** El proceso MCP no abre ninguna ventana ni navegador: el
  login abre el Chrome/Edge/Brave que ya tenga la persona, y Playwright (~160 MB) es un extra
  opcional para equipos sin ninguno de los tres. En reposo, cero navegador.
* **Disco** (medido en este Mac, `.venv` completo con las cuatro piezas y sus dependencias):
  104 MB. Lo pesado: `cryptography` 11,3 MB, `pydantic-core` 4,7 MB, `pydantic` 3,9 MB,
  `pypdf` 3,9 MB, el motor 2,2 MB, `mcp` 1,9 MB. `pypdf` y `cryptography` siguen en disco
  aunque ya no se carguen al arrancar: son dependencia declarada del motor para extraer texto
  de PDF, y quitarlas del disco exigiría separarlas en un extra opcional, lo que rompería
  `read_course_resource` en una instalación normal.

## 8. Reproducirlo

```bash
# Todo, con la tabla legible (60 s de reposo)
python3 benchmarks/mcp_proceso.py

# Lo que se publica en CI: JSON y fallo si se sale de los topes de la plataforma
python3 benchmarks/mcp_proceso.py --reposo 30 --repeticiones 10 --check --json

# El coste de importar, que no se deja engañar por la carga de la máquina
python3 benchmarks/mcp_proceso.py --solo-importaciones 12

# Antes y después, dentro del mismo sistema
python3 benchmarks/mcp_proceso.py --etiqueta antes --json > antes.json
python3 benchmarks/mcp_proceso.py --etiqueta despues --json > despues.json
python3 benchmarks/mcp_proceso.py --comparar antes.json despues.json
```

Los límites están en el propio banco (`LIMITES_POR_SISTEMA`) y se pueden apretar por fichero
con `--presupuestos`. El CI de los tres sistemas está en
[`.github/workflows/recursos.yml`](../.github/workflows/recursos.yml) y publica el informe
JSON como artefacto, para que un antes/después se pueda hacer con datos y no con memoria.
