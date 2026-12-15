# Distribución: qué es una versión y cómo se instala

Este repositorio publica **cuatro paquetes a la vez**, con **una sola versión**:

| Paquete | Qué es | Carpeta |
|---|---|---|
| `campus-usc` | el CLI: `campus` | `.` |
| `campus-usc-core` | el motor que habla con Moodle | `core/` |
| `mcp-usc` | el servidor MCP | `mcp/` |
| `campus-usc-horarios` | el módulo de horario y exámenes | `modulos/horarios/` |

Las cuatro se declaran entre sí con una **versión exacta** (`campus-usc-core==0.11.0`), y una
versión es una **etiqueta** `v<versión>`, un **commit** y un conjunto de **ficheros con su
sha256**. Nada más: no hay ninguna rama en el camino.

```
v0.11.0  →  commit 06cf99c…  →  campus_usc-0.11.0-py3-none-any.whl   sha256 0d37…
                               campus_usc_core-0.11.0-py3-none-any.whl
                               mcp_usc-0.11.0-py3-none-any.whl
                               campus_usc_horarios-0.11.0-py3-none-any.whl
                               (y los cuatro .tar.gz)
                               constraints.txt
                               instalar.py          ← el instalador de esta versión
                               instalar.sh          ← fijado a v0.11.0 y al sha256 de ese instalar.py
                               instalar.ps1         ← lo mismo, para Windows
                               artefactos.json      ← el manifiesto
                               SHA256SUMS           ← lo mismo, para `sha256sum -c`
```


## Por qué no un zip de una rama, ni el de un commit

Antes las cuatro piezas se declaraban por URL al zip del repositorio
(`…/archive/refs/heads/main.zip#subdirectory=core`). Tenía dos problemas, y el segundo es el que
no se arregla reescribiendo el árbol al publicar:

1. **Una rama se mueve.** El mismo wheel instalado en enero y en junio bajaba motores distintos, y
   no había forma de decir de qué fuentes salió un fichero publicado.
2. **El zip de un commit lleva el `pyproject.toml` de ese commit.** El workflow podía reescribir
   las referencias en su copia temporal antes de construir, pero eso no cambia el *archivo de
   fuentes* que GitHub genera después: `archive/<sha>.zip` sigue diciendo `main.zip`. Así que un
   `campus upgrade` que instalase desde un SHA no garantizaba dependencias internas fijas — ni
   siquiera las que el propio workflow había fijado en su copia.

Una versión exacta no tiene ese problema: el wheel dice `==0.11.0` venga de donde venga, y el
`0.11.0` es un fichero concreto con un sha256 concreto. Por eso el árbol **no se reescribe nunca**
al publicar: lo que dice la etiqueta es lo que dice la release, y el zip de fuentes de la etiqueta
es coherente con los wheels.

## Cómo se instala una versión

El instalador (`instalar.py`, arrancado por `instalar.sh` / `instalar.ps1`) hace esto:

1. pregunta a la API de GitHub cuál es la última versión **estable** publicada (las preliminares
   solo se enseñan);
2. descarga su `artefactos.json` y comprueba que el manifiesto y la etiqueta son la misma versión;
3. descarga **solo lo que va a instalar** (el CLI, el motor y, si se piden, el módulo) más
   `constraints.txt`, y **comprueba él mismo cada sha256** antes de instalar nada;
4. guarda esos ficheros ya verificados en `artefactos/<versión>/` (ver *Rollback*);
5. ejecuta:

```sh
uv tool install --reinstall --no-config \
  --constraint <carpeta>/constraints.txt \
  --find-links <carpeta> \
  "campus-usc[horarios,navegador]==0.11.0"
```

`--find-links` es la carpeta con los wheels de la release (`--no-index` no: las dependencias de
fuera siguen viniendo del índice, fijadas por `constraints.txt`). Los extras pedidos viajan en el
requisito, así que **se conservan** tal cual.

