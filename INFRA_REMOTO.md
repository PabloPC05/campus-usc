# Infraestructura del gateway remoto: qué corre, dónde, con qué límites y cuánto cuesta

Fase 7 de `ROADMAP.md`, consolidada sobre el **gateway único del PR #35** (`campus_usc_remote`)
y no sobre el servidor con motor del PR #27. Esto reúne la parte de infraestructura y coste del
PR #27 (commit `866c03e`), corrige los tres defectos que la auditoría del PR #32 (informe en
`INFORME-AUDITORIA-REMOTA.md`, commit `84bab02`) encontró en ella —D-01 y D-02 en el modelo de
coste (§6, §7, §9.2) y D-03 en la afirmación sobre la sesión Moodle (§8.5)— y ajusta el resto a
lo que el diseño de #35 sí es:

- un servidor MCP Streamable HTTP servido por ASGI (`campus_usc_remote.app`), con OAuth propio,
  `/mcp`, `/humano/*` y `/healthz`;
- identidad por `(proveedor, principal)`, y **ningún modo motor**: un host con credenciales del
  Campus no arranca (`config.reject_engine_environment`);
- proveedor de datos **en proceso y sintético** (`campus_usc_remote.simulated`): no hay cliente
  HTTP de Moodle, y por tanto **no hay un segundo servidor** que finja ser el Campus;
- estado de **un nodo** (memoria o SQLite), sin coordinación distribuida;
- acceso real al Campus: **bloqueado**.

Nada de esto se despliega, se contrata ni se compra. No se ha accedido al Campus real, no hay
credenciales ni sesiones reales en ningún fichero, y todos los datos son inventados.

Datos de plataformas consultados el **15-12-2026** en documentación oficial; cada cifra lleva su
enlace en §4. Lo que no se ha podido probar aparece como tal, en §11.

## 1. Veredicto

| Destino | ¿Sirve hoy? | Evidencia de este trabajo | Coste mensual |
|---|---|---|---|
| **Gateway ASGI en contenedor** (`infra/Dockerfile`) | El app responde; la **imagen no se ha construido** | El app real arranca en proceso y `infra/compose.yaml` describe un solo servicio; sin Docker aquí (§11) | 0 (local) |
| **Cloud Run** (facturación por petición, `minScale 0`) | Configuración escrita, **no desplegada y no arrancable tal cual** | Manifiesto con `ingress: internal`, un nodo (`maxScale 1`), sin secretos; el app se niega a servir sin aserción de identidad real | **0** hasta ~5,6 M peticiones/mes |
| **Workers Python (WASM)** | **Compatibilidad no demostrada** | La sonda de Pyodide midió *otro* servidor (§3); no hay `wrangler` ni cuenta | 0 (Free) / 5 USD (Paid) |
| **Workers Paid + Container lite** | El contenedor sí como forma; **24/7 no cabe** | Memoria, disco y CPU de 730 h = **9,57 USD ≈ 8,80 EUR** (§7) | dormido 4,60 EUR / 24-7 **8,80 EUR** |
| **Puente local** (`mcp-usc serve`) | Ya existe; no es móvil | Fuera del alcance de este trabajo | 0 |

La conclusión, con números en §9: **Cloud Run con `minScale: 0` y Workers dormido caben en los
5 EUR; el contenedor encendido todo el mes no cabe (8,80 EUR)** y por eso no es la opción
recomendada. El presupuesto no se rompe por uso normal, se rompe por (a) dejar el contenedor
encendido, (b) abuso de una cuota y (c) creerse que la conversión de moneda es una tarifa.

## 2. Lo que se ha probado de verdad (y con qué herramientas)

Herramientas locales de este equipo, comprobadas antes de escribir nada:

| Herramienta | ¿Está? | Consecuencia |
|---|---|---|
| `python` (venv `.venv`, 3.12.16) | sí | se ejecuta el modelo y las pruebas |
| `pytest`, `ruff` | sí (ruff 0.17.7) | verificación de §12 |
| `node` | sí (v26.13.1) | permitiría la sonda de Pyodide con `npm i pyodide` (no ejecutada: descarga) |
| `docker` / `docker compose` | **no** | la imagen no se construye ni se levanta |
| `wrangler` / `pywrangler` | **no** | nada de Workers se ejecuta |
| cuenta de Cloudflare / Google Cloud | **no** | no se despliega nada |

