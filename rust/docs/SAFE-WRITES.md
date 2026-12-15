# Escrituras con confirmación (`campus-writes`)

Este documento describe el crate `rust/crates/campus-writes`, que es el dueño de lo peligroso: lo
que **cambia** estado en el Campus. No está conectado al servidor MCP del piloto: entrega el motor
y un módulo de registro para que el integrador los conecte donde decida. Mientras eso no pase,
ningún cliente ve una herramienta nueva.

Lo que trae es la fase 3 del oráculo, empezada por el principio: **el modelo de confirmación
primero**, después las herramientas.

```
preview_*   ──► token ligado a (cuenta, generación, petición, contexto)   ──► se enseña al usuario
ejecutar    ──► cerrojo ──► revalidar ──► aprobar ──► reservar ──► consumir ──► escribir UNA vez
```

## Qué está portado y qué no

| Pieza del oráculo | Estado | Dónde |
| --- | --- | --- |
| `confirmations.py` (`ActionConfirmationStore`) | portado entero | `src/confirmacion.rs` |
| `security.py` (`html_to_text`) | ya estaba en el piloto | `campus_core::html` |
| `activity_actions.py` (finalización de actividad y de curso) | portado entero, 4 herramientas | `src/acciones/finalizacion.rs` |
| `contextual_actions.py` (eventos personales del calendario) | portado entero, 4 herramientas | `src/acciones/calendario.rs` |
| `local_files.py` + `_capture_confirmed_uploads` (adjuntos por digesto) | portado como modelo, **sin herramienta que lo use** | `src/adjuntos.rs` |
| `service.py` (idempotencia, negativa declarada contra desconocida) | portado lo que aplica en local | `src/idempotencia.rs`, `src/motor.rs` |
| `contextual_actions.py` (foros y Choice) | **pendiente**: lote 2 | — |
| `service.py` (`preview_message`/`send_message`) | **pendiente**: lote 2, necesita el directorio de contactos de la fase 1 | — |
| `quizzes.py`, `preview_*_quiz_*`, `*_quiz` | **bloqueado por diseño** | `src/acciones/cuestionarios.rs` |
| Escrituras con formulario HTML y `sesskey` (entregas, adjuntos de foro) | **fuera de alcance**: exige scraping con cookies | — |

Las ocho herramientas del lote 1, con el nombre exacto del oráculo:

| Vista previa | Escritura | Qué toca |
| --- | --- | --- |
| `preview_update_activity_completion_status_manually` | `update_activity_completion_status_manually` | finalización manual de un módulo propio |
| `preview_mark_course_self_completed` | `mark_course_self_completed` | auto-finalización de un curso propio |
| `preview_create_personal_calendar_event` | `create_personal_calendar_event` | evento personal del calendario |
| `preview_delete_personal_calendar_event` | `delete_personal_calendar_event` | borrado de un evento personal o de su serie |

Los cuestionarios no se anuncian y, si alguien los llama por su nombre, `despachar` responde un
rechazo explícito (`code: quiz_requires_proven_safety`). Abrir un intento hace que Moodle procese su
temporizador, guardar respuestas escribe dentro de un intento con tiempo y finalizar es
irreversible: sin un Moodle desechable donde probarlo, no se ejecutan.

## Garantías, y la prueba que las sostiene

