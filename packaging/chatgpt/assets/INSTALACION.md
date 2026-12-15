# Instalar Campus USC en ChatGPT Desktop

Esta es la copia que devuelve la herramienta `campus_plugin_instrucciones`. Son pasos de ratón:
no hay que instalar el paquete con la terminal. Lo que **sí** pide terminal es el motor del
Campus y el acceso, y se explica en el paso 5.

## Antes de empezar

| hace falta | por qué |
|---|---|
| la app **ChatGPT Desktop** | el paquete ejecuta un programa local; en la web no funciona |
| macOS 13+, Windows 10+ o el **Linux en preview** (Ubuntu 24.04/26.04 LTS, Debian 13, Fedora 43/44, Arch actualizado; x64 y ARM64) | es lo que la app soporta hoy, según su propia página de Linux |
| Python 3.11 o superior | es el intérprete que arranca el servidor del paquete |
| el motor del proyecto instalado (`campus-usc`) | el paquete no trae datos: reenvía las herramientas del motor |
| la carpeta `campus-usc` del paquete | la que contiene `plugin.json` y `mcp.json` |

Si falta el motor, el paquete se instala igual y lo dice al preguntarle; no finge tener datos.

## 1. Ver las carpetas ocultas

- **macOS**: en el Finder, `Mayús + Comando + .` (punto). Vuelve a pulsarlo al terminar.
- **Windows**: en el Explorador, pestaña **Vista** → **Elementos ocultos**.
- **Linux**: en el gestor de ficheros, `Ctrl + H`. La app se abre con `chatgpt` o desde el menú de
  aplicaciones; si no la tienes, su página oficial tiene el `.deb`, el `.rpm` y el script de Arch.

## 2. Copiar el paquete

- **macOS**: `Mayús + Comando + G`, escribe `~/.codex/plugins` y pulsa **Ir**. Si la carpeta no
  existe, créala ahí mismo (**Archivo → Nueva carpeta**, nombre `plugins` dentro de `.codex`; si
  tampoco existe `.codex`, créala igual). Arrastra dentro la carpeta `campus-usc`.
- **Windows**: en la barra de direcciones del Explorador escribe `%USERPROFILE%\.codex\plugins` y
  pulsa **Entrar**. Copia ahí la carpeta `campus-usc`.
- **Linux**: en el gestor de ficheros pulsa `Ctrl + L` y escribe `~/.codex/plugins`, o `~` y luego
  entra en `.codex/plugins` (crea las carpetas que falten). Copia ahí la carpeta `campus-usc`.

Debe quedar así:

```
~/.codex/plugins/campus-usc/plugin.json
~/.codex/plugins/campus-usc/mcp.json
~/.codex/plugins/campus-usc/runtime/arranque.py
```

## 3. Publicar el catálogo

La app no lee carpetas sueltas: lee un **catálogo** (marketplace) que apunta a la carpeta. El
paquete trae uno listo en `assets/marketplace-personal.json`.

1. En el Finder o el Explorador, abre tu carpeta personal y entra en `.agents` (créala si no
   está) y luego en `plugins` (créala también si no está).
2. Copia ahí `marketplace-personal.json` y **renómbralo a** `marketplace.json`.
3. Ese fichero apunta a `./.codex/plugins/campus-usc`, que es la carpeta del paso 2.

Si ya tenías un `marketplace.json`, no lo sobrescribas: añade a su lista `plugins` el objeto que
está dentro de `marketplace-personal.json`.

## 4. Reiniciar la app e instalar

1. Cierra ChatGPT Desktop por completo (**ChatGPT → Salir** en macOS; **Cerrar ventana** con la
   cruz no basta en Windows: usa **Salir** del menú de la bandeja) y vuelve a abrirlo.
2. Abre la pestaña **Plugins**.
3. En el selector de fuentes elige el catálogo personal. **Campus USC** aparece ahí.
4. Abre su ficha y pulsa **+** para instalarlo.

## 5. Abrir la sesión del Campus

La sesión no se abre desde el chat: la contraseña y el MFA se escriben en la ventana oficial del
proyecto, nunca en ChatGPT. En una terminal:

```
campus login
```

Se abre una ventana de navegador; ahí se escriben las credenciales. La sesión queda guardada por
el motor, así que este paso se repite solo cuando caduque.

## 6. Comprobar

En un chat **nuevo**, escribe `@`, elige **Campus USC** y pregunta: «¿qué tengo esta semana en el
Campus?». Si el plugin responde sin llamar a ninguna herramienta, mira `campus_plugin_estado`: el
motor no está disponible y el motivo lo dice.

## Lo que este documento no promete

- **No hay instalación de ZIP ni selector de carpeta** en la app. El ZIP del paquete existe para
  otro camino (el portal de envío de plugins), no para instalar en el ordenador.
- **No hay doble clic.** Son los pasos del catálogo, con nombres de botones, pero son seis.
- **No está en el directorio público de plugins.** Los servidores MCP locales solo se publican
  como *Desktop only* y con aprobación previa de OpenAI; este paquete es de instalación privada.
- **No funciona en la web ni en hilos en la nube**: necesita el ordenador del estudiante.
