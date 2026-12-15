# Transporte HTTP y lecturas P1: lo que hay, lo que no y a quién le toca

Este documento es el contrato de la fase 2 en el piloto Rust. Explica qué se ha construido, qué
decisiones la atan al oráculo Python, qué diferencias quedan declaradas y qué tiene que hacer cada
agente de la migración para enchufar lo suyo sin tocar lo ajeno.

No hay ni una llamada a la USC en este trabajo: todo se prueba contra un Moodle ficticio en
`127.0.0.1` y contra payloads sintéticos escritos a mano.

## 1. Las cinco piezas

| pieza | dónde | qué hace |
| --- | --- | --- |
| política de destinos | `campus-auth/src/http/politica.rs` | a quién se puede pedir: `https` y `cv.usc.es` en el producto; bucle local solo en pruebas |
| cliente HTTP | `campus-auth/src/http/cliente.rs` | REST con token y AJAX con sesión, tiempos, techo de bytes, un reintento con `Retry-After`, errores del oráculo |
| adaptador síncrono | `campus-auth/src/http/sincrono.rs` | el trait `TransporteCampus` (síncrono) sobre el cliente async, con su runtime en un hilo |
| contrato de credencial | `campus-auth/src/credencial.rs`, `redaccion.rs` | de dónde sale la credencial, cómo se mantiene opaca y cómo se redacta |
| lecturas y registro | `campus-auth/src/lecturas.rs`, `campus-protocol/src/{registro,p1}.rs` | 17 lecturas P1 y la tabla que las despacha |

## 2. Los dos motores, sin presuponer REST

El oráculo no asume que la cuenta tenga el webservice habilitado; usa **dos** caminos y elige
según la credencial. El transporte hace lo mismo:

- **REST** (`webservice/rest/server.php`): `POST` con formulario, argumentos aplanados con
  corchetes (`options[0][name]`), `wstoken`, `wsfunction` y `moodlewsrestformat=json`. Un `302` se
  trata como credencial rechazada; el cuerpo se lee con techo aunque el servidor no declare
  `Content-Length`.
- **AJAX** (`lib/ajax/service.php?sesskey=…&info=…`): cuerpo JSON con
  `[{index, methodname, args}]`, cabecera `X-Requested-With: XMLHttpRequest` y la cookie de
  Moodle. Es el camino cuando no hay token oficial. Un `401`, un `403`, una redirección a
  `/login/` o una página de login con `200` son sesión caducada, no un error de red.
- **Lotes**: hasta 50 llamadas de la misma función en una petición AJAX (`invocar_lote`), igual
  que `invoke_many` del oráculo. En REST se hacen en serie porque Moodle no lo ofrece.

`ClienteHttp::invocar("core_webservice_get_site_info", {})` no cuesta una petición si ya se
preguntó en los últimos 300 s: es la caché que el oráculo tiene y que aquí también se necesita
para no duplicar tráfico ni cambiar el orden de las peticiones que un arnés compara.

## 3. El contrato de credencial (para el agente de autenticación)

Este crate **no autentica**. Ni navegador, ni llavero, ni cookies guardadas, ni `login`. Lo que
ofrece es la costura:

```rust
pub trait FuenteDeCredencial: Send + Sync {
    fn credencial(&self) -> Result<Credencial, TransporteError>;
}

pub enum Credencial {
    TokenRest(Secreto),
    Sesion { cookie: Secreto, contexto: ContextoSesion },
}
```

Qué compra el diseño:

- **Opaca para el modelo.** `Secreto` no implementa `Serialize` y su `Debug` imprime
  `[REDACTED]`; `Credencial` tampoco. Una herramienta no puede devolver un token porque no lo
  recibe: el `Contexto` del registro solo lleva transporte y reloj.
- **Sin exposición en errores.** Los mensajes son los del oráculo y nunca repiten la URL ni el
  valor. `PoliticaDestinos` rechaza cualquier URL con `wstoken`/`sesskey` en la consulta, y el
  error no la repite.
- **Expiración y revocación respetadas por construcción.** La fuente se consulta en **cada**
  petición y en cada reintento; devolver `SinSesion` cuando toca es todo lo que hace falta. No hay
  copia de la credencial en el cliente más allá de la petición en curso.
- **Rotación de cookie.** `ContextoSesion` la produce quien lee el HTML; si Moodle rota la cookie
  a mitad, el transporte avisa con `AvisoDeRotacion` (opcional) para que el almacén del agente de
  autenticación la conserve. Este crate no guarda nada.
- **Nombres para `auth_status`.** `ContextoSesion::con_nombres` permite que `auth_status` devuelva
  `user_name` y `site_name` como el oráculo; sin ellos salen vacíos, no inventados.

