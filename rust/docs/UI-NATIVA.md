# La ventana nativa del Campus: decisión, contrato y lo que falta

Esta línea del piloto (fase 2, ramas `rust/native-ui` y `rust/ui-configuracion`) entrega **la
primera interfaz gráfica real en Rust**: un binario aparte, `campus-usc-ui`, que se abre a demanda,
enseña el estado de las dos conexiones (Campus Virtual y correo de la USC), pide las órdenes al
motor y **pide aprobación humana antes de cualquier escritura**.

Y una cosa más, que es la que cambió después: la ventana **nace cerrada**. Su alcance es acceso y
configuración, no un cliente académico: no enseña cursos, ni notas, ni tareas, y no tiene de dónde
sacarlos. En modo cerrado no ofrece ni un botón que necesite una sesión, y lo dice.

No es una maqueta: es la ventana que se pinta, con sus estados, su teclado, sus temas, su árbol
accesible y sus capturas generadas desde el mismo código. Tampoco es la ventana que se empaqueta
todavía: la que se distribuye sigue siendo la de Qt de #40, y cambiar eso exige lo que está en
«Lo que falta» al final.

```sh
cd rust
cargo run --release -p campus-ui-desktop -- --resumen        # modo cerrado, las dos pantallas como texto
cargo run --release -p campus-ui-desktop                     # la ventana, en modo cerrado (sin sesión)
cargo run --release -p campus-ui-desktop -- --demostracion   # datos inventados, ninguna red
cargo run --release -p campus-ui-desktop -- --motor PROGRAMA # el contrato de #40, con un motor aparte
cargo test -p campus-ui-state -p campus-ui-desktop           # 109 pruebas, sin abrir ventana
```

## 1. Qué hay, en dos crates

| Pieza | Dónde | Qué decide |
| --- | --- | --- |
| estados, textos, modos, configuración de la credencial, permisos, aprobación, teclado, contraste | `crates/campus-ui-state` | **todo** lo que se puede decidir sin pintar |
| la ventana | `crates/campus-ui-desktop` | pintar, recoger teclas y ratón, hablar con el motor |
| los estados sintéticos | `crates/campus-ui-desktop/fixtures/*.json` | seis documentos escritos a mano |
| las capturas | `crates/campus-ui-desktop/tests/snapshots/*.png` | generadas por la propia ventana |
| las sondas de medición | `evaluacion/` | lo que cuesta cada toolkit, medido |

Separarlo no es purismo: `campus-ui-state` no depende de `eframe`, así que sus 48 pruebas corren
en cualquier sitio, sin GPU y sin pantalla, y si mañana se cambia de toolkit se reescribe la
cáscara y no los estados. `campus-ui-desktop` no decide ni un texto.

## 2. La decisión: egui/eframe, y por qué

Se midieron cuatro toolkits con la misma ventana mínima y el mismo procedimiento
(`evaluacion/medir.py`: `target/` borrado, `cargo build --release` cronometrado, ventana abierta,
memoria muestreada 30 veces, cierre pedido con SIGTERM). macOS 26.7, Apple Silicon, Rust 1.100,
perfil `release`:

| Sonda | Compilación en frío | Binario | RSS en reposo | Arranque al primer fotograma | Hijos | Árbol accesible |
| --- | --- | --- | --- | --- | --- | --- |
| **egui 0.38 (elegido)** | 45,9 s | 7,4 MB | 109,1 MB | **131 ms** | 0 | **AccessKit, probado aquí** |
| Iced 0.14 | 53,7 s | 4,9 MB | 97,0 MB | 384 ms | 0 | **no existe**: sin `accesskit` |
| Slint 1.19 | 94,2 s | 13,5 MB | 97,0 MB | 128 ms | 0 | AccessKit (función `accessibility`) |
| Tauri 2.13 (WebView) | 66,4 s | 9,9 MB | 99,7 MB | **sin medir**: el gancho de carga no llegó en 30 s | 0 | la del WebView; no se puede leer desde Rust |

