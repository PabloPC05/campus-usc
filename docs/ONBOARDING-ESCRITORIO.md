# Onboarding gráfico local: arquitectura, contrato y límites

Una sola ventana para los dos asistentes de escritorio, en los tres sistemas. El orden de los
intentos de acceso lo decide `campus_usc_core.auth_flow` (PR #20, en
`stabilize/core-integration`); la pantalla que lo cuenta es `campus_usc_core.onboarding`,
recuperada del prototipo `prototipos/sesion` de #17. Nada de esto se ha publicado, empaquetado,
firmado ni desplegado, y ninguna prueba habla con el Campus real.

## 1. Tres capas, una sola lógica

| Capa | Dónde | Qué hace |
|---|---|---|
| motor local MCP | `mcp/src/mcp_usc` (stdio estándar) | habla MCP con Claude/ChatGPT; no sabe que existe una ventana |
| contrato del acceso | `core/src/campus_usc_core/auth_flow.py` | orden de intentos, métodos, códigos de fallo, generación de sesión |
| presentador + controlador | `core/src/campus_usc_core/onboarding/{presenter,controller}.py` | qué se dice, qué hace cada botón, qué es un estado; sin E/S y sin widgets |
| UI | `desktop/qt/app.py` | una implementación Qt para macOS, Windows y Linux |
| frontera opcional | `core/src/campus_usc_core/onboarding/engine.py` | el mismo controlador por líneas JSON, para una cáscara que no sea Python |

El soporte del **motor MCP** y el de **cada cliente propietario** son cosas distintas y así se
documentan: el motor se prueba con `pytest mcp/` en los tres sistemas y no depende de la UI; el
cliente se registra con la ventana (`campus-usc-acceso`) y su empaquetado es otra conversación.
La UI nunca importa FastMCP, y el servidor MCP nunca importa Qt.

La frontera JSON (`engine.py`) existe para que una cáscara nativa futura no copie la lógica:
órdenes `state`, `check_session`, `log_in`, `reconnect`, `log_out`, `install_browser`, `cancel`
y `quit`, con una respuesta `state` por orden y líneas `status` mientras corre. SIGINT es
«cancelar», no «matar». Está probada de las dos formas: en proceso y como subproceso real.

## 2. Por qué Qt y no tres implementaciones nativas

Se midió antes de decidir. macOS, Apple Silicon, ventana con datos ficticios, mismo equipo:

| Toolkit | Arranque | RSS en reposo | Hijos en reposo | Dependencia extra | Accesibilidad | Veredicto |
|---|---|---|---|---|---|---|
| **Qt 6 (PySide6)** | 123 ms | 96 MB | 0 | ~340 MB instalado | VoiceOver / UI Automation / AT-SPI | **elegido** |
| Tk (stdlib) | n/d (sin medida fiable de arranque) | 126–129 MB | 0 | 0 MB | sin árbol accesible real (VoiceOver/AT-SPI) | respaldo sin instalación |
| AppKit (Swift) | 75 ms | 48–52 MB | 0 | 0 MB, pero solo macOS | VoiceOver nativo | descartado: exige WinUI + GTK |
| GTK 4 (PyGObject) | no medido | no medido | — | grande | buena en Linux, mala en macOS/Windows | descartado: empaquetado |
| Electron / webview | ~300 MB, 1–3 s | >150 MB | varios | enorme | depende del webview | descartado por encargo |

Lo que decide no es el arranque: es que **Qt es el único toolkit asequible con árbol de
accesibilidad real en los tres sistemas** y Wayland nativo, sin webview. Su coste —unos 340 MB
instalados, un extra opcional del paquete de escritorio— es el precio de tener una sola ventana
accesible; el servidor MCP y el CLI no lo pagan.

Tk se queda como **respaldo sin instalar nada**: si Qt no está, `campus-usc-acceso` ofrece la
ventana Tk, que dice lo mismo con peor accesibilidad. No se presenta como equivalente, y la
documentación lo dice. El experimento AppKit se conserva en `desktop/appkit-experimento/` con
sus números y su `README`, marcado como no empaquetado.

## 3. Plataformas