Lo que sí se ha ejecutado:

1. **El gateway de verdad, en proceso** (`infra/tests/test_infra_remota.py`): `campus_usc_remote.app.
   create_app` construido desde el mismo entorno que documenta `infra/compose.yaml`, servido por
   un transporte ASGI en memoria (sin sockets). `/healthz` devuelve **solo**
   `status`, `surface`, `writes` y `state` — ni versión ni modo—; `/mcp` responde **401** sin
   bearer con `WWW-Authenticate: Bearer`; `/` responde 404 sin versión; `/humano/entrar` sin
   sesión humana responde 403.
2. **El rechazo del modo motor**: `reject_engine_environment` levanta `ConfigError` con
   `USC_MOODLE_SESSION`, `USC_CREDENTIALS_FILE`, `MCP_USC_STATE_SECRET` y `REMOTE_ALLOW_ENGINE`.
   Es la garantía en la que se apoya §8, no una frase del documento.
3. **El estado de un nodo**: `open_state("sqlite:///…")` escribe, y otra instancia sobre el mismo
   fichero lo lee. Persistencia de un nodo —no coordinación—, que es lo que limita `maxScale`.
4. **`python -m campus_usc_remote` no sirve nada**: es una autocomprobación que valida la
   configuración y sale; `--serve` devuelve 2. Por eso el contenedor arranca el app ASGI por
   uvicorn, y el documento lo dice en lugar de suponer lo contrario.
5. **El modelo de coste**: `python -m infra.costes.modelo` imprime las tablas de §5–§9, y una
   prueba compara el texto de este documento con esa salida.

## 3. Workers: la compatibilidad no está demostrada

El PR #27 afirmaba que el motor y su servidor importaban dentro de Pyodide y respondían. Eso se
midió, y la medición se conserva en `infra/sondas/` — pero **medía otro servidor**:

- lo medido fue el servidor del PR #27 (paquete `mcp_usc`), que en este árbol ya no es lo que se
  sirve;
- el gateway actual trae piezas que la sonda no cargó: el middleware OAuth del SDK `mcp`, el
  almacén `sqlite3` y `pydantic`. Que un servidor importe en WASM no dice nada de otro;
- Pyodide no es el runtime de Cloudflare, aunque compartan modelo (CPython sobre WebAssembly, sin
  sockets, sin hilos, sin procesos);
- y sobre todo: **no hay medición del gateway en el runtime real**. Para eso hace falta
  `pywrangler dev` o `wrangler deploy` y una cuenta, y aquí no hay ni una cosa ni la otra.

Lo que la sonda sí sostiene, y se queda escrito como tal: la salida a internet falla en WASM
(`httpx` sin sockets, `AttributeError: XMLHttpRequest`), no hay hilos (`can't start new thread`),
no hay procesos (`emscripten does not support processes`) y el sistema de archivos no persiste.
Ese último punto es el que muerde el diseño de #35: su estado es un fichero SQLite o memoria de
proceso, y en WASM ninguna de las dos sobrevive entre invocaciones.

`infra/cloudflare/worker.py` y `infra/cloudflare/wrangler.jsonc` se quedan como **configuración
local reproducible, no validada**, etiquetada como tal, sin credenciales y sin host real
(`gateway.invalid`, TLD reservado por la RFC 2606). El adaptador no construye nada al importarse:
no hay un `Default = asgi.entrypoint(...)` que dé a entender que está montado.

## 4. Precios y límites según la documentación oficial