### Los hashes: qué verifica uv y qué no

Comprobado a mano con uv 0.13:

* con una URL `https://…/x.whl#sha256=<hash>`, uv **verifica** y rechaza si no coincide;
* con una URL `file:///…/x.whl#sha256=<hash>`, uv **no** verifica: se fía del fichero local.

De ahí que el instalador (y cualquier cosa que descargue artefactos, como `campus upgrade`)
compruebe los sha256 por su cuenta antes de pasarlos a uv. No es una precaución de más: es la
única comprobación que hay en el camino local.

## El instalador también está fijado

Los wheels los comprueba `instalar.py`. Hasta ahora `instalar.py` se descargaba de `main`, así que
la única pieza que nadie verificaba era justo la que decide qué se instala: un cambio en `main`
—o en la caché de `raw.githubusercontent.com`— cambiaba el instalador de todo el mundo sin que
ningún hash lo notara. Los tres ficheros que lo cierran:

| Fichero | Qué es | De dónde sale |
|---|---|---|
| `instalar.py` | el instalador: menú, descarga y comprobación de los sha256 | viaja en la release |
| `instalar.sh` | bootstrap de Mac y Linux | plantilla del repo, rellenada al construir |
| `instalar.ps1` | bootstrap de Windows | plantilla del repo, rellenada al construir |

La plantilla del repositorio lleva dos valores **vacíos**. `ci/distribucion.py` los rellena en la
copia que va al `dist/` de la release: `VERSION` (la de la etiqueta) y `INSTALAR_PY_SHA256` (el
sha256 del `instalar.py` de esa release, calculado del fichero que se acaba de copiar). El
bootstrap hace tres cosas, en este orden:

1. **decide antes de tocar la red.** Sin versión y sin `--desarrollo` no instala nada: dice qué
   enlace tiene que usar. Nunca baja un instalador de una rama «para ver qué hay».
2. **lee el instalador de una etiqueta, no de una rama.** `refs/tags/v0.11.0`: una etiqueta no se
   mueve, y si alguien la moviera, el sha256 deja de coincidir.
3. **comprueba el sha256 antes de ejecutar una sola línea suya.** Con `--desarrollo` no hay hash
   que comprobar, y el bootstrap lo dice en voz alta.

Y como la release **publica su propio instalador**, `ci/distribucion.py verificar` se niega a dar
por buena una carpeta cuya etiqueta no esté fijada en las dos plantillas o cuyo sha256 no sea el
del `instalar.py` que lleva dentro. Es el mismo control que ya se hacía con los wheels, aplicado
a la pieza que los comprueba.

### Canal de desarrollo

Existe y se documenta, pero **se pide**: `… | sh -s -- --desarrollo` (en Windows, el `instalar.ps1`
con el mismo argumento). Instala lo último de `main` —`archive/refs/heads/main.zip` y los `--with`
del motor y el módulo— sabiendo que se mueve y sin hashes. `ci/dependencias_internas.py` comprueba
que una rama solo aparece en la línea `CANAL_DESARROLLO` de los tres ficheros del instalador: si
alguien vuelve a nombrarla en el camino normal, falla.

Antes, «no hay ninguna release publicada» **y** «no puedo preguntar a la API» acababan los dos en
ese canal, sin preguntar. Ahora acaban en un error que dice cómo se pide. Es la misma regla que ya
aplicaba `campus upgrade`, que se negaba a actualizar desde `main`; la asimetría entre los dos
caminos era el agujero.

### Volver a una versión (`--version`)

```sh
curl -LsSf https://github.com/PabloPC05/campus-usc/releases/download/v0.10.0/instalar.sh | sh
```

Se usa el bootstrap **de la versión a la que se vuelve**: es el que viene fijado a sus hashes. Un
bootstrap fijado también acepta `--version 0.10.0` (lee el instalador de su propia etiqueta y le
pide esa otra versión), pero el camino corto y el que se documenta es el enlace de la versión de
destino. Ver abajo qué cubre el rollback.


