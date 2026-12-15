# Prioridades para la migración total, si el piloto se aprueba

El orden no es «de lo más fácil a lo más difícil» sino «de lo que no cambia el contrato a lo que sí».
Cada fase tiene que poder pararse sin dejar al usuario peor que con el Python.

## Fase 2 — lecturas por REST (34 herramientas, P1)

El mismo transporte del piloto, pero con red de verdad. Es la fase que decide si el trait
`TransporteCampus` aguanta:

1. **`campus-auth::http`**: cliente del webservice de Moodle con `reqwest`, token de mínimo
   privilegio, URL base inyectable, tiempos de espera y `Retry-After`. Sin `println!`, sin trazas
   con headers: el logging seguro del oráculo (`httpx`/`httpcore` silenciados) se traduce en no
   registrar nada que lleve token. Es la rama `rust/academic-http` (#47), y trae una decisión
   pendiente: entra con `rustls`, y el paso de CI que hoy prohíbe `rustls` fallará a propósito hasta
   que alguien justifique qué pila TLS se admite. Ver el delta de integración de
   [`AUTH-SESION.md`](AUTH-SESION.md).
2. **Sesión y credenciales: ya no están en Python.** Esta parte de la fase 2 está hecha y es lo que
   cuenta [`AUTH-SESION.md`](AUTH-SESION.md):
   - el **llavero por plataforma** existe (`keyring =3.6.3` con Keychain, Administrador de
     credenciales y Secret Service), y la política de serie es el llavero o nada;
   - la **cookie y su `sesskey`** se guardan en el mismo almacén, en dos entradas
     (`moodle-session` y `moodle-sesskey`), y se borran juntas;
   - los **permisos** son `0600`/`0700` en Unix y el cierre de la herencia con `icacls` en Windows;
   - la **fuente de credencial** que el transporte pregunta en cada petición está escrita
     (`campus-auth::fuente`), con su tabla de correspondencia con #47;
   - el **acceso oficial interactivo** está compuesto y acotado (`campus-auth::flujo`): tres piezas
     inyectadas, tope de espera, cancelación, separación de cuenta y validación antes de guardar;
   - **entrar y cerrar sesión reservan el estado** con un cerrojo entre procesos
     (`<config>/sesion.json.lock`), con la comprobación de generación dentro, y fallan cerrado con
     `MOTIVO_ESTADO_OCUPADO` si no lo consiguen. Es lo que hace verdad que una sesión cerrada no
     reviva.

   Lo que falta para cerrarlo del todo, y son dos cosas distintas: el **proveedor oficial real**, que
   sigue bloqueado porque la USC no publica un mecanismo que esta aplicación pueda usar, y **quien
   escriba las tres piezas** que hablan con el navegador y lean el perfil dedicado. Ninguna de las
   dos se ha hecho.
3. **Las 34 lecturas P1**, empezando por las que un agente usa en cada conversación:
   `list_assignments`, `list_quizzes`, `list_announcements`, `list_notifications`,
   `list_course_contents`, `get_work_item`, `search_campus_content`.
4. **`calendar_ics`**: no necesita red ni sesión —es texto puro (RFC 5545)— y convierte
   `export_calendar_ics` en una herramienta que se puede migrar sin tocar autenticación.

Riesgo dominante: que la normalización dependa de detalles del REST que los fixtures no enseñan
(campos que a veces faltan, tipos que cambian). Mitigación: grabar respuestas **reales** con
consentimiento explícito, anonimizadas, como fixtures nuevos del arnés.

## Fase 3 — escrituras con confirmación (42 herramientas, P2)

Es la fase con más riesgo y la que menos prisa tiene, porque las escrituras son pocas por sesión y
el coste de un fallo es alto.

1. **El modelo de confirmación primero**, no las herramientas: `preview_*` + token + consumo
   atómico (`confirmations.py`, `contextual_actions.py`). Sin ese modelo portado y probado, cada
   escritura es una oportunidad de duplicar un envío.
2. **Formularios y `sesskey`**: varias escrituras necesitan el formulario HTML con sesión. Eso
   exige scraping con cookies, exactamente lo que el piloto deja fuera. Habrá que decidir si se
   hace (con `scraper` o un parser propio) o si esas herramientas se quedan en Python.
3. **Las escrituras de solo lectura con efecto** (`inspect_submission_status`,
   `inspect_discussion_posts`, `download_course_files`) van **antes** que las destructivas y con el
   mismo tratamiento de confirmación: el oráculo ya las trata como lecturas con efecto y el ledger
   las marca así.

## Fase 4 — módulos externos (20 herramientas, P3)

Horarios, exámenes oficiales, catálogo de grados y web pública. Cada uno es un cliente HTTP con su
propia caché y su propio parser HTML:

- `campus-schedules`: módulo `horarios` + planes de estudio + horarios por centro.
- `campus-exams`: calendario oficial de exámenes, perfiles por grado, `source_url` siempre presente.
- `campus-public`: catálogo de grados y web pública, con `PublicHttpCache` (TTL, tamaño máximo,
  `stale-if-error`).

Estos módulos no dependen de la sesión del alumno, así que se pueden migrar en paralelo a la fase 3
y son buen candidato para el siguiente piloto: son lecturas puras de web pública, con la ventaja de
que su salida es texto y su caché es lo único con estado.

## Fase 5 — historial, ficheros y interfaz

- `campus-history`: instantáneas en disco y diff de cambios. Necesita decisiones de privacidad
  (dónde vive el archivo, permisos, qué se guarda) antes de escribir una línea de Rust.
- `campus-files`: descargas al disco del alumno, con permisos y nombres saneados.
- `campus-cli` + `campus-ui`: la terminal actual y la ventana futura. `campus-ui` ya tiene los
  modelos de vista. **La decisión de toolkit ya está tomada y medida** en `UI-NATIVA.md`: egui/
  eframe, porque es el único con árbol de accesibilidad probado, no arrastra WebView y es
  MIT/Apache-2.0; Slint queda fuera por licencia e Iced por no tener accesibilidad. La ventana
  nativa existe como binario aparte (`campus-usc-ui`) y lo que falta es firma y notarización en
  macOS y Windows, que es un problema de distribución, no de código.

## Qué se puede quedar en Python para siempre

Nada obliga a migrar el 100 %. Los candidatos razonables a quedarse:

- el asistente de instalación (`setup_wizard.py`), que es texto y preguntas;
- el lanzador del navegador del sistema (`system_browser.py`), que depende de integraciones del
  escritorio distintas en cada plataforma; en Rust sería el adaptador inyectado
  `flujo::AbrirOficial`, que este crate no trae;
- `safari_cookies.py` y `safari_session.py` no son «pendientes»: están **fuera por política**. No se
  lee el navegador personal de nadie, ni con opt-in, y `contrato` deja `safari_exporter` y
  `safari_allowed` en `false` siempre;
- cualquier herramienta cuyo valor esté en `pypdf` o en un parser de PDF.

El ledger marcaría esas herramientas como «fuera de alcance» en vez de «pendiente», y el servidor
Rust podría convivir con el Python como dos servidores MCP distintos. Eso también es una respuesta
válida: el piloto mide si el camino entero merece la pena, no si hay que terminarlo.

## Señales para parar

Si en la fase 2 aparece alguno de estos, conviene parar y replantear, no acelerar:

- la normalización real necesita más de un 20 % de código específico de Moodle por herramienta;
- el modelo de confirmación no se puede portar sin duplicar estado en dos procesos;
- el binario crece por encima de ~15 MiB en una plataforma sin ganar nada medible;
- la diferencia de arranque y memoria deja de importar porque el cliente MCP mantiene un solo
  servidor vivo toda la sesión (que es, de hecho, lo que hace un cliente MCP normal).
