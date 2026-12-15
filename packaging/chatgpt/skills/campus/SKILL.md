---
name: campus
description: Contesta preguntas sobre el Campus Virtual de la USC (horario, entregas, avisos, calificaciones, materiales, exámenes) con las herramientas del servidor MCP local campus-usc. Úsala cuando el estudiante pregunte por sus asignaturas, sus tareas, sus notas o sus mensajes del Campus.
---

# Campus USC

Este paquete no habla con el Campus por su cuenta: reenvía las herramientas del servidor MCP
local del proyecto (`mcp-usc`) que el estudiante ya tiene instalado en su ordenador. Nada sale
de esa máquina, y la sesión es la del navegador del estudiante.

## Antes de la primera llamada útil

1. Llama a `campus_plugin_estado`. Devuelve si el motor local está disponible y su versión.
2. Si `motor.disponible` es `false`, no improvises: dile al estudiante el `motivo` tal cual, y
   ofrécele `campus_plugin_instrucciones` para seguir los pasos. Sin motor no hay datos del
   Campus, y no hay forma de inventarlos.
3. Si el motor está disponible pero una lectura responde que falta la sesión, pide
   `campus_plugin_instrucciones` y guía al estudiante al acceso oficial (sección *Acceso*).

## Cómo trabajar

- **Una lectura, una herramienta.** Para «¿qué tengo esta semana?» empieza por las herramientas
  de solo lectura que anuncia el servidor (`get_my_*`, `list_*`) y no encadenes escrituras.
- **Los identificadores vienen de una lectura anterior.** No inventes `course_id`, `cmid` ni
  `submission_id`: si faltan, haz primero la lectura que los devuelve.
- **Anota la versión del motor** que dio `campus_plugin_estado` cuando el resultado dependa de
  ella; sirve para explicar una diferencia entre dos equipos.
- **Fecha y hora.** Usa lo que devuelve el Campus, no lo que recuerdes: el horario y las
  fechas de entrega son datos, no conocimiento general.

## Escrituras

El servidor expone vistas previas (`preview_*`) y acciones con efecto. Para cualquier acción con
efecto:

1. Ejecuta la vista previa que corresponda y enseña **qué** va a cambiar.
2. Pide confirmación explícita en el mismo mensaje, con la vista previa delante.
3. Solo entonces llama a la herramienta que escribe.

Nunca encadenes dos escrituras sin confirmación entre ellas, y nunca des por hecho que una
entrega se ha enviado: comprueba el resultado que devuelve la herramienta.

## Acceso y credenciales

- **No pidas la contraseña, ni el usuario, ni un código MFA.** El acceso es el flujo oficial del
  proyecto: la ventana de `campus login`, en el navegador del estudiante.
- **No leas cookies, `cookies.txt`, llaveros ni perfiles de navegador**, ni siquiera para
  «comprobar si hay sesión». Para eso está `auth_status` del motor, que no enseña secretos.
- Si el estudiante pega una credencial en el chat, no la repitas, no la guardes y dile que la
  cambie.

## Lo que este paquete no hace

- No descarga, no instala y no actualiza el motor: eso es el instalador del proyecto.
- No funciona en ChatGPT web ni en hilos en la nube: es **Desktop only**, porque ejecuta un
  programa local.
- No promete paridad con la web del Campus: publica lo que el motor publicado anuncia. Si una
  herramienta no está en el listado, no existe para ti.

## Cuando algo falla

| síntoma | qué decir |
|---|---|
| `motor_no_disponible` | falta el motor local; pasos en `campus_plugin_instrucciones` |
| `sin_respuesta_del_motor` | el motor arrancó y no contestó; reinicia ChatGPT Desktop y reintenta |
| error del Campus con `session` | la sesión caducó; vuelve al acceso oficial |
| herramienta inexistente en el listado | no la inventes; di qué herramientas hay |
