# Acceso delegado autorizado (línea 1 del remoto)

Objetivo: **paridad completa** remota con el CLI/MCP local — lecturas y escrituras: entregas, retirada,
mensajes, foros, calendario, preferencias — sin que el proyecto pida contraseñas, custodie sesiones
ni guarde credenciales ajenas. Esto es la investigación de la línea 1 y el **contrato del proveedor
simulado** que tiene que implementar el agente remoto 2. No hay código de acceso real aquí, y no lo
habrá mientras no exista un mecanismo documentado y autorizado.

Estado en una frase: **hoy no existe vía oficial desde la USC**, y ni siquiera Moodle 5.3 ofrece
paridad completa por su REST API nueva. Lo que sí existe está abajo, con fuentes, para que la
decisión no dependa de memoria.

## 1. Qué cuenta como «autorizado» (tres condiciones, las tres)

1. **Documentado** por quien controla el sistema (Moodle o la universidad), no inferido de que
   «funcione en la práctica».
2. **Consentido por el alumno** para un alcance concreto y visible antes de usarlo.
3. **Revocable por el alumno** en cualquier momento, con efecto inmediato y sin pedir permiso a nadie.

Un token que el alumno se saca y pega cumple las tres. Una cookie de sesión copiada, no: no está
documentada como interfaz, no expresa alcance y su revocación es «cerrar sesión en todas partes».
Por eso el proyecto no la exporta.

## 2. Mecanismos documentados

### 2.1 Web services clásicos: clave de seguridad / token

- Un token de servicio web permite a otros sistemas acceder a Moodle; el alumno lo obtiene en sus
  preferencias y **necesita la capability `moodle/webservice:createtoken`**; puede **resetear la
  clave** cuando quiera, y el administrador gestiona tokens en *Server > Web services > Manage
  tokens* — <https://docs.moodle.org/en/Security_keys>
- La duración del token la fija el sitio (`tokenduration`, tres meses por defecto) y los tokens son
  de lectura única al crearse — <https://docs.moodle.org/en/Web_services>
- Cobertura: **la más amplia**. Es la vía por la que el catálogo del motor (hoy 301 capacidades:
  192 de lectura y 109 de acción) podría ejercerse de verdad.
- Coste institucional: el sitio tiene que **habilitar web services**, crear un servicio con esas
  funciones y conceder `webservice/rest:use`. No es algo que el alumno pueda activar solo
  — <https://docs.moodle.org/503/en/Using_web_services>

### 2.2 REST API nueva (Moodle 5.3): tokens personales y clientes OAuth 2

- **Tokens personales**: el alumno los crea en *Preferencias > Cuenta > Personal access tokens*, con
  **caducidad** (7 días, 1 mes por defecto, 2, 3 meses o 1 año) y **uno o varios scopes** que «limitan
  lo que puede hacer»; valen dentro de sus permisos existentes; se muestran **una sola vez**; no se
  pueden cambiar después; y **Revoke** «deja de funcionar inmediatamente» — <https://docs.moodle.org/503/en/Personal_access_tokens>
- **Clientes OAuth 2**: los registra **un administrador** (*Server > OAuth 2 clients*), con tipo
  **Public** (app en un dispositivo que no controlas: **PKCE obligatorio**) o Confidential, flujo
  *Authorization Code* (el usuario entra y **aprueba el acceso que se le pide**), Callback URI HTTPS
  salvo localhost, y al menos un scope. Tipo y flujos **no se pueden cambiar** después
  — <https://docs.moodle.org/503/en/OAuth_2_clients>
- Duraciones documentadas: **access token 1 hora**, **refresh token 1 mes** (solo Authorization
  Code), **secreto de cliente 1 año**. *Client credentials* no recibe refresh y **actúa como el
  administrador del sitio**: queda descartado para nosotros por definición.
- **La limitación que decide la fase**: «In Moodle 5.3, only a few parts of Moodle are available
  through the REST API. More will be added in later releases.» — <https://docs.moodle.org/503/en/REST_API_tokens>
  Es decir: por esta vía, **paridad completa no existe todavía ni en teoría**; existe una parte.

