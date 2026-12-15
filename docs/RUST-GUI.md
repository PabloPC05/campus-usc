# Piloto Rust: evaluación medida y contrato reutilizable

Pablo autorizó un piloto Rust. Lo que hay aquí **no es una reescritura**: es (1) el contrato
portable que ya existe y que una GUI en Rust puede consumir sin copiar la lógica, (2) la
evaluación medida de Slint e Iced frente a Qt, Tk y el experimento AppKit, y (3) el diseño
reutilizable que le toca a `rust/pilot-core`. La interfaz que se empaqueta sigue siendo la de
Qt (`desktop/qt`); no se empieza otra mientras no haya una razón medida para ello y una
accesibilidad demostrada.

## 1. Qué existe ya (y no hay que duplicar)

| Pieza | Dónde | Dueño |
|---|---|---|
| motor MCP local (stdio) | `mcp/src/mcp_usc` | este repositorio, sin cambios por el piloto |
| orden de intentos del acceso | `core/src/campus_usc_core/auth_flow.py` | seguridad: no se reimplementa |
| estados, textos y acciones | `core/src/campus_usc_core/onboarding/{presenter,controller}.py` | este repositorio |
| contrato JSON por líneas | `core/src/campus_usc_core/onboarding/engine.py` | **la frontera** |
| cliente del contrato en Rust | `rust/gui-contract` | este repositorio, probado en CI |
| UI que se empaqueta | `desktop/qt/app.py` | este repositorio |

`rust/pilot-core` existe como rama en `d2c5867` (la misma base que esta) y todavía no tiene
código. La coordinación es este contrato: mientras no se cambie, una GUI en Rust puede avanzar
sin tocar Python, y Python puede cambiar de UI sin tocar Rust.

## 2. El contrato (versión 1)

Una orden JSON por línea; una respuesta `state` por orden; líneas `status` mientras corre.

```text
{"command": "state"}                      -> {"type":"state","protocol":1,"state":{…}}
{"command": "check_session"}              -> una sola petición, solo si hay sesión guardada
{"command": "log_in", "safari": false}    -> la escalera oficial (bloqueante, con ventana)
{"command": "reconnect"}                  -> solo la cuenta recordada, sin ventana
{"command": "log_out", "remote": true}    -> cierra aquí y en el Campus
{"command": "install_browser"}            -> la descarga explícita de ~160 MB
{"command": "cancel"}                     -> no responde state: la orden en curso lo hace
{"command": "quit"}                       -> sale (cancela lo que haya)
```

Invariantes que una cáscara no puede romper:

- **Nada de secretos en el estado.** Ni cookie, ni contraseña, ni token. `credential` es la
  *ubicación* (`keyring`, `private_file`…), no el valor. Si un campo nuevo lleva un secreto, el
  contrato está roto.
- **Una orden en marcha como mucho.** Si llega otra, el motor responde
  `{"type":"error","code":"busy"}` y no arranca una segunda escalera.
- **SIGINT es «cancelar», no «matar».** El motor pone la bandera que la escalera comprueba entre
  pasos; el navegador aislado se cierra solo y no se guarda nada.
- **Sin daemon.** Un proceso por orden, que termina al responder; en reposo, cero hijos y cero
  temporizadores.
- **La cáscara no decide estados ni textos.** `campus_state`, `connections`, `primary`,
  `secondary`, `notices`, `failure` y `result` vienen ya resueltos. Traducirlos es lo único que
  hace la UI.
- **Escrituras académicas apagadas**: el estado las declara y esta UI no las enciende.

El cliente de referencia está en `rust/gui-contract` (solo `serde_json`, sin toolkit). Se
prueba en CI y se puede usar a mano:

```sh
CAMPUS_USC_PYTHON=/ruta/al/python cargo run --manifest-path rust/gui-contract/Cargo.toml -- --once state
```

medido: binario de 0,6 MB; el coste del salto es el arranque del motor Python (~170–420 ms por
orden en frío, incluido el intérprete). Una GUI en Rust no elimina ese coste mientras la lógica
viva en Python; lo elimina solo si `pilot-core` mueve también la autenticación, y eso es una
decisión de seguridad, no de toolkit.

## 3. Evaluación medida

Método: mismo equipo (macOS, Apple Silicon), `--release`, ventana mínima con los textos reales
del onboarding, RSS leído con `ps` durante 1,5 s de reposo, tamaño del binario en disco,
compilación en frío desde un `target/` vacío. Reproducible con `rust/evaluacion/`.

