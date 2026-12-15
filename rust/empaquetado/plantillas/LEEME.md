# Campus USC — artefacto nativo, destino {{DESTINO}}

Este artefacto lleva **dos** binarios del **piloto Rust** del Campus USC compilados para
**{{SISTEMA}}**. Versión {{VERSION}}, protocolo {{PROTOCOLO}}, fecha de empaquetado {{FECHA}}.

| fichero | rol | qué es | bytes | arquitectura | sha256 |
| --- | --- | --- | --- | --- | --- |
| `{{MCP_RUTA}}` | `mcp-cli` | el servidor MCP y su CLI de diagnóstico | {{MCP_BYTES}} | {{MCP_ARQUITECTURA}} | `{{MCP_SHA256}}` |
| `{{UI_RUTA}}` | `ui` | la ventana de acceso y configuración | {{UI_BYTES}} | {{UI_ARQUITECTURA}} | `{{UI_SHA256}}` |

Los dos van en `bin/` y los dos son ejecutables. No hay un tercer programa, ni un intérprete, ni un
motor que instalar: son dos ficheros.

## El servidor: {{MCP_RUTA}}

Arranca como servidor MCP **por stdio** (JSON-RPC por líneas) cuando nadie le dice otra cosa: es lo
que ejecuta un cliente que sabe arrancar un proceso. Y el mismo fichero trae la CLI de diagnóstico,
que no habla con ningún cliente:

```text
{{MCP_FICHERO}}            arranca el servidor y habla MCP por stdio
{{MCP_FICHERO}} manifest   las herramientas que anuncia, en JSON
{{MCP_FICHERO}} call <herramienta> [json]   ejecuta una y escribe la respuesta
{{MCP_FICHERO}} doctor     con qué transporte y qué reloj arranca
```

{{CUANTAS}} herramientas de **solo lectura** sobre un Campus **sintético**: {{HERRAMIENTAS}}.

**No** hay sesión, ni inicio de sesión, ni cookies, ni llavero, ni token, ni red. Los datos de
cursos, eventos y notas son fixtures escritos a mano dentro del binario; la cuenta sintética es
siempre la 4242 y no existe en ningún sitio. Tampoco hay escrituras: no entrega, no envía, no
matricula y no finaliza nada.

Este binario **no es** el servidor Python del proyecto, que sigue siendo el producto y anuncia las
100 herramientas. Si lo que buscas es el Campus de verdad, este no es el paquete.

## La ventana: {{UI_RUTA}}

Es la ventana de acceso y configuración. **Se abre solo cuando la lanza una persona**: la ejecutas
tú, y entonces aparece. El servidor MCP **no la abre nunca**, ni al arrancar, ni al listar
herramientas, ni al llamar a una; el instalador tampoco la abre. Son dos binarios separados a
propósito: un servidor que se pasa el día en una terminal no arrastra un toolkit gráfico.

Dos opciones contestan y salen **sin abrir ventana**, que es lo que hace un script o una prueba:

```text
{{UI_FICHERO}} --resumen   imprime la pantalla como texto y sale
{{UI_FICHERO}} --version   imprime su nombre y su versión y sale
```

## Instalar

{{INSTALAR}}

El instalador comprueba el sha256 **de los dos ficheros** —contra `SHA256SUMS` y contra el que
declara `artefacto.json`— antes de copiar nada, y los deja en una carpeta privada de tu cuenta:

```text
{{RUTA}}
```

Lo que el instalador **no** hace, a propósito: no toca la configuración de ningún cliente, no añade
nada al `PATH`, no pide permisos de administrador y no descarga nada.

## Desinstalar

{{DESINSTALAR}}

Quita exactamente los ficheros que escribió el recibo y las carpetas que queden vacías. Si hay otra
versión instalada al lado, se queda donde está.

## Firma y notarización: el estado real

- Firma: **{{FIRMA}}**.
- Notarización: **{{NOTARIZACION}}**.

No hay certificado de desarrollador y no se ha firmado nada. Una firma de mentira daría una garantía
que no existe, así que el artefacto va sin firma y se dice. Consecuencias, que conviene saber antes de
abrir nada:

- **macOS**: Gatekeeper avisará de que el binario es de un desarrollador no identificado. Se abre con
  clic derecho → **Abrir**, o con `xattr -d com.apple.quarantine <binario>` sobre ese fichero.
- **Windows**: SmartScreen puede decir «Windows protegió tu PC». Se continúa con **Más información**
  → **Ejecutar de todas formas**.
- **Linux**: no hay firma de código de por medio; lo que hay es el sha256 de la tabla de arriba.

No desactives Gatekeeper ni SmartScreen para toda la máquina por esto: el permiso se da a este
fichero, no al sistema.

## Comprobar que lo que tienes es lo que dice

{{COMPROBAR}}

`SHA256SUMS` lleva **una línea por componente**, con su ruta relativa a la raíz del artefacto
(`bin/…`): se comprueba de una vez y desde esa raíz, con la orden de arriba. El instalador hace esa
misma comprobación —y la del `artefacto.json`— antes de copiar nada.

## Conectar un cliente

El servidor habla MCP por stdio, que es el transporte estándar: sirve para cualquier cliente que sepa
arrancar un proceso. Lo que cambia de un cliente a otro es el formato del paquete y, sobre todo, la
puerta de entrada:

- **ChatGPT Desktop**: el paquete es una carpeta de plugin (trabajo #38) y **exige catálogo**: se
  instala desde la pestaña de plugins con un catálogo personal (`marketplace.json`), no desde un ZIP
  ni desde una carpeta suelta. No hay doble clic para esto.
- **Claude Desktop**: se instala **desde su interfaz**, con un paquete `.mcpb` (trabajo #41) montado
  sobre este binario (`--runtime native --executable <ruta del binario instalado>`); no hace falta
  Python. Una entrada manual en `claude_desktop_config.json` con `command` apuntando al binario
  también arranca, pero **no está probada aquí**.

Nada de esto se ha probado en un cliente real: lo que está medido es el binario por stdio, no que un
cliente lo cargue. La ventana tampoco se integra en el cliente: es un programa aparte que se abre a
mano.

{{NOTA_CLIENTE}}

## Lo que este paquete no demuestra

- No se ha instalado en un Claude Desktop ni en un ChatGPT Desktop reales: este trabajo no modifica
  aplicaciones ni configuraciones de nadie.
- El binario del MCP está probado por stdio contra el contrato del piloto: saludo, listado, una
  llamada comparada con el dorado del oráculo y cierre limpio. Eso no es compatibilidad con el
  cliente.
- La ventana está probada como programa aparte (arranca, contesta `--resumen` y `--version` y sale);
  que se vea bien en tu escritorio no lo puede afirmar este artefacto.
- Los clientes de Linux están en preview y el de Windows ARM64 no documenta extensiones locales: si
  tu destino es uno de esos, el binario funciona y el cliente no está prometido.
- Linux enlaza contra la glibc del sistema donde se compiló (Ubuntu 24.04): en una distribución más
  antigua puede faltar una versión de glibc y el binario no arrancar.
