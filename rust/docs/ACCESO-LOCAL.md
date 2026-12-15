# Acceso local: del token que se pega a la sesión que el transporte usa

Este documento pertenece al **eslabón entre `campus-auth` y el transporte HTTP** del piloto Rust:
el flujo que convierte una credencial legítima —un token REST de mínimo privilegio que una persona
pega en su terminal— en una sesión que el transporte consulta en cada petición. Dueño de lo demás:
el almacén y la sesión son de `rust/docs/AUTH-SESION.md`; el motor HTTP y su política de destinos,
de `rust/docs/HTTP-TRANSPORT.md`.

Ni una petición a la USC en este trabajo. Todo se prueba con dobles: un Moodle ficticio en
`127.0.0.1`, un llavero de memoria y una carpeta temporal. El token de las pruebas es inventado.

Una precisión que este documento debe, porque es fácil de leer al revés: **pegar un token no es la
vía principal de esta distribución**. La vía principal es el acceso oficial interactivo, que la
ventana nativa pide a `campus-motor` (`docs/LOGIN-OFICIAL.md`); esta es la alternativa explícita para
quien ya tiene un token REST de mínimo privilegio emitido a su nombre, y hay que pedirla con una
orden propia (`campus-mcp-rs acceso`). La credencial va al mismo almacén y con la misma política
estricta: el llavero del sistema o nada.

## 1. Los tres modos del binario

| `CAMPUS_USC_RS_FIXTURES` | credencial en el almacén | Modo | `server.source` | Qué contesta |
| --- | --- | --- | --- | --- |
| encendida | da igual | `Fixtures` | `synthetic` | el Campus sintético compilado dentro del binario, sin red |
| apagada o ausente | sí (llavero o archivo privado) | `Acceso` | `access` | el Campus de verdad, solo por `https://cv.usc.es` |
| apagada o ausente | no | `Cerrado` | `closed` | `SinSesion` en todas las llamadas, con el texto del oráculo |

Tres reglas, y cada una tiene su prueba `#[test]` contra el binario compilado:

1. **El defecto es cerrado y no hay caída a datos sintéticos.** Un cliente que se conecta a un
   binario sin la variable no recibe ni un curso inventado ni una respuesta vacía: recibe el mismo
   error que da el oráculo cuando no hay sesión. El modo cerrado es `SinCredencial`, que no tiene
   ninguna ruta al sintético.
2. **Fixtures manda sobre acceso.** Con la variable puesta **no se construye ni un cliente HTTP**:
   quien mide la paridad tiene que poder ejecutar sin que su propia credencial convierta la prueba
   en tráfico real. `doctor` dice en ese caso que la credencial del almacén no se usa.
3. **Una credencial del entorno no cuenta.** `USC_MOODLE_SESSION` la pone cualquiera, incluido quien
   controla al modelo. El modo se decide por lo que hay en el llavero o en el archivo privado; si la
   variable está puesta, `doctor` lo dice y **no** la usa, y la fuente de credencial del transporte
   se niega a mandarla (ver § 3).

`doctor` y `manifest` dicen el modo **que quedó puesto**, no el que se pidió: si el transporte de
acceso no se puede preparar, los dos dicen `closed` y `doctor` explica el fallo. `doctor` no
pregunta al Campus en ningún modo (sería una petición de red que nadie pidió a un diagnóstico): de
la sesión cuenta lo que ya está en este equipo —estado, dónde está la credencial, método y
generación— y nunca el valor.

Las herramientas no cambian con el modo: siguen siendo las cuatro del piloto, ni una más. En modo
acceso las cuatro leen del Campus por el motor REST; en los otros dos fallan cerradas o contestan
las fixtures. **No hay ninguna herramienta de escritura** y `campus-writes` sigue sin estar
conectado al servidor.

## 2. El contrato de la fuente de credencial

Lo que el transporte ya sabía usar (`FuenteDeCredencial`) ahora tiene una implementación real:

