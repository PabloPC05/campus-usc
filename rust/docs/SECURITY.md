# Seguridad del piloto: lo que no se toca

Este documento existe porque el piloto es una migración de una herramienta que maneja datos de un
alumno real. El criterio es sencillo: **el piloto no toca nada que pueda identificar a una persona
ni acceder a su cuenta.**

## Lo que el piloto no hace

| Prohibido | Cómo se garantiza |
| --- | --- |
| Hablar con la USC por su cuenta | desde la fase 2 el crate tiene transporte HTTP, pero el binario arranca con el sintético y **no hay ninguna fuente de credencial**: sin sesión autorizada, toda lectura privada devuelve el error del oráculo |
| Leer cookies del navegador | no hay lector de perfiles ni de almacenes de cookies |
| Usar el llavero del sistema | no hay `keyring`, ni acceso a Keychain/Credential Manager/Secret Service |
| Guardar credenciales | no hay fichero de configuración, ni `.env`, ni caché en disco |
| Saltarse MFA | no hay flujo de autenticación: el transporte ni siquiera tiene forma de pedir un token |
| Abrir navegador o ventana | solo `campus-usc-ui` abre una ventana, y **solo cuando una persona ejecuta ese binario**: ningún otro crate depende de un toolkit, el servidor MCP no lo arrastra y no se abre al listar herramientas |
| Arrancar un daemon o un servidor de red | `serve` vive mientras viva stdin; no hay `bind`, ni hilos de fondo, ni temporizadores |
| Tocar correo real | `campus-mail` trae el contrato y los adaptadores, pero **no** un cliente de red: solo los traits `ConexionHttp` y `CanalImap`; sin token real, sin OAuth y sin ruta a un buzón |

Verificación estructural, no promesa: el perfil release del workspace fija `panic = "abort"` y
`strip = "symbols"`, y las dependencias directas del binario son `rmcp`, `tokio`, `serde_json`,
`rust_decimal`, `unicode-normalization`, `caseless`, `thiserror` y `reqwest` con `rustls`. La CI
exige que `reqwest`, `rustls` y `webpki-roots` estén en el árbol **y falla si aparece** `openssl`,
`openssl-sys`, `native-tls`, `hyper-tls` o `schannel`: TLS con las raíces dentro del binario y sin
la pila del sistema, que es lo que mantiene «cero infraestructura» en macOS, Windows y Linux.

El crate de correo merece una línea aparte porque su nombre engaña: `campus-mail` **no lee correo**.
Lo que hay es el contrato de datos de `#39` portado, dos adaptadores que hablan con un buzón sintético
y un HTTP de bucle local, el saneado del contenido no confiable y un registro opt-in que, encendido,
publica `correo_motor_estado` con `lectura_disponible: false`. No pide tokens, no abre navegadores, no
toca el llavero y no guarda nada en disco salvo un adjunto que se pida explícitamente. Las pruebas de
bucle local usan `std::net` contra `127.0.0.1`: es sintético y solo en pruebas, y hay una que
comprueba que en reposo no se abre ninguna conexión. Ver `docs/CORREO-MOTOR.md`.

Matiz de la ventana (`campus-ui-desktop`, sin efecto en el servidor MCP): sus dependencias directas
son `campus-ui-state`, `serde_json` y `eframe` (egui + `winit` + `glow` + `accesskit`). Con eso
entran un toolkit y una ventana, **no** un cliente HTTP, ni un llavero, ni un lector de cookies, ni
un flujo de autenticación: la ventana no puede pedir nada a la USC por su cuenta, solo pedirle
órdenes a un programa por `stdin` y pintar lo que le contesten. La CI sigue comprobando el árbol
entero, así que esa frontera también es estructural.

Matiz que conviene decir entero: `tokio` compila su módulo `net` porque el SDK lo usa para reabrir
las tuberías de stdin/stdout en Linux; compilar ese módulo no abre nada. El servidor no llama a
ninguna función de red ni crea ninguna tarea que lo haga, y un binario en reposo no tiene sockets
ni CPU (lo mide `tools/bench/medir.py`, que lee `cputime` en una ventana de 3 s).

## Lo que hay dentro del binario

Fixtures escritos a mano y compilados con `include_str!`:

- tres cursos, cuatro eventos, dos respuestas de calificaciones y una respuesta de `site_info`;
- una cuenta sintética, `userid = 4242`, que no existe en la USC;
- una nota con la clave `token` a propósito, para demostrar que el saneado la redacta, y una URL
  con `wstoken=secreto123` a propósito, para demostrar lo mismo.

Ningún dato procede de una cuenta real y ninguno se ha copiado de una respuesta del Campus.

## `#![forbid(unsafe_code)]`

Los once crates lo llevan. Las dependencias no: `tokio`, `rmcp` y `serde` tienen su propio código
`unsafe` auditado por sus autores. Este piloto no añade ninguno.

## Escrituras

