# Contrato del acceso privado desde iPhone/iPad

Línea 7 del «objetivo remoto completo» de la hoja de ruta: el onboarding y las
pantallas. Este documento y su versión legible por máquina
([`contrato.json`](contrato.json)) describen **lo que el gateway MCP único ya
declara**. Todo es diseño con proveedor ficticio: no hay conexión con el Campus,
ni con la USC, ni con ninguna cuenta real.

## Esto no es una fuente de verdad

La fuente única es [`remote/manifiestos/connector.json`](../../remote/manifiestos/connector.json).
Este documento es una **vista derivada**: no declara scopes ni operaciones
propias, los repite. Si el manifiesto y esto discrepan, manda el manifiesto y lo
que hay que corregir es esto.

Concretamente, `contrato.json` se deriva así:

- los **alcances** son `auth.scopes` del manifiesto, en su orden;
- las **operaciones** son `tools`, en su orden y con su mismo nombre;
- el **título** de cada operación es el `title` de la herramienta;
- el **alcance de cada operación** sale de `readOnlyHint`: verdadero lleva a
  `campus.lectura`, falso a `campus.escritura`;
- la **confirmación** es `previa` para la escritura, porque
  `writes.requires_human_approval` es verdadero, y `ninguna` para la lectura.

Lo único que añade esta vista, y lo dice en el propio JSON, es `irreversible` y
el tope `limite_por_hora`: el manifiesto no los trae.

Una prueba del repositorio comprueba que los dos ficheros no se separan. Si
alguien cambia el manifiesto y no esta vista, falla.

## Qué se está diseñando, y qué no

Se diseña cómo un estudiante con un iPhone o un iPad podría conectar su Campus a
un asistente, autorizar **dos permisos concretos**, confirmar **cada escritura en
el navegador** y revocar el acceso cuando quiera, sin entregar su contraseña y
sin que nadie guarde su sesión en un servidor.

No se diseña —ni se va a insinuar en la web— que hoy eso funcione. El acceso
remoto está bloqueado por algo que no depende de este proyecto:

> No existe un mecanismo autorizado para que un tercero lea el Campus en nombre
> del estudiante. Moodle tiene desactivado el servicio web para aplicaciones y la
> USC no ofrece OAuth.

Mientras eso no cambie, lo que hay es: el diseño, las pantallas de demostración y
este contrato. Nada de eso se publica como disponible. No hay etiqueta, ni
release, ni despliegue.

## Un servidor, un emisor, una audiencia

Hay **un único servidor MCP**, por Streamable HTTP en `/mcp`, con **un emisor
OAuth y una audiencia**. El host de ejemplo es `gateway.example.invalid`, que
está reservado y no resuelve.

| Endpoint | Para qué |
|---|---|
| `/.well-known/oauth-protected-resource/mcp` | metadatos del recurso protegido |
| `/.well-known/oauth-authorization-server` | metadatos del servidor de autorización |
| `POST /register` | registro dinámico de cliente (DCR, RFC 7591) |
| `GET /authorize` | autorización, con PKCE S256 y parámetro `resource` obligatorio (RFC 8707) |
| `POST /token` | canje de código y refresco, con rotación |
| `POST /revoke` | revocación (RFC 7009) |
| `GET /healthz` | salud |

## Reglas que no se negocian

1. **Nunca una contraseña.** Ninguna pantalla pide la contraseña de la USC. La
   demostración no tiene ni un campo para eso.
2. **Nunca una sesión copiada a un servidor.** La sesión del Campus se queda en
   el dispositivo que la consiguió. El host del gateway debe estar libre de
   credenciales del Campus: si hay alguna, el arranque se rechaza.
3. **OAuth del conector no es autorización de la USC.** Que el asistente sepa
   quién eres no le da ningún permiso en tu Campus. Y los tokens del conector no
   viajan en la URL ni se aceptan tokens de terceros para Moodle.
4. **Dos permisos, no cinco.** `campus.lectura` viene activado; `campus.escritura`
   se concede aparte y se revoca aparte.
5. **La aprobación es humana y ocurre en el navegador.** Sin aprobación no se
   ejecuta nada.
6. **Revocación inmediata**, también de la familia de refresco.
7. **Registro local.** La auditoría vive en el dispositivo del estudiante y no se
   envía al mantenedor.
8. **Datos ficticios.** Proveedor inventado y ni un dato real en pruebas.

## Los permisos: exactamente dos

