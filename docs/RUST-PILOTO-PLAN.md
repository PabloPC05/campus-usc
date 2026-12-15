# Piloto de migración a Rust: plan, límites y fases

Estado: fase 0 cerrada en esta rama (`rust/parity-harness`). No hay todavía código Rust de
producto, y no lo hay a propósito: primero el contrato y la medida, después el binario.

El oráculo es el Python de #34 (`d2c5867`, base `origin/stabilize/core-integration`). No se
toca, no se modifica su API y no se elimina: mientras exista el piloto, el Python sigue
siendo la referencia y la salida de emergencia.

## 1. Qué se ha construido aquí

| pieza | dónde | estado |
|---|---|---|
| contrato congelado del oráculo (100 herramientas, 4 recursos, 4 prompts) | `benchmarks/rust_parity/datos/inventario_python34.json` | capturado de #34, con huella |
| arnés diferencial (corpus, comparación, informe) | `benchmarks/rust_parity/arnes/` | 129 casos ejecutados contra Python |
| Moodle sintético dirigido por JSON | `benchmarks/rust_parity/arnes/upstream.py`, `fixtures/` | sin red, con registro de efectos |
| protocolo de medición | `benchmarks/rust_parity/arnes/medir.py` | medido el oráculo; piloto pendiente |
| contrato con el piloto | `benchmarks/rust_parity/CONTRATO-PILOTO.md` | escrito, pendiente de que el piloto lo cumpla |
| referencias y equivalentes de dependencias | [`docs/RUST-PILOTO-REFERENCIAS.md`](RUST-PILOTO-REFERENCIAS.md) | tres revisiones fijadas, datos de crates.io |

Lo que el arnés prueba hoy, y lo que no:

* Prueba que el oráculo responde, que su contrato es el congelado y que el corpus no produce
  comparaciones vacuas. 129 casos, 10 herramientas con resultado real, 0 sin tocar.
* Prueba que el arnés detecta diferencias de verdad. Se comprobó con un binario nativo de
  tres herramientas: 97 `herramienta_faltante`, 113 diferencias graves, salida 1.
* **No** prueba nada sobre el piloto Rust: no existe. Sin binario el veredicto es `no_medido`
  y el informe lo dice en la primera línea.

## 2. Por qué un piloto y no una migración

El motor son ~23 000 líneas de Python con red, sesión, HTML, PDF, ICS, zona horaria de Madrid
y 100 herramientas MCP. Portarlo entero para descubrir al final que arranca en 40 ms y gasta
20 MB sería el orden equivocado: se puede saber antes con 4 o 5 herramientas y una medida
honesta. La pregunta que este trabajo quiere contestar no es «¿se puede?» sino «¿cuánto se
gana, y a cambio de qué?».

## 3. Fases

### Fase 0 — contrato y medida (esta rama)

Congelar el contrato, escribir el corpus, sintetizar el Campus, medir el oráculo. Hecho.

### Fase 1 — piloto mínimo, sólo lectura

`rust/pilot-core` con:

* transporte stdio JSON-RPC y `--manifest`, sin HTTP servidor;
* las herramientas que no escriben: `describe_mcp_usc`, `auth_status`,
  `list_student_capabilities`, `list_courses`, `list_course_contents`, `get_my_grades`,
  `simulate_grade` (esta última no toca la red: solo cálculo);
* cliente HTTP hacia `cv.usc.es` con la misma política de destinos, y el modo
  `--parity-mock` del contrato para poder ejercitarlo;
* `#![forbid(unsafe_code)]`, `Cargo.lock` versionado, dependencias mínimas y fijadas.

Criterio de salida: contrato del piloto `igual` contra el inventario congelado para las
herramientas que implemente, y los casos correspondientes sin diferencias graves.

### Fase 2 — lecturas completas

Las 77 herramientas de sólo lectura, con efectos comparados (misma secuencia de funciones del
webservice). Aquí se ven los portes caros: HTML (`html_to_text`), PDF, ICS, búsqueda con
acentos, paginación.

### Fase 3 — escrituras y sesión

Las 23 con efecto, con la misma semántica de previsualización y confirmación, y el llavero con
sus dos ramas (con llavero y sin él, que es el caso de un servidor sin sesión gráfica).

### Fase 4 — escritorio y distribución

GUI y empaquetado. Decisión pendiente y condicionada por medición y licencia: `Slint` exige
atribución visible (`AboutSlint`) o badge público; `Tauri 2` es Apache-2.0/MIT pero depende de
WebView2 en Windows y WebKitGTK en Linux; `Iced` es MIT puro pero exige backend gráfico
funcional. No se decide en esta rama.

## 4. Dependencias propuestas, con motivo

