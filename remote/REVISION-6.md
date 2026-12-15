# Sexta revisión independiente del MCP remoto

Revisión de `73e459e` (rama `stabilize/remote-unified`, PR #35), hecha desde fuera y sin
continuidad con la suite del paquete. Datos sintéticos, sin red, sin cuenta del Campus, sin
tokens ni sesiones reales y con las escrituras reales desactivadas. Este documento no certifica
nada: dice qué se comprobó, cómo, qué falló y qué queda fuera.

Las revisiones anteriores miran #24–#28 (PR #32 es su informe). Esta no: su unidad es el árbol
consolidado en #35 y su pregunta es si lo que el código *afirma en prosa* es cierto en ejecución.

## 1. Método

| Qué | Cómo |
|---|---|
| Pruebas nuevas | `remote/tests/test_revision_independiente.py`: 25 pruebas negativas, escritas contra las afirmaciones de los docstrings, `REMOTO.md` y el encargo de auditoría |
| Prueba de contraste | Las mismas 25 contra `73e459e` sin las correcciones: **4 fallan, 21 pasan**. Las 4 son los defectos; las 21 son la evidencia de lo que sí aguanta |
| Protocolo | El SDK oficial de MCP sobre transporte ASGI en proceso para `tools/list`/`tools/call`; `httpx` directo para el resto del HTTP |
| Concurrencia | Dos procesos del sistema operativo sobre un mismo fichero SQLite, con barrera, no dos hilos |
| Lint y suite | `ruff check` + `ruff format --check` sobre `remote/src` y `remote/tests`; `pytest remote/tests` = **271 pruebas** |

Lo estático se distingue de lo reproducido en la columna «evidencia» de cada tabla: **reproducido**
significa que hay una prueba que falla antes y pasa después; **estático** significa que se leyó el
código y no se encontró manera de ejercitarlo desde la superficie servida.

## 2. Defectos encontrados y corregidos

| # | Defecto | Severidad | Evidencia |
|---|---|---|---|
| D1 | El modo de reconciliación convertía una negativa **declarada** del proveedor (`Conflict`, `Forbidden`, `PayloadInvalid`…) en `outcome: unknown` + `do_not_retry: true`, y dejaba la reserva de idempotencia en `unknown`: la clave quedaba envenenada 24 h por una escritura que el servidor sabía que no ocurrió. El modo atómico respondía lo contrario ante el mismo código | Media | reproducido |
| D2 | «Salir de todas partes» (`revoke_principal`) borraba tokens y familias pero no los códigos de autorización sin canjear, que **acuñan una familia nueva**: el token vivo pasaba a 401 y el código pendiente respondía 200 | Baja (latente: ninguna ruta la expone hoy) | reproducido |
| D3 | Con resultado `unknown`, la aprobación gastada seguía listada en la superficie humana como «Aprobadas, esperando al conector», sobre algo cuyo nonce ya no existía: una petición que nadie podía responder | Baja-media | reproducido |
| D4 | La confirmación de escritura no estaba cubierta por la redacción: no tiene prefijo reconocible y no figuraba entre los nombres vigilados, y el SDK de MCP escribe el `tools/call` completo en DEBUG. En una escritura real, la confirmación llegaba al registro | Media-baja | reproducido |

Los cuatro están corregidos en esta rama, cada uno con su prueba, en commits separados.

## 3. Lo que sí aguanta (21 pruebas, pasan también en `73e459e`)

| Área | Comprobado |
|---|---|
| Transporte | 401 sin token, con token inventado, sólo con cookie, y 400 con cabecera del Campus sin eco del valor; 413 en cuerpo de 2 MiB; catálogo y despacho filtrados por scope |
| Identidad | `proveedor/principal` como par, con seis formas inválidas rechazadas; caché namespaced con argumentos idénticos devuelve a cada uno lo suyo dos veces; ninguna carga del motor al servir una identidad sintética (comprobado en `sys.modules`, no por AST) |
| OAuth | `redirect_uri` no registrada nunca recibe código; PKCE sólo S256; `resource` obligatorio y propio; `scope` no concedido rechazado; código de un solo uso; refresh reutilizado mata la familia **incluido** el acceso que la rotación anterior emitió |
| Revocación | El token deja de valer en la llamada siguiente; la revocación sobrevive al reinicio del almacén SQLite |
| Escrituras | Sin aprobación humana → `approval_required`; ningún tool aprueba; bearer contra la superficie humana → 400 y cookie contra `/mcp` → 401; otro principal autenticado no puede aprobar mi vista previa; falta de CSRF y origen ajeno rechazados; replay con otro conjunto de adjuntos → conflicto; confirmación gastada no vuelve a escribir |
| Límites | Cuerpo de `/mcp` acotado; formularios acotados por Starlette (1 MB por campo) |
| Logs y auditoría | Flujo completo sin token, confirmación, CSRF, frase ni cookie en el registro (tras D4); la fila de auditoría guarda códigos y digests, no el texto enviado |
| Autenticación humana | La frase se guarda como HMAC con pimienta, no como `sha256` sin clave; 200 frases incorrectas no cierran la puerta al titular; 400 nombres inventados comparten un único contador |
| Estado | Dos procesos sobre un fichero no intercalan un `check` con su acción (`BEGIN IMMEDIATE`): uno aplica, el otro ve la versión nueva |

## 4. Riesgos aceptados, no defectos

- **Sin límite de intentos en la autenticación humana.** Es una decisión razonada y documentada:
  el código mide que un límite compartido negaba la aprobación al dueño 357 de 360 veces. La
  consecuencia es que no hay defensa *en proceso* contra el sondeo de la frase; queda la longitud
  mínima, la comparación en tiempo constante y la entrega fuera de banda. **Recomendación**: un
  retardo por fallo —no una negación— y el límite por origen en el proxy, que sí distingue a quien
  pregunta. No se implementó: no es un defecto demostrable y cambia un comportamiento deliberado.
- **El consentimiento OAuth es una identidad ficticia elegida de una lista.** Es la costura
  declarada. Riesgo real el día que se sustituya: el paso de consentimiento protege con
  `Origin`/`Sec-Fetch-Site`, no con una marca como la del formulario de aprobación. Anotado, no
  cambiado: en el prototipo no aporta nada porque cualquiera puede elegir la identidad.
- **El secreto de los tickets y la pimienta de las frases son el mismo valor.** Separar las dos
  claves es más limpio; no es una vulnerabilidad por sí mismo y no se tocó.
- **Caché de lecturas sin invalidación al escribir.** Sólo puede dar hasta 60 s de lectura vieja
  del propio principal; no cruza identidades.
- **`PrincipalCache` desaloja la entrada con caducidad más próxima**, que puede ser de otro
  principal vivo. El comentario dice «never another principal's live entry silently»; es
  disponibilidad, no aislamiento, pero el comentario promete de más.

## 5. Fuera de alcance, dicho en voz alta

- No hay multiinstancia y no se simula: dos máquinas sobre el mismo SQLite no está soportado.
- No se reprodujo nada contra el Campus real, ni con sesiones, cuentas, tokens o datos privados, y
  no se eludió ninguna restricción institucional.
- No se auditó la línea de distribución (web, paquetes, infra), que es de otro agente.
- El CI anterior en verde (8/8) no equivale a una auditoría: mide que las pruebas del autor pasan.
- Nada aquí certifica producción. La decisión de integrar es humana.

## 6. Criterios de go/no-go

**Go para integrar en `integration/campus-feature-batch` como prototipo**, si se aceptan:

1. los cuatro defectos corregidos y sus pruebas en verde, con la suite completa (271) y `ruff`;
2. los riesgos de §4 aceptados por escrito, en particular el de la ausencia de límite de intentos;
3. las afirmaciones de `REMOTO.md` §8 sostenidas por una prueba (hoy lo están una a una);
4. la costura del consentimiento marcada como sustituible, sin presentarla como autenticación.

**No-go para producción, hoy**, por razones que no se arreglan con parches:

1. la identidad del recurso humano es ficticia y elegida de una lista — sin proveedor de identidad
   institucional no hay consentimiento con validez;
2. no hay multiinstancia, ni coordinación entre nodos, ni presupuesto de coste verificado en un
   despliegue real;
3. no hay revisión de la institución ni del equipo de seguridad, y esta revisión es de un agente
   sobre el código de otro agente;
4. el acceso real al Campus sigue bloqueado (R1) y así debe seguir.
