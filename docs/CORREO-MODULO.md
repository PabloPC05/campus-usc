# Módulo de correo: acceso universitario, opcional y separado del Campus

`mcp-usc` puede ofrecer el acceso al correo de la universidad como **módulo opcional**. Lo que
hace es pequeño y literal: conseguir un permiso delegado con **la aplicación que registra el
alumno**, guardarlo en el llavero del sistema y poder retirarlo. No lee mensajes, no descarga
adjuntos y no envía nada: no hay motor de correo en este repositorio y el informe
[CORREO-REUTILIZACION.md](CORREO-REUTILIZACION.md) dice, con rutas y commits, por qué el que ya
funciona no se puede redistribuir tal cual.

## Qué añade y qué no

Con `MCP_USC_CORREO=1` el servidor publica cinco herramientas más; sin esa variable publica
exactamente el mismo inventario de cien herramientas que antes, y ninguna prueba de contrato
cambia.

| Herramienta | Tipo | Qué hace |
|---|---|---|
| `correo_usc_estado` | lectura | Dice si hay aplicación configurada, qué cuentas están conectadas, cuál está elegida y qué falta. No usa la red. |
| `correo_usc_conectar_cuenta` | efecto local | Abre el navegador del sistema una vez, pide el permiso delegado del alcance pedido y guarda la lista de tokens en el llavero. Comprueba que la cuenta que entró es la que se pidió. |
| `correo_usc_elegir_cuenta` | efecto local | Fija cuál de las cuentas conectadas se usa. Nunca se elige sola la primera. |
| `correo_usc_previsualizar_desconexion` | vista previa | Enseña qué se borra y devuelve un token de confirmación de un solo uso. No borra nada. |
| `correo_usc_desconectar_cuenta` | efecto local | Borra del llavero esa cuenta, solo con el token de su vista previa. No toca la sesión del Campus. |

Lo que **no** hay, a propósito: leer la bandeja, buscar, leer un mensaje, listar o descargar
adjuntos, redactar borradores y enviar. Está documentado como no disponible en la propia respuesta
de `correo_usc_estado`, para que ningún cliente lo suponga.

Lo que sí queda preparado para cuando haya motor: el **contrato de datos ejecutable**
(`campus_usc_core/correo/contrato.py`) y las **fixtures sintéticas**
(`docs/correo/fixtures/correo_sintetico.json`), validados por pruebas. Un motor nuevo —el piloto en
Rust que Pablo ha autorizado, todavía sin escribir— no tiene que inventar formas nuevas: tiene que
pasar ese contrato. El detalle, con la auditoría del motor existente y qué se portaría, está en
[CORREO-CONTRATO-MOTOR.md](CORREO-CONTRATO-MOTOR.md).

## Configuración

| Variable | Para qué | Por defecto |
|---|---|---|
| `MCP_USC_CORREO` | enciende el módulo (`1`, `si`, `true`, `yes`) | apagado |
| `MCP_USC_CORREO_CLIENT_ID` | identificador (GUID) de **tu** aplicación registrada en Microsoft Entra | ninguno: sin esto el módulo no conecta y lo explica |
| `MCP_USC_CORREO_TENANT` | `organizations`, `common`, el identificador del tenant de la universidad o su dominio | `organizations` |
| `MCP_USC_CORREO_VIA` | `imap` (IMAP/SMTP) o `graph` (Microsoft Graph) | `imap` |
| `MCP_USC_CORREO_ALCANCE` | `lectura` o `envio` (no hay alcance de escritura del buzón) | `lectura` |
| `MCP_USC_CORREO_ESPERA` | segundos que se espera la vuelta del navegador (30–900) | `300` |
| `MCP_USC_CORREO_MAX_CACHE_BYTES` | tope de la lista de tokens en una entrada del llavero (1024–65536) | `8000` |
| `MCP_USC_CORREO_VUELTA_HOST` | `localhost` o `127.0.0.1` | `localhost` |

La herramienta `correo_usc_conectar_cuenta` acepta además un `alcance` por llamada, para pedir el
envío en un momento concreto sin cambiar el entorno del proceso: el consentimiento incremental se
pide aparte, nunca de golpe. No existe —a propósito— un alcance que pida `Mail.ReadWrite`: no hay
motor que escriba en el buzón, y pedir al tenant un permiso que nadie usa es pedir de más. Cuando lo
haya, será su propio alcance y su propia revisión.

