# Contrato del acceso privado desde iPhone/iPad

Línea 7 del «objetivo remoto completo» de la hoja de ruta: el onboarding y las
pantallas. Este documento y su versión legible por máquina
([`contrato.json`](contrato.json)) son el contrato que implementan las demás
líneas. **Todo es diseño con proveedor ficticio**: no hay conexión con el
Campus, ni con la USC, ni con ninguna cuenta real.

## Qué se está diseñando, y qué no

Se diseña cómo un estudiante con un iPhone o un iPad podría conectar su Campus a
un asistente, autorizar **permisos concretos**, confirmar **cada operación que
escribe** y revocar el acceso cuando quiera, sin entregar su contraseña y sin que
nadie guarde su sesión en un servidor.

No se diseña —ni se va a insinuar en la web— que hoy eso funcione. El acceso
remoto está bloqueado por algo que no depende de este proyecto:

> No existe un mecanismo autorizado para que un tercero lea el Campus en nombre
> del estudiante. Moodle tiene desactivado el servicio web para aplicaciones y la
> USC no ofrece OAuth.

Mientras eso no cambie, lo que hay es: el diseño, las pantallas de demostración y
el contrato que las demás líneas pueden implementar. Nada de eso se publica como
disponible.

## Reglas que no se negocian

1. **Nunca una contraseña.** Ninguna pantalla pide la contraseña de la USC. La
   demostración no tiene ni un campo para eso.
2. **Nunca una sesión copiada a un servidor.** La sesión del Campus se queda en el
   dispositivo que la consiguió.
3. **OAuth del conector no es autorización de la USC.** Que el asistente sepa
   quién eres no le da ningún permiso en tu Campus. Se dice con esas palabras. Y,
   como fija el diseño de `MCP_REMOTO.md` (PR #16, spec MCP 2026-07-28): los
   tokens del conector no viajan en la URL y no se aceptan tokens de terceros
   para Moodle.
4. **Permisos por separado.** Leer es lo único que viene activado; escribir
   (entregar, retirar, mensajes, marcar) se activa de uno en uno y se puede
   revocar de uno en uno.
5. **Confirmación humana por operación.** Toda escritura lleva vista previa y un
   testigo de un solo uso, ligado al contenido exacto. Sin testigo no se ejecuta.
6. **Revocación inmediata.** Desde el conector, desde el asistente o desde el
   registro de la cuenta.
7. **Registro local.** La auditoría vive en el dispositivo del estudiante y no se
   envía al mantenedor.
8. **Nada de datos reales en pruebas.** Datos inventados y proveedor ficticio.

## Los permisos

| Permiso | Qué deja hacer | Confirmación |
|---|---|---|
| `campus.leer` | Entregas, notas, avisos, foros, lista de materiales y calendario | Ninguna |
| `campus.entregar` | Subir un archivo a una tarea y enviarlo para cualificar | Previa, siempre |
| `campus.retirar` | Retirar una entrega ya subida | Previa, siempre |
| `campus.mensaxes` | Mensaje privado o respuesta en un foro | Previa, siempre |
| `campus.marcar` | Marcar notificaciones y avisos como leídos | Previa, siempre |

Cada permiso se puede conceder y revocar por separado. `campus.leer` es el único
que viene activado al autorizar.

## Las operaciones y su confirmación

Nueve operaciones, las mismas que ya existen en el CLI y el servidor local, para
no inventar una paridad que no hay:

| Operación | Permiso | Confirmación | ¿Vuelta atrás? |
|---|---|---|---|
| `listar_entregas` | `campus.leer` | No | — |
| `ver_notas` | `campus.leer` | No | — |
| `listar_materiais` | `campus.leer` | No | — |
| `entregar_arquivo` | `campus.entregar` | Vista previa + testigo | Sí, hasta enviarla |
| `enviar_para_cualificar` | `campus.entregar` | Vista previa + testigo | **No** |
| `retirar_entrega` | `campus.retirar` | Vista previa + testigo | **No** |
| `escribir_mensaxe` | `campus.mensaxes` | Vista previa + testigo | **No** |
| `responder_foro` | `campus.mensaxes` | Vista previa + testigo | **No** |
| `marcar_notificacion` | `campus.marcar` | Vista previa + testigo | Sí |

La vista previa enseña, siempre: la operación, la asignatura, la tarea o el
destinatario, el archivo o el texto, el efecto y si tiene vuelta atrás.

El testigo es opaco, de un solo uso, válido 300 segundos, ligado al resumen
criptográfico del contenido exacto, uno activo como máximo por operación, y se
invalida al usarse, al caducar, al cambiar los permisos o al revocar el acceso.
No se enseña al modelo ni se puede reutilizar.

## Qué necesito de las otras líneas

- **remoto 2 (aislamiento multiusuario y OAuth):** códigos de autorización con
  PKCE, aislamiento por cuenta, rotación de tokens y un endpoint de revocación que
  responde «revocado» en el acto. Sin eso, la pantalla de revocación de la
  demostración es una promesa vacía.
- **remoto 4 (escrituras seguras):** vista previa, testigo, claves de
  idempotencia y el catálogo de operaciones irreversibles de arriba. Los nombres y
  los límites están en `contrato.json`.
- **remoto 5 (ChatGPT):** qué permisos puede pedir un plugin y qué exige su
  revisión, para no enseñar una pantalla de consentimiento que la plataforma no
  admitiría.
- **remoto 6 (Claude):** cómo se registra el conector remoto y qué texto de
  consentimiento acepta su pantalla.

Lo que esta línea aporta a las demás: el contrato, las nueve operaciones con su
nivel de confirmación, y las pantallas de onboarding en castellano y gallego con
sus pruebas.

## Cómo se comprueba

Las pruebas del sitio (`python3 -m unittest discover -s web/pruebas`) verifican
que:

- cada permiso del contrato aparece en la página de permisos, en los dos idiomas;
- cada operación irreversible aparece en la pantalla de confirmación de la
  demostración;
- toda escritura del contrato exige confirmación;
- no hay ningún campo de contraseña, sesión, cookie o token en ninguna página;
- la demostración se identifica como tal y nombra al proveedor ficticio;
- ninguna página presenta el acceso remoto como disponible.

Si alguien cambia el contrato y no las pantallas —o al revés—, las pruebas fallan.
