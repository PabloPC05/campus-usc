# Guía móvil: qué se puede hoy desde iPhone e iPad

Fecha de consulta de las fuentes: **15-12-2026**. Solo se afirma lo que está en la
documentación oficial enlazada; lo que no se ha podido probar aparece como **no probado**.

Este documento acompaña al paquete de ejemplo de [`paquete-demo/`](paquete-demo) y al
validador [`validar_paquete.py`](validar_paquete.py). No se ha desplegado ningún servidor,
no se ha conectado ninguna cuenta y no se ha enviado nada a ningún directorio.

## 1. Lo primero: qué no promete esta guía

- No promete que puedas añadir un MCP personalizado en ChatGPT desde el iPhone. La
  documentación de OpenAI describe el alta **en la web** y la limita, hoy, a determinados
  planes y cuentas; no describe el alta desde la app de iOS.
- No promete disponibilidad universal porque otro proyecto tenga un conector. Que
  **Badulaque** u otro proyecto publique uno no demuestra que la función exista en tu
  cuenta, tu plan, tu país o tu versión de la app. La disponibilidad se comprueba en la
  propia cuenta, no por analogía.
- No convierte el OAuth del conector en un permiso del Campus. El OAuth autentica al
  asistente contra **nuestro** servidor; no dice nada de la USC y no da acceso a Moodle.

## 2. Matriz de canales (iPhone/iPad)

| Canal | ¿Alta desde el móvil? | Requisitos documentados | Estado aquí |
|---|---|---|---|
| **Claude, conector personalizado remoto** | Uso del conector ya añadido en la app; el alta se hace en la página de conectores, cuyo flujo dentro de la app iOS no detalla la documentación | Plan Free (1 conector), Pro, Max, Ultra, Team o Enterprise; URL MCP remota | Documentado, **no probado** en dispositivo |
| **ChatGPT, MCP personalizado** | **No documentado**: el alta se describe en la web (`Plugins` → `+` → `Add custom MCP server`) | ChatGPT Business, Enterprise/Edu; permisos de admin/owner o «Create plugins with MCPs»; web | Documentado, **no probado** con cuenta real |
| **Exportación voluntaria** | Sí: compartes tus PDF con el asistente | Ninguno propio; límites de tamaño por app | Ya existe, sin código |
| **Web/PWA de consulta** | Sí, como app en la pantalla de inicio | Hosting estático | Fase 5; no lee la sesión del Campus |
| **Puente local** (`mcp-usc` en tu ordenador) | No sin ordenador encendido | Python en el equipo | Ya existe; canal secundario |
| **Cliente local iOS** | Sí, pero exige app/extensión y distribución | Apple Developer Program | Fuera de este encargo |

## 3. ChatGPT: el alta documentada, paso a paso