Lo que el agente de autenticación tiene que entregar: una `FuenteDeCredencial` que (1) lea el
token de mínimo privilegio o la sesión de su almacén, (2) compruebe expiración, (3) devuelva
`SinSesion` o `CredencialRechazada` cuando no valga, y (4) implemente `AvisoDeRotacion` si puede
persistir la cookie nueva. Nada más.

## 4. El registro de herramientas (para escrituras, CLI e interfaz)

`campus-protocol::registro` es la interfaz para añadir herramientas sin editar `despacho.rs`:

```rust
let registro = Registro::del_piloto()
    .con(Box::new(MiHerramientaDeEscritura))?;   // nombre, entrada y ejecución
```

- `Herramienta` pide tres cosas: `nombre()`, `entrada()` (la entrada de `tools/list`, **copiada
  del oráculo**) e `invocar(argumentos, contexto)`.
- `Registro::herramientas()` devuelve las entradas **en el orden del manifiesto del oráculo**, no
  en orden alfabético ni de declaración.
- Un duplicado es `ErrorRegistro::Duplicada`, no un último-gana silencioso.

Estado actual: el registro despacha **21** herramientas (4 del piloto y 17 lecturas P1). El
binario del piloto **anuncia 4** porque su transporte sintético solo conoce seis funciones
webservice: anunciar el resto sería prometer lo que no puede servir. Un servidor con transporte
real cambia una línea (`campus_protocol::herramientas_implementadas()` o
`Registro::del_piloto().herramientas()` en su `tools/list`) y ya las anuncia todas.

## 5. Las 17 lecturas P1 de esta tanda y las 17 que faltan

Implementadas (`campus-auth::lecturas`), cada una con caso diferencial contra el oráculo:

`auth_status`, `call_student_read`, `get_my_profile`, `get_my_preferences`,
`list_course_participants`, `list_my_groups`, `get_my_completion`, `list_notifications`,
`list_my_badges`, `get_private_files_info`, `get_quiz_attempt_review`, `get_quiz_best_grade`,
`list_conversations` (falla cerrada), `list_discussion_posts` (falla cerrada), `list_assignments`,
`list_quizzes`, `list_quiz_attempts`.

Pendientes, en el orden en que conviene atacarlas, con lo que ya está averiguado de cada una:

| herramienta | función Moodle | lo que falta |
| --- | --- | --- |
| `list_calendar_events` | `core_calendar_get_calendar_events` | lectura genérica + fusión de eventos de curso, usuario y sitio |
| `list_upcoming_events` | `core_calendar_get_calendar_upcoming_view` | lectura genérica |
| `list_messages` | `core_message_get_messages` | `collaboration.py` (`moodle_list_messages`): dirección, tipo, leído |
| `list_conversation_messages` | `core_message_get_conversation_messages` | `collaboration.py`, con miembros de la conversación |
| `list_forums` | `mod_forum_get_forums_by_courses` | `collaboration.py`, con paginación propia |
| `list_forum_discussions` | `mod_forum_get_forum_discussions` | `collaboration.py` |
| `list_course_contents` | `core_course_get_contents` | `collaboration.py`: secciones, módulos, archivos y enlaces |
| `list_announcements` | discusiones de foros de novedades | heurística de términos del oráculo (`announcement`, `aviso`, `nova`…) |
| `get_work_item` | `core_calendar_get_calendar_event_by_id` | normalización de un evento suelto |
| `search_campus_content` | varias, con `text_search.py` | motor de búsqueda sobre nombres y contenidos |
| `list_course_resources` | `core_course_get_contents` + `pluginfile` | referencias locales seguras (necesita `campus-files`) |
| `read_course_resource` | descarga + extracción de texto | depende de PDF/Office: candidato a quedarse en Python |
| `search_message_contacts` | `core_message_search_contacts` | búsqueda de destinatarios por nombre, con sus IDs; no envía nada |
| `describe_mcp_usc` | ninguna | texto de `project_info.py`, sin red |
| `list_student_capabilities` | `site_info` + catálogo | la tabla ya está en `campus-core::capacidades`; falta el catálogo filtrado |
| `get_submission_status` | `mod_assign_get_submission_status` | `assignments.py`, con estado de borrador y permisos |
| `get_quiz_attempt_summary` | bloqueada por el oráculo | falla cerrada, como `list_conversations` |

`list_quiz_attempts` con `course_module_id` en vez de `quiz_id` queda fuera de esta tanda: el
oráculo lo resuelve por `invoke_course_module`, que el transporte REST no implementa, y aquí se
devuelve su mismo mensaje («Esta operación requiere el identificador interno de la actividad
Moodle.»). Está anotado en el ledger.