`campus-writes` tiene el modelo de confirmación y el primer lote de escrituras de la fase 3, y **no
está conectado al servidor**: ningún cliente ve una herramienta que escriba. Corre solo contra el
proveedor simulado, su modo por defecto es solo lectura y sin aprobador humano no ejecuta nada. Ver
`SAFE-WRITES.md`.

## Dependencias

- Fijadas por versión exacta en el workspace y con `Cargo.lock` commiteado; la CI compila con
  `--locked`.
- Nueve dependencias directas en total (`rmcp`, `tokio`, `serde_json`, `rust_decimal`,
  `unicode-normalization`, `caseless`, `thiserror`, `sha2`, `getrandom`). `serde` llega como
  dependencia de `serde_json`. Las dos últimas son de `campus-writes` y ya estaban en el grafo:
  `sha2` para el digesto del token y `getrandom` para la entropía. Ninguna usa red.
- `serde_json` con `preserve_order` es deliberado: el orden de las claves es parte del contrato con
  el oráculo, no un detalle de presentación.
- Sin `chrono`: la base de datos de husos horarios se sustituye por la regla europea con ventana
  declarada, y esa regla tiene dorados del oráculo **al segundo** en los cambios de hora de 2024,
  2025 y 2026. Hasta la fase 3 esa regla estaba mal: restaba el índice del día como si el domingo
  fuera 0, y el cambio de hora caía hasta seis días antes. Ver `docs/PARITY-LEDGER.md`.
- `reqwest` entra en la fase 2 con `default-features = false` y `rustls-tls-webpki-roots`: sin
  `native-tls` (OpenSSL del sistema), sin `json` (se parsea con `serde_json`) y sin `gzip` ni
  `http2`, que el Campus no usa y son decodificadores de más que auditar.

## Manejo de errores

- Un fallo de una herramienta se devuelve como resultado de error de la herramienta
  (`isError: true`) con el texto del oráculo; no se convierte en error de protocolo, porque el
  cliente tiene que poder enseñar el mensaje.
- Un nombre de herramienta desconocido no se inventa: `Unknown tool: <nombre>`.
- Ningún mensaje incluye rutas del sistema, nombres de usuario ni variables de entorno.

## Qué garantiza la ventana nativa

- **Nace cerrada.** El modo por defecto de `campus-usc-ui` no tiene motor de acceso: ni sesión, ni
  datos, ni red. En ese modo no hay ningún botón que pida una sesión —ni entrar, ni reconectar, ni
  descargar el navegador— y la ventana lo dice. Los datos sintéticos solo se sirven con
  `--demostracion` o `--estado`, y ese modo lleva su aviso en la cabecera.
- **No guarda secretos.** No tiene ningún campo para un token, una cookie o una contraseña; en el
  estado, `credential` es la *ubicación* del secreto y no su valor. Una prueba comprueba que un
  documento que traiga un secreto no lo propaga a la pantalla.
- **No pide la credencial en ninguna pantalla.** La de configuración explica dónde la pone el motor
  (llavero `mcp-usc` / `moodle-session`, o archivo privado 0600 dentro de una carpeta 0700, o
  `USC_MOODLE_SESSION`), qué se guarda y cómo se borra, sin un cuadro de texto y sin un botón que
  borre algo. No lee el llavero ni el archivo privado: no tiene código para hacerlo.
- **No es un cliente académico.** No enseña cursos, ni notas, ni tareas, ni expediente, y no tiene de
  dónde sacarlos: ningún crate de la interfaz depende de `campus-core`, `campus-auth`, `campus-mail`,
  `campus-writes` ni `reqwest`. Una prueba lee los manifiestos y falla si alguien lo cambia.
- **No escribe.** Lo que se envía por defecto es `SoloLectura`: no hay peticiones de aprobación y
  cualquier decisión se rechaza. El diálogo de aprobación existe y se prueba con dobles, pero
  detrás no hay nada hasta que llegue `campus-writes`.
- **No abre nada sola.** Es un binario aparte, no lo lanza el servidor MCP, no se abre al listar
  herramientas y no deja procesos hijos: la prueba lo comprueba antes y después de cerrar.
- **No hereda el navegador de nadie.** No lee perfiles ni almacenes de cookies: no tiene código
  para eso.
- **Lo que pinta no lleva secretos.** Una prueba recorre el texto de la pantalla y falla si
  aparece `MoodleSession`, `wstoken`, `password`, `cookie` o una ruta del sistema.


## Qué revisar antes de aprobar la fase 2

Cuando el transporte pase a hablar con el Campus:

1. Que el token nunca aparezca en logs, ni en `Debug`, ni en un mensaje de error. En el oráculo eso
   se consigue silenciando `httpx`/`httpcore`; en Rust, no derivando `Debug` sobre la credencial y
   redactando en el saneado (que ya está portado y probado).
2. Que el saneado de resultados siga aplicándose **antes** de que el JSON llegue al agente, con sus
   tests de redacción de URL y de claves.
3. Que las escrituras no existan hasta que el modelo de confirmación esté portado y probado con
   dobles de prueba.
4. Que las fixtures reales estén anonimizadas y revisadas una a una antes de entrar al repositorio.