| Garantía | Dónde está | Prueba |
| --- | --- | --- |
| La vista previa enseña exactamente lo que se va a enviar | `motor::previsualizar` | `la_vista_previa_nombra_al_propietario_y_pide_confirmacion` |
| Un token, un uso, un payload, una cuenta | `confirmacion::consumir` | `el_token_se_gasta_una_sola_vez`, `el_token_esta_ligado_a_los_parametros_exactos`, `el_token_de_otra_cuenta_se_rechaza_y_se_gasta` |
| TTL de 30 a 900 s con reloj inyectado | `confirmacion` | `un_token_caducado_no_vale`, `el_token_caduca_en_el_segundo_exacto` |
| Consumo atómico y concurrente | `Mutex` del almacén | `dos_ejecuciones_concurrentes_escriben_una_vez` |
| Revalidación TOCTOU **bajo cerrojo** | `motor::ejecutar_con_clave` | `el_token_no_salta_el_permiso_que_moodle_revoca_entre_medias`, `si_el_contexto_cambia_el_token_ya_no_vale` |
| Aprobación humana fuera del LLM | `aprobacion` | `la_aprobacion_negada_no_gasta_el_token_ni_escribe`, `sin_aprobador_no_hay_escrituras`, `la_aprobacion_ve_la_vista_previa_exacta_y_sin_el_token` |
| Solo lectura por defecto | `motor::Modo` | `en_solo_lectura_no_se_escribe_ni_con_token_valido`, `en_solo_lectura_el_anuncio_no_tiene_escrituras` |
| Idempotencia con clave; replay sin segunda escritura | `idempotencia` | `un_reintento_con_la_misma_clave_devuelve_lo_aplicado_sin_escribir_otra_vez` |
| Un efecto ambiguo no se reintenta jamás | `motor`, `idempotencia` | `un_fallo_ambiguo_se_convierte_en_desconocido_y_no_se_reintenta` |
| Una desconexión declarada **no** envenena la clave | `motor` | `una_desconexion_declarada_no_envenena_la_clave` |
| Identidad de alumno y generación de sesión | `proveedor`, `motor::ligado` | `la_identidad_de_site_info_tiene_que_ser_la_de_la_sesion`, `el_token_de_otra_cuenta_se_rechaza_y_se_gasta` |
| Cancelación (`revocar`, `revocar_todo`) | `motor` | `revocar_todo_deja_los_tokens_inservibles` |
| Adjuntos por digesto, con topes y re-verificación | `adjuntos` | `el_conjunto_aprobado_se_verifica_byte_a_byte`, `cambiar_el_conjunto_no_envia_nada`, `los_nombres_y_los_topes_son_los_del_oraculo` |
| Cuestionarios bloqueados | `acciones::cuestionarios` | `los_cuestionarios_no_se_ejecutan_ni_por_su_nombre` |
| Digestos y esquemas iguales a los del oráculo | `digesto`, `registro` | `la_serializacion_canonica_es_la_del_oraculo`, `el_catalogo_anunciado_es_el_del_oraculo_y_solo_ese` |

## El flujo, paso a paso

`Motor::ejecutar_con_clave(peticion, token, clave)`:

1. **Modo.** En `SoloLectura` devuelve `SoloLectura` y no toca nada.
2. **Validación.** Los mismos topes que la vista previa (nombres, tamaños, ids positivos). Un token
   nunca se liga a argumentos sin validar.
3. **Cerrojo.** Un `Mutex` del motor serializa a los escritores: no hay ventana entre «he
   comprobado que se puede» y «he escrito».
4. **Identidad fresca.** `proveedor.identidad()` da `userid` y **generación**; `site_info` tiene que
   decir el mismo `userid` o se aborta.
5. **Revalidación.** Se repite la vista previa contra Moodle. Si ya no está permitido, se devuelve
   `Permiso` y el token **no se gasta** (la negativa es de Moodle, no del usuario).
6. **Digesto.** Se liga `{authenticated_user_id, generation, parameters: {request, context}}` con la
   serialización canónica del oráculo más SHA-256.
7. **Idempotencia.** `reservar(clave, digesto)`; si la clave ya está aplicada, se devuelve el
   resultado guardado **sin escribir**; si está en curso, envenenada o usada con otro contenido, se
   rechaza.
8. **Aprobación.** El `Aprobador` del integrador ve la acción, la petición y el contexto exacto.
   Sin aprobador (`AprobadorAusente`) no hay escritura; una negativa tampoco gasta el token.
9. **Consumo.** `confirmacion::consumir` saca el token del mapa y compara en tiempo constante. Cualquier
   intento —bueno o malo— lo gasta.
10. **Una escritura.** `proveedor.escribir(...)` exactamente una vez, sin reintentos.
    - respuesta interpretable → `Aplicado`, con `ok` según `status` y avisos;
    - fallo `SinSesion`/`NoDisponible` → `Proveedor`, y la clave se **libera** (nada salió);
    - fallo `Incierto`, o respuesta que no se entiende → `outcome: "unknown"`, `do_not_retry: true`,
      y la clave queda **envenenada**.

Los errores llevan `codigo()` estable (`solo_lectura`, `sin_permiso`, `confirmacion_invalida`,
`aprobacion_ausente`, `idempotencia`, `bloqueada`, `proveedor`, `protocolo`, `peticion_invalida`,
`azar`) para que nadie tenga que mirar el texto.

## Contrato de integración

Este crate **no** registra nada en el servidor global. Lo que hay que conectar:

1. **Proveedor.** `ProveedorEscrituras` tiene tres métodos (`identidad`, `leer`, `escribir`).
   `SobreTransporte<T: campus_auth::TransporteCampus>` ya envuelve el transporte del agente 3: las
   lecturas y la escritura van por el mismo trait, y el motor solo llama a `escribir` una vez.
   Traducción de errores: `SinSesion` → `SinSesion`, `FuncionNoDisponible` → `NoDisponible`,
   `Protocolo` → **`Incierto`** (la respuesta no se entiende; puede haberse aplicado). Si el
   transporte real sabe distinguir mejor, que lo haga en su adaptador, no en el motor.
