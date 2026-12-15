# Fase 4, parte B: alternativa local en iPhone e iPad

**Estado:** informe de viabilidad con prototipo sintético. No se publica nada, no hay cuenta
de desarrollador, no se ha creado ningún proyecto de Xcode y no se ha tocado el Campus.

## Resumen

1. **No existe MCP local en iPhone.** La app de Claude en móvil usa conectores que se ejecutan
   en la nube de Anthropic: para MCP propio hace falta un servidor público por HTTPS en el 443.
   En iOS no hay servidor persistente posible, así que **MCP en móvil es la Fase 7 (remoto)**,
   no una versión móvil de esta fase.
2. **La vía honesta y barata es la exportación explícita**: el alumno comparte un documento
   desde Safari con la hoja de compartir y él decide qué sale de su teléfono. Sin sesión, sin
   cookies, sin red. Coste 0 y sin cuenta de desarrollador.
3. **La extensión Safari es técnicamente posible y estratégicamente mala**: obliga a app en la
   App Store, permiso por sitio, y su único atajo hacia el Campus es leer cookies de sesión,
   que es exactamente lo que el proyecto no hace y las guías de Apple condicionan a los términos
   del servicio.
4. **Una app nativa con Share Extension se puede hacer sin cuenta de pago** para probar
   (perfil de 7 días, 3 apps por dispositivo), pero distribuirla cuesta 99 USD/año y pasa por
   revisión. Solo tiene sentido si la beta demuestra que hace falta.
5. **No se promete nada que iOS no da**: ni servidor persistente, ni segundo plano, ni captura
   de sesión.

## Restricciones duras de esta fase

- No pedir contraseña ni capturar credenciales o sesiones; no transferir cookies.
- No prometer servidor persistente en iOS.
- No publicar ni desplegar; sin gasto y sin cuentas de pago.
- Datos sintéticos y pruebas que se puedan ejecutar sin dispositivo.

## Opciones, con lo que cuesta cada una

| Opción | Qué da | Coste y fricción | Riesgo | Veredicto |
| --- | --- | --- | --- | --- |
| **A. Exportación explícita** (hoja de compartir → texto limpio → asistente que ya usas) | El alumno comparte un PDF o una página y su asistente lo resume | 0 €, sin cuenta, funciona hoy | Bajo: nada sale sin que la persona lo elija | **Recomendada ahora** |
| **B. Atajos (Shortcuts)** con acciones integradas | Automatización gráfica: compartir → extraer texto → usar modelo on‑device | 0 €, sin cuenta | Medio: nombres de acciones y disponibilidad por versión | **Recomendada como receta**, no como producto |
| **C. App propia con Share Extension + App Intents** | Integración de primera clase, aparece en Compartir | 99 USD/año + revisión; 0 € para probar con perfil de 7 días | Medio: mantenimiento y marca | Solo si la beta lo justifica |
| **D. Extensión Safari (Web Extension)** | Puede leer y actuar sobre la página del Campus | App contenedora + 99 USD/año + revisión | **Alto**: permiso por sitio, cookies de sesión de un tercero, guías §5.2.2 | **Descartada como base** |
| **E. MCP remoto (Fase 7)** | MCP real en el móvil, a través del conector de Claude | Servidor público HTTPS 443, alojamiento y revisión de seguridad | Alto hasta resolver privacidad y autorización | Fuera de esta fase |
| **F. PWA** | Lectura y guías en pantalla de inicio | 0 € | Bajo, pero **Safari no soporta Web Share Target**: no recibe compartidos | Solo como web de presentación (Fase 5) |

## Hechos que sostienen la decisión

- **Sin servidor persistente.** iOS suspende la app al pasar a segundo plano y no existe ningún
  modo de ejecución en segundo plano para "servidor a la escucha"; las guías solo admiten
  segundo plano para VoIP, audio, localización, descargas puntuales y notificaciones.
- **Extensiones Safari iOS**: existen las Web Extensions (iOS 15+) dentro de una app; la página
  de fondo **no puede ser persistente** y el permiso se concede por sitio. La API `cookies`
  existe, así que leer la sesión del Campus es posible técnicamente, y por eso la descartamos.
- **Hoja de compartir**: una Share Extension se registra con `com.apple.share-services` y
  declara qué acepta (URL, página web, archivo, imagen, texto). El usuario elige la app y
  confirma: es consentimiento explícito por diseño.
- **Atajos**: desde iOS 16 una app expone acciones con App Intents; *Use Model* permite resumir
  en el dispositivo o en Private Cloud Compute. Los nombres exactos de las acciones de PDF
  (`Get Text from PDF`) son de fuentes comunitarias: hay que comprobarlos en el dispositivo.
- **Asistentes en móvil**: Claude admite conectores MCP remotos en móvil, pero **el servidor lo
  consulta Anthropic desde su nube**, no el teléfono. ChatGPT no admite MCP personalizado en
  móvil. Conclusión: no hay atajo para "MCP local en el bolsillo".
- **PWA**: sin Web Share Target en Safari (bug de WebKit abierto), push solo si se añade a la
  pantalla de inicio, sin sincronización en segundo plano.

## Coste de distribución Apple

| Concepto | Dato |
| --- | --- |
| Apple Developer Program | 99 USD/año |
| Apple Developer Enterprise | 299 USD/año, solo entidades con 100+ empleados y uso interno |
| Pruebas sin pagar | cuenta gratuita: perfil caduca a los 7 días, 3 dispositivos, 3 apps por dispositivo |
| TestFlight | 10 000 probadores externos y 100 internos por app; cada build dura 90 días |
| Revisión de App Store | según Apple, 50 % en menos de 24 h y 90 % en menos de 48 h |
| Reglas relevantes | §5.2.2 (permiso según los términos del servicio), §5.2.1 (marcas y material de la USC), §2.5.6 (WebKit) |

