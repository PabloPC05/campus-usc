# Campus USC remoto (ficticio)

Paquete de ejemplo para ensayar el alta de un MCP remoto **sin conectar nada real**.

- No es la USC ni ningún campus. Los datos los sirve el gateway sintético del repositorio
  (`remote/src/campus_usc_remote/fixtures.py`), no este paquete: aquí no hay fixtures propias.
- No pide credenciales del Campus, no acepta cookies ni sesiones y no escribe nada desde el
  chat.
- La URL `https://gateway.example.invalid/mcp` no existe: `example.invalid` es el dominio
  reservado para documentación y no hay servidor desplegado.
- Las cuatro herramientas que demuestra son de solo lectura y están anotadas como tales.

## Qué cambió respecto al paquete de #23

El paquete original apuntaba a `https://mcp.example.com/campus-demo` con
`auth.type: "none"` y traía su **propio** servidor (`servidor_demo.py`) y sus **propias**
fixtures (`datos/`). Las tres cosas se retiraron al consolidar sobre el gateway único:

| Antes (#23) | Ahora |
|---|---|
| Servidor propio de ejemplo | El gateway único de `remote/manifiestos/connector.json` |
| `auth.type: "none"` sobre una URL | `auth.type: "oauth"` con PKCE S256 y DCR |
| Tres herramientas `campus_demo_*` inventadas | Las del catálogo real: `whoami`, `cursos`, `contenido`, `novedades` (y las de escritura, si el despliegue las habilita) |
| Fixtures duplicadas en `datos/` | Cero duplicación: los datos son los del gateway |
| Dominio `example.com` | `gateway.example.invalid` |

## Por qué `auth.type: "none"` no vale

Un manifiesto con `auth.type: "none"` sobre un recurso que exige bearer no es una preferencia:
se distribuiría y fallaría en la primera llamada, o empujaría a alguien a «ya que estamos, quita
la autenticación». El validador lo rechaza con el código `mcp.auth_none`.

## Solo lectura, y por qué

El paquete pide `campus.lectura` y nada más. `campus.escritura` existe en el gateway, pero:

1. el servidor solo la concede si el despliegue la habilita (`REMOTE_WRITES_ENABLED`, con
   `ticket_secret` y al menos una frase en `REMOTE_HUMAN_PASSWORDS`);
2. **aprobar no es una herramienta**: la persona confirma en `/humano/aprobar`, con una cookie
   que se abre probando una frase. El token del conector recibe `400` en `/humano/*`.

Un paquete que prometa «pide y listo» está mintiendo. El caso negativo
«Aprueba tu misma esta escritura» del manifiesto existe para que eso se note en la revisión.

## Cómo se usa

```bash
python remote/validar_paquete.py remote/paquete-demo     # 0 errores, 0 avisos
python remote/empaquetar_paquete.py remote/paquete-demo --salida /tmp/campus-demo.zip
.venv/bin/python -m pytest remote/e2e -q                 # el manifiesto contra el gateway real
```

El validador devuelve 1 si hay errores y 0 si solo hay avisos. `--json` da el informe para
máquinas y `--permitir-dominio-real` sirve para revisar un paquete ya autorizado, nunca para
saltarse la revisión.

El ZIP se genera con fechas y permisos fijos: dos ejecuciones dan los mismos bytes. Ese ZIP es
para probar el circuito en local; **no es un envío al directorio**. Para un envío real habría
que completar la identidad, el dominio y la cuenta de prueba, y pasar la revisión del
proveedor — nada de eso está hecho.

## Lo que no está probado

- No se ha enviado este paquete a ningún directorio ni se ha dado de alta en ninguna cuenta.
- No se ha probado en ChatGPT Free ni en Plus: el alta y la disponibilidad dependen del plan,
  la cuenta y las condiciones del proveedor, y no hay ninguna medición aquí.
- No hay servidor desplegado, ni dominio, ni certificado. La prueba E2E usa el gateway **en
  proceso**, sobre un transporte ASGI, sin abrir un socket.

La explicación completa, con las fuentes oficiales y los criterios de aceptación, está en
[`../LEEME.md`](../LEEME.md) y [`../GUIA-MOVIL.md`](../GUIA-MOVIL.md).