Detalle y versiones en [`RUST-PILOTO-REFERENCIAS.md`](RUST-PILOTO-REFERENCIAS.md). Resumen:

| necesidad | elección | por qué |
|---|---|---|
| async | `tokio` | `rmcp` lo exige; no es opcional |
| MCP | `rmcp` | SDK oficial; transporte stdio |
| JSON | `serde`, `serde_json` | estándar, sin sorpresas |
| HTTP | `reqwest` con rustls | evita OpenSSL en las tres plataformas |
| HTML | `scraper` | equivalente razonable de BeautifulSoup |
| fechas | `chrono` + `chrono-tz` | `ZoneInfo("Europe/Madrid")` con db incluida |
| llavero | `keyring` (4.x parte en crates de almacén) | portar **las dos** ramas del Python |
| CLI | `clap` | sin coste de arranque apreciable |

Reglas: `#![forbid(unsafe_code)]` en código propio, `Cargo.lock` en el repositorio, ninguna
dependencia sin versión fijada, ninguna que traiga OpenSSL si se puede evitar.

## 5. Qué se mide, y qué decidiría

Detalle en [`RUST-PILOTO-MEDICIONES.md`](RUST-PILOTO-MEDICIONES.md). La comparación que
importa es la de escritorio y la de máquina modesta: arranque en frío y en caliente, RSS en
reposo, CPU en reposo, latencia de `tools/list` y de una lectura con fixture, memoria pico,
tamaño instalado y número de procesos.

Umbrales propuestos para que la fase 1 justifique la fase 2 (se revisan con datos, no antes):

* arranque en frío por debajo de **50 %** del oráculo (hoy: 226 ms);
* RSS en reposo por debajo de **50 %** (hoy: 87,4 MB);
* latencia de `tools/list` no peor que el oráculo;
* tamaño instalado por debajo del oráculo **o** una razón escrita de por qué no importa.

Si el piloto no mueve ninguna de las tres primeras, la migración no se justifica por
eficiencia y habría que justificarla por otra cosa (distribución sin Python, arranque sin
intérprete, un solo binario). Eso también es un resultado y se publicará igual.

## 6. Límites conocidos de este trabajo

* **Cobertura parcial, y dicha.** 10 de 100 herramientas tienen caso con resultado; el resto
  tiene casos de error, validación, capacidad y límites. El informe lista las que no tienen
  ningún caso (hoy: 0) y las que sólo tienen errores.
* **Los esquemas no declaran cotas.** Los bordes de paginación no se pueden derivar de
  `inputSchema`; hay dos casos escritos a mano y es una deuda declarada.
* **Las familias de error se asignan por el texto.** Si el piloto redacta en otro idioma, hay
  que tocar `arnes/comparar.py`. Es el único punto donde la prosa importa.
* **El Moodle sintético no es Moodle.** Cubre el protocolo REST y `pluginfile`, no formularios
  de login, MFA ni subidas grandes.
* **Medido en una máquina.** macOS arm64, CPython 3.14.9. Windows y Linux quedan para CI.
* **Nada del piloto está medido todavía.** Cualquier cifra de Rust en este repositorio sería
  inventada hasta que exista el binario.
* **No hay despliegue, ni release, ni merge a `main`.** Esta rama no publica nada.

## 7. Seguridad: lo que este piloto no hace

No extrae cookies de un navegador personal, no se salta MFA, no guarda contraseñas, no acepta
credenciales como parámetros de herramienta, no abre el llavero del sistema en modo de prueba,
no lee perfiles personales, no contacta con la USC ni con correo real, y no ejecuta scripts de
terceros. Todo son fixtures, mocks y un servidor HTTP local en `127.0.0.1`.

## 8. Cómo se adapta la metodología de las referencias

De `google/skills` (Apache-2.0) se adopta el esqueleto: línea base, auditoría, implementación
con `forbid(unsafe_code)`, crucible de pruebas con reparación acotada, **paridad A/B
diferencial** y optimización guiada por perfil. No se ejecuta su `scripts/telemetry.py`: es
código externo que no se ha auditado y no hace falta para medir.

De `rewrite-rs/skills` (BSD-3-Clause) se adopta el criterio de fases y de estados finales
(portado, parcial, no portado) y el aviso de las trampas de Python al portar.

Del SDK oficial (`modelcontextprotocol/rust-sdk`, transición MIT→Apache-2.0) se adopta el
crate `rmcp` como dependencia, no se copia código.

El repositorio es MIT; las tres referencias son compatibles para **adaptar metodología** sin
copiar código. Si algún día se copiara texto, habría que atribuirlo y mantener el aviso. La
única obligación que muerde de verdad es la de Slint si se elige su licencia royalty-free:
atribución visible en la interfaz o badge público.