```rust
pub trait FuenteDeCredencial: Send + Sync {
    fn credencial(&self) -> Result<Credencial, TransporteError>;
}

pub enum Credencial {
    TokenRest(Secreto),                                   // el acceso local
    Sesion { cookie: Secreto, contexto: ContextoSesion }, // el camino de navegador
}
```

`campus_auth::acceso::FuenteDeSesion` la cumple y además recoge el aviso de rotación de cookie del
transporte (`AvisoDeRotacion`), en el mismo objeto a propósito: una sola fuente, un solo sitio donde
se decide si hay sesión.

- Se construye con `FuenteDeSesion::token(Arc<Gestor>)` (el modo acceso del binario) o con
  `FuenteDeSesion::sesion(Arc<Gestor>, ContextoSesion)` (el camino de navegador, cuando exista; el
  contexto no se guarda en disco porque `sesskey` es un secreto).
- **Se consulta en cada petición** y en cada reintento, porque es el transporte quien la llama.
  Consecuencia práctica: un `campus-mcp-rs salir` en otro proceso deja de viajar en la petición
  siguiente, sin reiniciar el servidor.
- El secreto **sale del almacén y de ningún otro sitio**: no hay caché del valor, no se copia a una
  estructura que viva más que la petición y no se devuelve nunca a un cliente (ver § 4).
- Los fallos del gestor se traducen sin inventar familia:

| del gestor | al transporte | Qué lee la persona |
| --- | --- | --- |
| `SinSesion`, `Revocada` | `SinSesion` | «No hay una sesión del Campus Virtual…» |
| `Caducada` | `SesionCaducada` | «La sesión del Campus Virtual ha caducado…» |
| `GeneracionCambiada` (o cambio detectado al leer) | `CredencialRechazada` | «La credencial… no es válida o ha caducado…» |
| almacén roto, ámbito ajeno, contexto ausente | `Configuracion(texto fijo)` | el texto del almacén o del adaptador, sin el valor |

- Después de leer el secreto se **vuelve a comprobar la generación**
  (`SesionAutorizada::sigue_vigente`): si alguien cerró sesión mientras se leía, la credencial no se
  entrega. Lo que ya no puede hacer esta capa es descartar una respuesta **en vuelo**: el trait del
  transporte no envuelve la petición en `Gestor::con_sesion`, así que la garantía es «la petición
  siguiente ya no la usa». Está declarado aquí porque es una diferencia real con el contrato de
  `AUTH-SESION.md` § «Contrato con el transporte HTTP», y cerrarla es trabajo del transporte, no de
  esta capa.

## 3. El flujo local, y por qué pasa por el camino de siempre

```
token pegado (stdin)  →  TokenPegado::nueva (validación)  →  FlujoTokenPegado (FlujoOficial)
                      →  Gestor::autorizar (consentimiento, generación, metadatos, almacén)
                      →  FuenteDeSesion::token (una fuente, consultada en cada petición)
                      →  ClienteHttp / TransporteHttp (solo https://cv.usc.es)
```

**`TokenPegado`** valida y envuelve: se recortan los extremos, se rechaza lo vacío, lo que lleva
espacios o caracteres de control por el medio, lo que no es ASCII y lo que pasa de 512 bytes. No se
normaliza nada más: un token se manda tal cual. No hay `Display`, el `Debug` dice
`TokenPegado(<redactado>)` y el valor solo se puede leer dentro del crate.

**`FlujoTokenPegado`** es lo único nuevo de verdad: un `FlujoOficial` que dice que este equipo sí
puede entrar (`Disponibilidad::si`), que el método es `Metodo::TokenPegado`
(`pasted_rest_token`, nuevo en el contrato y distinto de `browser_window` y `silent_renewal` a
propósito) y que no conoce vencimiento, porque Moodle no lo publica junto al token. De quién es la
sesión **no se sabe** y no se inventa: se guarda con `account: null` y el primer `userid` que diga
el Campus será el bueno. Por eso `SesionObtenida::cuenta()` pasó a ser opcional: había una sesión
legítima sin cuenta que antes no se podía expresar.

