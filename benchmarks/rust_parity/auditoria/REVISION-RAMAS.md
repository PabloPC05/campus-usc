# Revisión estática de #43 y #45–#52

Lo que hay aquí es **lectura de código**, no ejecución: no se ha corrido la suite de ninguna de
estas ramas, ni se han reproducido sus números. Todo lo que se afirma sale de leer el árbol de
cada rama (`git show <rama>:<ruta>`), y lo que no se pudo comprobar se marca **NO VERIFICADO** en
vez de darse por bueno. Base común de las siete ramas de PR: `4a1d2cd` (`rust/consolidation`).

Esta revisión no cambia ninguna rama ajena: describe lo que hay para que la integración se decida
con datos.

## 1. Inventario

| rama | qué añade | dependencias | `unsafe` | red | pruebas (contadas, no ejecutadas) |
| --- | --- | --- | --- | --- | --- |
| #45 `rust/local-auth` | 9 módulos en `campus-auth` (almacén, archivo, cerrojo, sesión) | ninguna nueva | `forbid`, ninguno | no | 36 `#[test]`, 3 ficheros |
| #46 `rust/safe-writes` | crate nuevo `campus-writes` | `sha2 =0.11.3`, `getrandom =0.3.4` | `forbid`, ninguno | no | 55 `#[test]` |
| #47 `rust/academic-http` | transporte HTTP + 17 lecturas P1 | **`reqwest =0.12.28`** (rustls) | `forbid` en 3 crates | **sí** | 65 `#[test]` |
| #48 `rust/native-distribution` | `rust/empaquetado` (workspace propio, `exclude` del piloto) | `serde_json =1.0.157` | `forbid`, ninguno | no | 58 `#[test]` |
| #49 `rust/independent-audit` | **nada de Rust**: arnés, auditoría y workflows | n/a | n/a | no | 4 ficheros pytest |
| #50 `rust/cli-public` | crate nuevo `campus-public` (`campus-fuentes`) | ninguna nueva | `forbid`, ninguno | socket local con guardián `127.0.0.1`, sin TLS | 135 `#[test]` |
| #51 `rust/native-ui` | `campus-ui-state`, `campus-ui-desktop` + 4 sondeos | `eframe =0.38.1`, `egui_kittest =0.38.1`, `iced =0.14.0`, `slint =1.19.1` (GPL-3.0), `tauri =2.13.1` | `forbid` en los dos crates; los sondeos **fuera** de la puerta | no | 77 `#[test]` + 8 PNG |
| #52 `rust/university-mail` | crate nuevo `campus-mail` + protocolo + cli | ninguna nueva | `forbid` en 2 crates | no (loopback escrito a mano) | 102 `#[test]` |
| #43 `rust/consolidation` | el piloto completo (5 crates) | todas fijadas (`=1.0.157`, `=2.0.21`, `=1.43.0`, `=0.1.26`, `=0.2.2`, `=1.54.2`, `=3.14.0`) | `forbid` en los 5 | no | 18 `#[test]` |

## 2. Lo que hay que decidir antes de mezclar

Por orden de gravedad, no de esfuerzo:

1. **La puerta de red de `rust.yml`.** En `4a1d2cd` el workflow aborta si aparece
   `reqwest|hyper|openssl|native-tls|rustls`: es el invariante «el piloto no tiene red», y es lo
   que esta auditoría comprobó leyendo el código. **#47 invierte esa comprobación**: la renombra
   («no lleva la pila TLS del sistema») y **exige** que `reqwest`, `rustls` y `webpki-roots`
   estén presentes. Es un cambio de invariante, no un ajuste de lint, y tiene que ser una
   decisión explícita, no un efecto colateral de fusionar. Mientras no se decida, la frase «sin
   red» de `AUDITORIA.md` vale para `4a1d2cd` y para nada más.
2. **`campus-protocol/src/{despacho,herramientas,lib}.rs`.** #47 y #52 refactorizan el mismo
   punto en direcciones distintas (patrón `Registro` frente a `herramientas_por_entorno`). Son
   incompatibles entre sí, y #52 hace que **qué herramientas publica el servidor dependa de una
   variable de entorno** (`CAMPUS_USC_RS_CORREO`), lo que rompe la lectura estática de
   `tools/list` en la que se apoyan la auditoría y los `--resumen` de #51.
3. **`Cargo.toml` y `Cargo.lock`.** Seis ramas los tocan. #48 los evita con `exclude`, lo que a
   su vez deja su crate **fuera de `cargo test --workspace`**: su única cobertura es su propio
   workflow.
4. **Documentos compartidos** (`rust/README.md`, `CRATE-BOUNDARIES.md`, `SECURITY.md`,
   `PARITY-CONTRACT.md`, `PILOT.md`): #46 es la rama que más colisiones de texto acumula.
