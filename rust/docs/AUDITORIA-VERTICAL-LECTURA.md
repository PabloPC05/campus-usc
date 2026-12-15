# Auditoría del corte vertical de lectura (2025/2026)

Tercera pasada del agente de validación. Este documento recoge **lo que se ejecutó en este equipo**
y lo que no se pudo ejecutar; la sección 7 dice qué quedó sin mirar y por qué. No hay ninguna
lectura contra el Campus real en este informe, y no la autoriza: la fase se queda pendiente por dos
bloqueos de código, no por falta de permiso.

## 0. Objeto, commit y entorno

| Dato | Valor |
| --- | --- |
| Rama | `rust/vertical-audit` (worktree aislado) |
| Base | `origin/integration/rust-final` @ `d34b5996d6e1398060ed9ca70edf9646bfe258af` (#70) |
| `git rev-parse HEAD` al empezar | `d34b5996d6e1398060ed9ca70edf9646bfe258af` |
| Oráculo de referencia | Python #34, `d2c58673ff52d3220eea55080fd35714eb9e3cab` |
| Revisiones reutilizadas | #68 `0a342d4`, #69 `175ebb6`, #67 `5c6be83` (correo, fuera de esta fase), #65 `4eac856` |
| Sistema | macOS, `aarch64-apple-darwin` |
| `cargo` / `rustc` | 1.100.1 / 1.100.1 |
| `python3` del oráculo | 3.14.9 en `venv` desechable, con `constraints.txt` |

`integration/rust-vertical` **no existe todavía** (`git branch -r` no la lista). Por eso este
informe audita la base integrada y añade pruebas independientes; no dice haber auditado una vertical
que no está. Cuando la rama exista, estas pruebas se corren contra ella sin cambios: solo miran
contratos públicos (`Registro`, `Contexto`, `Alcance`, `TransporteCampus`).

## 1. Qué promete el corte vertical, y qué hay de verdad

La promesa, escrita en `docs/VALIDACION.md` § «Una lectura, paso a paso», es esta: la guarda de
alcance se aplica **sola al invocar**, antes de que la petición llegue al transporte, y un curso que
no está declarado no se consulta ni para comprobar si existe.

Lo que hay en `d34b5996`:

| Pieza | Dónde | Estado |
| --- | --- | --- |
| Lista de cursos autorizados, con tope de curso académico | `campus-core/src/alcance.rs` | implementada y probada |
| Decisión por llamada (curso obligatorio salvo en 10 herramientas) | `campus-protocol/src/alcance.rs` | implementada y probada |
| Aplicación de la guarda dentro del registro | `campus-protocol/src/registro.rs:215` | implementada, pero solo si el contexto lleva alcance |
| Transporte real con sesión | `campus-auth/src/{sesion,http}` | existe en el crate |
| Transporte que usa el binario | `campus-cli/src/acceso.rs:48` | **solo** `Sintetico` o `SinCredencial` |
| Lectura con contenido de una asignatura | `list_course_contents` | despachada, sin datos sintéticos que la sirvan |

Las dos últimas filas son el corte: la guarda está escrita y probada, y no hay camino que la
encienda con un transporte real.

## 2. Comandos ejecutados

Todos desde `rust/`. La columna «salida» es el código de salida del proceso.

| # | Comando | Salida | Resultado |
| --- | --- | --- | --- |
| 1 | `cargo fmt --all --check` | 0 | sin diferencias |
| 2 | `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 | 0 avisos |
| 3 | `cargo test --workspace --locked --no-fail-fast` | 0 | ver §3 |
| 4 | `cargo test -p campus-protocol --locked --test vertical_lectura` | 0 | 7 verdes |
| 5 | `cargo test -p campus-auth --locked --test llavero_sin_contacto --test sin_llavero_real` | 0 | 4 verdes |
| 6 | `python -m arnes.lanzador` + `campus-mcp-rs` (comparación sintética) | 0 | ver §5 |

Las suites 4 y 5 son nuevas y están en el árbol de esta rama; la 6 usó el arnés de
`benchmarks/rust_parity` sin modificarlo.

## 3. Recuento y estabilidad

`cargo test --workspace --locked` termina en verde con las dos suites nuevas incluidas. Medido con
`grep "^test result" | awk '{p+=$4; f+=$6; i+=$8}'` sobre la salida completa:

| Concepto | Valor |
| --- | --- |
| Pruebas pasadas en el workspace | **979** |
| Pruebas fallidas | **0** |
| Ignoradas (`#[ignore]`, no usadas por estas suites) | 5 |
| Bloques de `test result` (un binario o doc-tests cada uno) | 83 |
| Suite nueva `vertical_lectura` | 7 |
| Suite nueva `llavero_sin_contacto` | 2 |

La prueba sensible al tiempo (`campus-auth/tests/flujo.rs`, 27 pruebas) tarda ~10,05 s, igual que
en la auditoría de #68: no hay intermitencia nueva.

## 4. Hallazgos

### B-1 · bloqueante · La guarda de alcance no está enchufada en la puerta de producción

`campus-protocol/src/despacho.rs:126-137` monta el contexto con `alcance: None` (línea 134). Esa
función es la que usan el servidor MCP (`campus-cli/src/servidor.rs`) y `campus-mcp-rs call`
(`campus-cli/src/ordenes.rs`). `Registro::invocar` solo comprueba el alcance cuando es `Some`
(`registro.rs:215`).

Consecuencia: **ninguna ruta del binario aplica la allowlist antes de red**. `grep -rn "alcance:
Some" rust/crates` no devuelve una sola aparición en `src/`; solo en pruebas y en
`ordenes.rs:255` (`resumir_alcance`), que **imprime** la autorización y no la impone.

Evidencia ejecutable: `crates/campus-protocol/tests/vertical_lectura.rs`,
`el_despacho_publico_no_aplica_la_guarda`. Con un transporte espía, `invocar` deja pasar
`list_course_contents` con `course_id: 92001` —el curso en marcha— y la petición llega al
transporte. La prueba está escrita al revés a propósito: el día que la guarda se enchufe, fallará y
obligará a invertirla y a quitar este hallazgo.

Arreglo propuesto (mínimo, no hecho aquí porque cambia el comportamiento del binario): que
`despacho::invocar` reciba el `Alcance` ya cargado —o que `ServidorCampus::nuevo` lo lea de una ruta
de configuración explícita— y lo ponga en el contexto. Sin eso, la lectura real no se autoriza.

### B-2 · bloqueante · El binario no tiene transporte real

`campus-cli/src/acceso.rs:48-62`: `transporte()` devuelve `Sintetico` si `CAMPUS_USC_RS_FIXTURES`
está puesto y `SinCredencial` en cualquier otro caso. `SinCredencial` responde `SinSesion` a todo.
No hay rama que construya el transporte HTTP con sesión que sí existe en `campus-auth`, ni orden de
acceso que lo monte. `campus-cli/src/sesion.rs` solo lee `USC_MOODLE_TOKEN` como estado sintético.

Es un fallo cerrado, que es la decisión de diseño correcta para el piloto, pero significa que
**hoy no existe una lectura real posible ni con autorización firmada**. Es el motivo por el que este
informe no pide credenciales.

### B-3 · alto · El corte no es comparable de extremo a extremo en modo sintético

El transporte `Sintetico` conoce seis funciones (`campus-auth/src/sintetico.rs:18-24`) y
`core_course_get_contents` no está entre ellas. Medido en §5: la misma consulta de contenido
devuelve objeto paginado en el oráculo y `error_herramienta` («La función de Moodle
core_course_get_contents no está disponible») en el binario.

No es una diferencia de contrato: es que el lado Rust no tiene datos con los que contestar. La
paridad del corte vertical, por tanto, **no se puede medir todavía** contra el oráculo; lo que se
mide es la paridad del piloto de cuatro herramientas, que sí coincide.

### B-4 · alto · El Campus sintético del oráculo no modela «curso desconocido»

`benchmarks/rust_parity/arnes/upstream.py:186-195` enruta por función: no mira el `course_id`. Por
eso el oráculo contesta **ok** para `course_id: 99001`, un identificador que no existe. La paridad
del caso «ID desconocido» no se puede medir contra el oráculo sintético; se mide con espía, que es
lo que hacen las pruebas nuevas. Anotarlo importa porque un verde del arnés en ese caso no
significaría nada.

Detalle relacionado, para el integrador: las asignaturas del fixture de referencia
(`fixtures/sesion_ada.json`) llevan `[2026/2027]` en el nombre. Es un fixture y no describe a nadie,
pero recuerda que el material de referencia está modelado sobre el curso en marcha, justo el que la
vertical debe rechazar.

### H-3 · medio · La guarda del llavero cubre `tests/` y no los módulos de prueba de `src/`

`campus-auth/tests/sin_llavero_real.rs` recorre `crates/*/tests` y falla si aparece
`LlaveroSistema::nuevo()` o `Almacen::desde_entorno()`. Su comentario dice que no mira `src/`
«donde el adaptador nativo tiene que existir para el binario». Correcto para producción, pero hay
**74** ficheros con un módulo `#[cfg(test)]` dentro de `src/`, y esos también son pruebas.

Estado real, verificado: **ninguno de los módulos `#[cfg(test)]` de esos 74 ficheros** construye el
llavero nativo. Dicho con precisión, porque el matiz importa: un `grep` sobre `src/` **entero** sí
devuelve dos apariciones, `almacen.rs:425` y `sesion.rs:743`, y las dos son producción legítima
dentro de `desde_entorno()`. Lo que no hay es ninguna dentro de un módulo de prueba. No hay
incidente; hay un hueco de cobertura. Se cierra con
`crates/campus-auth/tests/llavero_sin_contacto.rs`, que escanea solo las líneas posteriores a la
primera marca `#[cfg(test)]` de cada fichero y no construye, lee ni escribe nada del llavero.

Ese escaneo es **detección, no prevención**: cada fichero de `tests/` es un binario distinto y
`cargo test` los corre en paralelo, así que el escaneo denuncia en la misma tanda pero no impide que
otra prueba construya el llavero. La prevención es `LlaveroSistema::nuevo_de_prueba()`, que devuelve
`None` con backend nativo; esto solo cierra el hueco de que nadie la usara.

### H-4 · bajo · `Almacen::con_llavero` hereda el entorno en vez de sustituirlo

`almacen.rs:434-438`: `con_llavero(llavero)` construye el almacén con `..Self::desde_entorno()`, así
que toma la política y la ruta del fichero privado **del entorno de quien ejecuta la prueba**, y
construye un `LlaveroSistema::nuevo()` que después descarta.

No hay acceso al almacén: `LlaveroSistema` solo guarda un enum y no llama a `keyring` hasta
`leer`/`escribir`/`borrar`. Lo que hay es una prueba que depende del entorno en vez de un directorio
temporal, y la guarda de #68 no lo ve porque `con_llavero` no está en su lista. La usa
`tests/almacen.rs:588` y no escribe nada (lo comprueba con una aserción propia). Propuesta: construir
el almacén desde una ruta y una política explícitas, sin `desde_entorno` dentro de `con_llavero`.

### H-5 · informativo · La regla de dependencias de la distribución no es la misma que la del CI

#69 (`175ebb6`) dice en su mensaje que las dos reglas «son la misma línea por línea» y que «se exige
`keyring` con el backend de cada destino». En el árbol final no es así:

| Comprobación | `rust.yml:131-183` | `rust-dist.yml:287-305` |
| --- | --- | --- |
| Prohíbe la pila TLS del sistema | sí | sí |
| Permite `security-framework` solo en macOS | sí | sí |
| Exige `reqwest`, `rustls` | sí | sí |
| Exige `webpki-roots` | sí | **no** |
| Exige `keyring` y el backend de cada destino | sí | **no** |

No afloja nada de seguridad en ejecución —es una comprobación de árbol—, pero el artefacto que se
distribuye puede perder el llavero y seguir compilando, que es exactamente lo que el mensaje de #69
quería impedir. Arreglo: una sola definición de la lista, o copiar el bloque de `rust.yml` en
`rust-dist.yml`.

## 5. Paridad sintética medida, solo del corte comparable

Misma forma de consulta a los dos lados: el oráculo con el Moodle sintético del arnés en
`127.0.0.1` y su transporte redirigido; el binario con sus fixtures compiladas. **Nada sale de la
máquina**: el Campus sintético recibió 4 peticiones, todas de las funciones
`core_course_get_contents`, `core_course_get_enrolled_courses_by_timeline_classification` y
`core_webservice_get_site_info`. Ningún contacto con la USC.

| Consulta | Python (#34) | Rust (`d34b5996`) | Veredicto |
| --- | --- | --- | --- |
| `list_courses {}` | objeto, 9 claves, 5 bloques, 3,5 ms | objeto, **las mismas 9 claves**, 3 bloques, 1,4 ms | **igual en forma** |
| `auth_status {}` | objeto, 5 claves, 1,3 ms | objeto, **las mismas 5 claves**, 0,3 ms | **igual en forma** |
| `list_course_contents {"course_id": <conocido>}` | objeto paginado (11 claves), 1,4 ms | `error_herramienta`, 0,2 ms | **no medible** (B-3) |
| `list_course_contents {"course_id": 99001}` | **ok** (el fixture no mira el id) | `error_herramienta`, 0,1 ms | **no medible** (B-4) |

Los tiempos son de la primera llamada de cada lado en esta máquina; sirven para decir que el corte
comparable no tiene un problema de latencia, no como medida de rendimiento. El número de bloques de
`list_courses` difiere (5 y 3) porque cada Campus sintético tiene un número distinto de asignaturas:
es dato de fixture, no contrato.

**Lo que no se usa como medida**: las 167 diferencias del arnés completo contra un servidor de 100
herramientas. Ese número mide la migración entera, no esta consulta, y presentarlo aquí sería
inflar el informe con fallos que no son de este corte.

## 6. Revisión del cambio de #69 en el llavero (solo código)

`175ebb6` toca un solo fichero, `.github/workflows/rust-dist.yml`, y no toca código de producto:
cambia la regla de árbol de dependencias para permitir `security-framework` en macOS y exigir el
backend del llavero por destino. Revisado como texto:

- no añade ni quita lecturas, escrituras o borrados del llavero;
- no relaja ninguna política en tiempo de ejecución;
- no toca pruebas ni fixtures;
- la discrepancia con `rust.yml` es la de H-5.

`d34b599` (#70) toca además `campus-ui-desktop` (modo cerrado por defecto) y añade `libdbus-1-dev`
al CI de Linux. Revisado igual: es CI y arranque de la ventana, sin acceso al llavero.

No se ha inspeccionado, listado, leído, restaurado ni probado ninguna entrada del llavero personal.
Toda la evidencia de aislamiento es estática (escaneo de fuentes) o en memoria
(`LlaveroMemoria`, `MockCredential`), como exige la fase.

## 7. Lo que **no** se ha probado, y por qué

- **No hay lectura real.** B-1 y B-2 lo impiden: sin guarda enchufada y sin transporte real, una
  lectura autorizada no existe como camino de código. No es un problema de permiso.
- **No hay paridad de `list_course_contents`.** El lado Rust no tiene datos sintéticos para esa
  función (B-3).
- **No hay paridad de «curso desconocido» contra el oráculo.** Su fixture enruta por función (B-4).
- **No se ha auditado `integration/rust-vertical`.** La rama no existe todavía.
- **No se ha probado el correo** (#67): fuera de esta fase por decisión de Pablo.
- **No se ha medido rendimiento del corte real.** No hay corte real que medir; solo el sintético de
  §5.

## 8. Preflight pendiente: qué tiene que hacer Pablo

Nada de esto se pide por chat y nada de esto incluye secretos. En orden:

1. **Decidir B-1 y B-2**: si la vertical se quiere viva este curso, alguien tiene que enchufar el
   alcance en `despacho::invocar` y montar el transporte con sesión. Sin eso, los pasos 2 y 3 no
   sirven de nada.
2. **Iniciar sesión él mismo**, por la vía oficial del producto, cuando el paso 1 esté hecho. No se
   piden contraseñas, tokens, cookies ni códigos por chat, y el agente no los va a leer de ningún
   navegador ni llavero.
3. **Facilitar el identificador de UNA asignatura de 2025/2026** y su nombre, ya verificados por él.
   Con eso se escribe la allowlist (`curso_maximo_autorizado` en `2025/2026`). No se buscan
   matrículas ni se listan cursos para averiguarlo.
4. **Aprobar el acceso** a esa asignatura, una vez, para una lectura.

Con eso, la primera lectura real sería: preflight sin efecto, comprobación del año observado con
`Alcance::comprobar_curso_academico`, y una sola lectura de contenido. Nada de entregas, mensajes,
foros, cuestionarios, finalizaciones ni calendario: los permisos históricos de escritura no se usan
en esta fase.

## 9. Lista de comprobación para el integrador

- [ ] `cargo fmt --all --check` en verde.
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` sin avisos.
- [ ] `cargo test --workspace --locked` en verde, incluidas `vertical_lectura` (7) y
      `llavero_sin_contacto` (2).
- [ ] Sin dependencias nuevas: las dos suites usan lo que ya estaba (`campus-auth`, `campus-core`,
      `campus-protocol`, `serde_json`).
- [ ] Sin `unsafe` añadido.
- [ ] La guarda de #68 sigue intacta: `sin_llavero_real` pasa con las dos pruebas nuevas en el árbol.
- [ ] Decidir B-1 y B-2 antes de anunciar la vertical como disponible.
- [ ] Si B-1 se arregla, invertir `el_despacho_publico_no_aplica_la_guarda` y borrar ese hallazgo.
- [ ] H-5: unificar la regla de dependencias entre `rust.yml` y `rust-dist.yml`.