El binario del producto, con el mismo procedimiento: **5,0 MB**, **118,5 MB** de RSS con la
ventana abierta y **6,5 MB** sin abrirla (`--resumen`), arranque de 110 ms al primer fotograma,
cierre en 9 ms y **cero procesos hijos** antes y después de cerrar.

Cómo se lee esto, sin adornos:

- **Iced queda fuera por accesibilidad, no por número.** Su binario es el más pequeño y su memoria
  menor, pero 0.14 no depende de `accesskit`: un lector de pantalla no tiene árbol que leer. Una
  interfaz que no se puede usar con lector de pantalla no es una interfaz que se pueda enviar.
- **Slint pierde por licencia y por tamaño.** Se licencia como GPL-3.0-only, royalty-free con
  atribución o comercial; este repositorio es MIT y no se va a cambiar por una ventana. Además es
  el que más tarda en compilar y el que más ocupa. Su árbol accesible sí existe (función
  `accessibility`), pero no se probó: la sonda no llega a leerlo.
- **Tauri pierde por lo que arrastra y por lo que no se puede probar.** Mete un WebView del
  sistema: el árbol accesible lo construye el WebView a partir del HTML y desde Rust no hay forma
  de leerlo ni de probarlo, justo lo contrario de lo que hace falta aquí. Además, en esta medición
  ni siquiera anunció la carga de la página.
