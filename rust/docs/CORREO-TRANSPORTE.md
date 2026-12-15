# El transporte de correo: TLS de verdad, y por qué el buzón sigue cerrado

Este documento describe `crates/campus-mail/src/transporte` y `crates/campus-mail/src/envio`, que son
la mitad de la fase de correo que faltaba: el motor ya sabía *qué* pedir (contrato, adaptadores,
saneado) y no tenía por dónde. Ahora tiene un transporte HTTPS con TLS verificado, y sigue **sin
tener una ruta a un buzón real**, por una razón que no es técnica: el consentimiento lo tiene que dar
un administrador del tenant de la universidad, y eso no se pide desde un repositorio.

Lo que hay, en una línea: `rustls` con las raíces dentro del binario, una lista cerrada de destinos,
redirecciones que no se siguen, el `Bearer` atado a su dominio, y un envío con dos aprobaciones
humanas y un registro de idempotencia que aguanta un reinicio.

## 1. Las piezas

| Fichero | Qué hace | Qué no hace |
| --- | --- | --- |
| `transporte/politica.rs` | La lista cerrada: host exacto, prefijos de ruta, parámetros OData, esquema `https`, sin credenciales en la URL, sin fragmento, sin segmentos que suban, tope de URL y de páginas | No decide si hay permiso |
| `transporte/tls.rs` | El cliente: `reqwest` con `rustls-tls-webpki-roots`, `https_only`, redirecciones sin seguir, el token atado a su host, tope de bytes con lectura por trozos, tiempos de espera, cero trazas | No autentica, no pide tokens, no guarda sesiones |
| `envio.rs` | Borrador y envío, dos aprobaciones independientes atadas al contenido exacto, modo de prueba con destinatarios propios verificados, registro de idempotencia persistente | No tiene lista de contactos, no lee la bandeja, no decide a quién se escribe |
| `tests/comun/tls.rs` | El servidor TLS de laboratorio: `127.0.0.1`, cinco hojas sintéticas, registro de pedidos y contador de apretones fallidos | No es un proveedor |
| `fixtures/correo/tls/` + `tools/correo-tls/` | La CA sintética, las cuatro hojas y el script que las regenera | No protegen nada: son de laboratorio y están publicadas a propósito |

## 2. La política de destinos, regla por regla

Un pedido que no la cumpla **no llega a la red**: el error se produce antes de abrir nada.

| Regla | Por qué |
| --- | --- |
| Solo `https`, también contra el bucle local | El servidor de pruebas presenta un certificado y se verifica. Abrir `http` «solo para probar» sería dejar escrito el atajo inseguro |
| Host exacto (`graph.microsoft.com`), sin sufijos ni comodines | `graph.microsoft.com.evil.test` no entra; `ends_with` es cómo se escribe ese fallo |
| Rutas por prefijo cerrado (`/v1.0/me/messages`, `/v1.0/me/mailFolders`, `/v1.0/me/sendMail`, `/v1.0/me/mailboxSettings`) | Un `@odata.nextLink` que apunte a otra ruta no se pide |
| Sin `..`, `.`, `\`, `//`, `%2e` ni `%5c` en la ruta | Un prefijo permitido con un `..` dentro es otra ruta |
| Sin usuario ni contraseña en la URL, sin fragmento | Una URL con credenciales es una credencial |
| Consulta con nombres conocidos (`$select`, `$filter`, `$top`, `$skip`, `$skiptoken`, `$search`, `$expand`, `$orderby`, `$count`) y ninguno de credencial | Un `?access_token=` en una URL acaba en un registro de proxy |
| Puerto 443 (cualquiera solo con la política de pruebas) | Un `:8443` no es Graph |
| URL ≤ 2048 caracteres | Un `$filter` que crece sin freno es un pedido que no cabe en una cabecera |
| Como mucho 20 páginas seguidas por transporte | Perseguir `nextLink` sin freno es un bucle, y un bucle contra un proveedor real es un bloqueo de cuenta |

El mensaje de un rechazo **no repite la URL**, porque una URL rechazada puede llevar la consulta del
original. Hay una prueba que lo comprueba con un `?access_token=SECRETO-1234` de mentira.

## 3. TLS: qué se verifica y cómo se demuestra

- **Cadena**: `rustls` con las raíces de `webpki-roots`, las mismas que usa `campus-auth`. Nada de la
  pila del sistema: la CI busca por nombre `openssl`, `openssl-sys`, `native-tls`, `hyper-tls`,
  `schannel` y `security-framework` y falla si aparecen.
- **Nombre**: el certificado tiene que ser para el host al que se conecta (IP incluida).
- **Fecha**: fuera de plazo, no entra.
- **Sin fallback**: `https_only(true)` en el cliente. No hay una rama «reintentar sin TLS» que una
  variable de entorno pueda encender.
