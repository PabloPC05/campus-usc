# La sesión del Campus sin extensión: qué está documentado, qué no, y qué mecanismo es seguro

Estudio técnico de viabilidad, sin acceso real y sin datos de nadie. Responde a una pregunta concreta
—**¿puede el servidor MCP aprovechar la sesión del navegador habitual, sin navegador dedicado, sin
extensión y sin sacar credenciales de ningún sitio?**— y la respuesta corta va primero:

> **No con lo que la USC y los navegadores ofrecen hoy.** No existe ninguna interfaz soportada por la
> que un programa nativo use la sesión de tu navegador de siempre; la única que existió —el puerto de
> depuración del perfil vivo— Google la cerró en Chrome 136 *a propósito*, por ser el vector de robo
> de cookies. La forma **oficial** de usar la sesión del navegador habitual, sin extensión y sin
> exportar nada, es otra: una autorización OAuth 2.0/OIDC hecha en el navegador del sistema
> (RFC 8252), que devuelve a la aplicación un *código de autorización*, no una cookie. Eso exige que
> el proveedor registre y autorice un cliente, y hoy no consta que la USC lo haga ni lo publique.

Lo que sigue separa lo **documentado** de lo **no demostrado**, compara los cuatro caminos que quedan
sin extensión, y trae un prototipo mínimo —solo bucle local, datos inventados— que comprueba la parte
que sí depende de nosotros: que una lectura puede ocurrir **dentro** de un contexto propio sin que la
sesión cruce la costura.

## El requisito, y lo que se descartó

Pablo descartó explícitamente la línea de **extensión de navegador** (ni complemento, ni instalación,
ni Chrome/Firefox/Safari como plataformas de extensión). Este documento **no evalúa** ese camino ni
propone prototipos sobre él: aparece solo en la tabla de decisión, marcado como excluido, para que
quien lea el estudio sepa que se consideró y se dejó fuera por decisión, no por olvido.

Siguen en pie todas las restricciones anteriores: no se ha inspeccionado ningún perfil, llavero,
cookie ni sesión real; no se ha hecho ninguna petición autenticada; no se ha abierto la depuración del
navegador de nadie; y no se ha tocado la configuración personal de este equipo. El prototipo habla
solo con `127.0.0.1`, con valores de prueba inventados.

## Fuentes, y qué dice exactamente cada una

Todas son documentación pública de quien fabrica el navegador, el protocolo o Moodle. Las citas son
textuales; el enlace va a la fuente.

