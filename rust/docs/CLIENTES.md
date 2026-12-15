# Clientes: los documentos del paquete y el `.mcpb`

Qué lleva el artefacto para que un cliente pueda cargar su servidor, qué dice cada documento, qué
variables admite, qué comprueba el verificador —y qué no— y qué sigue sin poder afirmarse. El
artefacto en sí y las otras comprobaciones están en [`DISTRIBUTION.md`](DISTRIBUTION.md); la ventana,
en [`UI-NATIVA.md`](UI-NATIVA.md).

La regla que ordena todo esto: **el paquete lleva datos, no decisiones**. Los cuatro documentos
describen el paquete y cómo arrancar el binario que va al lado; no instalan nada, no escriben la
configuración de nadie y no prometen un cliente que no se ha abierto.

## Qué hay, y dónde

| Fichero | Qué es | Quién lo lee |
| --- | --- | --- |
| `cliente/mcp.json` | la lista de servidores MCP del paquete, en el esquema `agent-plugins` 1.0.0 | un empaquetador de cliente; hoy, nadie en ejecución |
| `cliente/plugin.json` | la ficha del plugin en ese mismo esquema | un catálogo o un empaquetador de cliente |
| `cliente/manifest.json` | el manifiesto del `.mcpb`, revisión 0.4 del esquema; es el mismo documento que va dentro del paquete | el anfitrión que abre el `.mcpb`, y #41 |
| `cliente/LEEME-cliente.md` | qué es cada documento, qué no trae el paquete y qué no se ha probado | una persona |
| `<base>.mcpb` (al lado del archivo) | el paquete que Claude Desktop abre desde su interfaz: ZIP sin comprimir con dos entradas | Claude Desktop, y #41 |
| `<base>.mcpb.sha256` (al lado) | su sha256, en una línea con el formato de `shasum -c` | quien descarga |

Dentro del artefacto, los cuatro documentos viajan en `cliente/` con modo `0644`: son datos, no
ejecutables. El `.mcpb` **no** va dentro del archivo: es otro fichero publicado, y por eso tiene su
propia línea de suma y su propio hash en el manifiesto de fuera (`sha256_mcpb`), no en el de dentro.

El bloque `cliente` de `artefacto.json` dice dónde está cada documento, cuál es el nombre del paquete
de al lado y, explícitamente, lo que no se cumple: `instala_cliente: false`,
`probado_en_cliente_real: false`, `firmado: false`, `validador_oficial: "no_ejecutado"` y
`catalogo: "requerido_para_chatgpt"`. No son adornos: el verificador lee de ahí las rutas, así que el
manifiesto y los documentos no pueden discrepar sobre dónde están las cosas.

## `cliente/mcp.json`

