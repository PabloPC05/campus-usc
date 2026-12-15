# Campus USC — los documentos de cliente, destino {{DESTINO}}

Este fichero viaja dentro del artefacto nativo del **piloto Rust** del Campus USC, en la carpeta
`cliente/`, junto a los tres documentos que leen los clientes. Versión {{VERSION}}, {{SISTEMA}},
{{CUANTAS}} herramientas de solo lectura sobre un Campus sintético: {{HERRAMIENTAS}}.

## Por dónde empieza una persona: la ventana

`{{UI_RUTA}}` es la ventana de acceso y configuración del piloto, y **es el camino de la persona**: la
lanzas tú, cuenta lo que hay dentro y sale. El servidor MCP no la abre nunca.

Los instaladores de la carpeta del artefacto (`instalar.sh` en macOS y Linux, `instalar.ps1` en
Windows) son **automatización**, no la experiencia final: copian `{{MCP_RUTA}}` y `{{UI_RUTA}}` a una
carpeta tuya, comprueban sus hashes contra `SHA256SUMS` y contra `artefacto.json`, y dejan un recibo
para desinstalar. Ninguno de los dos declara el servidor en ningún cliente.

## Qué es cada documento

| fichero | qué es |
| --- | --- |
| `{{CLIENTE_MCP}}` | la lista de servidores MCP del paquete, en el esquema `agent-plugins` 1.0.0. Un solo servidor, `campus-usc`, por `stdio`, que arranca `{{MCP_RUTA}}`: `command` es `${PLUGIN_ROOT}/bin/…`, `args` va vacío y `cwd` es `${PLUGIN_ROOT}`. Sin intérprete, sin Python y sin rutas absolutas |
| `{{CLIENTE_PLUGIN}}` | la ficha del plugin en el esquema `agent-plugins` 1.0.0: nombre `campus-usc`, versión {{VERSION}}, descripción del piloto, autor, repositorio, licencia MIT y la interfaz (`Campus USC`, categoría `Education`) con una sola capacidad, `Read`, porque el piloto solo lee. No declara `skills` ni `onboardingSkill`: eso es de #38 y aquí no existe |
| `{{CLIENTE_MANIFEST}}` | el `manifest.json` del `.mcpb`, revisión 0.4 del esquema: `server.type` `binary`, `entry_point` relativo al paquete y `mcp_config.command` `${__dirname}/…`. Sin `env`, sin `platform_overrides` (un paquete es un destino) y sin `${HOME}` |
| `{{CLIENTE_LEEME}}` | esto mismo |
| `{{MCPB}}` | el paquete de Claude Desktop, **al lado del artefacto y no dentro**: un ZIP sin comprimir con exactamente dos entradas, `manifest.json` en la raíz y `server/bin/…` con los mismos bytes que el componente `mcp-cli` |
| `{{MCPB_SUMA}}` | su sha256, en una línea con el formato de `shasum` |

## Lo que este paquete no trae

- **No trae catálogo.** No hay `marketplace.json`, ni un índice de plugins, ni una entrada publicada
  en ningún sitio: son documentos sueltos dentro del artefacto.
- **No trae icono.** Este repositorio no tiene ningún icono del producto y no se finge uno: el
  manifiesto del `.mcpb` **no declara `icon`**, porque un `icon` que apunta a un fichero que no está
  es peor que no declararlo.
- **No está firmado ni notarizado.** Firma: **{{FIRMA}}**. Notarización: **{{NOTARIZACION}}**. No hay
  certificado de desarrollador en el repositorio y no se ha firmado nada; el `.mcpb` viaja tal cual.
- **No hay nada probado en un cliente real.** Lo medido es el binario por stdio —saludo, listado,
  una llamada comparada con el dorado del oráculo y cierre limpio— y los documentos de este paquete
  contra su esquema. Que un cliente lo cargue no lo ha comprobado este artefacto.

## Lo que cada cliente exige

- **ChatGPT Desktop**: exige **catálogo**. Se instala desde la pestaña de plugins con un catálogo
  personal (`marketplace.json`), que es del trabajo #38, y no desde un ZIP ni desde una carpeta
  suelta: estos documentos no bastan por sí solos.
- **Claude Desktop**: instala **desde su interfaz**, abriendo el paquete `.mcpb`. El `.mcpb` de este
  artefacto lleva el binario nativo dentro, así que no hace falta Python en el equipo. Falta el
  paso de #41 —empaquetarlo con su icono y pasarlo por el validador oficial de `mcpb`—, que aquí no
  se ha hecho (`validador_oficial: no_ejecutado`).

## Lo que este paquete no hace

**No declara nada en la configuración de nadie.** No escribe `claude_desktop_config.json`, ni
`mcp.json` de ningún cliente, ni una entrada de registro, ni una variable de entorno: los documentos
de `cliente/` son datos que viajan con el artefacto y que un empaquetador de cliente puede leer.
Ningún cliente se ha instalado, abierto ni modificado para producir este paquete.

Artefacto del que forma parte esta carpeta: `{{ARCHIVO}}`, del {{FECHA}}, protocolo {{PROTOCOLO}}.
