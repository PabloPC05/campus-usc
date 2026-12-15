# MCP remoto y el móvil: qué se puede hoy sin ordenador

Fase 7 de `ROADMAP.md` (PR #15), con la prioridad de producto que Pablo fijó el 15-12-2026:
**iPhone e iPad primero, sin ordenador encendido**. Este documento es el estudio, la
comparación de arquitecturas, el plan de publicación y el modelo de coste. No despliega nada,
no contrata nada y no publica nada: las decisiones que dependen de dinero o de terceros se
quedan escritas y sin ejecutar.

Datos consultados el **15-12-2026**, solo documentación oficial (los enlaces van en cada
afirmación). Lo que no estaba documentado aparece como **no confirmado**, y lo que este
trabajo no ha podido probar, en «Lo que no se ha probado».

### Coordinación con las fases 2 y de móvil

Este estudio no diseña el login ni la app: eso vive en otros dos documentos y aquí solo se
**consume su contrato**, sin duplicarlo.

- **Fase 2 ([PR #20](https://github.com/PabloPC05/campus-usc/pull/20))**: la escalera de
  entrada es `campus_usc_core.auth_flow` — `capabilities()`, `log_in()`, `renew()`,
  `import_cookie()`, `log_out()`, con `LoginResult` sin secretos. Los métodos que ya existen
  son `browser_window`, `silent_renewal`, `safari_session`, `moodle_http_session` y
  `moodle_webservice`. **Este trabajo no necesita ningún método nuevo**; cuando la fase 7 hable
  de «token personal de Moodle», ya está en el contrato como `moodle_webservice`.
- **Acceso móvil ([PR #21](https://github.com/PabloPC05/campus-usc/pull/21), `ACCESO-MOVIL.md`)**:
  allí se diseñan la app nativa, la PWA y el puente en la red de casa; aquí solo se decide qué
  puede hacer un **servidor que no es del alumno**. La conclusión compartida es la misma: nada
  de centralizar sesiones y nada de exportar cookies a un servidor. Tras reconciliarlo (commit
  `e8266ca` de #21), la vía móvil de este documento es allí la **opción B0** —la recomendada para
  «hoy, sin ordenador»— y el puente en casa baja a **B1**; hablamos de lo mismo con los mismos
  límites, y este documento no reabre esa decisión.
- **Acceso delegado ([PR #22](https://github.com/PabloPC05/campus-usc/pull/22),
  `ACCESO-DELEGADO.md`)**: allí está el estado de los mecanismos autorizados de Moodle y el
  contrato `ProveedorDelegado` que tendría que implementar un agente remoto. Este documento **no
  lo implementa**: el prototipo de aquí es sintético y no habla con Moodle, así que no toca
  scopes, confirmaciones ni errores tipados. Si algún día se construye el proveedor, manda ese
  contrato, no este documento. Al cierre de este PR, la línea de acceso delegado sigue
  **bloqueada** por falta de vía oficial en la USC.

## Veredicto en una tabla

| Canal | Qué datos ve | ¿Funciona en iPhone/iPad hoy? | Coste mensual | Estado |
|---|---|---|---|---|
| **Conector remoto a un MCP de datos públicos** (`usc.gal`) | Exámenes, horarios, titulaciones, planes | **Sí**. Claude Free admite **un** conector propio y la app móvil lo usa | 0–5 USD | **Esta es la vía móvil** |
| **Exportación voluntaria** (el alumno comparte sus PDF con el asistente) | Lo que el alumno descargue y comparta | **Sí**, con la app de Claude o ChatGPT | 0 | Ya funciona, sin código |
| **PWA** de presentación y consulta pública | Lo público, y los ficheros que el alumno guarde en el dispositivo | **Sí**, como web app en la pantalla de inicio | 0 (Pages/Workers) | Fase 5 |
| **Puente local** (`mcp-usc` en el ordenador) | Todo su Campus | No: exige un ordenador encendido | 0 | Ya existe; canal secundario |
| **Servicio remoto multiusuario con sesión Moodle** | Todo su Campus, desde cualquier sitio | Técnicamente sí; **legítimamente no** | 10–45 USD y subiendo | **Bloqueado** (ver abajo) |
| **Cliente local iOS** (extensión de Safari o app) | Todo su Campus, en el dispositivo | Posible; es la respuesta a medio plazo de `ACCESO-MOVIL.md` | 99 USD/año solo para distribuir | Fase 2/móvil; aquí no se toca |

El bloqueador no es técnico ni de coste: **la única credencial que existe para el Campus es la
cookie de sesión del navegador**, que solo se obtiene con una persona delante (MFA) y que no
debe centralizarse. Sin colaboración institucional no hay forma segura de que un servidor
nuestro lea el Campus de un alumno, y el proyecto no va a construir un servicio que recoja
sesiones ajenas. Por eso la vía móvil que se propone es la que **no necesita sesión**.

## 1. OAuth del conector no es la sesión del Campus

Conviene decirlo antes de comparar nada, porque es la confusión que hace fracasar estos
proyectos:

- El **OAuth del conector** autentica al cliente (Claude, ChatGPT) contra **nuestro** servidor.
  No dice nada de la USC, no otorga permisos en Moodle y no sirve para leer `cv.usc.es`.
- La **sesión Moodle** es una cookie del navegador (`MoodleSession`), `HttpOnly`, emitida por
  `cv.usc.es` tras un login con MFA. Un servidor nuestro que la tenga puede leer el Campus de
  esa persona hasta que caduque.
- La especificación MCP lo cierra por el otro lado: *«MCP clients MUST NOT send tokens to the
  MCP server other than ones issued by the MCP server's authorization server»* y *«servers
  MUST NOT accept or transit any other tokens»*
  ([spec 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization)).
  Es decir: el token del conector tiene que ser nuestro, con audiencia nuestra, y no un pase
  para credenciales de terceros. Además, *«access tokens MUST NOT be included in the URI query
  string»*, así que ni el truco de la URL personal con secreto en la ruta.

Regla práctica que se deriva y que este proyecto mantiene: **ninguna herramienta remota debe
aceptar como entrada la cookie o la contraseña del alumno**, ni siquiera «solo una vez».

## 2. La pregunta que decide la arquitectura

No es «¿dónde lo alojamos?» sino **«¿de dónde salen las credenciales en cada petición?»**:

| Respuesta | Consecuencia |
|---|---|
| De ninguna parte: solo datos públicos | Se puede alojar y usar desde el móvil hoy. Es la opción C |
| Del dispositivo del alumno, y el servidor corre en su dispositivo | Es la opción A: funciona, pero exige un ordenador |
| De un almacén nuestro, por alumno | Es la opción B: hay que custodiar sesiones ajenas. **No se hace** |
| De la app del asistente (el alumno pega su cookie) | Transferir la cookie al proveedor de IA: **prohibido** por el roadmap y por el sentido común |

## 3. Opción A — puente local, con credenciales en el dispositivo

Lo que ya existe: `mcp-usc` en el ordenador, el login aislado de
[`auth_flow`](https://github.com/PabloPC05/campus-usc/pull/20) (`log_in()` con
`LoginOptions(safari=False)` por defecto), `serve --transport http` con `Authorization: Bearer`
y credenciales por petición (`x-usc-moodle-session`), sin escribir nada en disco
(`http_app.py`).

- **Lo que aporta**: es la única forma de que un asistente vea el Campus privado sin que nadie
  custodie la sesión. El modelo de amenaza es el mejor posible.
- **Lo que no aporta**: movilidad. En iPhone/iPad no hay Python, no hay `uvicorn` y Apple no
  permite un servidor local en segundo plano. **No es la vía móvil.**
- **Variante con túnel personal** (Cloudflare Tunnel o equivalente, gratuito): el puente sigue
  en el ordenador, pero Claude en el móvil llega a él por una URL HTTPS. Sigue exigiendo el
  ordenador encendido, pero es la única manera de tener todo el Campus privado en el móvil sin
  que nosotros veamos una sola credencial. Se documenta como opción para quien tenga un
  ordenador; no como requisito.
  - Riesgo nuevo: la URL del túnel es pública. Necesita token largo, rotación y revocación, y
    límites por minuto. El `http_app` actual ya exige bearer de 32+ caracteres y comparación en
    tiempo constante.
  - **No confirmado**: si el conector de Claude en modo «API key» permite enviar la cabecera
    `Authorization: Bearer` tal cual (la doc habla de cabecera configurable, sin listar nombres).
    Comprobarlo requiere una cuenta real: queda como prueba pendiente, no como supuesto.

> **Límite escrito, no habilitado.** `x-usc-moodle-session` es para un servidor que corre en el
> **propio equipo del estudiante**. En cualquier despliegue que no sea suyo, esa cabecera *es*
> exportar la cookie al servidor, y por eso la fase 7 no la usa como base sin revisión de
> seguridad y autorización expresa. El túnel de arriba solo es legítimo porque el servidor sigue
> siendo el del alumno: si alguien propone «lo mismo, pero alojado», ya es la opción B.
>
> Y no basta con documentarlo: cuando en un servidor no hay navegador, el mensaje que devuelve
> el motor para `no_browser` dice, literalmente, «entra con tu navegador y pega la sesión». En el
> equipo del alumno eso es correcto; en un servicio ajeno es una invitación a pegar la cookie
> **en el servidor**, que es justo la opción descartada. Por eso el prototipo **rechaza** la
> petición que trae esa cabecera, con un motivo estable y sin repetir el valor
> (`credential_header_not_accepted`, 400), en vez de ignorarla en silencio: un usuario cansado
> elegirá lo que parezca funcionar, y aquí no puede parecerlo.

## 4. Opción B — servicio remoto multiusuario con sesión Moodle

### Qué haría falta

1. Que cada alumno autentique **su** sesión en un navegador que corre en nuestro servidor
   (Browser Run / contenedor con Chromium), con MFA y sin que nosotros veamos la contraseña.
2. Guardar la cookie resultante, cifrada, por alumno, con revocación y caducidad.
3. Servir el MCP con identidad por usuario y aislamiento estricto entre ellos.

### Ni la renovación silenciosa salva a B

La tentación es pensar que «solo hace falta que entren una vez». El contrato de la fase 2 dice
exactamente lo contrario, y conviene verlo en el código:

- `capabilities()` en un servidor sin navegador devuelve `window: false` con
  `window_unavailable: "no_browser"`; si hay Chrome/Edge/Chromium (o el navegador empaquetado)
  pero no pantalla, devuelve `window: true`, `screen: false` y `window_unavailable: "no_screen"`.
  El orden importa para el coste: **sin navegador** hay que instalar uno en la imagen; **sin
  pantalla** hay que añadir Xvfb. Y en ambos casos `log_in()` **lanza
  `LoginUnavailable`** (`no_browser`/`no_screen`), sin abrir nada.
- `headless` esquiva la comprobación de pantalla, **no** el MFA: solo funciona mientras el perfil
  del navegador recuerde la cuenta y Microsoft no pida una persona.
- `renew()` es el único paso que puede correr sin nadie delante: **ni siquiera mira la pantalla**,
  no abre ventana y devuelve `None` cuando Microsoft quiere una persona. Eso es exactamente lo
  que lo hace peligroso en un servidor: es un intento con navegador real, sin nadie delante, y
  funciona porque `profile_remembers` es un **directorio de perfil en disco que contiene la
  sesión**.
- `import_cookie()` no mejora nada: es la misma custodia por otra puerta.

Traducido a un servidor: haría falta un navegador instalado (Chrome/Edge en la imagen o el
`playwright` del extra, ~160 MB), una pantalla virtual para la primera entrada de cada alumno, y
un directorio de perfil **por alumno** que es, en la práctica, la cookie de ese alumno en nuestro
disco. Eso es lo que la hoja de ruta y `ACCESO-MOVIL.md` descartan, y por eso B no se implementa:
no por falta de tiempo, sino porque el único camino que existe pasa por guardar sesiones ajenas.

Y la puerta de atrás tiene que estar **cerrada en el código**, no solo descrita. El prototipo
responde 400 `credential_header_not_accepted` a cualquier petición que traiga
`x-usc-moodle-session` o `x-usc-moodle-token` (detección por nombre en `casefold()`, así que
también `X-USC-Moodle-Session`), sin repetir el valor y antes de tocar la credencial de la
cuenta. Eso cierra **la ruta documentada**, que es justo la que el motor sugiere y la que un
usuario cansado elegiría.

La propiedad que de verdad lo sostiene es otra, y es la que se puede afirmar sin adornos:
**ningún camino del servidor lee una credencial de la petición**. Lo que se comprueba son dos
mitades de eso: la cabecera se rechaza, y ninguna herramienta de la superficie remota declara un
parámetro que acepte sesión, cookie, `sesskey` o contraseña. `resource_token` y
`confirmation_token` no están en esa lista a propósito: son referencias que emite el propio
servidor, no secretos que traiga el cliente.

Lo que esto **no** es: un filtro que adivine si un valor «parece una cookie». No lo necesita y
no debe prometerlo; si un día apareciera un camino nuevo (una herramienta con un argumento
opaco, como el `arguments` genérico de `call_student_read`, que hoy no autentica nada), hay que
revisarlo como hueco nuevo en vez de confiar en que el test de la cabecera lo cubra.

### Lo que sí está construido y probado aquí

[`remote_prototype.py`](mcp/src/mcp_usc/remote_prototype.py) demuestra el punto 3 con datos
sintéticos: token por cuenta guardado solo como SHA-256, credencial ligada a la petición
(`bind_request_credentials`, sin disco ni logs), cuotas por cuenta, revocación inmediata,
metadatos RFC 9728 (`/.well-known/oauth-protected-resource`), 401 con puntero a los metadatos,
429 con `Retry-After`, superficie limitada a herramientas de solo lectura, y **cero** contacto
con `cv.usc.es`. Sus pruebas
([`test_remoto_prototype.py`](mcp/tests/test_remoto_prototype.py)) incluyen las que importan:
dos cuentas concurrentes no se ven la credencial, la cabecera de sesión se rechaza, la cuota de
una no gasta la de otra, y el token no aparece ni en salud, ni en metadatos, ni en el registro.

Este prototipo y el contrato de `ACCESO-DELEGADO.md` §7.4 no son lo mismo, y conviene no
confundirlos: aquel describe un proveedor de Moodle que aún no existe; este demuestra el
**límite del servidor**. Cruce honesto de las ocho invariantes:

| Invariante del proveedor | ¿Cubre algo este prototipo? |
|---|---|
| I1 sin contraseña ni ROPC | Sí, por ausencia: no hay flujo de entrada ninguno |
| I2 ninguna cookie entra ni sale | **Sí, y es lo que más se prueba aquí**: 400 a la cabecera y ningún parámetro de credencial |
| I3 revocar corta la siguiente llamada | **Sí**, con prueba |
| I4 renovar nunca amplía scopes | No aplica: aquí no hay tokens OAuth ni refresh |
| I5 escritura destructiva con confirmación | No aplica: esta superficie es de solo lectura |
| I6 aislamiento entre cuentas | **Sí**, incluso con dos peticiones a la vez |
| I7 ni contenido ni secretos en registros | **Sí**, sobre lo que este servidor registra |
| I8 todo sintético y sin red | Sí, por construcción: no se instancia ningún cliente HTTP |

Lo que falta (I4, I5 y el resto de escrituras) es del agente remoto 2, y se construye contra el
proveedor simulado de #22, no contra este prototipo.

Es decir: **el bloqueador no es la ingeniería**. Es que los puntos 1 y 2 son, exactamente, un
sistema de recogida de sesiones ajenas, y el roadmap lo prohíbe. Además:

- La USC tiene el servicio web móvil de Moodle desactivado (`enablemobilewebservice = 0`), así
  que no hay tokens de Moodle que pedir al alumno. Y aunque se activara, la REST API nueva de
  Moodle **no da paridad**: la documentación de 5.3 dice que «only a few parts of Moodle are
  available through the REST API». Lo que sí cubriría el catálogo del motor es el **servicio web
  clásico**, y ese exige que el sitio lo habilite, cree un servicio con esas funciones y conceda
  `webservice/rest:use`: no es algo que el alumno pueda activar solo. Todo eso, con fuentes, en
  [`ACCESO-DELEGADO.md`](https://github.com/PabloPC05/campus-usc/pull/22).
- *Client credentials* está descartado por definición y no por criterio nuestro: la documentación
  de Moodle dice que actúa **como el administrador del sitio**. Y las duraciones reales del resto
  (access token 1 h, refresh 1 mes, secreto de cliente 1 año, token personal de 7 días a 1 año)
  son las que hacen que un token sí sería revocable y una cookie no.
- Un login por persona cada pocas semanas exige **una persona delante**; automatizarlo es
  justo lo que no se hace.
- Guardar cookies de cientos de alumnos convierte al proyecto en custodio de credenciales
  universitarias: obligaciones de protección de datos, incidentes, bajas, y una superficie de
  ataque que un proyecto voluntario no puede sostener.

### Coste de B (para que quede escrito)

Modelo: 3 altas/renovaciones por alumno y mes, 3 minutos de navegador por alta, más un
contenedor para perfiles y cola.

El «3 minutos» es generoso a propósito: un alta real necesita la ventana oficial con MFA, y el
login de la fase 2 usa el **Chrome/Edge ya instalado por CDP** (sin Playwright) o el navegador
empaquetado. En un servidor eso son dos costes distintos según lo que falte, y `capabilities()`
dice cuál: si responde `no_browser` hay que **meter un navegador en la imagen** (Chrome/Edge o
`playwright`, ~160 MB); si responde `no_screen` hay que **añadir Xvfb** (o similar) para la
primera entrada de cada persona. La renovación sin ventana (`renew()`) solo evita a la persona
mientras el perfil recuerde la cuenta, y ese perfil es la sesión en nuestro disco. Los números de
abajo son, por tanto, un **suelo**: no cuentan el tiempo de soporte de «no me entra», ni el
trabajo de cifrar y custodiar los perfiles, ni la imagen más grande.

| Estudiantes | Horas de navegador/mes | Browser Run | + Workers Paid | Total sin contenedor | Con contenedor 4 GiB 24/7 |
|---:|---:|---:|---:|---:|---:|
| 100 | 15,0 | 4,45 USD | 5 USD | **9,45 USD** | 35,51 USD |
| 500 | 75,0 | 9,85 USD | 5 USD | **14,85 USD** | 40,91 USD |
| 1.000 | 150,0 | 16,60 USD | 5 USD | **21,60 USD** | 47,66 USD |

Precios: [Browser Run](https://developers.cloudflare.com/browser-run/platform/pricing/) (10 h
incluidas, 0,09 USD/h, 2 USD por navegador concurrente, **60 s de límite por sesión**),
[Containers](https://developers.cloudflare.com/containers/pricing/),
[Workers](https://developers.cloudflare.com/workers/platform/pricing/).

Conclusión económica: B **no cabe** en el objetivo de 0–5 EUR ni con 100 alumnos, y su coste
crece con cada alta. La razón para no hacerlo, en todo caso, es la de arriba, no el dinero.

## 5. Opción C — la vía móvil: sin sesión, sin credenciales, sin ordenador

### C1. Un MCP remoto que solo sirve lo que la USC publica

Es la pieza que hace posible «iPhone/iPad primero». Contenido: exámenes oficiales, horarios por
titulación, catálogo de grados, planes y localización de códigos. Nada de `cv.usc.es`.

- **Reutiliza** las herramientas que ya existen y ya están probadas; no hay scraping nuevo. La
  lista cerrada vive en [`public_deployment.py`](mcp/src/mcp_usc/public_deployment.py) y una
  prueba falla si alguien la ensancha con una herramienta que lea el Campus de una persona.
- **Cliente**: Claude Free admite **un conector personalizado** por cuenta y la app de iOS/Android
  los usa; lo añadido en la web aparece en el móvil al volver a entrar
  ([conectores](https://support.claude.com/en/articles/11176164-use-connectors-to-extend-claude-s-capabilities),
  [conector propio](https://claude.com/docs/connectors/custom/add-unlisted.md)).
- **No hace falta OAuth propio**: un conector no listado se puede añadir por URL con «sin
  inicio de sesión» o con una clave fija. Si algún día se publica en el directorio, la política
  de Anthropic exige OAuth 2.0 con certificados de autoridades reconocidas
  ([política](https://support.claude.com/en/articles/13145358-anthropic-software-directory-policy)).
- **No hay que publicar nada**: *«if you have a connector's URL, you can add it as a custom
  connector whether or not it's in the directory»*
  ([verification](https://claude.com/docs/connectors/verification.md)). El proyecto reparte una
  URL y una guía; no pide aprobación a nadie.

### C2. Exportación voluntaria

El alumno descarga en Safari lo que quiera (apuntes, enunciados, su propio expediente) y lo
comparte con el asistente. Límites reales y útiles: Claude iOS acepta **500 MB por fichero y
hasta 20 ficheros por chat** (PDF, DOCX, TXT, CSV, HTML…)
([subir ficheros](https://support.claude.com/en/articles/8241126-upload-files-to-claude));
ChatGPT, **512 MB por fichero**
([OpenAI](https://help.openai.com/en/articles/8555545-uploading-files-and-audio-to-chatgpt)).

Lo que aporta el proyecto aquí es **una guía**, no un servidor: qué descargar, cómo nombrarlo y
qué compartir. Cuesta cero y no toca credenciales.

Con una precisión que ya está en `ACCESO-MOVIL.md` y que conviene repetir: «exportación
voluntaria» significa el asistente **del alumno** —o su propio disco—, nunca un servidor del
proyecto. Si algún día se interpretara al revés («súbelo a nuestra web y te lo pasamos a la IA»),
dejaría de ser C2 y caería en la opción descartada.

### C3. PWA de consulta, en la pantalla de inicio

Sirve para lo público y para los ficheros que el alumno guarde él mismo. Lo que **no** puede
hacer, y hay que decirlo en la propia web:

- No puede leer la cookie de `cv.usc.es`: es de otro origen y `HttpOnly`
  ([ITP/WebKit](https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/)).
- No puede recibir «compartir a la web» desde el sistema: Safari no documenta soporte de
  `share_target` ([MDN](https://developer.mozilla.org/en-US/docs/Web/Manifest/share_target)).
- El almacenamiento se puede desalojar: la regla de 7 días de ITP no aplica a una web app
  añadida a la pantalla de inicio, pero la persistencia es *best-effort*
  ([WebKit](https://webkit.org/blog/14403/updates-to-storage-policy/)).
- No puede abrir el selector de archivos del sistema más allá de un `<input type="file">`.

Aun así es la mejor pieza para el iPad: se instala en dos toques, no pide cuenta y explica en
castellano y gallego qué se puede y qué no.

### C4. Cliente local iOS (extensión de Safari o app): no es cosa de esta fase

Quien decide esto es [`ACCESO-MOVIL.md`](https://github.com/PabloPC05/campus-usc/pull/21), que
recomienda una app nativa con login aislado como respuesta a medio plazo para «sin ordenador» de
verdad. Aquí solo se anota lo que la fase 7 tiene que saber:

- No sustituye a C1: la app nativa habla de **su** sesión en **su** dispositivo; el MCP remoto
  que aquí se propone sigue siendo el canal para los asistentes, sin sesión ninguna.
- Técnicamente posible: una extensión de Safari puede inyectarse en `cv.usc.es` con permiso
  explícito del usuario y su API `cookies` está soportada
  ([Apple](https://developer.apple.com/documentation/safariservices/adjusting-website-access-permissions),
  [compatibilidad](https://developer.apple.com/documentation/safariservices/assessing-your-safari-web-extension-s-browser-compatibility)).
- Coste fuera del presupuesto de esta fase: **Apple Developer Program, 99 USD/año**
  ([programas](https://developer.apple.com/programs/)), más revisión de App Store.
- Sigue necesitando a la persona delante y no alimenta por sí sola a Claude ni a ChatGPT:
  acabaría siendo un botón de «compartir con el asistente», que es C2 con más trabajo.

## 6. Cómo se ve desde un iPad, paso a paso

| Paso | Qué hace la persona | Tiempo | Dónde falla |
|---|---|---|---|
| 1 | Abre Safari en el iPad y añade el conector en Claude (web). Pega la URL. Elige «sin inicio de sesión» | ~2 min | Añadir conectores **desde** el móvil está en beta; la web es la vía primaria |
| 2 | Abre Claude en el iPhone/iPad: el conector ya está | 0 | Nada, si la cuenta es la misma |
| 3 | Pregunta «¿cuándo es mi examen de X?» y recibe fechas con su URL de origen | 30 s | Solo datos públicos: no hay notas ni entregas |
| 4 | Para sus apuntes: los descarga en Safari y los comparte con Claude desde Archivos | 1–3 min | Un PDF grande tarda; el resumen depende del plan |
| 5 | Instala la PWA en la pantalla de inicio para la guía y el calendario público | 30 s | No hay «compartir a la web» en iOS |

Fricción honesta: **el plan Free tiene un solo conector**, y los límites de uso son por sesión
y semanales, compartidos entre superficies
([límites](https://support.claude.com/en/articles/11647753-how-do-usage-and-length-limits-work)).
Con datos públicos no hay problema de privacidad, pero sí de cuota: conviene que el conector
devuelva respuestas cortas y con fuente.

## 7. Plan de publicación y restricciones de planes

| Plataforma | ¿Puede un alumno con plan gratuito usar nuestro MCP? | ¿Podemos publicar? | Decisión |
|---|---|---|---|
| **Claude** | **Sí**: Free admite 1 conector propio y usa los conectores en iOS/Android | Sí, pero **solo con plan de pago**; el listado es «Community» por defecto, con política de privacidad y 7 declaraciones obligatorias | **Repartir URL no listada**. Directorio solo si el proyecto crece y hay quien lo mantenga |
| **ChatGPT** | No documentado para Free/Plus: los MCP personalizados se describen para **Business y Enterprise/Edu en web** ([OpenAI](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt)) | El directorio rechaza *«plugins that primarily function as unofficial connectors to third-party services»* ([guías](https://developers.openai.com/plugins/plugin-guidelines)) y en su lanzamiento (2025) excluyó **EEE, Suiza y Reino Unido** (España incluida) | **No se persigue**. Se documenta por qué, para que nadie lo reintente cada trimestre |
| **PWA** | Cualquiera, sin cuenta | GitHub Pages o Cloudflare Pages, gratis | Fase 5 |

Dos detalles de publicación que ahorran disgustos: el directorio de Claude exige que el
servidor llame a **API propias** (lo nuestro es `usc.gal`, de la USC: otro motivo para no
listarlo), y las herramientas deben llevar `readOnlyHint` y estar separadas de las de escritura
—lo que este servidor ya cumple—.

## 8. Costes: 100, 500 y 1.000 estudiantes

### Supuestos (explícitos, para poder discutirlos)

- 4 conversaciones con el asistente por alumno y mes; 8 peticiones por conversación
  (`initialize` + `tools/list` + 6 llamadas + 1 reintento) → **32 peticiones/mes/alumno**.
- 48 ms de CPU por petición: 12 ms medidos en local (7,7 ms para parsear una página de 50 KB +
  overhead) multiplicados por 4 al pasar a Pyodide/aislamiento. **El factor 4 es estimación, no
  medida.**
- Respuesta media de 20 KB (2.000–9.000 tokens según el README).

### C1, servidor público (sin sesión)

| Estudiantes | Peticiones/mes | CPU (ms/mes) | Egreso/mes | Workers Free (10 ms/req) | Workers Paid | Cloud Run free |
|---:|---:|---:|---:|---|---|---|
| 100 | 3.200 | 153.600 | 0,06 GB | No: el parseo pasa de 10 ms | **5 USD** | 0 |
| 500 | 16.000 | 768.000 | 0,31 GB | No | **5 USD** | 0 |
| 1.000 | 32.000 | 1.536.000 | 0,61 GB | No | **5 USD** | 0 |

Lectura: con 1.000 alumnos el volumen es ~1.070 peticiones al día, muy por debajo de las
100.000 diarias del plan gratuito; lo que no cabe en Free es la **CPU por invocación** (10 ms).
Tres salidas, todas dentro del objetivo:

1. **Parseo en un Durable Object** (30 s de CPU, SQLite, 100.000 req/día y 13.000 GB-s/día
   gratis): el Worker queda fino y el coste es **0**. Es la opción recomendada.
2. **Workers Paid**: 5 USD/mes fijos, 10 M de peticiones y 30 M de CPU-ms incluidos (usamos
   1,5 M). Simple y previsible.
3. **Cloud Run** (180.000 vCPU-s/mes gratis) u **Oracle Always Free** (2 OCPU y 12 GB 24/7):
   ASGI tal cual, pero con arranque en frío de 1–3 s o mantenimiento de una VM.

### B, multiusuario con sesión

9,45 / 14,85 / 21,60 USD (tabla del apartado 4), sin contar el contenedor de perfiles. **Fuera
del objetivo y, sobre todo, del criterio de seguridad.**

Ese número asume la **cookie**: navegador por persona, MFA y perfiles en disco. Si algún día
existiera un **token delegado** del alumno —lo que pide la línea 1 de #22—, el coste cambia de
forma, y conviene tenerlo escrito para que la decisión sea informada:

| Con cookie (hoy) | Con token delegado (si la USC lo habilitara) |
|---|---|
| Navegador para cada alta: 15 / 75 / 150 h al mes | **0**: el alumno autoriza en su navegador, una vez, y el servidor nunca ve una ventana |
| Perfiles con la sesión en nuestro disco | Tokens revocables: access 1 h, refresh 1 mes |
| 3 altas por alumno y mes (supuesto) | 1 autorización inicial + renovaciones que no piden persona |
| Cualquier escritura es un riesgo nuevo | Scopes por operación y confirmación por escritura (contrato §7) |

Traducido: con token, B dejaría de costar 9–22 USD en navegador y se quedaría en la base de
Workers/Cloud Run; es decir, **el coste no es lo que bloquea B, es la falta de mecanismo**. Por
eso la pregunta del apartado 12 es la que de verdad mueve la aguja, y por eso la REST API nueva
de Moodle no basta: cubre solo una parte del producto, y sin paridad no hay fase 7 privada con
sentido.

### Coste de la parte Apple

99 USD/año ≈ 7,6 EUR/mes, solo para distribuir C4. Por eso C4 está aparcado.

Nada de esto se ha contratado ni desplegado.

## 9. ¿Se puede reutilizar el ASGI Python que ya hay?

Sí, casi siempre: `mcp_usc.http_app.create_app` ya es un app ASGI independiente, sin estado
obligatorio y con referencias firmadas por `MCP_USC_STATE_SECRET` para varias instancias.

| Destino | ¿Tal cual? | Qué falta |
|---|---|---|
| Oracle/Fly/Render/Railway/Cloud Run (`uvicorn --factory mcp_usc.http_app:create_app`) | **Sí** | Variables (`MCP_AUTH_TOKEN`, `MCP_USC_STATE_SECRET`) y un chequeo de salud |
| **Vercel** | **Sí**: `api/index.py` ya existe, con `vercel.json` y pruebas | Nada de código; límites Hobby (300 s, 2 GB) y la duda de uso comercial |
| Cloudflare Containers | **Sí**, imagen Docker con uvicorn | Workers Paid y un contenedor que no duerme (caro para «gratis») |
| Cloudflare Workers (Python, GA 14-12-2026) | **No tal cual** | Pyodide: sin `threading`, sin sistema de archivos real, `httpx` enrutado por `fetch`, `keyring` y navegador fuera de juego, `bs4`/`pypdf` **no confirmados** |
| Workers + Durable Object | El Worker sí; el motor no | Reescribir el parseo en el DO y usar SQLite para la caché |

Conclusión: para C1 lo más barato de mantener es **Workers fino + Durable Object**, y lo más
rápido de sacar es **Cloud Run o Vercel** con el código actual. Workers Python «puro» sería
reescribir el motor sin necesidad.

## 10. Riesgos

| Riesgo | Probabilidad | Impacto | Mitigación |
|---|---|---|---|
| Que alguien entienda la URL pública como «acceso a mi Campus» | Media | Alto (expectativa y privacidad) | La guía y la PWA dicen las tres veces necesarias que solo son datos públicos |
| Uso no oficial percibido por la USC | Media | Medio | Nombre no oficial, sin logos, sin dominio que parezca institucional, contacto y retirada inmediata si se pide |
| Bloqueo técnico por parte de la USC (WAF, rate limit) | Baja | Medio | Caché pública, respeto de `robots.txt` y de las fuentes; el motor ya limita a 8 peticiones paralelas |
| Presión para «ya que estamos, añade mi sesión» | Alta | **Muy alto** | Es una stop condition escrita: no se acepta cookie ni contraseña en ningún campo |
| Que el alumno pegue su cookie en un servicio nuestro porque el motor se lo sugiere (`no_browser`) | Media | **Muy alto** | Cerrado por diseño, no solo documentado: 400 `credential_header_not_accepted` y prueba automática; y la guía nunca invita a pegar la sesión fuera del propio equipo |
| Coste descontrolado si el conector se hace popular | Baja | Medio | Cuotas por IP y por token, caché agresiva, y alerta de gasto en la cuenta de Cloudflare |
| Dependencia de un solo cliente (Claude) | Media | Medio | C2 funciona con cualquier asistente; la PWA no depende de nadie |
| Que Claude cambie el plan Free o el límite de un conector | Media | Alto | Nada en el código depende de eso; la guía se actualiza |

### Stop conditions

1. Si para dar acceso privado hay que **recibir, guardar o transmitir** una cookie, un token o
   una contraseña del Campus: se para y se vuelve a C1/C2.
2. Si alguien pide automatizar el login (headless con credenciales ajenas): se para.
3. Si el coste mensual supera **5 EUR** sin una decisión explícita de Pablo: se para y se
   recorta a lo gratuito.
4. Si la USC pide retirar la URL o el proyecto: se retira el mismo día, sin discutir.
5. Si una revisión de seguridad encuentra una fuga entre cuentas: se apaga el servicio antes de
   arreglarlo con calma.

## 11. Lo que se ha probado y lo que no

**Probado aquí, sin red y con datos inventados** (todo en la suite `mcp`, en verde):

- `remote_prototype.py`: aislamiento por cuenta bajo concurrencia, revocación inmediata, cuotas
  por cuenta, **rechazo explícito de una cookie pegada en la cabecera** (400, sin repetir el
  valor, en las tres formas de escribirla), **ninguna herramienta de la superficie declara un
  parámetro de credencial** (127 parámetros revisados), metadatos RFC 9728, token ausente de
  salud y de metadatos, credencial desligada al terminar la petición, y la superficie de solo
  lectura.
- `public_deployment.py`: la lista de herramientas públicas existe, es de solo lectura, no
  incluye ninguna herramienta privada, no toca el servidor local y es la misma por HTTP.
- Medidas locales de CPU (7,67 ms para 50 KB, 1,31 ms por `tools/list`) en este Mac.

**No probado, y hay que decirlo**:

- Ningún cliente real (Claude, ChatGPT) ha hablado con este servidor: no hay cuenta ni
  despliegue. Los flujos de alta y los tiempos del apartado 6 son documentación, no medición.
- Lo que este documento afirma de `auth_flow` (`capabilities()`, `log_in()`, `renew()`) está
  **leído en el código de #20** —y verificado por su autor ejecutándolo—, no ejecutado en esta
  rama.
- El rechazo de la cabecera **no es un detector de cookies**: cierra la ruta documentada y la
  que un usuario elegiría, no cualquier valor que se parezca a una sesión. Un camino nuevo habría
  que revisarlo aparte.
- No se ha probado Pyodide ni Durable Objects: las cifras de CPU en Workers son una estimación
  con factor 4.
- No hay prueba de que el conector de Claude en modo «API key» pueda enviar `Authorization`.
- Los planes de ChatGPT por países y el uso comercial de Vercel Hobby están **no confirmados**.
- La legalidad de servir datos públicos de `usc.gal` desde un tercero no se ha revisado con
  nadie: es un dato público y citado con su fuente, pero una revisión jurídica es trabajo
  aparte.

## 12. Lo que necesita una decisión

1. **¿Se sirve C1?** Es lo único que desbloquea el móvil hoy. Requiere una URL pública y una
   cuenta de Cloudflare (gratuita). No requiere publicar en ningún directorio.
2. **¿Workers + DO o Cloud Run?** El primero cuesta 0 y obliga a mover el parseo; el segundo
   reutiliza el código tal cual con arranque en frío.
3. **¿Se escribe la guía de exportación (C2) antes que la PWA?** Es media hora de texto y
   resuelve el caso «mis apuntes» sin infraestructura.
4. **¿Se pregunta a la USC?** Sin colaboración institucional no habrá datos privados en el
   móvil. No basta con «habilitad OAuth»: lo que hace falta es un **servicio web con las
   funciones que el motor usa** y `webservice/rest:use`, o **tokens personales** de Moodle; la
   REST API nueva de 5.3, sola, no da paridad. Es compatible con todo lo anterior y no compromete
   nada; no preguntarlo deja el proyecto en datos públicos para siempre.

**Lo que no hace falta pedirle a la fase 2.** Ningún método de login nuevo: `moodle_webservice`
ya está en `auth_flow`, y lo que falta no es contrato sino que la USC exponga el servicio web. El
prototipo de este PR no entra en Moodle, así que no toca la escalera: usa credenciales
sintéticas y lo dice en su docstring. Si algún día la fase 7 necesitara algo, sería un método
más en el contrato, nunca una escalera paralela.

## Dependencias y estado

- **Fase 7 y fases 2, móvil y delegado.** La vía móvil (C1, C2, C3) **no depende** de #20, #21
  ni #22: son datos públicos y ficheros del alumno, sin sesión. La vía privada depende de las
  tres, y las tres la dejan bloqueada, cada una por su lado: #20 porque `log_in()` necesita
  persona y pantalla y `renew()` necesita un perfil con la sesión en disco; #21 porque en móvil
  no hay forma legítima de sacar la cookie; #22 porque hoy no existe mecanismo autorizado en la
  USC y la REST API nueva de 5.3 no da paridad. Los tres documentos se citan, no se repiten.
- **Orden de rebase.** #20 ya está rebasado sobre `ac71691` (head `896c609`); cuando #13 avance,
  el rebase de esta rama debería ser trivial porque sus ficheros son nuevos.
- Base de desarrollo: HEAD de integración anterior (**PR #13**), que está incorporando #12 y
  #14. Cuando #13 avance, esta rama necesita **rebase**; los ficheros que añade son nuevos
  (`MCP_REMOTO.md`, `mcp/src/mcp_usc/remote_prototype.py`, `mcp/src/mcp_usc/public_deployment.py`
  y dos suites de pruebas), así que el conflicto esperable es nulo salvo en `mcp/tests/`.
- No se toca `main`, no se publica release, no se despliega, no se contrata nada.
- El prototipo no tiene entrada en la CLI ni en `serve`: publicar es una decisión, no un efecto
  secundario de instalar el paquete.