5. **El proceso hijo de #51 sin plazo.** `motor.rs` lee la salida del motor con
   `.lines().map_while(Result::ok)` y en el fichero no aparecen `Duration`, `Instant` ni
   `timeout`: si el motor no cierra stdout, la ventana se queda esperando. Es un defecto de la
   ventana, no de la auditoría, pero se cruza con el arranque que sí se mide aquí.
6. **La precedencia del entorno en #45.** El orden es *petición → entorno → llavero → archivo*,
   así que una `USC_MOODLE_SESSION` puesta en el proceso gana a la credencial del llavero, y el
   propio crate documenta que el secreto no va en el entorno. No es una fuga; es una superficie
   de secuestro por entorno que hay que decidir antes de que la sesión real exista.

## 3. Lo que esta revisión no puede afirmar

- Que las pruebas de esas ramas pasen: **no se han ejecutado** (la única que ejecuta pruebas
  reales es esta, y solo contra el Campus sintético).
- Los números de `DISTRIBUTION.md` (bytes y sha256 por destino), `mediciones.json` de #51 y los
  «124 pruebas» de #52: **NO VERIFICADO**, no hay red ni ejecución en esta revisión.
- La comprobación de licencia de #52 se apoya en llamadas a `gh api` contra un repositorio
  privado: **NO VERIFICADO** aquí.
- Que los fixtures no contengan un nombre propio real: se buscaron los marcadores evidentes
  (`@usc.es`, tokens, `MoodleSession`, DNI) y no aparecen, pero un nombre suelto no se detecta
  con `grep`. Todos los fixtures revisados se declaran sintéticos en su propio texto.

## 4. `integration/rust-base`: dos arreglos en paralelo que no dicen lo mismo

Mientras se escribía esta rama apareció `origin/integration/rust-base` (integración de #48, #49 y
#45, con la producción cerrada por defecto). Toca los mismos dos huecos que esta auditoría, y en
dos puntos **no coincide**, así que hay que elegir uno de los dos caminos antes de fusionar:

| Tema | Esta rama (`rust/validation-audit`) | `integration/rust-base` | Qué hay que decidir |
| --- | --- | --- | --- |
| Empaquetado de `content` | **un bloque por elemento**, medido contra `FastMCP.call_tool`; dorados regenerados con `bloques` y `estructurado` | `ffb0c0e` conserva `texto` en un solo bloque con el array («sigue siendo el valor sin envolver, que es lo que guardan los dorados») | el oráculo manda un bloque por elemento (medido, §4bis de `AUDITORIA.md`): los dorados de #43 eran el defecto, no la referencia. Si se queda el bloque único, la diferencia sigue y quien lea `content[0].text` obtiene un array donde el oráculo da el primer curso |
| Estado de sesión | `Credencial::{Valida,Ausente,Rechazada}` en el transporte, leída de `USC_MOODLE_TOKEN`; distingue «no hay sesión» de «la credencial no vale» | `9fe3850` pone el modo cerrado por defecto con `CAMPUS_USC_RS_FIXTURES` como opt-in y un `SinCredencial` que contesta `SinSesion` | los dos fallan cerrados por defecto (bien), pero con **dos variables distintas** y con estados distintos. El arnés de esta auditoría da al piloto el mismo estado que al oráculo con `USC_MOODLE_TOKEN`; contra el binario de la integración, los casos con token válido fallarían cerrados y el caso `token-invalido` no tendría equivalente. Hay que mapear una variable a la otra (o unificar) antes de volver a medir |
| Texto de error de credencial | `TransporteError::CredencialInvalida` con el texto del oráculo | no existe: solo `SinSesion` | sin ese estado, la fase 2 no puede distinguir «caducó» de «vacío», que es justo el hueco que la primera pasada marcó como grave |

Los números de esta rama son contra el piloto de #43 (`4a1d2cd`). Contra la integración **no se
ha medido nada**: la rama se estaba escribiendo durante esta revisión y medir un blanco móvil no
es un dato. Cuando el integrador decida los tres puntos de la tabla, la prueba diferencial se
vuelve a correr contra el binario integrado, y entonces sí se podrá hablar de equivalencia.

## 5. Lo que cambia en esta auditoría a partir de esto

Dos frases de `AUDITORIA.md` están ancladas a `4a1d2cd` y esta revisión lo confirma con nombres y
ficheros: «sin red» y «la única lectura de entorno es `CAMPUS_USC_RS_AHORA`». Con #45, #47 o #52
dentro del piloto dejan de ser ciertas **sin que ninguna prueba de esta rama falle**. Por eso el
§7 de `AUDITORIA.md` ya nombra las dos variables que existen hoy, y el §9 dice que la medición es
contra #43 y no contra la integración. No se declara equivalencia con una integración que todavía
no existe.
