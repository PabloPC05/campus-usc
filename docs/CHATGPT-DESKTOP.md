# Paquete de ChatGPT Desktop: instalación privada, no publicación

Paquete local de ChatGPT Desktop para el Campus: manifiesto portable (`plugin.json`), servidor
MCP por stdio (`mcp.json`), runtime autocontenido y dos skills. Este documento separa lo que
**se puede instalar hoy en un ordenador**, lo que **está publicado** (nada) y lo que **no está
verificado**. Vive sobre `stabilize/core-integration` (#34, `d2c5867`), no sobre `main`.

## Qué hay

| fichero | qué es |
|---|---|
| `packaging/chatgpt/plugin.json` | manifiesto portable, esquema Agent Plugins 1.0.0; versión 0.11.0 como el resto del proyecto |
| `packaging/chatgpt/mcp.json` | servidor `stdio`: `python3 ${PLUGIN_ROOT}/runtime/arranque.py`, `cwd` `${PLUGIN_ROOT}` |
| `packaging/chatgpt/mcp.windows.json` | la misma entrada con `py -3`: en Windows el intérprete no se llama `python3` |
| `packaging/chatgpt/runtime/` | el runtime: `arranque.py`, `proxy.py`, `motor.py`. Solo biblioteca estándar |
| `packaging/chatgpt/skills/` | `campus` (trabajo) y `configuracion` (onboarding, la declare `onboardingSkill`) |
| `packaging/chatgpt/assets/INSTALACION.md` | los pasos gráficos que devuelve la herramienta `campus_plugin_instrucciones` |
| `packaging/chatgpt/assets/marketplace-personal.json` | catálogo listo para copiar como `~/.agents/plugins/marketplace.json` |
| `packaging/chatgpt/validar.py` | 29 comprobaciones sobre el paquete |
| `packaging/chatgpt/empaquetar.py` | ZIP determinista (dos builds, los mismos bytes) |
| `packaging/chatgpt/pruebas/` | 55 pruebas `unittest`: 50 sintéticas + 5 contra el motor real |

## Lo que el runtime es y lo que no

El paquete **no reimplementa** la superficie del servidor MCP: arranca el motor local
(`mcp-usc`, el que instala `instalar.py`) y reenvía sus mensajes. Después le añade dos
herramientas propias:

| herramienta | qué hace |
|---|---|
| `campus_plugin_estado` | si el motor está, su versión, y si no está, el motivo |
| `campus_plugin_instrucciones` | los pasos gráficos del paquete, sin secretos |

Por eso la paridad se mide, no se promete: con el motor del árbol, `tools/list` devuelve las
**100 del motor más las 2 propias** (lo comprueba `pruebas/test_motor_real.py`). Si el motor no
está, el paquete sigue cargando, `initialize` responde y cualquier llamada al motor devuelve un
error estructurado (`motor_no_disponible`) en vez de una traza.

El runtime no abre sockets, no importa nada fuera de la biblioteca estándar y no lee
credenciales: el acceso es el flujo oficial del motor, en el navegador del estudiante.

## Instalación privada, paso a paso

Los pasos completos están en [`packaging/chatgpt/assets/INSTALACION.md`](../packaging/chatgpt/assets/INSTALACION.md)
y son los que devuelve `campus_plugin_instrucciones`. Resumen de lo que la documentación de
OpenAI describe para un catálogo local:

1. La carpeta del paquete se copia a `~/.codex/plugins/campus-usc/` (macOS:
   `Mayús+Comando+G`; Windows: `%USERPROFILE%\.codex\plugins`).
2. El catálogo personal va en `~/.agents/plugins/marketplace.json`, con
   `source.path` = `./.codex/plugins/campus-usc`.
3. Se reinicia ChatGPT Desktop.
4. Pestaña **Plugins**, fuente del catálogo personal, ficha de **Campus USC**, botón **+**.
5. En un chat nuevo, `@` y elegir el plugin.

La variante de repositorio (`.agents/plugins/marketplace.json` + `plugins/campus-usc`, con
`source.path` = `./plugins/campus-usc`) es la misma mecánica dentro de un repositorio; sirve para
probar el paquete sin tocar la carpeta personal.

## ¿Se puede instalar una carpeta o un ZIP sin terminal?

**No hay instalación de carpeta ni de ZIP en la app.** Es la comprobación central de este
trabajo, y el resultado es negativo:

| camino | ¿existe? | fuente |
|---|---|---|
| Selector de carpeta o «arrastra el ZIP aquí» en ChatGPT Desktop | **no** está documentado | `deploy/connect-chatgpt`, `codex/plugins`: instalar es **+** sobre una entrada de catálogo |
| Instalar con **Upload ZIP** | sí, pero **solo** en el portal de envío (`platform.openai.com/plugins`), para publicar | `deploy/desktop-only` |
| Catálogo local (repo o personal) | sí, y es el único camino privado documentado | `build/plugins` |
| Publicar en espacio de trabajo | sí, y **solo** un admin del espacio; no sirve para una cuenta personal | `build/plugins` |

Lo que sí se puede hacer sin terminal, y es lo que documenta `INSTALACION.md`: copiar la carpeta
y el catálogo con Finder/Explorador y reiniciar la app. Son tres operaciones gráficas, no un
instalador de doble clic, y hacen falta las dos carpetas ocultas (`.codex`, `.agents`). El ZIP del
paquete (`empaquetar.py`) **no** es un instalador: existe para entregar todo en un fichero y para
que un envío futuro lleve exactamente lo validado.

El paso que hoy no es gráfico es el acceso: `campus login` abre la ventana oficial del proyecto y
se lanza desde una terminal una vez por sesión caducada. El paquete no pide contraseñas, no
exporta cookies y no elude MFA.

## Publicación: otra cosa, y no está pedida

Publicar un plugin con servidor MCP local es un camino distinto, con sus propios requisitos, y
este trabajo no lo recorre:

- La documentación marca estos plugins como **Desktop only** y limita los envíos con MCP local a
  **partners aprobados** por OpenAI: hay que pedir la allowlist de la organización que envía.
- El envío se hace en el portal, con **Upload ZIP**, más verificación de identidad de
  desarrollador o empresa, y pasa por revisión.
- Una cuenta personal no publica en el directorio universal; publicar en un espacio de trabajo
  exige ser admin de ese espacio.

Conclusión honesta: **este paquete se instala en local y no está publicado en ninguna parte**. No
se ha abierto el portal, no se ha enviado nada y no hay release. Si algún día se publica, el
manifiesto ya cumple la forma portable, pero eso no es compatibilidad probada.

## Coste en el ordenador: medido, no prometido

La prioridad de esta rama es que el paquete cueste lo mínimo. `packaging/chatgpt/medir.py` lo mide
y `--verificar` falla si algo se pasa de los umbrales:

| qué | valor medido | cómo |
|---|---|---|
| tamaño | **11 ficheros, 35 357 B** en el árbol, **36 613 B** en el ZIP | `medir.py` |
| latencia de `initialize` | **0,069 s** sin motor · **0,044 s** con motor de juguete · **0,246 s** con el motor real arrancándolo | `medir.py` |
| procesos | **1** hijo en reposo (el motor), ninguno al arrancar | `medir.py` + `test_eficiencia.py` |
| memoria | proxy **18,3 MiB**, motor falso 15,2 MiB, **motor real 75,6 MiB** | `ps` |
| CPU en reposo | **0,000 s en 3 s** | `ps` dos veces |
| red en reposo | **0 sockets** en proxy y motor | `lsof -a -p` |

Medido en macOS (CPython 3.15, Apple Silicon). En Windows la CI da el tamaño y la latencia; las
columnas de proceso dicen `null` donde no hay `ps`/`lsof`, en vez de inventar un cero.

### Qué se quita para abaratarlo

- **Sin daemon, sin Electron, sin navegador propio, sin Chromium.** No hay nada que instalar ni
  que mantener vivo: el paquete es una carpeta de 35 KB y el Python que ya está en el ordenador.
  El acceso abre el navegador del estudiante una vez, y no deja nada corriendo.
- **Sin sondeo al arrancar.** Antes se lanzaba `python -c "import mcp_usc"` para saber si el motor
  existía: un proceso por sesión, para nada. Ahora el arranque del motor *es* la comprobación, y
  se hace cuando llega el primer mensaje que lo necesita. `test_eficiencia.py` lo vigila con un
  motor de juguete que deja marca al importarse, y comprueba primero que el detector funciona.
- **Sin reintentos.** Un motor que no arranca no se reintenta en cada mensaje: cinco llamadas con
  el motor ausente son un intento, no cinco.
- **Sin polling.** En reposo, el proxy está bloqueado leyendo una tubería; no hay temporizadores,
  ni hilos despiertos, ni refresco. De ahí los 0,000 s de CPU.

### Lo que se midió y **no** se cambió

- `python -S` en el arranque: **112 KiB menos** (18 480 → 18 368 KiB). Ruido a cambio de una
  línea más rara en `mcp.json`; descartado con el número delante.
- Quitar `pathlib` y `dataclasses` del proxy: **0,75 MiB menos** de 18,3 MiB (4 %). Descartado por
  legibilidad; `subprocess`, `threading` y `queue` (2,1 MiB) sí se quedan, porque son el diseño.
- Comprimir el ZIP: **20 KB menos** y perder el sha256 estable entre sistemas. El ZIP es de 36 KB.

### El coste que no es de este paquete

El motor real ocupa **75,6 MiB** frente a los 18,3 MiB del proxy: cuatro quintos del total son
`mcp-usc` (httpx, pydantic y el esquema de 100 herramientas), que es código de #34 y no se toca
aquí. Ese es el presupuesto que le toca a `desktop/low-resource`, y estos números son el punto de
partida para medirlo. Quien prefiera ahorrarse el proxy tiene la salida documentada: apuntar
`mcp.json` directamente a `python3 -m mcp_usc serve`, a cambio de perder las dos herramientas
propias (`campus_plugin_estado`, `campus_plugin_instrucciones`) y los errores estructurados. No es
el camino por defecto, y por eso el paquete que se valida sigue siendo el del proxy.

## Qué está verificado y qué no

| afirmación | estado |
|---|---|
| el paquete valida (29 comprobaciones) en macOS | **verificado** aquí |
| el ZIP es reproducible byte a byte | **verificado** aquí (`--verificar`) |
| 50 pruebas de protocolo con motor falso, sin red | **verificado** aquí |
| 5 pruebas de paridad contra el motor real del árbol (102 herramientas) | **verificado** aquí, en macOS |
| lo mismo en Windows y en macOS en CI | workflow propio; **se ve en la PR** |
| que ChatGPT Desktop cargue el paquete y muestre las 102 herramientas | **no verificado**: no se ha instalado en ninguna cuenta ni app real |
| que el catálogo personal (`~/.agents/plugins/marketplace.json`) funcione en la app | **documentado, no verificado**: la app no se ha tocado |
| que `mcp.windows.json` sea lo que la app lance en Windows | **documentado, no verificado**: el manifiesto canónico es uno; la variante es un recambio manual |
| que el acceso funcione contra la USC | **no probado**: sin cuenta real, por indicación expresa |

## Cómo se reproduce

```sh
python3 packaging/chatgpt/validar.py            # 29 comprobaciones; sale 1 si algo no cuadra
python3 packaging/chatgpt/validar.py --json

python3 -m unittest discover -s packaging/chatgpt/pruebas -t packaging/chatgpt/pruebas

python3 packaging/chatgpt/empaquetar.py --verificar
python3 packaging/chatgpt/medir.py --verificar                      # coste en el ordenador
CAMPUS_USC_MOTOR=<venv del motor> python3 packaging/chatgpt/medir.py --verificar --motor-real
```

Y con el motor del árbol delante, que es lo que hace CI:

```sh
uv venv /tmp/campus-venv --python 3.12
VIRTUAL_ENV=/tmp/campus-venv uv pip install -c constraints.txt -e ./core -e ./mcp
CAMPUS_USC_MOTOR=/tmp/campus-venv/bin/python \
  python3 -m unittest discover -s packaging/chatgpt/pruebas -t packaging/chatgpt/pruebas
```

Sin `CAMPUS_USC_MOTOR`, las cinco pruebas de paridad se saltan con el motivo escrito; no fallan.

## Decisiones y límites

- **Python 3.11+ en el ordenador.** El runtime es autocontenido en el sentido de que no descarga
  nada, pero necesita un intérprete; es el mismo requisito que el CLI del proyecto. No se
  empaqueta un intérprete porque eso sería un binario por plataforma que no se puede construir ni
  verificar aquí.
- **Dos `mcp.json`.** El esquema admite un `command` por servidor; `python3` no existe en Windows y
  `py -3` no existe en macOS. Se mantiene el canónico y una variante que solo cambia `command` y
  `args` (el validador exige que sea exactamente eso, y que el último argumento sea el mismo).
- **Sin `extensions.com.openai.auth`.** La autenticación de un servidor local no se declara en el
  manifiesto: la documentación exime a los servidores desktop-only de los requisitos de OAuth de
  envío, y el acceso lo resuelve el motor.
- **Sin iconos.** `composerIcon` y `logo` son opcionales y aquí no hay arte del proyecto: mejor
  omitirlos que inventar un PNG.
- **`requires_local_executor` no se pone.** Ese campo marca plugins *sin* MCP que necesitan
  ejecución local; este paquete trae servidor local, que ya lo marca.
- **Las pruebas son `unittest`, no `pytest`.** El paquete tiene que poder probarse con el Python
  que haya, sin instalar nada: `python3 -m unittest` y listo. `pytest` también las recoge.
