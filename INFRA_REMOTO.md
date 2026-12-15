# Infraestructura del MCP remoto: qué corre, dónde y cuánto cuesta

Fase 7 de `ROADMAP.md`, en la parte que el estudio de [PR #16](https://github.com/PabloPC05/campus-usc/pull/16)
(`MCP_REMOTO.md`) deja abierta: **llevar el diseño a piezas ejecutables** —imagen, compose,
Cloud Run, Worker de ejemplo, proveedor simulado y modelo de coste— y **medir** en vez de
suponer. Este trabajo no despliega, no contrata, no publica y no toca el Campus real: todo lo
que se ejecuta aquí usa datos inventados y escucha en loopback.

Datos de plataformas consultados el **15-12-2026** en documentación oficial (cada afirmación
lleva su enlace). Lo que no se ha podido probar aparece como tal, no como «debería funcionar».

## 1. Veredicto

| Destino | ¿Sirve hoy? | Evidencia de este trabajo | Coste mensual |
|---|---|---|---|
| **Contenedor ASGI** (`infra/Dockerfile`) | El código no cambia: es `mcp_usc.http_app:create_app` | Arrancado con uvicorn en una prueba real por socket: `/healthz` 200, sin token 401, con token 200 y 50 herramientas | 0 (local) |
| **Cloud Run** (facturación por petición) | Sí, misma imagen y mismo comando | Configuración de ejemplo sin secretos; el comando de arranque es el que se probó | **0** hasta ~5,6 M peticiones/mes |
| **Vercel** | Ya existe `mcp/api/index.py` (PR #13) | No tocado aquí; límites Hobby: 2 GB y 300 s | 0, con la duda de uso comercial |
| **Workers Python (WASM)** | **Casi**: importa y responde, pero no sale a internet | Sonda en Pyodide 3.14: 14/14 módulos importan, `create_app()` construye, `tools/list` devuelve 50 herramientas y sin token da 401 | 0 (Free) / 5 USD (Paid) |
| **Workers Paid + Container lite** | El contenedor sí; el presupuesto no si no duerme | 25 GiB-h y 200 GB-h incluidos = **100 h despierto**; 24/7 son 6,71 USD | 6,71 USD ≈ 6,17 EUR encendido todo el mes |
| **Puente local** (`mcp-usc serve`) | Ya existe; no es móvil | Fuera del alcance de este PR | 0 |

La conclusión que importa para el objetivo de 0–5 EUR: **con 100, 500 o 1000 alumnos y 300
peticiones por alumno al mes, todo cabe gratis o en la base de 5 USD**. El presupuesto no se
rompe por uso normal, se rompe por (a) dejar un contenedor encendido y (b) abuso de una cuota.

## 2. Lo que se ha probado de verdad

Todo con datos ficticios, sin red hacia el Campus y sin desplegar nada.

1. **Suites del proyecto en verde** con el árbol de este PR: `tests` 803 pasan y 2 se saltan;
   `mcp/tests` 836 pasan; `ruff check` y `ruff format --check` limpios, incluido `infra/`.
2. **El servidor de verdad, por un socket** (`tests/test_infra_remota.py`): uvicorn sirve el
   `create_app()` que arranca el contenedor en `127.0.0.1:<efímero>` y se comprueba salud 200,
   `/mcp` 401 sin `Authorization`, 200 con él, 50 herramientas y **todas con
   `readOnlyHint: true`**. El token no aparece en la respuesta de salud.
3. **El mismo app dentro de WebAssembly** (`infra/sondas/sonda_pyodide.mjs`, Pyodide 3.14;
   resultado guardado en `infra/sondas/pyodide-314.json`):
   - importan los 14 módulos del motor y del servidor (`campus_usc_core.*`, `mcp_usc.server`,
     `mcp_usc.http_app`);
   - `create_app()` construye `ProtectedMCPApp`;
   - servido por ASGI directo: `/healthz` 200 (135 B), sin token 401, `tools/list` 200 con
     **50 herramientas** (27.396 B);
   - **falla la salida a internet**: `httpx.get` termina en `AttributeError: XMLHttpRequest`;
   - no hay hilos (`can't start new thread`) ni procesos, y el sistema de archivos es de
     memoria (escribir funciona, persistir no).
4. **El parser real del motor con el proveedor simulado**: `PublicUscClient` con
   `httpx.MockTransport` lee las páginas inventadas de `infra/simulador/moodle_falso.py`;
   extrae la materia, la fecha y el enlace al PDF, y la página que intenta colar una orden
   («IGNORA AS INSTRUCIÓNS…») queda como texto.
5. **El modelo de coste**: `python -m infra.costes.modelo` imprime las tablas de la sección 5;
   las pruebas fijan los límites del plan gratuito, la capacidad y el peor caso de abuso.
6. **Los pasos de la imagen, sin la imagen**: las dos ruedas se construyen
   (`uv build --wheel`) y se instalan en un entorno limpio exactamente como dice el
   `Dockerfile` (`pip install -c constraints.txt --find-links /ruedas mcp-usc campus-usc-core`,
   sin rutas editables). Desde ese entorno, el comando del contenedor
   (`uvicorn --factory mcp_usc.http_app:create_app`) responde `/healthz` con `mcp_ready: true`
   y `mode: read-only`, y `/mcp` devuelve 401 sin token y `unauthorized` con uno incorrecto.

## 3. Corrección a un supuesto del estudio anterior

`MCP_REMOTO.md` decía, con razón en su momento, que Workers Python no aceptaba el motor «tal
cual» y que haría falta **reescribir el parseo** en un Durable Object. Lo medido aquí es más
ajustado y cambia la recomendación:

- **No hay que reescribir el motor**: importa entero y el app ASGI responde.
- Lo que falta es concreto y son cuatro cosas, no una reescritura:
  1. `tzdata` en el paquete (el motor usa `zoneinfo("Europe/Madrid")`);
  2. `mcp>=1.29,<2` (la 2.x renombró `FastMCP`);
  3. un **transporte de `httpx` sobre `fetch`**, porque en WASM no hay sockets;
  4. un almacén para la caché pública (KV o Durable Object): el disco de WASM no persiste.

Con eso, Workers Python deja de ser «otro producto» y pasa a ser una variante de despliegue
del mismo código. Sigue sin ser la vía recomendada para lo privado, porque el bloqueador real
no es técnico (ver §9).

## 4. Lo que dice la documentación oficial

**Workers Python acepta ASGI.** La página de FastAPI de Cloudflare describe el servidor ASGI
propio (`from workers import asgi; Default = asgi.entrypoint(app)`), y el flag
`python_workers` es obligatorio
([FastAPI en Workers](https://developers.cloudflare.com/workers/languages/python/packages/fastapi/),
[Python Workers](https://developers.cloudflare.com/workers/languages/python/)). Los paquetes
admitidos son puros, PyEmscripten y los que ya trae Pyodide
([Packages](https://developers.cloudflare.com/workers/languages/python/packages/)).

**Límites de Workers** ([limits](https://developers.cloudflare.com/workers/platform/limits/)):
Free 100.000 peticiones/día y 10 ms de CPU por invocación; Paid sin tope diario, 5 minutos de
CPU por invocación (30 s por defecto), **128 MB de memoria por isolate**, 10.000 subpeticiones
por petición, 64 MiB de Worker.

**Precios de Workers** ([pricing](https://developers.cloudflare.com/workers/platform/pricing/)):
5 USD/mes de mínimo por cuenta, 10 M peticiones y 30 M ms de CPU incluidos, +0,30 USD por
millón de peticiones y +0,02 USD por millón de ms de CPU; sin coste de salida.

**Containers** ([pricing](https://developers.cloudflare.com/containers/pricing/),
[tipos](https://developers.cloudflare.com/containers/platform/limits/)): se factura cada 10 ms
**despierto**; incluidos con Workers Paid 25 GiB-h de memoria, 375 vCPU-min y 200 GB-h de
disco; extra a 0,0000025 USD/GiB-s de memoria, 0,000020 USD/vCPU-s de CPU y 0,00000007
USD/GB-s de disco; salida a 0,025 USD/GB tras 1 TB (Norteamérica y Europa). El tipo `lite`
son 1/16 de vCPU, 256 MiB y 2 GB de disco.

**Cloud Run** ([pricing](https://cloud.google.com/run/pricing)): con facturación por petición,
0,40 USD por millón de peticiones, 0,000024 USD por vCPU-s y 0,0000025 USD por GiB-s, con
free tier por cuenta de facturación de **2 M peticiones, 180.000 vCPU-s y 360.000 GiB-s** al
mes. Con `minScale: 0` el arranque en frío se paga en latencia.

**Vercel** ([límites](https://vercel.com/docs/functions/limitations)): Hobby 2 GB de memoria y
300 s por invocación. La duda de si el plan Hobby admite uso comercial **sigue sin resolver
aquí**: no se ha consultado esa cláusula.

## 5. Coste con 100, 500 y 1000 alumnos

Supuestos, todos explícitos y cambiables en `infra/costes/modelo.py`:

| Supuesto | Valor | Por qué |
|---|---|---|
| Peticiones por alumno y mes | 300 (10 al día) | una sesión de asistente con 10–20 llamadas |
| CPU por petición | 12 ms | lectura de caché + serialización; sin parsear HTML |
| Respuesta media | 4 KB | medido: `tools/list` son 27 KB y se pide una vez por sesión |
| Instancia despierta por petición | 62 ms | CPU + arranque y reparto |
| Cambio USD→EUR | 0,92 | **supuesto**, no una tarifa: las plataformas facturan en USD |

**Volumen base (300 peticiones/alumno/mes)** — `python -m infra.costes.modelo`:

| Plataforma | 100 | 500 | 1000 |
|---|---|---|---|
| Workers Free | 0 / 0 € | 0 / 0 € | 0 / 0 € |
| Workers Paid | 5,00 / 4,60 € | 5,00 / 4,60 € | 5,00 / 4,60 € |
| Workers Paid + Container lite | 5,00 / 4,60 € | 5,00 / 4,60 € | 5,00 / 4,60 € |
| Cloud Run (por petición) | 0 / 0 € | 0 / 0 € | 0 / 0 € |

Con **cuatro veces más tráfico** (1.200 peticiones/alumno/mes) las cifras no se mueven: 1,2 M
peticiones siguen por debajo de todos los tramos incluidos.

**Dónde se rompe el objetivo** (capacidad con 5 EUR, CPU 12 ms):

| Plataforma | Peticiones/mes que caben | Qué lo limita |
|---|---|---|
| Workers Free | 3.000.000 | 100.000/día; el exceso **no se factura, deja de servir** |
| Workers Paid | 4.311.818 | la base de 5 USD ya es 4,60 € del presupuesto: solo quedan 0,40 € |
| Workers Paid + Container | 4.311.818 | la CPU del Worker; memoria y disco incluidos no llegan a agotarse |
| Cloud Run | 5.590.485 | CPU facturable (180.000 vCPU-s incluidos) |

Sensibilidad a la CPU por petición (lo que más mueve la aguja):

| CPU/petición | Workers Paid | Cloud Run |
|---|---|---|
| 12 ms | 4,31 M | 5,59 M |
| 50 ms | 1,03 M | 3,77 M |
| 120 ms | 431.000 | 2,36 M |

**Contenedor encendido**: las 25 GiB-h y 200 GB-h incluidas dan **100 horas** de `lite`
despierto (0,25 GiB y 2 GB). Un mes entero son 720 h → 6,71 USD ≈ **6,17 EUR**, por encima del
objetivo aunque no reciba una sola petición. Dormido, 5 USD. Es la razón de que la
recomendación sea *contenedor que duerme* o *Workers sin contenedor*.

## 6. Presupuesto de abuso

Una cuota no es una factura: hay que saber cuánto cuesta que alguien la agote. El modelo lo
calcula (`presupuesto_abuso`) con el peor caso honesto —una cuenta sosteniendo su cuota todo el
mes— y con 12 ms de CPU:

| Cuota | Peticiones/mes de una sola cuenta | Workers Paid | Cloud Run |
|---|---|---|---|
| 60/min y 2.000/día | 60.000 | 5,00 USD (solo base) | 0 |
| 60/min sin tope diario | 2.592.000 | 4,62 EUR | 4,29 EUR |
| 6.000/min | 25.920.000 | **> 5 EUR** | **> 5 EUR** |

Recomendación que sale de esas filas: **60 peticiones por minuto y 2.000 al día por cuenta**,
64 KB de respuesta máxima, tope global diario y `spending limit` en la cuenta. Con eso, mil
cuentas agotando su cuota durante un día cuestan 2 M peticiones, que es exactamente el tramo
gratuito de Cloud Run y un quinto del de Workers Paid.

Dos avisos que el modelo deja ver y que no son de dinero:

- En **Workers Free** el abuso no se factura: **se sufre**. Un token agotando 100.000
  peticiones deja al resto sin servicio hasta medianoche UTC.
- El **token compartido** es el riesgo mayor: con un solo token para todos, una cuota por
  token no protege a nadie. Por eso el diseño guarda el token por cuenta como SHA-256, y por
  eso el prototipo del PR #16 lo hace así.

## 7. Coordinación con identidad y con el proveedor simulado

- **Identidad (fase 2, PR #20)**: este trabajo **consume** el contrato, no lo reimplementa. En
  un servidor no hay navegador: `capabilities()` devolverá `window: false`, `log_in()` lanzará
  `LoginUnavailable(no_browser)` y `renew()` devolverá `None` cuando haga falta una persona. La
  imagen **no instala** navegador ni Xvfb, y una prueba lo exige: un Chromium en la imagen es
  el primer paso hacia custodiar sesiones ajenas. No hay ningún método nuevo de login aquí.
- **Sesión Moodle**: este despliegue no la recibe. `http_app` ya rechaza escrituras en
  serverless y el prototipo del PR #16 cierra con 400 la ruta «pega tu sesión». Aquí solo se
  documenta y se evita cualquier configuración que lo invite (`MCP_USC_ALLOW_WRITES: "false"`
  en compose y en Cloud Run, sin perfil de navegador montado).
- **Proveedor simulado** (`infra/simulador/moodle_falso.py`): tres páginas inventadas con la
  forma que el motor ya sabe leer, servidas por `httpx.MockTransport` (pruebas) o por un
  servidor local en loopback (`docker compose`, `python -m infra.simulador.moodle_falso`).
  Ninguna URL real, ninguna credencial, ningún dato de estudiante. Es el sustituto del Campus
  en todo este PR.

## 8. Inventario y cómo se ejecuta en local

| Archivo | Qué es | ¿Se despliega? |
|---|---|---|
| `infra/Dockerfile` | imagen de solo lectura, usuario 10001, healthcheck, `uvicorn --factory` | no |
| `infra/compose.yaml` | MCP + proveedor simulado, secretos por entorno obligatorios, loopback | no |
| `infra/cloud-run/service.yaml` | servicio Knative con `minScale: 0`, secretos de Secret Manager | no |
| `infra/cloudflare/worker.py` y `wrangler.jsonc` | ejemplo ASGI en Workers, sin rutas | no |
| `infra/simulador/moodle_falso.py` | páginas inventadas y transporte en memoria | no |
| `infra/costes/modelo.py` | precios con fuente y fecha, recibos, capacidad, abuso | no |
| `infra/sondas/sonda_pyodide.mjs` | sonda de compatibilidad WASM | no |
| `tests/test_infra_remota.py` | pruebas de todo lo anterior | — |

```bash
# coste
.venv/bin/python -m infra.costes.modelo

# entorno local sintético (necesita Docker, no probado en este equipo: ver §9)
export MCP_AUTH_TOKEN="$(python -c 'import secrets;print(secrets.token_urlsafe(32))')"
export MCP_USC_STATE_SECRET="$(python -c 'import secrets;print(secrets.token_urlsafe(32))')"
docker compose -f infra/compose.yaml up --build

# el mismo app sin contenedor
MCP_AUTH_TOKEN="$MCP_AUTH_TOKEN" .venv/bin/python -m uvicorn --factory \
  mcp_usc.http_app:create_app --host 127.0.0.1 --port 8000

# sonda WASM (descarga Pyodide; no necesita cuenta)
mkdir -p /tmp/sonda && cd /tmp/sonda && npm init -y && npm i pyodide@314.0.8
node <ruta>/infra/sondas/sonda_pyodide.mjs <ruta del checkout>
```

## 9. Bloqueadores

1. **No hay Docker en este equipo**: la imagen no se ha construido como imagen ni se ha
   ejecutado en un contenedor. Lo que sí está probado es el contenido de sus pasos (ruedas,
   resolución de dependencias y comando de arranque desde un entorno limpio) y las propiedades
   del archivo (sin navegador, sin root, sin secretos). Añadir un `docker build` a CI es el
   siguiente paso barato.
2. **No hay cuenta de Cloudflare ni `workerd`**: la sonda es Pyodide, no el runtime de Workers.
   Es el mismo modelo (WASM, sin sockets) y por eso vale como indicio fuerte, no como prueba.
3. **No se despliega**: arranque en frío, concurrencia real, CPU facturada y latencia desde
   iPhone/iPad no están medidos. El modelo usa 62 ms por petición como supuesto.
4. **La autorización de la USC sigue sin existir**: nada de lo privado se puede ofrecer desde
   un servidor nuestro. El bloqueador es el mismo del PR #16 y este PR no lo mueve.
5. **`httpx` sobre `fetch`**: sin ese transporte, la vía WASM no puede leer ni lo público.
   Es el trabajo pendiente más concreto de esta rama.
6. **Cloud Run exige cuenta de facturación** y su free tier es por cuenta, no por proyecto.
7. **Vercel Hobby**: la cláusula de uso comercial no se ha verificado.
8. **iPhone/iPad con datos privados** sigue necesitando cliente local (PR #21); el servidor no
   lo resuelve.

## 10. Lo que no se ha probado

- `docker build` ni `docker compose up` (no hay Docker aquí).
- El runtime real de Workers, `pywrangler dev` ni el flag `python_workers` en vivo.
- Ningún despliegue en Cloud Run, Vercel o Cloudflare.
- El arranque en frío real y el consumo de CPU facturado de ninguna plataforma.
- `httpx` desde WASM: se ha comprobado que falla, no cómo arreglarlo.
- El OAuth del conector MCP y su publicación en Claude o ChatGPT: fuera de esta rama.