| Fuente | Qué dice, textualmente | Qué implica aquí |
| --- | --- | --- |
| Chrome for Developers, *Changes to remote debugging switches to improve security* (Will Harris, 2025-03-17) — <https://developer.chrome.com/blog/remote-debugging-port> | «Since App-Bound Encryption was enabled we've seen an increase in attackers using Chrome Remote Debugging to extract cookies» … «from Chrome 136 we're making changes … These switches will no longer be respected if attempting to debug the default Chrome data directory. These switches must now be accompanied by the `--user-data-dir` switch to point to a non-standard directory.» | **La sesión del perfil habitual no se puede alcanzar por depuración, y no por descuido: es una defensa declarada.** El mismo texto recomienda *Chrome for Testing* para automatizar. |
| Apple, *Testing with WebDriver in Safari* — <https://developer.apple.com/documentation/webkit/testing-with-webdriver-in-safari> | «Safari's WebDriver support for developers is turned off by default»; hay que ejecutar `safaridriver --enable` una vez y autorizar el servicio XPC; y en Sierra o anterior, *Develop > Allow Remote Automation*. | En Safari, automatizar es una **decisión del usuario con privilegios de administrador**, y abre una instancia de Safari; no hay atajo al perfil vivo. |
| Firefox Source Docs, *geckodriver — Profiles* — <https://firefox-source-docs.mozilla.org/testing/geckodriver/Profiles.html> | «The user will usually rely on geckodriver to generate a temporary, throwaway profile. These profiles are deleted when the WebDriver session expires.» / «Custom profiles can be provided … by appending `--profile /some/location` to the `args` capability, which will instruct geckodriver to use the profile in-place». | El camino soportado es **un perfil desechable**; usar el perfil de la persona *in place* está documentado como opción, no como recomendación, y es exactamente lo que este estudio no hace. |
| Apple, *ASWebAuthenticationSession* y *prefersEphemeralWebBrowserSession* — <https://developer.apple.com/documentation/authenticationservices/aswebauthenticationsession> | «A session that an app uses to authenticate a user through a web service.» (macOS 10.15+, iOS 12+). Y: «Set … to request that the browser doesn't share cookies or other browsing data between the authentication session and the user's normal browser session. **Safari always respects the request. In macOS, someone can choose a different default browser that might or might not respect the request.**» | Es la interfaz **oficial** que usa la sesión del navegador habitual: por defecto **comparte** las cookies con el navegador normal. Lo que devuelve a la app es la redirección de la autorización, no las cookies. |
| IETF, RFC 8252, *OAuth 2.0 for Native Apps* (2017) — <https://www.rfc-editor.org/rfc/rfc8252.txt> | §4: «the best current practice is to perform the OAuth authorization request in an external user-agent (typically the browser) rather than an embedded user-agent»; «Being able to use the existing authentication session in the browser enables single sign-on». §7.3: la redirección por bucle local es `http://127.0.0.1:{port}/{path}`. §8.12: un *embedded user-agent* puede «copy session cookies and use them to perform authenticated actions as the user». | El estándar **nombra** el objetivo de Pablo (reutilizar la sesión del navegador, un solo clic) y **prohíbe** el atajo (copiar cookies / webview con las credenciales dentro). La pieza que falta no es nuestra: es el cliente registrado. |
| Moodle, `public/login/token.php` (repositorio oficial `moodle/moodle`) — <https://github.com/moodle/moodle/blob/main/public/login/token.php> | Exige `$CFG->enablewebservices`, un servicio con `shortname` habilitado, y `username` + `password` por `POST`; el token se emite por usuario con `generate_token_for_current_user($service)`. | Un token de webservice es una **credencial oficial emitida al cliente**, pero nace de que la aplicación reciba usuario y contraseña: no es «un clic» y no es aceptable con SSO. |
| Moodle, `public/admin/tool/mobile/launch.php` y `public/admin/tool/mobile/classes/api.php` | El flujo oficial de la app de Moodle termina en `$location = "$urlscheme://token=$apptoken";` con `urlscheme` por defecto `moodlemobile`, y `get_config('tool_mobile', 'forcedurlscheme')` puede imponer otro. | Existe una vía oficial «SSO en el navegador → token a la app»… **para una app que el sitio haya decidido admitir**. Eso es una decisión de la universidad, no un ajuste local nuestro. |
| Moodle, `public/lib/classes/session/manager.php` | El nombre es `'MoodleSession'.$CFG->sessioncookie`; `'lifetime' => 0`; `cookiehttponly` vale `1` por defecto; `samesite` es `Lax`, y `None` cuando `\core_useragent::is_moodle_app()`. | La sesión es **una cookie de sesión de navegador** (`lifetime 0`), `HttpOnly`: precisamente las dos propiedades que hacen que «usarla desde fuera» signifique **extraerla**. |
| Moodle, `public/lib/setup.php:885` y `public/admin/settings/server.php:88` | `$CFG->sessiontimeout = 8 * 60 * 60` por defecto; `sessiontimeoutwarning` 20 min. | La caducidad la decide cada instalación: **no se puede prometer** una duración a la aplicación, y hay que tratarla como desconocida. |

## Lo que está documentado, en una frase cada cosa

1. **No hay interfaz soportada hacia la sesión del perfil habitual.** Chrome la bloqueó en 136; Safari
   pide habilitación explícita y una instancia propia; Firefox documenta perfiles desechables. Ningún
   sistema operativo ofrece una API para leer la sesión de un navegador ajeno.
2. **La forma oficial de usar la sesión del navegador es una autorización, no una cookie**
   (RFC 8252 §4, `ASWebAuthenticationSession`): se comparte la sesión del navegador, se hace SSO, y
   vuelve un código. Requiere un cliente registrado y PKCE para clientes públicos.
3. **La sesión de Moodle es una cookie de sesión `HttpOnly` con caducidad configurable** (8 h por
   defecto en el servidor). Cualquier diseño que la saque del navegador renuncia a `HttpOnly` y a la
   caducidad del navegador a la vez.
4. **Moodle sí tiene dos mecanismos oficiales de credencial para aplicaciones**: token de webservice
   (con usuario y contraseña) y SSO de la app móvil (con esquema de URL admitido por el sitio).
   Ninguno de los dos está disponible por autoservicio: los dos los habilita la administración del
   sitio.

## Lo que **no** está demostrado (y no se afirma)

