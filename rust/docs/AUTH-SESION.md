# Sesión y credenciales: el llavero nativo, el acceso oficial y lo que sigue bloqueado

Este documento pertenece al **módulo de autenticación de sesión y almacenamiento seguro** de
`campus-auth`, rama `rust/auth-completion`. Lo que **no** es suyo: el transporte HTTP del Campus
(rama `rust/academic-http`, #47), el modelo de confirmación de escrituras (fase 3), el proveedor de
correo (#52) y la ventana que pinta el estado (#51, cuyo lado Rust es `campus-motor`).

La frontera se sostiene sola en el código de biblioteca: no hay `reqwest`, ni `tokio`, ni `rmcp`, ni
ninguna crate de red, y `grep -rn 'std::net' crates/campus-auth/src/` no devuelve nada. Habla con la
sesión, con el disco y con cuatro costuras inyectadas: [`Llavero`], [`FlujoOficial`] —con sus tres
piezas [`AbrirOficial`], [`RecogerSesion`] y [`ValidarSesion`]—, [`Espera`] y [`Reloj`].

Matiz que conviene decir entero, porque «sin red» a secas ya no es exacto: dos ficheros de prueba
(`tests/idp_sintetico.rs` y `tests/soporte_idp/mod.rs`) abren un socket en `127.0.0.1:0` y hablan
HTTP/1.1 a mano por `std::net`. Es un «Moodle» de juguete en bucle local, sin TLS, sin nombre de
host y sin salir del equipo. La biblioteca no abre sockets; las pruebas, sí, uno de loopback.

## De dónde viene cada cosa

| Oráculo (Python) | Rust | Estado |
| --- | --- | --- |
| `credentials.py` (#34) | `almacen` | portado: dos almacenes, marcas de tiempo, migración, `where` |
| `credentials.py` (#40: estricto + cerrojo) | `almacen` (`Politica::SoloLlavero`) | portado, y ahora es la política **de serie** |
| llavero del sistema (Keychain, Credential Manager, Secret Service) | `llavero` | **portado** sobre `keyring =3.6.3`. `LlaveroBloqueado` sigue existiendo, pero como doble de prueba: ya no es lo que usa el almacén |
| permisos del sistema de archivos | `permisos` | nuevo: `0600`/`0700` en Unix y cierre de herencia con `icacls` en Windows |
| `filelock.py` (#40) | `cerrojo` | portado |
| `session_state.py` (#34) | `generacion` | portado |
| `session_auth.py` (almacenar, olvidar, revocar, `sesskey`) | `sesion` | portado en todo lo que no es HTTP |
| `session_auth.py` (validar contra Moodle) | — | **fuera**: es HTTP y es del transporte |
| `auth_flow.py` (ventana oficial, perfil aislado) | `flujo` | costura completa; el proveedor real sigue bloqueado |
| `auth_flow.py` (exportador de Safari, `safari_*`) | — | **fuera a propósito**: no se lee el navegador de nadie, ni con opt-in |
| `session_auth.py` (`sesskey` para el AJAX de Moodle) | `sesion::CLAVE_SESKEY` + `fuente` | portado: entrada propia en el mismo almacén |
| `onboarding/engine.py` + `presenter.py` (#40) | `contrato` | campos reutilizados, no reinventados |
| pantallas de `onboarding` (#51) | `motor` | documento `state` para la ventana nativa |

## El llavero del sistema, de verdad

Hasta la fase anterior este crate decía que el llavero estaba bloqueado a propósito y que
hablarlo exigía `unsafe` propio o una dependencia nueva. Ya no: el adaptador existe y el motivo por
el que no existía está resuelto.

`campus-auth` depende de `keyring = "=3.6.3"` (MIT OR Apache-2.0), declarada en
`rust/Cargo.toml` con `default-features = false` y cuatro features:

| Feature | Por qué está |
| --- | --- |
| `apple-native` | Keychain en macOS. Sin ella, `keyring` resuelve `default` a `mock` y no se guarda nada |
| `windows-native` | Administrador de credenciales en Windows, por el mismo motivo |
| `linux-native-sync-persistent` | el llavero de Linux con respaldo de Secret Service. Trae `linux-keyutils` y `dbus-secret-service`, y es lo único que persiste entre reinicios: `linux-native` a secas es el llavero del núcleo, que se pierde al apagar |
| `crypto-rust` | el cifrado del camino de Linux en Rust. La alternativa, `crypto-openssl`, mete OpenSSL en el árbol |

La caída al almacén de mentira se puede leer en el código de `keyring` 3.6.3, no solo suponer: su
`src/lib.rs` resuelve `pub use mock as default` en las ramas `cfg(all(target_os = "macos",
not(feature = "apple-native")))` y `cfg(all(target_os = "windows", not(feature =
"windows-native")))`, y otro tanto en Linux cuando no hay ni `linux-native` ni `sync-secret-service`.

Dos precisiones que conviene no dar por sabidas:

- **`default-features = false` no quita nada en esta versión.** `keyring` 3.6.3 no declara ninguna
  feature `default`, así que la opción es inerte aquí; lo que decide el árbol son las cuatro features
  nombradas. Se deja puesta porque es correcta y porque protege si una versión futura declara una.
- **En Linux el módulo que `keyring` selecciona es `keyutils_persistent`**, no `secret_service`: la
  feature pide el combo persistente y esa es la rama que gana en su `src/lib.rs`. Ese módulo escribe
  **dos** entradas por credencial, una en keyutils (la caché que ven los procesos sin escritorio) y
  otra en Secret Service (la que sobrevive al reinicio). El nombre que se le enseña a la persona es
  el de la mitad que persiste, «Secret Service / KWallet (Linux)», que es lo que devuelve
  `Backend::de_sistema()`.

Que no entre OpenSSL se puede comprobar en el `Cargo.lock` de esta rama: no hay ninguna entrada
`openssl`, `openssl-sys`, `rustls`, `native-tls` ni `schannel`.

Lo que cada sistema arrastra, leído del `Cargo.lock` de esta rama:

| Sistema | Crate que entra | Versión en el lock | Qué es |
| --- | --- | --- | --- |
| macOS | `security-framework` | `2.11.1` | la API del Keychain |
| Windows | `windows-sys` | `0.52.0` | la API del Administrador de credenciales |
| Linux | `dbus-secret-service` | `4.2.1` | cliente del Secret Service por D-Bus |
| Linux | `linux-keyutils` | `0.2.6` | el llavero del núcleo, que aquí hace de caché de la entrada persistente |

`dbus-secret-service` enlaza `libdbus-1` por FFI y lo resuelve con `pkg-config` en tiempo de
compilación, así que **todos** los trabajos de CI que compilan el workspace en Linux —`quality` e
`interfaz` en `rust.yml`, `paquete` y los destinos Linux de `rust-dist.yml`, y `auditoria` en
`rust-audit.yml`— instalan `libdbus-1-dev` y `pkg-config` antes de compilar. No es infraestructura
del piloto: es la biblioteca de desarrollo del sistema con la que el llavero de Linux enlaza, y su
equivalente ya está en macOS y Windows, donde no hay nada que instalar.

Y hay que decirlo entero, porque es una consecuencia de distribución y no un detalle: `libdbus-sys`
enlaza **dinámicamente** (solo el feature `vendored`, que no se activa, compilaría la biblioteca
dentro del binario). Así que el binario de Linux depende de `libdbus-1.so.3` también en tiempo de
ejecución. En un escritorio de Linux está siempre —es la biblioteca de D-Bus del sistema— y en una
máquina mínima puede no estar, y entonces el binario no arranca en vez de fallar solo el llavero. Las
tres salidas, para que la decisión no se tome por accidente: dejar el enlace dinámico y documentarlo
(lo que hay), activar `vendored` y pagar el tamaño de compilar libdbus dentro, o bajar a
`linux-native` a secas y perder la persistencia entre reinicios. Elegir es de quien empaquete
(#61/#65), no de este crate.

### Cuántas dependencias son, sin que se lea de dos maneras

Hay dos formas de contar y conviene decir cuál se usa en cada sitio:

- **Doce entradas en `[workspace.dependencies]`** de `rust/Cargo.toml`: `serde_json`, `thiserror`,
  `rust_decimal`, `unicode-normalization`, `caseless`, `tokio`, `sha2`, `getrandom`, `rmcp`,
  `reqwest`, `eframe` y `keyring`.
- **Trece dependencias directas externas distintas** contando todos los crates: las doce de arriba más
  `egui_kittest`, que va con versión explícita en `campus-ui-desktop` porque es opcional (solo para
  generar capturas). Es la cuenta que usan este documento, `SECURITY.md` y `README.md`.
- **El número por declaración** lo cuenta la CI sobre `cargo metadata`, y aquí no se copia: cambia
  cada vez que un crate añade una dependencia compartida.

`keyring` es la única nueva de esta fase, y `Cargo.lock` pasa de **509 a 560 entradas**: los diez
paquetes del workspace y el resto externos, entre ellos la cadena del llavero. OpenSSL no entra.

### Lo que sale del llavero, y lo que no

`LlaveroSistema` implementa el [`Llavero`] de siempre, así que la costura no cambió: se sigue
pasando un `Arc<dyn Llavero>` a `Almacen::con_llavero`. De aquí solo salen las dos variantes de
`LlaveroError`:

- `NoDisponible { plataforma, motivo }` — el llavero existe y no deja entrar (un GNOME Keyring
  bloqueado, una sesión sin escritorio). Se traduce de `keyring::Error::NoStorageAccess`.
- `Fallo` — está y contestó mal. Todo lo demás se cuenta así, sin el error original: el `Display` de
  `keyring` es suyo, puede llevar rutas del sistema y no se puede prometer estable entre versiones.

El valor de la credencial no aparece en ningún mensaje ni en ningún `Debug`, porque nunca se
formatea. `LlaveroSistema` no guarda el valor de nada: cada operación abre su propia entrada.

### El almacén de mentira de `keyring`, y cómo se detecta

`keyring` cae en silencio en un almacén de mentira (`keyring::mock`) cuando para la plataforma no
se compiló ningún backend nativo. Las entradas funcionarían sin guardar nada en ningún sitio, y con
la política estricta la sesión se daría por guardada. Por eso existe
`LlaveroSistema::backend_compilado()`: construye una entrada de sonda con un servicio y un nombre
inventados y mira **de qué tipo** es su credencial. No llama a `get`, `set` ni `delete`, así que no
toca el almacén de nadie.

Cuando lo que hay es ese almacén de mentira, el mensaje no nombra un llavero del sistema que no
existe, porque mandaría a la persona a desbloquear algo que no está:

> el binario se compiló sin backend de llavero y keyring usa su almacén de mentira: no se guarda
> nada en ningún sitio

Los backends que se nombran, con su clave estable (la que va al contrato JSON) y su nombre legible:
`keychain` / «Keychain (macOS)», `credential_manager` / «Administrador de credenciales (Windows)»,
`secret_service` / «Secret Service / KWallet (Linux)», `keyutils` / «keyutils (Linux)», `mock` /
«almacén de mentira», `unknown` / «llavero del sistema».

Lo que la sonda dice y lo que no: distingue **mentira de no mentira**. El nombre concreto que sale en
`--doctor` es el que le toca a la plataforma según `Backend::de_sistema()`, es decir, el esperado por
`cfg!`, no el observado. Por eso la sonda no puede contradecir a `de_sistema()`: solo puede avisar de
que no hay ningún backend nativo. Es lo que hace falta —detectar la compilación sin llavero— y no es
una auditoría de qué módulo de `keyring` se enlazó.

`campus-motor --doctor` imprime el backend compilado sin abrir el llavero:

```
campus-motor: llavero=<clave> backend=<nombre> politica=<keyring_only|consistent> protocolo=1 flujo=<motivo>
```

Probado en [`tests/almacen.rs`](../crates/campus-auth/tests/almacen.rs): la prueba
`el_llavero_compilado_no_es_el_almacen_de_mentira` comprueba que el binario no acabó en el almacén de
mentira. Lo que esa prueba **no** dice, y conviene no leer de más: la comparación por sistema es
contra lo que `de_sistema()` espera, así que confirma «no es `mock`», no «se enlazó este módulo
concreto». Vive en ese fichero y no en `tests/llavero.rs` a propósito: allí lo primero que se hace es
instalar un constructor de mentira, y entonces la sonda vería el de la prueba en vez del compilado.

Para el resto —traducción de errores, sonda, política y permisos— las pruebas están en
[`tests/llavero.rs`](../crates/campus-auth/tests/llavero.rs), que instala un backend de `keyring` de
mentira y comprueba que no se toca el del sistema.

**No probado**: ningún llavero real. En este equipo (macOS) no se ha abierto el Keychain para leer
ni escribir una credencial, y las pruebas de Windows y Linux no se ejecutan aquí. La prueba
`el_llavero_compilado_no_es_el_almacen_de_mentira` sí corre en macOS y está en verde en el informe de
validación, y la matriz de CI la ejecutará en los tres sistemas; pero comprobar que el backend está
compilado no es comprobar que guarde, y esta fase no ha visto correr la CI.

## La política, entera

`Politica::SoloLlavero` es la política **de serie**: el llavero del sistema o nada. Es una
divergencia deliberada con el oráculo #40, que caía al archivo privado `0600`, y va dicha entera
porque cambia lo que le pasa a una persona que no tiene llavero.

El motivo es la distribución de escritorio: una credencial de sesión en un archivo en claro, aunque
sea `0600` dentro de una carpeta `0700`, sobrevive a los respaldos, a un `rsync` a otra máquina y a
cualquier copia de la carpeta de configuración. El llavero la custodia el sistema operativo, con su
bloqueo y su cuenta. Esta distribución **no escribe credenciales en claro jamás**.

La única forma de volver al archivo privado es pedirlo por nombre, con `USC_CREDENTIALS_KEYRING`:

| Valor de `USC_CREDENTIALS_KEYRING` | Política resultante |
| --- | --- |
| `optional`, `opcional`, `file`, `archivo`, `false`, `0` | `Consistente`: se permite el archivo privado |
| `ninguno`, `none` | `Consistente` **y** el llavero del sistema se apaga: el archivo privado y nada más |
| `required`, `obligatorio` | `SoloLlavero` |
| ausente | `SoloLlavero` |
| cualquier otro valor, incluida una errata | `SoloLlavero` |

Sin distinguir mayúsculas ni espacios de alrededor. Un valor desconocido **falla cerrado**: una
errata no puede degradar la política en silencio. Lo hace `politica_desde(Option<&str>)`, que
recibe el valor ya leído para poder probarse sin tocar el entorno del proceso.

`ninguno` (`almacen::VALOR_SIN_LLAVERO`) existe por dos casos y por ninguno más. El primero es una
máquina que no tiene llavero: un servidor, una VM por SSH. El segundo son **las pruebas de este
repositorio**, y el motivo importa lo suficiente como para escribirlo: el llavero del sistema es uno
solo para todo el equipo, así que una prueba que lo usa no solo escribe en un almacén que no es
suyo —`campus-mcp-rs acceso` guardó una sesión sintética en el Keychain real durante la
consolidación, y el token de una prueba apareció en otra—, sino que deja de haber aislamiento entre
pruebas. Con `ninguno`, el almacén es un archivo `0600` dentro de una carpeta temporal que la prueba
se lleva por delante. El defecto del producto no cambia: sin variable, el llavero o nada.

### Qué pasa cuando no hay llavero

Con `SoloLlavero`, `leer` y `guardar` no tocan el archivo en claro: devuelven
`ErrorAlmacen::LlaveroNoDisponible`, cuyo código estable es **`keyring_unavailable`**. El texto que
ve la persona depende de dónde esté la única copia:

| `Detalle` | Cuándo | Texto |
| --- | --- | --- |
| `SinLlavero` | no hay nada guardado y el llavero no se puede usar | «Esta instalación guarda la sesión del Campus solo en el llavero del sistema y el llavero no se puede usar en este equipo: no se ha leído nada y no se ha guardado nada. Desbloquea el llavero del sistema (en Linux, entra en el escritorio con el llavero abierto) y vuelve a entrar con «campus entrar».» |
| `SoloEnArchivoPrivado` | hay una copia en el archivo privado y esta instalación no la lee | «La sesión del Campus está en el archivo privado de credenciales y esta instalación solo lee el llavero del sistema: no se ha usado esa copia y no se ha guardado nada. Bórrala con «campus salir» y vuelve a entrar con «campus entrar» y el llavero disponible.» |

La segunda se dice antes que la primera cuando las dos aplican: una credencial en texto plano que
esta instalación no usa es lo que hay que enseñar, no disimular.

`Almacen::donde(nombre)` **no lanza y no devuelve el valor**: contesta `keyring`, `private_file`,
`environment`, `request` o `none`, que es lo que la ventana necesita para decir qué borrará
`campus salir`. Con `SoloLlavero` sigue contestando `private_file` si la copia en claro existe, por
el mismo motivo: esconderla sería peor.

Probado en [`tests/llavero.rs`](../crates/campus-auth/tests/llavero.rs):
`por_defecto_la_politica_es_el_llavero_o_nada`, `un_valor_que_no_se_entiende_deja_la_politica_estricta`,
`solo_lo_que_lo_pide_explicitamente_cae_al_archivo`,
`con_la_politica_de_serie_se_guarda_en_el_llavero_y_no_en_el_archivo` y
`la_politica_del_entorno_lee_la_variable_y_delega`. En
[`tests/idp_sintetico.rs`](../crates/campus-auth/tests/idp_sintetico.rs), la prueba
`sin_llavero_se_falla_cerrado_y_no_queda_ningun_archivo_en_claro` recorre el camino completo y
comprueba que no queda ningún fichero con la credencial.

## Permisos: `0600`/`0700` y `icacls`

Los permisos de los dos ficheros del almacén viven en `permisos`, no en `archivo`. Lo que hace cada
sistema:

| Sistema | Carpeta | Archivo | Cómo |
| --- | --- | --- | --- |
| Unix | `0700` | `0600` | `std::fs::set_permissions` con el modo POSIX |
| Windows | cierra la herencia y concede control total a la cuenta actual | lo mismo | `icacls <ruta> /inheritance:r /grant:r <cuenta>:(OI)(CI)F` en carpetas y `<cuenta>:F` en archivos |
| Otro | — | — | solo comprueba que la ruta existe |

En Windows la cuenta actual sale de `USERNAME`; si falta o está vacío, es un `io::Error` con su
explicación, no un valor por defecto inventado. Todo va por `std::process::Command`, así que no hay
`unsafe` propio: el crate entero lleva `#![forbid(unsafe_code)]`.

### Lo que esto es y lo que no

`permisos::es_privado` en Windows **no es una auditoría de la ACL**. Ejecuta `icacls`, pasa la
salida a minúsculas y busca cuatro nombres de grupo amplio: `everyone`, `builtin\users`, `usuarios`
y `autenticado`. Una ACL rara que no nombre a ninguno de los cuatro pasaría la comprobación. Sirve
para detectar el caso normal —la herencia de `C:\Users\<persona>` abierta a `Users`—, no para
certificar una máquina. En Unix sí se leen los bits de permiso de verdad: `modo & 0o077 == 0`.

Ninguna de estas funciones crea nada: trabajan sobre rutas que ya existen y devuelven el error del
sistema de archivos tal cual.

Probado aquí: [`tests/llavero.rs`](../crates/campus-auth/tests/llavero.rs), prueba
`en_unix_la_carpeta_es_0700_y_el_archivo_0600`; y
[`tests/almacen.rs`](../crates/campus-auth/tests/almacen.rs), que lee los bits del archivo y de la
carpeta escritos por el almacén.

**No probado en este equipo**: las pruebas `#[cfg(windows)]` de `tests/llavero.rs` —
`en_windows_se_cierra_la_herencia_y_el_modo_no_existe`,
`si_la_ruta_no_esta_el_error_es_un_io_error_y_no_un_panico` y
`un_icacls_que_falla_es_un_io_error_y_no_un_panico`— no se compilan ni se ejecutan en macOS. El
informe de validación confirma que `cargo check --target x86_64-pc-windows-msvc -p campus-auth
--all-targets` sale con código 0, así que **tipan** para Windows; que `icacls` haga lo suyo en una
máquina Windows no lo prueba nadie aquí, y Linux no se ha compilado.

## El acceso oficial interactivo

`flujo` implementa [`FlujoOficial`] componiendo cuatro piezas inyectadas y un reloj:

| Pieza | Qué hace | Quién la escribe |
| --- | --- | --- |
| [`AbrirOficial`] | abre la web oficial en un navegador con un **perfil dedicado** de esta aplicación | quien sepa de navegadores y de ventanas; este crate no trae ninguno |
| [`RecogerSesion`] | mira si ya hay sesión en ese perfil; `Ok(None)` = la persona sigue entrando | idem |
| [`ValidarSesion`] | comprueba contra el sitio que la sesión vale y de quién es, **antes** de guardarla | opcional: hay despliegues sin una comprobación barata |
| [`Espera`] | la espera entre intentos (`EsperaReal` o `EsperaNula`) | este crate, ya escrito |
| [`Reloj`] | de dónde sale el `ahora` que recibe `RecogerSesion` | este crate, ya escrito |

El camino de la persona: entra en la web de la USC en su equipo, dentro del perfil dedicado de la
aplicación; escribe allí su usuario, su contraseña y el segundo factor que le pida la USC. Este
crate no ve nada de eso.

Ninguna de las tres piezas tiene implementación real en esta distribución: `grep -rn 'impl
AbrirOficial\|impl RecogerSesion\|impl ValidarSesion' crates/` solo devuelve las de los ficheros de
prueba. El binario compone `ProveedorBloqueado`, así que no abre nada. Escribirlas es el trabajo que
falta, y está repartido en dos caminos en la sección «Lo que sigue bloqueado».

### Límites por construcción, no por disciplina

Estos no son buenas intenciones: son formas de tipo.

- **No hay ningún parámetro de contraseña.** `Peticion` tiene dos campos —`cuenta_esperada` y
  `motivo`— y `Apertura` tiene cuatro —`intento`, `perfil`, `url`, `abierta_en`—. No existe un
  sitio donde poner una contraseña, un usuario ni un código de MFA.
- **`RecogerSesion` solo recibe la `Apertura`.** No recibe un nombre de navegador, ni una ruta de
  perfil por defecto, ni nada con lo que llegar al navegador personal. Si necesita algo más, no
  puede pedírselo a este flujo, porque el flujo no lo tiene.
- **No hay ninguna API que acepte una ruta de perfil personal ni un nombre de navegador.** No es
  que se valide y se rechace: no existe el parámetro.
- **No se leen cookies de ningún navegador.** `contrato` deja `safari_exporter` y `safari_allowed`
  en `false` siempre, también con opt-in.
- **No se automatiza el MFA.** No hay teclado simulado ni campo donde escribirlo.

### Tope, cancelación, cuenta y validación

- **Tope de espera**: 300 s por defecto (`LIMITE_POR_DEFECTO`), con paso de 0,25 s
  (`PASO_POR_DEFECTO`). Se cambian con `con_limite` y `con_espera`. Un límite que no sirve para
  acotar —negativo, cero, infinito o `NaN`— se guarda como `0.0`: el bucle da una oportunidad a
  `RecogerSesion` y termina. Un límite imposible no se convierte en un bucle sin fin.
- **Un solo tope no basta**: el bucle mira el reloj inyectado **y** el tiempo que él mismo dice
  haber esperado, así que con un reloj parado y una espera nula también termina.
- **Una apertura por intento**. Reintentar la ventana por detrás de la persona no es esperar, es
  otra cosa.
- **Cancelación**: si `RecogerSesion` devuelve `ErrorAcceso::Rechazado` (la persona canceló, la
  ventana se cerró), se propaga tal cual, con su motivo. No es un fallo del programa.
- **Separación de cuenta**: una renovación conoce la cuenta que espera. Si la sesión que aparece es
  de otra cuenta, se rechaza con `MOTIVO_CUENTA_DISTINTA` y no se guarda. Se rechaza en vez de
  reintentar, porque insistir con una sesión ajena es justo lo que no se hace.
- **Validación antes de guardar**: el validador, si lo hay, corre antes de entregar la sesión. La
  cookie solo se lee a través de `SesionObtenida::con_secreto`, un cierre que la recibe y no puede
  quedársela.
- **El flujo compone, no sustituye**: devuelve la sesión que `RecogerSesion` encontró, con la cuenta
  y el vencimiento que trajera. No hay ninguna rama que devuelva una sesión vacía ni que invente un
  `expira_en`.

Probado en [`tests/flujo.rs`](../crates/campus-auth/tests/flujo.rs) (23 pruebas con dobles: sin
navegador, sin red y sin llavero del sistema) y en
[`tests/idp_sintetico.rs`](../crates/campus-auth/tests/idp_sintetico.rs) (10 pruebas contra el
«Moodle» de juguete en loopback). En `flujo.rs`:
`la_sesion_que_aparece_al_tercer_intento_se_devuelve`,
`si_la_sesion_nunca_aparece_se_agota_el_tiempo_y_se_abre_una_sola_vez`,
`el_tiempo_agotado_no_depende_de_que_la_espera_mueva_el_reloj`,
`una_cancelacion_se_propaga_tal_cual`, `la_sesion_de_otra_cuenta_no_se_devuelve`,
`el_validador_que_rechaza_no_deja_sesion`, `el_validador_lee_la_cookie_por_el_cierre` y
`sin_ventana_no_se_abre_nada`.

## Lo que sigue bloqueado, y con qué motivo

Dos adaptadores contestan que no, y su respuesta se lee:

| Adaptador | Motivo | Texto |
| --- | --- | --- |
| `sesion::FlujoBloqueado` | `no_flow` | «el adaptador está bloqueado a propósito y no se ha abierto nada (ver rust/docs/AUTH-SESION.md)» |
| `flujo::ProveedorBloqueado` | `no_flow` | «ningún mecanismo legítimo está conectado en este binario (`ventana_oficial` existe hoy pero no se ha abierto nada; `servicio_de_fichas` no existe): el adaptador está bloqueado a propósito y no se ha abierto nada» |

Los dos contestan `no_flow`: `FlujoBloqueado` con el literal y `ProveedorBloqueado` con
`MOTIVO_SIN_MECANISMO`, que vale `"no_flow"`. **No hay ningún código `no_provider` en el código de
esta rama**; el «proveedor que no existe» se dice de otra forma:
`Mecanismo::ServicioDeFichas::disponible_hoy()` devuelve `false`, y `ProveedorBloqueado::detalle()` lo
escribe con esas palabras. Si el integrador esperaba un `no_provider`, no está en este árbol.

Por qué sigue bloqueado el acceso real, con los tres motivos separados:

1. **La USC no publica un cliente OAuth/OIDC ni un flujo de dispositivo que esta aplicación pueda
   usar.** Pedir uno con credenciales de la aplicación sería inventarse un cliente que la
   universidad no autorizó. Por eso `Mecanismo::ServicioDeFichas` existe en el enum y contesta que
   no.
2. **Leer el perfil dedicado exige un lector por sistema operativo que no se ha escrito.** Habría
   que sacar la cookie y el `sesskey` del perfil dedicado con Keychain/DPAPI/libsecret o con el
   almacén de cookies del navegador dedicado, según el sistema. Eso es código nativo por
   plataforma y no está.
3. **El acceso real no está autorizado por Pablo.** Mientras no lo esté, un adaptador bloqueado con
   un error explícito es mejor que uno que finge.

### Qué haría falta para desbloquearlo, en dos caminos separados

Ninguno de los dos se ha hecho. Van separados porque son decisiones distintas y no se sustituyen.

**Camino A — el mecanismo autorizado del proveedor.** Que la USC publique un servicio de fichas
(OAuth 2.0/OIDC o flujo de dispositivo) que esta aplicación pueda usar, y que autorice este cliente.
Entonces se escribe un `FlujoOficial` que hable con ese servicio y devuelva un `SesionObtenida`; ni
`Peticion` ni el resto del crate cambian. Hoy no existe.

**Camino B — el lector del perfil dedicado, con su auditoría.** Escribir, por sistema, el lector de
las credenciales del perfil dedicado (Keychain/DPAPI/libsecret, o el almacén de cookies del navegador
dedicado), y auditarlo antes de distribuirlo: es código que lee material de autenticación de un sitio
del disco. Hoy no está escrito.

Lo que **no** es un camino, y no hay ninguna costura para ello: leer cookies del navegador personal,
pedir la contraseña por stdin, automatizar el MFA, reusar el OAuth de otra aplicación o guardar la
sesión en una variable de entorno del modelo.

## El `sesskey`, junto a la cookie

Moodle firma las escrituras con un `sesskey` de la misma sesión, así que forma parte de ella. Se
guarda en su propia entrada del llavero, `moodle-sesskey` (`CLAVE_SESKEY`), al lado de
`moodle-session` (`CLAVE_SESION`), en el mismo servicio `mcp-usc` y en el mismo almacén:

| Entrada | Contenido | Quién la escribe |
| --- | --- | --- |
| `moodle-session` | la cookie de la sesión | `Gestor::abrir`, cuando el flujo entrega la sesión |
| `moodle-sesskey` | el `sesskey` de esa misma sesión | `Gestor::abrir`, si la sesión lo trajo |

Se lee con la cookie y se borra con ella: `olvidar` y `revocar` borran **las dos** entradas. Si una
sesión nueva no trae contexto, no se guarda un `sesskey` vacío: se borra el que hubiera, para que no
sobreviva media autenticación de una sesión anterior. Es lo que #47 necesita para el modo AJAX, y es
la razón de que exista.

Probado en [`tests/flujo.rs`](../crates/campus-auth/tests/flujo.rs):
`el_consentimiento_del_campus_guarda_la_sesion_y_su_sesskey`,
`una_sesion_sin_contexto_borra_el_sesskey_que_hubiera`, `olvidar_borra_las_dos_claves`,
`revocar_borra_las_dos_claves` y `el_debug_no_imprime_ni_la_cookie_ni_el_sesskey`; y en
[`tests/idp_sintetico.rs`](../crates/campus-auth/tests/idp_sintetico.rs),
`revocar_borra_las_dos_claves_y_la_respuesta_capturada_se_descarta`.

## Lo cerrado no revive, y desde esta fase hay un cerrojo que lo sostiene

La invariante es vieja —una sesión cerrada no vuelve— pero hasta esta fase descansaba solo en la
comprobación de generación, y la comprobación y la escritura no estaban protegidas: un inicio de
sesión lento podía comprobar la generación, quedarse esperando, y escribir después de que otro
proceso cerrara.

Ahora `Gestor::abrir` y `Gestor::cerrar` toman **el mismo cerrojo entre procesos**, sobre
`<config>/sesion.json.lock` —el fichero de metadatos de la sesión con la extensión `.lock`—, y la
comprobación de generación va **dentro**. El orden es lo que hace verdadera la invariante: primero el
cerrojo, después la comprobación, después las escrituras. Quien llega tarde ve la generación cambiada
y no escribe nada.

Y cuando el cerrojo no se consigue en `cerrojo::ESPERA` (5 s), las dos operaciones **fallan cerrado**:
`ErrorSesion::AccesoFallido` con el detalle de `sesion::MOTIVO_ESTADO_OCUPADO` («no se pudo reservar
el estado de la sesión porque otro proceso la está cambiando; vuelve a intentarlo»), sin escribir
nada. Aquí **no** se aplica la decisión de #40 de «si el cerrojo no se consigue en cinco segundos, se
escribe igual»: allí lo que se perdía era una actualización, y aquí lo que se resucita es una sesión
que alguien acaba de cerrar.

Hay tres cerrojos en juego y el orden importa:

| Cerrojo | Fichero | Quién lo toma |
| --- | --- | --- |
| estado de la sesión | `<config>/sesion.json.lock` | `Gestor::abrir` y `Gestor::cerrar` |
| almacén | `credenciales.json.lock` | `Almacen`, para sus dos ficheros |
| generación | `session-state.lock` | `Generaciones`, al subir el contador |

`abrir` y `cerrar` toman el primero y, ya dentro, los otros dos; ningún camino toma el del almacén o
el de la generación antes que el del estado, así que el orden es siempre el mismo y no hay abrazo
mortal. Lo que sí hay es una espera acotada: el cerrojo del estado se retiene mientras se piden los
otros, de modo que un cierre concurrente puede esperar y rendirse con el motivo de arriba.

Probado en [`tests/flujo.rs`](../crates/campus-auth/tests/flujo.rs): la prueba
`con_el_estado_reservado_no_se_entra_ni_se_cierra` toma **ese** cerrojo a mano
(`ruta_cerrojo(&escenario.metadatos())`) y consigue que `abrir` y `cerrar` fallen las dos; es la
prueba del cerrojo, y tarda lo que tarda porque espera los dos plazos de verdad. Las pruebas de
resurrección usan una segunda instancia real de `Gestor` sobre los mismos ficheros.

**Lo que esto no prueba**: la exclusión mutua entre procesos no se ejerce con dos procesos. Todo
ocurre en uno, con dos instancias de `Gestor` y un cerrojo tomado a mano; que `O_EXCL` separe dos
procesos de verdad es una propiedad del sistema de archivos que aquí no se comprueba. Y la ventana
concreta entre la comprobación y la escritura no tiene prueba directa: la cierra la exclusión mutua,
no una prueba que interrumpa ahí, porque no hay punto donde inyectar.

## La fuente de credencial que pide #47

`fuente` contesta lo que el transporte HTTP pregunta en cada petición. La rama `rust/academic-http`
define su propia costura en `campus-auth::credencial`; ese crate no está en este árbol y no se
importa —traería `reqwest`—, así que aquí se declara **la misma forma** con los nombres de esta
rama. La correspondencia, campo por campo, para que el integrador no improvise:

| #47 (`credencial.rs`) | Aquí (`fuente.rs`) |
| --- | --- |
| `Credencial::TokenRest(Secreto)` | `CredencialDeSesion::Token(Secreto)` |
| `Credencial::Sesion { cookie, contexto }` | `CredencialDeSesion::Sesion { cookie, sesskey, user_id }` |
| `ContextoSesion::sesskey()` (privado) | campo `sesskey` de `CredencialDeSesion::Sesion` |
| `ContextoSesion::user_id()` | campo `user_id` de `CredencialDeSesion::Sesion` |
| `ContextoSesion::nombre_de_la_cuenta()` / `nombre_del_sitio()` | no se replica: los nombres visibles ya viven en `Cuenta::etiqueta` |
| `modo()` (`Rest` / `Sesion`) | la variante: `Token` / `Sesion` |
| `trait FuenteDeCredencial::credencial` | [`FuenteDeCredencialDeSesion::credencial`] |
| `TransporteError::SinSesion` | `ErrorCredencial::SinSesion` |
| `TransporteError::CredencialRechazada` | `ErrorCredencial::Caducada`, `::Revocada` y `::GeneracionCambiada` |
| `CredencialFija` / `SinCredencial` | `FuenteFija` |

Dos diferencias que no son un olvido: #47 tiene **un solo** error de rechazo y aquí se separan tres,
porque esta rama distingue «venció» de «se revocó en este equipo» y de «cambió mientras la leías», y
una interfaz que las confunde dice tres cosas distintas con la misma frase; y el contexto aquí no
lleva nombres de cuenta ni de sitio.

Los códigos son estables y no llevan el valor de nada: `no_session`, `session_expired`,
`session_revoked`, `generation_changed`, con `{code, message, action}` como forma.

Las reglas que sostiene:

- **Se pregunta cada vez.** No hay caché de la credencial: cada llamada lee el almacén y comprueba
  la generación, así que una sesión cerrada en otro proceso deja de contestarse sin reiniciar nada.
- **La generación manda.** La sesión se captura y se comprueba con `sigue_vigente` antes de
  contestar: si alguien cerró o renovó la sesión mientras se leía, la respuesta es de una sesión que
  ya no existe y se descarta. Ese es el hueco donde una cookie rotada podría revivir lo cerrado.
- **Un `sesskey` vacío no es un secreto.** Si la sesión guardada no trajo contexto, el campo va
  vacío y significa «esta sesión solo sirve para leer». El transporte tiene que mirarlo antes de
  firmar una escritura.
- **La rotación se avisa, no se escribe.** Cuando la cookie guardada cambia entre dos llamadas, la
  fuente llama a `AvisoDeRotacion::rotada` con el valor nuevo; quien escribe es el `Gestor`.

`FuenteFija` es el doble: no lee ningún almacén, así que una prueba de transporte no necesita
llavero, ni sesión, ni Campus.

Probado en [`tests/fuente.rs`](../crates/campus-auth/tests/fuente.rs): las diez pruebas del fichero,
entre ellas `la_sesion_del_gestor_lleva_cookie_sesskey_y_cuenta`,
`una_sesion_caducada_no_se_entrega`, `si_la_sesion_cambia_a_mitad_de_la_lectura_no_se_entrega`,
`la_rotacion_se_avisa_y_la_fuente_no_escribe_nada` y `el_debug_no_imprime_el_valor_de_nada`.

## El motor y `campus-motor`

`motor` es el motor por líneas JSON que conduce la ventana nativa (#51), y `campus-motor` es el
binario que lo arranca. Es un filtro: una orden por línea por la entrada, una respuesta por línea
por la salida, y termina cuando la entrada se cierra. Ni daemon, ni hilo de fondo, ni temporizador:
la ventana lanza un proceso por orden y lo cierra al leer la respuesta.

Entra un objeto por línea, `{"command": "…"}`. Las órdenes son cinco y no hay más:

| Orden | Qué hace |
| --- | --- |
| `state` | devuelve el documento, sin abrir nada ni pedir nada |
| `log_in` | `Gestor::autorizar`: el camino oficial, con consentimiento local |
| `reconnect` | `Gestor::renovar`: la cuenta recordada |
| `log_out` | `Gestor::olvidar`: borra la copia local |
| `install_browser` | no: esta distribución no descarga navegadores |

Sale una línea por orden, siempre JSON compacto y siempre válido:

```json
{"type":"state","protocol":1,"state":{…}}
{"type":"error","code":"…","message":"…","action":"…"}
```

Una línea que no es JSON o un JSON sin `command` se contestan con `orden_invalida`; una orden que no
es de las cinco, con `orden_desconocida`. En los dos casos el bucle sigue con la línea siguiente: una
línea mala no tumba al motor. Una línea en blanco también se contesta, para que quien escribe sepa
que aquello no era una orden. Si la entrada se cierra a media línea, lo que llegó se atiende igual.

### El documento de estado, clave por clave

Esto es lo que `state` devuelve dentro de `state`, y es lo que pinta la ventana:

| Clave | Valor |
| --- | --- |
| `title` | `"Entrar en el Campus"`, siempre |
| `state` | la pantalla: `ready`, `busy`, `no_browser` o `no_screen` |
| `explanation` | frase compuesta con el `detail` de la fila del Campus y una o dos frases fijas según el estado |
| `primary` | `{"action","text"}` o `null`. `log_in` / «Entrar en el Campus», `reconnect` / «Reconectar con la cuenta recordada», `log_out` / «Cerrar la sesión de este equipo», o `install_browser` en la pantalla `no_browser` |
| `secondary` | lista de `{"action","text"}`, vacía salvo en `expired`, donde ofrece `log_in` y `log_out` |
| `notices` | lista de frases: el aviso de intento en marcha y, si el flujo no está disponible, su motivo |
| `methods` | `["browser_window"]` si el flujo está disponible, más `"silent_renewal"` si hay sesión guardada. Con el flujo bloqueado de hoy, la lista puede venir vacía |
| `session` | `{"present", "credential", "generation"}`, tal cual el contrato de #40; `credential` es una ubicación, nunca el valor |
| `writes` | `{"enabled": false}`, siempre: las escrituras son de #46 |
| `campus_state` | `disconnected`, `connecting`, `connected`, `expired` o `error` |
| `connections` | dos filas, `campus` y `email`, con `state`, `value`, `detail` y `external` (y `provider` en la del correo) |

`writes.enabled` va siempre en `false` porque las escrituras no son de esta fase. No es un
interruptor pendiente de encender: es que este crate no las tiene.

Un motivo que #51 no tiene como pantalla propia (`no_flow`, que es el de hoy) deja la pantalla en
`ready` y la razón en `notices`: hay pantalla, y lo que falta se dice al intentarlo.

### Las dos órdenes que no hacen lo que parecen

- **`log_out` es local.** Este crate no tiene cliente HTTP: cerrar sesión borra la copia de este
  equipo —cookie y `sesskey`— y **no** se envía nada al Campus. La frase que lo dice está en la
  `explanation`: «Cerrar la sesión de este equipo solo borra la copia local: no se envía nada al
  Campus.»
- **`install_browser` contesta `no_browser` a propósito.** Esta distribución no descarga
  navegadores: la ventana se abre en el que ya haya (Chrome, Edge o Brave), y el texto lo explica
  sin ambigüedad: «No se ha descargado nada.»

### `--pruebas`

Existe para que las pruebas y la integración continua no lean el llavero de nadie: cambia el
llavero del sistema por `LlaveroMemoria` y el estado por un directorio temporal
(`campus-motor-pruebas-<pid>`), así que dos ejecuciones a la vez no se pisan. Es la única forma de
usar este binario sin tocar lo que hay en el equipo de una persona, y cada proceso empieza sin
sesión.

Las otras opciones son `--por NOMBRE` (quién consiente en este equipo; vacío no es un error de
construcción: es un motor que contesta `needs_person` a `log_in` y `reconnect`), `--doctor` y
`--help`. Un argumento que no se conoce sale con código 2 y una frase que remite a `--help`.

Probado en [`tests/motor.rs`](../crates/campus-auth/tests/motor.rs) (18 pruebas):
`una_respuesta_por_orden_y_ni_una_mas`, `una_linea_que_no_es_json_se_contesta_y_el_bucle_sigue`,
`el_fin_de_la_entrada_termina_el_bucle_sin_una_respuesta_de_mas`,
`una_linea_sin_salto_final_se_atiende_igual`,
`el_documento_desconectado_lleva_las_dos_filas_y_ninguna_credencial`,
`state_envuelve_el_documento_con_el_protocolo`,
`salir_desconecta_sin_mandar_nada_a_ninguna_parte`,
`instalar_el_navegador_dice_que_esta_distribucion_no_descarga_nada`,
`el_documento_no_lleva_ni_cookie_ni_sesskey_ni_token_ni_contrasena` y
`conectar_el_campus_no_cambia_la_fila_del_correo`. La CI ejecuta además el binario real con
`--pruebas` y comprueba que la respuesta declara `"protocol":1` y `"type":"state"`.

## Contrato con el transporte HTTP

El transporte no decide si hay sesión: la pide. Hay dos formas de pedirla, y las dos están.

Con el gestor, cuando el transporte ya es de este árbol:

```rust
let respuesta = gestor.con_sesion(|sesion| {
    let cuenta = sesion.cuenta().map(|cuenta| cuenta.user_id);
    sesion.con_secreto(|secreto| pedir_al_campus(secreto.exponer(), cuenta))
})?;   // ErrorSesion::GeneracionCambiada => la respuesta es de una sesión cerrada: se tira
```

Con la fuente, cuando el transporte solo quiere la credencial de cada petición: se implementa
[`FuenteDeCredencialDeSesion`] y se llama `credencial()`.

- El valor solo sale dentro de un cierre: no hay `Clone` en `SesionObtenida`, ni `Debug` con valor,
  ni `Display`, ni serialización.
- `ErrorSesion::codigo()` y `accion()` son estables y sin secretos; `como_json()` da
  `{code, message, action}`.
- Ni un `println!`, ni un `log`, ni una traza con cabeceras en todo el crate: no hay ninguna llamada
  de escritura a stdout/stderr en el código de biblioteca.

## Contrato con la interfaz

`contrato` reutiliza los nombres de #40, campo por campo:

- `capacidades(gestor, flujo, intento)`: `window`, `system_browser`, `bundled_browser`, `screen`,
  `headless`, `safari_exporter`, `safari_allowed`, `profile_remembers`, `silent_retry_pending`,
  `window_unavailable`, `methods`, `state`, `session`.
- `session`: `{present, credential, generation:{epoch, local}}`.
- `conexiones(gestor, EstadoCorreo)` y `conexiones_con(gestor, EstadoCorreo, ProveedorCorreo)`: dos
  filas, `campus` y `email`. La del correo añade `provider`.
- `error_json(&ErrorSesion)`: `{code, message, action}`.

Diferencias con #40, dichas enteras porque son política: `safari_exporter` y `safari_allowed` van
siempre en `false` (este módulo no lee cookies del navegador de nadie, ni con opt-in), y
`profile_remembers` / `silent_retry_pending` van en `false` porque el perfil aislado y su marca de
reintento son del flujo de acceso.

### Quién conduce la ventana

La ventana nativa (`campus-usc-ui`) no habla con este crate: le pide órdenes por líneas JSON a
`campus-motor` y pinta el documento que le contesta. **Ese es el defecto**: sin `--motor`, el
programa es `campus-motor`, al lado del binario de la ventana, y si no está, la ventana no se abre
(sale con código 1 y dice qué falta). No hay ninguna caída al Campus inventado: los datos de mentira
se piden con `--demostracion` y la ventana lo anuncia. La costura se prueba de punta a punta en
[`crates/campus-cli/tests/contrato_motor.rs`](../crates/campus-cli/tests/contrato_motor.rs), con el
`Proceso` de la interfaz hablando con el binario compilado y `--pruebas` para no tocar ningún
llavero. El único camino que no existe es el que sería más cómodo: que la ventana entre en el Campus
por su cuenta.

### El correo son siempre dos filas

`connections` devuelve **siempre dos** filas, y la del correo nunca se deriva de la del Campus ni al
revés:

| Fila | `state` | `provider` |
| --- | --- | --- |
| `campus` | `disconnected`, `connecting`, `connected`, `expired` o `error` | no lleva |
| `email` | `unavailable`, `connected`, `expired` o `error` | `none`, `imap` o `graph` |

`ProveedorCorreo` es de #52 y lo elige su asistente, no esta ventana: aquí solo se dice cuál es, para
que la fila del correo no mienta con un «no configurado» genérico cuando lo que hay es IMAP o Graph.
Conectar el Campus no cambia la fila del correo, y un correo roto no cambia el estado del Campus.
Este crate no guarda ninguna credencial de correo y no pide ninguna contraseña de correo.

Probado en [`tests/motor.rs`](../crates/campus-auth/tests/motor.rs):
`conectar_el_campus_no_cambia_la_fila_del_correo`, `el_estado_del_correo_se_cambia_sin_tocar_el_del_campus`
y `sin_proveedor_la_fila_del_correo_lo_dice`.

## Qué está probado, y qué no

Hay dos recuentos y conviene no confundirlos: el **estático** (cuántos atributos `#[test]` hay en el
árbol, que se cuenta con `grep`) y el **ejecutado** (cuántas pruebas corren de verdad en macOS). El
segundo es menor porque tres pruebas son de Windows y aquí no se compilan.

Recuento estático, desde `rust/`:

```bash
grep -c '#\[test\]' crates/campus-auth/tests/*.rs                     # 127 en campus-auth
grep -rho '#\[test\]\|#\[tokio::test\]' crates/ | wc -l              # 147 en el workspace
```

Recuento ejecutado: `cargo test --workspace --locked` termina con código **0**, con **144 pruebas
ejecutadas y 144 en verde, 0 en rojo**. Las cifras de ejecución y su reparto por binario salen del
informe de validación, [`AUDIT-AUTH.md`](AUDIT-AUTH.md), que es el único documento de esta fase con
salida real de comandos.

| Fichero | `#[test]` | Ejecutadas (macOS) | Qué cubre |
| --- | --- | --- | --- |
| [`tests/almacen.rs`](../crates/campus-auth/tests/almacen.rs) | 25 | 25 | dos almacenes, marcas de tiempo, migración, cerrojo y apartado, política del entorno, permisos Unix, backend compilado |
| [`tests/sesion.rs`](../crates/campus-auth/tests/sesion.rs) | 18 | 18 | consentimiento, generación, caducidad, revocación, olvido, identidad |
| [`tests/llavero.rs`](../crates/campus-auth/tests/llavero.rs) | 19 | 16 | traducción de errores de `keyring`, sonda, política, permisos Unix y Windows |
| [`tests/flujo.rs`](../crates/campus-auth/tests/flujo.rs) | 27 | 27 | el flujo con dobles: tope, cancelación, cuenta, validador, `sesskey`, estado reservado |
| [`tests/idp_sintetico.rs`](../crates/campus-auth/tests/idp_sintetico.rs) | 10 | 10 | el camino completo contra un «Moodle» de juguete en loopback |
| [`tests/motor.rs`](../crates/campus-auth/tests/motor.rs) | 18 | 18 | el protocolo de líneas, el documento de estado y las dos filas |
| [`tests/fuente.rs`](../crates/campus-auth/tests/fuente.rs) | 10 | 10 | la fuente de credencial de #47 |

En `campus-auth` son **127 estáticas y 124 ejecutadas**. En todo el workspace, **147 estáticas y 144
ejecutadas**: `campus-auth` 124, `campus-cli` 9 (7 de `tests/stdio.rs` y 2 unitarias del binario
`campus-motor`), `campus-core` 6, `campus-protocol` 5 y `campus-ui` 0. La diferencia de tres son las
pruebas `#[cfg(windows)]` de `tests/llavero.rs` (líneas 477, 511 y 537), que en macOS no se compilan.

Sobre la estabilidad, que también es del informe: la suite se ejecutó **trece veces** (tres pasadas
completas y los ficheros tocados por separado, cinco veces cada uno) sin una sola intermitencia.
`tests/flujo.rs` tarda unos 10 s **por diseño**: una sola prueba espera de verdad los dos `ESPERA` de
5 s del cerrojo —5 al entrar y 5 al cerrar—, y las otras 26 suman 0,25 s, así que no dependen de una
carrera sino de un plazo.

El resto de comprobaciones del informe también salió con código 0: `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo build --release --locked`,
`cargo doc --workspace --no-deps` (con **un** aviso preexistente, el de `campus-core/src/html.rs`),
el paso del árbol de dependencias, `python3 tools/licencias.py` (212 paquetes externos),
`cargo check --target x86_64-pc-windows-msvc -p campus-auth --all-targets` y los dos binarios.

Tampoco se puede afirmar por estas pruebas:

- **ningún llavero real**: en este equipo no se ha leído ni escrito una credencial en el Keychain.
  Las pruebas instalan un backend de `keyring` de mentira o usan `LlaveroMemoria`. Que el backend
  esté compilado se comprueba; que guarde, no;
- **nada del Campus real**: ni una petición, ni una credencial, ni una cookie de nadie. El sitio de
  `tests/soporte_idp/` es un servidor de juguete en `127.0.0.1`, sin TLS ni `HttpOnly` ni `SameSite`,
  y un `200` suyo no dice una palabra de lo que contestaría la USC;
- **ningún navegador de verdad ni ningún perfil de una persona**: el «navegador» de las pruebas
  escribe un fichero en una carpeta temporal;
- **nada del correo**: `EstadoCorreo` y `ProveedorCorreo` se prueban como valores, no contra un
  servidor IMAP ni contra Graph;
- **Windows y Linux no se han ejecutado a mano**: aquí solo hay macOS. La matriz de CI los ejecuta
  con `cargo test --workspace`; esta fase no la ha visto correr.

Dos hallazgos de la auditoría siguen **abiertos**, los dos de severidad baja, y se dicen como tales:

- **H-6, un aviso de `rustdoc`** en `campus-core/src/html.rs`, preexistente y ajeno a este módulo.
  `cargo doc --workspace --no-deps` sale con código 0 y ese único aviso.
- **R-1, una lectura que puede adoptar una copia en claro fuera del cerrojo del estado.** Con la
  política `optional`, `Almacen::adoptar` escribe la cookie en el llavero desde el camino de lectura
  (`almacen.rs:522`, `:537` y `:772`), y esa escritura no está bajo el cerrojo `sesion.json.lock`. Se
  solapa con un cierre: un lector que ya tiene el valor en memoria puede devolverlo al llavero
  después de que otro proceso haya cerrado. **Con la política de serie es inalcanzable**, porque
  `leer_con_peticion` corta antes (`almacen.rs:511`) y nunca llama a `adoptar`; hace falta
  `USC_CREDENTIALS_KEYRING=optional`, una copia en claro con marca más nueva que el llavero y una
  lectura que se solape con el cierre. Ninguna prueba lo ejercita. Sin arreglar.

Que esto pase no significa que la herramienta sea compatible con la USC. Significa que el estado de
la sesión, su almacenamiento, su revocación y su fuente se comportan como dicen los invariantes en
lo que se ha probado.

## Pendientes y bloqueos

1. **El proveedor oficial real**: bloqueado por los tres motivos de arriba. Mientras no exista,
   `ProveedorBloqueado` da `no_flow` y `campus-motor` no abre nada.
2. **El lector del perfil dedicado por sistema operativo**: no escrito, y es el camino B. Es código
   nativo por plataforma y exige su auditoría.
3. **La autorización de Pablo para el acceso real**: no concedida.
4. **La validación del `sesskey` y de la identidad** al importar una sesión: en el oráculo vive en
   `session_auth.import_session_cookie`, que es HTTP y scraping; aquí no se ha portado. Si el
   transporte quiere ofrecer «pegar una sesión», tiene que validarla él y entregar un
   `SesionObtenida` ya validada.
5. **Las escrituras** (`writes.enabled`) no existen: son de #46, y hasta que estén `false` es la
   verdad, no un valor provisional.
6. **R-1, de severidad baja y sin arreglar**: con `USC_CREDENTIALS_KEYRING=optional`, una lectura
   puede adoptar una copia en claro fuera del cerrojo del estado (R-1 en
   [`AUDIT-AUTH.md`](AUDIT-AUTH.md) §5). Inalcanzable con la política de serie. Es de
   `almacen.rs`, no de este documento.
7. **H-6, de severidad baja y sin arreglar**: el aviso de `rustdoc` de `campus-core/src/html.rs`,
   preexistente y de otro crate. No impide compilar ni documentar.

## Delta de integración, ya consolidado

Base: `integration/rust-base` @ `876c615` (#54). Lo que entra: esta línea (#64, `3268591`) y el acceso
local (#58, `ea4f350`), que es la otra mitad del mismo eslabón. Todo lo que sigue está medido contra
esa base, no contra la rama de la que salió cada pieza.

### Qué cambia en ficheros compartidos

| Fichero | Qué cambia |
| --- | --- |
| `rust/Cargo.toml` | una dependencia nueva en `[workspace.dependencies]`: `keyring = "=3.6.3"`, con un backend por plataforma y `crypto-rust` |
| `rust/Cargo.lock` | **de 509 a 560 entradas**: el llavero y su cadena. OpenSSL no entra |
| `rust/crates/campus-auth/Cargo.toml` | `keyring.workspace = true` |
| `rust/crates/campus-auth/src/almacen.rs` | `Politica::SoloLlavero` de serie, `LlaveroSistema`, `VALOR_SIN_LLAVERO`, `pide_sin_llavero` |
| `rust/crates/campus-auth/src/sesion.rs` | `CLAVE_SESKEY`, `contexto` en `SesionObtenida`, `con_contexto`, `cuenta()` devuelve `Option<&Cuenta>`, `MOTIVO_ESTADO_OCUPADO` y el cerrojo del estado compartido por `abrir` y `cerrar` |
| `rust/crates/campus-auth/src/cerrojo.rs` | `confirmar_apartado`: un cerrojo abandonado se aparta y **se confirma**, y si el `rename` se llevó uno ajeno y vivo se devuelve sin borrarlo |
| `rust/crates/campus-auth/src/contrato.rs` | `ProveedorCorreo`, `conexiones_con` |
| `rust/crates/campus-auth/src/lib.rs` | módulos `acceso`, `flujo`, `fuente`, `llavero`, `motor`, `permisos` y la cabecera |
| `rust/crates/campus-ui-desktop/src/main.rs` | el motor de verdad es el defecto; `--demostracion` hay que pedirlo y el motor que falta es un fallo cerrado |
| `.github/workflows/rust.yml` | `libdbus-1-dev` + `pkg-config`, llavero y su backend en el árbol, política TLS del sistema, trabajo del motor, licencias, dos binarios por artefacto, ventana contra el motor y ventana sin motor |
| `rust/tools/licencias.py` | **nuevo**: lista blanca de licencias de todo el grafo |
| `rust/crates/campus-cli/src/bin/campus-motor.rs` | **nuevo**: el binario que habla el protocolo |
| `rust/crates/campus-cli/tests/contrato_motor.rs` | **nuevo**: la ventana y el motor, probados juntos |

Altas: 18 ficheros. Modificados: 26. Borrados: ninguno.

### Las tres decisiones que la consolidación tuvo que tomar

1. **La pila TLS.** La base prohíbe en CI `reqwest`, `hyper`, `rustls` y `schannel`; #47 los mete a
   propósito. El paso queda en dos mitades explícitas: se prohíbe la pila **del sistema**
   (`openssl`, `openssl-sys`, `native-tls`, `hyper-tls`, `schannel` y `security-framework` fuera de
   macOS) y se exige `reqwest` con `rustls` y las raíces dentro del binario; además se exige que
   `keyring` y su backend de cada sistema estén en el árbol, porque sin ellos la política estricta se
   quedaría sin llavero y nadie se enteraría.
2. **Los dos `Secreto`.** Se quedan los dos, y no por indecisión: `secreto::Secreto` guarda el valor
   de una credencial (sin `Display`, sin serialización, con `exponer` público), y
   `redaccion::Secreto` es el del transporte HTTP, con `huella()` y `exponer` reservado al crate.
   Están en capas distintas y ninguno imprime el valor. Unificarlos exigiría decidir qué API pierde
   cada capa; mientras tanto, el invariante que importa —nada de secretos en un log, en un error o
   en un `Debug`— se cumple en los dos y está probado en los dos.
3. **La cuenta de una sesión pegada.** `SesionObtenida::cuenta` devuelve `Option<&Cuenta>`, porque un
   token REST no lleva la cuenta dentro. `flujo` compara contra `Some(esperada)` en la renovación; sin
   ese `Some`, la comprobación de cuenta no compilaba. La sesión del acceso local se guarda con
   `account: null` en vez de inventarse una cuenta.

### Y un defecto que salió al juntarlas

Con la política de serie y el backend de macOS disponible, las pruebas del binario escribían en el
**llavero real** de la máquina: `campus-mcp-rs acceso` guardó una sesión sintética en el Keychain del
usuario, y el token de una prueba apareció en otra porque el llavero es uno solo para todo el equipo.
Se arregla con `USC_CREDENTIALS_KEYRING=ninguno`, que apaga el llavero del sistema y deja el archivo
privado `0600` en la carpeta temporal de la prueba. El defecto del producto sigue siendo el llavero o
nada, y eso lo comprueba `por_defecto_la_politica_es_el_llavero_o_nada`.

### API pública nueva en `campus-auth`

Lo que un integrador puede llamar y antes no existía o no hacía esto:

| Elemento | Módulo | Qué aporta |
| --- | --- | --- |
| [`LlaveroSistema`](../crates/campus-auth/src/llavero.rs) | `llavero` | el llavero del sistema por `keyring`, con `backend_compilado()` |
| `VALOR_SIN_LLAVERO` / `pide_sin_llavero` | `almacen` | el opt-in que apaga el llavero del sistema, sin cambiar el defecto |
| [`confirmar_apartado`](../crates/campus-auth/src/cerrojo.rs) | `cerrojo` | cierra el apartado de un cerrojo abandonado sin borrar el de un tercero |
| `MOTIVO_ESTADO_OCUPADO` | `sesion` | el detalle del fallo cerrado cuando el estado está reservado |
| `SesionObtenida::con_contexto` / `contexto` / `con_contexto_secreto` | `sesion` | el `sesskey` de la sesión, dentro de un cierre y nunca impreso |
| `ProveedorCorreo` / `conexiones_con` | `contrato` | la fila del correo con su proveedor, sin derivarla del Campus |
| [`AccesoInteractivo`](../crates/campus-auth/src/flujo.rs) y sus cuatro costuras | `flujo` | abrir, recoger, validar y esperar, todo inyectado |
| `ProveedorBloqueado` | `flujo` | el «no» con inventario de mecanismos, para quien compone el binario |
| `CredencialDeSesion` / `FuenteDeCredencialDeSesion` / `FuenteFija` | `fuente` | la credencial que pide el transporte HTTP |
| `FlujoTokenPegado` / `FuenteDeSesion` | `acceso` | el token REST pegado como vía explícita, y la fuente que consulta el almacén en cada petición |
| `MotorDeSesion` / `atender_lineas` / `PROTOCOLO` | `motor` | el protocolo de líneas JSON de #51 |

[`Llavero`]: ../crates/campus-auth/src/almacen.rs
[`FlujoOficial`]: ../crates/campus-auth/src/sesion.rs
[`AbrirOficial`]: ../crates/campus-auth/src/flujo.rs
[`RecogerSesion`]: ../crates/campus-auth/src/flujo.rs
[`ValidarSesion`]: ../crates/campus-auth/src/flujo.rs
[`Espera`]: ../crates/campus-auth/src/flujo.rs
[`Reloj`]: ../crates/campus-auth/src/reloj.rs
[`FuenteDeCredencialDeSesion::credencial`]: ../crates/campus-auth/src/fuente.rs
[`Secreto`]: ../crates/campus-auth/src/secreto.rs