**Workers, límites** ([limits](https://developers.cloudflare.com/workers/platform/limits/)):
Free 100.000 peticiones/día y **10 ms de CPU por invocación**; Paid sin tope diario, 5 minutos de
CPU por invocación (30 s por defecto), **128 MB de memoria por isolate**, 10.000 subpeticiones por
petición, 64 MiB de Worker.

**Workers, precios** ([pricing](https://developers.cloudflare.com/workers/platform/pricing/)):
5 USD/mes de mínimo por cuenta, 10 M peticiones y 30 M ms de CPU incluidos, +0,30 USD por millón
de peticiones y +0,02 USD por millón de ms de CPU; sin coste de salida.

**Containers** ([pricing](https://developers.cloudflare.com/containers/pricing/),
[tipos](https://developers.cloudflare.com/containers/platform/limits/)): se factura cada 10 ms
**despierto**; con Workers Paid van incluidos 25 GiB-h de memoria, 375 vCPU-min y 200 GB-h de
disco; extra a 0,0000025 USD/GiB-s de memoria, 0,000020 USD/vCPU-s de CPU y 0,00000007 USD/GB-s de
disco; salida a 0,025 USD/GB tras 1 TB (Norteamérica y Europa). El tipo `lite` son 1/16 de vCPU,
256 MiB y 2 GB de disco.

**Cloud Run** ([pricing](https://cloud.google.com/run/pricing)): con facturación por petición,
0,40 USD por millón de peticiones, 0,000024 USD por vCPU-s y 0,0000025 USD por GiB-s, con free
tier por cuenta de facturación de **2 M peticiones, 180.000 vCPU-s y 360.000 GiB-s** al mes.

Dos cosas que la documentación citada **no** dice y que por tanto aquí no se ponen en números:
el precio de un WAF gestionado y el de un rate limiting de plataforma (ver §8.4), y la cláusula de
uso comercial del plan gratuito de Vercel.

## 5. Coste con 100, 500 y 1000 alumnos

Supuestos, todos explícitos y cambiables en `infra/costes/modelo.py`:

| Supuesto | Valor | Por qué |
|---|---|---|
| Peticiones por alumno y mes | 300 (10 al día) | una sesión de asistente con 10–20 llamadas |
| CPU por petición | 12 ms | lectura de caché y serialización; el proveedor es en proceso |
| Respuesta media | 4 KB | medido: `tools/list` es lo grande y se pide una vez por sesión |
| Instancia despierta por petición | 62 ms | CPU + arranque y reparto |
| Horas de un mes | 730 | 365 × 24 / 12; con 720 h las cifras cambian 10 h, no el veredicto |
| Cambio USD→EUR | 0,92 | **supuesto, no una tarifa** (§9.2) |

**Volumen base (300 peticiones/alumno/mes)** — `tabla_volumen()`:

| Plataforma | 100 | 500 | 1000 |
|---|---|---|---|
| Cloudflare Workers Free | 0,00 USD / 0,00 EUR | 0,00 USD / 0,00 EUR | 0,00 USD / 0,00 EUR |
| Cloudflare Workers Paid (sin contenedor) | 5,00 USD / 4,60 EUR | 5,00 USD / 4,60 EUR | 5,00 USD / 4,60 EUR |
| Workers Paid + Container lite (256 MiB, 1/16 vCPU) | 5,00 USD / 4,60 EUR | 5,00 USD / 4,60 EUR | 5,00 USD / 4,60 EUR |
| Cloud Run (facturación por petición, 0 instancias mínimas) | 0,00 USD / 0,00 EUR | 0,00 USD / 0,00 EUR | 0,00 USD / 0,00 EUR |

### 5.1 El límite que muerde primero, en cada plataforma

Dos columnas: el límite de **dinero** (`tabla_capacidad()`) y el límite que corta **antes de
gastar**, que es el que de verdad decide.

| Plataforma | Peticiones/mes que caben | Qué lo limita |
|---|---|---|
| Cloudflare Workers Free | 3.000.000 | el tope de 100.000/día, que no se factura: deja de servir |
| Cloudflare Workers Paid (sin contenedor) | 4.311.818 | base + CPU |
| Workers Paid + Container lite (256 MiB, 1/16 vCPU) | 4.311.818 | base + CPU |
| Cloud Run (facturación por petición, 0 instancias mínimas) | 5.590.485 | peticiones + CPU |

Y lo que muerde **primero**, aunque no sea dinero:

- **Workers Free**: 10 ms de CPU por invocación frente a los 12 ms que supone el modelo → la
  petición media **no cabe**, y el exceso no se factura: da error. Además, 128 MB por isolate y
  sin escrituras (la confirmación de un solo uso no sobrevive entre instancias).
- **Workers Paid**: 5 minutos de CPU por invocación y 128 MB por isolate; en dinero, el mínimo de
  5 USD ya consume 4,60 de los 5 EUR.
- **Contenedor `lite`**: 100 h incluidas (§7); por encima, la memoria y el disco se cobran por lo
  **aprovisionado**, se reciban peticiones o no.
- **Cloud Run**: en dinero, 180.000 vCPU-s (5,59 M peticiones a 62 ms) y 2 M peticiones; fuera de
  dinero, 60 s por petición y `containerConcurrency: 8`.
- **En el diseño de #35, el límite que muerde antes que ninguno es el estado**: un nodo sin
  coordinación obliga a `maxScale: 1`, así que el techo real son 8 peticiones concurrentes y un
  proceso, mucho antes que cualquier tramo gratuito (§8.3).

Sensibilidad a la CPU por petición, que es lo que más mueve la aguja (`tabla_sensibilidad_cpu()`):

| CPU por petición | Workers Paid | Cloud Run |
|---|---|---|
| 12 ms | 4.311.818 | 5.590.485 |
| 50 ms | 1.034.836 | 3.769.584 |
| 120 ms | 431.181 | 2.355.990 |

## 6. Presupuesto de abuso (y el defecto D-01, corregido)

Una cuota no es una factura: hay que saber cuánto cuesta que alguien la agote. El modelo lo
calcula (`presupuesto_abuso`) con el peor caso honesto —una sola cuenta sosteniendo su cuota todo
el mes— y con 12 ms de CPU (`tabla_abuso()`):

| Cuota por cuenta | Peticiones/mes de una sola cuenta | Workers Paid | Cloud Run |
|---|---|---|---|
| 60/min y 2.000/día | 60.000 | 4,60 EUR (cabe) | 0,00 EUR (cabe) |
| 60/min sin tope diario | 2.592.000 | 4,62 EUR (cabe) | 0,22 EUR (cabe) |
| 6.000/min sin tope diario | 259.200.000 | 130,06 EUR (no cabe) | 453,92 EUR (no cabe) |

**Qué estaba mal en el PR #27 (D-01)** y cómo queda:

- la fila «60/min sin tope diario» decía **4,29 EUR** para Cloud Run. Ese 4,29 es el recibo de
  **120/min** (5.184.000 peticiones). Con 60/min son 2.592.000 peticiones, de las que 592.000 se
  facturan a 0,40 USD/M = **0,2368 USD**, y la CPU (160.704 vCPU-s) y la memoria (40.176 GiB-s)
  caen dentro del tramo gratuito: **0,2368 USD × 0,92 = 0,218 EUR**;
- la fila «6.000/min» decía **25.920.000** peticiones al mes. Son 6.000 × 60 × 24 × 30 =
  **259.200.000**, diez veces más;
- y la causa era la de siempre: la tabla estaba escrita a mano. Ahora **cada tabla de este
  documento la imprime `infra/costes/modelo.py`** (`tablas()`), y
  `infra/tests/test_infra_remota.py` compara el texto del documento con esa salida. Una tabla editada a
  mano rompe la prueba.

Recomendación que sale de esas filas: **60 peticiones por minuto y 2.000 al día por cuenta**,
64 KB de respuesta máxima, tope global diario y `spending limit` en la cuenta. Con eso, mil
cuentas agotando su cuota durante un día cuestan 2 M peticiones, que es exactamente el tramo
gratuito de Cloud Run y un quinto del de Workers Paid.

**Estas cuotas no están implementadas**: no hay ningún manifiesto, ni el gateway, que las aplique
hoy. Son una recomendación con su precio calculado, no una configuración existente.

Dos avisos que el modelo deja ver y que no son de dinero:

- En **Workers Free** el abuso no se factura: **se sufre**. Un cliente agotando 100.000
  peticiones deja al resto sin servicio hasta medianoche UTC.
- Una cuota por principal no protege si todos comparten credencial. En #35 cada principal tiene su
  token OAuth, y el estado guarda los grants: la cuota por principal sí aísla.

## 7. El contenedor encendido: el defecto D-02, corregido

El PR #27 decía «el contenedor `lite` encendido todo el mes son **6,71 USD** ≈ 6,17 EUR» y **no
había ninguna función que lo calculase**. Peor: la cifra omitía la **CPU**, porque sumaba solo
memoria y disco. Con las tarifas del propio documento, y con los 375 vCPU-min de CPU incluidos
que también están en la documentación citada, la cifra real sube. Ahora está en
`recibo_contenedor_247()` —con CPU, memoria y disco— y en `horas_incluidas()`:

- los tres tramos incluidos dan **100 h** (25 GiB-h ÷ 0,25 GiB; 200 GB-h ÷ 2 GB; 22,5 M ms de
  vCPU ÷ 0,0625 vCPU). Un mes de 730 h paga, por tanto, 630 h de cada cosa;
- 24/7 **sin** CPU (el cálculo antiguo, 720 h): 6,74 USD — de ahí venía el 6,71;
- 24/7 **con** CPU (peor caso, la fracción reservada ocupada todo el mes): **9,57 USD**.

| Estado del contenedor | Horas/mes | CPU en el recibo | USD/mes | EUR/mes | ¿Cabe en 5 EUR? |
|---|---|---|---|---|---|
| Dormido (solo la base de Workers Paid) | 0 | — | 5,00 | 4,60 | sí |
| 24/7, cálculo antiguo del documento (sin CPU) | 730 | no | 6,74 | 6,20 | no |
| 24/7, peor caso (fracción reservada ocupada todo el mes) | 730 | sí | 9,57 | 8,80 | no |

**Veredicto, sin matices: el contenedor 24/7 no cabe.** 9,57 USD ≈ **8,80 EUR/mes** frente a un
objetivo de 5 EUR, sin recibir una sola petición, y un 76 % por encima. La CPU es una suposición
(el peor caso), pero la alternativa —no contarla— es un recibo que ninguna plataforma emite
(D-02). Las opciones que sí caben son **Cloud Run con `minScale: 0`** (0 EUR hasta 5,59 M
peticiones) y **Workers Paid con el contenedor dormido** (4,60 EUR solo por la base). Un
contenedor que duerme no cuesta, pero arranca lento: eso entra en §8.2.

## 8. Arranque en frío, estado de un nodo y coste de la protección

### 8.1 Lo que se paga por despertar

Con `minScale: 0` y facturación por petición, el arranque en frío ocurre **dentro** de una
petición, así que su CPU sí se factura. La primera versión de este documento decía «se paga en
latencia, no en dinero»: era falso. Lo que hay es un tramo gratuito grande (`tabla_arranque_frio()`):

| Concepto | Valor |
|---|---|
| CPU facturada por arranque | 1.500 ms de vCPU (1,5 s a 1 vCPU) |
| Memoria facturada por arranque | 0,75 GiB-s (0,50 GiB aprovisionados) |
| Coste de un arranque | 0,000038 USD ≈ 0,000035 EUR |
| Arranques que cubre el tramo gratuito | 120.000 |
| Arranques con la carga supuesta (1.000 alumnos, una sesión cada 10 peticiones) | 30.000 |
| Coste mensual de esos arranques | 0,00 USD ≈ 0,00 EUR (consumen 45.000.000 de los 180.000.000 ms de vCPU incluidos) |

Los dos supuestos (1,5 s y 512 MiB) son **suposiciones**, no mediciones: no se ha desplegado
nada. Lo que sí es aritmética del modelo: cada arranque cuesta 0,000038 USD, el tramo gratuito
cubre 120.000 y la carga supuesta pide 30.000 — un 25 % del tramo de CPU, y 0 EUR. Con carga
mucho más dispersa (una sesión por alumno y día, 30.000 sesiones) el número no cambia; haría
falta pasar de 120.000 arranques al mes para que el primero cueste dinero.

### 8.2 Arranques en frío con el contenedor dormido

Aquí no hay tramo gratuito que valga: `lite` despierto se factura cada 10 ms. Un contenedor que
duerme y despierta 10 veces al día son 20 minutos diarios ≈ 10 h/mes, dentro de las 100 h
incluidas → 4,60 EUR. Despertar 300 veces al mes con 30 s de vida cada vez son 2,5 h: también
dentro. Lo que no cabe es **dejarlo despierto** (§7), y ese es el único riesgo real de esta vía.

### 8.3 El estado es de un nodo: qué implica en dinero y en límites

`state.py` ofrece memoria o SQLite, con transacciones y expiración. Las dos son **de un nodo**:

- **En límites**: no hay coordinación entre máquinas, así que un despliegue correcto necesita
  **una sola instancia** (`maxScale: 1`). Eso fija el techo en `containerConcurrency: 8` por
  instancia, y por tanto el límite que muerde antes que ningún tramo gratuito es la concurrencia,
  no el dinero.
- **En dinero**: `minScale: 1` (necesario si se quiere latencia sin frío) son 730 h de instancia
  facturadas; `maxScale: 1` con `minScale: 0` mantiene la factura por petición. Es decir: la
  decisión de estado no cambia el precio, cambia cuánto se puede escalar. Y no hay opción de
  escalar a varias réplicas sin sustituir el almacén.
- **En Cloud Run**, `sqlite:////tmp/…` sería un fichero efímero **por instancia**: persistencia
  aparente y pérdida real en el siguiente arranque. Por eso el manifiesto usa `memory://` y lo
  dice. SQLite tiene sentido en el contenedor local (`infra/compose.yaml`, con `tmpfs`) y en un
  servidor de una sola máquina.
- **Consecuencia de seguridad**: una revocación se aplica a la instancia que la recibe. Con una
  instancia, es inmediata; con dos, hay una ventana. Otra razón para `maxScale: 1`.

### 8.4 El coste de la protección (WAF, rate limiting, salida)

Se separa lo que la documentación citada permite poner en números de lo que no:

- **Salida (egress)**: cuantificable solo en contenedores, y solo por encima de 1 TB y a
  0,025 USD/GB (Norteamérica y Europa). Con 4 KB de respuesta media y 300.000 peticiones al mes
  son **1,2 GB**, tres órdenes de magnitud por debajo del tramo. Workers no cobra salida. **Coste
  de egress en este diseño: 0.**
- **Rate limiting**: en Workers y en el contenedor lo que hay es una **cuota por principal en el
  propio gateway** (recomendada en §6 y **no implementada**), cuyo coste es el del tráfico que
  permite, ya calculado. Un rate limiting de plataforma tiene precio propio que **no está en la
  documentación citada aquí**: no se inventa.
- **WAF**: igual. No hay cifra de WAF en las páginas citadas, así que este documento no pone
  ninguna. Lo que sí se puede afirmar sin precio: `ingress: internal` en Cloud Run y la ausencia
  de `routes` en Workers no cuestan nada y reducen la superficie; el resto (reglas, listas,
  bot management) está **pendiente y sin cuantificar**.
- **Lo que ya está en el diseño y no cuesta**: el rechazo del modo motor, el 401 sin bearer, la
  superficie humana separada y el estado transaccional. Son líneas de código, no de factura.

### 8.5 Lo que este documento ya no afirma (el defecto D-03)

La primera versión de este documento decía que «este despliegue no recibe la sesión Moodle»
mientras el app público del PR #27 sí la aceptaba y la ligaba por petición: la frase y el código
no hablaban de lo mismo. Así queda la afirmación ahora, y por qué se sostiene **sin** aquel
fichero:

- **No hay ninguna ruta que acepte una sesión del Campus.** El gateway no tiene un handler que
  reciba cookies, `sesskey` ni contraseñas: las rutas MCP rechazan una credencial del Campus y las
  rutas humanas rechazan un bearer, y los dos tipos no se encuentran. Eso es código que se puede
  leer y que las pruebas del gateway ejercitan;
- **y no arranca en un host que pueda actuar como un estudiante real.** La garantía ya no es una
  frase: `config.reject_engine_environment` se ejecuta antes de leer la configuración y levanta
  `ConfigError` con `USC_MOODLE_SESSION`, `USC_MOODLE_TOKEN`, `USC_MOODLE_TOKEN_FILE`,
  `USC_CREDENTIALS_FILE`, `USC_BROWSER_PROFILE`, `MCP_USC_STATE_SECRET` y las banderas de modo
  motor. Es una comprobación de arranque, y hay una prueba que la ejecuta;
- nada de lo que este trabajo escribe **liga una sesión por petición**, porque no hay sesión de
  Moodle que ligar: el proveedor de datos es en proceso y sintético;
- `/healthz` y `/` no publican ni versión ni modo: `/healthz` devuelve solo `status`, `surface`,
  `writes` y `state`, y `/` responde 404. Es una decisión, no un olvido, y también está probada.

## 9. Veredicto con números

### 9.1 Qué opción cabe y cuál no (`tabla_veredictos()`)

| Opción | USD/mes | EUR/mes | ¿Cabe en 5 EUR/mes? | Qué decide |
|---|---|---|---|---|
| Workers Free (WASM) | 0,00 | 0,00 | sí | 0 EUR hasta 100.000 peticiones/día; la compatibilidad del gateway no está demostrada y no admite escrituras |
| Workers Paid, sin contenedor | 5,00 | 4,60 | sí | la base de 5,00 USD se paga antes de la primera petición |
| Cloud Run por petición (minScale 0) | 0,00 | 0,00 | sí | 0 EUR hasta agotar 2 M peticiones y 180.000 vCPU-s incluidos |
| Workers Paid + contenedor dormido | 5,00 | 4,60 | sí | solo la base; dormido no se factura, pero arranca lento |
| Workers Paid + contenedor 24/7 (con CPU) | 9,57 | 8,80 | no | no cabe: memoria, disco y CPU de 730 h superan el objetivo sin recibir una petición |

Leído en una línea: **Cloud Run con `minScale: 0` es la única opción que da 0 EUR y no depende de
una compatibilidad sin demostrar; el contenedor 24/7 (8,80 EUR) queda fuera del presupuesto y no
se recomienda.**

### 9.2 El cambio USD→EUR es un supuesto, y mueve un veredicto

Las plataformas facturan en USD y el objetivo está en EUR. El modelo usa **0,92**, que no es una
tarifa publicada: es un supuesto. Su efecto (`tabla_sensibilidad_cambio()`):

| Cambio USD→EUR | Workers Paid (5,00 USD de base) | Cloud Run con 60/min sin tope (0,24 USD) | Contenedor 24/7 (9,57 USD) |
|---|---|---|---|
| 0,85 | 4,25 EUR (sí) | 0,20 EUR (sí) | 8,13 EUR (no) |
| 0,92 | 4,60 EUR (sí) | 0,22 EUR (sí) | 8,80 EUR (no) |
| 1,00 | 5,00 EUR (sí) | 0,24 EUR (sí) | 9,57 EUR (no) |

Por eso está escrito: la base de Workers Paid son 5,00 USD exactos, así que **cabe hasta un cambio
de 1,00 USD/EUR y deja de caber por encima**. Cloud Run y el contenedor no dependen del cambio
para su veredicto (uno está en 0,22 EUR, el otro en 9,57 USD).

## 10. Inventario y cómo se ejecuta en local

| Archivo | Qué es | ¿Se despliega? | ¿Validado? |
|---|---|---|---|
| `infra/Dockerfile` | imagen del gateway: usuario 10001, healthcheck, uvicorn sobre `campus_usc_remote.app:create_app` | no | **no**: no hay Docker aquí |
| `infra/compose.yaml` | un solo servicio, sin secretos, loopback, estado SQLite en `tmpfs` | no | **no**: no hay Docker aquí |
| `infra/cloud-run/service.yaml` | servicio Knative con `ingress: internal`, `minScale 0`, `maxScale 1`, sin `secretKeyRef` | no | **no**, y **no arranca tal cual**: falta la aserción de identidad real |
| `infra/cloudflare/worker.py` y `wrangler.jsonc` | forma de la vía WASM, etiquetada como no validada | no | **no**: sin `wrangler` ni cuenta |
| `infra/sondas/sonda_pyodide.mjs` y `pyodide-314.json` | medición de 2026-12-15 sobre **otro** servidor, con su alcance declarado | no | medición conservada; no re-ejecutada |
| `infra/costes/modelo.py` | precios con fuente y fecha, recibos, capacidad, abuso, contenedor 24/7, arranque en frío y **todas las tablas de este documento** | no | sí: se ejecuta y se compara con el documento |
| `infra/tests/test_infra_remota.py` | pruebas de todo lo anterior | — | sí |

```bash
# coste: imprime las tablas de §5–§9
.venv/bin/python -m infra.costes.modelo

# el gateway sin contenedor, solo en loopback
REMOTE_ISSUER_URL=http://127.0.0.1:8000 \
REMOTE_RESOURCE_URL=http://127.0.0.1:8000/mcp \
REMOTE_ALLOW_SIMULATED_IDENTITIES=true \
REMOTE_WRITES_ENABLED=false \
.venv/bin/uvicorn --factory campus_usc_remote.app:create_app --host 127.0.0.1 --port 8000
curl -s http://127.0.0.1:8000/healthz   # {"status":"ok","surface":"mcp-remoto",...}

# el mismo app en contenedor (no probado: no hay Docker en este equipo)
docker compose -f infra/compose.yaml up --build

# autocomprobación del prototipo: valida y sale, no sirve nada
.venv/bin/python -m campus_usc_remote
```

**Loopback siempre**: todo lo que se ejecuta en el equipo escucha en `127.0.0.1`. La única
excepción, declarada, es el `HOST: 0.0.0.0` de `infra/compose.yaml`: es la interfaz privada del
contenedor, porque Docker no puede publicar un puerto al loopback de dentro; el puerto publicado
sigue atado a `127.0.0.1:8000` del host, y no hay `network_mode: host` en ninguna parte.

## 11. Lo que no se ha probado, y por qué

1. **`docker build` y `docker compose up`**: en este equipo no hay `docker`. El contenido del
   Dockerfile está revisado y sus pasos se apoyan en piezas que sí corren (el app importa y
   responde), pero la imagen **no se ha construido**. Tampoco se ha comprobado que
   `python:3.13-slim` traiga el módulo `sqlite3` — es lo esperable y está sin verificar.
2. **Nada de Cloudflare**: no hay `wrangler`, ni `pywrangler`, ni cuenta. La sonda de Pyodide no
   se ha vuelto a ejecutar (descarga paquetes) y no mide el gateway actual.
3. **Nada desplegado**: ni Cloud Run, ni Cloudflare, ni Vercel. Sin despliegue no hay arranque en
   frío real, ni CPU facturada medida, ni latencia desde iPhone/iPad.
4. **La aserción de identidad real no existe**: por eso `infra/cloud-run/service.yaml` no arranca
   tal cual y está dicho en el archivo. El acceso real al Campus sigue **bloqueado**.
5. **Secretos**: cómo se sirven (gestor de secretos, montaje, rotación) está **pendiente**. Este
   trabajo no pone secretos en manifiestos ni documenta una variable de entorno como si fuera la
   forma resuelta de servirlos; el escenario local es de solo lectura y no necesita ninguno.
6. **Cuotas**: la recomendación de §6 (60/min, 2.000/día, 64 KB, tope global) **no está
   implementada** en ningún manifiesto ni en el gateway.
7. **WAF y rate limiting de plataforma**: sin precio en la documentación citada, sin cuantificar.
8. **Vercel**: la cláusula de uso comercial del plan Hobby sigue sin verificar aquí.
