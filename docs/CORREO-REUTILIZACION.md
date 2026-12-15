# El correo de Pablo: qué hay, qué se puede redistribuir y qué no se copia

Este documento responde a una pregunta concreta y con la fuente delante: **el acceso al correo
Outlook de la USC que ya funciona, ¿se puede reutilizar en este repositorio público?** La respuesta
corta es que el permiso no, el motor tampoco tal como está, y el conocimiento del protocolo sí. Lo
que sigue son las rutas exactas, el método con el que se comprobó y el porqué de cada decisión,
para que nadie tenga que adivinarlo ni repetir el trabajo.

La auditoría de la lógica genérica de ese motor —qué función hace qué, con líneas— está en
[CORREO-CONTRATO-MOTOR.md](CORREO-CONTRATO-MOTOR.md), junto con el contrato de datos y las fixtures
sintéticas que un motor futuro tendría que cumplir.

Nada de este documento se ha copiado al repositorio: son referencias. En esta rama no se ha
modificado ningún repositorio de Pablo, no se ha ejecutado ningún `correo` contra su cuenta, no se
ha hecho ningún acceso real, y el módulo que sí se ha escrito no depende del servidor Lisa.

## Dónde está el motor, verificado

Se localizó por el código versionado y su documentación, no por configuración de ejecución ni por
secretos. Comprobado el 2026-12-15:

| Dato | Valor |
|---|---|
| Repositorio | `PabloPC05/lisa` (privado), configuración NixOS del servidor casero |
| Rama por defecto | `main`, en `2f9e3521c4e543a2b6d77ccce50898a08b68e612` |
| Rama del trabajo de correo | `nativa-correo`, en `d6f3d4fad133a4600aeb52c453bf25a0e7b4b34b` |
| Clon local usado para leer el código | `~/badulaque/lisa` (`main`) y `~/badulaque/wt-correo` (`nativa-correo`) |
| Licencia declarada | **ninguna**: no hay `LICENSE` ni `COPYING` en los archivos versionados |

Ficheros que forman el correo (rutas relativas a la raíz de `PabloPC05/lisa`):

| Fichero | Líneas en `main` | Qué es |
|---|---|---|
| `hosts/lisa/lisa-web/server/correo.js` | 3141 | **el motor de verdad**: IMAP con `imapflow`, envío por SMTP y el motor de Gmail por API; guarda las cuentas en `correo.json` (0600) en el servidor |
| `kit/correo/correo.mjs` | 1078 | la CLI `correo` (`buscar`, `leer`, `hilo`, `adjunto`, `carpetas`, `borradores`, `responder`, `enviar`); Gmail va directa a la API y **todo lo demás, la USC incluida, va al Badulaque** |
| `kit/correo/gmail.mjs` | 626 | cliente de la API de Gmail (no es Microsoft) |
| `hosts/lisa/avisador-correo/iniciar-sesion.py` | 41 | el acceso: código de dispositivo con un cliente público ajeno y el tenant de la USC; escribe el `refresh_token` en el fichero que se le pasa |
| `docs/badulaque/fase4-correo.md`, `docs/badulaque/contrato-fase4-nativas.md` | — | la documentación versionada de la fase, con lo que se probó y lo que no |

### Cómo entra la USC, tal como está documentado

Del propio `docs/badulaque/fase4-correo.md` (se cita el texto, sin secretos):

> Su permiso es el del cliente público de Thunderbird, que solo tiene consentimiento para
> `IMAP.AccessAsUser.All` y `SMTP.Send`. Probado en lisa con el refresh token real: pedir
> `Mail.Read`/`Mail.ReadWrite` de Microsoft Graph o de `outlook.office.com`, o
> `EWS.AccessAsUser.All`, da `AADSTS65001` (sin consentimiento); el token de IMAP contra Graph da
> 401, contra la API REST de Outlook 410 (retirada) y contra EWS 401. Para hacerla nativa hace
> falta otro permiso: una aplicación registrada o ya consentida en el tenant de la USC con
> `Mail.ReadWrite`/`Mail.Send` (código de dispositivo, como ya se hace) y un adaptador de Microsoft
> Graph en la CLI (no escrito: sin permiso no se puede probar).

Y en el código, que es lo que manda:

- `hosts/lisa/lisa-web/server/correo.js:47-50` define el cliente y el tenant con los que habla:
  `MS_CLIENTE` (el cliente público **de Thunderbird**, un identificador de otro programa),
  `MS_TENANT_USC` (el tenant de la universidad), y los dos ámbitos `IMAP.AccessAsUser.All` y
  `SMTP.Send` sobre `outlook.office365.com`.
- `hosts/lisa/lisa-web/server/correo.js:585` y `:962` montan la autenticación del motor con la
  forma `{ user, accessToken }` / `{ type: "OAuth2", user, accessToken }`: XOAUTH2, no contraseña.
- `hosts/lisa/lisa-web/server/correo.js:568` renueva con `grant_type=refresh_token` y el mismo
  cliente público.
