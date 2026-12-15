# Seguridad del piloto: lo que no se toca

Este documento existe porque el piloto es una migración de una herramienta que maneja datos de un
alumno real. El criterio es sencillo: **el piloto no accede a la cuenta de nadie.** Tiene el
mecanismo para guardar una sesión en el llavero del sistema —eso cambió en esta fase— pero el
binario que se distribuye no obtiene ninguna: el adaptador de acceso está bloqueado a propósito.

Este documento decía antes que el piloto no usaba el llavero del sistema porque no había `keyring`.
Eso ya no es verdad y está corregido abajo: lo que hay es una dependencia nueva, un backend por
plataforma y una política que falla cerrada. El resto de la lista sigue igual.

## Lo que el piloto no hace

| Prohibido | Cómo se garantiza |
| --- | --- |
| Hablar con la USC | el único cliente HTTP es `reqwest` con `rustls` y las raíces dentro del binario, y solo lo usa `campus-auth::http` con su política de destinos; el binario MCP sigue sobre el transporte sintético y el acceso oficial está bloqueado (`no_flow`) |
| Leer cookies del navegador | no hay lector de perfiles ni de almacenes de cookies. `contrato` deja `safari_exporter` y `safari_allowed` en `false` siempre, también con opt-in, y el flujo no tiene ninguna ruta al navegador personal |
| Iniciar sesión por una persona | no hay ningún parámetro de usuario, contraseña ni MFA: `Peticion` tiene dos campos y `Apertura` tiene cuatro. Ver [`LOGIN-OFICIAL.md`](LOGIN-OFICIAL.md) |
| Saltarse o automatizar MFA | no hay ningún camino en el código que produzca un código de segundo factor; se escribe en la web de la USC |
| Abrir navegador o ventana por su cuenta | la ventana del Campus es `campus-usc-ui`, un binario aparte que solo se ejecuta a mano, y la apertura del navegador es una costura inyectada (`AbrirOficial`) que este crate no implementa |
| Arrancar un daemon o un servidor de red | `serve` vive mientras viva stdin; `campus-motor` es un filtro de líneas que muere al cerrarse la entrada; no hay `bind`, ni hilos de fondo, ni temporizadores |
| Tocar correo real | `campus-mail` trae el contrato y los adaptadores, pero **no** un cliente de red: solo los traits `ConexionHttp` y `CanalImap`; sin token real, sin OAuth y sin ruta a un buzón |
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
ninguna función de red ni crea ninguna tarea que lo haga, y un binario en reposo no tiene sockets ni
CPU (lo mide `tools/bench/medir.py`, que lee `cputime` en una ventana de 3 s).

### Las pruebas abren un socket, y es de loopback

`tests/idp_sintetico.rs` y `tests/soporte_idp/mod.rs` levantan un «Moodle» de juguete en
`127.0.0.1:0` y le hablan HTTP/1.1 a mano por `std::net`. Es la única red de todo el árbol de Rust, no
sale del equipo, no tiene TLS ni nombre de host, y los datos son inventados: usuario `alumno`,
contraseña `clave-de-juguete`, cuenta `4242`, cookies `ficticia-…`. La biblioteca no abre sockets; el
binario tampoco.

## Lo que hay dentro del binario

Fixtures escritos a mano y compilados con `include_str!`:

- tres cursos, cuatro eventos, dos respuestas de calificaciones y una respuesta de `site_info`;
- una cuenta sintética, `userid = 4242`, que no existe en la USC;
- una nota con la clave `token` a propósito, para demostrar que el saneado la redacta, y una URL
  con `wstoken=secreto123` a propósito, para demostrar lo mismo.

Ningún dato procede de una cuenta real y ninguno se ha copiado de una respuesta del Campus.

## `#![forbid(unsafe_code)]`

Los diez crates lo llevan. Las dependencias no: `tokio`, `rmcp`, `serde`, `reqwest`, `eframe` y
`keyring` tienen su propio código `unsafe` auditado por sus autores, y el enlace con `libdbus-1` y con
el Keychain va por ahí. Este piloto no añade ninguno: los permisos de Windows se cierran lanzando
`icacls` con `std::process::Command`, no con llamadas al sistema.

## Escrituras

`campus-writes` tiene el modelo de confirmación y el primer lote de escrituras de la fase 3, y **no
está conectado al servidor**: ningún cliente ve una herramienta que escriba. Corre solo contra el
proveedor simulado, su modo por defecto es solo lectura y sin aprobador humano no ejecuta nada. Ver
`SAFE-WRITES.md`.

## Dependencias

- Fijadas por versión exacta en el workspace y con `Cargo.lock` commiteado; la CI compila con
  `--locked`.
- Trece dependencias directas externas en total (`rmcp`, `tokio`, `serde_json`, `rust_decimal`,
  `unicode-normalization`, `caseless`, `thiserror`, `sha2`, `getrandom`, `reqwest`, `keyring`,
  `eframe` y `egui_kittest`, la última opcional para generar capturas). `serde` llega como dependencia de `serde_json`. `sha2` y `getrandom` son de
  `campus-writes` y ya estaban en el grafo; `reqwest` es el transporte HTTP de la fase 2, con
  `rustls` y sin `openssl` ni `native-tls`; `keyring` es el llavero del sistema, con un backend por
  plataforma y `crypto-rust` para dejar OpenSSL fuera del árbol.