- **Una raíz de más en el producto es un error**: `Configuracion::de_pruebas` es la única forma de
  añadir una raíz, y `TransporteTls::nuevo` la rechaza si la política no es la de pruebas. Una raíz
  aceptada por configuración sería una puerta con un cartel que dice «no abrir».

Las cinco hojas sintéticas existen para probar los cuatro rechazos que importan, y no de palabra:

| Hoja | Qué prueba | Qué se afirma en la prueba |
| --- | --- | --- |
| `servidor.der` | el camino bueno | el pedido sale, vuelve, y el `Bearer` está en la cabecera |
| `caducado.der` | fuera de plazo (2019–2020) | error de transporte, **cero** pedidos, apretón fallido |
| `ajeno.der` | otro nombre (`otro.test`) | error de transporte, **cero** pedidos, apretón fallido |
| `intruso.der` | otra raíz | error de transporte, **cero** pedidos, apretón fallido |
| — (sin raíz) | la configuración del producto | el servidor de laboratorio no entra: solo `webpki-roots` |

Las hojas y la CA son de laboratorio y sus claves privadas están en el repositorio a propósito: sin
ellas no hay servidor, no encadenan con ninguna CA del sistema y el producto no las acepta. Se
regeneran con `rust/tools/correo-tls/generar-fixtures-tls.sh` (OpenSSL, validez hasta 2125 para que
la prueba no se ponga en rojo el día que caduque una fixture: la que tiene que caducar es
`caducado.der`).

## 4. Redirecciones y el `Bearer`

Dos reglas, y las dos están en el tipo, no en un comentario:

1. **No se sigue ninguna redirección.** El cliente se construye con `Policy::none()` y el transporte
   convierte un `3xx` en un error que nombra el **host** de destino (nunca la URL). Un `302` al mismo
   host tampoco se sigue: seguir redirecciones no es un atajo, es otra puerta.
2. **El token está atado a su dominio.** El transporte sabe a qué host pertenece su token y rechaza
   cualquier pedido con `Authorization` que vaya a otro. Aunque mañana la lista de destinos crezca,
   el `Bearer` de Graph no viaja a otro sitio.

Las pruebas lo comprueban contando pedidos: en el caso de la redirección a `evil.test` el servidor de
laboratorio registra **un** pedido, y el error no contiene el token.

## 5. Topes y relojes

| Tope | Valor | Dónde |
| --- | --- | --- |
| Conexión | 10 s | `Configuracion::timeout_conexion` |
| Pedido entero | 30 s | `Configuracion::timeout_total` |
| Cuerpo de respuesta | 8 MB, leído por trozos | `Configuracion::max_bytes` |
| Páginas seguidas | 20 | `transporte::MAX_PAGINAS` |
| URL | 2048 caracteres | `transporte::politica::MAX_URL` |

El tope de bytes se comprueba **mientras se lee**: un cuerpo de cuatro kilobytes contra un tope de
512 falla sin llegar a tenerlo entero en memoria.

## 6. El envío: dos aprobaciones y una clave que sobrevive

Está contado entero en `docs/CORREO-ENVIO.md`. En corto: borrador primero (`POST /me/messages`),
envío después (`POST /me/messages/{id}/send`), una aprobación humana para cada paso, atada al
contenido exacto y de un solo uso; y un registro en disco, de solo añadir, con una clave por suceso
—el mismo digesto que usan las confirmaciones de `campus-writes`— para que un reintento no mande un
segundo correo y un envío ambiguo no se reintente nunca.

Por qué no `sendMail` de una vez: no devuelve el identificador del mensaje, así que no habría forma de
decir qué se envió ni de reintentar sin duplicar.

## 7. Lo que está bloqueado, y con qué evidencia

Todo lo que sigue se ha verificado en documentación pública; **no** se ha hecho ninguna de las cosas
que la documentación describe como requisito.

