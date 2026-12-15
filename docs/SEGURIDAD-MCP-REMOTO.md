# Seguridad del MCP remoto: modelo de amenazas, pruebas y bloqueos

Este documento es el resultado de la revisión de seguridad del MCP remoto (fase 7 de
`ROADMAP.md`) sobre la base integrada `ac71691` (cabeza de #13: solo añade documentación) y
las ramas #16–#21. No certifica nada: fija qué se ha probado, con qué, qué ha salido y qué
tiene que pasar antes de publicar un endpoint que atienda a más de una persona.

- Alcance de los datos: **todo ficticio**. Dos alumnas inventadas (`ada`, `u101` y `bruno`,
  `u202`), cursos y notas inventados, material académico inventado. Ni una petición a
  `cv.usc.es`: el transporte de `httpx` se sustituye por un proveedor Moodle sintético que
  rechaza cualquier otro host.
- Alcance del código: el que se publica. El arnés no reimplementa el motor: ejecuta
  `mcp_usc.http_app.create_app()` y `campus_usc_core` tal como se distribuyen.
- Lo que este documento **no** es: una auditoría externa, una prueba en producción ni una
  autorización. Ver «8. Límites de la evidencia».

## 1. Qué se protege

| Activo | Por qué importa | Dónde vive |
| --- | --- | --- |
| Sesión del Campus (`MoodleSession`) o token `wstoken` | Es la única credencial que existe; da acceso a todo el expediente | En el dispositivo del alumno; por petición en una cabecera |
| Bearer del despliegue (`MCP_AUTH_TOKEN`) | Abre todas las herramientas del endpoint | Variable de entorno del servidor |
| `MCP_USC_STATE_SECRET` | Firma las referencias de archivos entre instancias | Variable de entorno del servidor |
| Datos académicos (notas, entregas, mensajes, materiales) | Expediente: dato personal, con frecuencia sensible | Moodle, y sólo en tránsito en el servidor |
| Contenido de terceros (páginas, PDF, foros) | Vector de inyección de instrucciones | Moodle |
| Tokens de confirmación de escritura | Autorizan una mutación exacta | Memoria del proceso |
| El buzón del alumno (enviar mensajes, publicar en foros) | Efecto público irreversible | Moodle |

## 2. Fronteras de confianza

```
alumno ──TLS──► [ endpoint MCP ]  ──TLS──►  cv.usc.es (Moodle)
                    │
                    ├── bearer del despliegue  (autentica el *servicio*, no a la persona)
                    ├── x-usc-moodle-token/session por petición (autentica a la persona)
                    └── memoria del proceso: caché de identidad, cliente HTTP, confirmaciones
```

Tres consecuencias que el diseño asume y las pruebas fijan:

1. El bearer **no** identifica a una persona. Cualquiera que lo tenga puede llamar a
   cualquier herramienta con **su** credencial de Moodle. La separación entre dos alumnos la
   hace la credencial por petición, no el bearer.
2. La credencial de Moodle **no viaja** al motor desde el disco del servidor: entra por
   cabecera, se liga a la petición con un `ContextVar` y se olvida al terminar.
3. Moodle es la autoridad final sobre qué puede ver cada cuenta. El servidor no re-verifica
   matrículas: pasa la credencial y devuelve el error de Moodle si lo hay.

## 3. Modelo de amenazas

Cada amenaza lleva su identificador, el control que existe hoy y la prueba que lo fija. Las
pruebas viven en `mcp/tests/seguridad/`.

| ID | Amenaza | Control actual | Prueba | Estado |
| --- | --- | --- | --- | --- |
| AM-01 | Robo del bearer | Comparación en tiempo constante, mínimo 32 caracteres, `Cache-Control: no-store`, sin secretos en `/healthz` | `test_autorizacion.py` | Cubierto |
| AM-02 | Mezcla de dos alumnos en un proceso | Identidad en caché por credencial, cliente HTTP con cookies descartadas, `ContextVar` por petición | `test_multiusuario.py`, `test_cache.py` | Cubierto |
| AM-03 | Fuga de la credencial a logs, respuestas o disco | Cabeceras `x-usc-*` retiradas antes del MCP; `httpx`/`httpcore` silenciados; nada de datos privados en la carpeta de caché | `test_sesion.py`, `test_datos.py`, `test_cache.py` | Cubierto |
| AM-04 | Cross-site / DNS rebinding contra el endpoint | Bearer obligatorio; protección de rebinding desactivada a propósito (el bearer es la frontera) | `test_autorizacion.py` | Cubierto, con decisión documentada |
| AM-05 | Escritura sin confirmación humana | `preview_*` + token de un solo uso, ligado a acción y parámetros, ligado a la cuenta | `test_confirmaciones.py` | Cubierto |
| AM-06 | Reutilización de un token de confirmación | Un solo uso; **cualquier** intento fallido lo consume | `test_confirmaciones.py` | Cubierto (concesión aceptada) |
| AM-07 | Inyección de instrucciones en material académico | HTML → texto, `<script>` fuera, `content_is_untrusted` en todos los payloads, instrucciones del servidor que lo dicen | `test_inyeccion.py` | Cubierto en el servidor; el modelo depende del cliente |
| AM-08 | Referencia de archivo manipulada o caducada | HMAC sobre el payload, TTL 600 s, límite de tamaño | `test_adjuntos.py` | Cubierto |
| AM-09 | Referencia firmada que apunta a otro host | Lista de prefijos `/pluginfile.php` y host único del Campus, incluso con firma válida | `test_adjuntos.py` | Cubierto |
| AM-10 | Referencia de un alumno usada por otro | **No** está ligada a la cuenta: es una capacidad sobre un archivo, y quien tenga credencial para ese curso puede usarla | `test_adjuntos.py` (lo documenta) | Parcial, por diseño |
| AM-11 | Credencial revocada que sigue sirviendo respuestas | Moodle se consulta antes de cada lectura; la identidad se olvida al fallar | `test_sesion.py` | Cubierto |
| AM-12 | Replay de una cookie inventada | Se manda a Moodle y se rechaza; sin caché de éxito | `test_sesion.py` | Cubierto |
| AM-13 | Consumo sin límite / coste | Cuotas por cuenta sólo en el prototipo (#16); el endpoint HTTP no limita peticiones sin token | `test_autorizacion.py` (parcial) | **No cubierto en `http_app`** |
| AM-14 | Adjunto enorme o bomba de descompresión | Límites de bytes al descargar y de contenido expandido en OOXML | `test_adjuntos.py` | Cubierto |
| AM-15 | Respuesta gigante o anidada que agota el proceso | `sanitise_result` acota nodos, profundidad y 2 MB; paginación acotada | `test_datos.py` | Cubierto |
| AM-16 | Campos secretos devueltos por Moodle | Filtro por nombre (`password`, `token`, `sesskey`, …) | `test_datos.py` | Cubierto |
| AM-17 | Instancia de arnés que toca el Campus real | Transporte que sólo conoce `cv.usc.es` sintético | `test_autorizacion.py` | Cubierto por construcción |
| AM-18 | Sesión custodiada en el servidor | El endpoint HTTP sólo usa la cabecera; el prototipo #16 liga una sesión por cuenta en el proceso | Revisión estática (#16) | **Bloqueador** si se despliega |
| AM-19 | Inyección de instrucciones vía material compartido en iOS | Prototipo #17 con detección de secretos heurística y consentimiento explícito | Revisión estática (#17) | Parcial |

## 4. Concesiones aceptadas (y por qué)

- **Un bearer por despliegue.** Sirve para «mi servidor, mi sesión» (puente local o servidor
  propio). No sirve como autenticación multiusuario, y el prototipo #16 lo dice: haría falta
  un token por cuenta.
- **El intento fallido quema el token.** Un token interceptado no se puede probar dos veces
  con payloads distintos; el precio es que el dueño tiene que previsualizar de nuevo.
  `test_confirmaciones.py` lo fija para que nadie lo «arregle» a la inversa.
- **La referencia de archivo no está ligada a la cuenta.** Ligarla rompería el caso legítimo
  de la misma persona en dos dispositivos; el riesgo real es que un token aparezca en un
  registro. Recomendación: nunca registrarlo.
- **El endpoint no re-verifica permisos de Moodle.** Duplicar esa lógica sería duplicar el
  motor y, peor, equivocarse. Se delega y se devuelve el error tal cual.

## 5. Plan de pruebas

### 5.1 Arnés

| Pieza | Fichero | Qué hace |
| --- | --- | --- |
| Proveedor Moodle sintético | `mcp/tests/seguridad/moodle_sintetico.py` | REST (`webservice/rest/server.php`), `pluginfile.php`, dos cuentas, revocación, registro de peticiones, material con inyección |
| Arnes | `mcp/tests/seguridad/arnes.py` | `llamar(cliente, herramienta, …, cuenta=…)`, extracción del payload, utilidades de fuga |
| Fixtures | `mcp/tests/seguridad/conftest.py` | Sustituye el transporte de `httpx`, limpia cachés de identidad y de confirmaciones, monta el servidor real |

Reglas del arnés:

1. **Nada de red.** El `MockTransport` lanza `ConnectError` para cualquier host distinto de
   `cv.usc.es`; hay una prueba que lo verifica.
2. **Nada de motor duplicado.** Se importa `campus_usc_core` y `mcp_usc` como se publican.
3. **Cada llamada nombra su cuenta.** `cuenta=None` significa «sin credencial»: no se puede
   olvidar por accidente.
4. **El registro del proveedor es parte de la aserción.** Varias pruebas comprueban qué
   peticiones se hicieron y con qué credencial, no sólo la respuesta.

### 5.2 Cobertura por tema

| Tema | Fichero | Pruebas |
| --- | --- | --- |
| Multiusuario | `test_multiusuario.py` | 7 |
| Autorización y superficie | `test_autorizacion.py` | 19 |
| Cachés | `test_cache.py` | 6 |
| Inyección de instrucciones | `test_inyeccion.py` | 6 |
| Confirmaciones | `test_confirmaciones.py` | 7 |
| Revocación y replay | `test_sesion.py` | 6 |
| Adjuntos y referencias | `test_adjuntos.py` | 7 |
| Límites y protección de datos | `test_datos.py` | 16 |
| **Total** | | **74** |

### 5.3 Cómo se ejecuta

```bash
python -m venv .venv && .venv/bin/pip install -e "./core[dev]" "mcp>=1.29,<2" --no-deps 2>/dev/null
cd mcp && ../.venv/bin/python -m pytest tests/seguridad -q
```

En CI ya se ejecuta: `cd mcp && pytest` recoge el subdirectorio.

### 5.4 Cómo se extiende

- **Una herramienta nueva:** añádela al proveedor si necesita una función de Moodle, y una
  prueba que la llame con las dos cuentas. Si escribe, exige `preview_*` + token y una prueba
  de que sin token no hay efecto (`moodle.creados`).
- **Un endpoint nuevo:** añade a `test_autorizacion.py` el 401/404/400 que le corresponda y
  comprueba que sin bearer no hay ni una petición al proveedor.
- **Una rama/PR nuevo:** el arnés no depende de ninguna rama: se ejecuta contra la cabeza que
  se vaya a integrar, y así la revisión deja de ser una lectura.

## 6. Resultados reales

Medidos en esta revisión, con los cuatro paquetes instalados en local (Python 3.13):

```
mcp/tests/seguridad  74 passed
cd mcp && pytest    910 passed
pytest tests        784 passed, 2 skipped
ruff check/format   limpio en core/src, mcp/src, mcp/tests
```

Ningún fallo abierto en el arnés. Un test del CLI (`tests/test_buscar.py`) falló una vez por
un llavero del sistema no disponible en el entorno de ejecución y pasó en la ejecución
completa posterior: es entorno, no producto, pero se anota porque el CI no lo vería.

Hallazgo real de esta revisión: **ninguno de severidad alta en la base `ac71691`**. Lo que
salió son decisiones que conviene fijar (AM-10, AM-13) y riesgos de las ramas en revisión
(ver `docs/REVISION-PR-13-16-21.md`).

## 7. Criterios de bloqueo de publicación

No se publica ni se despliega un endpoint remoto hasta que **todos** los criterios estén
cerrados y verificados sobre la cabeza integrada, no sobre una rama.

1. **PB-1 — Autorización.** Respuesta escrita de la USC (o una API pública documentada) que
   cubra este uso. Sin eso, el acceso se queda donde está: el dispositivo del alumno.
2. **PB-2 — Sin custodia de sesiones.** Ningún despliegue que no sea el equipo del alumno
   guarda, recibe o reenvía una sesión de Moodle. El prototipo #16 no puede ser la plantilla:
   o lista blanca de herramientas públicas (sin Campus) o credencial que no sale del cliente.
3. **PB-3 — Aislamiento multiusuario probado e integrado.** El arnés de `mcp/tests/seguridad`
   fusionado y verde en la cabeza que se publica, incluida la prueba concurrente y la de
   revocación. Sin eso no hay certificación, sólo una demo.
4. **PB-4 — Toda escritura con vista previa.** Cada herramienta que mute Moodle exige
   `preview_*`, token de un solo uso, ligado a parámetros y a cuenta, con prueba. Una
   herramienta nueva sin esa prueba bloquea la publicación.
5. **PB-5 — Contenido remoto como dato.** Todo payload de Moodle marcado como no confiable,
   sin HTML ejecutable, y sin que el servidor actúe sobre el texto recibido.
6. **PB-6 — Sin secretos en respuestas, logs ni disco.** Verificado por prueba, incluidos
   `/healthz`, los errores y la carpeta de caché.
7. **PB-7 — Límites y coste.** Cuota por cuenta **y** límite global para peticiones sin token,
   con `Retry-After`, más un interruptor de apagado. Con el objetivo de 5 EUR/mes, un bucle de
   401 sin límite es una factura, no una molestia.
8. **PB-8 — OAuth honesto.** El metadato del conector no puede insinuar que autoriza el Campus;
   ni textos ni pantallas pueden presentarlo como tal.
9. **PB-9 — Distribución verificable.** Nada de `curl …/main/… | sh` en material publicado:
   versión fijada, hash y firma de los artefactos.
10. **PB-10 — Revocación e incidentes.** Procedimiento probado para revocar un bearer y una
    cuenta, y un registro de auditoría sin datos personales.
11. **PB-11 — Privacidad y normativa.** Qué se recoge (idealmente nada), dónde, durante cuánto
    tiempo, quién responde y cómo se borra; evaluado antes de abrir el endpoint.
12. **PB-12 — Revisión externa.** Una revisión de seguridad independiente sobre la cabeza
    publicada, con el arnés a mano. Este documento es el punto de partida, no el final.

## 8. Límites de la evidencia

- No se ha hablado con el Campus real, ni con una sesión real, ni con MFA real. Todo el
  comportamiento de Moodle en estas pruebas es el de un proveedor sintético que implementa el
  contrato que el motor espera; un Moodle real con plugins distintos puede responder otra cosa.
- No se ha ejecutado en Vercel, Workers ni en un contenedor con varios workers: lo que se
  prueba es un proceso, un `TestClient`, y la concurrencia se ejerce con hilos sobre el mismo
  proceso.
- No se ha probado el navegador de login, la extracción desde Safari ni la app iOS: aquí no
  hay navegador ni dispositivo.
- La inyección de instrucciones se prueba en el servidor (el texto no se ejecuta, se marca y
  se limpia). Lo que el modelo decida hacer con ese texto depende del cliente y de sus
  instrucciones: no es verificable desde este repositorio.
- Las ramas #16–#21 se han revisado por diff, no ejecutando sus suites completas.

## 9. Reproducir la revisión de las ramas

```bash
git diff --stat main...origin/design/mcp-remoto        # #16
git diff ac71691...origin/feat/auth-unificada          # #20, sólo lo que añade la rama
```

Los informes por PR, con gravedad y reproducción, están en
[`docs/REVISION-PR-13-16-21.md`](REVISION-PR-13-16-21.md).