- `hosts/lisa/avisador-correo/iniciar-sesion.py:4-6` es el alta: `TENANT`, `CLIENT` (Thunderbird) y
  `SCOPE` con los dos ámbitos de IMAP y SMTP más `offline_access`, por código de dispositivo.

Conclusión de la lectura: **el acceso que funciona es de IMAP y SMTP con el consentimiento que el
tenant de la USC dio a otro programa**, no a uno nuestro, y **no hay ninguna implementación de
Microsoft Graph** que se pueda reutilizar para leer el buzón.

## Revisión de licencia y de secretos

### Licencia y procedencia

| Origen | Estado | ¿Se puede incorporar a este repositorio (MIT)? |
|---|---|---|
| `PabloPC05/lisa` | sin `LICENSE` versionado | **no tal cual**: sin licencia, el código queda con todos los derechos reservados. Solo quien tiene el copyright (Pablo) puede relicenciarlo, y sería una decisión suya, fichero a fichero |
| `PabloPC05/atenea`, `PabloPC05/atenea-correo` | AGPL-3.0 | **no**: la AGPL no encaja en un repositorio MIT; además `atenea-correo` solo tiene licencia y README en `main`, está «en desarrollo» |
| `PabloPC05/icloud-mail-mcp` | TypeScript, sin licencia, 30 KB, octubre | **no**: sin licencia y es un prototipo, no el motor de producción |
| `PabloPC05/google-workspace-mcp` | Python, sin licencia, 9 KB | **no**: sin licencia y es de Google, no de Microsoft |

### Escaneo de secretos de los ficheros candidatos

Método: lectura de los ficheros versionados en `main` y búsqueda de JWT (`eyJ…`), asignaciones de
`refresh_token`/`access_token`/`client_secret`/`password`, cadenas largas en base64 o hexadecimal,
GUID, direcciones de correo, claves privadas, rutas de secretos y menciones a `.env`. Los valores
encontrados se inspeccionaron **enmascarados**; no se ha copiado ninguno a este repositorio ni a
este documento.

| Resultado | Dónde |
|---|---|
| Ningún JWT, ninguna clave privada, ningún token de acceso o de refresco escrito en el código | — |
| Ningún `.env` ni fichero de secretos versionado (solo `git ls-files` de `linkedin/lib/tokens.ts` y una prueba de Fitbit, ajenos al correo) | — |
| **Identificador de cliente de otro programa** (Thunderbird) y **identificador del tenant de la USC** | `iniciar-sesion.py:4-5`, `correo.js:47-48` |
| **Direcciones de correo personales** como valores por defecto | `correo.js` (dos pares de remitente/destinatario, en torno a las líneas 2322 y 2781) y una en la ayuda de `correo.mjs` |
| Coincidencias largas que resultaron ser separadores de comentario (`// ----…`) | `correo.js`, `correo.mjs`, `gmail.mjs` |

Los dos hallazgos que importan no son secretos, son **identidad y consentimiento**: el cliente de
Thunderbird no se puede reutilizar (su consentimiento vale para Thunderbird, no para otro
programa) y el tenant de la USC identifica a la universidad, no es asunto de un repositorio
público. Por eso este repositorio **no lleva ninguno de los dos**: el módulo nuevo exige
`MCP_USC_CORREO_CLIENT_ID` y **rechaza explícitamente** el cliente de Thunderbird con su motivo
(`campus_usc_core/correo/ajustes.py`, y la prueba `test_el_cliente_de_thunderbird_se_rechaza_con_el_motivo`).

## Qué se reutiliza y qué no

| Pieza | Decisión | Motivo |
|---|---|---|
| El acceso (cliente público de Thunderbird + código de dispositivo + tenant USC) | **no se reutiliza** | es el consentimiento de otro programa para ese programa; además el `refresh_token` es de la cuenta de Pablo y está en su servidor |
| El motor (`correo.js`, IMAP/SMTP/Graph) | **no se copia** | JavaScript atado a su servidor (base de datos de lisa-web, `correo.json`, el Badulaque), sin licencia que permita redistribuirlo; y portarlo a Python sería escribir otro motor, que es justo lo que no se quiere |
| La CLI `correo` (`correo.mjs`) | **no se copia** | para la USC no tiene camino local: llama a las herramientas `correo_*` del Badulaque |
| Los ámbitos delegados (`IMAP.AccessAsUser.All` + `SMTP.Send`, o `Mail.Read`) | **sí, como conocimiento del protocolo** | están en la interfaz de acceso nueva, que pide cada alcance por separado |
| La evidencia de que el tenant da `AADSTS65001` | **sí, como documentación** | es la prueba de que hoy un permiso de Graph no está consentido; está en `docs/CORREO-CONTRATO-MOTOR.md`, apartado 3 |
| El nombre de las herramientas (`correo_*`) | **sí, como convención** | el prefijo del encargo es `correo_usc_`; se mantiene la forma para que un motor futuro encaje sin renombrar nada |