### 2.3 Servicio web móvil

Viene con Moodle y es el que usa la app oficial; en sitios HTTPS está **activado por defecto**, y
desactivarlo es una decisión deliberada del sitio — <https://docs.moodle.org/503/en/Mobile_web_services>.
El README del proyecto documenta que en `cv.usc.es` está desactivado (`enablemobilewebservice = 0`).

### 2.4 Sitios con SSO

La guía de la app oficial para administradores manda, en sitios con SSO, **entrar por navegador**
(vía «browser SSO»), no con usuario y contraseña de Moodle — <https://docs.moodle.org/503/en/Moodle_app_guide_for_admins>.
Es el mismo motivo por el que este proyecto entra por la página oficial: no hay contraseña de Moodle
que pedir.

### 2.5 Estándares que debe cumplir cualquier proveedor serio

| Pieza | Qué garantiza | Referencia |
|---|---|---|
| OAuth para apps nativas | redirect por el navegador del sistema, sin webview incrustada, con PKCE | RFC 8252, RFC 7636 |
| Seguridad de OAuth 2.0 | rotación de refresh, detección de reutilización, prohibición de ROPC | RFC 9700 |
| Revocación | el token deja de valer ya | RFC 7009 |
| Introspección | el recurso pregunta si el token sigue activo y con qué alcance | RFC 7662 |
| Actuar en nombre de | intercambio de token acotado en vez de compartir el del usuario | RFC 8693 |
| Tokens atados al cliente | DPoP: un token robado no sirve desde otro sitio | RFC 9449 |
| Consentimiento por operación | autorización detallada en el propio pedido | RFC 9396 |
| Token de acceso con formato | JWT de acceso con `scope`, `aud`, `exp` verificables | RFC 9068 |

### 2.6 Microsoft Entra ID: por qué no es la vía

Los permisos **delegados** de Entra existen y son el patrón correcto para una app que actúa por un
usuario — <https://learn.microsoft.com/en-us/entra/identity-platform/msal-client-applications> —
pero **Graph no da acceso a los datos de Moodle**: autorizan las API de Microsoft, no las de la
universidad. Además, un cliente no registrado en el tenant puede quedar bloqueado por Conditional
Access — <https://learn.microsoft.com/en-us/entra/identity/conditional-access/policy-all-users-approved-app-or-app-protection>.
Conclusión: Entra puede autenticar *quién eres*, no *qué puedes hacer en el Campus*.

## 3. Permisos y granularidad: qué hay que modelar

Datos del motor, no estimaciones:

| Dimensión | Hoy |
|---|---|
| Capacidades en el catálogo estudiantil | **301** (192 de lectura, 109 de acción, **12 destructivas**) |
| Categorías | 12 (`courses`, `forums`, `messages_and_notifications`, `grades_and_completion`, `calendar`, `activities`, `attempts`, `account`, `activity_tracking`, `social`, `search_and_files`, `competencies`) |
| Herramientas MCP con par previsualizar/aplicar | **94** |
| Acciones genéricas permitidas | 12 (preferencias, favoritos, marcar leído, banderas) |

Regla de alcance propuesta, para que un consentimiento diga algo:

- un scope por **categoría y acceso**: `lectura.foros`, `escritura.mensajes`, …;
- **`escritura.destructiva` aparte** (las 12: borrar entradas, desmatricular, borrar mensajes…);
- **confirmación por operación** siempre, no por sesión: espejo de `ActionConfirmationStore`
  (`previsualizar` → token de un uso → `aplicar`), que ya existe en el motor;
- nada de scopes «comodín» tipo `moodle.*`: si el proveedor los ofrece, el cliente no los pide.

## 4. Renovación y revocación

- **Cifras reales** (5.3): access 1 h, refresh 1 mes, secreto de cliente 1 año; token personal de
  7 días a 1 año. Un cliente que no renueve en una hora no está roto: está diseñado así.
- **Rotación**: cada refresh se canjea por uno nuevo; la reutilización de uno viejo es señal de robo
  y debe cortar la cadena (RFC 9700). El simulado tiene que fallar si se reutiliza.