**El módulo no trae identificador de cliente y no acepta el de otro programa.** Si se le pasa el
cliente público de Thunderbird (o el de Office, o el de una CLI de Microsoft), lo rechaza con el
motivo: ese consentimiento vale para ese programa y no para este. Ver
[CORREO-CONTRATO-MOTOR.md](CORREO-CONTRATO-MOTOR.md), apartado 3, y los permisos y sus límites están en el mismo documento.

## Qué se guarda y dónde

- La lista de tokens que serializa MSAL va **solo** al llavero del sistema (`keyring`, servicio
  `mcp-usc`, entrada `correo-lista-de-tokens`). Sin llavero utilizable —no existe, no arranca o está
  bloqueado sin pantalla— el módulo **falla cerrado**: dice qué falta y no escribe nada. Es una
  diferencia deliberada con la sesión del Campus, que sí tiene salida por archivo privado para un
  servidor sin llavero: aquí lo guardado son tokens de un buzón y un archivo en claro valdría como
  la contraseña.
- La cuenta elegida también vive en el llavero (`correo-cuenta-elegida`). Este módulo **no escribe
  ningún archivo** con identidad, correo ni tokens.
- Si la lista no cabe en una entrada del llavero (el Credential Manager de Windows no admite un
  valor arbitrariamente grande), se rechaza entera y se pide desconectar alguna cuenta antes de
  conectar otra. No se guarda a medias.
- **Ninguna herramienta devuelve un token** y ninguna lo escribe en un registro. El código de la
  vuelta del navegador tampoco: el servidor de una sola vez no registra la línea de la petición.

## Cómo entra

1. El alumno registra su propia aplicación en Microsoft Entra como cliente público, con la
   plataforma de aplicación móvil y de escritorio y la vuelta `http://localhost` habilitada.
2. Pone su identificador en `MCP_USC_CORREO_CLIENT_ID` y, si quiere acotar, el tenant de la
   universidad en `MCP_USC_CORREO_TENANT`.
3. Llama a `correo_usc_conectar_cuenta` con su dirección universitaria. Se abre el navegador del
   sistema, entra como siempre (con su segundo factor, si lo tiene) y acepta o rechaza el permiso.
4. Vuelve a la aplicación por el puerto local. El módulo comprueba el `state`, comprueba que la
   cuenta es la pedida y guarda el permiso en el llavero.

Si el tenant de la universidad no ha consentido la aplicación, Microsoft contesta
`AADSTS65001`/`AADSTS90094` y el módulo lo cuenta con ese código y con lo que significa: lo tiene
que aprobar quien administra el tenant. No hay atajo, y este módulo no lo busca.

## Qué se comprueba en las pruebas

`mcp/tests/correo/` (107 pruebas, sin red, sin Microsoft y sin navegador):

- **Ningún cliente por defecto**: sin `MCP_USC_CORREO_CLIENT_ID` no se arranca; el cliente de
  Thunderbird se rechaza con su motivo; solo se acepta un GUID.
- **Ámbitos mínimos y separados**: lectura pide `IMAP.AccessAsUser.All` (o `Mail.Read`); envío
  añade `SMTP.Send` (o `Mail.Send`) y **no** trae `Mail.ReadWrite`, que no existe como alcance;
  nunca aparece un permiso de aplicación (`.default`). `offline_access`, `openid` y `profile` no se
  piden: MSAL los añade él y rechaza que se los pases.
- **`state` y cuenta**: una respuesta con otro `state` no guarda nada; una cuenta distinta de la
  pedida no se queda y se retira de la lista.
- **Errores tal cual**: `AADSTS65001`, `interaction_required` y una cancelación del navegador llegan
  con su código; el mensaje explica el consentimiento de administrador.
- **Llavero o nada**: sin llavero no se escribe; una lista ilegible o demasiado grande falla
  cerrada; borrar lo que no está no es un error; un fallo del backend que no sea de `keyring` (el de
  Windows relanza el suyo) se cuenta como error del llavero, sin traza.
- **Desconexión sin daño colateral**: desconectar una cuenta que no está no borra la caché guardada;
  desconectar la última sí, y solo esa entrada.
