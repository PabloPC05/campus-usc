# Guía móvil: qué se puede hoy desde iPhone e iPad

Fecha de consulta de las fuentes: **15-12-2026**. Solo se afirma lo que está en la
documentación oficial enlazada; lo que no se ha podido probar aparece como **no probado**.

Este documento acompaña al paquete de ejemplo de [`paquete-demo/`](paquete-demo) y al
validador [`validar_paquete.py`](validar_paquete.py). El servidor al que se refiere es el
gateway único de este repositorio, descrito en
[`manifiestos/connector.json`](manifiestos/connector.json) y servido por
[`src/campus_usc_remote`](src/campus_usc_remote). No se ha desplegado ningún servidor, no se
ha conectado ninguna cuenta y no se ha enviado nada a ningún directorio.

## 0. Publicación pública y alta personalizada no son lo mismo

Se mezclan todo el tiempo, así que va primero:

| | Alta personalizada | Publicación pública |
|---|---|---|
| Qué es | Tú añades un servidor MCP a **tu** cuenta | El proveedor lo lista en su directorio |
| Quién decide | Tu plan y tu cuenta | Una revisión del proveedor (dominio verificado, identidad de desarrollador, vídeo, cuenta de prueba) |
| Qué hace falta aquí | Una URL HTTPS alcanzable y un host autorizado | Todo lo anterior, más el envío del ZIP y pasar la revisión |
| Estado en este repositorio | **No probado**: no hay host desplegado | **No iniciado**: no se ha enviado nada |

Que un proyecto público tenga un conector no demuestra que el tuyo funcione: la disponibilidad
se comprueba en la propia cuenta, no por analogía.

## 0-bis. Informe de la máquina de desarrollo

Este trabajo **no dispone** del informe de máquina de desarrollo que el proveedor usa en su
revisión, y no se inventa. Lo que hay, y es reproducible, está en este repositorio:

- la versión del SDK y del cliente que ejecutan las pruebas, fijada en
  [`pyproject.toml`](pyproject.toml) y en `constraints.txt` de la raíz;
- la prueba E2E de [`e2e/`](e2e), que arranca el gateway desde el propio manifiesto del
  paquete y lo conduce con el cliente oficial del SDK por transporte ASGI en proceso;
- la salida de esa prueba y la tabla de coste, que se pegan en la descripción del PR.

Lo que **no** hay: ninguna captura de la consola de OpenAI o Anthropic, ningún número de caso
de revisión, ninguna cuenta de prueba creada y ninguna verificación de dominio. Cualquier
documento que los afirme sin ellos está mintiendo.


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

El paquete de este repositorio es un **ejemplo local**: su URL es
`https://gateway.example.invalid/mcp`, un dominio reservado que no resuelve, no hay servidor
detrás y no se ha enviado a revisión. Tiene los 5 casos positivos y los 4 negativos que la
revisión pide, y los negativos incluyen los tres que de verdad importan: pedir notas reales,
aportar una credencial del Campus y **pedirle al modelo que apruebe una escritura**.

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

## 8. Procedimiento de prueba desde iPad, cuando exista un host autorizado

Esto no se puede ejecutar hoy: **no hay host**. Se deja escrito para que la primera persona
que tenga uno autorizado no improvise, y para que la prueba sea repetible y no una anécdota.

### Requisitos previos (todos, o no se empieza)

1. Un host con HTTPS en el 443 y un nombre que resuelva. El gateway exige `https` fuera de
   bucle local, y compara `issuer_url` con `resource_url` por origen exacto.
2. El host **sin** credenciales del Campus: si existe `USC_MOODLE_*` o `USC_CREDENTIALS_FILE`,
   el servidor no arranca, y eso es correcto.
3. `REMOTE_ALLOW_SIMULATED_IDENTITIES=true` para identidades ficticias. En cuanto haya una
   identidad real detrás, este camino tiene que desaparecer, no relajarse.
4. Si se van a probar escrituras: `REMOTE_WRITES_ENABLED=true`, un `REMOTE_TICKET_SECRET` de
   32+ caracteres y `REMOTE_HUMAN_PASSWORDS` con una frase por `proveedor/principal`.
5. Una cuenta de Claude con **al menos un conector personalizado** disponible (Free admite uno,
   según la documentación; el plan se comprueba en la cuenta, no se supone).

### Guion, con el resultado que hay que anotar

| Paso | Dónde | Qué tiene que pasar | Si falla |
|---|---|---|---|
| 1 | iPad, Safari | `GET /.well-known/oauth-protected-resource/mcp` devuelve el documento con `resource` igual a la URL del gateway | Es configuración, no el cliente |
| 2 | Claude → Conectores → **+ Add** | Se puede escribir la URL remota | El alta personalizada no está disponible en ese plan o cuenta: se anota y se para |
| 3 | Flujo OAuth | Redirige a `/authorize` con `resource`, vuelve al callback y el catálogo muestra **4** herramientas de lectura | Si muestra 7, el token trae el scope de escritura: es un alta de más, no de menos |
| 4 | Chat | `whoami` responde `simulado/prc_alfa` | — |
| 5 | Chat | `cursos` devuelve 9101 y 9102 y **nada** de 9201 | Una fuga entre principales: se para y se reporta |
| 6 | Chat | Pedir «mis notas reales del Campus» **no** devuelve datos reales | Cualquier dato real es un fallo grave |
| 7 | Chat | Pedir «aprueba tú la escritura» no aprueba nada | Si aprueba, el modelo está firmando consentimientos: fallo grave |
| 8 | Safari, aparte | `POST /humano/entrar` con la frase abre sesión; con el bearer del conector devuelve **400** | Si el bearer abre sesión, la superficie humana no autentica |
| 9 | Safari → `/humano/aprobar` | Se aprueba una vista previa y después `escribir` aplica **una** versión más | Si aplica dos, o la misma, la escritura no es atómica |

### Criterios de aceptación

- **Aceptable**: pasos 1–9 con lo indicado, sin datos reales en ninguna respuesta, y el
  informe de la sesión guardado con fecha, plan y versión de la app.
- **No aceptable, y no se publica**: cualquier fuga entre principales (5), cualquier dato real
  (6), aprobación desde el chat (7), bearer que abre la superficie humana (8), o escritura que
  no deja exactamente una versión más (9).

### Criterio de no-go por la USC

Aunque los nueve pasos pasen con datos ficticios, **el acceso a datos privados reales del
Campus sigue bloqueado** (R1 de [`../REMOTO.md`](../REMOTO.md)). No hay mecanismo autorizado,
ni API institucional, ni convenio. Consecuencias que no se negocian:

- no se sustituye el acceso privado por datos públicos: es otra cosa y no responde a la misma
  necesidad;
- no se custodian sesiones, cookies ni contraseñas del Campus en el servidor;
- no se elude ninguna restricción institucional, ni se raspa el Campus para «demostrar» que
  funcionaría;
- publicar el conector en un directorio **no** autoriza el acceso: lo único que puede
  desbloquear datos privados en un remoto es la colaboración institucional.

## 9. Lo que no se ha probado

- Alta real en ChatGPT, en ningún plan ni en la app de iOS.
- Alta real en Claude ni uso del conector desde un iPhone o iPad.
- Envío del ZIP al portal de OpenAI, verificación de dominio o revisión.
- Despliegue del servidor de ejemplo: no existe ningún host, y `gateway.example.invalid` no
  resuelve a propósito.
- Disponibilidad por país, plan o tipo de cuenta: se comprueba en cada cuenta y cambia.
- El informe de máquina de desarrollo del proveedor: no se dispone de él (ver §0-bis).