- **Revocación**: inmediata y comprobable (RFC 7009; Moodle lo promete explícitamente en tokens
  personales: «stops working straight away»). Revocar en el móvil tiene que cortar la siguiente
  llamada del servidor, no la de dentro de diez minutos.
- **Nunca silenciosa**: un token caducado se dice con un código (`token_expired`), no se reintenta
  contra el Campus ni se convierte en «algo falló».
- **Cierre de sesión del proveedor** ≠ **cierre de sesión del Campus**: son dos cosas y el usuario
  tiene que poder hacer las dos por separado.

## 5. Limitaciones y evidencia de bloqueo (USC)

- **Ninguna página pública de la USC documenta tokens, API ni servicios web para estudiantes.** No se
  encontró en `usc.gal` ni en la FAQ del Campus Virtual; las páginas de `usc.gal` rechazan la lectura
  automatizada, así que lo que se afirma de ellas va marcado como *no verificado en el cuerpo*
  [límite declarado, no conclusión].
- **El servicio móvil está desactivado** (`enablemobilewebservice = 0`, según el README del propio
  proyecto) en un Moodle donde ese valor viene **activado por defecto en sitios HTTPS**. Desactivarlo
  es una decisión, no un descuido.
- **El frontal de login es SSO institucional** (CAS, `login.usc.es/cas/login`), no un formulario de
  Moodle: no hay contraseña de Moodle que un cliente pueda usar aunque quisiera [inferido de una URL
  indexada, no verificado].
- **MFA institucional obligatorio** y en aumento, según la propia USC [no verificado en el cuerpo].
- **Microsoft no cubre los datos**: Graph no autoriza Moodle (§2.6).

Consecuencia, sin matices: **R1 sigue bloqueada**. La paridad completa remota no es un problema de
presupuesto ni de diseño nuestro; es que falta el mecanismo.

## 6. Vías oficiales posibles (qué tendría que pasar, y a quién)

| Vía | Quién la habilita | Qué pediríamos | Qué no pediríamos |
|---|---|---|---|
| Tokens personales (5.3) | el propio alumno, si el sitio los ofrece | nada: es su decisión, token por alumno, scopes mínimos | nada |
| Cliente OAuth 2 **público** con PKCE | administrador de Moodle (registro) | scopes mínimos, callback de nuestra app, revocación | secretos de cliente, *client credentials* |
| Servicio web clásico acotado | administrador (habilitar + servicio + funciones) | solo las funciones del catálogo, `rest:use`, token por alumno | permisos de administrador |
| Piloto formal | ATICA / CAU (`cau@usc.gal`) | alcance, plazo, auditoría, revocación | credenciales, sesiones, datos de otros |

Ninguna de las cuatro está concedida. La primera pregunta concreta y barata es una: **¿`cv.usc.es`
ofrece hoy tokens personales o clientes OAuth 2 a estudiantes, y con qué scopes?** Eso se responde
con una cuenta propia o preguntando a ATICA; no se adivina desde fuera y no se prueba aquí.

## 7. Contrato del proveedor simulado (lo que implementa el agente remoto 2)

Propósito: que la línea 2 (aislamiento/OAuth) y la 4 (escrituras) puedan construirse y probarse
**hoy**, contra un proveedor falso que se comporta como el que existirá si la USC lo habilita. No
demuestra acceso: demuestra que, el día que haya proveedor, nuestro lado ya cumple.

### 7.1 Interfaz

```python
class ProveedorDelegado(Protocol):
    def catalogo(self) -> dict: ...                       # scopes y operaciones, sin red
    async def autorizar(self, *, scopes: list[str], estado: str) -> Autorizacion: ...
    async def canjear(self, *, codigo: str, verificador: str) -> Credenciales: ...
    async def renovar(self, *, refresh_token: str) -> Credenciales: ...
    async def revocar(self, *, token: str) -> None: ...
    async def introspeccionar(self, *, token: str) -> Introspeccion: ...
    async def leer(self, *, token: str, operacion: str, argumentos: dict) -> Resultado: ...
    async def previsualizar(self, *, token: str, operacion: str, argumentos: dict) -> Prevision: ...
    async def aplicar(self, *, token: str, confirmacion: str, argumentos: dict) -> Resultado: ...
```