| Sistema | Ventana | Notas |
|---|---|---|
| macOS 13+ | Qt 6 (Cocoa) | claro/oscuro y tamaño de texto del sistema; VoiceOver |
| Windows 10/11 | Qt 6 (sin QtWidgets propios de Fluent: se usa el tema nativo de Qt) | UI Automation; Credential Manager para el secreto |
| Linux con GNOME/KDE | Qt 6, `xcb` o Wayland nativo | Fusion + paleta del esquema en vigor |
| Linux sin pantalla | **no hay login gráfico** | mensaje claro, código 3, no se abre navegador |

La UI no se inventa convenciones: en macOS y Windows deja el estilo nativo de Qt (que sigue
claro/oscuro, acento y contraste del sistema); en Linux, donde no hay un único tema,
`Fusion` + paleta según `styleHints().colorScheme()`. En los tres casos los controles son
`QPushButton`, `QLabel` y `QFrame`: nada dibujado a mano.

## 4. Estados y dos conexiones independientes

Estados del Campus: `disconnected`, `connecting`, `connected`, `expired`, `reconnecting`,
`error`. Cada uno tiene su fila, su color semántico y su acción inequívoca:

| Estado | Acción principal | Nota |
|---|---|---|
| sin conexión | Entrar en el Campus | la primera vez siempre abre la ventana oficial |
| conectando | ninguna (Cancelar) | una sola acción primaria nunca convive con «en curso» |
| conectado | Hecho (cierra la ventana) | la sesión ya está en el llavero |
| caducada | Entrar en el Campus | además «Probar la cuenta recordada» (sin ventana) |
| reconectando | ninguna (Cancelar) | solo el paso silencioso, nunca abre navegador |
| error | Entrar en el Campus | con el código y qué hacer |

**Correo de la USC**: es una conexión **independiente y opcional**, con dueño distinto (el
asistente de correo). Esta ventana la muestra como fila propia con su estado (`unavailable`,
`connected`, `expired`, `error`) y **no tiene botón que la conecte**: no pide su contraseña, no
la guarda y no la exporta. `Onboarding.set_email_state()` es el punto donde el agente de correo
publicará su estado; el contrato está en §8 y no bloquea el Campus: un fallo de correo no toca
la sesión del Campus, y al revés.

## 5. Secretos, por sistema, con fallo cerrado

| Sistema | Dónde va | Cómo |
|---|---|---|
| macOS | Llavero (Keychain) | `keyring`, servicio `mcp-usc`, entrada `moodle-session` |
| Windows | Credential Manager (DPAPI) | `keyring.backends.Windows` |
| Linux | Secret Service (GNOME Keyring / KWallet) | `keyring.backends.SecretService` |

La distribución de escritorio arranca con `USC_CREDENTIALS_KEYRING=required`: si no hay
llavero utilizable, o si la única copia está en un archivo privado, `CredentialStore` lanza
`KeyringUnavailable` (`code = "keyring_unavailable"`), **no lee ni escribe el archivo** y la
ventana lo cuenta. No hay vuelta atrás silenciosa a texto claro en esta distribución. El CLI
conserva su comportamiento anterior (archivo 0600 en carpeta 0700) porque ahí sí hay un caso
legítimo: un servidor sin llavero.

La contraseña y el MFA se escriben **solo** en la web oficial de la USC, en el perfil aislado
del navegador de acceso. No hay campo de contraseña, no se pegan cookies, no se leen las
cookies de Safari/Chrome personales salvo opt-in explícito y `CAMPUS_SIN_SAFARI=1` sigue
mandando. «Cerrar la sesión de este equipo» borra la credencial, mueve la generación y olvida
el perfil del navegador.

## 6. Eficiencia: lo medido

Medido con `desktop/measure.py` (ventana con datos ficticios, sin red, sin llavero):

| Medida | Qt (lo que se empaqueta) | Tk (respaldo) | AppKit (experimento) |
|---|---|---|---|
| Arranque hasta ventana | 123 ms | no medido | 75 ms |
| RSS en reposo | 96 MB | 126–129 MB | 48–52 MB |
| Procesos hijos en reposo | 0 | 0 | 0 |
| Temporizadores en reposo | 0 | 0 (solo durante una acción) | 0 |

Cómo se cumple el resto del encargo:

- **Solo bajo acción explícita**: la ventana la abre la persona; el servidor MCP no la lanza,
  ni `tools/list`, ni una lectura de recurso, ni un prompt.