| Permiso | Qué deja hacer | Confirmación |
|---|---|---|
| `campus.lectura` | Identidad del token, asignaturas, contenido de un curso y novedades | Ninguna |
| `campus.escritura` | Describir una escritura, aplicarla si una persona la aprobó y cancelar una confirmación propia | Aprobación en el navegador, siempre |

No existen `campus.leer`, `campus.entregar`, `campus.retirar`, `campus.mensaxes`
ni `campus.marcar`: eran una propuesta anterior que el gateway no recoge. Si las
ves en algún sitio, ese sitio está desactualizado.

## Las herramientas: exactamente siete

| Herramienta | Permiso | Confirmación | ¿Vuelta atrás? |
|---|---|---|---|
| `whoami` | `campus.lectura` | No | — |
| `cursos` | `campus.lectura` | No | — |
| `contenido` | `campus.lectura` | No | — |
| `novedades` | `campus.lectura` | No | — |
| `preview_escritura` | `campus.lectura` | No: describe, no escribe | — |
| `escribir` | `campus.escritura` | Aprobación en el navegador | **No** |
| `cancelar_escritura` | `campus.escritura` | Aprobación en el navegador | Sí, retira un ticket sin usar |

No hay más herramientas. En particular, **aprobar no es una herramienta**.

## Aprobar no es una herramienta, y eso cambia lo que se le puede prometer al usuario

La aprobación humana vive fuera del catálogo, en la superficie humana del
servidor: `/humano/entrar` y `/humano/aprobar`, con cookie y CSRF. Esas rutas
responden **400 a un bearer**, a propósito.

La consecuencia hay que decirla sin rodeos: **las escrituras se confirman en el
navegador, no en el chat.** El asistente puede describir una escritura
(`preview_escritura`) y puede pedir que se aplique (`escribir`), pero la
aprobación la das tú en una página del navegador. Ningún conector de este
proyecto puede prometerte «pídelo y listo»: si te lo promete, miente o no es este
proyecto.

Si aprobar fuera una herramienta, el modelo podría aprobarse a sí mismo y la
confirmación humana sería decorativa.

La vista previa enseña, siempre: la operación, la asignatura, la tarea o el
destinatario, el archivo o el texto, el efecto y si tiene vuelta atrás.

El ticket de aprobación es opaco, de un solo uso, válido 300 segundos, ligado al
resumen criptográfico del contenido exacto, uno activo como máximo por operación,
y se invalida al usarse, al caducar, al cambiar los permisos o al revocar el
acceso. No se enseña al modelo ni se puede reutilizar.

## Estado y límites del servidor

- **Un nodo**: estado en memoria o SQLite. No hay coordinación entre máquinas y
  no hay multiinstancia.
- **No existe el modo «engine»**. Daría acceso al motor real con identidad
  sintética, así que su interruptor se rechaza al arrancar. No es una opción.
- **El acceso real al Campus está bloqueado (R1)**. No hay mecanismo autorizado,
  y esta web no lo sustituye por datos públicos.
- El servidor necesita HTTPS en el 443 para que un cliente en la nube conecte
  desde fuera.
- Nada de esto está desplegado.

## Los asistentes

| Asistente | Estado | Qué significa |
|---|---|---|
| Claude | Diseño | Conector remoto contra el gateway. Alta **personalizada**, sujeta al plan, la cuenta y la aprobación del proveedor. No es disponibilidad universal. |
| ChatGPT | Sin fecha | Plugin o conector sujeto a la aprobación y la disponibilidad del proveedor. Tampoco es universal, y no depende solo de este proyecto. |

Lo que un proveedor haya publicado sobre su plataforma es suyo y puede cambiar;
que este proyecto lo soporte es otra cosa. No hay fechas.

## Cómo se comprueba

Las pruebas del sitio:

```
python3 web/herramientas/comprobar.py
.venv/bin/python -m pytest web/pruebas -q
```

verifican que:

- los alcances y las herramientas de esta vista son **exactamente** los del
  manifiesto del gateway, en el mismo orden, y que `aprobar` no aparece como
  herramienta;
- no queda ningún alcance de la propuesta anterior;
- cada permiso aparece en la página de permisos, en los dos idiomas;
- la operación irreversible aparece nombrada en la pantalla de confirmación de la
  demostración;
- toda escritura exige confirmación;
- no hay ningún campo de contraseña, sesión, cookie ni token en ninguna página;
- la demostración se identifica como tal y nombra al proveedor ficticio;
- ninguna página presenta el acceso remoto como disponible.

Si alguien cambia el manifiesto y no esta vista —o al revés—, las pruebas fallan.
