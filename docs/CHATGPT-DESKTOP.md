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
| `packaging/chatgpt/plataformas.json` | la tabla de destinos: 3 sistemas × 2 arquitecturas, con el intérprete de cada uno, y la entrada del motor alternativo. Es lo que se comparte con el paquete de Claude |
| `packaging/chatgpt/conformidad.py` | el contrato del motor, **ejecutable** contra cualquier implementación (nuestra o un binario nativo) |
| `packaging/chatgpt/pruebas/` | 74 pruebas `unittest`: 69 sin motor + 5 contra el motor real |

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

## Plataformas: el motor no es el cliente

Son dos cosas distintas y conviene no mezclarlas:

- **El motor MCP** (`mcp.json` + `runtime/`, y detrás `mcp-usc`) habla **stdio estándar**. No sabe
  ni le importa qué aplicación lo lanza: en las seis combinaciones se comporta igual.
- **El cliente** es la aplicación propietaria: su soporte, sus planes y sus límites son suyos y
  cambian sin avisarnos. Aquí se documentan, no se suponen.

La tabla es `packaging/chatgpt/plataformas.json`, y el validador la cruza con `mcp.json` (si
alguien cambia un intérprete en un sitio y no en el otro, sale en rojo):

| destino | sistema | intérprete | `mcp` | CI |
|---|---|---|---|---|
| `macos-arm64` | macOS 13+ (Apple Silicon) | `python3` | `mcp.json` | `macos-latest` |
| `macos-x64` | macOS 13+ (Intel) | `python3` | `mcp.json` | `macos-15-intel` |
| `windows-x64` | Windows 10+ | `py -3` | `mcp.windows.json` | `windows-latest` |
| `windows-arm64` | Windows 11 ARM64 | `py -3` | `mcp.windows.json` | `windows-11-arm` |
| `linux-x64` | Linux con Python 3.11+ | `python3` | `mcp.json` | `ubuntu-latest` |
| `linux-arm64` | Linux ARM64 con Python 3.11+ | `python3` | `mcp.json` | `ubuntu-24.04-arm` |

**Un solo artefacto para los seis.** Los dos `mcp.json` son el mismo ZIP: no hay un bundle por
arquitectura, porque el runtime es solo biblioteca estándar y usa el intérprete que la máquina ya
tiene. El paquete de Claude, en `packaging/claude`, elige lo contrario —un intérprete vendorizado
por destino, ~23 MB cada uno— porque su cliente no puede suponer que haya Python. Las dos
decisiones son correctas para clientes distintos; lo que se comparte es esta tabla: sistemas,
arquitecturas e intérprete del motor.

Windows ARM64 no es una suposición: `windows-11-arm` está en la matriz, y `py -3` lanza el Python
ARM64 que instale el usuario. Lo que **no** está verificado es que una app real lo cargue; ver la
tabla de abajo.

### Lo que el cliente ChatGPT soporta hoy, según su documentación

- **macOS y Windows**: la app de escritorio, con la pestaña Plugins.
- **Linux**: sí existe, **en preview**. Distribuciones soportadas: Ubuntu 24.04 y 26.04 LTS,
  Debian 13, Fedora 43 y 44, y Arch actualizado; **cada una con paquetes x64 y ARM64**, y la app
  se llama `chatgpt`. Otras distribuciones pueden funcionar, pero no están soportadas.
- Límites que la propia página de Linux dice: **Computer Use no está** en el preview, y Wayland
  nativo es experimental (usa XWayland si está).
- **Plugins**: las páginas de plugins dicen que los «Desktop only» se instalan desde la app de
  escritorio y solo se pueden mencionar en hilos locales. **Ninguna página que hayamos leído
  enseña a instalar un plugin en el Linux preview**, así que aquí no se promete: el motor
  funcionará en Linux con cualquier cliente que hable MCP por stdio, pero que la app de ChatGPT en
  Linux liste este paquete **no está comprobado**.
- **Planes y publicación**: publicar en el directorio universal exige ser **partner aprobado** de
  OpenAI y pasar revisión; publicar en un espacio de trabajo exige ser **admin** de ese espacio;
  las cuentas personales no publican en el directorio universal. Nada de esto se ha intentado.

## Instalación privada, paso a paso

Los pasos completos están en [`packaging/chatgpt/assets/INSTALACION.md`](../packaging/chatgpt/assets/INSTALACION.md)
y son los que devuelve `campus_plugin_instrucciones`. Resumen de lo que la documentación de
OpenAI describe para un catálogo local:

1. La carpeta del paquete se copia a `~/.codex/plugins/campus-usc/` (macOS:
   `Mayús+Comando+G`; Windows: `%USERPROFILE%\.codex\plugins`; Linux: `Ctrl+L` en el gestor de
   ficheros).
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

## Piloto de Rust: el contrato se hereda, la promesa no se toca

Pablo autorizó un piloto de Rust (`rust/pilot-core`). Lo que este paquete aporta al piloto no es
código: es el **contrato ejecutable** y la frontera de lo que puede cambiar.

`conformidad.py` prueba cualquier comando contra el protocolo, sin saber en qué lenguaje está
escrito:

```sh
python3 packaging/chatgpt/conformidad.py                        # nuestro runtime: 7/7
python3 packaging/chatgpt/conformidad.py --comando /ruta/al/binario
```