Implicación: cualquier opción que pase por App Store convierte un proyecto sin ánimo de lucro en
una obligación anual de 99 USD más mantenimiento de revisión. La opción A no.

## Camino propuesto, por etapas

1. **Ahora, sin gasto**: exportación explícita. El alumno comparte desde Safari lo que quiere
   (un PDF del tema, una página de avisos) y obtiene un texto limpio con procedencia. El
   prototipo de `prototipos/movil/` implementa el núcleo y sus guardas.
2. **Ahora, sin gasto**: receta de Atajos documentada (compartir → extraer texto → resumir con
   *Use Model* → copiar al chat). Es la misma idea, con piezas de Apple, y sirve para medir si
   el flujo convence antes de escribir una app.
3. **Beta (Fase 6)**: preguntar a estudiantes de iPhone/iPad si el paso de compartir les resulta
   aceptable o si necesitan que la app "esté ahí". Solo entonces decidir sobre la opción C.
4. **Fase 7**: si de verdad se quiere MCP en el móvil, es el conector remoto: servidor público,
   OAuth propio separado de la sesión del Campus, y revisión de privacidad antes de nada.

## Prototipo sintético incluido

`prototipos/movil/` contiene el núcleo que una Share Extension o una acción de Atajos llamaría:

- Convierte HTML, Markdown o texto en texto limpio (fuera `script`, `style` y marcado).
- Rechaza la carga entera, sin repetir el valor, si el archivo contiene algo que parece una
  sesión o una credencial (`MoodleSession=`, `PHPSESSID=`, JWT, `Bearer`, contraseña en claro).
- Solo admite enlaces `https` sin credenciales incrustadas y **no los abre**.
- Devuelve una carga con huella (SHA-256), límites y `procedencia: {red: false, sesion: false}`.
- Doce pruebas comprueban el texto, la determinación, los límites, las guardas y que el módulo
  no carga `socket`, `ssl`, `http.client` ni `urllib.request`.

Lo que el prototipo **no** es: no es una app, no usa frameworks de Apple, no se instala en el
teléfono y no habla con el Campus. Es la lógica que iría dentro de la extensión, probada sin
dispositivo.

## Lo que no se hará

- Leer cookies o sesiones del Campus desde Safari, ni siquiera con permiso del usuario.
- Pedir la contraseña de la USC dentro de una app.
- Prometer un servidor MCP local que iOS no permite mantener.
- Publicar en App Store, TestFlight o el directorio de extensiones en esta fase.

## Relación con el diseño de acceso móvil de la fase 2 (PR #21)

`ACCESO-MOVIL.md` (rama `docs/acceso-movil`) diseña el camino largo: app nativa, cliente HTTP
reescrito y login en la sesión de navegación del sistema (`ASWebAuthenticationSession`), con la
cookie en el llavero del dispositivo. Este informe no lo repite; aporta lo complementario:

- La **matriz de costes y límites** (99 USD/año, TestFlight, revisión, perfiles de 7 días) que
  decide si ese camino se puede pagar y mantener.
- La **exportación explícita** ya probada, que funciona hoy sin app, sin cuenta y sin sesión, y
  que sirve para medir si el flujo convence antes de escribir Swift.
- Una advertencia compartida: el punto que #21 deja abierto —qué almacén de cookies comparte
  `ASWebAuthenticationSession` con un `WKWebView` de la misma app— es requisito para que el
  camino largo funcione; hasta verificarlo en aparato real, no se promete.


## Preguntas abiertas

- ¿El paso "Compartir → app" es aceptable para un alumno de primero, o se pierde por el camino?
- ¿Cuántos materiales del Campus llegan ya en PDF descargable frente a páginas con sesión?
- Si se elige la opción C: ¿cuenta de desarrollador a nombre de quién, y con qué marca?
- ¿Tiene sentido llevar la exportación explícita también al escritorio (arrastrar y soltar)?

## Anexo: la receta de Atajos, paso a paso

Piezas: Safari (o Archivos) → hoja de compartir → Atajos → texto limpio → modelo en el
dispositivo → copiar. Sin app, sin cuenta, sin servidor.

1. En Atajos, crear un atajo nuevo y elegir que reciba entrada de la hoja de compartir, con
   tipos de entrada: archivos/PDF, URLs y texto.
2. Si la entrada es un PDF, extraer el texto; si es una página, quedarse con el texto del
   artículo. Si es una URL, el atajo no la abre: la pasa como referencia.
3. Pasar el texto a *Use Model* con el modelo **En el dispositivo** y un prompt corto
   («Resume estos apuntes y dime qué se evalúa»). Requiere Apple Intelligence.
4. Copiar el resultado al portapapeles o mostrarlo, y pegar o adjuntar en la app del asistente
   que el alumno ya use.

Advertencia: los nombres exactos de las acciones y su disponibilidad cambian entre versiones de
iOS; los de extracción de PDF son de fuentes comunitarias. Hay que verificarlos en el dispositivo
antes de documentar la receta para alumnos.

## Fuentes principales

Consultadas el 2026-12-15: `developer.apple.com` (ejecución en segundo plano, BGTaskScheduler,
Safari Web Extensions y sus permisos, `NSExtensionActivationRule`, App Intents, catálogo de
programas, TestFlight, revisión y guías de App Store); `support.apple.com` (Use Model en Atajos);
`webkit.org` (push y política de almacenamiento); `support.claude.com` y `help.openai.com`
(conectores y MCP en móvil); `github.com/mdn/browser-compat-data` (cookies y share target, dato
comunitario). Cada afirmación del informe procede de esas fuentes; lo dudoso está marcado como
no verificado en la investigación que lo respalda.