- **Sin tray, sin menubar extra, sin daemon**: no hay proceso residente, ni icono, ni servicio.
- **Sin webview**: controles nativos de Qt.
- **Sin polling ni animaciones continuas**: no hay bucle de estado. El único movimiento es la
  barra indeterminada mientras hay una orden en curso, y el spinner de Tk equivalente.
- **Sin renovación artificial**: no hay temporizador que renueve la sesión; reconectar es un
  botón. `check_session` se ejecuta **una vez** al abrir y solo si hay sesión guardada.
- **Cierre al terminar el login**: al conectar, la ventana se cierra y el navegador aislado se
  cierra con ella; no queda nada abierto vigilando una sesión ya guardada.

## 7. Contrato de lanzamiento (los dos empaquetados)

Los dos —bundle de Claude Desktop (MCPB) y paquete de ChatGPT Desktop— lanzan **el mismo
ejecutable**. Cambian el icono y el texto del instalador; no la ventana, ni los textos, ni
dónde se guarda la sesión.

| Punto | Contrato |
|---|---|
| ejecutable | `<runtime>/bin/campus-usc-acceso` (POSIX) o `<runtime>\Scripts\campus-usc-acceso.exe`; equivale a `<runtime>/bin/python -m campus_usc_core.onboarding` |
| ruta | absoluta, dentro del runtime empaquetado: las apps gráficas no heredan el `PATH` |
| cuándo | solo cuando la persona abre la app; nunca el servidor MCP, nunca `tools/list`, nunca una lectura o un prompt |
| argumentos | ninguno obligatorio; `--check` para el instalador; `--minutes N` (1–120) opcional |
| entorno | el empaquetado fija `USC_CREDENTIALS_KEYRING=required`; respeta `CAMPUS_SIN_SAFARI=1`; no pasa cookies, tokens ni contraseñas |
| servidor MCP | aparte y en solo lectura: `mcp-usc serve --solo-lectura` |
| escrituras | apagadas por defecto; activarlas es un cambio aparte, revisado, no un clic aquí |
| cierre | cerrar la ventana no cierra la sesión; «Cerrar la sesión de este equipo» sí |

`campus-usc-acceso --check` responde una línea JSON sin abrir ventana, sin red y sin secretos:
`launcher`, `version`, `display`, `keyring` (`required`/`auto`), `writes_enabled` (siempre
`false` aquí) y `capabilities` (lo que devuelve `auth_flow.capabilities()`).

Códigos de salida: `0` ventana cerrada sin un intento en marcha; `2` cerrada con un intento en
marcha (no se guardó nada); `3` no hay ventana posible (sin Qt/Tk o sin pantalla).

## 8. Correo USC: contrato con el agente de correo

Esta ventana **no** implementa el correo. Lo que necesita del agente que lo haga:

- un estado por conexión (`unavailable`, `connected`, `expired`, `error`) que la ventana pueda
  pintar con `Onboarding.set_email_state()`;
- ninguna credencial de correo en esta ventana, ni en su configuración, ni en variables de
  entorno que el empaquetado escriba;
- su propio consentimiento y su propio llavero; cerrar la sesión del Campus no toca el correo,
  y cerrar el correo no toca el Campus;
- si el agente no está instalado, la fila dice «No configurado (opcional)» y nada más.

No hay acoplamiento de código todavía: el contrato es la fila y el método. Cuando el agente
exista, se conecta ahí sin tocar `auth_flow`.

## 9. Accesibilidad: qué se prueba

`python desktop/qt/app.py --self-test` (sin pantalla, `QT_QPA_PLATFORM=offscreen`) compila la
ventana para los cinco estados y comprueba, con aserciones, no a ojo:

- todo botón tiene nombre accesible y texto, y no hay botones duplicados;
- cada conexión es un elemento con nombre completo («Campus Virtual: Conectado · Ada Lovelace»)
  y descripción, y hay al menos dos;
- hay **exactamente una** acción principal por estado, y ninguna mientras hay un intento en
  marcha (la primaria es la que responde a Return);
- ningún `QFrame` con contenido queda sin nombre (los separadores son decoración y no cuentan).

