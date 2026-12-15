# Entrar en el Campus: qué hace la aplicación, qué haces tú y qué no hace nadie

Este documento está escrito para que lo lea Pablo como auditor, no como manual de uso. Describe el
acceso oficial interactivo tal y como está implementado hoy en `rust/crates/campus-auth/src/flujo.rs`
y en el binario `campus-motor`, reparte las responsabilidades entre tres sujetos —la aplicación, tú y
nadie— y dice sin rodeos en qué punto está: **el proveedor oficial está bloqueado, así que los pasos
de la sección «Los pasos que darías tú» no se pueden ejecutar todavía.** El estado técnico completo
está en [`AUTH-SESION.md`](AUTH-SESION.md); el resto del modelo de seguridad, en
[`SECURITY.md`](SECURITY.md).

## Qué hace la aplicación

Lo que el código hace, y nada más:

1. **Comprueba si este equipo puede abrir el acceso oficial**, sin abrir nada y sin pedir nada. Si no
   puede, lo dice con un motivo (`no_browser`, `no_screen`, `no_flow`) y no sigue.
2. **Abre la web de la USC una sola vez**, en un navegador que ya esté instalado y con un perfil
   dedicado a esta aplicación. Una apertura por intento: no reintenta la ventana por detrás de ti.
3. **Espera a que termines**, mirando cada 0,25 s si ya hay sesión en ese perfil, hasta un tope de
   300 s. Mientras espera no escribe nada, no teclea nada y no lee nada fuera de ese perfil.
4. **Comprueba que la sesión que aparece es de la cuenta que toca.** Si es de otra cuenta, la rechaza
   y no la guarda.
5. **Valida la sesión contra el sitio antes de guardarla**, si hay un validador conectado. Una sesión
   que el sitio no acepta no se guarda.
6. **Guarda la cookie y el `sesskey` en el llavero del sistema**, en dos entradas del servicio
   `mcp-usc`: `moodle-session` y `moodle-sesskey`. En ningún otro sitio.
7. **Si algo falla, falla cerrado**: no guarda nada y el estado sigue en «sin conexión».

La aplicación no pide nada por teclado. No hay ningún campo, en ninguna parte del código, donde
entrar un usuario, una contraseña o un código de MFA: la estructura que describe la petición tiene
dos campos —la cuenta que se espera y el motivo— y la que describe la apertura tiene cuatro —el
identificador del intento, el perfil dedicado, la URL oficial y cuándo se abrió—.

Y una precisión que este documento debe a quien lo lea como auditor: **la composición existe, pero
las piezas que tocan el navegador y el perfil no están escritas.** Las tres costuras
(`AbrirOficial`, `RecogerSesion`, `ValidarSesion`) no tienen implementación real en esta
distribución: solo las tienen los ficheros de prueba. Por eso la lista de arriba es lo que el código
haría si esas piezas existieran, y por eso el binario de hoy contesta `no_flow`.

## Qué haces tú

Tu trabajo es el que no se puede delegar: identificarte ante la USC. Lo haces en la web de la
universidad, en tu equipo, con tus credenciales, igual que si entraras al Campus a mano.

### Los pasos que darías tú, cuando el proveedor esté habilitado

> **Aviso, y va primero: hoy no se puede ejecutar.** El proveedor oficial no está implementado y no
> está autorizado. El binario de esta distribución usa `ProveedorBloqueado`, que contesta `no_flow`
> y no abre nada. Lo que sigue es la secuencia que corresponde al flujo que ya existe en el código,
> para que sepas qué se te pediría y qué no. Hasta que el proveedor no esté habilitado, intentarlo
> no abre ninguna ventana: devuelve un error que lo explica.

1. **Abres la URL oficial.** La abre la aplicación por ti, cuando le pides entrar, en el perfil
   dedicado de esta aplicación. La URL es la web de la USC, sin parámetros de credencial.
2. **Escribes tu usuario y tu contraseña** en la página de la USC. Los escribes tú, ahí. La
   aplicación no los recibe, no los ve y no los guarda.
3. **Completas el MFA que te pida la USC.** El aviso al móvil, el código, lo que sea. Lo completas
   tú. La aplicación no lo automatiza ni lo rellena.
4. **Cierras la ventana** cuando ya estás dentro y dices a la aplicación que continúe. Es entonces
   cuando recoge la sesión de ese perfil, comprueba de quién es y la valida contra el sitio.
5. **Si la sesión que aparece no es de tu cuenta**, la aplicación la rechaza y no la guarda. No
   insiste con ella.
6. **Si tardas más de 300 s**, se agota el tiempo y no se guarda nada. Vuelves a empezar cuando
   quieras; no queda a medias nada guardado.

Ninguno de esos pasos requiere que le des una contraseña a la aplicación, ni que le dejes leer tu
navegador de siempre, ni que instales nada. Si no tienes ningún navegador —Chrome, Edge o Brave—, la
aplicación te lo dice con `no_browser` y no descarga ninguno: eso es deliberado y el texto lo
explica.

## Qué no hace nadie

