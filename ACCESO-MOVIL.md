# Acceso desde el móvil: iPad/iPhone sin ordenador

Fase 2 y 4 de la [hoja de ruta](https://github.com/PabloPC05/campus-usc/blob/docs/roadmap-campus-accesible/ROADMAP.md), y puente con la 7. Este documento **diseña**; no
implanta nada, no pide credenciales y no toca el Campus.

## Objetivo

Que un estudiante pueda usar el Campus desde un iPad o un iPhone **sin tener un ordenador**:
instalar algo, entrar una vez y consultar sus asignaturas, entregas, notas y horarios desde el
propio dispositivo. Todo lo que hoy hace `campus`/`mcp-usc` en macOS, Windows o Linux.

## Dos cosas que no se confunden

| | **Acceso oficial** | **Login aislado local** |
|---|---|---|
| Qué es | Un mecanismo que USC o Moodle ofrecen *para programas de terceros*: token de servicio web, token personal de Moodle, cliente OAuth 2 registrado | La persona entra en la página oficial **en su propio dispositivo**, y ese dispositivo guarda su sesión para sí mismo |
| Quién lo autoriza | La universidad (habilitar servicios web, consentir una app, emitir tokens) | Nadie más que la persona: es su sesión, en su aparato |
| Qué hay hoy | Nada documentado públicamente en `cv.usc.es`; el README ya recoge `enablemobilewebservice = 0` | Es lo que hace la ventana aislada de la fase 2, y lo que este documento traslada al móvil |
| Qué implica | Depende de una autorización que este proyecto no tiene ni va a suponer | No depende de nadie, pero el proyecto tiene que ser honesto: es soportado por la web, no por una API |

La fase 2 no encontró ninguna vía oficial nueva: la única documentada, gratis y sin permiso
institucional es que **el propio estudiante se saque un token** de Moodle (clave de seguridad o
token personal) y se lo dé a la herramienta — y USC no documenta públicamente que lo exponga. En
el móvil, la conclusión es la misma. Se diseña el login aislado local, y se deja el token como
mejora si algún día existe.

## Lo que este diseño **no** hace

- **No captura credenciales.** No hay formulario propio, ni vista web que imite la de la USC, ni
  campos de correo/contraseña en ninguna pantalla de la app. La contraseña y el MFA se escriben
  en la página oficial de Microsoft/la USC, dentro de la sesión de navegación del sistema.
- **No exporta cookies a ningún servidor.** La `MoodleSession` no viaja a ninguna parte: ni a un
  proxy nuestro, ni a un MCP remoto, ni a un registro, ni a un servicio de terceros. Vive en el
  llavero del dispositivo y muere con `Salir`.
- **No centraliza sesiones.** Nada de «un servidor que guarda la sesión de cada estudiante para
  que el móvil la use»: eso es exactamente lo que la hoja de ruta prohíbe sin revisión de
  seguridad y autorización expresa.
- **No elude restricciones.** Si el tenant bloquea clientes no registrados o exige dispositivo
  conforme, la app se detiene y lo dice; no intenta parecer otra cosa.

## Limitaciones reales, por plataforma

### 1. Navegador móvil (Safari en iOS/iPadOS, y cualquier navegador en iOS)

- **Una web no puede leer la cookie del Campus.** `MoodleSession` es `HttpOnly`: JavaScript no la
  ve, y desde otro origen tampoco hay CORS que lo permita. No hay `fetch` posible contra
  `cv.usc.es` desde nuestra web.
- **No se puede automatizar el login desde una página.** Sin extensiones que exporten cookies (en
  iOS no hay equivalente al exportador de Safari de macOS para terceros), la página solo puede
  abrir la web oficial en una pestaña y esperar.
- **Nada de sesiones compartidas entre apps.** Safari no presta su `HttpOnly` a otra app; ese es
  justo el límite que hace segura la cookie.
- Lo único que un navegador móvil puede ofrecer con garantías: **abrir la web oficial** y, si se
  quiere, ser la interfaz de un servidor que corre en otro sitio (fase 7), que es precisamente lo
  que aquí no se quiere para la sesión.

### 2. App nativa (iOS/iPadOS)

- **No hay Python embebido viable.** El motor es Python; meterlo en una app de App Store no es
  una opción realista (tamaño, política de ejecución de código, mantenimiento). Una app nativa
  implicaría **reescribir el cliente HTTP** (Swift/URLSession) o un binario embebido con
  restricciones.
- **El login se hace en la sesión de navegación del sistema**, no en una vista propia:
  `ASWebAuthenticationSession` (o `SFSafariViewController`) abre la página oficial con las cookies
  que el sistema ya tenga, y permite volver a la app. Ahí sí hay MFA y «Mantener la sesión
  iniciada» como en la web.
- **La cookie se queda en el dispositivo**: el llavero de iOS (`kSecClassGenericPassword`, con
  acceso cuando el dispositivo está desbloqueado) o el almacén de cookies del propio
  `WKWebView`. **Pendiente de verificar en aparato real**: qué almacén de cookies comparte
  `ASWebAuthenticationSession` con un `WKWebView` de la misma app; es el punto técnico central y
  no se puede dar por hecho desde la documentación.
- **Firma y distribución.** Publicar en App Store exige cuenta de desarrollador (99 $/año) y
  revisión; TestFlight para la beta de la fase 6. Es coste real, fuera del presupuesto 0–5 €/mes.
- **Nada de segundo plano fiable**: iOS no garantiza refrescos periódicos; la renovación silenciosa
  de la fase 2 no se puede prometer igual.

### 3. PWA (web instalable)

- **No puede leer las cookies del Campus**: origen distinto, `HttpOnly`, y el
  `fetch` con `credentials: include` no cruza orígenes sin permiso del servidor.
- **En iOS, una PWA instalada tiene su propio almacén de cookies**, separado del de Safari
  [_verificar en dispositivo_]: aunque el estudiante ya esté dentro en Safari, la PWA arranca
  fuera. Y el login dentro de la PWA ocurre en una vista web incrustada, con reglas propias.
- **Almacenamiento efímero**: Safari/WebKit borra el almacenamiento de un sitio tras periodos de
  no uso [_7 días para storage de script; verificar el caso instalado_]. Una sesión guardada en
  `localStorage` no es un llavero y no debe usarse para la cookie (además sería legible por
  script: peor que `HttpOnly`).
- **Sin motores pesados**: no hay hilos, ni procesos, ni scraping concurrente, ni PDF parsing
  serio. Cualquier «trae los materiales» tendría que delegarse.
- Lo que una PWA **sí** puede hacer bien: ser una interfaz bonita y accesible (fase 5) y hablar
  con un motor local o con el MCP de fase 7 — pero entonces la sesión no está en ella.

## Opciones evaluadas

| Opción | Cómo se entra | Dónde vive la sesión | Coste / riesgo | Veredicto |
|---|---|---|---|---|
| **A. App nativa con login aislado** | `ASWebAuthenticationSession` sobre la página oficial; cookie recogida por la app y guardada en su llavero | En el dispositivo | App Store, dos clientes HTTP (Python y Swift), trabajo de verdad | **Recomendada a medio plazo** para «sin ordenador» de verdad |
| **B0. Solo lo público, ya** (fase 7) | Conector a datos públicos de `usc.gal` + el alumno comparte sus PDF con **su** asistente + PWA de consulta | No hay sesión del Campus que custodiar | 0–5 USD; nada de código nuevo de sesión | **Lo único que se puede dar hoy** sin ordenador ni sesión |
| **B1. PWA + motor local en la red de casa** | La PWA habla con `mcp-usc` en un equipo de la red | En ese equipo, no en el móvil | Sigue haciendo falta un ordenador encendido: no cumple «sin ordenador» | Solo como paso intermedio; B0 lo hace mejor |
| **C. Token personal de Moodle** | El estudiante crea el token en Moodle y lo pega en la app | En el llavero del dispositivo; sin cookies | Depende de que USC lo habilite (sin verificar) | **La mejor si existe**: simple, revocable, sin cookies |
| **D. Puente remoto que guarda sesiones** | La app manda su sesión a un servidor nuestro | En un servidor | Prohibido por la hoja de ruta y por privacidad | **Descartada** |

**Recomendación.** Diseñar la app nativa (A) de forma que **C encaje sin reescribir nada**: el
contrato de la fase 2 ya separa «cómo se entra» de «qué se hace con la sesión», y un token es un
método más. Mientras no haya app, lo honesto no es B1 sino **B0**, que la fase 7 ya deja
documentado y que no necesita ni ordenador ni sesión.

**Lo público no es el Campus, y hay que decirlo tres veces.** B0 da titulaciones, horarios y
exámenes oficiales, y lo que el alumno decida compartir con su asistente; no da sus notas, ni sus
entregas, ni sus materiales privados, y **no usa ni necesita la `MoodleSession`**. Cualquier
interfaz que lo ofrezca tiene que decirlo en la misma pantalla, o el alumno entenderá «acceso a mi
Campus» y la expectativa es lo que se rompe.

**El gancho entre las dos fases.** El día que exista la app nativa (A), seguirá usando el conector
público como **segunda fuente** y no necesitará sesión para él: lo privado por la sesión del
dispositivo, lo público por donde ya funciona. Por eso A no bloquea B0 ni al revés.

**Cuando exista un mecanismo autorizado, A y C cambian de forma, no de sitio.** Lo que tendría que
pasar —tokens personales, cliente OAuth 2 público con PKCE, o servicio web acotado, con quién lo
habilita y qué pediríamos— está en `ACCESO-DELEGADO.md` (línea 1 del remoto, PR #22), con el
contrato del proveedor simulado que habrá que implementar antes.

## Qué se conserva de la autenticación local (fase 2)

El contrato de `campus_usc_core.auth_flow` está pensado para no atarse a una plataforma, y la app
nativa lo traduce pieza a pieza:

- `capabilities()` → qué puede hacer este dispositivo (¿hay navegador del sistema?, ¿llavero
  disponible?, ¿hay sesión y de qué generación?) **sin red**.
- `log_in()` → el mismo orden: renovación si el sistema recuerda la cuenta, ventana oficial aislada
  siempre que haga falta MFA; `LoginResult` con identidad, generación y almacén.
- Cancelación, tiempos máximos y errores con `code` estable (`no_browser`, `needs_person`,
  `timed_out`, `cancelled`…) se mantienen tal cual: son los que la interfaz necesita para explicarse.
- La generación de sesión y su regla («una respuesta de otra sesión se descarta») se conserva
  igual, en el almacén del dispositivo.
- El opt-in del navegador personal **no se traslada**: en iOS no hay exportador para terceros, y
  si lo hubiera seguiría siendo opt-in explícito.
- **El perfil del navegador es, en la práctica, la sesión en disco.** Lo que en el escritorio
  permite la renovación silenciosa (el perfil que «recuerda» la cuenta) es una credencial guardada,
  y por eso en una app nativa va al llavero del sistema y no a una carpeta de perfil sin cifrar; y
  por eso el multiusuario remoto con sesión no se puede sostener: el servidor acabaría guardando
  las cookies de Microsoft de cada alumno, que es peor que guardar la `MoodleSession`.

Nada de esto exige cambiar el motor: si la app nativa reescribe el HTTP, lo hace contra el mismo
contrato. Por eso la fase 2 va antes.

## Coordinación con la fase 7 (MCP remoto)

La fase 7 tiene su propio documento (`MCP_REMOTO.md`, PR #16) y decide el qué y el cuánto del
remoto; aquí solo se decide cómo se entra. Reparto, para que no se contradigan:

- **La vía móvil sin sesión es suya**: conector a datos públicos de `usc.gal`, exportación
  voluntaria (el alumno pasa sus PDF a **su** asistente) y PWA de consulta. Nada de eso manda
  datos ni credenciales a un servidor nuestro, así que no choca con este documento; es la opción
  **B0** de arriba.
- **La app nativa con sesión es de aquí** (opción A): la fase 7 remite a este documento y no
  decide sobre ella.
- **«Exportación voluntaria» significa el asistente del alumno**, no un servidor del proyecto. Si
  algún día se interpretara como «subir mis datos a la web del proyecto», dejaría de ser esta
  opción y pasaría a ser la descartada (D).

- **OAuth del MCP no es la sesión del Campus.** Un token OAuth nuestro (para que el móvil hable con
  un MCP remoto) no otorga permisos en la USC ni sustituye a `MoodleSession`. Se mantienen
  separados en el diseño, en la configuración y en los registros.
- **El móvil no empuja la sesión al servidor.** Si algún día hay servidor remoto, este no recibe
  cookies de estudiantes. La arquitectura preferida deja la credencial en el dispositivo y, como
  mucho, manda peticiones ya autenticadas con consentimiento explícito y por usuario.
- **El transporte HTTP del MCP actual acepta `x-usc-moodle-session` en una cabecera**
  (`mcp/src/mcp_usc/request_credentials.py`): es para un servidor que corre **en el propio equipo**
  del estudiante. En un despliegue remoto esa cabecera sería exactamente «exportar la cookie al
  servidor», así que la fase 7 no puede apoyarse en ella sin revisión de seguridad y sin
  autorización; queda anotado como restricción de diseño, no como algo que este documento habilite.
  **No se queda en el papel**: el prototipo de la fase 7 (PR #16) rechaza esa cabecera con
  `400 credential_header_not_accepted` y un test que lo exige en las tres formas de escribirla, de
  modo que el silencio no se confunda con que funcionó. Cubre la ruta documentada —la que el propio
  motor sugiere cuando no hay navegador—, no es un filtro general.
- Fase 7 sigue siendo investigación y prototipo con fixtures: nada de sesiones reales fuera del
  dispositivo.

## Qué habría que verificar antes de prometer nada

1. Si `ASWebAuthenticationSession` y un `WKWebView` de la misma app comparten cookies (y con qué
   reglas de `WKWebsiteDataStore`).
2. Si iOS permite leer del llavero un elemento creado por la app tras reiniciar y con el móvil
   bloqueado (accesibilidad `kSecAttrAccessibleAfterFirstUnlock` y compañía).
3. Si `cv.usc.es` ofrece hoy token personal/clave de seguridad al estudiante (requiere mirarlo con
   una cuenta propia y su consentimiento, o preguntar a ATICA/CAU: `cau@usc.gal`).
4. Cómo se comporta la política de USC (MFA obligatorio, doble factor) con un cliente nativo que
   solo usa la sesión de navegación del sistema.

Ninguna de estas cuatro se ha comprobado aquí: este documento no ha abierto una cuenta ni ha
enviado una petición al Campus.

## Coste y tamaño

- **B (PWA + motor en casa):** cero euros, cero código nuevo de motor; la PWA es la fase 5 y un
  botón de emparejamiento con el MCP local. No cumple «sin ordenador».
- **A (app nativa):** el coste real es la cuenta de desarrollador y el cliente HTTP en Swift; el
  motor, el contrato y las pruebas no se duplican. Es la única opción que cumple el objetivo.
- **C (token):** el más barato de todos si USC lo habilita: sin cookies, sin navegador, sin
  scraping. Habría que añadir un método `token` al contrato, no una escalera nueva.

Mientras no se decida, el proyecto no gana código nuevo ni deuda: la fase 2 deja el contrato
listo y el móvil sigue siendo posible desde el navegador con la web oficial.
