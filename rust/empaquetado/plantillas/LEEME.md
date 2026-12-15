# Campus USC — servidor MCP nativo, destino {{DESTINO}}

Este es el servidor MCP del **piloto Rust** del Campus USC compilado para **{{SISTEMA}}**.
Versión {{VERSION}}, protocolo {{PROTOCOLO}}, fecha de empaquetado {{FECHA}}.

```
sha256 del binario: {{SHA256}}
binario:            {{BINARIO}}
archivo:            {{ARCHIVO}}
arquitectura:       {{ARQUITECTURA}}
```

## Qué hay dentro, sin adornos

{{CUANTAS}} herramientas de **solo lectura** sobre un Campus **sintético**: {{HERRAMIENTAS}}.

**No** hay sesión, ni inicio de sesión, ni cookies, ni llavero, ni token, ni red. Los datos de
cursos, eventos y notas son fixtures escritos a mano dentro del binario; la cuenta sintética es
siempre la 4242 y no existe en ningún sitio. Tampoco hay escrituras: no entrega, no envía, no
matricula y no finaliza nada.

Este binario **no es** el servidor Python del proyecto, que sigue siendo el producto y anuncia las
100 herramientas. Si lo que buscas es el Campus de verdad, este no es el paquete.

## Instalar

{{INSTALAR}}

El instalador comprueba el sha256 antes de copiar nada y deja el binario en una carpeta privada de
tu cuenta:

```
{{RUTA}}
```

Lo que el instalador **no** hace, a propósito: no toca la configuración de ningún cliente, no añade
nada al `PATH`, no pide permisos de administrador y no descarga nada.

## Desinstalar

{{DESINSTALAR}}

Quita exactamente los ficheros que escribió el recibo y las carpetas que queden vacías. Si hay otra
versión instalada al lado, se queda donde está.

## Conectar un cliente

El servidor habla MCP por stdio (JSON-RPC por líneas), que es el transporte estándar: sirve para
cualquier cliente que sepa arrancar un proceso. Lo que cambia de un cliente a otro es el formato del
paquete.

- **Claude Desktop**: la vía documentada es un paquete `.mcpb` (trabajo #41 de este repositorio).
  Se monta sobre este binario con `--runtime native --executable <ruta del binario instalado>`; no
  hace falta Python. Una entrada manual en `claude_desktop_config.json` con `command` apuntando al
  binario también arranca, pero **no está probada aquí**.
- **ChatGPT Desktop**: el paquete es una carpeta de plugin (trabajo #38) y **exige catálogo**: se
  instala desde la pestaña de plugins con un catálogo personal, no desde un ZIP ni desde una carpeta
  suelta. No hay doble clic para esto.

{{NOTA_CLIENTE}}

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
- **Linux**: no hay firma de código de por medio; lo que hay es el sha256 de arriba.

No desactives Gatekeeper ni SmartScreen para toda la máquina por esto: el permiso se da a este
fichero, no al sistema.

## Comprobar que lo que tienes es lo que dice

{{COMPROBAR}}

## Lo que este paquete no demuestra

- No se ha instalado en un Claude Desktop ni en un ChatGPT Desktop reales: este trabajo no modifica
  aplicaciones ni configuraciones de nadie.
- El binario está probado por stdio contra el contrato del piloto: saludo, listado, una llamada
  comparada con el dorado del oráculo y cierre limpio. Eso no es compatibilidad con el cliente.
- Los clientes de Linux están en preview y el de Windows ARM64 no documenta extensiones locales: si
  tu destino es uno de esos, el binario funciona y el cliente no está prometido.
- Linux enlaza contra la glibc del sistema donde se compiló (Ubuntu 24.04): en una distribución más
  antigua puede faltar una versión de glibc y el binario no arrancar.