## 6. Diferencias declaradas con el oráculo

| qué | por qué | qué hace Rust |
| --- | --- | --- |
| clave de la caché de `site_info` | no hay `sha2` y el secreto no debe guardarse como clave | huella `u64` en proceso en vez de `sha256` hexadecimal |
| detección de la página de login | parsear el documento entero exige un parser HTML | dos marcas (`/login/index.php`, `name="logintoken"`) |
| `Retry-After` | el oráculo no lo usa; el plan de migración lo pide | un reintento, solo si el servidor lo pide en `429`/`503`, con espera recortada |
| cookie rotada | este crate no tiene almacén | se avisa con `AvisoDeRotacion` en vez de escribir un llavero |
| argumentos obligatorios ausentes | los valida pydantic, con su texto | mensaje propio (`<campo> es obligatorio`), anotado en el ledger |
| `list_quiz_attempts` por `course_module_id` | `invoke_course_module` no existe en el transporte REST | el mensaje del oráculo para ese caso, sin más |
| cabeceras y cuerpos en claro | el oráculo silencia `httpx`/`httpcore` | aquí no hay ningún `Debug` que alcance una petición: no se registra nada |

## 7. Cómo se prueba (y qué no prueba)

- `crates/campus-auth/tests/http_bucle_local.rs` (21 pruebas): forma de la petición REST, modo
  AJAX con cookie y `sesskey`, redirección y página de login, techo de bytes sin `Content-Length`,
  reintento con y sin `Retry-After`, lote de 50, caché de identidad, `SinSesion`, el adaptador
  síncrono llamado desde dentro de `tokio`, y una lectura P1 completa por cada motor comparada
  contra el dorado.
- `crates/campus-protocol/tests/p1_diferencial.rs` (3 pruebas): los 35 casos del dorado
  (`fixtures/golden/p1_cases.json`, 24 con resultado y 11 de error) reproducen **byte a byte** el
  texto del oráculo; orden de anuncio; superficie anunciada frente a implementada.
- `crates/campus-core/src/{capacidades,lecturas}.rs`: la lista blanca (301 capacidades copiadas
  del oráculo) y el saneado acotado, con pruebas unitarias.

`fixtures/protocol/tools/` lleva los esquemas de **las 34** P1, no solo de las 17 implementadas:
así la tanda siguiente no necesita el entorno de Python solo para copiar un `inputSchema`.

Lo que esto **no** prueba: que el Campus real devuelva esos bytes. Los payloads son sintéticos y
escritos a mano. Que Rust y el oráculo coincidan con ellos demuestra que la normalización es la
misma; no demuestra compatibilidad con Moodle, ni que el webservice REST esté habilitado para una
cuenta, ni nada sobre login, MFA o sesiones reales.

Para regenerar los datos desde el oráculo (necesita el entorno de `constraints.txt`):

```
python3 rust/tools/python-oracle/make_p1_tools.py       # esquemas P1 (las 34) y catálogo de capacidades
python3 rust/tools/python-oracle/make_p1_goldens.py     # payloads y casos diferenciales
python3 rust/tools/python-oracle/make_parity_ledger.py  # ledger
```

## 8. Cambios compartidos (delta para el integrador)

- **`rust/Cargo.toml`**: una dependencia nueva en `[workspace.dependencies]`, `reqwest = "=0.12.28"`
  con `default-features = false` y `rustls-tls-webpki-roots` (sin OpenSSL del sistema). `tokio`
  sigue como estaba y `campus-auth` gana `reqwest` y `tokio`.
- **`rust/Cargo.lock`**: de 112 a 196 paquetes. Nada más del workspace cambia de versión.
- **`.github/workflows/rust.yml`**: el paso que prohibía `reqwest`/`hyper`/`rustls` en el árbol
  normal pasa a prohibir solo `openssl` y `native-tls` y a exigir `rustls`: el piloto ya tiene
  cliente de red, pero sigue sin depender de la pila TLS del sistema.
- **`campus-cli`**: **no se toca**. Su `tools/list` sigue anunciando cuatro porque su transporte
  es sintético, y `despacho::invocar` ya enruta por el registro, así que una llamada a una P1 con
  un transporte real funciona sin cambiar nada. El día que el binario lleve el transporte HTTP,
  basta con que su `tools/list` use `campus_protocol::herramientas_implementadas()`.
- **`campus-core`**: dos módulos nuevos (`capacidades`, `lecturas`) y ninguna dependencia nueva:
  sigue sin red, sin `async` y sin `tokio`.