Además, por construcción: Return activa la acción principal (`setDefault`), Escape está asociado
a Cancelar mientras hay una orden, Tab recorre los controles en orden de diseño, y el foco
inicial es la acción principal. El informe sale en JSON con `checks` y `failures`, y el código
de salida es 1 si algo falla.

Lo que **no** está probado: un lector de pantalla real (VoiceOver, NVDA, Orca) leyendo la
ventana, y el aspecto en GNOME/KDE reales. El árbol accesible y las etiquetas sí.

## 10. Pruebas reproducibles

```sh
.venv/bin/python -m pytest tests -q                       # CLI, motor, onboarding (incluye motor JSON)
(cd mcp && ../.venv/bin/python -m pytest -q)              # servidor MCP, solo lectura incluido
(cd modulos/horarios && ../../.venv/bin/python -m pytest -q)
.venv/bin/python -m ruff check core/src mcp/src mcp/tests src tests modulos instalar.py ci benchmarks desktop
QT_QPA_PLATFORM=offscreen .venv/bin/python desktop/qt/app.py --self-test
QT_QPA_PLATFORM=offscreen .venv/bin/python desktop/qt/app.py --snapshot docs/capturas
.venv/bin/python desktop/measure.py
```

`tests/test_onboarding_presenter.py` fija las palabras y las decisiones (un fallo solo propone
descargar si es `no_browser`; sin pantalla no se ofrece nada; Safari solo con permiso; pegar una
sesión no se ofrece; el resumen no copia secretos). `test_onboarding_controller.py` fija los
estados, la cancelación cooperativa, el llavero obligatorio y que las escrituras se leen, no se
activan. `test_onboarding_engine.py` fija el protocolo JSON, incluido el subproceso real y el
«ocupado» sin segunda escalera. `test_onboarding_launcher.py` fija `--check`, los códigos de
salida y que importar el paquete no arrastra Tk.

Capturas con datos ficticios, generadas desde la ventana real (no son mockups):
[`docs/capturas/`](capturas) — cinco estados, claro y oscuro.

## 11. Concurrencia: dos asistentes a la vez

Claude Desktop y ChatGPT Desktop pueden tener el servidor local abierto a la vez, y el CLI
puede correr en otra ventana. Eso hacía dos cosas mal; ahora hay un cerrojo de fichero entre
procesos (`campus_usc_core.filelock`, sin `fcntl` ni `msvcrt`):

1. `store.publish` validaba y luego escribía: entre las dos cosas cabía un cierre de sesión y la
   carpeta de la cuenta nacía después. Ahora valida y escribe dentro del mismo cerrojo, y
   `learn_identity`/`forget_identity` lo toman también.
2. El historial de «qué cambió» se leía y se reescribía sin cerrojo, y dos instancias perdían
   una actualización. Ahora `store.update` y `change_history.save` hacen leer-modificar-escribir
   dentro del cerrojo y vuelven a validar antes de escribir.

Lo que **sigue** sin cubrir: el cerrojo es de esta máquina y este usuario (dos ordenadores no se
coordinan, por diseño); un proceso que muere con el cerrojo lo deja tomado hasta el tiempo de
gracia (30 s) y mientras tanto se falla cerrado (no se escribe); el llavero no tiene transacción
portable, así que lo serializado es el archivo privado y el estado, no el llavero.

## 12. Lo que no se ha verificado

- **Windows y Linux de verdad**: aquí solo hay macOS. La ventana Qt, el autotest y las capturas
  están escritos para funcionar sin pantalla y se ejecutan en la matriz de CI (`ubuntu`,
  `windows`, `macos`), pero **no se ha visto a mano** en ninguno de los dos.
- **Wayland real** (GNOME/KDE): Qt lo soporta; no se ha ejecutado en una sesión Wayland.
- **Lector de pantalla real**: no se ha probado VoiceOver/NVDA/Orca; se prueban etiquetas y
  roles del árbol accesible.
- **Ningún empaquetado**: no hay MCPB, ni paquete de ChatGPT, ni firma, ni notarización, ni
  instalador. Lo de arriba es el contrato que deben cumplir.
- **Nada del Campus real**: ni sesión, ni llavero, ni MFA, ni red. Ni una petición.
- **El correo USC**: no implementado aquí; solo el contrato de estado con su agente.
