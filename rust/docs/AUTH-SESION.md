# Sesión y credenciales: lo portado, lo bloqueado y lo que falta decidir

Este documento pertenece al **módulo de autenticación de sesión y almacenamiento seguro** de
`campus-auth`. Dueño: esta rama. Lo que **no** es suyo: el transporte HTTP del Campus (su agente),
el modelo de confirmación de escrituras (fase 3) y la ventana.

La frontera se sostiene sola en el código: este módulo no tiene `reqwest`, ni `tokio`, ni red, ni
`rmcp`. Habla con la sesión, con el disco y con dos traits inyectados ([`Llavero`] y
[`FlujoOficial`]). Se puede usar entero sin conexión y sin navegador, que es exactamente lo que
hacen sus pruebas.

## De dónde viene cada cosa

| Oráculo (Python) | Rust | Estado |
| --- | --- | --- |
| `credentials.py` (#34) | `almacen` | portado: dos almacenes, marcas de tiempo, migración, `where` |
| `credentials.py` (#40: estricto + cerrojo) | `almacen` (`Politica::SoloLlavero`) | portado |
| `filelock.py` (#40) | `cerrojo` | portado |
| `session_state.py` (#34) | `generacion` | portado |
| `session_auth.py` (almacenar/olvidar) | `sesion` | portado en lo que no es HTTP |
| `session_auth.py` (validar contra Moodle) | — | **fuera**: es HTTP y es del transporte |
| `auth_flow.py` (escalera, ventana, Safari) | `sesion::FlujoOficial` | **costura**: el flujo se inyecta |
| `onboarding/engine.py` + `presenter.py` (#40) | `contrato` | campos reutilizados, no reinventados |
| `private_file.py` (#34) | `archivo` | portado |

## Invariantes portados de #34

1. **Dos almacenes, un valor, y una regla cuando no coinciden.** Con llavero el valor va al llavero;
   sin él, a un archivo 0600 en una carpeta 0700. Si el archivo tiene una marca de tiempo **más
   nueva** que la última escritura del llavero, gana el archivo y se migra al llavero; si no tiene
   marca (formato anterior), nunca gana. Si el mismo valor está en los dos sitios, se borra la copia
   privada.
2. **Nada del valor se registra, ni sale en un error, ni se escribe en otro sitio.** El valor vive
   detrás de [`Secreto`], que no implementa `Display` ni serialización y cuyo `Debug` dice
   `Secreto(<redactado>)`. Los errores del almacén son textos fijos.
3. **`donde()` no devuelve el valor**, solo de dónde saldría (`keyring`, `private_file`,
   `environment`, `request`, `none`), para que una interfaz diga qué borrará `campus salir`.
4. **La generación de sesión es contador + `nonce`,** se lee de disco en cada comprobación (sin
   caché), se sube dentro de un cerrojo, y un fallo al escribirla borra el archivo para que nada se
   acepte por confianza. Una respuesta que empezó con una generación que ya no existe se descarta.
5. **Entrar, renovar, olvidar y revocar suben la generación** y borran lo que recuerda el proceso.
   Al cerrar se borra también la cuenta guardada: lo viejo no se hereda.
6. **Escritura atómica y privada:** temporal en la misma carpeta, 0600 desde el primer byte,
   `rename` para ocupar su sitio, y el archivo anterior intacto si algo falla.

## Mejoras de #40

- **`USC_CREDENTIALS_KEYRING=required`** (o `obligatorio`) activa `Politica::SoloLlavero`: el
  llavero del sistema o nada. Sin llavero utilizable, `guardar` y `leer` fallan con
  `keyring_unavailable` y **no** se toca el archivo en claro; si hay una copia en claro, el error lo
  dice (`Detalle::SoloEnArchivoPrivado`) en vez de disimularla. `donde()` sigue contestando sin
  lanzar, que es lo que necesita la ventana para avisar.
- **Cerrojo entre procesos** para el leer-modificar-escribir de los dos archivos del almacén y del
  archivo de la generación. Nunca se roba un cerrojo joven, solo se suelta el propio y un disco raro
  no lanza: se falla cerrado. El cerrojo **no** se tiene durante una llamada al llavero
  (desbloquearlo puede esperar a una persona).
- **Si el cerrojo del almacén no se consigue en cinco segundos, se escribe igual.** Es la decisión
  de #40 y se mantiene: no guardar una sesión recién obtenida es peor que una actualización perdida.

## Lo bloqueado a propósito, y por qué

Dos adaptadores existen para decir que no, con un error que se lee:

| Adaptador | Qué dice | Por qué |
| --- | --- | --- |
| `almacen::LlaveroBloqueado` | nombra el llavero de la plataforma (Keychain, Administrador de credenciales, Secret Service/KWallet) y explica que no está implementado | hablarlos exige `unsafe` propio (prohibido por el workspace) o la dependencia `keyring`, que arrastra `security-framework`, `windows-sys` y `zbus`/`secret-service` |
| `sesion::FlujoBloqueado` | `no_flow`, «el adaptador está bloqueado a propósito y no se ha abierto nada» | el acceso real todavía no está autorizado |

**Lo que hay que decidir para enchufarlos** (decisión del integrador, no de esta rama):

1. **Llavero.** Dos caminos, y ninguno es gratis: (a) aceptar `keyring = "=3.x"` como dependencia
   del workspace —hay que comprobar que la comprobación de CI de `cargo tree` sigue pasando y que el
   árbol no mete TLS—; (b) escribir el adaptador en un crate aparte con `unsafe` auditado y
   `#![deny(unsafe_code)]` en el resto. Con cualquiera de los dos, este crate no cambia: se pasa
   `Arc<dyn Llavero>` a `Almacen::con_llavero`.
2. **Acceso oficial.** El flujo (ventana en la web oficial, perfil dedicado del usuario, cuenta
   recordada) es de quien implemente `FlujoOficial`; `Gestor::autorizar` ya se encarga del
   consentimiento, la generación, el llavero, el vencimiento y la revocación. Lo que **no** se
   admite, y no hay ninguna costura para ello: leer cookies del navegador personal, pedir la
   contraseña por stdin o guardar la sesión en una variable de entorno del modelo.

## Contrato con el transporte HTTP

El transporte no decide si hay sesión: la pide.

```rust
let respuesta = gestor.con_sesion(|sesion| {
    let cuenta = sesion.cuenta().map(|cuenta| cuenta.user_id);
    sesion.con_secreto(|secreto| pedir_al_campus(secreto.exponer(), cuenta))
})?;   // ErrorSesion::GeneracionCambiada => la respuesta es de una sesión cerrada: se tira
```

- `con_sesion` captura la generación, deja trabajar y la vuelve a comprobar: si alguien cerró sesión
  mientras tanto, devuelve `generation_changed` y no hay respuesta que usar.
- El valor solo sale por `con_secreto`, dentro de un cierre: no hay `Clone`, ni `Debug` con valor,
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
- `conexiones(gestor, EstadoCorreo)`: dos filas, `campus` y `email`, con `state`, `value`, `detail`
  y `external`. El correo se lee y **nunca** se toca desde aquí: conectar el Campus no cambia su
  fila.
- `error_json(&ErrorSesion)`: `{code, message, action}`.

Diferencias con #40, dichas enteras porque son política: `safari_exporter` y `safari_allowed` van
siempre en `false` (este módulo no lee cookies del navegador de nadie, ni con opt-in), y
`profile_remembers` / `silent_retry_pending` van en `false` porque el perfil aislado y su marca de
reintento son del flujo de acceso.

## Qué está probado, y qué no

Probado (`cargo test -p campus-auth`, 36 pruebas, sin red):

- el almacén con un llavero de memoria: con llavero, sin llavero, migración por marca de tiempo,
  formato anterior sin marcas, política estricta que falla cerrado sin escribir texto plano, borrado
  en los dos sitios, credencial en blanco rechazada, permisos 0600/0700 en Unix;
- el cerrojo: dos procesos, cerrojo joven que no se roba, cerrojo abandonado que se aparta, cerrojo
  ajeno que no se suelta;
- la generación: sube la época, cambia el `nonce`, dos instancias sobre el mismo archivo (dos
  procesos), estado ilegible, y que el archivo no guarda nada más que números, el `nonce` y el
  motivo;
- la sesión: consentimiento explícito, consentimiento del correo rechazado, flujo bloqueado, falta de
  ventana, caducidad, renovación sin sesión, revocación, olvido, respuesta descartada por generación
  cambiada, entrada que no revive lo cerrado, cuenta que no se hereda, y que el valor no aparece en
  `Debug` ni en el JSON de error;
- el contrato: campos de #40 antes, durante y después de entrar, y las dos conexiones independientes.

**No** probado, y no se puede afirmar por estas pruebas:

- **ningún llavero real** (Keychain, Administrador de credenciales/DPAPI, Secret Service/KWallet):
  los adaptadores están bloqueados y las pruebas usan un doble en memoria;
- **ningún IdP ni Moodle ficticio por HTTP**: este módulo no habla HTTP. La prueba de loopback
  sintético del flujo de acceso corresponde al transporte, que es de otro dueño;
- **nada del Campus real**: ni una petición, ni una credencial, ni una cookie de nadie;
- **Windows y Linux no se han ejecutado a mano**: aquí solo hay macOS; la matriz de CI dirá si
  compilan y pasan (`cargo test --workspace` incluye estas pruebas en los tres sistemas).

Que esto pase no significa que la herramienta sea compatible con la USC. Significa que el estado de
la sesión, su almacenamiento y su revocación se comportan como el oráculo en lo que se ha probado.

## Pendientes y bloqueos

1. **Llavero por plataforma**: bloqueado por la decisión de dependencia o de FFI (arriba). Hasta
   entonces, la distribución de escritorio debe usar `USC_CREDENTIALS_KEYRING=required` para no
   caer nunca al archivo en claro.
2. **Flujo de acceso real**: bloqueado por autorización; mientras no exista, `FlujoBloqueado` da
   `no_flow` y no se guarda nada.
3. **Validación del `sesskey` y de la identidad** al importar una sesión: en el oráculo vive en
   `session_auth.import_session_cookie`, que es HTTP y scraping; aquí no se ha portado. Si el
   transporte quiere ofrecer «pegar una sesión», tiene que validarla él y entregar un
   `SesionObtenida` ya validada.
4. **`calendar_ics` y el resto de la fase 2** no tocan este módulo.

## Delta de integración

- **Ni `rust/Cargo.toml` ni `rust/Cargo.lock` cambian**: el crate usa lo que ya estaba
  (`serde_json`, `thiserror`, `campus-core`). `cargo test --workspace --locked` pasa.
- Ficheros nuevos: `rust/crates/campus-auth/src/{almacen,cerrojo,contrato,generacion,reloj,secreto,sesion,archivo,azar}.rs`,
  `rust/crates/campus-auth/tests/{almacen,sesion}.rs`, `rust/crates/campus-auth/tests/comun/mod.rs`
  y este documento.
- Fichero modificado: `rust/crates/campus-auth/src/lib.rs` (declaración de módulos y la cabecera,
  que ya no dice «este crate no autentica nada»).
- Este documento **no** edita `SECURITY.md`, `CRATE-BOUNDARIES.md` ni `PARITY-LEDGER.md` para no
  chocar con las otras líneas de la fase 2: el integrador debería añadir aquí la fila de
  `campus-auth` y la mención al llavero cuando junte las ramas.

[`Llavero`]: ../crates/campus-auth/src/almacen.rs
[`FlujoOficial`]: ../crates/campus-auth/src/sesion.rs
[`Secreto`]: ../crates/campus-auth/src/secreto.rs