- **La caché guardada es la mínima**: se quitan los tokens de acceso (caducan en una hora y se
  renuevan) y se quedan el de refresco y la cuenta, que es lo que hace que quepa en el Administrador
  de credenciales de Windows.
- **Llavero nativo por sistema**: se aceptan los cuatro almacenes del sistema y se rechazan el
  backend sin protección, el de archivo y cualquier desconocido; una cadena de llaveros no puede
  colar un eslabón sin protección; un backend que revienta no propaga su traza.
- **La biblioteca de verdad**: con MSAL instalado, una prueba construye la dirección de acceso en
  los tres alcances y dos vías y exige PKCE en S256, `state` y `form_post`, sin ningún secreto de
  cliente. Existe por un fallo que el motor falso no podía ver: `offline_access` es un ámbito
  reservado y MSAL lo rechaza si se lo pides (lo añade él). CI instala MSAL para que esta prueba
  corra en macOS, Windows y Linux.
- **Independencia del Campus**: una fixture hace fallar cualquier lectura o escritura del almacén
  de credenciales del Campus, y las pruebas de desconexión exigen `sesion_del_campus_intacta`.
- **Ni un token de salida**: ninguna respuesta de herramienta contiene `access_token` ni
  `refresh_token`; el código de la vuelta no aparece ni en el registro ni en la consola.
- **Inventario**: sin la variable, el correo no añade ninguna herramienta; con ella añade
  exactamente cinco, todas con el prefijo `correo_usc_`, y el servidor completo sigue publicando
  cien sin ella (la prueba de contrato del inventario congelado no cambia).

## Plataformas: macOS, Windows y Linux, las tres al mismo nivel

Ninguna es un extra. El módulo no tiene una rama «Linux sí y lo demás si se puede»: el mismo
código corre en los tres sistemas, y lo único que cambia es **cuál** es el almacén de credenciales
del sistema, que se comprueba por nombre antes de escribir nada.

| Sistema | Almacén que se exige | Si no está |
|---|---|---|
| macOS | Keychain (`keyring.backends.macOS`) | falla cerrado y lo dice |
| Windows | Administrador de credenciales (`keyring.backends.Windows`) | falla cerrado y lo dice |
| Linux | Secret Service o KWallet (`keyring.backends.SecretService`, `libsecret`, `kwallet`) | falla cerrado y lo dice |

Y lo que **no** se acepta, en ninguno de los tres: el backend que solo sirve para que `keyring` no
falle (`keyring.backends.fail`, `keyring.backends.null`) y el que guarda en un archivo, cifrado o
no (`keyrings.*`, que es lo que suele colarse al instalar dependencias). Un token de un buzón no
acaba en un fichero: o está en el llavero del sistema o no está. `correo_usc_estado` enseña cuál se
usaría y, si no hay ninguno, el motivo (`llavero`).

Lo demás es común a los tres:

- La vuelta del navegador escucha en `127.0.0.1` en un puerto libre, en claro, y solo acepta la ruta
  de la vuelta; se pide con `response_mode=form_post`, así que el código llega en el cuerpo de un
  `POST` y no queda en la barra del navegador ni en su historial. No se abre ningún navegador
  embebido.
- El navegador del sistema se abre con `webbrowser.open`, que es el mecanismo estándar de cada
  sistema; no hay rutas de NixOS, ni de systemd, ni de `/var/lib`, ni dependencia del servidor Lisa.
- No se escribe ningún archivo, así que el caso de Windows sin `0600` no aparece aquí.
- El motor de este servidor es **stdio estándar**, que es lo que hace que funcione en los tres
  sistemas y con cualquier cliente que hable MCP. El soporte de cada cliente propietario (Claude
  Desktop, ChatGPT Desktop) es otra capa y va por separado: ver
  [CORREO-CONTRATO-CAPACIDADES.md](CORREO-CONTRATO-CAPACIDADES.md).

## Dependencia

MSAL se importa solo cuando se va a conectar, así que el servidor arranca sin él y `estado` dice
qué falta (`faltan_dependencias`). Para usarlo:

```bash
pip install "msal>=1.31,<2"
```

El extra de empaquetado y el nombre exacto con el que debe quedar declarado están en
[CORREO-CONTRATO-CAPACIDADES.md](CORREO-CONTRATO-CAPACIDADES.md), que es el documento con el que se
coordinan las tres ramas de escritorio en paralelo.
