# Licencia del correo: qué se reutiliza, qué no, y con la fuente delante

La pregunta es concreta: **para escribir el motor de correo en Rust, ¿qué se puede reutilizar del
motor que ya funciona?** La respuesta corta, verificada otra vez en esta rama: **la especificación y
las fixtures sí; el código no.** Lo que sigue son las rutas, el método y el porqué de cada decisión.

Comprobado el 2026-12-15 con la API de GitHub, sobre el commit que `#39` audita
(`PabloPC05/lisa@2f9e3521c4e543a2b6d77ccce50898a08b68e612`). No se ha clonado el repositorio, no se
ha leído su configuración de ejecución y no se ha copiado ni una línea a este repositorio.

## Verificación directa, no heredada

`#39` ya había auditado esto (`docs/CORREO-REUTILIZACION.md`). En esta rama se ha vuelto a
comprobar contra la API, porque una auditoría que solo se cita es una auditoría que no se ha hecho:

| Comprobación | Comando | Resultado |
| --- | --- | --- |
| ¿El repositorio declara licencia? | `gh api repos/PabloPC05/lisa` | `private: true`, `license: null` |
| ¿Hay `LICENSE`, `COPYING` o `NOTICE` en el árbol? | `gh api repos/PabloPC05/lisa/git/trees/2f9e352…?recursive=1` | **ninguno** |
| ¿Existe el motor en la ruta que dice `#39`? | `gh api repos/PabloPC05/lisa/contents/hosts/lisa/lisa-web/server/correo.js?ref=2f9e352…` | sí, **3141 líneas** (las mismas que decía `#39`) |
| ¿Y la CLI del correo? | `…/contents/kit/correo/correo.mjs` | sí, **1078 líneas** |
| ¿Y el alta por código de dispositivo? | `…/contents/hosts/lisa/avisador-correo/iniciar-sesion.py` | sí, **41 líneas** |
| ¿Y `atenea-correo`? | `gh api repos/PabloPC05/atenea-correo` | `license: AGPL-3.0`, `private: true` |

Las cuatro cifras de `#39` coinciden al dígito. Lo que cambia es que ahora está comprobado aquí.

**Sin licencia no hay permiso.** Un repositorio sin `LICENSE` está bajo derechos reservados por
defecto: el código se puede leer, no se puede redistribuir. Copiarlo a un repositorio MIT sería una
infracción, y ni el hecho de que el autor sea la misma persona lo arregla sola: relicenciar es una
decisión explícita del titular, fichero a fichero, y no está tomada.

`atenea-correo` está bajo AGPL-3.0, que no encaja en un repositorio MIT: su licencia exige que la
obra derivada se distribuya bajo AGPL.

## Qué se ha reutilizado, y de dónde sale

| Pieza | Origen | Licencia | Cómo se usa aquí |
| --- | --- | --- | --- |
| El contrato de datos (7 operaciones, alias, topes, códigos) | `core/src/campus_usc_core/correo/contrato.py` de **este** repositorio, rama `desktop/outlook-usc` | MIT (la del repositorio) | Portado a `crates/campus-mail/src/contrato.rs`, con el texto de cada rechazo |
| Las fixtures sintéticas | `docs/correo/fixtures/correo_sintetico.json` de **este** repositorio | MIT | Copiadas a `rust/fixtures/correo/` con su sha256 y su commit en `PROCEDENCIA.json` |
| La auditoría del comportamiento (búsqueda a criterios, hilo por `References`, adjunto frente a firma, topes, cortafuegos de imágenes) | `docs/CORREO-CONTRATO-MOTOR.md` de **este** repositorio | MIT | Leída como especificación; la implementación en Rust es nueva |
| El nombre y la forma de las herramientas | `docs/CORREO-CONTRATO-CAPACIDADES.md` | MIT | Se conserva la convención `correo_*` |

