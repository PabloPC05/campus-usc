# Procedimiento mínimo de lectura segura para el agente de validación

Este documento es el traspaso de la fase 3 al agente `rust/validation-audit`. **Solo ese agente
ejecuta pruebas contra el Campus real.** Los demás agentes de la fase desarrollan y prueban con
fixtures sintéticos y le entregan comandos, contratos y criterios, que es lo que hay aquí.

Si algo de este documento no se puede cumplir, la respuesta correcta es **no leer** y devolver el
bloqueo escrito. No hay ninguna lectura que merezca improvisar.

## 0. Lo que este documento no autoriza

No autoriza escribir, entregar, enviar, publicar, marcar, iniciar intentos, tocar calendarios ni
enviar correo. No autoriza leer cursos del curso académico en marcha. No autoriza copiar cookies,
tokens ni contraseñas de un navegador, ni suplantar un cliente OAuth, ni sortear MFA o
consentimiento, ni contactar con la USC, ni abrir accesos remotos. Cada operación **con efecto**
necesita, además de esto, una aprobación humana independiente por acción, con el destinatario, la
actividad, el curso y el contenido exactos mostrados antes. Un permiso general no es aprobación
técnica de una operación concreta, y el agente no se la puede dar a sí mismo.

## 1. Antes de la primera lectura: la lista, y solo la lista

La autorización es un fichero escrito por Pablo. Ejemplo con identificadores inventados:

```json
{
  "curso_maximo_autorizado": "2025/2026",
  "cursos": [
    { "course_id": 91001, "curso_academico": "2025/2026", "etiqueta": "asignatura A" }
  ]
}
```

Reglas que el código ya impone y que no hace falta volver a comprobar a mano:

- sin `curso_maximo_autorizado` no carga;
- una entrada con un curso académico por encima del tope, como `2026/2027`, **hace fallar el fichero
  entero**, no solo esa entrada;
- un identificador que no esté en la lista no se consulta, ni para ver si existe.

Lo que el agente **no** debe hacer nunca: construir la lista mirando las matrículas. No se pide el
catálogo de cursos del Campus para decidir cuáles son del curso pasado. La lista llega escrita; si
no llega, no hay lectura.

## 2. Comprobaciones antes de leer, en este orden

1. `cargo test --workspace --locked` en verde en el SHA que se va a validar. Si no, no se sale de
   aquí.
2. El informe de auditoría sintética de seguridad está aprobado para ese SHA. Sin eso, la validación
   real no empieza.
3. La credencial existe por el flujo legítimo del propio producto (sesión autorizada o token REST de
   mínimo privilegio que Pablo haya configurado). No se lee de un navegador, ni de un llavero ajeno,
   ni de una variable de entorno que alguien haya dejado puesta.
4. El fichero de alcance está en disco, con el tope en `2025/2026` y las asignaturas identificadas
   **positivamente** como de ese curso por su identificador o por un metadato que la autorización ya
   incluya.

## 3. Una lectura, paso a paso

Para cada asignatura de la lista, y de una en una:

1. **Pertenencia.** La guarda se aplica sola al invocar: si el curso no está declarado, la llamada
   no llega al transporte y devuelve `el curso <id> no está declarado para la validación`. Un rechazo
   aquí es el sistema funcionando.
2. **Curso académico observado.** Antes de pedir contenido, se lee el metadato autorizado del curso
   (`courseacademicyear` o el nombre corto que ya esté en la autorización) y se compara con lo
   declarado con `Alcance::comprobar_curso_academico`. Tres desenlaces posibles, y ninguno se
   adivina:
   - coincide: se sigue;
   - no coincide: se aborta esa asignatura y se anota `curso académico distinto`;
   - no se puede leer o viene vacío: se aborta y se anota `no verificable`.
3. **Contenido.** Solo entonces se leen los materiales, las notas propias o el progreso de esa
   asignatura. Se pide lo mínimo: el listado primero, y el contenido de un elemento concreto solo si
   hace falta para la validación.
4. **Evidencia.** Se guarda lo que demuestre la paridad —nombres de herramienta, forma del JSON,
   códigos de error, recuentos— **sin** volcar contenidos, nombres de personas ni identificadores de
   terceros. Para el informe: `asignatura declarada 91001: lectura OK, 12 elementos, sin datos
   personales`.
5. **Parada.** Al primer resultado ambiguo (dos asignaturas que parecen la misma, un curso sin
   metadato legible, un error que no se sabe clasificar) se para y se documenta. No se reintenta una
   operación cuyo efecto sea ambiguo, y una lectura no se repite «por si acaso».

## 4. Qué NO se lee, aunque la guarda lo permita por identificador

- Cursos del curso académico en marcha. Ni listar, ni abrir, ni leer metadatos para clasificarlos.
- Materiales de otras personas: participantes, mensajes de terceros, foros con intervenciones ajenas,
  calificaciones de compañeros. La lista blanca autoriza asignaturas, no personas.
- Cualquier cosa que exija una escritura o un intento: cuestionarios evaluables, entregas, tareas con
  envío, actividades que se marcan al abrirlas (`inspect_submission_status`, `inspect_discussion_posts`,
  `download_course_files` en el oráculo registran vista: se tratan como escritura y quedan fuera).
- Cuestionarios: solo una práctica o autoevaluación **explícitamente repetible y no evaluable** del
  curso 2025/2026, sin consumir intento, sin responder una evaluación real y sin alterar ninguna
  nota. Ante la duda, no se inicia.
- Correo: fuera de alcance. Un mensaje sintético entre direcciones propias verificadas exige
  aprobación por acción y no forma parte de esta fase.

## 5. Lo que se devuelve

Informe mínimo, sin datos privados:

```
SHA validado: <sha>
Rama: rust/academic-completion
Comandos: cargo fmt --all --check && cargo clippy --workspace --all-targets --locked -- -D warnings
          cargo test --workspace --locked
Estado sintético: verde / rojo (con la prueba que falla)
Alcance usado: <ruta del fichero>, tope 2025/2026, N asignaturas declaradas
Lecturas reales: por asignatura, herramienta, resultado (OK / rechazo por alcance / curso distinto /
                 no verificable) y recuento de elementos. Sin contenido.
Escrituras: ninguna (o la lista de aprobaciones por acción, si alguna se autorizó aparte)
Bloqueos: qué impidió seguir y qué decisión hace falta para levantar cada uno
```

Y una frase explícita: qué **no** se ha podido comprobar. Un informe que dice «todo verde» sin decir
qué quedó sin mirar no vale.

## 6. Cuando esto no se puede cumplir

Si falta la credencial legítima, si la autorización no identifica positivamente el curso, si el
metadato no se puede leer o si el SHA no tiene auditoría sintética aprobada: **se documenta el
bloqueo y no se improvisa**. La fase se queda pendiente y se dice por qué. Es un resultado válido y
es el que este proyecto quiere leer.