`catalogo()` es lo único que puede llamarse sin token y **no toca la red**. Los nombres de operación
son los del catálogo del motor (`core_…`, `mod_…`), no una taxonomía nueva.

### 7.2 Formas

```jsonc
// Autorizacion: lo que el alumno ve antes de consentir
{"url": "https://proveedor.invalido/autorizar?...", "scopes_pedidos": ["lectura.cursos", "escritura.foros"],
 "expira_en": 300, "estado": "…"}

// Credenciales
{"access_token": "…", "refresh_token": "…", "expira_en": 3600, "scopes": ["lectura.cursos"]}

// Prevision (escritura): nada se aplica sin esto
{"operacion": "mod_assign_save_submission", "resumen": "Entrega en «Práctica 2» (curso 201)",
 "alcance": {"curso": 201, "tarea": 991}, "confirmacion": "un-solo-uso", "expira_en": 120}

// Resultado
{"ok": true, "datos": {…}, "fuentes": ["proveedor"], "generacion": 7, "truncado": false}
```

### 7.3 Errores tipados (los mismos `code` en los tres frentes)

`consent_required`, `scope_insufficient`, `token_expired`, `token_revoked`, `reuse_detected`,
`rate_limited`, `provider_unavailable`, `operation_not_permitted`, `confirmation_required`,
`confirmation_expired`, `account_mismatch`.

### 7.4 Invariantes que la simulación tiene que hacer cumplir (y probar)

| # | Invariante | Prueba que la exige |
|---|---|---|
| I1 | ninguna contraseña ni ROPC en ningún camino | el proveedor no expone ese grant |
| I2 | ninguna cookie de sesión entra ni sale | los tipos no tienen campo para ella; un campo así falla el esquema |
| I3 | revocar corta **la siguiente** llamada | revocar y llamar: `token_revoked` |
| I4 | renovar **nunca amplía** scopes | pedir más en el refresh: se ignora o falla |
| I5 | escritura destructiva exige confirmación por operación | aplicar sin `confirmacion`: `confirmation_required` |
| I6 | aislamiento entre cuentas | token de A no lee datos de B (`account_mismatch`) |
| I7 | ni contenido académico ni secretos en registros | el registro se serializa y se compara |
| I8 | todo es sintético y sin red | el proveedor se niega a resolver dominios reales |

### 7.5 No objetivos (y prohibiciones explícitas)

No se implementa: captura de credenciales, exportación de cookies o sesiones, *client credentials*
(actúa como administrador), *device code* ni ROPC como atajo, ni nada que eluda Conditional Access o
el MFA. Si una línea del remoto necesita una credencial del alumno, la línea se rediseña: es la regla
de `REMOTO.md` §3.4 y no tiene excepciones.

### 7.6 Criterios de aceptación para el agente remoto 2

1. `catalogo()` sin red y con scopes derivados del catálogo real (categoría × acceso).
2. Los 11 escenarios de error devuelven el `code` correcto, sin filtrar valores.
3. Las 8 invariantes tienen prueba propia y fallan si se rompen (mutación deliberada).
4. Escrituras con `previsualizar → confirmacion → aplicar`, token de un uso y caducidad de 2 minutos.
5. Nada de red en pruebas; el proveedor solo resuelve `*.invalido`.
6. Suite del motor y del MCP en verde sin cambios de comportamiento fuera del proveedor.

## 8. Lo que este documento no afirma

No se ha probado nada contra `cv.usc.es`, Moodle real ni Microsoft: cero peticiones con cuentas. Las
versiones citadas son la documentación 5.x/5.3 de Moodle, que puede no ser la de la USC. Las páginas
de `usc.gal` no se pudieron leer (bloquean lectura automatizada) y lo que se atribuye a ellas va
marcado. **No existe hoy un mecanismo autorizado conocido para acceso remoto completo**: este
documento describe qué haría falta, no algo que ya funcione.