Nada de esto es código ajeno: las dos primeras piezas están en este repositorio, bajo su licencia,
y se copian **como datos** porque el contrato es el texto.

## Qué **no** se ha reutilizado, y por qué

| Pieza | Motivo |
| --- | --- |
| `hosts/lisa/lisa-web/server/correo.js` (3141 líneas) | Sin licencia; además es Node atado a su servidor (cuentas en `correo.json`, base de datos del panel, Badulaque) y lleva dentro el cliente de Thunderbird y direcciones personales |
| `kit/correo/correo.mjs` (1078 líneas) | Sin licencia, y para la USC no tiene camino local: llama al Badulaque |
| `hosts/lisa/avisador-correo/iniciar-sesion.py` (41 líneas) | Es un alta por código de dispositivo con el cliente de **otro programa**; su consentimiento vale para Thunderbird, no para este módulo |
| `atenea-correo` | AGPL-3.0, y en desarrollo: solo licencia y README en `main` |
| El `refresh_token` y las cuentas de Pablo | Son suyos, están en su servidor y no son de este repositorio. No se han leído |
| El cortafuegos del proxy de imágenes (líneas 254-271) | Se reutiliza **la idea** (bloquear rangos privados, enlace local, ULA, enlace local IPv6 y saltos), no el código: aquí no se piden imágenes, que es más barato que filtrarlas |

## Qué se ha escrito desde cero

Todo `crates/campus-mail`: contrato, tipos, búsqueda, hilo, MIME, codificaciones, saneado, adjuntos,
adaptadores IMAP y Graph, costura HTTP, SHA-1 para los identificadores, buzón sintético y registro
opt-in. **Sin una dependencia nueva**: `campus-core`, `serde_json` y `thiserror`, las tres ya fijadas
en el workspace.

La única pieza con criptografía es `huella.rs`: SHA-1 implementado aquí, con los vectores de la RFC
3174, y usado **solo** para que los identificadores de hilo sean estables entre motores. No autentica
nada.

## Datos personales y secretos

- Ni una dirección real: todas las fixtures usan el dominio reservado `.test`, y hay una prueba que
  falla si aparece `@usc.es`, `@gmail.com`, `@outlook.com`, `@hotmail.com` o `usal.es`.
- Ni un token: la prueba de las fixtures busca también `eyJ` (JWT), `BEGIN PRIVATE KEY`,
  `client_secret` y `refresh_token`.
- El identificador de cliente de Thunderbird y el del tenant de la USC **no aparecen**. El código
  que los usaría no existe aquí, y el estado del motor no los menciona.
- El token de acceso del motor vive en `TokenAcceso`: `Debug` imprime `[redactado]`, no hay
  `Display`, no hay `Serialize` y no se escribe en ningún registro. Hay una prueba que lo comprueba.

## Si alguien quiere reutilizar el motor privado

Es una decisión de Pablo, y cambia el punto de partida. Haría falta, en este orden:

1. Decidir qué ficheros se relicencian y bajo qué términos (MIT, o compatible con este repositorio).
2. Quitar de ellos el cliente de Thunderbird, el tenant de la USC y las direcciones personales que
   hoy llevan dentro.
3. Decidir si se traduce JavaScript a Rust línea a línea (una traducción) o se sigue con la
   especificación (lo que hay ahora).

Hasta que eso pase, la regla es la que está escrita: **la especificación se reutiliza, el código no**.

## Lo que no se ha hecho

- No se ha clonado `PabloPC05/lisa` ni `atenea` ni `atenea-correo` en esta sesión: se ha leído la
  API para verificar licencia, rutas y tamaños.
- No se ha leído `correo.json`, ni tokens, ni claves del llavero, ni cookies, ni perfiles.
- No se ha modificado ningún repositorio de Pablo, ni el servidor Lisa, ni su configuración.
- No se ha pedido ningún permiso, ni se ha abierto un navegador, ni se ha ejecutado un acceso.
