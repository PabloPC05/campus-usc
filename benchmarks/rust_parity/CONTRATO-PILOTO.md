# Contrato con el piloto Rust (`rust/pilot-core`)

Este fichero es el acuerdo entre el arnés (rama `rust/parity-harness`) y el piloto
(`rust/pilot-core`, otra rama y otro worktree). Nada de aquí se negocia en la conversación:
está escrito para que se pueda comprobar. Si algo cambia, se cambia aquí y en los dos lados.

El arnés no implementa el piloto y el piloto no implementa el arnés. El único vínculo es
este contrato, más el JSON-RPC que ya hablan los dos.

## 1. Línea de órdenes

```text
pilot-core --transport stdio [--parity-mock --parity-upstream <url>]
pilot-core --manifest [--compact]
pilot-core --version
```

| orden | obligatorio | qué tiene que hacer |
|---|---|---|
| `--transport stdio` | sí, en el piloto fase 1 | JSON-RPC 2.0, un objeto por línea, por stdin/stdout |
| `--manifest` | recomendable | imprime el manifiesto determinista que ya produce `mcp_usc manifest` |
| `--version` | recomendable | versión y commit, sin contactar con nadie |
| `--parity-mock` + `--parity-upstream <url>` | sólo pruebas | apunta el cliente HTTP al Moodle sintético |

Reglas del modo de prueba, que existen para que no se pueda encender por accidente:

* `--parity-mock` **sin** `--parity-upstream` es un error de argumentos, y al revés también.
* Con `--parity-mock` el piloto acepta `http://127.0.0.1:<puerto>` aunque su política normal
  exija `https` y hosts de la USC. Sin la llave, la política se aplica igual que en el
  oráculo: es una defensa y no se relaja.
* Con `--parity-mock` el piloto **no** abre el llavero del sistema, no lee el perfil de
  navegador y escribe sólo dentro de las rutas que le da el entorno.
* Con `--parity-mock` escribe una línea en stderr diciéndolo. El arnés no la exige, pero una
  prueba manual sí debería verla.

El arnés invoca exactamente `pilot-core --transport stdio` y, cuando hay fixture,
`pilot-core --transport stdio --parity-mock --parity-upstream http://127.0.0.1:<puerto>`.

Comprobación que ya está hecha en este lado: **si el binario no es un ejecutable nativo**
(Mach-O, ELF o PE), el arnés se niega a compararlo. Un envoltorio de Python daría una
paridad perfecta y falsa.

## 2. Entorno

El piloto lee los mismos nombres que el oráculo, con el mismo significado. El arnés los fija
en un directorio temporal antes de arrancar nada:

| variable | uso |
|---|---|
| `USC_MOODLE_TOKEN` | token de fixture; nunca uno real |
| `USC_CREDENTIALS_FILE` | fichero privado de credenciales (el arnés lo deja vacío) |
| `USC_CACHE_DIR`, `USC_SESSION_STATE_FILE` | caché y estado de sesión |
| `USC_BROWSER_PROFILE`, `USC_DOWNLOAD_ROOT`, `USC_UPLOAD_ROOT` | rutas de escritura |
| `USC_MOODLE_URL` | base del Campus; con `--parity-mock` manda `--parity-upstream` |
| `PYTHON_KEYRING_BACKEND` | irrelevante para Rust; está puesto a un backend nulo |

Prohibido en las dos fases: extraer cookies de un navegador personal, saltarse MFA, guardar
contraseñas, y aceptar credenciales por parámetros de herramienta.

## 3. Superficie MCP

La referencia no es una lista escrita a mano: es `datos/inventario_python34.json`, capturado
del servidor real de #34.

| qué | valor congelado |
|---|---|
| herramientas | 100 |
| recursos | 4 (`usc://about`, `usc://compatibility`, `usc://safety`, `usc://workflows`) |
| prompts | 4 |
| bytes de `tools/list` | 60 926 |
| huella del contrato | `97196a35…` (SHA-256 del documento canónico) |

Requisitos:

* `tools/list` publica **las 100** con el mismo `name`, `inputSchema` y `annotations`.
  Falta una → `herramienta_faltante` grave. Sobra una → `herramienta_sobrante` grave.
* La `description` puede redactarse distinto: sale como `aviso`, con el delta de bytes.
  Un piloto que reduzca el contrato a la mitad debe decir por qué, pero no rompe un cliente.