Lo demás **no** se ha tocado: `Gestor::autorizar` sigue exigiendo un `Consentimiento` local
explícito y del ámbito del Campus (`consentimiento_local(ahora)` lo firma como `terminal`), captura
la generación antes y después, escribe los metadatos y guarda el secreto en el llavero o en el
archivo 0600. El token entra por ahí y por ningún otro sitio.

Detalles que se decidieron y conviene saber:

- **El token se lee de la entrada estándar**, nunca de un argumento: un token en `argv` acaba en el
  historial del shell y en la lista de procesos. `acceso` no lo imprime, y `salir` no lo repite.
- **No se comprueba contra el Campus** al guardarlo. Comprobarlo sería una petición de red en el
  único sitio escrito para no hacer ninguna; si el token no vale, la primera lectura devuelve
  `CredencialRechazada` y se pega otro.
- **Un token pegado no se renueva solo**: `Gestor::renovar` devuelve `not_renewable` («pega uno
  nuevo con `campus-mcp-rs acceso`») en vez de fingir una ventana que no existe.
- **La cookie rotada vive en el proceso, no en el almacén.** Cuando Moodle cambia la cookie de una
  sesión de navegador, el aviso la sustituye en memoria y la petición siguiente ya la lleva; el
  archivo privado se queda con la anterior. Persistirla exige una operación de «sustituir el
  secreto de una sesión viva» en `Gestor`, que es de su dueño (ver § 6).

## 4. Que la credencial no salga por ninguna ruta

- `Credencial`, `ContextoSesion`, `TokenPegado`, `FlujoTokenPegado` y `FuenteDeSesion` no derivan
  `Serialize` y su `Debug` pinta el secreto redactado.
- El contrato de #40 (`capacidades`, `sesion_json`, `sesion_autorizada_json`, `error_json`) lleva
  estado, origen, método y generación; nunca el valor. `capacidades()` añade
  `pasted_rest_token` a `methods` cuando la sesión entró así.
- `doctor` y `manifest` dicen el modo y dónde está la credencial (`keyring`, `private_file`,
  `environment`, `request`, `none`), no la credencial.
- La única puerta al valor es `Secreto::exponer`, y el único código que la usa para hablar con el
  Campus es el motor HTTP del transporte.
- Hay pruebas de las tres cosas: `Debug` de todos los tipos que envuelven la sesión, los tres JSON
  del contrato, y la salida real de `acceso`, `doctor`, `salir` y `manifest` del binario.

## 5. Qué está probado y qué no

Probado (sin red, con dobles):

- **el flujo completo**: `TokenPegado` → `autorizar` → `FuenteDeSesion` → `ClienteHttp` contra el
  Moodle ficticio, con el `wstoken` correcto en el formulario y el `userid` sin inventar;
- **token vacío**: no se guarda, no hay sesión y el binario sigue cerrado (código de salida 65);
- **token caducado**: la fuente devuelve `SesionCaducada` en la petición siguiente;
- **token revocado**: `salir` vacía el almacén, sube la generación y la fuente devuelve `SinSesion`;
- **rotación de cookie**: la segunda petición lleva la cookie nueva y el almacén conserva la
  anterior (diferencia declarada);
- **redacción**: `Debug`, contrato #40, errores y salidas del binario, sin el token;
- **permisos**: el archivo privado queda en 0600 dentro de una carpeta 0700 (Unix) y los metadatos
  de la sesión no llevan el valor;
- **los tres modos del binario**, con `doctor`/`manifest`/`acceso`/`salir` de verdad por proceso
  separado, y que una credencial del entorno no enciende el acceso.

**No** probado, y no se puede afirmar por estas pruebas:

- **ninguna credencial real ni ningún token de la USC**; el Moodle es un servidor local con guion;
- **ningún llavero del sistema**: sigue bloqueado (`LlaveroBloqueado`), así que aquí se usa el
  archivo privado o un llavero de memoria;
