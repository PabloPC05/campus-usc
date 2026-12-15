# El envío de correo: dos aprobaciones, un registro y un contrato para la rama de herramientas

Este documento describe `crates/campus-mail/src/envio.rs`. Es la parte del correo que **puede
cambiar el mundo**: un correo enviado no se desenvía. Por eso está construida con la misma forma que
las escrituras del Campus (`campus-writes`) y con los mismos tipos: un solo modelo de aprobación
humana y una sola regla de huella para las dos mitades del producto.

## 1. El camino, con sus dos puertas

```
Mensaje ──► AprobacionEnvio::pedir(aprobador, ACCION_GUARDAR_BORRADOR, &mensaje)
        ──► EnviadorGraph::guardar_borrador          POST /v1.0/me/messages        201 + id
        ──► AprobacionEnvio::pedir(aprobador, ACCION_ENVIAR, &{borrador, mensaje})
        ──► EnviadorGraph::enviar                    POST /v1.0/me/messages/{id}/send  202
```

Cuatro decisiones que están en el código y no en un comentario:

1. **La aprobación no la puede emitir el modelo.** `AprobacionEnvio::pedir` recibe un
   `campus_writes::aprobacion::Aprobador`, que es la superficie humana del integrador (una ventana, un
   botón, una pregunta en la terminal). Sin aprobador, `AprobadorAusente` contesta
   `Decision::Ausente` y no hay aprobación. No hay ninguna herramienta, argumento ni ruta para
   aprobar desde el servidor MCP.
2. **La aprobación está atada al contenido exacto.** La huella es
   `digesto_de(accion, carga)` —`sha256` del JSON canónico—, la misma función con la que
   `campus-writes` firma sus confirmaciones. Cambiar una letra del texto, un destinatario o el
   identificador del borrador invalida la aprobación y hay que volver a pedirla.
3. **Son dos aprobaciones distintas**, no una: guardar el borrador es una acción
   (`correo.guardar_borrador`) y enviar es otra (`correo.enviar`). Aprobar el borrador no autoriza el
   envío, y la prueba `el_envio_necesita_su_propia_aprobacion_y_no_la_del_borrador` lo comprueba.
4. **Se gasta una vez.** Consumir la aprobación dos veces falla, y con ella se impide el envío
   duplicado aunque el registro de idempotencia se perdiera.

## 2. Modo de prueba: a uno mismo, o no hay envío

`PoliticaEnvio::de_prueba(remitente, verificados)` es la única política que existe, y no es laxa:

| Regla | Efecto |
| --- | --- |
| El remitente tiene que estar **en** la lista de direcciones propias verificadas | si no, `RemitenteNoVerificado` |
| La lista no puede estar vacía y la compone una persona | sin verificados no se construye la política |
| Todos los destinatarios están en la lista | un tercero da `DestinatarioNoVerificado` |
| `Cc` y `Cco` prohibidos por completo | un solo destino en copia da `ConCopias` |
| Como mucho 3 destinatarios | más que eso ya no es una prueba |
| Asunto no vacío, ≤ 200 caracteres, sin caracteres de control | un `\r\n` en el asunto es una inyección de cabecera |
| Texto ≤ 4 MB (el tope del contrato) | `CuerpoDemasiadoGrande` |
| La dirección se compara normalizada y tiene que **parecer** una dirección | `Alguien <a@b.test>` no pasa |

La lista no se descubre: no hay lectura de contactos, ni de la libreta de la cuenta, ni del historial.
Escribirla es un acto de la persona, y el código solo comprueba que se cumple.

## 3. Idempotencia persistente

`RegistroEnvios` es un fichero de solo añadir, una línea JSON por suceso:

```json
{"huella":"9f2c…","estado":"en_curso"}
{"huella":"9f2c…","estado":"enviado","id":"AAMk…"}
```

| Estado | Qué significa | Qué hace el siguiente intento |
| --- | --- | --- |
| `en_curso` | se empezó y no consta el desenlace | **no se repite**: `EnCurso` |
| `enviado` | consta que ocurrió | devuelve el mismo resultado **sin** un segundo efecto |
| `desconocido` | el proveedor no dijo si ocurrió | **no se reintenta nunca**: `Desconocido` |