Esta sección es la que hay que leer si la pregunta es «¿qué puede salir mal aquí?». Ninguna de estas
cosas está implementada, y no es que estén desaconsejadas: no hay código que las haga.

| Lo que no ocurre | Por qué no puede ocurrir |
| --- | --- |
| **Ningún agente inicia sesión por ti.** | El agente no tiene credenciales tuyas ni forma de pedirlas, y el flujo no tiene ningún parámetro donde recibirlas |
| **Ningún agente lee tu navegador.** | No hay lector de perfiles ni de almacenes de cookies. `RecogerSesion` solo recibe la apertura de su propio intento: el perfil dedicado y la URL |
| **Ningún agente lee tu perfil personal.** | No hay ninguna API que acepte una ruta de perfil personal ni un nombre de navegador. No es que se valide y se rechace: el parámetro no existe |
| **Nadie captura tu contraseña.** | No hay campo, ni teclado simulado, ni lectura de portapapeles, ni captura de pantalla. `Peticion` y `Apertura` no tienen dónde ponerla |
| **Nadie automatiza el MFA.** | No hay ningún camino en el código que produzca un código de segundo factor. Lo escribes tú en la web de la USC |
| **Nadie reusa el OAuth de otra aplicación.** | El mecanismo de servicio de fichas declara que no existe hoy, y pedir uno con credenciales de la aplicación sería inventarse un cliente que la USC no autorizó |
| **Nadie inspecciona tu cuenta para «comprobar» que funciona.** | No hay ninguna llamada al Campus. La biblioteca no tiene cliente HTTP y `grep -rn 'std::net' crates/campus-auth/src/` no devuelve nada. La validación de la sesión, cuando la haya, la hace el validador inyectado, y lo único que recibe es la sesión |

A esto se añaden dos cosas que el código deja en `false` siempre, también con tu permiso:
`safari_exporter` y `safari_allowed`. No hay exportación de cookies de Safari ni opt-in que la active.

## Qué se guarda, dónde, y qué borra qué

| Qué | Dónde | Cuándo desaparece |
| --- | --- | --- |
| la cookie de la sesión | llavero del sistema, servicio `mcp-usc`, entrada `moodle-session` | al cerrar sesión (`log_out`) o revocar; las dos borran la entrada |
| el `sesskey` de esa sesión | el mismo llavero, entrada `moodle-sesskey` | con la cookie: `log_out` y revocar borran las dos |
| la cuenta y el vencimiento | un fichero de metadatos en la carpeta de configuración, sin secretos | al cerrar sesión: lo viejo no se hereda |
| la generación de la sesión | otro fichero, solo números, el `nonce` y el motivo | se sube en cada entrada, renovación, olvido y revocación |

Ninguna credencial se escribe en claro. La instalación normal, la de serie, no tiene política de
rescate: si el llavero no está, falla con `keyring_unavailable` y te dice qué hacer, en vez de
guardar la cookie en un archivo. La única forma de permitir el archivo privado `0600` es pedirlo por
nombre con `USC_CREDENTIALS_KEYRING=optional` (o `file`, `archivo`, `opcional`, `false`, `0`), y un
valor que no se reconozca **no** la activa: se falla cerrado.

**Cerrar sesión aquí no avisa al Campus.** `log_out` borra la copia de este equipo y no envía nada:
este crate no tiene cliente HTTP. Si quieres cerrar la sesión también del lado de la USC, eso es
otra cosa que esta aplicación no hace.

## Cómo lo compruebas tú, sin fiarte de este documento

Sin abrir nada y sin tocar el llavero:

```bash
cd rust && cargo build --release
./target/release/campus-motor --doctor
```

Esa línea dice qué backend de llavero se compiló, qué política pide el entorno y qué flujo hay. No
lee ninguna credencial: construye una entrada de sonda con un nombre inventado y mira de qué tipo es.

Y para ver el estado que pintaría la ventana, sin tocar tu llavero:

```bash
printf '%s\n' '{"command":"state"}' | ./target/release/campus-motor --pruebas
```

`--pruebas` cambia el llavero del sistema por uno en memoria y el estado por un directorio temporal.
Lo que verás es un documento JSON con `"writes":{"enabled":false}`, `session.credential` como
ubicación —nunca el valor— y dos filas en `connections`, la del Campus y la del correo.

## Dónde sigue todo esto

- Qué mecanismo de acceso existe de verdad, qué usa esta aplicación y qué falta para la primera
  lectura real: [`ACCESO-SOPORTADO.md`](ACCESO-SOPORTADO.md).
- Estado técnico, invariantes y qué está probado: [`AUTH-SESION.md`](AUTH-SESION.md).
- Lo que el piloto no toca y cómo se garantiza: [`SECURITY.md`](SECURITY.md).
- La ejecución real de la suite y los hallazgos de la auditoría, con su severidad y lo que no se pudo
  probar: [`AUDIT-AUTH.md`](AUDIT-AUTH.md).
- Por qué el acceso real sigue bloqueado y qué haría falta, en dos caminos separados: la sección «Lo
  que sigue bloqueado, y con qué motivo» de [`AUTH-SESION.md`](AUTH-SESION.md).
