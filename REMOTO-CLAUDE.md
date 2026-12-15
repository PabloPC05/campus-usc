# Conector remoto de Claude: el Campus desde el iPhone y el iPad

Documento del **canal Claude** sobre el gateway único de este repositorio. No hay servidor
desplegado, no hay cuenta conectada y no se ha enviado nada a ningún directorio.

La matriz de planes, la distinción entre **alta personalizada** y **publicación pública**, y el
guion de prueba en iPad están en [`remote/GUIA-MOVIL.md`](remote/GUIA-MOVIL.md). Aquí solo va
lo que es propio de este canal, para no tener el mismo texto dos veces y que las dos copias
acaben diciendo cosas distintas.

## 1. Qué cambió respecto a #26

| Pieza de #26 | Destino |
|---|---|
| `remote/claude/connector.json` | Se queda, como **vista del canal** sobre `remote/manifiestos/connector.json`: ya no repite catálogo, scopes ni coste |
| `remote/claude/desktop-mcpb.example.json` | Se queda como canal **secundario** de escritorio, con su `entry_point` corregido a `mcp/src/mcp_usc/server.py` |
| `remote/claude/README.md` | Reescrito: apunta al gateway y explica el canal |
| `mcp/src/mcp_usc/claude_connector.py` | **Retirado.** Era un segundo servidor, y su modo `engine` servía las herramientas reales del motor a cualquier `Bearer` con la sesión del anfitrión |
| `mcp/tests/test_claude_connector.py` | **Retirado** con él: probaba el servidor retirado |

El modo `engine` no se incorpora y no se puede arrancar: `config.reject_engine_environment`
falla con `REMOTE_ALLOW_ENGINE`, `REMOTE_ENGINE_MODE`, `MCP_USC_CONNECTOR_MODE=engine` o
`MCP_USC_CONNECTOR_PUBLIC`, y también si el host tiene credenciales del Campus
(`USC_MOODLE_SESSION`, `USC_MOODLE_TOKEN`, `USC_CREDENTIALS_FILE`…). Hay además una prueba
estática (`remote/tests/test_no_engine.py`) que recorre el AST y comprueba que ningún módulo
importa `campus_usc_core` salvo `domain`.

## 2. El paquete de ejemplo

| Fichero | Qué es |
|---|---|
| [`remote/claude/connector.json`](remote/claude/connector.json) | Vista del canal: `oauth_dcr`, PKCE S256, callback de Claude, rangos de salida y enlaces |
| [`remote/claude/desktop-mcpb.example.json`](remote/claude/desktop-mcpb.example.json) | MCPB de escritorio: **otro proceso**, por stdio, con la sesión del alumno en su equipo |
| [`remote/manifiestos/connector.json`](remote/manifiestos/connector.json) | El contrato único: URL del recurso, emisor, endpoints, siete herramientas y dos scopes |

El canal **no repite** el contrato. Lo hereda, y
[`remote/e2e/test_paquetes.py`](remote/e2e/test_paquetes.py) comprueba que coinciden: si el
canal declara un `mcp_url`, un endpoint o un scope que el contrato no dice, la prueba falla.
Duplicar el catálogo en dos ficheros es cómo se acaba publicando una herramienta que ya no
existe.

Los dos canales no se confunden: el remoto es un servidor HTTP en un host, con OAuth propio e
identidades ficticias; el de escritorio lanza `python -m mcp_usc` en el equipo de la persona,
con su sesión y sin OAuth. Empaquetarlos juntos haría creer que son el mismo producto.

## 3. Alta desde Safari en iPhone o iPad

Los pasos y los requisitos de plan están en
[`remote/GUIA-MOVIL.md`](remote/GUIA-MOVIL.md) §4. Lo propio de este canal:

- la URL de retorno que hay que admitir es `https://claude.ai/api/mcp/auth_callback`;
- con cliente propio, esa URL se registra; con DCR, se registra sola en `/register`;
- el servidor tiene que ser alcanzable por **HTTPS en el 443** desde las direcciones de salida
  de Anthropic, porque Claude conecta desde su nube y no desde el dispositivo;
- el alta personalizada **no** es publicación: que funcione en una cuenta no lista el conector
  en ningún directorio.

## 4. OAuth, punto por punto

El contrato del gateway y lo que Claude espera coinciden en lo que importa:

| Requisito | Dónde está |
|---|---|
| Metadatos del recurso (RFC 9728) | `/.well-known/oauth-protected-resource/mcp` |
| Metadatos del servidor de autorización (RFC 8414) | `/.well-known/oauth-authorization-server` |
| Registro dinámico (RFC 7591) | `POST /register`; el paquete declara `registrationUrl` |
| PKCE S256 obligatorio | `/authorize` y `/token`; `config.py` rechaza TTL fuera de rango |
| Audiencia (RFC 8707) | `resource` obligatorio; un `resource` distinto devuelve `invalid_request` |
| Revocación (RFC 7009) | `POST /revoke` |
| Rotación de refresco | Cada uso rota; reutilizar revoca la familia |
| Cliente público | `client_type: public`, sin secreto en el paquete |

Una diferencia que **no** se puede tapar: el OAuth del conector identifica al cliente ante
**nuestro** servidor. No es la sesión de Moodle, no es un permiso de la USC y no autoriza nada
en el Campus. Cualquier guía que lo insinúe está vendiendo otra cosa.

## 5. Escrituras: se confirman en el navegador

Un conector puede llamar `preview_escritura` y `escribir`, y **no puede aprobar**. La
aprobación ocurre en `/humano/aprobar`, con una cookie que se abre probando una frase por
`proveedor/principal`; el `Bearer` del conector recibe `400` en `/humano/*`. Consecuencias que
la interfaz tiene que decir:

- la persona confirma **en Safari**, no en el chat;
- `campus.escritura` solo se concede si el despliegue la habilita; con los valores por defecto
  el catálogo del token no lista las herramientas de escritura;
- un conector que prometa «pide y listo» miente, y una guía que lo insinúe rompe la única
  garantía que la auditoría pedía.

## 6. Directorio público de conectores

Publicar es otro trabajo y no está iniciado: exige identidad de desarrollador, verificación de
dominio, material de revisión y pasar la revisión del proveedor. El repositorio entrega el
paquete y el validador, **no** un envío. Ver `remote/GUIA-MOVIL.md` §5 y §6.

## 7. Coste

El objetivo es 5 EUR/mes y **no** es una tarifa plana. El modelo reproducible y la tabla
recalculada están en [`INFRA_REMOTO.md`](INFRA_REMOTO.md) y
[`infra/costes/modelo.py`](infra/costes/modelo.py). Aquí solo la conclusión, que se puede
verificar ejecutando el modelo: no se contrata nada y el ejemplo local no cuesta nada.

## 8. Coordinación con ChatGPT y con la web

- **ChatGPT**: mismo gateway, mismo `/mcp`, mismo `oauth_dcr`. Su paquete
  ([`remote/paquete-demo/`](remote/paquete-demo)) pide solo `campus.lectura`. Dos servidores o
  dos emisores romperían la comprobación de audiencia, que hoy es una línea.
- **Web**: el sitio de presentación no publica ni describe el gateway como si estuviera
  disponible. El estado es «bloqueado» y se dice.
- **MCP local** (#18): sin cambios. Sigue siendo otro proceso, con su propia sesión.

## 9. Seguridad y límites de este trabajo

- **Una instancia.** Estado en memoria o SQLite de un nodo (`BEGIN IMMEDIATE`). Dos máquinas
  con el mismo fichero no es un despliegue soportado.
- **Sin acceso real.** R1 de [`REMOTO.md`](REMOTO.md) sigue bloqueada.
- **Sin desplegar.** No hay fichero de despliegue, ni dominio, ni credenciales de terceros.
- **Login ficticio.** La frase del operador es la costura que un despliegue real debe
  sustituir por el login de la universidad, y es la única.
- **Rechazo de cabeceras de credencial por nombre**, no un detector de cookies: es la defensa
  documentada de #16 y no pretende ser más.

## 10. Lo que no se ha probado

- Alta en Claude en ningún plan, ni en la app de iOS ni en la web.
- Que el conector aparezca en conversaciones después del alta.
- Publicación en el directorio de conectores.
- Ningún despliegue: no hay host.
- El informe de máquina de desarrollo del proveedor: no se dispone de él
  (`remote/GUIA-MOVIL.md` §0-bis).

## 11. Lo que necesita una decisión

1. Dónde se aloja, si alguna vez se aloja: el modelo de coste dice qué cabe en 5 EUR/mes y qué
   no, y el contenedor 24/7 no cabe.
2. Si se quiere multiinstancia: hay que sustituir el backend de estado, no parchear el actual.
3. Cómo se sustituye el login ficticio por uno real **sin** custodiar sesiones del Campus: es
   el bloqueador R1 y no se resuelve con código en este repositorio.

## Referencias

- [Custom connectors using remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)
- [Authentication](https://claude.com/docs/connectors/building/authentication.md)
- [Add an unlisted connector](https://claude.com/docs/connectors/custom/add-unlisted.md)
- [Submission](https://claude.com/docs/connectors/building/submission.md)
- [IP addresses](https://platform.claude.com/docs/en/api/ip-addresses)
