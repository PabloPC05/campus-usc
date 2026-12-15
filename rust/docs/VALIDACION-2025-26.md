# Validación real 2025/2026: qué se puede hacer, cómo se pide y qué no

Este documento es el **procedimiento** para la única persona que puede ejecutar pruebas reales
contra el Campus: el agente de validación y auditoría (`rust/validation-audit`). Nadie más ejecuta
nada real. El resto del equipo desarrolla y prueba con el proveedor simulado y entrega comandos,
contratos y criterios; no toca el Campus.

Nada de esto se ha ejecutado todavía. El código está en la rama `rust/writes-completion` y lo que
hay probado es el modelo con fixtures ficticios: **no hay ninguna prueba contra el Campus real** y
este documento no la autoriza. Autoriza un procedimiento, no una sesión.

## Qué cubre la validación, y qué no

| Acción | ¿Se puede? | Condición |
| --- | --- | --- |
| Leer materiales, notas y descargas de un curso 2025/2026 | sí | lectura propia, sin efecto |
| Entregar un archivo inocuo de prueba (`TEST`) en una entrega **nueva** | sí, con aprobación por acción | sin sobrescribir, sin reabrir, sin evaluación |
| Marcar y desmarcar la finalización manual de un módulo propio | sí, con aprobación por acción | reversible; se restaura el estado previo |
| Enviar un mensaje | **no** | prohibido en validación |
| Abrir una discusión en un foro | **no** | prohibido en validación |
| Crear, modificar o borrar eventos de calendario | **no** | prohibido en validación |
| Cualquier operación de cuestionario | **no** | bloqueada por diseño, también en validación |
| Auto-finalizar un curso | **no** | no es reversible por esta vía |
| Correo a profesores, compañeros o terceros | **no** | fuera de alcance, sin excepciones |

La lista es de código, no de buenas intenciones: `campus_writes::validacion::AmbitoValidacion`
responde `validacion` a cualquier otra acción, y `registro::anuncio(Modo::Validacion)` solo anuncia
las seis herramientas de entrega y finalización. Un cliente conectado en ese modo no ve el resto.

## La allowlist: cómo se cierra y por qué no se puede ampliar desde el modelo

1. **Solo 2025/2026.** `CursoAutorizado::nuevo(course_id, nombre, anio)` rechaza cualquier año que
   no sea 2025/2026 (admite `2025/2026`, `2025/26`, `2025-2026` y `2025-26`; nada más). No existe
   constructor para otro año, así que no hay ruta —ni herramienta, ni argumento, ni prompt— que
   autorice 2026/2027.
2. **Solo cursos identificados antes.** La lista se cierra al montar el motor
   (`AmbitoValidacion::nuevo`), y un `course_id` que no esté en ella aborta **antes** de leer
   contenido. El curso de una tarea no se toma del cable: se lee del módulo
   (`core_course_get_course_module`), porque el esquema del oráculo no lleva `course_id` en
   `replace_submission_files` ni en `submit_assignment`.
3. **Se vuelve a comprobar cada vez.** Antes de cada vista previa y de cada ejecución se lee
   `core_course_get_courses_by_field` y se exige: un único curso con ese id, el **mismo nombre** con
   el que se registró, y que los metadatos (`fullname`, `shortname`, `idnumber`) no nombren **otro**
   curso académico. Si algo de eso falla, se aborta con `codigo() == "validacion"`.

Lo que este diseño **no** puede hacer, dicho entero: si quien prepara la lista registra a mano el
curso equivocado, el metadato coincidirá y la puerta no lo notará. Por eso el paso 1 de abajo es
comprobar el nombre antes de escribir la lista.

## Antes de empezar: preparar la allowlist (sin efectos)

1. Identifica la asignatura 2025/2026 por su identificador y su nombre, con metadatos ya
   autorizados por Pablo. **No** hace falta listar cursos ni volcar contenido: basta el `course_id`
   y el nombre que Pablo indique.
2. Escribe la lista con esos dos datos y el año `2025/2026`. Si no se puede comprobar el curso por
   identificador o metadato autorizado previo, **se aborta aquí** y se documenta el bloqueo.
3. Monta el motor en `Modo::Validacion` (`Configuracion::en_validacion`) con una superficie humana
   de aprobación propia. Sin esa superficie no hay escrituras: `AprobadorAusente` responde
   `aprobacion_ausente` y no se escribe nada. El motor no se monta si el modo y la allowlist no
   encajan, y envuelve el aprobador él mismo: no hay ruta que deje la superficie humana sin el
   curso comprobado delante.
4. Comprueba que el anuncio es el esperado: seis herramientas, ninguna de mensajes, foros ni
   calendario.

## Preflight sin efecto: entrega de un archivo de prueba

Antes de pedir ninguna aprobación, ejecuta **solo** la vista previa. No escribe nada.

```
preview_replace_submission_files {
  course_module_id: <cmid de la tarea>,
  assignment_id: <opcional; si no se da, sale del módulo>,
  file_paths: ["TEST-entrega-inocua.txt"]
}
```