2. **Identidad opaca.** El motor nunca ve cookies, tokens ni llaveros: solo `userid` y generación.
   Quien abra la sesión decide cuándo sube la generación (login nuevo, cambio de cuenta).
3. **Aprobación.** Un `Aprobador` por superficie humana. Ninguna herramienta, argumento ni ruta de
   este crate concede aprobación: el modelo no puede hacerlo. En una terminal, la pregunta; en una
   ventana, el botón. `AprobadorAusente` es el valor por defecto y no escribe.
4. **Anuncio.** `registro::anuncio(modo)` devuelve el `tools/list` de este lote, copiado del
   oráculo. En `SoloLectura` salen solo las cuatro vistas previas. `registro::despachar(motor,
   nombre, argumentos)` traduce el cable a `Peticion` y llama al motor.
5. **Cierre de sesión.** Al cerrar sesión o cambiar de cuenta: `motor.revocar_todo()`. Un token vivo
   puede acuñar una escritura con la cuenta nueva.
6. **Repeticiones del transporte.** Si el camino de abajo tiene identificador de entrega, pásalo a
   `ejecutar_con_clave`; si no, `ejecutar` acuña uno. La misma clave con el mismo contenido devuelve
   el resultado ya aplicado; con otro contenido, se rechaza.
7. **Resultado desconocido.** No es un error: el cliente tiene que enseñarlo. No se reintenta desde
   aquí ni desde una herramienta; se comprueba con una lectura.

### Delta de `Cargo.toml` y `Cargo.lock` (para el integrador)

- `rust/Cargo.toml`: se añade `crates/campus-writes` a `members` y dos dependencias fijadas,
  `sha2 = "=0.11.3"` y `getrandom = "=0.3.4"`.
- `rust/Cargo.lock`: **ningún paquete nuevo**. Las dos versiones ya estaban en el grafo (las
  arrastra `rmcp`), así que el delta es una entrada `campus-writes` y sus aristas.
- Las dependencias del crate son `campus-auth`, `campus-core`, `serde_json`, `thiserror`, `sha2` y
  `getrandom`. No entra ningún cliente de red: la CI lo comprueba con `cargo tree`.
- `campus-writes` no depende de `campus-protocol`, así que el integrador puede hacer que
  `campus-protocol` dependa de él sin ciclo.

## Límites, dichos enteros

- **Las pruebas son sintéticas.** Que las 55 pruebas del crate pasen demuestra que el modelo falla
  cerrado con el proveedor simulado; **no** demuestra compatibilidad con el Campus real. Falta
  grabar respuestas reales anonimizadas y con consentimiento, como pide `MIGRATION-PRIORITIES.md`.
- **El cerrojo es local.** Serializa a los escritores de este proceso. Lo que Moodle cambie por su
  cuenta lo detectan la revalidación y el digesto del contexto, no el cerrojo.
- **El digesto canónico se compara con Python** para enteros, texto, booleanos, nulos, listas y
  objetos (`fixtures/digestos.json`). Los flotantes y los caracteres de control quedan fuera de esa
  comparación: la regla de Rust es estable, pero no se ha contrastado byte a byte. Los tokens de
  Rust no cruzan nunca al Python.
- **Los nombres de adjunto únicos se comparan con `to_lowercase`**, no con `casefold` completo:
  `ß` y `ss` no colapsan. Se documenta porque es una diferencia real con el oráculo.
- **Un pánico deja el motor inservible** (los `Mutex` se envenenan y el código no los rescata). Es el
  lado seguro del fallo: preferible a seguir escribiendo con estado a medias.
- **La aprobación se pide con el cerrojo tomado.** Un aprobador que llame al mismo motor desde otro
  hilo se bloquea; la superficie humana no debe reentrar.
- **El lote 2 no está.** Foros, Choice y mensajería necesitan o el formulario con `sesskey` o el
  directorio de contactos de la fase 1; y los adjuntos, aunque el modelo esté probado, no tienen
  herramienta que los use todavía.

## Cómo se comprueba

```bash
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test -p campus-writes --locked          # 55 pruebas: 29 de módulo, 4 de paridad, 22 de seguridad
cargo test --workspace --locked               # 73 en todo el workspace
cargo tree --workspace -e normal | grep -E '^(reqwest|hyper|openssl|native-tls|rustls) ' || echo "sin red"
```

Los fixtures (`fixtures/herramientas.json`, `fixtures/digestos.json`) salen del oráculo Python de
#34: el primero es la copia literal de `tools/list` del inventario de #44, el segundo son digestos
calculados con `confirmations._payload_digest`. Si el oráculo cambia, se regeneran; no se retocan a
mano. `fixtures/moodle_simulado.json` es un Campus de mentira: dos cuentas que no existen en la USC,
con HTML dentro a propósito para probar el saneado.
