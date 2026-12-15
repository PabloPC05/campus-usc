# Acceso soportado: qué mecanismo existe, qué usa esta aplicación y qué falta

Este documento responde a una pregunta concreta y la responde con fuentes: **¿por dónde puede
entrar esta aplicación en el Campus Virtual de la USC sin capturar contraseñas, sin leer el navegador
de nadie y sin inventarse un cliente que la universidad no autorizó?** La respuesta corta es que el
único mecanismo que esta aplicación puede usar hoy es **una credencial que el propio sitio emite
para la cuenta de la persona** —un token de servicio web de Moodle—, y que usarla exige que el sitio
la emita. No hay una vía OAuth/OIDC de terceros demostrada, y este documento no la supone.

Lo que sigue separa tres cosas que es fácil confundir: lo que existe en el estándar del producto
(Moodle), lo que existe en esta aplicación, y lo que se ha **demostrado** con pruebas. Nada de la
tercera columna toca el Campus real.

## 1. Los mecanismos que existen, con su fuente

| Mecanismo | Qué es | Fuente | ¿Lo puede usar esta aplicación? |
| --- | --- | --- | --- |
| **CAS de la USC** | La entrada al Campus se delega en un servicio centralizado de identidad (`login.usc.es/cas/login?service=https://cv.usc.es/login/index.php`), con SIR/RedIRIS y firma electrónica entre las opciones | [Sistema de identificación centralizado (USC)](https://login2.usc.gal/cas/login?locale=es), [Campus Virtual (USC)](https://www.usc.gal/en/campusvirtual) | **No directamente**: es el SSO del navegador. Serviría solo abriendo una ventana y leyendo su perfil, que es el camino B de [`AUTH-SESION.md`](AUTH-SESION.md) y no está escrito ni autorizado |
| **Token de servicio web de Moodle** (`wstoken`) | Credencial por usuario para `webservice/rest/server.php`; el administrador decide qué servicio y qué funciones expone; el usuario puede ver y regenerar su clave | [Web services · MoodleDocs](https://docs.moodle.org/503/en/Web_services), [Web services FAQ](https://docs.moodle.org/502/en/Web_services_FAQ) | **Sí**, siempre que el sitio lo emita para esta cuenta y este uso. Es lo que usa esta aplicación: método `pasted_rest_token` |
| **Tokens personales de acceso** | Desde Moodle 5.3, cada usuario autenticado puede crear tokens con caducidad y ámbitos (`moodle/api:createtoken`), pensados justo para «una app o un guion» | [Personal access tokens · MoodleDocs](https://docs.moodle.org/503/en/Personal_access_tokens) | **Sí, si el sitio está en 5.3 o posterior y no ha retirado la capacidad.** No se puede suponer: hay que verlo en la cuenta |
| **App oficial de Moodle (OAuth 2 / SSO móvil)** | El sitio configura un servicio OAuth 2 y la app móvil recibe un token tras el consentimiento en el navegador; el sitio tiene que habilitar servicios móviles y, con SSO, proteger `login/token.php` de forma compatible | [Moodle app guide for admins](https://docs.moodle.org/503/en/Moodle_app_guide_for_admins), [OAuth 2 services](https://docs.moodle.org/503/en/OAuth_2_services) | **No**: es el cliente de la app oficial. Reutilizar su OAuth o su token sería usar credenciales de otro cliente, y registrar uno propio exigiría que la USC lo autorizara |
| **`login/token.php` con usuario y contraseña** | El script clásico que devuelve un token a cambio de las credenciales | [Web services FAQ](https://docs.moodle.org/502/en/Web_services_FAQ) | **No**: obligaría a que la aplicación recibiera la contraseña. Está prohibido por diseño y por esta fase |
| **Cookie de sesión del navegador** (`MoodleSession`) | La sesión del navegador, válida para la web y el AJAX del propio Moodle | `core/src/campus_usc_core/session_auth.py` (`import_session_cookie`) en el oráculo | **No en esta fase**: es material de autenticación de un sitio. El oráculo lo acepta pegado por la persona y validado; aquí no se ofrece, y leerlo de un perfil de navegador está fuera de alcance |

Lo que la tabla deja claro, y conviene decir sin adornos: **el mecanismo compatible no lo decide esta
aplicación, lo decide el sitio.** Si `cv.usc.es` no emite tokens para una cuenta de estudiante, no hay
camino soportado por mucho que el código esté escrito.

## 2. Qué hace esta aplicación, exactamente

El camino implementado es corto y se puede leer entero:

1. **La persona obtiene el token en su propia cuenta del Campus**, en su navegador, con su sesión y
   su segundo factor. La aplicación no participa en ese paso y no lo ve.
2. **Lo entrega por la entrada estándar**, no por un argumento:
   `campus-motor --guardar-token` lee una línea de `stdin`. Un token en `argv` acabaría en el
   historial del shell y en la lista de procesos, así que no se acepta ahí.
3. **Se valida la forma y se guarda** en el llavero del sistema (o en el archivo privado `0600` solo
   si alguien pide la política `optional`, que **no** es la de serie). La sesión queda con método
   `pasted_rest_token` y **sin cuenta**, porque un token no lleva el `userid` dentro y averiguarlo
   sería una petición de red en el único sitio que no hace ninguna.
4. **El transporte la pide en cada petición** (`acceso::FuenteDeSesion`), así que cerrar sesión,
   revocar o caducar deja de mandarla en la siguiente; y la generación se vuelve a mirar **después**
   de leer el secreto.
5. **La lectura vertical** (`vertical::LecturaVertical`) comprueba la allowlist **antes** de la red,
   y comprueba también, al construirse, que el tope de curso académico que declara el fichero no pasa
   del que admite el programa (2025/2026): el tope del fichero acota los cursos del fichero, no al
   programa, así que un fichero que se declare 2026/2027 se rechaza aunque cumpla su propia regla,
   verifica la identidad con la primera petición, compara el curso académico observado con el
   declarado y lee `core_course_get_contents`. Si la sesión cambia por el medio, la respuesta se
   descarta con `generacion_cambiada`.

Lo que **no** existe en el código, y no por disciplina sino por forma: ningún campo donde poner una
contraseña, ningún lector de perfiles de navegador, ningún cliente OAuth propio, ninguna ruta que
acepte una sesión desde una variable de entorno.

## 3. Qué está demostrado y qué no

| Comprobación | Estado | Con qué |
| --- | --- | --- |
| El token pegado llega al almacén y a la petición | **demostrado** | `crates/campus-auth/tests/acceso_local.rs` (7 pruebas, llavero en memoria) |
| El formulario que viaja es el que espera Moodle (`wstoken`, `wsfunction`, `moodlewsrestformat`) | **demostrado** | `tests/vertical.rs` contra `MoodleFicticio` en `127.0.0.1`, y `tests/http_bucle_local.rs` |
| La allowlist corta antes de la red | **demostrado** | `tests/vertical.rs`: cero llamadas para un curso no declarado |
| Un curso con otro año, o sin año legible, no se lee | **demostrado** | `tests/vertical.rs` |
| Cerrar sesión a mitad invalida la respuesta | **demostrado** | `tests/vertical.rs` (transporte que cierra la sesión al pedir la identidad) |
| El contrato del motor (`state.lectura`, `read_preflight`, `read_course`) | **demostrado** | `tests/vertical.rs` y `crates/campus-cli/tests/motor_lectura.rs` (binario real, `--pruebas`) |
| Que la USC emita un token para esta cuenta | **NO demostrado** | requiere la cuenta de la persona y el sitio; ver § 4 |
| Que la lectura devuelva el contenido de una asignatura real | **NO demostrado** | ninguna prueba ha hablado con el Campus |

Y una precisión sobre el formato: **un token no es una sesión de navegador**. Con token se va por
`webservice/rest/server.php`; no hay `sesskey`, no hay AJAX y no hay escrituras. Esta rama no
ofrece escrituras.

## 4. El preflight que queda pendiente, y qué tiene que hacer la persona

Todo lo de esta sección lo hace Pablo en su equipo, con su cuenta. **Nada de esto se pide por chat,
ni el token se pega en una conversación, ni se manda a nadie.**

1. **Comprobar si el sitio emite credenciales para su cuenta.** En el Campus, menú de usuario →
   Preferencias → Seguridad (claves) o «Tokens de acceso personal», según la versión. Si la página
   existe y deja crear un token, el mecanismo está disponible; si no existe o no deja, **ahí termina
   el camino** y no se improvisa otro (ver § 5).
2. **Anotar qué funciones habilita ese token.** Lo que esta lectura necesita es
   `core_webservice_get_site_info`, `core_course_get_courses_by_field` y `core_course_get_contents`.
   Si el servicio del token no las expone, la lectura devolverá `funcion_no_disponible` y no hay
   nada que forzar desde aquí.
3. **Decidir el identificador y el año de la asignatura autorizada** (curso 2025/2026) y escribirlos
   en la autorización de alcance, a mano:
   ```json
   {
     "curso_maximo_autorizado": "2025/2026",
     "cursos": [
       {"course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura autorizada"}
     ]
   }
   ```
   El `91001` es un ejemplo: el identificador real lo pone Pablo. Un fichero que declare 2026/2027
   como curso —o como **tope**, aunque se lo suba él mismo— **no se carga** (sale con 78): el
   programa compara el tope del fichero con el que soporta (2025/2026) y no acepta que el fichero se
   lo suba.
4. **Comprobar que la autorización se lee bien, sin red**: `campus-mcp-rs doctor --alcance RUTA`.
5. **Guardar el token por la entrada estándar**, sin que quede en el historial:
   `campus-motor --guardar-token` y pegar la línea. Responde
   `{"type":"acceso","guardado":true,"metodo":"pasted_rest_token",...}` sin imprimir el valor.
6. **Pedir el preflight**, que no toca la red: `{"command":"read_preflight","course_id":91001}`.
7. **Pedir la lectura**: `{"command":"read_course","course_id":91001}`. Es la primera petición real.

Si en el paso 1 no hay tokens, o en el 2 faltan funciones, **se para aquí**: el bloqueo es del sitio,
no del código, y así se documenta.

## 5. Bloqueos exactos, y qué significan

| Síntoma | Código | Qué significa | Qué se puede hacer |
| --- | --- | --- | --- |
| La página de tokens no existe o no deja crear | — (preflight) | El sitio no expone el mecanismo para esta cuenta | Nada por esta vía. El camino A de `AUTH-SESION.md` (servicio de fichas autorizado) no existe hoy |
| El token no habilita una función | `funcion_no_disponible` | El servicio del token es de mínimo privilegio y no incluye esa función | Pedir un token con el ámbito o el servicio que la incluya, o leer menos |
| El Campus rechaza el token | `credencial_rechazada` | No vale, caducó o es de otra cuenta | Conseguir otro token. No se reintenta en bucle |
| La ficha del curso no dice el año, dice otro o dice dos a la vez | `fuera_de_alcance` | No se puede verificar que sea 2025/2026 | No se lee: el año no se deduce, y un año ambiguo no es un año |
| La autorización declara un tope por encima de 2025/2026 | `fuera_de_alcance` (y el binario sale con 78) | El tope del fichero no puede subir el del programa | Corregir la autorización: esta fase solo lee el curso 2025/2026 |
| No hay credencial guardada | `sin_sesion` | Falta el paso 5 del preflight | Guardar el token |
| La sesión se cerró durante la lectura | `generacion_cambiada` | La respuesta es de una sesión que ya no existe | Repetir la lectura |

Ninguno de estos códigos devuelve la credencial ni el contenido leído. El único dato que puede
aparecer en el texto es el identificador de curso que se pidió, que es el de la autorización y no
algo que venga del Campus.

## 6. Dónde está cada pieza

| Pieza | Fichero |
| --- | --- |
| El token pegado, su validación y el flujo local | `crates/campus-auth/src/acceso.rs` |
| La fuente de credencial que consulta el almacén en cada petición | `crates/campus-auth/src/acceso.rs` (`FuenteDeSesion`) |
| El método `pasted_rest_token` y la sesión sin cuenta | `crates/campus-auth/src/sesion.rs` |
| La lectura vertical: allowlist, generación, identidad y contenido | `crates/campus-auth/src/vertical.rs` |
| Las dos órdenes y el bloque `lectura` del documento | `crates/campus-auth/src/motor.rs` |
| El binario, `--guardar-token`, `--alcance` y los códigos de salida | `crates/campus-cli/src/bin/campus-motor.rs` |

## 7. Lo que este documento no autoriza

- **No autoriza la lectura real.** La autoriza Pablo, con la asignatura identificada, y la ejecuta
  quien tenga ese papel; el procedimiento está en [`VALIDACION-2025-26.md`](VALIDACION-2025-26.md).
- **No promete un login universal.** Un token manual no es «entrar con la USC»: es una credencial
  emitida para un uso concreto. Si el sitio no la emite, no hay acceso.
- **No toca credenciales de nadie.** Ninguna prueba de esta rama lee ni escribe el llavero real, y
  `crates/campus-auth/tests/sin_llavero_real.rs` lo comprueba en cada `cargo test`.