- **egui gana por descarte razonado, no por goleada.** Es el único con árbol accesible integrado,
  probado y con pruebas que fallan si se rompe; arranca rápido; es MIT/Apache-2.0; y no trae
  WebView. Su memoria con ventana es la más alta de las cuatro (118,5 MB con la ventana del
  producto), y eso hay que decirlo: **en memoria no se gana nada frente a Qt** (96 MB en #40). Lo
  que se gana es arranque, tamaño (5 MB frente a 340 MB instalados de Qt), no arrastrar un
  intérprete de Python y poder probar la accesibilidad en CI.

Detalle que también hay que decir: la sonda de egui usa `glow` (OpenGL) y la de Iced `tiny-skia`
(software), porque es la variante más ligera de cada uno. No es una comparación de renderizadores
iguales, y la memoria con ventana lo nota: la mayor parte de esos ~110 MB es el driver gráfico del
sistema, no el toolkit. Sin ventana, el proceso del producto ocupa 6,5 MB.

## 3. Los tres modos, y por qué el de por defecto está cerrado

La ventana no adivina qué puede hacer: lo dice. Un **modo** es la verdad del binario y se pinta en la
cabecera, antes que ningún botón.

| `Modo` | Cómo se pide | Qué hay detrás | Qué se ofrece |
| --- | --- | --- | --- |
| `cerrado` | **por defecto**, o `--modo cerrado` | nada: ni sesión, ni datos, ni red | nada que necesite una sesión; solo la configuración de la credencial y el tema |
| `fixtures` | `--demostracion`, `--estado FICHERO` o `--modo fixtures` | el Campus sintético de este crate | las órdenes que el motor sintético contesta, con el aviso de demostración en la cabecera |
| `motor` | `--motor PROGRAMA` o `--modo motor` | un programa aparte por el contrato de líneas JSON de #40 | lo que ese programa ofrezca, resuelto por él |

Es la misma decisión que la del servidor MCP (`campus-cli::acceso`) y por la misma razón: **no hay
caída a datos sintéticos**. Antes de esto, `campus-usc-ui` nacía en modo de demostración y enseñaba
«Entrar en el Campus» con un motor de mentira detrás, avisando solo al final del texto. Ahora nace
cerrada, y en cerrado **no hay ni un botón que pida una sesión**: ni entrar, ni reconectar, ni
descargar el navegador. Lo que hay en pantalla es lo que se puede cumplir.

En modo cerrado la ventana sigue teniendo algo que decir, y lo dice: que no hay motor de acceso, que
las dos conexiones están como están y dónde va la credencial cuando la haya. Eso no necesita sesión y
por eso es la única oferta. El motor del modo cerrado (`motor::SinMotor`) no inventa estados ni
siquiera para `log_in`: contesta el documento cerrado y rechaza cualquier orden con un fallo que se
lee.

Los argumentos que se contradicen no se aceptan: `--modo cerrado --motor …` sale con código 2 y un
mensaje, en vez de decidir por su cuenta cuál de los dos gana.

### 3.1 La pantalla de configuración mínima

`campus_ui_state::configuracion` decide los textos; la cáscara los pinta. Se abre con el botón
«Configuración de la credencial» desde la pantalla del estado, se vuelve con «Volver al estado» o con
Escape, y está en los tres modos porque no necesita sesión. Contesta cuatro cosas y una más:

| Bloque | Qué dice |
| --- | --- |
| Tu credencial ahora mismo | lo que se sabe: sin motor, demostración, sin credencial, o dónde está (llavero, archivo privado, entorno, petición) |
| Dónde se pega el token | **aquí no**: la ventana no tiene campo para una credencial. La pone el motor en el llavero (`mcp-usc` / `moodle-session`) o, sin llavero, en el archivo privado 0600 dentro de una carpeta 0700; `USC_MOODLE_SESSION` da una sesión suelta para una ejecución |
| Qué se guarda y qué no | la sesión que emite la web oficial y sus metadatos; nunca la contraseña, ni el aviso del móvil, ni nada del navegador personal. Esta ventana no guarda nada en ningún sitio |
| Cómo se borra | con `log_out` del motor, que quita las dos copias; esta ventana no borra nada y no finge un botón que no haría nada. Sin motor, los dos caminos a mano: la entrada del llavero o el archivo privado |
| Sin red y sin telemetría | no manda nada a ninguna parte y no escribe un registro de lo que se hace en ella |

Lo que **no** hay en esa pantalla, a propósito: ni un cuadro de texto, ni un botón de guardar, ni de
borrar, ni un enlace que abra nada. Una prueba comprueba que el texto no lleva `wstoken`, `password`,
`cookie`, `MoodleSession`, `Bearer` ni una ruta del sistema, en las ocho situaciones posibles de la
credencial.

En modo cerrado no se sabe qué hay guardado en el equipo, y por eso no se dice que haya nada: la
ventana no lee el llavero ni el archivo privado, no tiene código para hacerlo. En demostración, la
sesión del documento es inventada y la pantalla lo dice en vez de hacerla pasar por una de verdad.

### 3.2 Lo que queda fuera del alcance, y por qué

El alcance de esta fase es **acceso y configuración**. La ventana no es un cliente académico y no se
va a convertir en uno por esta vía:

- **no hay listados de cursos, ni notas, ni tareas, ni expediente**, y no hay de dónde sacarlos: los
  dos crates de la interfaz no dependen de `campus-core`, `campus-auth`, `campus-mail`,
  `campus-writes`, `campus-public` ni `reqwest`, y una prueba lo comprueba leyendo los manifiestos;
- **ninguna acción académica se ofrece jamás**: una prueba recorre las tres pantallas reales y falla
  si aparece una clave de esa familia (`list_courses`, `get_my_grades`, `list_pending_work`, …);
- **el vocabulario de expediente no aparece en pantalla**, ni siquiera para decir que no existe: otra
  prueba busca curso, nota, tarea, expediente y calificación en el texto de las tres pantallas;
- la **demostración** —el diálogo de aprobación con una petición inventada— solo existe en modo
  `fixtures`, y ese modo lleva su aviso en la cabecera: es lo único que se parece a un uso real y está
  separado del modo con motor.

Si una fase futura quiere enseñar el Campus, será otro crate y otra pantalla, no un añadido aquí.

## 4. Los estados, que son los de #40

Los estados no se inventan aquí: son los del contrato de #40 (su `docs/ONBOARDING-ESCRITORIO.md`,
que vive en la rama `desktop/local-onboarding` y todavía no está en esta) y sus palabras son las
mismas, con prueba que lo fija.