- **Sobrevive al proceso.** El registro se lee al abrir y se escribe al cerrar cada paso; un reinicio
  no convierte un `enviado` en un envío nuevo. Prueba: `el_registro_sobrevive_al_proceso`.
- **Aguanta un corte a media escritura**: cada línea se añade de una vez y al leer se descarta una
  última línea incompleta. Prueba: `una_linea_a_medias_no_rompe_el_registro`.
- **Un no rotundo también envenena la clave.** Si el proveedor contesta `500`, el envío queda
  `desconocido`: puede haber salido. Prueba: `un_envio_ambiguo_no_se_reintenta`.
- **La clave es del suceso, no del intento**: `digesto_de("correo.guardar_borrador", mensaje)` para el
  borrador y `digesto_de("correo.enviar", {borrador, mensaje})` para el envío.

## 4. Contrato con la rama de herramientas (`rust/final-tools`)

Esto es lo que hay que respetar cuando alguien conecte el envío a una herramienta del servidor. Son
cuatro reglas y ninguna es negociable:

1. **Un solo registro.** Si `campus-cli` o `campus-protocol` exponen un `correo_enviar`, el registro
   tiene que ser **este** (`campus_mail::envio::RegistroEnvios`), o compartir el mismo fichero con la
   misma forma. Dos registros son dos oportunidades de mandar el mismo correo dos veces.
2. **La misma huella.** La clave se calcula con `campus_writes::digesto::digesto_de`, con la acción y
   la carga exactas que usa este módulo. Si la rama de herramientas define su propia clave, las dos
   mitades dejan de hablar del mismo suceso y el reintento cruzado deja de ser seguro.
3. **La aprobación no se fabrica en el servidor.** La herramienta puede *pedir* el envío, pero la
   aprobación llega desde la superficie humana por el `Aprobador`. Una herramienta cuyo argumento sea
   «aprobado: true» convierte al modelo en la persona que aprueba, y eso es exactamente lo que el
   oráculo evita con sus tokens de confirmación.
4. **Ni un tercero por argumento.** La lista de direcciones verificadas no viaja en la petición: vive
   en la política, que construye el integrador. Un argumento `para: [...]` que llegue del cliente no
   puede ampliar esa lista.

Ruta recomendada del registro: un directorio de estado del usuario (`$XDG_STATE_HOME/campus-usc/` en
Linux, `~/Library/Application Support/campus-usc/` en macOS, `%LOCALAPPDATA%\campus-usc\` en Windows),
con nombre `correo-envios.jsonl`. La ruta la decide el integrador; el crate no la adivina.

## 5. Lo que **no** está conectado, a propósito

- No hay herramienta `correo_enviar` en `campus-protocol`: el registro de capacidades solo publica
  `correo_motor_estado`, y `estado()` dice `envio.disponible: false` con el motivo. Anunciar una
  herramienta de envío sin consentimiento del proveedor sería anunciar lo que no hay.
- No hay interfaz de aprobación en `campus-ui-state`: la ventana todavía no pide envíos. Cuando lo
  haga, el aprobador es suyo y este crate no cambia.
- No hay envío real. La única prueba de extremo a extremo es contra el servidor TLS de laboratorio
  (`tests/envio_tls.rs`), y esa prueba no dice nada del tenant de una universidad.

## 6. Cómo se comprueba

```bash
cd rust
cargo test -p campus-mail --locked          # unitarias del módulo + las de TLS y envío
cargo clippy -p campus-mail --all-targets --locked -- -D warnings
```

Las pruebas que importan, con su nombre: `sin_aprobador_no_se_aprueba_nada`,
`una_aprobacion_solo_vale_para_el_mensaje_que_se_enseno`,
`la_aprobacion_de_borrador_no_sirve_para_enviar`,
`un_tercero_no_entra_ni_por_el_remitente_ni_por_el_destinatario_ni_por_copia`,
`el_asunto_no_lleva_saltos_de_linea_ni_pasa_del_tope`, `el_registro_reserva_una_vez_y_no_reintenta_lo_ambiguo`,
`el_borrador_sale_con_el_contenido_exacto_que_se_aprobo`,
`un_reintento_con_la_misma_huella_no_manda_un_segundo_correo`, `un_envio_ambiguo_no_se_reintenta`.