| Toolkit | Compilación | Binario | RSS reposo | RSS pico | Accesibilidad | Veredicto |
|---|---|---|---|---|---|---|
| **Qt 6 (PySide6)** | n/a (wheel) | 340 MB instalado | 96 MB | 96 MB | VoiceOver / UIA / AT-SPI | **se queda** |
| Slint 1.8 | 116 s | 13,4 MB | 95 MB | 98 MB | en desarrollo, no verificado | candidato si hay a11y |
| Iced 0.13 | 107 s | 8,5 MB | 77 MB | 94 MB | sin árbol accesible verificado | no todavía |
| Tauri 2 | no medido | binario + webview del sistema | no medido | no medido | la del webview | descartado por ahora |
| Tk (stdlib) | n/a | 0 MB extra | 126 MB | 129 MB | sin árbol real | respaldo |
| AppKit (experimento) | 8 s (`swiftc`) | 1,2 MB | 48 MB | 52 MB | VoiceOver nativo | solo macOS: descartado |

Lo que los números dicen y lo que no:

- **Rust no gana en RAM**: Slint (95 MB) e Iced (77 MB) quedan en el mismo orden que Qt
  (96 MB). Ganan en **tamaño de instalación** (binario de 8–13 MB frente a 340 MB de Qt) y en
  arranque de proceso, no medido aquí con rigor: sin instrumentar la ventana, no se publica.
- **Tauri no se mide porque su arquitectura ya está excluida**: añade el webview del sistema
  (WKWebView/WebKitGTK/WebView2), que es exactamente lo que el encargo pide evitar; además
  suma una cadena de herramientas JS al empaquetado.
- **La accesibilidad decide más que los megabytes.** Ni Slint 1.8 ni Iced 0.13 documentan un
  árbol accesible estable en las versiones probadas, y aquí no se ha podido verificar con un
  lector de pantalla real. Qt sí lo tiene en los tres sistemas. Cambiar de UI para perder
  VoiceOver/NVDA/Orca sería un retroceso, no una optimización.
- **AppKit es el más ligero y el más rápido en macOS**, y por eso se conserva como experimento
  (`desktop/appkit-experimento`), pero exige WinUI y GTK para los otros dos sistemas: tres
  ventanas, tres accesibilidades, tres copias de los textos.

## 4. Diseño reutilizable para `rust/pilot-core`

Si el piloto avanza, este es el reparto que evita duplicar:

1. **Autenticación**: `pilot-core` decide si mueve la escalera a Rust. Si la mueve, debe emitir
   el **mismo** JSON (subir `protocol` a 2 solo si cambia la forma), mantener el fallo cerrado
   del llavero (Keychain / Credential Manager+DPAPI / Secret Service) sin archivo en claro, y no
   abrir navegador salvo tras una orden explícita. Si no la mueve, el motor Python sigue siendo
   el dueño y la GUI Rust solo traduce.
2. **GUI**: consume `state`; no calcula estados, no redacta fallos, no decide si se puede
   reintentar. Los estados son los seis del contrato y las dos conexiones siguen siendo dos
   filas independientes (Campus y correo opcional).
3. **Accesibilidad como puerta**: antes de cambiar la UI que se empaqueta, una prueba con
   VoiceOver/NVDA/Orca y un árbol accesible comprobable (AccessKit o el puente del toolkit). Sin
   eso, el cambio no entra, por muy pequeño que sea el binario.
4. **Energía**: un proceso por orden, sin daemon, sin tray, sin polling y sin temporizador de
   renovación. Si el piloto mantiene el motor Python, cada orden cuesta un arranque de
   intérprete; medirlo antes de prometer arranque instantáneo.
5. **Temas**: Slint e Iced no siguen el tema del sistema por sí solos; una UI Rust tendría que
   implementar claro/oscuro y las convenciones HIG/Fluent a mano. Qt ya lo hace. Ese trabajo no
   aparece en la tabla de RSS y sí en el mantenimiento.

**Recomendación**: no reescribir la UI todavía. Mantener Qt como interfaz empaquetada, el motor
Python como dueño de la autenticación y el contrato JSON como frontera estable; si el piloto
demuestra accesibilidad con Slint (el candidato por binario y RAM) y `pilot-core` asume la
autenticación, la GUI se sustituye sin tocar la lógica. Tauri queda fuera mientras la regla sea
«sin webview».

## 5. Coordinación y límites

- `rust/pilot-core` y `rust/parity-harness` existen como ramas en `d2c5867`; no hay código en
  ellas al escribir esto. Este contrato y el cliente de `rust/gui-contract` son la propuesta de
  handshake: si el piloto necesita otra forma, se cambia aquí, con `protocol` nuevo, y se avisa.
- Medido **solo en macOS**. Windows y Linux de las sondas no se han compilado ni ejecutado.
- Nada del Campus real: ni sesión, ni llavero, ni MFA, ni red. Las sondas usan textos ficticios.
- Sin empaquetado, sin firma, sin release y sin fusión a `main`.