| `campus_state` | Lo que se lee | Tono |
| --- | --- | --- |
| `disconnected` | Sin conexión | neutro |
| `connecting` | Conectando… | en marcha |
| `connected` | Conectado | bien |
| `expired` | Sesión caducada | caducado |
| `reconnecting` | Reconectando… | en marcha |
| `error` | No se pudo conectar | fallo |

| `state` de la pantalla | Cuándo |
| --- | --- |
| `ready` | hay ventana y hay pantalla: se ofrece entrar |
| `busy` | hay un intento en marcha: la principal no se puede pulsar y se dice |
| `no_screen` | no hay pantalla: no se ofrece nada que necesite a una persona |
| `no_browser` | hay pantalla y no hay navegador: se ofrece descargar el de acceso |

El correo tiene sus propios cuatro estados (`unavailable`, `connected`, `expired`, `error`) y
**nunca se deriva del Campus**: son dos filas, siempre las dos, siempre en ese orden, y una prueba
fija que un correo roto no cambia el estado del Campus.

Los fallos son el catálogo de #40 con las mismas frases, y la regla se prueba sola: **solo
`no_browser` propone descargar algo**. Un código nuevo no se inventa: se enseña con su código a la
vista.

## 5. La aprobación de escrituras: qué hace la ventana y qué no

La ventana **no escribe**. Enseña la petición que le llega y devuelve un sí o un no; la vista
previa, el token y el consumo atómico son de `campus-writes` (fase 3). Lo que sí está aquí, y se
prueba:

- **no se aprueba a ciegas**: sin resumen y sin parámetros no hay aprobación posible (rechazar sí
  se puede siempre);
- **una aprobación, una escritura**: la petición se consume al decidirla; la segunda vez no existe;
- **caduca**: pasada su hora no se aprueba aunque siga en pantalla, y el silencio es un no;
- **nada de secretos**: un par cuyo nombre suena a credencial se muestra redactado.

Lo que se envía por defecto es `SoloLectura`: no hay peticiones y cualquier decisión se rechaza, así
que **con el binario de hoy es imposible provocar una escritura**. La demostración (`--demostracion`)
enseña el diálogo con una petición inventada y lo dice en la propia ventana.

## 6. Teclado, foco y accesibilidad

Lo que se prueba con `egui_kittest`, sin abrir ventana, sobre el mismo `eframe::App` que se ejecuta:

| Qué | Prueba |
| --- | --- |
| el árbol accesible tiene las dos conexiones y los botones con nombre | `el_arbol_accesible_tiene_las_dos_conexiones_y_los_botones_con_nombre` |
| el foco empieza en la acción principal | `el_foco_empieza_en_la_accion_principal` |
| Tab recorre en el orden del contrato y da la vuelta | `tab_recorre_los_controles_en_el_orden_del_contrato` |
| Shift+Tab va hacia atrás | `shift_tab_vuelve_hacia_atras` |
| Intro y Espacio activan lo enfocado | `intro_activa_el_boton_enfocado_y_el_estado_avanza`, `espacio_activa_igual_que_intro` |
| el ratón también, sin perder el foco | `el_raton_tambien_activa_y_no_se_pierde_el_foco` |
| Escape cierra el fallo y no la ventana | `escape_quita_el_fallo_y_no_toca_el_estado` |
| mientras conecta no se puede pulsar dos veces | `mientras_conecta_la_ventana_lo_dice_y_no_deja_pulsar_dos_veces` |
| la aprobación se enseña y se decide una vez | `la_aprobacion_ensena_la_peticion_y_se_decide_una_vez` |
| sin llavero de escrituras no hay diálogo | `con_escrituras_de_solo_lectura_no_hay_dialogo_de_aprobacion` |
| no se cuela un secreto ni una ruta en pantalla | `la_ventana_no_ensena_secretos_ni_rutas` |
| el modo cerrado no ofrece nada que pida sesión | `el_modo_cerrado_no_ofrece_nada_que_necesite_una_sesion`, `en_modo_cerrado_el_teclado_no_encuentra_ninguna_orden_que_pedir` |
| el modo cerrado dice que no hay motor y mantiene las dos conexiones | `el_modo_cerrado_dice_que_no_hay_motor_y_sigue_enseñando_las_dos_conexiones` |
| la configuración cuenta dónde va el token y cómo se borra | `la_configuracion_desde_el_modo_cerrado_cuenta_donde_va_el_token_y_como_se_borra` |
| se vuelve de la configuración sin cerrar la ventana | `volver_de_la_configuracion_deja_la_ventana_donde_estaba` |
| con motor y sin sesión se dice que no hay credencial | `con_un_motor_y_sin_sesion_la_configuracion_dice_que_no_hay_credencial` |
| la demostración se anuncia como demostración | `la_demostracion_se_anuncia_como_tal_en_la_cabecera` |
| `--resumen` contesta sin GPU y lleva las dos pantallas | `el_resumen_contesta_sin_ventana_y_lleva_las_dos_pantallas` |
| el árbol accesible de la configuración solo tiene volver y el tema | `la_pantalla_de_configuracion_solo_ofrece_volver_y_el_tema` |

