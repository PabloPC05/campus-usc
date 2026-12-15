# Plan de la beta voluntaria

Fase 6 de la hoja de ruta. Voluntaria, pequeña y con la prioridad puesta en
quien estudia **solo con un iPad o un iPhone**, porque es el perfil para el que
el proyecto todavía no tiene la parte importante: leer el Campus.

Este documento es el detalle operativo. El resumen público está en
`web/sitio/beta/` y `web/sitio/gl/beta/`.

## Objetivo

Saber si el camino sin terminal sirve para algo real, y qué falta exactamente,
sin recoger datos académicos. La beta no anuncia una solución: mide un problema.

Preguntas que debe responder:

1. ¿Se instala y se entiende sin ayuda, en un móvil, en menos de dos minutos?
2. ¿Queda claro que hoy no puede leer el Campus? Es decir, ¿la honestidad del
   sitio evita expectativas falsas o las crea?
3. ¿La lista local sustituye a algo útil mientras no hay lectura del Campus?
4. ¿Qué hace falta, en palabras de quien lo usa, para que el móvil valga?

## Participantes

- Estudiantes de la USC con iPad, iPhone o ambos, sin ordenador propio o que
  casi no lo usan.
- Perfiles: Medicina, Enfermería y Derecho como punto de partida, más otras
  titulaciones que aparezcan. La titulación se usa para variar horarios,
  prácticas y materiales; no se recoge nada de las asignaturas.
- Entre 5 y 8 personas por perfil, 20 a 25 en total.
- Inclusión: al menos una persona que use lector de pantalla o texto muy grande,
  si se presenta voluntaria. No se excluye a nadie por titulación ni por curso.

## Qué se prueba, durante una semana

1. Añadir la guía a la pantalla de inicio desde Safari, sin ayuda.
2. Leer en la guía qué puede y qué no puede hacer el proyecto hoy.
3. Usar la lista de la semana al menos tres días, copiando a mano lo que se vea
   en el Campus.
4. Recorrer las pantallas de demostración (`web/sitio/demo/`) y decir si el flujo
   se entiende: quién autoriza, qué se concede, qué se confirma y cómo se revoca.
5. Si hay acceso puntual a un ordenador, intentar el camino del ordenador
   (`web/sitio/ordenador/`) y anotar dónde se atasca.

## Criterios de éxito, decididos antes de empezar

| Criterio | Umbral |
|---|---|
| Instalación en la pantalla de inicio sin ayuda | ≥ 80 %, en menos de 2 minutos |
| Responde bien a la pregunta de control sobre qué hace y qué no | ≥ 80 % |
| Usa la lista al menos tres días de siete | ≥ 70 % |
| Personas que acaban la semana con una incidencia bloqueante en los pasos 1 o 2 | 0 |
| Valoración media | ≥ 3,5 sobre 5 |
| Comentarios negativos publicados tal cual | 100 % |

Si no se alcanza, se publica el resultado y se cambia el diseño, no el criterio.

Pregunta de control (tres opciones, una correcta): «¿Qué puede hacer esta app con
tu Campus?». Respuesta correcta: «Nada: guarda tu lista y la guía; no lee el
Campus».

Segunda pregunta de control, sobre la demostración: «¿Ese acceso remoto funciona
hoy?». Respuesta correcta: «No: es un diseño; falta un mecanismo autorizado». Si
alguien contesta que sí, el onboarding ha fallado aunque le haya gustado, y así se
anota.

## Qué se recoge

- Modelo de dispositivo y versión del sistema.
- Paso exacto en el que se atascó y qué esperaba que pasara.
- Valoración de 1 a 5 y comentario libre, si se quiere.
- Permiso explícito para citar el comentario sin el nombre.

## Qué no se recoge, nunca

- Notas, expediente, entregas, materiales ni capturas del Campus.
- Contraseña, cookies o sesión, en ninguna forma.
- Nombre completo, si la persona prefiere no darlo.
- Nada de forma automática: no hay analítica en la app ni en el sitio.
- Datos de menores de edad sin consentimiento de quien corresponda: si aparece
  alguien así, no entra en la beta.

## Cómo se participa y cómo se sale

- Se abre una incidencia en <https://github.com/PabloPC05/campus-usc/issues> con
  el asunto `[beta]`. Si no se quiere escribir en público, se dice en la propia
  incidencia y se busca otra vía.
- Consentimiento: leer este documento y decirlo en la incidencia. Voluntario y
  revocable en cualquier momento.
- Salir: se pide en la incidencia y se borra lo aportado. No hay nada que
  desinstalar más allá de quitar el icono de la pantalla de inicio.
- Al terminar, un resumen agregado se publica en el repositorio, con los
  comentarios acordados y sin nombres si no se autorizó.

## Riesgos y cómo se tratan

| Riesgo | Tratamiento |
|---|---|
| Expectativa de que la beta «arregla» el móvil | La página y la guía dicen lo contrario tres veces, y la pregunta de control lo mide. |
| Alguien pega notas o capturas en una incidencia | Se borra y se recuerda la regla en la propia incidencia; el texto de la beta lo avisa antes. |
| Un fallo bloqueante deja a alguien sin poder seguir | Se cuenta como incidencia, se arregla o se documenta, y no cuenta como éxito. |
| Coste y tiempo de mantenimiento | Beta pequeña (20-25 personas), sin servidor, sin servicios de pago. |
| Datos de terceras personas en comentarios | Se pide no incluirlos; si aparecen, se editan antes de publicar nada. |

## Qué depende de otras fases

- Leer el Campus desde el móvil depende de la fase 7 (MCP remoto), que hoy es
  solo investigación. La beta puede medir el problema sin esa fase.
- El instalador gráfico de Claude Desktop (fase 4) no entra en la beta: hoy se
  configura con un archivo JSON en un ordenador.

## Estado

Sin abrir. No se ha contactado a nadie y no hay convocatoria pública hasta que
la web y el repositorio estén revisados.