Exige `initialize` con su `id` y JSON-RPC 2.0, un `serverInfo.name`, `tools/list` con `name` e
`inputSchema` y sin nombres repetidos, una llamada que devuelva `content` o `isError`, **stdout
sin una sola línea que no sea protocolo**, cierre limpio con código 0 y ningún socket en reposo.
Y el comprobador tiene que demostrar que muerde: las pruebas incluyen un motor que ensucia stdout
y otro que no habla MCP, y los dos salen en rojo. Falla rápido: si el proceso muere sin contestar,
no espera el minuto de rigor.

**Lo que un binario nativo podría cambiar**: el requisito de Python 3.11+ en el ordenador. Es la
razón por la que el piloto tiene sentido, y no está probado.

**Lo que no cambia**, escrito también en `plataformas.json` para que no se olvide:

- el plugin sigue siendo **Desktop only**: se instala desde la app de escritorio;
- sigue haciendo falta el **catálogo** (marketplace): no hay instalación de carpeta ni de ZIP;
- publicar sigue exigiendo **partner aprobado** de OpenAI y pasar revisión;
- en Linux manda el **preview del cliente**, no el binario: que esa app liste plugins no está
  documentado;
- la sesión sigue siendo el **flujo oficial interactivo** del motor.

Rust no resuelve ninguna restricción de ChatGPT Desktop: solo cambiaría con qué está escrito el
servidor local. Si el piloto llega a algo, el paquete no cambia de forma —cambia el `command` de
`mcp.json`— y `conformidad.py` tiene que seguir en verde.

El binario **no viaja** en este paquete y el validador lo exige: `motor.alternativo` declara
comando, contrato y qué no cambia, y falla si el binario aparece dentro del ZIP. Un plan no es un
artefacto. `conformidad.py` sí viaja, a propósito: quien implemente el binario tiene que poder
comprobarse contra el paquete exacto que se instala.

## Coste en el ordenador: medido, no prometido

La prioridad de esta rama es que el paquete cueste lo mínimo. `packaging/chatgpt/medir.py` lo mide
y `--verificar` falla si algo se pasa de los umbrales:

| qué | valor medido | cómo |
|---|---|---|
| tamaño | **13 ficheros, 52 767 B** en el árbol, **54 235 B** en el ZIP | `medir.py` |
| latencia de `initialize` | **0,069 s** sin motor · **0,044 s** con motor de juguete · **0,246 s** con el motor real arrancándolo | `medir.py` |
| procesos | **1** hijo en reposo (el motor), ninguno al arrancar | `medir.py` + `test_eficiencia.py` |
| memoria | proxy **18,3 MiB**, motor falso 15,2 MiB, **motor real 75,6 MiB** | `ps` |
| CPU en reposo | **0,000 s en 3 s** | `ps` dos veces |
| red en reposo | **0 sockets** en proxy y motor | `lsof -a -p` |

Medido en macOS (CPython 3.15, Apple Silicon). En las otras cinco combinaciones la CI mide tamaño
y latencia; las columnas de proceso dicen `null` donde no hay `ps`/`lsof` (Windows), en vez de
inventar un cero.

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
- Comprimir el ZIP: **~25 KB menos** y perder el sha256 estable entre sistemas. El ZIP es de 54 KB.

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
| el paquete valida (36 comprobaciones, incluidas plataformas y motor alternativo) | **verificado** aquí |
| el ZIP es reproducible byte a byte | **verificado** aquí (`--verificar`) |
| 69 pruebas de protocolo con motor falso, sin red | **verificado** aquí |
| 5 pruebas de paridad contra el motor real del árbol (102 herramientas) | **verificado** aquí, en macOS |
| los seis destinos (macOS arm64/x64, Windows x64/ARM64, Linux x86_64/ARM64) en CI | workflow propio; **se ve en la PR** |
| que ChatGPT Desktop cargue el paquete y muestre las 102 herramientas | **no verificado**: no se ha instalado en ninguna cuenta ni app real |
| que la app de ChatGPT **en Linux** (preview) liste e instale plugins | **no verificado, y no lo dice su documentación**: el motor sí funciona en Linux por stdio, pero el cliente es otra cosa |
| que el piloto de Rust cumpla el contrato | **no verificado**: `rust/pilot-core` no tiene todavía código; el contrato y su prueba están listos para cuando lo tenga |
| que el catálogo personal (`~/.agents/plugins/marketplace.json`) funcione en la app | **documentado, no verificado**: la app no se ha tocado |
| que `mcp.windows.json` sea lo que la app lance en Windows | **documentado, no verificado**: el manifiesto canónico es uno; la variante es un recambio manual |
| que el acceso funcione contra la USC | **no probado**: sin cuenta real, por indicación expresa |

## Cómo se reproduce

```sh
python3 packaging/chatgpt/validar.py            # 29 comprobaciones; sale 1 si algo no cuadra
python3 packaging/chatgpt/validar.py --json

python3 -m unittest discover -s packaging/chatgpt/pruebas -t packaging/chatgpt/pruebas

python3 packaging/chatgpt/empaquetar.py --verificar
python3 packaging/chatgpt/conformidad.py                           # el contrato del motor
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
  `py -3` no existe en macOS ni en Linux. Linux usa el canónico, sin variante propia: `python3` es
  el nombre del intérprete en todas las distribuciones soportadas, sea x64 o ARM64. Se mantiene el canónico y una variante que solo cambia `command` y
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