Fuente: [Add custom MCP server](https://developers.openai.com/api/docs/guides/custom-mcp-server)
y [Connecting custom MCP servers in ChatGPT](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt).

1. Entra en [chatgpt.com/plugins](https://chatgpt.com/plugins) **desde el navegador**.
2. Pulsa el botón **+** y elige **Add custom MCP server**.
3. Pon un nombre y, si quieres, una descripción.
4. En **Connection**, escribe la **Server URL** HTTPS o elige **Tunnel** (Secure MCP Tunnel).
5. Configura la autenticación: **OAuth**, **No authentication** u **OAuth or no authentication**.
6. Lee el aviso de riesgo y marca **I understand and want to continue**.
7. Pulsa **Create as a plugin**.

Límites que la propia documentación pone por escrito:

- **Protocolos**: SSE y *streaming HTTP*.
- **Disponibilidad**: «Custom MCP server connections and full MCP support are available for
  ChatGPT Business and Enterprise/Edu customers on ChatGPT web». Los permisos de espacio de
  trabajo, incluidas las restricciones de seguridad y Lockdown, se aplican también al alta.
- **Herramientas**: ChatGPT respeta `readOnlyHint`; una herramienta **sin** esa anotación se
  trata como escritura y pide confirmación. Las escrituras se confirman por defecto y se
  puede recordar la decisión durante una conversación.
- **Un MCP por plugin** en el envío al directorio; los cambios del servidor se recogen solos,
  pero los cambios de metadatos exigen un ZIP nuevo.

Para el móvil, la consecuencia práctica es incómoda y hay que decirla: **si el alta no está
en la app, el iPhone no sustituye al navegador en ese paso**. Lo que sí puede pasar es que,
una vez instalado el plugin en la cuenta, aparezca en las conversaciones; eso **no está
probado aquí** y no se presenta como hecho.

## 4. Claude: la vía que sí está pensada para el móvil

Fuente: [Get started with custom connectors using remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)
y [Use connectors](https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities).

- Los conectores personalizados remotos están disponibles en **Claude, Cowork y Claude
  Desktop** para planes **Free, Pro, Max, Ultra, Team y Enterprise**. Free está limitado a
  **un** conector personalizado.
- Alta (usuario individual): página de conectores → **+ Add** → **Add custom connector** →
  URL del servidor MCP remoto → elegir método de acceso: **OAuth**, **API key** o
  **No sign-in**.
- Si eliges OAuth, Claude ofrece **CIMD**, **DCR** o **tu propio cliente**. Con cliente
  propio, la URL de retorno que hay que registrar es
  `https://claude.ai/api/mcp/auth_callback`.
- En Team/Enterprise, un Owner o Primary Owner añade el conector en
  **Organization settings → Connectors → Add → Custom → Web**; después cada persona lo
  conecta con su propia cuenta.

Esto no demuestra que el flujo de alta funcione dentro de la app de iOS: la documentación
nombra «Claude» junto a Cowork y Desktop, y la guía se queda ahí. **No probado en un iPhone
real por este trabajo.**

## 5. ZIP y directorio: qué pide OpenAI si algún día se publica

Fuente: [Package your plugin](https://developers.openai.com/plugins/build/plugins),
[Upload and submit](https://developers.openai.com/plugins/deploy/submission) y
[MCP server review requirements](https://developers.openai.com/plugins/deploy/app-review).

- Un plugin portable lleva `plugin.json` en la raíz y, si incluye servidor, `mcp.json`; los
  esquemas son los de Agent Plugins 1.0 (`agent-plugins.org`).
- El envío es un **ZIP** subido en `platform.openai.com/plugins`, no un despliegue.
- Hace falta **identidad de desarrollador verificada** (individual o de empresa) y
  **verificación de dominio** del servidor.
- El ZIP **no puede llevar secretos** ni `.app.json` ni hooks de ciclo de vida; los secretos
  de OAuth se introducen en el panel, no en el paquete.
- Material de revisión: **5 casos positivos** y **3 negativos**, **vídeo** de demostración,
  notas de la versión y una **cuenta de prueba** dedicada que funcione sin MFA, sin códigos
  por correo o SMS y sin red privada.
- La revisión comprueba que las anotaciones (`readOnlyHint`, destructiva, mundo abierto)
  coinciden con el comportamiento real; una justificación no cambia la anotación.

El paquete de este repositorio es un **ejemplo local**: su URL es de `example.com`, no hay
servidor detrás y no se ha enviado a revisión.

## 6. Condiciones de revisión que hay que cumplir antes de publicar

Estas son las que se deducen de la documentación y de la hoja de ruta del proyecto. Ninguna
se ha ejecutado aquí.

1. **Autorización legítima del acceso**: para datos privados del Campus hace falta
   colaboración o API institucional; sin ella, el acceso remoto sigue bloqueado.
2. **Nada de custodiar sesiones**: ni cookies, ni contraseñas, ni tokens de Moodle en un
   servidor. La cabecera de sesión no se acepta como entrada.
3. **OAuth del conector separado del login**: el token es del servidor MCP, no de la USC.
4. **Minimización y privacidad**: solo los campos necesarios, sin identificadores internos
   ni telemetría, y una política de privacidad que los enumere.
5. **Revisión de seguridad independiente** antes de publicar o desplegar.
6. **Términos de plataforma**: cumplir las condiciones de OpenAI y Anthropic, incluidas las
   de terceros y las de publicación en directorios.
7. **Permisos y transparencia**: herramientas de solo lectura anotadas como tales,
   escrituras con confirmación humana explícita y mensajes claros sobre qué se envía al
   proveedor de IA.
8. **Coste y escala**: 0–5 EUR/mes como objetivo, sin contratar nada automáticamente.

## 7. Alternativas autorizadas si no hay acceso remoto

- **Claude con conector propio** (incluido Free con un conector) para datos públicos o para
  un puente que siga en tu equipo.
- **Exportación voluntaria**: descargar en Safari y compartir los ficheros con el asistente.
- **Web/PWA** de información pública, sin leer la sesión de `cv.usc.es`.
- **Puente local con túnel personal** (Secure MCP Tunnel o equivalente): el servidor sigue
  siendo tuyo y el ordenador tiene que estar encendido.
- **Cliente local iOS/iPadOS** (app o extensión de Safari) como respuesta a medio plazo, con
  su coste de distribución.
- **Colaboración institucional**: convenio o API oficial; es la única vía que puede
  desbloquear datos privados en un servicio remoto sin custodiar credenciales.

## 8. Lo que no se ha probado

- Alta real en ChatGPT, en ningún plan ni en la app de iOS.
- Alta real en Claude ni uso del conector desde un iPhone o iPad.
- Envío del ZIP al portal de OpenAI, verificación de dominio o revisión.
- Despliegue del servidor de ejemplo: no existe `mcp.example.com`.
- Disponibilidad por país, plan o tipo de cuenta: se comprueba en cada cuenta y cambia.