## Límites de confianza: hash, atestado y firma

Un hash no es una firma, y conviene no confundirlos porque la diferencia decide qué ataca a qué.

| Qué hay | Qué prueba | Qué **no** prueba | Quién podría saltárselo |
|---|---|---|---|
| **sha256 en el manifiesto** y en `SHA256SUMS` | que los bytes que has descargado son los que la release describía | quién los publicó: si alguien puede reescribir la release, reescribe el manifiesto y los ficheros | quien controle la release (cuenta de GitHub, token, una acción comprometida) |
| **sha256 dentro del bootstrap** | que el `instalar.py` que ejecutas es exactamente el que esa etiqueta publicó, sin depender de qué diga hoy la red | nada sobre el origen del bootstrap: si el `.sh` que bajaste ya venía cambiado, el hash que lleva dentro es el suyo | quien pueda cambiar el enlace por el que llegaste al `.sh` (una web, un README, un DNS) |
| **etiqueta inmutable** (`refs/tags/…`) | que el árbol del que salió todo no cambia con el tiempo | que nadie pueda mover o recrear la etiqueta: es una convención de este repositorio, no una cerradura | quien tenga permiso de escritura en el repositorio |
| **build reproducible** (`SOURCE_DATE_EPOCH`) | que quien reconstruya ese commit obtiene **esos** bytes | que el binario publicado se construyera de verdad desde ese commit | nadie, si de verdad se reconstruye y se compara |

Lo que falta, y por qué no está aquí todavía:

* **Atestado de procedencia (Sigstore / `actions/attest-build-provenance`).** Es el mecanismo
  viable en este repositorio: GitHub firma, con una identidad efímera ligada al workflow, qué
  commit y qué workflow produjeron cada fichero, y `gh attestation verify` lo comprueba contra el
  repositorio y el SHA. Cierra el hueco de «quién lo publicó» sin gestionar ninguna clave. **No
  está añadido**: el paso exige fijar la acción por SHA y los permisos `id-token: write` y
  `attestations: write`, y este cambio no se ha podido probar contra GitHub desde aquí. Fijar un
  SHA a ciegas rompería la publicación entera, así que queda como el siguiente paso, no como algo
  que se dé por hecho.
* **Firma con clave propia (minisign / GPG).** Prueba autoría con independencia de GitHub, pero
  añade lo que este proyecto no quiere: una clave que guardar, rotar y publicar, y un paso manual
  en cada release. Sin atestado, la firma solo sería una clave más que verificar por un canal que
  también habría que asegurar.
* **El primer enlace sigue siendo el eslabón débil.** Todo lo anterior protege a partir de un
  `.sh` que ya tienes. Cómo llegaste a él (README, una web, un chat) no lo cubre ningún hash de
  este repositorio, y por eso el enlace que se publica es el de un *asset* de una release y no el
  de una rama: al menos no cambia solo.

## Reproducibilidad y comprobaciones


```sh
python3 ci/distribucion.py version --ref v0.11.0   # ¿una versión, y la etiqueta es esa?
python3 ci/comprobar_dependencias_internas.py      # ¿pines exactos, sin ramas?
python3 ci/comprobar_reproducibilidad.py           # dos builds, los mismos bytes (y el manifiesto)
python3 ci/distribucion.py build --out dist --ref v0.11.0 --commit "$(git rev-parse HEAD)"
python3 ci/distribucion.py verificar --dist dist    # ¿cada byte es el del manifiesto?
python3 ci/probar_instalacion.py                   # instalar en limpio desde esos ficheros
```

* **El manifiesto no lleva fecha.** Versión, etiqueta, commit, extras y el sha256 de cada fichero,
  ordenado: dos builds del mismo commit dan el mismo `artefactos.json`. Eso es lo que permite
  volver a comprobar una release años después.