El foco es de egui y el orden es de la vista: se pintan los botones en el orden del contrato y egui
los recorre con Tab en ese mismo orden, con el nombre de cada control en el árbol de AccessKit. Un
botón deshabilitado no está en la pestaña.

**Contraste medido, no estimado.** Los tres temas (claro, oscuro, alto contraste) están en
`campus_ui_state::tema`, con la fórmula de WCAG 2.1 y umbrales de prueba: 4,5:1 para todo el texto,
7:1 para el texto principal en alto contraste, 3:1 para bordes y anillo de foco. Si alguien cambia
un color y baja del umbral, falla una prueba.

### Límites, dichos enteros

- **No se ha probado un lector de pantalla real.** Ni VoiceOver, ni NVDA, ni Orca han leído esta
  ventana. Lo que se prueba es el árbol de AccessKit: papeles, nombres, estado y foco. Que el árbol
  esté bien es condición necesaria, no suficiente.
- **No se ha visto a mano en Windows ni en Linux.** Aquí solo hay macOS. La matriz de CI compila y
  ejecuta las pruebas de interfaz en los tres sistemas, pero «compila y pasa las pruebas headless»
  no es «se ve bien».
- **Ni Wayland ni GNOME/KDE reales.** egui usa winit; Wayland está compilado y no ejecutado.
- **El contraste es una fórmula, no una pantalla.** No dice nada de reflejos, brillo bajo ni
  daltonismo más allá de la razón de contraste.
