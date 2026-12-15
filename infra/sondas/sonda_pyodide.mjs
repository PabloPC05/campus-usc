/**
 * Sonda: ¿corre el motor y el servidor MCP del PR #27 dentro de un runtime tipo Workers?
 *
 * QUÉ MIDE, y qué no. Mide `mcp_usc.http_app` (el servidor del PR #27) y `campus_usc_core`
 * dentro de Pyodide 3.14. **No** mide el gateway del PR #35 (`campus_usc_remote`), que en este
 * árbol es el único servidor que se sirve y que trae piezas que esta sonda no carga —el
 * middleware OAuth del SDK `mcp`, `sqlite3` como almacén de estado, pydantic—. Tampoco es el
 * runtime de Cloudflare. Conclusión que sí se puede sacar: el modelo de ejecución (CPython
 * sobre WebAssembly, sin sockets, sin procesos y sin hilos) rompe la salida a internet y deja
 * el sistema de archivos como memoria. Conclusión que **no** se puede sacar: que el gateway sea
 * compatible con Workers. Eso exige `pywrangler dev` o `wrangler deploy` y una cuenta, y no se
 * ha hecho (ver INFRA_REMOTO.md §10).
 *
 * Uso:
 *   mkdir -p /tmp/sonda && cd /tmp/sonda && npm init -y && npm i pyodide@314.0.8
 *   node <ruta a este archivo> <ruta al checkout>
 *
 * Escribe una única línea JSON en stdout. Los mensajes de progreso van a stderr.
 */
import { loadPyodide } from 'pyodide';

const repo = process.argv[2] ?? process.cwd();
const py = await loadPyodide();
const log = (...args) => console.error('[sonda]', ...args);

await py.loadPackage('micropip');
const micropip = py.pyimport('micropip');

// Paquetes que Pyodide compila a wasm y por tanto no vienen del índice de PyPI.
await py.loadPackage(['pydantic', 'cryptography', 'tzdata']);

// Dependencias de rueda pura. `mcp<2` porque el proyecto fija `mcp>=1.29,<2`: la 2.x
// renombró FastMCP y no es la que usa el servidor.
await micropip.install(
  [
    'anyio', 'httpx', 'httpx-sse', 'beautifulsoup4', 'pypdf', 'starlette', 'sse-starlette',
    'pydantic-settings', 'python-multipart', 'jsonschema', 'mcp<2', 'keyring', 'platformdirs',
  ],
  { keep_going: false },
);

py.FS.mkdirTree('/repo');
py.FS.mount(py.FS.filesystems.NODEFS, { root: repo }, '/repo');
py.runPython(`
import sys
sys.path.insert(0, '/repo/core/src')
sys.path.insert(0, '/repo/mcp/src')
`);

const base = py.runPython(`
import importlib, json

mods = [
  'campus_usc_core', 'campus_usc_core.public_web', 'campus_usc_core.exam_catalog',
  'campus_usc_core.class_timetables', 'campus_usc_core.degree_catalog',
  'campus_usc_core.study_plans', 'campus_usc_core.credentials', 'campus_usc_core.service',
  'campus_usc_core.campus', 'campus_usc_core.session_auth', 'campus_usc_core.system_browser',
  'mcp.server.fastmcp', 'mcp_usc.server', 'mcp_usc.http_app',
]
imports = {}
for name in mods:
    try:
        importlib.import_module(name)
        imports[name] = {'ok': True}
    except BaseException as exc:
        imports[name] = {'ok': False, 'error': f'{type(exc).__name__}: {exc}'[:200]}

result = {'imports': imports, 'runtime': {}}

from mcp_usc.http_app import HttpOptions, create_app
app = create_app(HttpOptions(verifier=('plain', 't' * 40), allow_writes=False, serverless=True))
result['runtime']['create_app'] = {'ok': True, 'type': type(app).__name__}

import httpx
result['runtime']['httpx_version'] = httpx.__version__

# Salida a internet: el motor la necesita y WASM no tiene sockets.
try:
    httpx.get('https://www.usc.gal/', timeout=5)
    result['runtime']['egress'] = {'ok': True}
except BaseException as exc:
    import traceback
    result['runtime']['egress'] = {
        'ok': False,
        'error': f'{type(exc).__name__}: {exc}'[:200],
        'where': traceback.format_exc().strip().splitlines()[-2:],
    }

for name, statement in {
    'threading': "import threading; threading.Thread(target=lambda: None).start()",
    'subprocess': "import subprocess; subprocess.run(['true'])",
    'file_write': "open('/tmp/sonda.txt', 'w').write('x')",
}.items():
    try:
        exec(statement)
        result['runtime'][name] = {'ok': True}
    except BaseException as exc:
        result['runtime'][name] = {'ok': False, 'error': f'{type(exc).__name__}: {exc}'[:160]}

json.dumps(result, ensure_ascii=False)
`);

const asgi = await py.runPythonAsync(`
import asyncio, json

async def serve():
    ready = asyncio.Event()
    stop = asyncio.Event()

    async def receive():
        if not ready.is_set():
            return {'type': 'lifespan.startup'}
        await stop.wait()
        return {'type': 'lifespan.shutdown'}

    async def send(message):
        if message['type'] in {'lifespan.startup.complete', 'lifespan.startup.failed'}:
            ready.set()

    task = asyncio.ensure_future(app({'type': 'lifespan', 'asgi': {'version': '3.0'}}, receive, send))
    await ready.wait()

    async def request(path, method='GET', headers=(), body=b''):
        scope = {
            'type': 'http', 'asgi': {'version': '3.0'}, 'http_version': '1.1',
            'method': method, 'path': path, 'raw_path': path.encode(), 'query_string': b'',
            'root_path': '', 'scheme': 'https',
            'headers': [(k.lower().encode(), v.encode()) for k, v in headers],
            'client': ('127.0.0.1', 1234), 'server': ('testserver', 443),
        }
        inbox = [{'type': 'http.request', 'body': body, 'more_body': False}]
        sent = []

        async def req_receive():
            return inbox.pop(0) if inbox else {'type': 'http.disconnect'}

        async def req_send(message):
            sent.append(message)

        await app(scope, req_receive, req_send)
        status = next(m['status'] for m in sent if m['type'] == 'http.response.start')
        payload = b''.join(m.get('body', b'') for m in sent if m['type'] == 'http.response.body')
        return status, payload

    health = await request('/healthz')
    unauth = await request('/mcp', 'POST', [('content-type', 'application/json')],
                           b'{"jsonrpc":"2.0","id":1,"method":"tools/list"}')
    listed = await request('/mcp', 'POST',
        [('content-type', 'application/json'),
         ('accept', 'application/json, text/event-stream'),
         ('authorization', 'Bearer ' + 't' * 40)],
        json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': 'tools/list'}).encode())

    stop.set()
    try:
        await asyncio.wait_for(task, timeout=2)
    except BaseException:
        pass
    tools = json.loads(listed[1].decode()).get('result', {}).get('tools', [])
    return json.dumps({
        'ok': True, 'health': health[0], 'unauthenticated': unauth[0],
        'tools_list': listed[0], 'tools': len(tools),
        'bytes_health': len(health[1]), 'bytes_tools_list': len(listed[1]),
    })

await serve()
`);

const resultado = JSON.parse(base);
resultado['runtime']['asgi'] = JSON.parse(asgi);
log('asgi', asgi);
console.log(JSON.stringify(resultado, null, 1));