* **`ci/comprobar_reproducibilidad.py`** construye la release *completa* dos veces
  (`SOURCE_DATE_EPOCH` fijo) y compara los doce ficheros —los ocho de las cuatro piezas,
  `constraints.txt` y el instalador fijado—, manifiesto y `SHA256SUMS` incluidos. Si dos builds
  dieran un `instalar.sh` distinto, el sha256 publicado no diría qué se ejecuta al instalar.

* **`ci/probar_instalacion.py`** construye los cuatro wheels, crea un entorno vacío, instala las
  dependencias de fuera **fijadas** y luego las cuatro piezas con `--no-index --find-links`: si
  algo de dentro viniera de la red, el comando no tendría de dónde. Después comprueba que
  `campus --version` dice la versión, que el extra `horarios` dejó su módulo, que el CLI pide
  `campus-usc-core==<versión>` y que **ningún** `Requires-Dist` de las cuatro apunta a una URL.

Lo que estas pruebas **no** cubren: el backend de construcción (hatchling) cambia de versión solo
si se cambia `constraints.txt`; el navegador incluido (~160 MB, `playwright`) no se descarga en la
prueba de instalación; y una instalación real de `uv tool` en tu equipo no se ejecuta nunca desde
las pruebas (todo va a carpetas temporales; `CAMPUS_ARTEFACTOS` desvía la caché).

## Publicar

```sh
git tag -a v0.11.0 -m "campus 0.11.0"   # la etiqueta es la autorización
git push origin v0.11.0                 # dispara .github/workflows/publicar.yml
```

O a mano, nombrando una etiqueta que ya exista (`workflow_dispatch`). El flujo:

1. hace checkout **del commit etiquetado** (con `workflow_dispatch` también: el `ref` entra como
   dato por el entorno, no interpolado en ningún `sh`);
2. comprueba que la etiqueta existe, que es `v<versión>` y que apunta al commit comprobado, y que
   las cuatro piezas dicen esa versión (`ci/distribucion.py version`);
3. comprueba los pines internos (`ci/comprobar_dependencias_internas.py`);
4. pasa las tres suites y la reproducibilidad;
5. construye **todo en `dist/` de la raíz** (`ci/distribucion.py build`), sin mover nunca el
   `dist/` de un paquete sobre sí mismo, y escribe el **instalador fijado** a esta etiqueta y al
   sha256 de su `instalar.py`;
6. verifica los hashes —y que el instalador publicado está de verdad fijado a la etiqueta— y **se
   instala a sí misma** desde esos ficheros en un entorno limpio;
7. crea la release con los doce ficheros, el manifiesto, los hashes y las notas. Las notas llevan
   el enlace fijado para instalar esa versión, que es el que se le da a un alumno.


El flujo **no crea etiquetas**, no mueve ninguna y no re-sube ficheros a una release existente.

## Rollback honesto

Lo que el rollback **hace**: instalar otra versión publicada, con sus ficheros y sus hashes, con el
bootstrap de esa versión (el que viene fijado a ella). Funciona sin red para las cuatro piezas si
conservas `artefactos/<versión>/` (el instalador las deja ahí, y `campus modulos` imprime el
comando que las usa); con red, las vuelve a descargar y las verifica igual.


Lo que el rollback **no** hace, y conviene saber:

* **No revierte datos.** La sesión, la caché y la configuración viven fuera del paquete. Una
  versión nueva puede haber escrito caché con un formato que la vieja no sepa leer: se pierde
  caché (se vuelve a pedir), nunca credenciales. `campus salir` antes de bajar de versión deja el
  equipo limpio.
* **No toca `mcp-usc`.** Su entorno tiene su propia copia del motor, así que después de cambiar el
  CLI pueden convivir dos versiones del motor hasta que actualices también el servidor.