Lo que esta rama entrega, entonces, es **la interfaz de autenticación**, no un motor: permiso
delegado con una aplicación registrada por el alumno, navegador del sistema, vuelta a un puerto
local, tokens solo en el llavero del sistema y desconexión independiente del Campus.

## Portabilidad del motor existente: macOS, Windows y Linux

La reutilización tenía que ser portable a los tres sistemas, así que se miró pieza a pieza qué del
motor existente es del servidor y qué es del protocolo. El resultado, sin adornos:

| Pieza | ¿Portable a macOS, Windows y Linux? | Por qué |
|---|---|---|
| El protocolo (IMAP/SMTP con XOAUTH2, ámbitos y renovación) | **sí** | es estándar y no depende del sistema; es lo único que se ha reutilizado, como conocimiento |
| `hosts/lisa/lisa-web/server/correo.js` (el motor) | **no tal cual** | es Node con `imapflow`, que en principio es portable, pero vive dentro de lisa-web: cuentas en `correo.json` bajo rutas del servidor, base de datos del panel, Badulaque al lado y un módulo de NixOS que lo arranca |
| `hosts/lisa/avisador-correo/` (el alta y el aviso) | **no** | es un servicio del sistema (NixOS, systemd, secretos en `/var/lib`, rutas de Lisa) |
| `kit/correo/correo.mjs` (la CLI) | **no para la USC** | funciona en cualquier sistema con Node, pero para la USC necesita el Badulaque: sin Lisa no hay camino |
| La configuración (`hosts/lisa/*.nix`, `flake.nix`, `flake.lock`) | **no** | es la definición de una máquina concreta, no de un programa para un portátil |

Lo que se ha abstraído en este repositorio, y que es lo que hacía falta para portar:

- **El llavero**: ni un archivo propio ni una variable de entorno, sino el almacén del sistema, y
  comprobado por nombre antes de escribir (Keychain, Administrador de credenciales, Secret Service o
  KWallet). Si el backend activo no es uno de ellos —el de archivo de `keyrings.alt` es el que más
  se cuela—, no se guarda nada.
- **La vuelta del navegador**: un puerto de bucle local y `webbrowser.open`, sin rutas ni servicios
  de ningún sistema.
- **El motor de transporte**: no se escribe aquí. Si algún día se escribe, su sitio es este
  repositorio y su forma, la de una biblioteca portable que reciba el token de acceso; el contrato
  para enchufarlo es el que describe el apartado siguiente.

## La pieza que falta, con su ruta exacta

Si alguien quiere leer el buzón desde el MCP local sin depender de Lisa, lo que falta no es
autenticación: es un **transporte local y redistribuible**. Hoy no existe, y se dice con nombres:

1. `PabloPC05/lisa`, `kit/correo/correo.mjs`: la CLI **no tiene camino nativo para la USC**. Sin
   `CORREO_TOKEN_<ID>` de Gmail, todo lo que no es Google se envía al Badulaque
   (`usarOFallar(ctx, "correo_carpetas" | "correo_buscar" | "correo_leer" | "correo_hilo" | "correo_adjunto" | "correo_guardar_borrador" | "correo_enviar" | …)`). Falta, en ese fichero o en uno
   equivalente, la rama que use IMAP/SMTP en local con un token de acceso recibido por entorno.
2. `PabloPC05/lisa`, `hosts/lisa/lisa-web/server/correo.js`: la única implementación de IMAP de
   Microsoft que existe está atada al servidor (cuentas en su almacén, Badulaque al lado, aviso en
   `correo.js:450` de que «Microsoft Graph no lo admite» para esa cuenta).
3. `PabloPC05/lisa`: no hay `LICENSE`. Cualquier reutilización de esos ficheros en un repositorio
   público necesita, primero, una decisión explícita de quien tiene el copyright sobre qué ficheros
   se relicencian bajo qué términos, y segundo, quitar de ellos el cliente de Thunderbird y los
   correos personales que hoy llevan dentro.
4. `PabloPC05/atenea-correo`: AGPL-3.0 y en desarrollo; no es una fuente para este repositorio.

No se ha inventado una implementación alternativa en su lugar: la rama deja el acceso listo y
documenta que la lectura de mensajes no está disponible, en vez de escribir un motor nuevo y
llamarlo reutilización.

## Lo que no se ha hecho

- No se ha clonado ni copiado código de `PabloPC05/lisa`, `atenea`, `atenea-correo`,
  `icloud-mail-mcp` ni `google-workspace-mcp` a este repositorio.
- No se ha modificado ningún repositorio de Pablo ni el servidor Lisa.
- No se ha leído configuración de ejecución, ni `correo.json`, ni el fichero de tokens, ni claves
  del llavero, ni cookies, ni perfiles de navegador.
- No se ha ejecutado el comando `correo`, ni un acceso real, ni un envío: las pruebas del módulo
  usan un motor falso y una vuelta de navegador sintética.
- No se ha usado ninguna cuenta real ni se ha dependido del Badulaque.
