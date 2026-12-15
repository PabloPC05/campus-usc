# Conector remoto de Claude: el Campus desde el iPhone y el iPad

Fase 7 de [`ROADMAP.md`](ROADMAP.md), con la prioridad que Pablo fijó el 15-12-2026: **iPhone e
iPad primero**, sin ordenador encendido ni terminal. Este documento es la vía de Claude —qué
permite hoy su documentación oficial, qué contiene el paquete de ejemplo de `remote/claude/` y
qué queda bloqueado—. El estudio de arquitectura y la comparación con un servicio multiusuario
están en `MCP_REMOTO.md` (PR #16); aquí no se repiten. Esto **no despliega nada**, no contrata
nada, no publica ningún conector y no accede al Campus real: ni sesiones, ni contraseñas, ni
cookies, ni datos de estudiantes.

## 1. Qué se puede hoy, según la documentación oficial (consultada el 15-12-2026)

Los conectores personalizados con MCP remoto están disponibles en Claude, Cowork y Claude
Desktop para los planes **Free, Pro, Max, Ultra, Team y Enterprise**; en Free están limitados a
**un conector** ([artículo oficial](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)).
Ese límite es de producto, no nuestro: quien pruebe esto en Free se queda con un único conector
y tendrá que elegir entre el Campus y cualquier otro.

| Dato | Valor documentado |
|---|---|
| Dónde funcionan | claude.ai, app de escritorio, **app móvil** (solo conectores remotos), Claude Code y Cowork ([docs](https://claude.com/docs/connectors/getting-started.md)) |
| Red | HTTPS en el puerto **443**, alcanzable desde la nube de Anthropic; la conexión **no** sale del dispositivo ([artículo](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)) |
| Direcciones de origen | `160.79.104.0/21` y `153.61.208.0/20` para conectores ([IP de Anthropic](https://platform.claude.com/docs/en/api/ip-addresses)) |
| Autenticación | OAuth 2.0 (CIMD, DCR o cliente propio), clave estática en cabecera, o sin inicio de sesión ([autenticación](https://claude.com/docs/connectors/building/authentication.md)) |
| Alta | «Add custom connector» con la URL exacta; en Team y Enterprise la añade un Owner ([alta por URL](https://claude.com/docs/connectors/custom/add-unlisted.md)) |

Sobre el móvil hay un matiz que conviene no maquillar: **instalar conectores desde la app es
beta**; la documentación de soporte dice que «Claude Desktop y la web siguen siendo la vía
principal para los conectores personalizados»
([artículo](https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities)).
En la práctica, el alta reproducible desde iPhone o iPad es **claude.ai en Safari**, que es la
web oficial en ese dispositivo; una vez añadido, el conector se enciende por conversación desde
cualquier app. Ese es el camino que describe el apartado 3.

Y lo que este documento **no** dice: el OAuth del conector no autoriza Moodle. Claude se
autentica contra el servidor que sirve los datos, no contra `cv.usc.es`; ninguna pantalla de
consentimiento de Anthropic concede acceso al Campus de nadie.

## 2. El paquete de ejemplo

Cuatro piezas, todas nuevas y ninguna conectada a la CLI ni a `mcp-usc serve`:

| Fichero | Qué es |
|---|---|
| [`mcp/src/mcp_usc/claude_connector.py`](mcp/src/mcp_usc/claude_connector.py) | Servidor de ejemplo: OAuth sintético sobre el SDK `mcp` y tres herramientas ficticias |
| [`remote/claude/connector.json`](remote/claude/connector.json) | Manifiesto del conector: URL, metadatos, OAuth, herramientas, límites y coste |
| [`remote/claude/desktop-mcpb.example.json`](remote/claude/desktop-mcpb.example.json) | Manifiesto MCPB de escritorio, **secundario** y sin empaquetar |
| [`mcp/tests/test_claude_connector.py`](mcp/tests/test_claude_connector.py) | Pruebas del flujo OAuth, de la superficie de solo lectura y de los manifiestos |

El servidor **no reimplementa el motor ni el protocolo**: el almacén de clientes, códigos y
tokens es lo único propio (unas 120 líneas), y los metadatos, el registro, PKCE, la rotación y
el `401` con puntero al documento del recurso los pone el SDK. En modo `engine` publica
`http_app.build_http_server(allow_writes=False)`, es decir, la misma superficie de solo lectura
que ya sirve `mcp-usc serve`, para comprobar que las escrituras y los `preview_*` no viajan.

Reproducirlo en local (no sale de la máquina, no hay cuenta ni túnel):

```bash
uv venv && uv pip install -e ./core -e ./mcp
.venv/bin/python -m mcp_usc.claude_connector --port 8765
```

Deja el recurso en `http://127.0.0.1:8765/mcp`, los metadatos en
`http://127.0.0.1:8765/.well-known/oauth-protected-resource/mcp` y el servidor de autorización
en `http://127.0.0.1:8765/.well-known/oauth-authorization-server`. El consentimiento es
automático porque no hay cuenta que autorizar: es lo que este ejemplo **no** debe llevar a
producción.

Pruebas (lo que sí está medido):

```bash
cd mcp && ../.venv/bin/python -m pytest tests/test_claude_connector.py
```

Cubren: `resource` idéntico a la URL del MCP, `authorization_servers` con el emisor, metadatos
con `registration_endpoint` y `code_challenge_methods_supported: ["S256"]`, `401` con
`resource_metadata` y sin ecos de token, registro que **rechaza** cualquier `redirect_uri` que
no sea `https://claude.ai/api/mcp/auth_callback` o loopback, clientes siempre públicos (sin
`client_secret`), PKCE obligatorio, código de un solo uso, `code_verifier` incorrecto sin token,
refresh que rota y deja de valer el anterior, revocación que corta el acceso, token emitido para
otro recurso que no abre `/mcp`, herramientas con `title` y `readOnlyHint`, nombres que no
chocan con las del motor, y manifiestos sin secretos, sin URL publicada y coherentes con lo que
el servidor sirve de verdad.

Lo que el paquete **no** incluye a propósito: un túnel. Abrir un túnel público desde un test o
un script es publicar, y publicar es una decisión (ver apartado 10).

## 3. Alta desde Safari en iPhone o iPad

Requisitos reales, no negociables: el servidor tiene que estar en una URL **HTTPS del puerto
443** y ser alcanzable desde las direcciones de Anthropic. Un `127.0.0.1` no vale, ni desde el
móvil ni desde la web, porque quien conecta es la nube de Anthropic, no tu red.

1. Abre `https://claude.ai` en **Safari** en el iPhone o iPad e inicia sesión.
2. Entra en **Ajustes → Conectores** (la página es `https://claude.ai/customize/connectors`) y
   pulsa **Add** → **Add custom connector**.
3. Pega la URL exacta del proveedor, incluida la ruta (`https://<host>/mcp`) y pulsa
   **Continue**. No añadas puerto: el 443 va implícito.
4. Revisa el nombre y el método de acceso: con este paquete debe quedar en **OAuth**. Claude
   detecta la configuración leyendo los metadatos; si te ofrece CIMD, DCR o cliente propio, el
   ejemplo funciona con **DCR** (registro automático).
5. Autoriza. En un servicio real aquí se ve la pantalla del proveedor; en el ejemplo sintético
   no hay pantalla porque no hay cuenta.
6. En cada conversación, abre **+ → Conectores** y enciende el conector. Para quitarlo, abre su
   menú de tres puntos en la lista de conectores y elige **Remove**.

En Team y Enterprise el conector lo añade un Owner en **Organization settings → Connectors** y
cada miembro se conecta después con su cuenta. Recuerda el límite de Free: **un conector**.

## 4. OAuth que Claude exige, punto por punto

Esto es lo que el SDK monta y las pruebas verifican; los enlaces son la fuente de cada
requisito ([autenticación](https://claude.com/docs/connectors/building/authentication.md)).

- **Documento del recurso (RFC 9728)** con `resource` **idéntico** a la URL que el usuario
  escribió, incluida la ruta.
- **`401` con puntero**: `WWW-Authenticate: Bearer resource_metadata="…"`. Sin él, Claude
  sondea `/.well-known/oauth-protected-resource/<ruta>` y luego la raíz.
- **Metadatos del servidor de autorización** (RFC 8414) en `/.well-known/oauth-authorization-server`,
  con `code_challenge_methods_supported: ["S256"]` y `registration_endpoint`.
- **PKCE S256 obligatorio** en cada petición de autorización.
- **Registro dinámico** (RFC 7591) en `/register` con JSON; el token, en cambio, se pide
  `application/x-www-form-urlencoded`.
- **Callback exacta** `https://claude.ai/api/mcp/auth_callback` para claude.ai, escritorio,
  móvil y Cowork, y **loopback** `http://localhost` o `http://127.0.0.1` con cualquier puerto
  para Claude Code. El ejemplo acepta exactamente eso y nada más.
- **Refresh con rotación**: Claude renueva de forma reactiva ante un `401` y hasta cinco minutos
  antes de caducar; el token viejo tiene que dejar de valer en la misma respuesta.
- **Presupuesto de tiempo**: 10 s para descubrimiento, registro y token; 30 s para el refresh.
- **`offline_access`** solo se pide si el servidor lo anuncia; este ejemplo emite refresh
  siempre y no lo anuncia, así que el resultado es el mismo sin depender de ese scope.
- **Resource/Audience (RFC 8707)**: un token emitido para otro recurso no abre `/mcp`; con el
  SDK se activa con `validate_token_resource=True`, que es lo que hace el ejemplo.

## 5. Directorio público de conectores

Publicar en el directorio es otro trabajo, con sus requisitos
([envío](https://claude.com/docs/connectors/building/submission.md),
[criterios de revisión](https://claude.com/docs/connectors/building/review-criteria.md)):

- servidor **remoto** por HTTPS; el portal pide la URL y rechaza los locales sueltos;
- **OAuth 2.0** si hay cuentas, o sin autenticación si los datos son públicos;
- cada herramienta con `title` y `readOnlyHint` o `destructiveHint`;
- herramientas de lectura y escritura **separadas** (nada de un `api_request` con `method`),
  nombres de 64 caracteres o menos y descripciones que no manden a Claude cómo comportarse;
- probado antes a mano en Claude, y materiales de la ficha: documentación, privacidad, soporte,
  icono;
- puede enviar **cualquier plan de pago**; en Free no.

El directorio ya no acepta servidores locales empaquetados como MCPB: para distribuir uno local
hay que meterlo en un plugin ([MCPB](https://claude.com/docs/connectors/building/mcpb.md)). Eso
deja al MCPB como canal secundario de escritorio, que es como lo trata este paquete.

**Estado real: no hay ningún conector publicado ni enviado.** Enviar exige cuenta de pago y un
host con URL estable; ninguna de las dos cosas está contratada.

## 6. Coste: el objetivo de 5 EUR al mes

El paquete de ejemplo cuesta **0 EUR**: no hay host, ni dominio, ni cuenta de terceros. Para un
despliegue real, el objetivo sigue siendo 0–5 EUR/mes y no una promesa de tarifa:

- hosting estático o *serverless* en su tramo gratuito para los datos públicos;
- Workers Paid solo si se justifica con medidas (CPU, solicitudes, tráfico), no por intuición;
- nada de inferencia a cargo del mantenedor: la paga y la ejecuta el asistente del alumno;
- Apple Developer Program (99 USD/año) solo si algún día hay app o extensión nativa validada.

No se contrata nada en este PR. Tampoco se asume que una aplicación ASGI de Python funcione sin
adaptación en un runtime de *workers*: si el host elegido no ejecuta Python, hay que medir antes
de prometer.

## 7. Coordinación con ChatGPT y con la web

- **ChatGPT**: los servidores MCP personalizados están disponibles para **Business y
  Enterprise/Edu en la web**; los añade un administrador o propietario, con endpoint HTTPS
  público (o túnel) y, si hay OAuth, **refresh tokens**
  ([ayuda de OpenAI](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)).
  No hay que prometer lo mismo que en Claude: ni Free, ni Plus, ni móvil están documentados.
- **Contrato común**: la URL, la ruta `/mcp`, los metadatos y el scope viven en
  [`remote/claude/connector.json`](remote/claude/connector.json). La rama de ChatGPT y la web
  deben **copiar** de ahí, no inventar otra URL. Cuando exista despliegue, se rellena
  `public_url` y ese valor es el único publicado; hoy es `null`.
- **Web de presentación** (fase 5, PR #19): no puede anunciar un conector que no existe. Su
  enlace tiene que salir de `public_url`, y mientras sea `null` solo puede documentar el alta
  con un conector propio.
- **MCPB de escritorio**: canal secundario. Su manifiesto de ejemplo
  ([`remote/claude/desktop-mcpb.example.json`](remote/claude/desktop-mcpb.example.json)) lanza
  el servidor local por stdio, no habla con la nube y no se empaqueta ni se firma aquí; el
  detalle de viabilidad vive en la fase 4 (PR #17).

## 8. Seguridad y límites de este trabajo

- No se piden ni se aceptan contraseñas, cookies o sesiones del Campus; el servidor no tiene
  ninguna ruta para ellas.
- El consentimiento sintético existe solo en el ejemplo; un servicio real necesita una persona
  autorizando su propia cuenta.
- Los datos son ficticios y lo dicen en cada respuesta (`synthetic: true`, `source_url` de
  `example.invalid`). En modo `engine` solo se publica la superficie de lectura del motor.
- El acceso real sigue **bloqueado** hasta demostrar autorización legítima y pasar revisión de
  seguridad: sin colaboración institucional, un servidor nuestro no puede leer el Campus de un
  alumno.

## 9. Lo que no se ha probado

- **No se ha probado con una cuenta de Claude**: no hay ninguna, así que el alta descrita en el
  apartado 3 es documentación oficial, no una medición.
- **No hay despliegue**: ni host, ni túnel, ni URL pública; `public_url` es `null` y las URL del
  manifiesto son de ejemplo (`example.invalid`).
- **El alta en la app móvil es beta** según soporte; no se ha verificado en un iPhone real.
- **No se ha hablado con el servidor de autorización de Claude** ni con su registro: el flujo se
  prueba contra el cliente de pruebas del SDK, que no es Claude.
- **Coste en Workers, CPU y latencia de un host real**: sin medir.
- **Revisión legal** de servir datos públicos de `usc.gal` desde un tercero: pendiente.
- Los límites de planes, el límite de un conector en Free y la disponibilidad de ChatGPT por
  países pueden cambiar: lo escrito vale para la fecha de consulta.

## 10. Lo que necesita una decisión

1. **¿Se publica un host?** Es lo único que convierte este paquete en algo que un iPhone puede
   usar. Cuesta 0–5 EUR/mes y exige elegir *runtime* (Python o reescritura para *workers*).
2. **¿Se sirve solo lo ficticio o también datos públicos de `usc.gal`?** Lo segundo necesita
   revisión legal y de atribución.
3. **¿Se pregunta a la USC** por una API o un servicio web? Sin eso no habrá datos privados en
   el móvil, por diseño.
4. **¿Se envía al directorio?** Requiere plan de pago y URL estable; hoy no hay ninguna.
5. **¿Qué se le promete a ChatGPT?** Nada hasta que exista el host y se confirme el plan.

## Referencias

Todas consultadas el 15-12-2026:

- Conectores personalizados con MCP remoto: <https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp>
- Uso de conectores (incluida la beta de instalación en móvil): <https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities>
- Alta de un conector que no está en el directorio: <https://claude.com/docs/connectors/custom/add-unlisted.md>
- Autenticación de conectores (OAuth, callback, PKCE, refresh, tiempos): <https://claude.com/docs/connectors/building/authentication.md>
- Envío al directorio: <https://claude.com/docs/connectors/building/submission.md>
- Criterios de revisión: <https://claude.com/docs/connectors/building/review-criteria.md>
- MCPB y su papel secundario: <https://claude.com/docs/connectors/building/mcpb.md>
- Direcciones IP de Anthropic: <https://platform.claude.com/docs/en/api/ip-addresses>
- Servidores MCP personalizados en ChatGPT: <https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt>
