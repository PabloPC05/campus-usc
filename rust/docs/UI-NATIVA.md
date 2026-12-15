# La ventana nativa del Campus: decisión, contrato y lo que falta

Esta línea del piloto (fase 2, nacida en `rust/native-ui` y recuperada en `rust/distribution-completion`)
entrega **la primera interfaz gráfica real en Rust**: un binario aparte, `campus-usc-ui`, que se abre a
demanda —lo lanza una persona y nunca lo abre el servidor MCP—, enseña el estado de las dos conexiones
(Campus Virtual y correo de la USC), pide las órdenes al motor y **pide aprobación humana antes de
cualquier escritura**. Su alcance es acceso y configuración: no es un cliente académico.

No es una maqueta: es la ventana que se pinta, con sus estados, su teclado, sus temas, su árbol
accesible y sus capturas generadas desde el mismo código. Y desde esta fase **sí viaja en el artefacto
nativo**: `campus-dist` la empaqueta como componente `ui` en los seis destinos, con su sha256, su
`--version` y su `--resumen`, y CI la ejecuta sin pantalla. Lo que no hace todavía es sustituir a la
ventana de Qt del producto Python (#40): el paquete que se distribuye hoy por Python sigue siendo ese,
y este binario no se ha instalado ni abierto desde el artefacto en una máquina de nadie.

```sh
cd rust
cargo run --release -p campus-ui-desktop -- --resumen             # la pantalla como texto, sin ventana
cargo run --release -p campus-ui-desktop -- --modo fixtures       # datos inventados, ninguna red
cargo run --release -p campus-ui-desktop -- --version             # nombre y versión, sin ventana
cargo test -p campus-ui-state -p campus-ui-desktop                # todas, sin abrir ventana
```

Sin `--modo`, la ventana arranca en **modo cerrado**, igual que el servidor: sin sesión, sin datos y
sin red, diciendo dónde va la credencial y cómo se borra. La demostración se pide (`--modo fixtures`,
o su alias `--demostracion`) y lo dice en la propia ventana; `--motor` es el modo de acceso, y una
combinación que se contradice —`--modo cerrado --motor …`, `--modo motor` sin `--motor`— no arranca:
sale con 2 y lo explica.

`--resumen` y `--version` contestan por la salida estándar y salen con 0 sin llegar a crear la
ventana: `--version` imprime `campus-usc-ui <versión del workspace>`, la que fija
`Cargo.toml` para todos los crates.

## 1. Qué hay, en dos crates

| Pieza | Dónde | Qué decide |
| --- | --- | --- |
| estados, textos, permisos, aprobación, teclado, contraste | `crates/campus-ui-state` | **todo** lo que se puede decidir sin pintar |
| la ventana | `crates/campus-ui-desktop` | pintar, recoger teclas y ratón, hablar con el motor |
| los estados sintéticos | `crates/campus-ui-desktop/fixtures/*.json` | seis documentos escritos a mano |
| las capturas | `crates/campus-ui-desktop/tests/snapshots/*.png` | generadas por la propia ventana |
| el registro de la medición | `evaluacion/` | lo que costó cada toolkit y cómo se midió |

Separarlo no es purismo: `campus-ui-state` no depende de `eframe`, así que sus 48 pruebas corren
en cualquier sitio, sin GPU y sin pantalla, y si mañana se cambia de toolkit se reescribe la
cáscara y no los estados. `campus-ui-desktop` no decide ni un texto.

Las sondas de los cuatro toolkits (`evaluacion/egui`, `evaluacion/iced`, `evaluacion/slint` y
`evaluacion/tauri`) no están en esta rama: se quedan en `rust/native-ui`, con sus revisiones y sus
`Cargo.lock`. Aquí queda solo el registro de la medición —`evaluacion/README.md`, `medir.py` y
`mediciones.json`— y el producto. Para repetir la medición se compilan las sondas en esa rama.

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

## 3. Los estados, que son los de #40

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

## 4. La aprobación de escrituras: qué hace la ventana y qué no

La ventana **no escribe**. Enseña la petición que le llega y devuelve un sí o un no; la vista
previa, el token y el consumo atómico son de `campus-writes` (fase 3). Lo que sí está aquí, y se
prueba:

- **no se aprueba a ciegas**: sin resumen y sin parámetros no hay aprobación posible (rechazar sí
  se puede siempre);
- **una aprobación, una escritura**: la petición se consume al decidirla; la segunda vez no existe;
- **caduca**: pasada su hora no se aprueba aunque siga en pantalla, y el silencio es un no;
- **nada de secretos**: un par cuyo nombre suena a credencial se muestra redactado.

Lo que se envía por defecto es `SoloLectura`: no hay peticiones y cualquier decisión se rechaza, así
que **con el binario de hoy es imposible provocar una escritura**. La demostración (`--modo
fixtures`) enseña el diálogo con una petición inventada y lo dice en la propia ventana.

## 5. Teclado, foco y accesibilidad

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
- **La ventana ya se empaqueta, pero no se ha abierto desde el paquete.** Viaja en el artefacto
  nativo con su instalador y su verificación sin pantalla, y no hay firma ni notarización. El
  producto Python sigue distribuyendo la ventana de Qt (#40).

## 6. Convenciones por plataforma: lo que se sigue y lo que no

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

## 7. Contrato con las otras líneas del piloto

La ventana consume **dos costuras estrechas** y no toca nada más. Ninguna de las dos existe todavía
en las ramas hermanas; esto es lo que tienen que cumplir.

### 7.1 Con `rust/local-auth`: el motor, por líneas JSON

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

### 7.2 Con `rust/safe-writes`: la petición de aprobación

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

## 8. Delta en los ficheros compartidos (para el integrador)

Esta línea **solo** añade, no reescribe. Lo que toca de lo compartido, para que el integrador lo
sepa antes de fusionar:

| Fichero | Cambio |
| --- | --- |
| `rust/Cargo.toml` | dos miembros nuevos (`crates/campus-ui-state`, `crates/campus-ui-desktop`) y una dependencia de workspace: `eframe = "=0.38.1"` con `glow` y `accesskit`, sin `wgpu` |
| `rust/Cargo.lock` | entradas nuevas de `eframe`/`egui`/`winit`/`accesskit` y sus dependencias transitivas |
| `rust/docs/CRATE-BOUNDARIES.md` | dos filas nuevas y el sentido de dependencia de la ventana |
| `rust/docs/SECURITY.md` | la fila «no hay toolkit gráfico en el árbol» deja de ser cierta y se sustituye por lo que sí se garantiza |
| `rust/docs/MIGRATION-PRIORITIES.md` | una nota en la fase 5: la decisión de toolkit ya está tomada y medida |
| `.github/workflows/rust.yml` | un trabajo `interfaz` que ejecuta las pruebas de la ventana y `--resumen` en los tres sistemas |

Lo que **no** se toca: `crates/campus-core`, `campus-auth`, `campus-protocol`, `campus-ui` ni
`campus-cli`; ni el paquete Python; ni `rust/parity-harness/`; ni `main`.

`cargo tree` sigue sin `reqwest`, `hyper`, `openssl`, `native-tls` ni `rustls`: la ventana no tiene
cliente HTTP ni lo tendrá. Lo que sí entra con `eframe` es `winit`, `glow`/`glutin` y `accesskit`,
que es exactamente el precio de tener ventana.

## 9. Capturas

Generadas desde la ventana real, con datos inventados, por
`cargo test -p campus-ui-desktop --features capturas --test capturas` (necesita GPU; no corre en
CI a propósito):

| Estado | Claro | Oscuro | Alto contraste |
| --- | --- | --- | --- |
| sin conexión | [`desconectado_claro.png`](../crates/campus-ui-desktop/tests/snapshots/desconectado_claro.png) | [`desconectado_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/desconectado_oscuro.png) | — |
| conectando | [`conectando_claro.png`](../crates/campus-ui-desktop/tests/snapshots/conectando_claro.png) | — | — |
| conectado | — | [`conectado_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/conectado_oscuro.png) | — |
| caducado con correo roto | [`caducado_correo_roto_claro.png`](../crates/campus-ui-desktop/tests/snapshots/caducado_correo_roto_claro.png) | — | — |
| sin navegador | — | — | [`sin_navegador_alto_contraste.png`](../crates/campus-ui-desktop/tests/snapshots/sin_navegador_alto_contraste.png) |
| aprobación de una escritura | [`aprobacion_claro.png`](../crates/campus-ui-desktop/tests/snapshots/aprobacion_claro.png) | [`aprobacion_oscuro.png`](../crates/campus-ui-desktop/tests/snapshots/aprobacion_oscuro.png) | — |

## 10. Lo que falta para que esto sustituya a la ventana de Qt

1. **Un lector de pantalla real** en los tres sistemas, y una revisión con alguien que use uno.
2. **La implementación de `Escrituras`** desde `campus-writes`, con su modelo de confirmación
   probado; hoy es un diálogo sin nada detrás.
3. **El motor de `local-auth`** de verdad, hablando el contrato de §7.1: hoy el único motor que hay
   es el sintético.
4. **Ver la ventana en Windows y Linux**, y con Wayland.
5. **Firma y notarización**, que siguen sin existir; el empaquetado ya está en
   [`DISTRIBUTION.md`](DISTRIBUTION.md).
6. **Abrirla desde el artefacto en una máquina que no sea esta**, y decidir si sustituye a la de Qt
   en el producto. En memoria no se gana frente a Qt; se gana en arranque, tamaño, accesibilidad
   medible y no arrastrar Python.