- **ningún flujo de navegador**: `FlujoBloqueado` sigue dando `no_flow`; la variante
  `FuenteDeSesion::sesion` existe y está probada, pero nada del binario la usa todavía;
- **Windows y Linux no se han ejecutado a mano** (aquí solo hay macOS). La comprobación de permisos
  es `#[cfg(unix)]`; en Windows, como dice `crates/campus-auth/src/archivo.rs`, no hay bits POSIX y
  la protección es la ACL de NTFS, así que allí la prueba comprueba solo que el estado se escribe.
  En el repo **no existía** una prueba de permisos específica de Windows antes de esto: la matriz de
  CI es la que dice si compila y pasa en los tres sistemas.

## 6. Lo que queda bloqueado, y por qué

1. **Un llavero real** (Keychain, Administrador de credenciales, Secret Service/KWallet): sigue
   bloqueado por la decisión de dependencia o de FFI que describe `AUTH-SESION.md`; hasta entonces,
   la distribución debe usar `USC_CREDENTIALS_KEYRING=required` para no caer nunca al archivo.
2. **El flujo de acceso por ventana** (navegador en la web oficial, perfil aislado, cuenta
   recordada): bloqueado por autorización. Este documento no lo abre ni lo simula.
3. **Persistir una cookie rotada**: necesita una operación de sustitución en `Gestor` (de su dueño).
   Mientras no exista, la rotación se queda en el proceso y el archivo se queda atrás.
4. **Validar el token sin hablar con el Campus**: imposible por definición. La primera lectura es la
   que valida; un token inválido se ve como `CredencialRechazada`.
5. **OAuth, MFA y consentimiento en la USC**: fuera de alcance por las reglas de este trabajo (nada
   de accesos, cuentas, sesiones ni navegadores reales). Lo único que hay aquí es un token que una
   persona ya tenía.
6. **La fila de `campus-auth` en `PARITY-LEDGER.md` y `CRATE-BOUNDARIES.md`**: no se tocan en esta
   rama para no chocar con las otras líneas de la fase 2; le toca al integrador.

## 7. Delta para el integrador

Ficheros nuevos:

```
rust/crates/campus-auth/src/acceso.rs
rust/crates/campus-auth/tests/acceso_local.rs
rust/docs/ACCESO-LOCAL.md
```

Ficheros modificados, todos con cambios aditivos y sin tocar firmas existentes salvo donde se dice:

- `rust/crates/campus-auth/src/sesion.rs` — `Metodo::TokenPegado` (variante nueva),
  `SesionObtenida::sin_cuenta` y `SesionObtenida::cuenta()` que pasa a devolver
  `Option<&Cuenta>`, y `Gestor::renovar` con el caso `not_renewable`. Lo usaban dos sitios de este
  crate, los dos actualizados; ninguna otra rama llama a `SesionObtenida::cuenta()`.
- `rust/crates/campus-auth/src/{lib.rs, contrato.rs}` — declaración del módulo y el método nuevo en
  `capacities.methods`.
- `rust/crates/campus-auth/src/http/politica.rs` — `DESTINO_CAMPUS`, la URL del producto en un solo
  sitio (el binario ya no la escribe a mano).
- `rust/crates/campus-cli/src/{acceso,ordenes,servidor}.rs` — el tercer modo, las órdenes `acceso` y
  `salir`, `doctor` sin red y el tercer texto de instrucciones.
- `rust/crates/campus-cli/tests/stdio.rs` — las pruebas del binario, ahora **aisladas del entorno de
  quien las lanza** (`USC_CREDENTIALS_FILE` y `USC_SESSION_STATE_FILE` a una carpeta temporal,
  `USC_MOODLE_SESSION` y `USC_CREDENTIALS_KEYRING` fuera). Sin eso, una credencial guardada en el
  equipo de un desarrollador cambiaría el modo del binario en mitad de la suite.
- `rust/docs/PILOT.md` — la tabla de modos pasa de dos a tres.

Ni `rust/Cargo.toml` ni `rust/Cargo.lock` cambian: no hay dependencias nuevas, ni una.