* `resources/list` y `prompts/list` publican los mismos `uri`/`name` y contenido.
* `initialize` responde con `protocolVersion` compatible y un `serverInfo` propio (el nombre
  y la versión del piloto pueden diferir: eso no se compara).

## 4. Protocolo y errores

* Mensajes JSON-RPC 2.0 separados por `\n`, sin cabeceras ni longitud delante.
* Un método inexistente: el oráculo contesta **`-32602`** (Invalid params), no `-32601`.
  Comprobado con la sonda `metodo_desconocido`. Un piloto que conteste `-32601` sale con
  diferencia grave, porque hay clientes que ramifican por código.
* Una línea que no es JSON no puede tumbar el proceso: el oráculo contesta un error JSON-RPC
  y sigue vivo.
* `notifications/cancelled` con un `requestId` que no existe se ignora y el servidor sigue
  contestando; cancelar una petición en vuelo no puede dejar el proceso sordo.
* Cerrar stdin a media petición termina el proceso sin dejar media línea en stdout.
* Un argumento de 1 MiB se contesta (error o resultado) y el proceso sigue vivo.
* Los errores de herramienta van como `result.isError = true` con `content[].type = "text"`,
  igual que el oráculo. El **texto es libre**; lo que se compara es:
  * la clase (`resultado`, `error_herramienta`, `error_jsonrpc`),
  * la familia (`sesion_requerida`, `capacidad`, `confirmacion_requerida`, `validacion`,
    `no_encontrado`, `limite`, `politica`, `red`, `otro`),
  * el campo, cuando es un error de validación (por ejemplo `confirmation_token`).

Las familias se asignan por lo que dice el texto; si el piloto redacta en otro idioma, tiene
que decirlo aquí y ajustamos el mapa en `arnes/comparar.py`. Es el único punto donde la
prosa importa, y está aislado a propósito.

## 5. Efectos: el Campus sintético

El arnés levanta un Moodle falso en `127.0.0.1` y compara la **secuencia de peticiones** que
cada lado hace: función pedida, orden y huella del token. Un resultado idéntico con una
petición de más (`core_webservice_get_site_info` de propina, por ejemplo) es una diferencia.

El servidor sintético habla lo que habla Moodle y lo que el piloto tiene que implementar:

* `POST /webservice/rest/server.php` con cuerpo `application/x-www-form-urlencoded`
  (`wstoken`, `wsfunction`, `moodlewsrestformat=json` y los parámetros), y **JSON** de
  respuesta, con `{"errorcode": "invalidtoken"}` o `{"errorcode": "accessexception"}` en los
  dos casos de error de Moodle.
* `GET /pluginfile.php/…` para ficheros, con `?token=`.
* `POST /webservice/upload.php` multipart con `token`, `itemid`, `filepath` y `file_1`.

El fixture (`fixtures/*.json`) declara `tokens`, `funciones` (respuesta por función, o lista
para consumir en orden), `archivos`, `subida`. Añadir cobertura es añadir claves; si el
piloto necesita otro formato, se habla y se amplía el mismo fichero — no se hace un segundo.

## 6. Qué hace el arnés con el piloto, y qué no

* Lo arranca como proceso, por stdio, en un directorio temporal, sin red.
* Le compara el contrato, los casos y los efectos.
* **No** lo mide en el informe de paridad: las mediciones (`medir`) son otra orden, y también
  comparan los dos lados con el mismo método (arranque frío/caliente, RSS, CPU en reposo,
  latencia, pico, tamaño, procesos).
* **No** declara paridad sin él: sin binario, el veredicto es `no_medido`.

## 7. Cómo se comprueba el contrato desde el lado del piloto

```sh
# en la rama del piloto, con su binario construido
PARIDAD_RUST_PILOTO=rust/pilot-core/target/release/pilot-core \
  .venv/bin/python benchmarks/rust_parity/arnes/cli.py verificar
```

o, desde cualquier worktree con el arnés:

```sh
cd benchmarks/rust_parity
../../.venv/bin/python -m arnes.cli verificar --piloto <ruta al binario>
```

Salida esperada la primera vez: contrato del piloto con `herramienta_faltante` por cada una
de las que aún no estén, y los casos que el piloto ya cubra. Nada de eso es un fracaso del
piloto: es el mapa de lo que queda.