Qué tiene que decir la respuesta, y si algo no lo dice, **no sigas**:

- `allowed: true` y `requires_confirmation: true`;
- `course_id` es el de la allowlist y `assignment_name` es el que se comprobó;
- `status.attempt_number == 0` y `status.submission_status` distinto de `submitted`;
- `status.editable == true`, `status.locked == false`, `status.submissions_enabled == true`;
- `status.enabled_plugins` es exactamente `["file"]`;
- `files[0].sha256` es el SHA-256 del archivo de prueba y `total_bytes` coincide con su tamaño.

Si el código es `not_new_submission`, la tarea ya tiene entrega o intento anterior: **se aborta**.
No se sobrescribe, no se reabre y no se busca otra tarea para "probar igual".

El archivo de prueba es inocuo y claramente `TEST` en el nombre y en el contenido: sin datos
personales, sin datos de terceros, sin contenido académico real.

Después del preflight, la secuencia es siempre la misma y cada paso es humano:

1. Se enseña el preflight exacto a Pablo: curso, actividad, cuenta, archivos con tamaño y digesto.
2. Pablo aprueba **esa** operación. Un permiso general no es aprobación de una operación concreta.
3. Se vuelve a llamar la herramienta con el `confirmation_token` del preflight; el motor repite la
   comprobación, pide la aprobación a la superficie humana, consume el token y llama al proveedor
   **una sola vez**.
4. Se lee el estado con `mod_assign_get_submission_status` para confirmar qué ocurrió. Si la
   respuesta fue `outcome: "unknown"`, **no se reintenta**: se comprueba con una lectura.

## Finalización manual: ida y vuelta aprobada de una vez

1. Preflight `preview_update_activity_completion_status_manually` con `course_id`, `cmid` y el
   estado **actual** (`current_state`). Se registra ese estado: es el que hay que restaurar.
2. Se pide aprobación que cubra **ida y vuelta** (marcar y desmarcar) como una sola operación.
3. Se marca, se comprueba con una lectura, se desmarca y se comprueba que el estado volvió al
   registrado. Si la vuelta no se puede completar, se para todo y se avisa: el estado queda
   anotado en el registro de la operación.

## Cuestionarios

No se ejecutan. Ni siquiera una práctica repetible: el crate las rechaza por su nombre
(`quiz_requires_proven_safety`) y el procedimiento no incluye ninguna. Si alguien propone "solo
mirar" un intento, la respuesta es no: abrir un intento procesa el temporizador de Moodle.

## Aprobación: por qué el modelo no puede concederla

- El crate **no expone ninguna herramienta, argumento ni ruta** que devuelva `Decision::Aprobada`.
  La decisión solo la toma el `Aprobador` que conecta el integrador a una ventana o a una pregunta
  de terminal.
- En `Modo::Validacion` el motor envuelve ese aprobador
  (`validacion::aprobacion_validada`): si la solicitud no lleva el bloque `validacion` con el curso
  comprobado, la respuesta es una negativa. Aprobar a ciegas no es posible ni siquiera desde el
  integrador.
- La aprobación ve la petición exacta **y** la vista previa recién repetida; el token está ligado a
  esa misma vista previa, así que aprobar una cosa no aprueba otra.

## Prohibiciones de esta fase, sin excepciones

- No acceder a cuentas ni sesiones privadas fuera del flujo propio legítimo.
- No copiar cookies ni tokens del navegador personal, y no sacar sesiones del dispositivo.
- No obtener ni divulgar contraseñas; no suplantar clientes OAuth; no sortear MFA ni
  consentimiento.
- No contactar con la USC ni abrir accesos remotos.
- No enviar mensajes a profesores ni a compañeros; no publicar en foros; no tocar el calendario.
- No usar datos personales, secretos, logs ni fixtures reales en el repositorio ni en informes.
- No leer ni modificar nada de 2026/2027, ni listar cursos actuales, ni volcar contenido de cursos
  fuera de la allowlist.
- No reintentar un efecto ambiguo. No autoaprobar. Si no se puede pedir aprobación, la operación
  queda pendiente y no se ejecuta.

## Qué reportar

Mínimo, sin datos privados: identificadores de curso y actividad, la acción, el resultado
(`aplicado` / `desconocido` / `no enviado`), el código de error si lo hubo, si se restauró el estado
previo y qué queda pendiente. Ni nombres de compañeros, ni contenido de materiales, ni tokens.

## Estado real de esta rama

Lo que está probado es el modelo: 96 pruebas sintéticas en `campus-writes` (43 de módulo, 27 del
lote 2 y la validación, 4 de paridad con el oráculo, 22 de seguridad) y 114 en todo el workspace,
con `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` y
`cargo test --workspace --locked`. Eso demuestra que el modelo falla cerrado con el proveedor
simulado. **No** demuestra compatibilidad con el Campus real: falta grabar respuestas reales
anonimizadas y con consentimiento, y falta la auditoría sintética de seguridad posterior a la
integración, que es la condición previa a cualquier prueba real.