| Campo | Valor | Por qué |
| --- | --- | --- |
| `$schema` | `https://agent-plugins.org/schemas/1.0.0/mcp.schema.json` | el mismo que ya usa `packaging/chatgpt/mcp.json` (en la rama de #38: esa carpeta no está aquí) |
| `mcpServers` | exactamente uno, `campus-usc` | un paquete, un servidor: dos obligarían a elegir y nadie elegiría |
| `.type` | `stdio` | el binario habla MCP por stdio y no abre ningún puerto |
| `.command` | `${PLUGIN_ROOT}/bin/campus-usc-mcp` (`.exe` en Windows) | el ejecutable que viaja al lado, no un intérprete |
| `.args` | `[]` | el binario arranca el servidor sin argumentos |
| `.cwd` | `${PLUGIN_ROOT}` | el servidor no necesita un directorio concreto; fijarlo a la raíz del paquete hace que no dependa de desde dónde lo arranque el anfitrión |

La variable `${PLUGIN_ROOT}` la sustituye el anfitrión por la raíz del paquete; es la única que aparece
en este documento. No hay intérprete en ninguna parte: ni `python3`, ni `runtime/arranque.py`, ni un
`-m` en `args`. Por eso el verificador mira el **texto entero** del documento y no solo el comando: la
palabra «python» no puede aparecer ni en un comentario, y si aparece, el artefacto no pasa.

## `cliente/plugin.json`

| Campo | Valor |
| --- | --- |
| `$schema` | `https://agent-plugins.org/schemas/1.0.0/plugin.schema.json` |
| `name` | `campus-usc` |
| `version` | la del artefacto |
| `description` | la frase del piloto, con el recuento que el binario anuncia |
| `author`, `homepage`, `repository`, `license` | autor, repositorio y MIT |
| `keywords` | `usc`, `moodle`, `campus-virtual`, `universidad` |
| `extensions."com.openai".interface` | `displayName` «Campus USC», descripciones, categoría `Education` y `capabilities: ["Read"]` |

`Read` es la única capacidad, y no por modestia: el piloto lee y no escribe nada, así que declarar
`Write` o `Execute` sería prometer herramientas que no existen. El verificador no se fía de la lista
de arriba: recorre el documento entero y falla si encuentra cualquier capacidad que no sea `Read`, en
el nivel que sea.

**No declara `skills` ni `onboardingSkill`.** Eso es del paquete de ChatGPT (#38) y aquí no existe. Si
algún día un documento declarara un `onboardingSkill`, el verificador exige que ese fichero esté de
verdad dentro del artefacto: una habilidad que apunta a la nada es peor que no tenerla.

## `cliente/manifest.json`

La revisión **0.4** del esquema de `.mcpb`, la misma que usa #41:

| Campo | Valor | Nota |
| --- | --- | --- |
| `manifest_version` | `0.4` | el verificador compara este campo con `0.4` y `$schema` con el del esquema 0.4 |
| `$schema` | el del manifiesto 0.4 | |
| `name` | `campus-usc-mcp-<destino>` | un paquete es un destino, y el nombre lo dice |
| `display_name` | `Campus USC (<etiqueta>)`, p. ej. «Campus USC (macOS, Apple Silicon (arm64))» | lo que ve una persona al instalar; sin esto, dos paquetes del mismo sistema se llamarían igual |
| `version` | la del artefacto | |
| `description`, `long_description` | el piloto, con el recuento anunciado | |
| `author`, `repository`, `homepage`, `license`, `keywords` | autor, repositorio, MIT y palabras clave | |
| `server.type` | `binary` | el paquete lleva un ejecutable nativo, no un intérprete |
| `server.entry_point` | `server/bin/campus-usc-mcp` (`.exe` en Windows) | ruta relativa y dentro del paquete |
| `server.mcp_config.command` | `${__dirname}/<entry_point>` | relativo al paquete, esté donde esté |
| `server.mcp_config.args` | `[]` | |
| `compatibility.platforms` | `["darwin"]`, `["win32"]` o `["linux"]` | la plataforma del destino, no su arquitectura |
| `_meta."com.pablocp05.campus-usc"` | `runtime: "native"`, `binary_version`, `target` | lo que el paquete es, para quien lo inspeccione |

No declara `icon`, ni `env`, ni `platform_overrides`. El icono, porque en este repositorio no hay
ningún icono del producto y uno que apunta a un fichero que no está es peor que ninguno. `env`,
porque el servidor no necesita ninguna variable para arrancar y no se inventan. `platform_overrides`,
porque un paquete es un destino y no hay nada que sobreescribir por plataforma.

`compatibility.platforms` no distingue arquitecturas: `macos-arm64` y `macos-x64` declaran los dos
`["darwin"]`. Por eso el `display_name` y el `name` llevan el destino: es lo único que impide que
instalar el paquete equivocado reemplace al bueno sin que nadie lo note.

## El paquete `.mcpb`

Un ZIP sin comprimir, con fecha fija en las cabeceras y **exactamente dos entradas**:

```
manifest.json                  el de arriba, en la raíz y sin carpeta por delante
server/bin/campus-usc-mcp      el binario del MCP, 0755, los mismos bytes que el componente mcp-cli
```

- Lleva el **servidor**, no la ventana: lo que un anfitrión MCP carga es un servidor, y la ventana se
  abre a mano. Tampoco lleva el LEEME ni los documentos de `cliente/`: lo que el anfitrión necesita es
  el manifiesto y el ejecutable.
- El binario que entra son **los mismos bytes** que se midieron y hashearon para el artefacto: el
  verificador compara su sha256 con el del componente `mcp-cli` y falla si no coincide. Así el paquete
  de al lado no puede llevar un binario distinto del que se verificó.
- **Un paquete, un destino.** `entry_point` es una ruta única y el ejecutable es nativo de una
  arquitectura: no hay forma de meter seis binarios y que el cliente elija. Se podría fingir un
  «universal» que solo funciona donde se construyó, y no se hace.
- El lector es propio —`stored`, sin dependencias, `unzip.rs`— porque el paquete se verifica en el
  mismo sitio donde se escribe y no se trae un descompresor de ZIP al crate.

## Las variables que se admiten, y las que no

| Variable | Dónde | Quién la sustituye |
| --- | --- | --- |
| `${PLUGIN_ROOT}` | `cliente/mcp.json` (`command` y `cwd`) | el anfitrión, por la raíz del paquete de plugin |
| `${__dirname}` | `cliente/manifest.json`, solo en `server.mcp_config.command` | el anfitrión del `.mcpb`, por la carpeta donde descomprimió |

Lo que el verificador **rechaza** en el manifiesto: `${HOME}` —no se sustituye en `mcp_config`— y
cualquier ruta absoluta, incluida una que empiece por `/`, por `file://` o por una letra de unidad de
Windows. También rechaza un `entry_point` que se salga del paquete (`..`, `//`, `\` o `:`), porque un
manifiesto que apunta fuera del bundle no es un bundle.

## Qué comprueba el verificador: cuatro de las 26

Se emiten **una vez por artefacto**, no una por componente, y siempre los cuatro nombres: si falta
algo antes de empezar —un destino que no se conoce, ningún componente `mcp-cli`— los cuatro dicen por
qué, que es más útil que un informe con dos comprobaciones y dos silencios. Las otras 22 están en
[`DISTRIBUTION.md`](DISTRIBUTION.md).

| Comprobación | Qué exige |
| --- | --- |
| `cliente mcp.json` | el documento existe y es JSON; esquema `agent-plugins` 1.0.0; un solo servidor `campus-usc`, `stdio`, con el comando `${PLUGIN_ROOT}/bin/<ejecutable>`, `args` vacío y `cwd` `${PLUGIN_ROOT}`; el fichero al que apunta está en el artefacto; y el texto no contiene «python» |
| `cliente plugin.json` | existe y es JSON; `name` `campus-usc` y `version` la del artefacto; al menos una capacidad declarada y **todas** `Read`; si declara `onboardingSkill`, el fichero existe |
| `cliente manifest.json` | existe y es JSON y cumple las reglas del manifiesto 0.4: `manifest_version`, `$schema`, `name` con el destino, `version`, `server.type` `binary`, `entry_point` relativo y dentro, `mcp_config.command` `${__dirname}/<entry_point>`, sin `${HOME}` ni rutas absolutas en ningún texto, `compatibility.platforms` con la plataforma del destino, y si declara `icon`, que esté dentro del paquete |
| `paquete .mcpb` | se encuentra al lado del archivo —junto a la carpeta desplegada o en las hermanas de su padre, un solo nivel y por nombre exacto—; se abre; trae `manifest.json` en la raíz y no en una carpeta; ese manifiesto cumple lo mismo que el de dentro; trae `server/bin/<ejecutable>` ejecutable y con el sha256 del componente `mcp-cli`; no trae entradas de basura; y su sha256 es el que declara `sha256_mcpb` |

«Basura» tiene lista cerrada: `__pycache__`, algo que acabe en `.pyc` o en `.DS_Store`, y cualquier
ruta con un tramo `.git` o `node_modules`. Un paquete que arrastra eso dentro dice de dónde salió y no
lo que es.

El verificador **no** comprueba que un cliente acepte estos documentos: comprueba que cumplen lo que
declaran cumplir y que apuntan a ficheros que existen. La diferencia entre las dos cosas es todo este
documento.

## Por qué el paquete no instala ni escribe configuración

- **Los cuatro documentos son datos.** Nadie los copia a `claude_desktop_config.json`, al `mcp.json`
  de ningún cliente, a una entrada de registro ni a una variable de entorno. Viajan con el artefacto y
  los lee quien quiera leerlos.
- **El instalador del artefacto tampoco.** Comprueba los dos hashes, copia los dos binarios a una
  carpeta de la cuenta, deja un recibo y escribe la ruta para que la persona la use donde quiera.
- **El `.mcpb` lo instala la persona** desde la interfaz de su cliente, o no lo instala. Un paquete que
  escribe la configuración de otra aplicación es un paquete que puede romperla, y además no hace falta:
  el anfitrión ya sabe leer su propio formato.
- **Ningún cliente se ha instalado, abierto ni modificado** para producir este paquete, y no hay
  cuenta, ni credencial, ni sesión detrás.
- **Se dice en los datos, no solo aquí**: `instala_cliente: false` y `probado_en_cliente_real: false`
  van en el manifiesto del artefacto, y el LEEME de `cliente/` lo repite para quien abra la carpeta.

## Lo que sigue siendo de #38 (ChatGPT Desktop)

| Cosa | De quién | Por qué |
| --- | --- | --- |
| El catálogo personal (`marketplace.json`) | #38 | ChatGPT Desktop no instala una carpeta suelta, ni un `.zip`, ni un `.mcpb`: instala **desde catálogo** |
| Las `skills` y el `onboardingSkill` | #38 | aquí no existen; si aparecieran, el verificador exigiría que el fichero estuviera |
| Publicar el paquete de cliente | #38 | no hay directorio público, ni envío, ni entrada publicada en ninguna parte |
| El runtime Python de su paquete | #38 | el de aquí no lleva intérprete: el comando es el binario nativo |

En corto: estos documentos son la costura para un empaquetador de cliente, no el paquete de ChatGPT.
Sin catálogo, en ChatGPT Desktop no hay nada que instalar.

## Lo que sigue siendo de #41 (Claude Desktop)

| Cosa | De quién | Por qué |
| --- | --- | --- |
| El **icono** del paquete | #41 | este repositorio no tiene icono del producto y el manifiesto no declara ninguno |
| El **validador oficial** de `mcpb` | #41 | no se ha ejecutado; el manifiesto lo declara con `validador_oficial: "no_ejecutado"` |
| Empaquetar el `.mcpb` con su `build.py --runtime native` | #41 | aquí se escribe el bundle con dos entradas y sus bytes ya medidos; allí se monta el paquete completo del cliente |
| La matriz de compatibilidad y `verify.py` contra un cliente | #41 | su trabajo mide el cliente; este mide el artefacto |
| La firma del bundle | #41 y la decisión de firma | nada va firmado, ni el artefacto ni el `.mcpb` |

El `.mcpb` de este artefacto es el mínimo que un anfitrión necesita —manifiesto y binario—, y está
hecho para que #41 lo pueda montar sin reescribirlo. Lo que falta no se finge: se declara.

## Límites reales por destino

| Destino | ¿El fabricante documenta cargar extensiones o plugins locales? | Qué significa |
| --- | --- | --- |
| `macos-arm64` | sí (Claude Desktop en macOS) | se construye, se verifica y se entrega con el `.mcpb` |
| `macos-x64` | sí (build universal del cliente) | igual; el paquete es x64 y eso va en su nombre |
| `windows-x64` | sí (Claude Desktop en Windows) | igual, con `.exe` dentro |
| `windows-arm64` | **no** | hay aplicación ARM64, pero no está documentado para extensiones: el binario se construye y se prueba, el cliente no se promete |
| `linux-x64` | **no** | hay Claude Desktop para Linux en beta y escritorio de ChatGPT en preview, pero ninguna página del fabricante dice que carguen `.mcpb`: `unverified` |
| `linux-arm64` | **no** | igual |

Las citas que sostienen esa columna están recogidas en `packaging/claude/README.md` (#41, en su rama:
`packaging/` no está en este árbol); la tabla de
arriba no añade ninguna promesa a lo que dicen. «Sin documentar» habla del cliente, no del binario: el
binario se construye y se verifica en su propio sistema en los seis destinos.

## Lo que no está comprobado, en orden

1. **Abrir el `.mcpb` en un Claude Desktop real** e instalar el paquete de ChatGPT con su catálogo. Es
   lo único que convierte «documentos válidos» en «compatibilidad con el cliente», y no se ha hecho.
2. **Que el anfitrión respete los permisos que lleva el `.mcpb`.** El binario va con `0755` dentro del
   ZIP; si el extractor los perdiera, no arrancaría. #41 lo tiene anotado como riesgo en sus paquetes y
   aquí no se puede comprobar.
3. **Icono y validador oficial** (#41), con lo que eso cambia del manifiesto: hoy no hay `icon` y
   `validador_oficial` dice `no_ejecutado`.
4. **Firma del bundle y del artefacto.** No hay certificado y no se finge; ver `DISTRIBUTION.md`.
5. **La decisión de publicar o no.** Hoy los paquetes son artefactos de la ejecución de CI y caducan a
   los siete días. Nada de esto es una entrega.