- **Nada de la USC.** No se ha abierto `campusvirtual.usc.es`, ni una petición, ni una página. No
  sabemos si tiene webservices habilitados, ni servicios OAuth 2, ni app móvil admitida, ni qué
  identidad usa. El oráculo #34 trata una redirección a `microsoftonline.com` como «sesión no
  autenticada», lo que **sugiere** que el inicio de sesión se delega en Microsoft, pero no lo he
  comprobado contra el sitio y no lo afirmo.
- **Que la USC no emita tokens**: lo comprobó Pablo en las preferencias de su cuenta y no aparecía la
  opción. Es una observación suya sobre la interfaz de usuario, no una conclusión sobre lo que la
  universidad podría habilitar por convenio.
- **Coste de memoria de un contexto propio**: no medido. No se ha lanzado ningún navegador en este
  estudio (ver «Por qué no hay navegador en el prototipo»).
- **El comportamiento real de cada navegador** con un perfil desechable, con MFA, con «mantener la
  sesión iniciada», o al cerrar la ventana: no probado.
- **Que la autorización de Pablo habilite exportar la sesión fuera del navegador.** No lo habilita: su
  permiso es sobre *su* uso del Campus, no una licencia para mover material de autenticación. Por eso
  este estudio no propone ningún mecanismo que saque la sesión del contexto donde vive.

## Matriz de decisión (solo caminos sin extensión)

Criterios, en el orden en que importan aquí: **1)** ¿cumple el requisito (sin extensión)? **2)** ¿saca
la credencial fuera del navegador? **3)** ¿un clic tras la primera vez? **4)** ¿navegador habitual?
**5)** ¿qué falta y de quién depende?

