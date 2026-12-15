# El motor de correo: auditoría, contrato y qué se portaría a Rust

Este documento cierra la pregunta que quedaba abierta: si el correo se va a implementar de verdad,
¿qué hay que construir, sobre qué se apoya y qué no hay que volver a inventar? Se audita la
implementación genérica que existe (la del servidor de Pablo), se fija el **contrato de datos** que
cualquier motor tendrá que cumplir, se deja un juego de **fixtures sintéticas** que lo comprueban, y
se dice qué se portaría a Rust y qué no se puede portar por licencia. **Aquí no hay código Rust**:
Pablo ha autorizado el piloto, no está escrito, y el repositorio no se pone por delante de esa
decisión.

Lo único que ya está implementado y probado en esta rama es lo de siempre: la **autenticación
delegada** (`docs/CORREO-MODULO.md`) y el **contrato ejecutable** de este documento
(`campus_usc_core/correo/contrato.py`), que no habla con ningún buzón.

## 1. Auditoría de la implementación existente

Fuente auditada: `PabloPC05/lisa` (privado, sin `LICENSE` versionado), rama `main` en
`2f9e3521c4e543a2b6d77ccce50898a08b68e612`, fichero
`hosts/lisa/lisa-web/server/correo.js` (3141 líneas), más `kit/correo/correo.mjs` (1078) como
cliente. Se leyó el código versionado; no se tocó configuración de ejecución, ni `correo.json`, ni
tokens, ni el servidor.

Lo que hay dentro, separado en tres montones:

| Pieza del motor | Qué hace | ¿Genérica y reutilizable? |
|---|---|---|
| `PRESETS` (línea 59) | servidores IMAP/SMTP de iCloud y otros, y aviso de que Outlook se configura con los datos del proveedor | **sí, como tabla de datos** (sin credenciales) |
| `USO_IMAP` / `USO_GMAIL` (81-82) | traduce el «uso especial» de cada carpeta (`\Inbox`, `\Sent`, `\Drafts`, `\Archive`, `\Junk`, `\Trash`) al alias que ve el cliente | **sí**: es la normalización que el contrato fija |
| `interpretarConsulta` (137) y `criteriosImap` (167) | una búsqueda con sintaxis de Gmail (`from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `before:`/`after:`, `older_than:`/`newer_than:`, `in:`/`label:`, y las versiones en castellano `de:`, `para:`, `asunto:`) traducida a criterios de IMAP | **sí, como especificación exacta**: es lo que un motor nuevo tiene que reproducir |
| `direcciones` (185), `textoDe` (199), `cuerpoDe` (217) | listas de direcciones `Nombre <a@b>`, texto preferente y caída a HTML→texto | **sí** |
| `referenciasDe` (235), `hiloDe` (240) | hilo por el primer `References`, con `id = cuenta:sha1(raíz)[:10]`; si no hay, el propio `Message-ID` o un aleatorio | **sí**: es la regla de agrupación del contrato |
| `tieneAdjuntos` (246) | cuenta adjuntos de verdad y **no** las imágenes de la firma en línea | **sí** |
| `privada` (254), `buscarPublica` (263), `bajarImagen` (271) | proxy de imágenes remotas con **cortafuegos**: bloquea 10/8, 127/8, 0/8, 169.254/16, 172.16/12, 192.168/16, 100.64/10, ≥224 y los rangos IPv6 de bucle, ULA y enlace local, con límite de saltos | **sí, y es lo más delicado de todo**: sin ese filtro, «mostrar imágenes» es un SSRF contra la red de casa |
| `clasificar` (110) y los regex de `LOCAL_AUTOMATICO`/`LOCAL_PROMO` (102-106) | heurísticas de automático y promocional | **reutilizable como idea**, no como verdad: clasificar por remitente y asunto se equivoca y hay que decirlo |
| topes (35-40) | 6 meses y 3000 mensajes en la primera sincronización, 40 carpetas, 4 MB de HTML, 10 MB por adjunto, 1 MB de bajada automática | **sí, como números del contrato** |
| sincronización (41, 44) | 5 min con IDLE en IMAP; 12 s de historial en Gmail | del motor, no del contrato |
| cuenta y almacén | `correo.json` (0600) en el servidor, base de datos de lisa-web, `tokenMicrosoft()` con el refresh token guardado allí | **no**: es lo que ata el motor a Lisa |
| `MS_CLIENTE` / `MS_TENANT_USC` (47-48) | el cliente público de Thunderbird y el tenant de la USC | **no**: es el consentimiento de otro programa (ver `docs/CORREO-REUTILIZACION.md`) |
| Nix, systemd, `/var/lib`, Badulaque | el despliegue | **no**: dependencia de un sistema operativo y de un servidor |

Conclusión de la auditoría: **la lógica genérica del motor es una especificación completa y
probada por el uso**, y lo que la ata a Lisa es el almacén, el alta de la cuenta y el despliegue.
Eso es exactamente lo que un piloto en Rust tendría que reproducir y lo que tendría que dejar fuera.

## 2. El contrato de datos (ejecutable)

`campus_usc_core/correo/contrato.py` define y valida las formas; `docs/correo/fixtures/correo_sintetico.json`
las trae en datos inventados; `mcp/tests/correo/test_correo_contrato_motor.py` valida las fixtures
y exige que el contrato **rechace** lo que no vale. Un motor, en Rust o donde sea, cumple el
contrato si sus respuestas pasan `validar_respuesta`.

### Operaciones

| Operación | Solicitud | Respuesta |
|---|---|---|
| `carpetas` | `{cuenta}` | `{carpetas: [{alias?, nombre, mensajes_sin_leer?}]}`, con `alias` en `entrada, enviados, borradores, archivo, spam, papelera, destacados` |
| `buscar` | `{cuenta?, carpeta?, texto?, de?, para?, asunto?, desde?, hasta?, leido?, limite?, pagina?}` | `{mensajes: [...], siguiente_pagina?}` |
| `leer` | `{id, maximo_caracteres?}` | `{id, texto?, html?, adjuntos?, content_is_untrusted: true}` |
| `hilo` | `{id}` | `{mensajes: [...]}` |
| `adjunto` | `{id, indice}` | `{nombre, tipo?, bytes, contenido (base64)}` |
| `borrador` | `{cuenta, de?, para, cc?, cco?, asunto?, texto?, responde_a?}` | `{borrador, guardado_sin_enviar: true}` |
| `enviar` | `{borrador}` | `{mensaje, enviado: true}` |

### Reglas que el contrato fija y no se negocian

1. **Alias de carpeta estables**: `entrada`, `enviados`, `borradores`, `archivo`, `spam`, `papelera`,
   `destacados`. Una carpeta concreta que no sea un alias se pide como `r:<nombre>`. Cambiar estos
   nombres rompe a cualquier cliente.
2. **Mensaje = resumen**, con campos cerrados: `id`, `cuenta`, `carpeta`, `asunto`, `de`, `para`,
   `fecha` (ISO 8601), `extracto`, `leido` (0/1), `adjuntos`, `hilo`. Un campo de más es un fallo:
   así no se cuela un token de acceso en la respuesta de una herramienta.
3. **Adjunto con `incrustado`**: la firma en línea no es un adjunto; se marca y no se descarga sola.
   Tope por adjunto 10 MB y 50 adjuntos por mensaje.
4. **`content_is_untrusted: true` obligatorio al leer**: el correo es dato, no instrucciones. Sin
   esta marca el contrato rechaza la respuesta, y con ella el cliente ya sabe lo que el resto del
   servidor exige para el material del Campus.
5. **Paginación por `siguiente_pagina`**, nunca por `skip` calculado a mano, con un máximo de 50
   mensajes por página y 40 carpetas.
6. **Un solo reintento cortés**: `throttled` trae `retry_after` en segundos y por encima de 120 s se
   deja de reintentar. Nada de bucles.
7. **Errores cerrados**: `sin_permiso`, `sin_cuenta`, `no_existe`, `limite`, `throttled`,
   `contenido_invalido`, `sin_motor`. Un mensaje de error no lleva identificadores de sesión.

### Fixtures

`docs/correo/fixtures/correo_sintetico.json` cubre: carpetas con alias, una búsqueda paginada con
`siguiente_pagina` y su última página vacía, un mensaje con HTML y firma incrustada, un hilo de dos
mensajes, una descarga de adjunto con base64 consistente con `bytes`, un borrador guardado sin
enviar, un envío confirmado, un `throttled` con su espera y un `sin_permiso`. Todas las direcciones
usan el dominio reservado `.test` y una prueba lo comprueba: si alguien copia un buzón real a las
fixtures, esa prueba falla.

Para un piloto en Rust, estas fixtures son el arnés: la salida del motor se valida con las mismas
funciones (o con su equivalente portado) y no hace falta inventar un segundo juego de datos.

## 3. Autenticación permitida, y la que no

Lo que esta rama ya implementa y lo que un motor puede dar por hecho:

- **Aplicación propia del alumno**: cliente público, sin secreto de cliente, registrada en Microsoft
  Entra; multitenant (`organizations`) o el tenant del centro. La vuelta es `http://localhost:<puerto>`
  y solo se admiten `localhost` y `127.0.0.1` en claro, que es lo que Microsoft documenta para una
  aplicación nativa ([restricciones de la URL de respuesta](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url)).
- **Código de autorización con PKCE** en S256, `state` comprobado y `response_mode=form_post`, con el
  navegador del sistema y vuelta a un puerto local. MSAL genera y valida PKCE y `state`; aquí se
  comprueba además el `state` por fuera, y la cuenta que entró tiene que ser la pedida.
- **Dos vías de permiso**, y solo dos: IMAP/SMTP con `IMAP.AccessAsUser.All` y `SMTP.Send` sobre
  `outlook.office365.com` (XOAUTH2), o Microsoft Graph con `Mail.Read` (`Mail.Send` y `Mail.ReadWrite`
  son alcances aparte). Nunca permisos de aplicación, nunca buzones compartidos, nunca `/users/{id}`.
  Los ámbitos reservados (`offline_access`, `openid`, `profile`) los añade MSAL: pasárselos es un
  error, y está comprobado con la biblioteca.
- **Tokens solo en el llavero del sistema**, comprobado por nombre (Keychain, Administrador de
  credenciales, Secret Service, KWallet), y **fallo cerrado** si el backend no es uno de ellos.
- **Ningún cliente ajeno**: el módulo rechaza el cliente público de Thunderbird, el de Office y las
  CLI de Microsoft. El consentimiento de otro programa no se hereda.

Lo que hay que saber antes de prometer nada, con la fuente delante:

- El consentimiento lo da **el tenant**, no el alumno. Un permiso que exige consentimiento de
  administrador no lo puede conceder un estudiante
  ([permisos que exigen consentimiento de administrador](https://learn.microsoft.com/en-us/security/zero-trust/develop/permissions-require-admin-consent),
  [cómo consienten los usuarios](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/user-admin-consent-overview),
  [configuración del consentimiento de usuario](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/configure-user-consent)).
  Lo que la USC tenga configurado **no está verificado aquí**: no se ha consultado su tenant ni se
  ha hecho ningún acceso.
- La evidencia que sí existe es del propio motor de Pablo: con el cliente de Thunderbird,
  `Mail.Read`/`Mail.ReadWrite` y `EWS.AccessAsUser.All` devuelven `AADSTS65001` en el tenant de la USC,
  y el token de IMAP contra Graph da 401. Está en `docs/badulaque/fase4-correo.md` de `PabloPC05/lisa`.
  **Eso prueba que ese cliente no tiene ese permiso; no prueba nada sobre una aplicación nueva.**
- La verificación de publicador
  ([publisher verification](https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview))
  cambia cómo se presenta la aplicación y puede afectar a la política de consentimiento, pero **no
  concede permisos ni sustituye al administrador**.
- Microsoft está retirando la autenticación básica en Exchange Online
  ([aviso](https://learn.microsoft.com/en-us/exchange/clients-and-mobile-in-exchange-online/deprecation-of-basic-authentication-exchange-online))
  y mantiene IMAP/POP con OAuth
  ([POP3 e IMAP4 en Exchange Online](https://learn.microsoft.com/en-us/exchange/clients-and-mobile-in-exchange-online/pop3-and-imap4/pop3-and-imap4)):
  la vía IMAP no está muerta, pero depende de que el tenant la permita y la consienta.
- Para Graph, los permisos delegados están en la
  [referencia de permisos](https://learn.microsoft.com/en-us/graph/permissions-reference) y los
  límites de servicio en [throttling](https://learn.microsoft.com/en-us/graph/throttling); el flujo
  de código de autorización, en [obtener acceso en nombre de un usuario](https://learn.microsoft.com/en-us/graph/auth-v2-user).

Resumen honesto: **la autenticación está resuelta y probada; el permiso no depende de nosotros.**

## 4. El piloto en Rust: qué se portaría

Autorizado, no escrito. Si se hace, esto es lo que hay y lo que no:

### Se reutiliza (sin escribir nada nuevo)

1. **Este contrato y sus fixtures.** El motor en Rust produce las mismas formas; la interfaz del MCP
   las valida con `contrato.py`. Ni una herramienta nueva, ni un renombrado.
2. **La autenticación que ya existe.** El motor no hace OAuth: recibe un **token de acceso** de la
   interfaz, que es la que tiene el llavero, el PKCE y el consentimiento. Separar eso es lo que
   permite que el motor sea portable y que el token no circule por herramientas.
3. **Los números y las reglas** de la auditoría: alias de carpeta, mapa de búsqueda, hilo por
   `References`, adjunto frente a incrustado, topes, `throttled` con espera máxima.

### Se porta a Rust (comportamiento, no código)

| Qué | Dónde está la referencia | Nota de portabilidad |
|---|---|---|
| Traducción de búsqueda a criterios del servidor | `interpretarConsulta` + `criteriosImap` | es la pieza con más casos: hay que portar la tabla entera y sus pruebas |
| Hilo por `References` y `id` estable | `referenciasDe`, `hiloDe` | el hash de 10 caracteres forma parte del contrato: los `id` no pueden cambiar entre motores |
| Decodificación MIME, texto preferente y HTML→texto | `textoDe`, `cuerpoDe`, `aligerarHtml` | en Rust hay `mail-parser`/`mailparse` y `html2text`; el resultado tiene que ser el mismo texto |
| Adjuntos frente a incrustados | `tieneAdjuntos` | regla corta y con trampa: la firma en línea no cuenta |
| Cortafuegos del proxy de imágenes | `privada`, `buscarPublica`, `bajarImagen` | si el piloto muestra imágenes remotas, esto **no es opcional** |
| Paginación y reintento cortés | topes 35-40 y el manejo de 429 | en Graph, `@odata.nextLink` y `Retry-After`; en IMAP, `UID` y espera propia |

### Se deja fuera, a propósito

- El almacén de cuentas en un archivo del servidor, la base de datos del panel y el despliegue
  (Nix, systemd, `/var/lib`, Badulaque). El motor del piloto no guarda cuentas: recibe una y un
  token.
- El cliente público de Thunderbird y el tenant de la USC escritos en el código.
- La sincronización permanente en segundo plano con IDLE: para un MCP local, consultar cuando se
  pregunta es más simple y no deja un proceso escuchando.
- Las heurísticas de clasificación como verdad: si se portan, se marcan como heurística.

### Licencia: se porta la especificación, no el código

`PabloPC05/lisa` no declara licencia, así que su código no se puede copiar a un repositorio MIT.
El piloto en Rust tendría que ser una **implementación nueva a partir de esta especificación y estas
fixtures** (que sí son de este repositorio), no una traducción línea a línea del JavaScript. Si Pablo
prefiere relicenciar los ficheros concretos antes de empezar, es su decisión y cambia el punto de
partida; hasta entonces, la regla es esta.

### Cómo sabremos que el piloto cumple

1. Sus respuestas pasan `validar_respuesta` para las siete operaciones, con las fixtures de
   `docs/correo/fixtures/`.
2. Reproduce los `id` estables y el hilo del ejemplo.
3. Respeta los topes: 50 mensajes por página, 40 carpetas, 10 MB por adjunto, `retry_after` ≤ 120 s.
4. No devuelve ningún campo fuera del contrato (la prueba de «campos de más» es la que impide que se
   cuele un token).
5. Si muestra imágenes remotas, aplica el cortafuegos de rangos privados.

## 5. Riesgos y lo que no se ha hecho

1. **El permiso sigue sin estar**: sin consentimiento del tenant, un motor perfecto no lee nada. Es
   el riesgo principal y no se resuelve con código.
2. **IMAP depende del proveedor**: si la USC desactiva IMAP/SMTP para aplicaciones de terceros o
   cambia la política, la vía IMAP se cierra y solo queda Graph, con su propio consentimiento.
3. **Las heurísticas de clasificación se equivocan** (automático, promocional) y no deben presentarse
   como verdad.
4. **El contrato no cubre reglas, etiquetas ni mover mensajes**: son las que el motor de referencia
   tiene y este contrato deja fuera para no fijar de más.
5. **No hay código Rust, ni motor, ni lectura de correo** en esta rama; no se ha accedido a ninguna
   cuenta, no se ha ejecutado el comando `correo` y no se ha tocado ningún repositorio ni servidor de
   Pablo.
