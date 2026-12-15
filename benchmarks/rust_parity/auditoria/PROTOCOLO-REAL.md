# Protocolo de validación real (local, con la sesión de Pablo)

**Estado: nada de esto se ha ejecutado.** No hay una sola petición a `cv.usc.es`, ni una
credencial, ni un llavero, ni una cookie, en esta rama. Lo que hay es el protocolo escrito y las
guardas que lo hacen comprobable (`auditoria/guardas.py`, 32 pruebas). La ejecución real queda
**pendiente de aprobación humana por acción**, y no empieza hasta que se cumplan las puertas de
la sección 1.

La regla que ordena todo el documento: **un permiso general no es la aprobación de una
operación concreta**. Pablo autoriza el flujo; cada acción concreta se le muestra y la aprueba
él, una por una.

## 1. Puertas que tienen que estar abiertas antes de la primera petición

| # | Puerta | Cómo se comprueba | Hoy |
| --- | --- | --- | --- |
| 1 | Integración hecha | la rama auditada es la que se va a ejecutar, y el inventario está cubierto | **no**: `rust/consolidation` no existe publicada; el piloto es `4a1d2cd` |
| 2 | Auditoría sintética de seguridad | prueba diferencial sin diferencias graves, guardas en verde | sí: 0 graves, 4 avisos declarados |
| 3 | Sesión legítima | Pablo inicia sesión él mismo, en su navegador, en su equipo | **no**: pendiente |
| 4 | Asignaturas identificadas | Pablo da los identificadores 2025/2026, y el catálogo se escribe en `guardas.json` | **no**: pendiente |
| 5 | Canal humano disponible | hay una persona que puede leer la ficha y aprobar | por acción |
| 6 | `cargo fmt/clippy/test --locked` en verde | CI y local | sí |

Si cualquiera de las seis no está, el protocolo **no empieza**. No se improvisa con «una lectura
rápida»: leer el curso en vigor ya es la primera prohibición.

## 2. Preflight: lo que se hace antes de tocar nada

1. **Catálogo autorizado.** Se escribe `guardas.json` con los identificadores que dé Pablo, su
   nombre de asignatura y `curso: "2025/2026"`. Se carga con `guardas.catalogo_de()`. Un catálogo
   vacío aborta.
2. **Curso.** `guardas.curso_academico()` sobre cada entrada. `2026/2027` no pasa, y un curso que
   no se pueda comprobar tampoco: no se deduce del nombre de la asignatura ni de una corazonada.
3. **Sin listado global.** No se pide el listado de cursos del Campus para averiguar nada. Si un
   identificador no está en el catálogo, se pregunta a Pablo: el listado del Campus arrastra el
   curso en vigor, y ese es justo el que no se abre.
4. **Acciones declaradas.** Cada efecto se declara como `guardas.Accion`: efecto, asignatura,
   objetivo exacto, descripción exacta y **cómo se deshace**. Sin reversión escrita, la acción no
   se construye.
5. **Ficha y aprobación.** Se imprime `Accion.ficha()` —efecto, asignatura, curso, objetivo, qué
   se hará, cómo se deshace y la huella de 32 caracteres— y se pide aprobación. La aprobación se
   registra con `AprobacionHumana.aprobar(..., aprobador="Pablo", huella_vista=<la mostrada>)`.
   Si la huella no coincide, no hay aprobación. Una aprobación se consume al ejecutar: la
   segunda llamada a `exigir()` falla.

## 3. Las seis acciones que el protocolo contempla

Todas, con identificador de asignatura 2025/2026 ya autorizado y aprobación humana de esa acción.

| Efecto (`guardas`) | Qué se hace | Condiciones que se comprueban antes |
| --- | --- | --- |
| `lectura_propia` | leer materiales, notas y estado propios de una asignatura del curso pasado | el curso es 2025/2026 por metadato autorizado; la asignatura está en el catálogo |
| `descarga_curso_pasado` | descargar un material propio ya visible | el fichero es del curso pasado; no se toca nada del curso en vigor |
| `entrega_test` | subir **un** fichero inocuo, con `TEST` en el nombre, a una actividad **pasada** que admita entrega nueva | no sobrescribe ninguna entrega previa; no reabre la actividad; no afecta a la evaluación; se comprueba el estado previo y se restaura |
| `finalizacion_reversible` | marcar o desmarcar la finalización manual de una actividad propia | es manual y reversible; se guarda el estado previo y se restaura al terminar |
| `cuestionario_autoevaluacion` | abrir un cuestionario **de práctica o autoevaluación**, explícitamente repetible y no evaluable | no consume intento evaluable; no responde una evaluación real; no altera nota; si hay duda, no se inicia |
| `correo_entre_direcciones_propias` | enviar un mensaje sintético entre dos direcciones propias verificadas por Pablo | sin terceros, sin CC, sin BCC; no se leen otros mensajes |

Cada fila es un techo, no un permiso: la aprobación se pide igual, y si una condición no se
puede comprobar, la acción no se ejecuta.

## 4. Lo que no se hace, ni con aprobación

- Exámenes o cuestionarios evaluados; consumir un intento; alterar una nota.
- Mensajes a profesores, compañeros o cualquier tercero; publicar en foros.
- Crear, modificar o borrar eventos de calendario.
- Sobrescribir una entrega, reabrir una actividad o cambiar su configuración.
- Acceder a cuentas o sesiones ajenas; copiar cookies o tokens del navegador personal; obtener o
  divulgar contraseñas; suplantar un cliente OAuth; sortear MFA o el consentimiento.
- Contactar con la USC por cualquier vía, o abrir un acceso remoto.
- Cualquier acción que pueda notificar o perjudicar a un tercero: si se atisba, se para.

Estas están en `guardas.EFECTOS_PROHIBIDOS`, y una `Accion` con uno de esos efectos **no se
construye**: el bloqueo es de código, no de buena voluntad.

## 5. Ejecución: de una en una, y con vuelta atrás

1. Se ejecuta **una** acción aprobada. No hay lotes: si algo sale raro, el alcance del daño es
   una acción.
2. Se registra el resultado en el informe **sin datos privados**: identificador de asignatura,
   efecto, resultado (`hecho` / `no hecho` / `bloqueado`) y nada del contenido.
3. Se comprueba la reversión de lo que la tenía (entrega TEST borrada, finalización restaurada).
4. **Un efecto ambiguo no se reintenta.** Si no se sabe si la entrega se subió, se para y se
   informa: reintentar puede duplicar o sobrescribir.
5. Cualquier guarda que falle cierra el paso entero, no solo la acción: se revisa antes de
   seguir.

## 6. Qué se le muestra a Pablo en cada paso

Exactamente esto, con la huella, y nada más:

```text
acción: entrega_test
asignatura: <nombre autorizado> (<identificador>)
curso: 2025/2026
objetivo: <actividad pasada, con su identificador>
qué se hará: subir un fichero de prueba inocuo, marcado TEST, sin sobrescribir nada
cómo se deshace: borrar el fichero de prueba y comprobar que la entrega previa sigue igual
huella: <32 caracteres>
```

Si el canal humano no está disponible, la petición queda `pendiente` y **no se ejecuta**. No hay
autoaprobación, ni por `full-access`, ni por auto-approve de la herramienta: eso vale para
desarrollo, no para una acción académica.

## 7. Qué se puede afirmar cuando termine

Solo lo que se haya hecho, con su fecha y su asignatura, y con la misma separación de siempre:
una acción del curso pasado no demuestra nada sobre el curso en vigor, y cuatro herramientas no
son cien. Un informe que diga «paridad» sin haber ejecutado no es un informe, es una promesa.