| # | Mecanismo | Sin extensión | ¿Saca la credencial? | Un clic | Navegador habitual | Qué falta / de quién |
| --- | --- | --- | --- | --- | --- | --- |
| **M1** | Leer o depurar la sesión del perfil habitual | Sí, pero **imposible** | **Sí** | — | Sí | Nada: no existe interfaz. Chrome la cerró en 136; Safari y Firefox no la ofrecen. **Descartado.** |
| **M2** | Contexto propio aislado, **lecturas dentro del contexto** | **Sí** | **No** | Primera vez no; después sí | No: es un perfil suyo | Nada de terceros: lo escribimos nosotros, con auditoría. |
| **M3** | Contexto propio + **extraer la cookie** al cliente HTTP (lo que hace el oráculo #34) | Sí | **Sí** | Igual que M2 | No | Nada, pero **excluido por el requisito** y por `AUTH-SESION.md` (camino B). |
| **M4a** | Token de webservice de Moodle (`login/token.php`) | **Sí** | No: es una credencial emitida | **No**: hay que teclear usuario y contraseña | No | Administración del sitio (`enablewebservices` + servicio) **y** que la USC acepte contraseña en lugar de SSO. |
| **M4b** | SSO de la app móvil de Moodle (`launch.php` → esquema de URL) | **Sí** | No: token emitido | **Sí** | **Sí**, el del sistema | Que la USC habilite el servicio y **admita el esquema de esta app** (`forcedurlscheme`). Decisión institucional. |
| **M4c** | OAuth 2.0/OIDC de cliente público + redirección por bucle local (RFC 8252), abierto con `ASWebAuthenticationSession` o el navegador del sistema | **Sí** | No: vuelve un código | **Sí** | **Sí** | Un `client_id` registrado y PKCE. Hoy no consta que exista para la USC. **El objetivo correcto.** |
| **M5** | Extensión de navegador + mensajería nativa | No | No (haría la petición ella) | Sí | Sí | **Excluido por Pablo.** No evaluado, no prototipado. |

Lectura de la matriz: **el único renglón que cumple a la vez «sin extensión», «un clic» y «navegador
habitual» es M4b/M4c**, y los dos dependen de una decisión de la universidad. M2 es el único que
podemos hacer nosotros, y su precio es justo el que Pablo quería evitar: un contexto propio.

## El coste de un contexto propio, sin adornos

- **Memoria**: es un proceso de navegador completo por sesión. No lo he medido; lo que sí es seguro es
  que no es «un hilo más» y que compite con el navegador que la persona ya tiene abierto.
- **Navegador que haya que tener**: en macOS, Windows y Linux hay Chrome, Edge, Brave o Chromium con
  casi total seguridad; Safari existe solo en macOS y no habla el mismo protocolo. Empaquetar un
  navegador propio (Chrome for Testing) significa **decenas o cientos de MB** de descarga —el oráculo
  #34 cifra Playwright con sus navegadores en «unos 160 MB»— y una actualización que mantener.
- **Una ventana más**, o ninguna si va sin cabeza; pero el proceso existe igual.
- **Un perfil en disco con una sesión real dentro**: la aplicación no la lee (eso es M2, no M3), pero
  el fichero está ahí, con la superficie de un perfil de navegador. Eso hay que decirlo en la interfaz,
  no esconderlo.
- **Un modo de fallo nuevo**: la persona cierra la ventana y la lectura deja de funcionar. El diseño
  tiene que decir eso con un error tipado, no con un fallo raro.

## Recomendación

1. **Objetivo a pedir, por escrito y sin rodeos: M4c** (o M4b si la USC prefiere su app móvil como
   vehículo). Es la única forma de tener «un clic, navegador habitual, sin extensión, sin secretos
   fuera del navegador» que además está **escrita en un estándar**. La petición concreta es: cliente
   público OAuth 2.0/OIDC con redirección `http://127.0.0.1:{puerto}/…` y PKCE, o admisión del esquema
   de URL de esta aplicación en `tool_mobile`. No se pide nada que la universidad no pueda dar.
2. **Mientras eso no exista, no se conecta nada.** El estado correcto es el que ya tiene el motor
   Rust: `ProveedorBloqueado` / `no_flow`, con el motivo escrito. Un adaptador que finge es peor que
   uno que dice que no.
3. **Si hace falta un mecanismo propio antes de esa respuesta, M2** —contexto aislado con las lecturas
   *dentro*— es la única opción legítima, y hay que aceptar su coste. **M3 no**: extraer la cookie es
   exactamente lo que este estudio descarta, y es lo que hace hoy el oráculo Python de #34
   (`system_browser.capture_session`), que por eso no debe promocionarse a producto.
4. **M1 y M5, fuera.** M1 no existe y M5 está excluido.

## El prototipo: qué prueba, y qué no

[`tests/contexto_propio.rs`](../crates/campus-auth/tests/contexto_propio.rs) — 8 pruebas, sin
navegador, sin red salvo bucle local, con valores de prueba inventados.

Lo que **sí** prueba:

- la lectura ocurre **dentro del contexto**: lo único que la aplicación le pide es la función y el
  curso, y lo único que recibe es el cuerpo; el valor de sesión solo lo conoce el contexto;
- la **guarda de alcance** 2025/2026 corre **antes** del contexto: un curso no declarado no produce ni
  una petición (se comprueba en el servidor, no en el mensaje);
- el contexto **solo atiende la lectura declarada**: una función nombrada por el cliente no sale a la
  red;
- con el contexto **cerrado** la lectura falla con `SinSesion` y no hay ningún otro camino: la función
  que lee no tiene con qué ir a buscar una credencial;
- la **rotación** es del contexto: tras rotar, la aplicación lee igual y sigue sin ver el valor, y el
  valor viejo ya no vale en el servidor (se comprueba con un contexto atrasado que recibe `401`);
- una respuesta que **intenta entregar material de sesión** (`sesskey` en el cuerpo) **se rechaza**, y
  el error nombra la clave, nunca el valor;
- cerrar la sesión a mitad **descarta la respuesta** con el vigilante que ya existe
  (`TransporteVigilado` → `GeneracionCambiada`);
- el contexto **solo habla con `127.0.0.1`**: no hay parámetro para otro destino.

Lo que **no** prueba, y no debe leerse como si lo hiciera:

- no hay navegador: el contexto es un doble que habla HTTP/1.1 a mano por `std::net`;
- no hay cookies reales ni Moodle: el valor de prueba viaja en una cabecera inventada, porque lo que
  se estudia es **quién puede ver el valor**, no cómo lo transporta Moodle;
- no hay ninguna petición autenticada, ni a la USC ni a ningún sitio;
- no mide memoria, ni latencia, ni arranque de un navegador.

### Evidencia de ejecución

```bash
cd rust
cargo test -p campus-auth --test contexto_propio --locked
cargo test -p campus-auth --locked
cargo clippy -p campus-auth --test contexto_propio --locked -- -D warnings
cargo fmt -p campus-auth -- --check
```

Salida del 2026-12-15 en macOS (esta máquina):

```
running 8 tests
test el_contexto_solo_habla_con_bucle_local ... ok
test una_funcion_que_el_contexto_no_atiende_no_sale_a_la_red ... ok
test un_curso_fuera_de_la_lista_2025_2026_no_llega_ni_al_contexto ... ok
test con_el_contexto_cerrado_la_lectura_falla_sin_red_y_sin_otro_camino ... ok
test una_respuesta_que_intenta_entregar_la_sesion_se_rechaza ... ok
test la_lectura_ocurre_dentro_del_contexto_y_no_devuelve_ninguna_credencial ... ok
test la_rotacion_es_del_contexto_y_la_aplicacion_no_ve_ningun_valor ... ok
test cerrar_la_sesion_a_mitad_descarta_la_lectura_en_vuelo ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

- `cargo test -p campus-auth --locked`: **248 pruebas pasadas, 0 en rojo** (eran 240; las 8 nuevas son
  las de este fichero). El fichero nuevo se ejecutó dos veces más, sin intermitencias.
- `cargo clippy … -D warnings` y `cargo fmt -- --check`: limpios.
- **No ejecutado**: Windows, Linux, y la CI de macOS Intel (el encargo pide no esperarla). Nada de esto
  dice cómo se comportan esos sistemas.

### Por qué no hay navegador en el prototipo

Por tres motivos, y los tres son decisiones:

1. **El requisito excluye los navegadores como plataforma** de este trabajo; lanzar uno para medir su
   memoria habría sido útil para una decisión que, hoy, no toca tomar: sin M4 el mecanismo no existe.
2. **Un navegador en la suite de pruebas** obligaría a depender de uno instalado en la máquina de CI,
   y en macOS Intel la cola de CI es justo lo que el encargo pide no esperar.
3. **Lo que hay que probar no es el navegador, es la costura.** Que el valor de sesión no pueda salir
   del contexto es una propiedad de nuestros tipos; un navegador de verdad no la mejora.

## Qué se puede reutilizar del motor Rust

| Pieza | Estado | Qué aporta a M2 |
| --- | --- | --- |
| `campus_core::alcance::Alcance` | ya en `main` | la guarda 2025/2026 **antes** de la red. **Usada en el prototipo** |
| `campus_auth::TransporteCampus` | ya en `main` | la costura exacta: un contexto propio es **un transporte más**, sin cambiar el dominio |
| `campus_auth::vigia::TransporteVigilado` + `generacion::Generaciones` | ya en `main` | descartar la respuesta de una sesión que cambió mientras volaba. **Usado en el prototipo** |
| `campus_auth::flujo` (`AbrirOficial`/`RecogerSesion`/`ValidarSesion`) | ya en `main`, sin implementación real | el sitio donde encajaría un `ContextoAislado`; hoy no acepta rutas de perfil personales **por diseño**, y M2 lo mantiene así |
| `campus_auth::fuente` + `credencial` | ya en `main` | **no hace falta en M2**, y esa es la gracia: sin credencial en el proceso no hay nada que rotar ni que filtrar |
| `campus_auth::motor` + `contrato` | ya en `main` | el documento de estado ya tiene `browser_window`/`system_browser`/`bundled_browser` y un motivo por el que no hay flujo: M2 encaja como un motivo más (`contexto_propio`), no como una pantalla nueva |
| `campus_auth::almacen` (`SoloLlavero`) | ya en `main` | en M2 no se guarda ninguna credencial; si algún día M4 emite un token, el llavero ya está y no hay que inventarlo |

Lo que **no** se reutiliza: `http::TransporteHttp`. Es el cliente con credencial en el proceso, y es
justo lo que M2 evita.

## Siguiente paso

1. **Decidir**: ¿se pide M4c/M4b a la USC por escrito, o se acepta el coste de M2 mientras tanto? Es
   una decisión de Pablo, no técnica, y conviene tomarla antes de escribir una línea más.
2. **Si M4**: preparar la petición (qué cliente, qué redirección, qué PKCE) y, hasta la respuesta,
   dejar el motor como está: bloqueado y diciéndolo.
3. **Si M2**: convertir la costura del prototipo en una pieza real de `campus-auth` —un
   `ContextoAislado` inyectado, con la misma guarda de alcance delante y sin ningún método que
   devuelva la sesión— y escribir el adaptador por plataforma **con su auditoría independiente**
   antes de distribuirlo.
4. **En cualquier caso**: allowlist 2025/2026 estricta antes de red, y ninguna prueba contra el Campus
   real sin autorización legítima e integración auditada.

## Lo que este documento no es

No es una prueba de compatibilidad con la USC, no es una autorización para acceder a nada, y no afirma
que el mecanismo recomendado funcione hoy: describe qué está documentado por quien fabrica cada pieza,
qué falta, y cuál sería la forma segura de tenerlo el día que exista.
