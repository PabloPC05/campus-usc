# Integración: qué vino de qué PR, y qué se quedó fuera

Este documento existe porque consolidar cuatro PR sobre el gateway único sin dejar rastro de
las decisiones es la forma más segura de acabar con dos copias de todo y ninguna verdad.

Base: `stabilize/remote-unified` en **73e459e** (PR #35). Todo lo de aquí se apoya en el
contrato de [`manifiestos/connector.json`](manifiestos/connector.json): un servidor, un emisor,
una audiencia.

## La regla que decide cada fila

Se integra **por selección de fichero**, nunca por merge. Una pieza entra si (a) describe el
gateway que existe, o (b) comprueba algo que se puede ejecutar aquí. Lo que crea un segundo
servidor, un segundo OAuth o un modo de acceso real **no entra**, aunque traiga pruebas verdes.

## PR #19 `3ffe747` — web y documentación

| Pieza | Decisión |
|---|---|
| `web/sitio/**`, `web/herramientas/**`, `web/pruebas/**`, `web/README.md` | **Se integra**, con los enlaces de instalador corregidos |
| `docs/pwa.md`, `docs/plan-beta.md` | Se integra |
| `docs/remoto/contrato.json`, `docs/remoto/contrato.md` | **Se reconcilia**: pasan a ser vista derivada del contrato del gateway, no un segundo contrato |
| `mcp/tests/test_session_generation.py` (cambio de 17 líneas) | **Fuera**: no tiene relación con el remoto |

El contrato de #19 declaraba `campus.leer`, `campus.entregar`, `campus.retirar`, «cinco
permisos» y «nueve operaciones». El gateway tiene **dos** scopes y **siete** herramientas. Se
quedó el del gateway, porque es el que se ejecuta.

## PR #23 `200afd2` — paquete ChatGPT

| Pieza | Decisión |
|---|---|
| `remote/paquete-demo/plugin.json` | Se integra **reescrito**: casos de revisión contra el catálogo real, URL `example.invalid`, 5 positivos y 4 negativos |
| `remote/paquete-demo/mcp.json` | Se integra **reescrito**: un servidor, el del contrato, `auth.type: "oauth"` (antes `"none"`) |
| `remote/paquete-demo/servidor_demo.py` | **Retirado**: era un segundo servidor MCP. El único permitido es el gateway |
| `remote/paquete-demo/datos/*.json` | **Retirado**: fixtures duplicadas. Los datos sintéticos son los del gateway y el validador rechaza la duplicación con `datos.duplicado` |
| `remote/validar_paquete.py` | Se integra **adaptado**: valida contra el contrato, exige `oauth`, caza herramientas de aprobación y parámetros de consentimiento, y añade el modo **canal** |
| `remote/empaquetar_paquete.py` | Se integra tal cual: ZIP reproducible, fechas y permisos fijos |
| `remote/tests/test_validar_paquete.py`, `test_servidor_demo.py`, `test_empaquetar_paquete.py` | **Sustituidos** por `remote/e2e/test_paquetes.py`, que prueba las reglas nuevas y los controles negativos. Mantener los antiguos habría fijado el comportamiento que se retira |
| `remote/GUIA-MOVIL.md`, `remote/LEEME.md` | Se integran **reescritos** |

## PR #26 `81d3ef4` — canal Claude

| Pieza | Decisión |
|---|---|
| `remote/claude/connector.json` | Se integra como **vista del canal**: ya no repite catálogo, scopes ni coste; los hereda del contrato y una prueba lo comprueba |
| `remote/claude/README.md` | Se integra reescrito |
| `remote/claude/desktop-mcpb.example.json` | Se integra con el `entry_point` corregido (`mcp/src/mcp_usc/server.py`); es canal **secundario** y se dice |
| `REMOTO-CLAUDE.md` | Se integra reescrito: sin modo `engine`, sin promesas de disponibilidad |
| `mcp/src/mcp_usc/claude_connector.py` | **Retirado**: segundo servidor, y su modo `engine` servía el motor real a cualquier `Bearer` |
| `mcp/tests/test_claude_connector.py` | **Retirado** con él |

## PR #27 `866c03e` — infraestructura y coste

| Pieza | Decisión |
|---|---|
| `infra/costes/modelo.py` | Se integra **corregido**: la tabla sale del modelo y el contenedor 24/7 incluye CPU (D-01 y D-02 de #32) |
| `infra/Dockerfile`, `infra/compose.yaml`, `infra/cloud-run/service.yaml` | Se integran como configuración local **no validada** y sin credenciales |
| `infra/cloudflare/worker.py`, `infra/cloudflare/wrangler.jsonc` | Se integran como configuración local **no validada**. La compatibilidad del gateway Python ASGI con Workers **no está demostrada** y no se afirma |
| `infra/sondas/*` | Se integra como medición de lo que mide; no demuestra que el gateway corra en Workers |
| `infra/simulador/moodle_falso.py` | **Retirado**: un segundo servidor HTTP que finge ser Moodle contradice el diseño del gateway, cuyo proveedor es en proceso y sin red |
| `INFRA_REMOTO.md` | Se integra **corregido** en coste, límites, arranques en frío y protección |
| `infra/tests/test_infra_remota.py` | Se integra adaptado a las correcciones |
| `mcp/README.md` (5 líneas) | **Fuera**: no aporta |

## Lo que no se toca

`core/`, `src/`, `mcp/` (salvo los dos ficheros retirados que nunca entraron), `constraints.txt`,
`pyproject.toml` de la raíz, y las ramas ajenas. El código del gateway, su OAuth y su estado
son de otro agente: si algo aquí necesitara un cambio ahí, se reporta el contrato en vez de
tocarlo.

## Efecto sobre los PR de origen

Este PR **subsume** #19, #23, #26 y #27 en lo que respecta al remoto: sus piezas reutilizables
están aquí, adaptadas, y sus duplicados no. No se cierra ninguno; la decisión es de quien los
abrió. #30 no se subsume: su trabajo es la distribución del instalador y aquí solo se aplica su
criterio a los enlaces de la web.