- `serde_json` con `preserve_order` es deliberado: el orden de las claves es parte del contrato con
  el oráculo, no un detalle de presentación.
- Sin `chrono`: la base de datos de husos horarios se sustituye por la regla europea con ventana
  declarada.
## Manejo de errores

- Un fallo de una herramienta se devuelve como resultado de error de la herramienta
  (`isError: true`) con el texto del oráculo; no se convierte en error de protocolo, porque el
  cliente tiene que poder enseñar el mensaje.
- Un nombre de herramienta desconocido no se inventa: `Unknown tool: <nombre>`.
- Ningún mensaje incluye rutas del sistema, nombres de usuario ni variables de entorno. El error de
  `keyring` es `#[non_exhaustive]` y su `Display` es suyo: no se filtra al usuario. Solo salen dos
  variantes propias, «no está disponible» (con un motivo fijo) y «falló».
- Un error de sesión es `{code, message, action}`, con códigos estables (`keyring_unavailable`,
  `no_session`, `session_expired`, `no_flow`, `needs_person`, …) y sin el valor de nada.
- Entrar y cerrar sesión toman el mismo cerrojo entre procesos sobre `<config>/sesion.json.lock`, y
  la comprobación de generación va dentro. Si el cerrojo no se consigue en cinco segundos, las dos
  **fallan cerrado** con `cancelled` y el detalle de `sesion::MOTIVO_ESTADO_OCUPADO`, sin escribir
  nada. No se aplica aquí la decisión de #40 de «escribir igual»: lo que se resucitaría es una sesión
  que alguien acaba de cerrar.

## Riesgos residuales conocidos

El informe de validación [`AUDIT-AUTH.md`](AUDIT-AUTH.md) es el documento que recoge la ejecución
real y los hallazgos con su severidad. A fecha de esta pasada quedan **dos abiertos, los dos de
severidad baja**, y ninguno es un secreto expuesto:

| Id | Qué es | Alcance real |
| --- | --- | --- |
| R-1 | con `USC_CREDENTIALS_KEYRING=optional`, una **lectura** puede adoptar una copia en claro en el llavero fuera del cerrojo del estado, así que una cookie puede volver después de un cierre | inalcanzable con la política de serie: `leer_con_peticion` corta antes de `adoptar`. Hace falta pedir la política `Consistente`, tener una copia en claro con marca más nueva y solapar la lectura con el cierre. Sin prueba que lo ejercite |
| H-6 | un aviso de `rustdoc` en `campus-core/src/html.rs:9`, preexistente y de otro crate | no afecta a compilar, ni a distribuir, ni a la seguridad; `cargo doc` sale con código 0 |

Los cinco hallazgos anteriores (H-1 a H-5) están **cerrados** y verificados en el código: la prueba
que estaba en rojo, la sesión que podía resucitar tras revocar o cerrar, el TOCTOU al apartar un
cerrojo abandonado, el aviso de rotación dado antes de comprobar la generación, y los permisos de
más que dejaba `--pruebas`. El detalle, con `fichero:línea`, está en el informe.

Lo que este documento no puede afirmar, y el informe dice en su sección 7: ningún llavero real se ha
leído ni escrito, Windows y Linux no se han ejecutado, la exclusión mutua entre procesos se prueba
con dos instancias en un proceso y no con dos procesos, y la CI no se ha visto correr.

## Qué garantiza la ventana nativa

- **No guarda secretos.** No tiene ningún campo para un token, una cookie o una contraseña; en el
  estado, `credential` es la *ubicación* del secreto y no su valor. Una prueba comprueba que un
  documento que traiga un secreto no lo propaga a la pantalla.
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

1. **La decisión de la pila TLS.** El paso de CI prohíbe `rustls` hoy. Cuando entre el transporte
   HTTP con `rustls` (rama `rust/academic-http`), ese paso **fallará a propósito** hasta que alguien
   decida y justifique qué se permite. No se afloja sin argumento.
2. Que el token nunca aparezca en logs, ni en `Debug`, ni en un mensaje de error. En el oráculo eso
   se consigue silenciando `httpx`/`httpcore`; en Rust, no derivando `Debug` sobre la credencial y
   redactando en el saneado (que ya está portado y probado).
3. Que el saneado de resultados siga aplicándose **antes** de que el JSON llegue al agente, con sus
   tests de redacción de URL y de claves.
4. Que las escrituras no existan hasta que el modelo de confirmación esté portado y probado con
   dobles de prueba: hoy `writes.enabled` va en `false` a propósito.
5. Que las fixtures reales estén anonimizadas y revisadas una a una antes de entrar al repositorio.
6. Que el llavero real se pruebe en los tres sistemas antes de prometer que guarda. Hoy se comprueba
   que el backend está compilado; que lea y escriba, solo lo prueba un doble.

El reparto de responsabilidades del acceso interactivo —qué hace la aplicación, qué haces tú y qué no
hace nadie— está en [`LOGIN-OFICIAL.md`](LOGIN-OFICIAL.md). El estado técnico, en
[`AUTH-SESION.md`](AUTH-SESION.md).