* **No arregla una versión mala.** Si `v0.11.0` sale rota, se publica `v0.11.1`; no se mueve la
  etiqueta, no se re-sube un asset y no se borra la release. Cualquier otra cosa rompería los
  hashes que ya están escritos por ahí.
* **La inmutabilidad es una convención, no una cerradura.** Nada impide técnicamente borrar y
  recrear una release con otros bytes; lo que lo hace detectable es que el manifiesto dice qué
  sha256 tenía cada fichero, y el instalador se niega a instalar si no coinciden.
* **El índice sigue participando.** `constraints.txt` fija las versiones de fuera, pero si el
  índice está comprometido la garantía es la de unos pins exactos, no la de una instalación sin
  red.

## Relación con `campus upgrade` (PR #11, `50a55bd`, adaptado en #13)

En esta rama `campus upgrade` **ya instala con este modelo**: lo que sigue es el diagnóstico que se
hizo al separar la distribución del comando, y debajo, el estado de cada punto. El contrato que
necesitaba está en `src/campus_usc/artefactos.py` (leer y validar el manifiesto, sacar el requisito
exacto, comprobar bytes y construir el argv de uv) y en el manifiesto que produce la release.

Lo que `50a55bd` ya hace bien: no instala desde una rama; resuelve la etiqueta a un commit y exige
40 hex; valida el origen de la API; un 404 es un estado, no un error; `subprocess` con lista de
argumentos y `shell=False`.

Lo que **se rompe** con este modelo, por orden de gravedad:

1. **El target.** `target()` devuelve `…/archive/<sha>.zip`. Ese zip lleva el `pyproject.toml` de
   su commit, que ahora pide `campus-usc-core==0.11.0`: no está en PyPI ni en ningún `-f`, así que
   uv no resuelve y `campus upgrade` acaba siempre en «No se pudo actualizar».
2. **El argv.** `[uv, tool, install, --reinstall, --quiet, target]`: sin `--constraint` y sin
   `--find-links`, las de fuera se resuelven a lo que diga el índice el día de la actualización, y
   las de dentro no existen. Además `--reinstall` reconstruye el entorno con los extras adivinados
   por `find_spec`: un paquete añadido con `--with` desaparece sin avisar.
3. **Nadie comprueba bytes.** No hay sha256 en ningún punto; el zip de un commit lo genera GitHub
   bajo demanda y no es un artefacto byte-estable, así que ni el camino de 40 hex es comprobable
   después.
4. **El plan no mira los assets.** `Plan.installs` exige release + commit, no «manifiesto completo
   y hashes verificados»: una release a la que le falte un wheel es «instalable».
5. **`piezas_mutables` se calla justo cuando debería hablar.** Solo marca `refs/heads/`; una
   referencia a una etiqueta (`archive/v0.11.0.zip`) se puede re-apuntar y no se marca. Con este
   modelo debe marcar *cualquier* `…/archive/<ref>` y, además, avisar si las cuatro piezas
   instaladas no comparten versión (`importlib.metadata.version` de cada una).
6. **El rollback no funciona.** Adivina `v<versión>` y propone un target por etiqueta, justo lo
   que el resto del módulo se niega a ejecutar.

Adaptación, en este orden (sin tocar este repositorio):

1. **El target es una versión, no un zip.** `target(version, extras)` →
   `f"campus-usc[{','.join(extras)}]=={version}"`. La guardia de `command()` deja de mirar 40 hex y
   pasa a exigir `^==\d+\.\d+\.\d+$`.
2. **Leer el manifiesto con `artefactos`.** Tras resolver la etiqueta a un commit, descargar el
   asset `artefactos.json` de esa release y validarlo con `artefactos.leer(...)`; comprobar que
   `manifiesto["commit"]` es el commit que resolvió la etiqueta (eso cierra el hueco de una
   etiqueta re-apuntada) y que `manifiesto["version"]` es la del tag.