- **La ventana del producto no es la que se empaqueta todavía** (sigue siendo Qt, #40) y no hay
  firma, notarización ni instalador.
- **La pantalla de configuración y el modo cerrado no tienen captura todavía.** Están probados por el
  árbol accesible y por `--resumen`, pero las instantáneas PNG son de antes y no se han regenerado:
  hace falta una máquina con GPU (`UPDATE_SNAPSHOTS=1 cargo test -p campus-ui-desktop --features
  capturas --test capturas`), y no se ejecuta en CI a propósito.

## 7. Convenciones por plataforma: lo que se sigue y lo que no

| Idea | macOS (HIG) | Windows (Fluent) | Linux (GNOME/KDE) | Aquí |
| --- | --- | --- | --- | --- |
| Una acción principal por pantalla | sí | sí | sí | sí, y el foco empieza ahí |
| Botón de 28–36 pt de alto | 28 | 32 | 34 | 36 |
| Esquinas 4–6 px | 6 | 4 | 6 | 6 |
| Texto del sistema | San Francisco | Segoe UI | Cantarell/Noto | fuente propia de egui (limitación real) |
| Tema claro/oscuro del sistema | sí | sí | sí | tres temas propios; no se hereda el del sistema a propósito |
| Escape cierra lo de arriba, no la ventana | sí | sí | sí | sí |
| Tab recorre todo, con anillo visible | sí | sí | sí | sí, con anillo de 2 px |
| Retorno activa lo enfocado | sí | sí | sí | sí |
| Nombre accesible en cada control | sí | sí | sí | sí, probado |

Lo que se aparta a propósito: **no se usa la tipografía del sistema** (egui trae la suya; usar la
del sistema exigiría la función `system_fonts`, que se dejó fuera para no crecer) y **no se hereda el
tema del sistema** (para que «claro» sea claro aunque el escritorio esté en oscuro, que es lo que
espera quien acaba de pulsar «Tema: claro»).

## 8. Contrato con las otras líneas del piloto

La ventana consume **dos costuras estrechas** y no toca nada más. Ninguna de las dos existe todavía
en las ramas hermanas; esto es lo que tienen que cumplir.

### 8.1 Con `rust/local-auth`: el motor, por líneas JSON

Es el contrato de #40, sin cambios (su `docs/ONBOARDING-ESCRITORIO.md`): una orden JSON por línea por
`stdin`, una respuesta `state` por orden, líneas `status` mientras corre, `error` con código.

```text
{"command": "state"}                    -> {"type":"state","protocol":1,"state":{…}}
{"command": "log_in"}                   -> la escalera oficial (bloqueante, con ventana)
{"command": "reconnect"}                -> solo la cuenta recordada, sin ventana
{"command": "log_out"}                  -> cierra aquí y en el Campus
{"command": "install_browser"}          -> la descarga explícita de ~160 MB
```

La ventana se engancha con `--motor /ruta/al/programa` y **un proceso por orden**: escribe la línea,
lee hasta la respuesta y cierra el proceso. Ni daemon, ni hilo de fondo, ni temporizador; si el
programa no contesta, se dice y no queda nada vivo.

El documento `state` que se pinta es el de #40:

```json
{
  "title": "Entrar en el Campus",
  "state": "ready",
  "explanation": "…",
  "primary": {"action": "log_in", "text": "Entrar en el Campus"},
  "secondary": [{"action": "log_out", "text": "Cerrar la sesión de este equipo"}],
  "notices": ["…"],
  "session": {"present": false, "credential": "keyring"},
  "writes": {"enabled": false},
  "campus_state": "disconnected",
  "connections": [
    {"id": "campus", "state": "disconnected", "value": "Sin conexión", "detail": "…"},
    {"id": "email", "state": "unavailable", "value": "No configurado (opcional)", "detail": "…"}
  ]
}
```

Invariantes que la ventana no rompe y que el motor no puede romper sin cambiar el contrato:

1. **nada de secretos en el estado**: `credential` es la ubicación (`keyring`, `private_file`…), no
   el valor; la ventana no tiene ningún campo donde guardar un token, una cookie o una contraseña;
2. **una orden en marcha como mucho**: la principal se deshabilita y se dice que se espere;
3. **las dos conexiones son independientes**: dos filas, siempre, y el estado de una no se deriva
   del de la otra;
4. **la cáscara no decide estados ni textos**: llegan resueltos; un campo nuevo se ignora.

### 8.2 Con `rust/safe-writes`: la petición de aprobación

Lo que la ventana necesita es mínimo y está en `campus_ui_desktop::Escrituras`:

```rust
fn peticion(&self) -> Option<Peticion>;                       // lo que hay que decidir ahora
fn decidir(&mut self, id: IdPeticion, veredicto: Veredicto, ahora: Momento) -> Result<(), Veto>;
```

`Peticion` lleva `herramienta`, `resumen`, los pares ya redactados y `valida_hasta`; `Veredicto` es
`Aprobar` o `Rechazar` y su clave viaja como `approve`/`reject`. `Veto` dice por qué no se pudo
(`Desconocida`, `YaDecidida`, `Caducada`, `SinVistaPrevia`) y su texto ya está en español. La
ventana no genera tokens, no decide caducidades propias y no guarda nada: el modelo de confirmación
manda.

Hasta que esa implementación exista, la que se envía es `SoloLectura`, y con ella no hay peticiones
ni aprobaciones posibles.

## 9. Delta en los ficheros compartidos (para el integrador)

Esta línea **solo** añade, no reescribe. Lo que toca de lo compartido, para que el integrador lo
sepa antes de fusionar:

| Fichero | Cambio |
| --- | --- |
| `rust/Cargo.toml` | dos miembros nuevos (`crates/campus-ui-state`, `crates/campus-ui-desktop`) y una dependencia de workspace: `eframe = "=0.38.1"` con `glow` y `accesskit`, sin `wgpu` |
| `rust/Cargo.lock` | entradas nuevas de `eframe`/`egui`/`winit`/`accesskit` y sus dependencias transitivas |
| `rust/docs/CRATE-BOUNDARIES.md` | dos filas nuevas y el sentido de dependencia de la ventana |
| `rust/docs/SECURITY.md` | la fila «no hay toolkit gráfico en el árbol» deja de ser cierta y se sustituye por lo que sí se garantiza |
| `rust/docs/MIGRATION-PRIORITIES.md` | una nota en la fase 5: la decisión de toolkit ya está tomada y medida |
| `.github/workflows/rust.yml` | el trabajo `interfaz` ejecuta las pruebas de la ventana y `--resumen` en los tres sistemas, en modo cerrado y en modo de demostración, y comprueba que un modo que se contradice no arranca |

Lo que **no** se toca: `crates/campus-core`, `campus-auth`, `campus-protocol`, `campus-ui` ni
`campus-cli`; ni el paquete Python; ni `rust/parity-harness/`; ni `main`.

`cargo tree` sigue sin `reqwest`, `hyper`, `openssl`, `native-tls` ni `rustls`: la ventana no tiene
cliente HTTP ni lo tendrá. Lo que sí entra con `eframe` es `winit`, `glow`/`glutin` y `accesskit`,
que es exactamente el precio de tener ventana.

## 10. Capturas

Generadas desde la ventana real, con datos inventados, por
`cargo test -p campus-ui-desktop --features capturas --test capturas` (necesita GPU; no corre en
CI a propósito). Son del modo de demostración: **el modo cerrado y la pantalla de configuración aún
no tienen instantánea**, y hasta que la tengan se miran con `--resumen` y con las pruebas del árbol
accesible.

| Estado | Claro | Oscuro | Alto contraste |
| --- | --- | --- | --- |
| sin conexión | [`desconectado_claro.png`](../crates/campus-ui-desktop/tests/snapshots/desconectado_claro.png) | [`desconectado_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/desconectado_oscuro.png) | — |
| conectando | [`conectando_claro.png`](../crates/campus-ui-desktop/tests/snapshots/conectando_claro.png) | — | — |
| conectado | — | [`conectado_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/conectado_oscuro.png) | — |
| caducado con correo roto | [`caducado_correo_roto_claro.png`](../crates/campus-ui-desktop/tests/snapshots/caducado_correo_roto_claro.png) | — | — |
| sin navegador | — | — | [`sin_navegador_alto_contraste.png`](../crates/campus-ui-desktop/tests/snapshots/sin_navegador_alto_contraste.png) |
| aprobación de una escritura | [`aprobacion_claro.png`](../crates/campus-ui-desktop/tests/snapshots/aprobacion_claro.png) | [`aprobacion_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/aprobacion_oscuro.png) | — |

## 11. Lo que falta para que esto sustituya a la ventana de Qt

1. **Un lector de pantalla real** en los tres sistemas, y una revisión con alguien que use uno.
2. **La implementación de `Escrituras`** desde `campus-writes`, con su modelo de confirmación
   probado; hoy es un diálogo sin nada detrás.
3. **El motor de `local-auth`** de verdad, hablando el contrato de §8.1: hoy el único motor que hay
   es el sintético.
4. **Ver la ventana en Windows y Linux**, y con Wayland.
5. **La captura del modo cerrado y de la configuración**, que hoy solo están probadas por texto.
6. **Firma, notarización y empaquetado**, que es un problema de distribución y no de código.
7. **Decidir si merece la pena**: en memoria no se gana frente a Qt; se gana en arranque, tamaño,
   accesibilidad medible y no arrastrar Python.
