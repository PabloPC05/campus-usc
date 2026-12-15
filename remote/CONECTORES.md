# Conectores: un solo OAuth, un solo servidor

Este documento fija cómo encajan los paquetes de #23 (ChatGPT) y #26 (Claude) con el gateway de
este paquete, y qué no se puede hacer sin romper la propiedad que sostiene todo lo demás: **un
emisor, una audiencia, una superficie**.

## La regla, en una frase

Un cliente (ChatGPT, Claude, un script) descubre el recurso en
`/.well-known/oauth-protected-resource/mcp`, se registra en `/register`, obtiene un token con
PKCE S256 en `/token` y lo presenta en `/mcp`. No hay ninguna otra forma de identidad, y ningún
canal tiene su propio OAuth.

| Qué | Valor |
|---|---|
| Recurso (audiencia del token) | `https://<host>/mcp` |
| Metadatos del recurso (RFC 9728) | `https://<host>/.well-known/oauth-protected-resource/mcp` |
| Metadatos del servidor de autorización (RFC 8414) | `https://<host>/.well-known/oauth-authorization-server` |
| Registro dinámico (RFC 7591) | `POST https://<host>/register` |
| Autorización | `GET https://<host>/authorize` (`resource` obligatorio, RFC 8707) |
| Token | `POST https://<host>/token` (PKCE `S256` obligatorio) |
| Revocación (RFC 7009) | `POST https://<host>/revoke` |
| Scopes | `campus.lectura` y, si se habilitan escrituras, `campus.escritura` |

## Qué se puede reutilizar de #23 y #26

| Pieza | Cómo se usa aquí |
|---|---|
| `remote/claude/connector.json` (#26) | Compatible tal cual: describe el recurso único, `oauth_dcr`, PKCE, endpoints y límites del canal. Solo cambian `issuer`/`mcp_url` por el host real |
| `remote/paquete-demo/mcp.json` (#23) | Un `mcpServers` con `streamable-http`, la URL `/mcp` y `auth.type: "oauth"` (nunca `"none"` sobre una URL protegida) |
| `remote/paquete-demo/plugin.json` (#23) | Su parte de `interface`/`review`/`publication` y sus casos negativos («aportar una credencial» debe fallar) |
| `remote/claude/desktop-mcpb.example.json` (#26) | Canal **secundario** de escritorio por stdio: es otro proceso, con la sesión del alumno en su equipo, y no debe empaquetarse junto al remoto sin decirlo |
| `MCP_REMOTO.md` §«OAuth del conector ≠ sesión de Moodle» (#16) | Es la frase que cualquier guía debe repetir: el token identifica al cliente ante este servidor, no autoriza nada en Moodle |

Ejemplos listos para copiar en [`manifiestos/`](manifiestos), con `example.invalid` y validados
por [`../tests/test_manifests.py`](../tests/test_manifests.py).

## Qué rompería el gateway único

1. **Un segundo OAuth o un `auth` distinto por canal.** Dos emisores obligan a distinguir
   audiencias, y un token del emisor A presentado en B (o el mismo token con dos `resource`)
   anula la comprobación de audiencia que hoy es una sola línea. El cliente que llegue por el
   canal con `auth` más débil sería el camino de entrada.
2. **`auth.type: "none"` sobre `/mcp`.** El validador de #23 no lo detecta como incoherencia: un
   paquete así se distribuiría y fallaría en la primera llamada, o peor, empujaría a «ya que
   estamos, quita la autenticación».
3. **Identidad sintética compartida como si fuera una cuenta.** Un sujeto fijo para todos los
   clientes deja de ser inocuo en cuanto algo real está detrás; aquí no lo está, y por eso el
   sujeto es `proveedor/principal` y el registro se niega a resolver un par que no conoce.
4. **El modo `engine` de #26.** Copiaba las herramientas reales del motor a un servidor OAuth con
   sujeto fijo y sin credencial ligada a la petición: cualquier `Bearer` acababa atendido con la
   sesión del anfitrión (variables `USC_MOODLE_*`, llavero, `credenciales.json`). Este paquete lo
   rechaza en el arranque y tiene una prueba estática de que no importa el motor.
5. **Publicar `usc.gal` desde este proceso.** La lectura pública y anónima es otra superficie
   (la lista blanca de #16), con su propio despliegue y sin identidad de estudiante. Mezclarla
   aquí haría que un token nuestro pareciera una autorización sobre contenido de la universidad.

## Escrituras desde un conector

Un conector puede llamar `preview_escritura` y `escribir`, y **no puede aprobar**: la aprobación
ocurre en `/humano/aprobar`, con una sesión de cookie que el conector no tiene ni puede obtener.
Si el despliegue no habilita escrituras (`REMOTE_WRITES_ENABLED`), ambas herramientas responden
`writes_not_available` y el catálogo del token de escritura no las lista.

La persona entra en `/humano/entrar` con su frase (configurada fuera del servidor en
`REMOTE_HUMAN_PASSWORDS`) y confirma en el navegador. El conector no tiene esa frase y las rutas
`/humano/*` rechazan su `Bearer` con un 400 explícito, así que no hay atajo: ni el modelo ni el
conector pueden abrir la sesión de aprobación.

Consecuencia práctica para una guía de alta: hay que decirle a la persona que las escrituras se
confirman **en el navegador**, no en el chat. Un conector que prometa «pide y listo» está
mintiendo, y una guía que lo insinúe rompe la única garantía que la auditoría pedía.