3. **Verificar antes de instalar.** Descargar los cuatro wheels y `constraints.txt` a una carpeta
   temporal, comprobar cada `sha256` contra el manifiesto *y* contra `SHA256SUMS`, y borrar todo si
   algo no coincide. Nunca pasar a uv una ruta sin verificar.
4. **Instalar con el argv del contrato:** `artefactos.argv(uv, version, extras, carpeta_=carpeta)`,
   que ya pone `--no-config`, `--constraint`, `--find-links` y el requisito exacto. Los extras se
   conservan porque van en el requisito.
5. **`Plan` gana `version` y `commit`, y `installs` exige manifiesto completo** (los cuatro wheels y
   `constraints.txt` presentes y verificados, `requires_python` satisfecho).
6. **Después de instalar, releer** `importlib.metadata.version` de las cuatro piezas en el entorno
   nuevo (subproceso con su python) antes de decir «actualizado»; y guardar un recibo (versión,
   extras, commit, hashes) para no adivinar los extras con `find_spec` la próxima vez.
7. **Rollback:** la versión anterior desde su manifiesto (`--version`), y si no hay artefactos
   guardados, decirlo y dar el comando en texto. Un `TimeoutExpired` no es «no he cambiado nada»:
   el entorno pudo quedar a medias, y eso se dice.

### Estado en la integración (#13)

Hecho: el target es la versión exacta (1), el manifiesto se lee y se ata al commit de la etiqueta
(2), los ficheros se verifican **contra el manifiesto y contra `SHA256SUMS`** antes de instalar y se
guardan ya comprobados en `artefactos/<versión>` (3), el argv sale de `artefactos.argv` y conserva
los extras (4), `Plan.installs` exige manifiesto completo, `SHA256SUMS` coherente y `requires_python`
satisfecho (5) y el rollback reinstala esos ficheros sin red o dice que no puede, con `TimeoutExpired`
contado como «el entorno pudo quedar a medias» (6 y 7).

Pendiente: el **recibo** de la instalación (punto 6 de la lista): tras instalar no se releen las
cuatro versiones del entorno nuevo con su python ni se guarda un recibo, así que los extras se
siguen adivinando con `find_spec`. Y el índice sigue participando para el mundo de fuera: la
garantía es la de `constraints.txt`, no la de una instalación sin red.

Pruebas que habría que cambiar en `tests/test_upgrade.py`: el argv esperado (con `-c`/`-f` y
`==versión`, sin `archive/`), `test_only_a_commit_is_ever_executed` →
`test_only_a_published_version_is_ever_executed`, y el fixture `uv`, que hoy monkeypatchea
`extras_installed`/`mutable_dependencies` y deja sin cubrir la lógica real. Añadir: hash malo → uv
no se ejecuta; manifiesto al que le falta un wheel → no se instala; manifiesto con otro commit que
el de la etiqueta → no se instala; wheel que pide otro motor → se rechaza; el argv lleva
`--constraint` y `--find-links`; una etiqueta re-apuntada se detecta; las cuatro piezas tienen que
compartir versión; el rollback usa el manifiesto anterior o dice que no puede.

## Cómo encaja todo

```
pyproject.toml (==0.11.0)   ci/distribucion.py  ──build──▶  dist/ (wheels, sdists,
        │                          │                        constraints, instalar.py,
        │                          │                        instalar.sh/ps1 fijados,
        │                          │                        artefactos.json, SHA256SUMS, NOTAS.md)
        │                          ▼
        │                   publicar.yml ──▶ release de GitHub (assets que no cambian solos)
        │
   artefactos.py ◀── instalar.py (descarga + verifica + uv tool install -f -c)
        ▲                    ▲
        │                    └── instalar.sh / instalar.ps1: etiqueta + sha256 del instalar.py
        │                        (una rama solo con --desarrollo)
   campus modulos (imprime el comando exacto)
   campus upgrade  (PR #11: mismo manifiesto, mismo argv)
```