| Vía | Estado | Por qué |
| --- | --- | --- |
| **Graph con permiso delegado** (`Mail.Read`, `Mail.Send`) | **Bloqueado** | Microsoft documenta que las aplicaciones tienen que estar registradas en Microsoft Entra y que los permisos de correo se consienten; los permisos de *aplicación* «siempre requieren consentimiento de administrador», y el consentimiento delegado depende de la política de consentimiento del tenant, que la universidad no publica. Registrar una aplicación en el tenant de la USC o pedir ese consentimiento es una decisión de Pablo y de la USC, no de este repositorio |
| **IMAP/POP con OAuth 2.0** | **Bloqueado** | La documentación de Microsoft para IMAP/POP/SMTP con OAuth exige, además del registro y del **consentimiento del administrador del tenant para cada tenant**, registrar el *service principal* de la aplicación **en Exchange** con `New-ServicePrincipal` desde PowerShell. Es una acción de administrador dentro del tenant: no está a nuestro alcance y no se ha pedido |
| **SMTP AUTH** | **Bloqueado**, y además en retirada | Microsoft retiró la autenticación básica de Exchange Online (POP, IMAP, EAS, EWS, RPS, OAB, Autodiscover, Outlook) de forma permanente, y anunció la retirada de la básica de SMTP AUTH con un calendario revisado. La vía que queda es OAuth con registro de aplicación, es decir, lo mismo que la fila anterior |
| **El cliente de otro programa** (por ejemplo el de Thunderbird) | **Prohibido** | Su consentimiento vale para ese programa, no para este. No se copia su identificador, ni su token, ni su flujo |
| **Tokens o cuentas de Pablo, llavero, cookies, perfiles de navegador** | **No se han leído** | No son de este repositorio y no hacen falta para nada de lo anterior |

Fuentes consultadas (todas públicas, ninguna sesión iniciada):

- Deprecación de la autenticación básica en Exchange Online —
  <https://learn.microsoft.com/en-us/exchange/clients-and-mobile-in-exchange-online/deprecation-of-basic-authentication-exchange-online>
- IMAP/POP/SMTP con OAuth 2.0 (registro, consentimiento por tenant y `New-ServicePrincipal`) —
  <https://learn.microsoft.com/en-us/exchange/client-developer/legacy-protocols/how-to-authenticate-an-imap-pop-smtp-application-by-using-oauth>
- Retirada de la autenticación básica de SMTP AUTH y su calendario revisado —
  <https://techcommunity.microsoft.com/blog/exchange/exchange-online-to-retire-basic-auth-for-client-submission-smtp-auth/4114750>
- Permisos de correo de Microsoft Graph (delegados frente a aplicación, y el consentimiento de
  administrador que estos últimos siempre piden) —
  <https://learn.microsoft.com/en-us/graph/permissions-reference>
- Servicio de correo institucional de la USC, que la propia universidad describe sobre Microsoft
  Outlook — <https://www.usc.gal/es/node/43596> y <https://www.usc.gal/es/node/53255>. Su fichero
  público de autoconfiguración anuncia `outlook.office365.com`; de ahí **no** se ha copiado ningún
  identificador de cliente ni ninguna configuración de otro programa.

Lo que la documentación de la USC **no** dice en abierto: si su tenant permite que un usuario
consienta una aplicación de terceros, ni si publica una vía para pedirlo. Eso es exactamente lo que
hay que preguntar a su Área TIC si algún día se quiere pasar de este transporte a un buzón real, y es
una decisión de Pablo.

## 8. Qué haría falta para pasar de aquí a un buzón real

En este orden, y ninguna de las cuatro la puede dar el código:

1. Que Pablo decida que quiere una aplicación propia registrada en el tenant de la USC (o en uno de
   pruebas si la USC lo ofrece) y asuma la titularidad de ese registro.
2. Que el tenant permita el consentimiento: o la persona consiente los permisos delegados, o un
   administrador los concede. Sin eso, Graph contesta `401`/`403` y el motor lo dice tal cual.
3. Que exista un buzón de pruebas y una dirección propia verificada para el modo de prueba.
4. Que el auditor haga la primera llamada real, con aprobación concreta, y solo entonces.

Mientras no esté lo cuatro, el transporte se queda donde está: probado contra un servidor TLS de
laboratorio, con el buzón real cerrado y el estado del módulo diciéndolo.

## 9. Las pruebas, una por una

En `crates/campus-mail/tests/graph_tls.rs` (16) y `tests/envio_tls.rs` (8), más las unitarias de
`transporte/politica.rs`, `transporte/tls.rs` y `envio.rs`:

| Prueba | Qué demuestra |
| --- | --- |
| `la_busqueda_viaja_por_tls_con_el_bearer_y_vuelve_por_el_contrato` | el camino bueno, y que la raíz de la respuesta está cerrada |
| `un_certificado_de_otra_raiz_se_rechaza_antes_de_mandar_nada` | sin confianza no hay pedido |
| `un_certificado_caducado_se_rechaza`, `un_certificado_de_otro_nombre_se_rechaza` | fecha y nombre se verifican |
| `sin_la_raiz_sintetica_el_servidor_de_laboratorio_no_entra` | el producto solo confía en `webpki-roots` |
| `una_redireccion_a_otro_host_no_se_sigue_ni_se_lleva_el_token` | ni se sigue ni se propaga el `Bearer` |
| `un_302_al_mismo_host_tampoco_se_sigue` | no hay seguimiento de ningún tipo |
| `un_nextlink_a_otro_host_no_sale_del_proceso` | la paginación pasa por la política |
| `un_nextlink_del_mismo_host_se_pide`, `el_tope_de_paginas_frena_la_persecucion` | la paginación buena y su freno |
| `el_tope_de_bytes_corta_mientras_se_lee` | el tope corta durante la lectura |
| `una_cabecera_con_salto_de_linea_no_llega_al_cable` | inyección de cabecera: rechazada antes del cable |
| `una_cabecera_que_pone_el_transporte_se_rechaza` | `Host`/`Content-Length` no los pone el adaptador |
| `el_error_de_un_401_no_repite_el_token`, `un_cuerpo_que_no_es_json_no_se_interpreta` | errores sin secretos y sin inventar datos |
| `las_carpetas_van_por_la_ruta_permitida` | la ruta de carpetas está en la lista y nada más |
| `el_borrador_sale_con_el_contenido_exacto_que_se_aprobo` | el cuerpo del `POST` es el mensaje aprobado |
| `el_envio_necesita_su_propia_aprobacion_y_no_la_del_borrador` | dos acciones, dos aprobaciones |
| `un_reintento_con_la_misma_huella_no_manda_un_segundo_correo` | idempotencia por huella |
| `un_envio_ambiguo_no_se_reintenta` | un `500` deja la clave en desconocido y no se repite |
| `un_tercero_no_llega_a_componer_un_pedido`, `sin_aprobador_no_sale_ni_el_borrador`, `una_persona_que_dice_que_no_para_el_envio` | el modo de prueba y la aprobación humana, de verdad |
| `el_registro_sobrevive_al_proceso` | la idempotencia es persistente |

## 10. Protocolo exacto para el auditor

Esto es para quien tenga el encargo de hacer **la primera y única prueba real**. Ni el autor de este
transporte ni ningún otro agente puede hacerla: hace falta una persona con la sesión y la aprobación.

### 10.1 Antes de empezar: comprobaciones que no se saltan

1. Que Pablo haya dicho, por escrito y en esta conversación, **qué cuenta** y **qué dirección propia**
   se usan, y que ambas son suyas y están verificadas.
2. Que el registro de la aplicación (si existe) lo haya creado Pablo y que el consentimiento conste en
   el tenant. Si no consta, **no se empieza**: se pide, y mientras tanto se para.
3. Que exista una lista de destinatarios propios verificados, con al menos la dirección propia. Sin
   esa lista, `PoliticaEnvio::de_prueba` no se construye y no hay prueba posible.
4. Que el buzón no tenga reglas, reenvíos ni firmas que puedan producir un efecto en un tercero.

### 10.2 La prueba, paso a paso

1. **Lectura de carpetas** con `Grafo::carpetas` sobre el transporte real. Se espera una lista con
   los alias del contrato. Si llega `401`/`403`, se para aquí: no hay consentimiento.
2. **Búsqueda** de un asunto propio y conocido, con `limite: 5`. Se mira que el cuerpo venga con
   `content_is_untrusted: true` y que el HTML esté saneado.
3. **Lectura** de un mensaje propio. Se comprueba que los adjuntos se anuncian sin descargarse.
4. **Borrador** a la dirección propia, con texto que diga «prueba de extremo a extremo, sin
   destinatarios terceros». Se enseña el mensaje exacto y se pide aprobación.
5. **Envío** del borrador, con una segunda aprobación. Se espera `202` y `{"mensaje": …, "enviado":
   true}`.
6. **Reintento** del mismo envío, con aprobación nueva. Se espera la misma respuesta **sin** un
   segundo correo: se comprueba en la carpeta de enviados que hay exactamente uno.

### 10.3 Lo que el auditor no hace, aunque el transporte se lo permita

- No escribe a un tercero, ni con `Cc`, ni con `Cco`, ni a un alias propio que reenvíe fuera.
- No lee correo ajeno: solo las carpetas propias de la cuenta verificada.
- No responde a un mensaje real, no reenvía nada, no toca reglas, ni firmas, ni calendarios.
- No reintenta un envío cuyo resultado no consta por escrito: si el registro dice `desconocido`, se
  para y se cuenta.
- No pide ni copia tokens, cookies, contraseñas ni perfiles de navegador, y no usa el consentimiento
  de otro programa.
- No registra la aplicación ni habla con el tenant fuera del flujo oficial consentido.

### 10.4 Qué se anota para el informe

Para cada paso: la operación, el estado HTTP, si hubo o no efecto, y el identificador del mensaje.
Y una línea por cada cosa que se haya dejado de hacer por falta de consentimiento. Un informe que
diga «todo verde» sin decir qué se probó no vale: lo que se entrega son los bytes que se mandaron y
lo que contestó el proveedor.
