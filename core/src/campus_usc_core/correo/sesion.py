"""La interfaz de acceso al buzón universitario: permiso delegado, oficial, sin atajos.

Qué es y qué no es
------------------
Esto **no** es un motor de correo. No habla IMAP, no habla SMTP y no habla Microsoft Graph: no hay
aquí ni una lectura de mensajes ni un envío. Lo que hay es la pieza que el motor necesita para
existir: conseguir un permiso delegado con la aplicación que registra el alumno, guardarlo en el
llavero y poder retirarlo.

El motor de correo que ya usa Pablo (``PabloPC05/lisa``, ``hosts/lisa/lisa-web/server/correo.js``)
no se puede reutilizar aquí y el informe ``docs/CORREO-REUTILIZACION.md`` dice por qué con rutas y
commits: es JavaScript atado a su servidor, el repositorio no declara licencia y su acceso a
Microsoft 365 va con el cliente público de Thunderbird. Copiar cualquiera de esas tres cosas a un
repositorio público sería, respectivamente, duplicar un motor, quedarse sin derecho a
redistribuirlo y usar el consentimiento de otro programa. Así que el motor no se copia: se deja
donde está y aquí se prepara solo la autenticación.

El flujo es el que Microsoft documenta para una aplicación nativa: ``PublicClientApplication``,
código de autorización con PKCE, navegador del sistema y vuelta a un puerto de bucle local. Nada de
contraseñas, nada de leer cookies de otro cliente, nada de automatizar el formulario de entrada y
nada que esquive el consentimiento ni el segundo factor: si el tenant de la universidad no ha dado
el permiso, aquí se ve el error tal cual y se para.
"""

from __future__ import annotations

import json
import re
import webbrowser
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any, Protocol

from .ajustes import AjustesCorreo
from .boveda import BovedaError, BovedaTokens, estado_llavero
from .loopback import EscuchaDeVuelta, VueltaInvalida

_AADSTS = re.compile(r"AADSTS\d{3,6}")

# Lo que significa cada error que de verdad se ve al pedir permiso en un tenant ajeno. El mensaje
# dice qué pasa y qué no se puede hacer desde aquí; nunca incluye un token.
_EXPLICACIONES = {
    "AADSTS65001": (
        "El tenant de la universidad no ha dado consentimiento a esta aplicación para esos "
        "permisos. Un alumno no puede concederlo: lo tiene que aprobar quien administra el tenant."
    ),
    "AADSTS90094": (
        "Hace falta consentimiento de administrador del tenant de la universidad para esta "
        "aplicación."
    ),
    "AADSTS700016": (
        "La aplicación no existe en ese tenant. Si el registro es de un solo tenant, tiene que "
        "estar en el de la universidad, o el registro tiene que admitir cuentas de cualquier "
        "directorio organizativo."
    ),
    "AADSTS50020": (
        "La cuenta con la que se entró no pertenece a ese tenant. Comprueba MCP_USC_CORREO_TENANT "
        "o elige la cuenta universitaria, no una personal."
    ),
    "AADSTS50105": (
        "La cuenta no tiene la aplicación asignada en ese tenant; lo tiene que habilitar quien "
        "administra."
    ),
    "AADSTS7000218": (
        "El registro está configurado como cliente confidencial y este programa es un cliente "
        "público: marca la plataforma como aplicación móvil o de escritorio."
    ),
    "consent_required": (
        "Falta consentimiento para estos permisos en el tenant de la universidad."
    ),
    "interaction_required": (
        "Microsoft pide una interacción más (por ejemplo, un segundo factor o aceptar "
        "condiciones). Se resuelve en el navegador, a mano; este programa no la automatiza."
    ),
}


class AccesoRechazado(RuntimeError):
    """El acceso no se completó. Lleva el código de Microsoft, nunca un token."""

    def __init__(self, codigo: str, detalle: str = "") -> None:
        self.codigo = codigo
        explicacion = _EXPLICACIONES.get(codigo, "")
        texto = f"{codigo}: {explicacion}" if explicacion else codigo
        if detalle:
            texto = f"{texto} ({detalle})"
        super().__init__(texto)


class SinMotor(RuntimeError):
    """Falta la biblioteca de Microsoft (MSAL) para poder pedir el permiso."""


class CuentaNoCoincide(AccesoRechazado):
    """La cuenta que aceptó el navegador no es la que se pidió; no se guarda nada."""


class MotorTokens(Protocol):
    """Lo que la sesión necesita de MSAL, para poder probarla sin red y sin Microsoft."""

    def iniciar(self, redirect_uri: str) -> dict[str, Any]: ...

    def completar(self, flujo: dict[str, Any], respuesta: dict[str, str]) -> dict[str, Any]: ...

    def cuentas(self) -> list[dict[str, Any]]: ...

    def quitar(self, cuenta: dict[str, Any]) -> None: ...

    def serializar(self) -> str | None: ...


@dataclass(slots=True)
class MsalTokens:
    """MSAL de verdad, con su caché serializada viviendo en el llavero."""

    ajustes: AjustesCorreo
    estado_guardado: str | None = None
    _app: Any = field(default=None, repr=False)
    _cache: Any = field(default=None, repr=False)

    def __post_init__(self) -> None:
        try:
            import msal
        except ImportError:
            raise SinMotor(
                "Falta la biblioteca oficial de Microsoft para Python (msal). Instálala con "
                '`pip install "msal>=1.31,<2"` para poder conectar el correo.'
            ) from None
        self._cache = msal.SerializableTokenCache()
        if self.estado_guardado:
            self._cache.deserialize(self.estado_guardado)
        self._app = msal.PublicClientApplication(
            self.ajustes.client_id,
            authority=self.ajustes.autoridad,
            token_cache=self._cache,
        )

    def iniciar(self, redirect_uri: str) -> dict[str, Any]:
        # MSAL genera y guarda el code_verifier (PKCE) y el state; el state se comprueba al cerrar
        # el flujo, no antes. ``response_mode=form_post`` evita que el código viaje en la URL.
        return self._app.initiate_auth_code_flow(
            scopes=list(self.ajustes.ambitos),
            redirect_uri=redirect_uri,
            response_mode="form_post",
        )

    def completar(self, flujo: dict[str, Any], respuesta: dict[str, str]) -> dict[str, Any]:
        return self._app.acquire_token_by_auth_code_flow(flujo, respuesta)

    def cuentas(self) -> list[dict[str, Any]]:
        return list(self._app.get_accounts())

    def quitar(self, cuenta: dict[str, Any]) -> None:
        self._app.remove_account(cuenta)

    def serializar(self) -> str | None:
        if self._cache is not None and self._cache.has_state_changed:
            return self._cache.serialize()
        return None


def cache_minima(serializada: str) -> str:
    """La caché sin los tokens de acceso: se quedan el de refresco, la cuenta y el id token.

    Un token de acceso dura una hora y se vuelve a pedir con el de refresco, así que guardarlo no
    aporta nada y ocupa. Importa por una razón concreta: el Administrador de credenciales de Windows
    no admite una entrada grande, y con la caché completa una cuenta podía no caber. Se quita lo
    caducable y lo que queda es lo que hace falta para renovar.
    """

    try:
        datos = json.loads(serializada)
    except ValueError:
        return serializada
    if not isinstance(datos, dict):
        return serializada
    limpio = {
        clave: valor for clave, valor in datos.items() if not str(clave).startswith("AccessToken.")
    }
    return json.dumps(limpio, ensure_ascii=False, separators=(",", ":"))


@dataclass(frozen=True, slots=True)
class ResumenCuenta:
    cuenta: str
    tenant: str
    elegida: bool

    def como_diccionario(self) -> dict[str, Any]:
        return {"cuenta": self.cuenta, "tenant": self.tenant, "elegida": self.elegida}


def _codigo_de_error(resultado: dict[str, Any]) -> str:
    """El código que hay que enseñar tal cual: el AADSTS si viene, si no el de OAuth."""

    descripcion = str(resultado.get("error_description") or "")
    encontrado = _AADSTS.search(descripcion)
    if encontrado:
        return encontrado.group(0)
    for clave in ("error", "suberror"):
        valor = resultado.get(clave)
        if isinstance(valor, str) and valor:
            return valor
    return "error_desconocido"


def _detalle_corto(resultado: dict[str, Any]) -> str:
    """El texto de Microsoft, recortado: sirve para diagnosticar y no lleva ningún token."""

    descripcion = " ".join(str(resultado.get("error_description") or "").split())
    return descripcion[:280]


class SesionCorreo:
    """Conectar, elegir y desconectar la cuenta universitaria. Nada más, y nada automático."""

    def __init__(
        self,
        ajustes: AjustesCorreo,
        boveda: BovedaTokens | None = None,
        motor: MotorTokens | None = None,
        abrir_navegador: Callable[[str], object] | None = None,
        escucha: Callable[[], EscuchaDeVuelta] | None = None,
    ) -> None:
        self.ajustes = ajustes
        self.boveda = boveda or BovedaTokens(max_bytes=ajustes.max_cache_bytes)
        self._motor_inyectado = motor
        self._abrir_navegador = abrir_navegador or webbrowser.open
        self._escucha = escucha or (lambda: EscuchaDeVuelta(ajustes.host_vuelta))

    # --- estado, sin red y sin secretos -------------------------------------------------

    def estado(self) -> dict[str, Any]:
        """Lo que hay y lo que falta. Ni un token, ni una contraseña, ni una cookie."""

        disponible = True
        motivo = ""
        cuentas: list[ResumenCuenta] = []
        elegida: str | None = None
        try:
            motor = self._motor()
            elegida = self.boveda.cuenta_elegida()
            cuentas = [
                ResumenCuenta(
                    cuenta=str(cuenta.get("username") or "cuenta sin nombre"),
                    tenant=str(cuenta.get("environment") or self.ajustes.tenant),
                    elegida=str(cuenta.get("username") or "") == elegida,
                )
                for cuenta in motor.cuentas()
            ]
        except (SinMotor, BovedaError, AccesoRechazado) as exc:
            disponible = False
            motivo = str(exc)
        return {
            "modulo": "correo_usc",
            "vias": {
                "via": self.ajustes.via,
                "alcance": self.ajustes.alcance,
                "ambitos_solicitados": list(self.ajustes.ambitos),
                "autoridad": self.ajustes.autoridad,
            },
            "aplicacion_propia": True,
            "client_id_configurado": bool(self.ajustes.client_id),
            "servidor_propio": False,
            "cuentas": [cuenta.como_diccionario() for cuenta in cuentas],
            "cuenta_elegida": elegida,
            "tokens_en": "llavero del sistema",
            # Qué almacén del sistema se usaría aquí, sin abrirlo: Keychain, Credential Manager o
            # Secret Service. Si no hay, se dice por qué.
            "llavero": estado_llavero(),
            "disponible": disponible,
            "motivo": motivo,
            # Lo que este módulo no hace todavía, dicho aquí para que nadie lo suponga.
            "lectura_de_mensajes": {
                "disponible": False,
                "motivo": (
                    "No hay motor de correo redistribuible que reutilizar: el de Pablo vive en "
                    "su servidor y usa el cliente público de Thunderbird. Ver "
                    "docs/CORREO-REUTILIZACION.md."
                ),
            },
            "escritura_de_mensajes": {
                "disponible": False,
                "motivo": (
                    "Necesita permiso incremental de envío y un motor de correo. No implementado."
                ),
            },
            "secretos_expuestos": False,
        }

    # --- conectar -----------------------------------------------------------------------

    def conectar(self, cuenta_esperada: str | None = None) -> dict[str, Any]:
        """Abre el navegador del sistema una vez y guarda el permiso de esa cuenta concreta."""

        motor = self._motor()
        escucha = self._escucha()
        with escucha:
            flujo = motor.iniciar(escucha.redirect_uri)
            url = str(flujo.get("auth_uri") or "")
            if not url.startswith("https://login.microsoftonline.com/"):
                raise AccesoRechazado(
                    "autorizacion_invalida", "Microsoft no devolvió una dirección de acceso válida"
                )
            if self._abrir_navegador(url) is False:
                raise AccesoRechazado(
                    "sin_navegador",
                    "No se pudo abrir el navegador del sistema (¿una sesión sin escritorio?). "
                    "El acceso se hace en el navegador; no se ha guardado nada.",
                )
            try:
                vuelta = escucha.esperar(self.ajustes.espera_segundos)
            except VueltaInvalida as exc:
                raise AccesoRechazado("sin_respuesta", str(exc)) from None
        if vuelta.error:
            detalle = " ".join((vuelta.error_description or "").split())[:280]
            raise AccesoRechazado(vuelta.error, detalle)
        if not vuelta.code:
            raise AccesoRechazado("sin_codigo", "El navegador no devolvió ningún código.")
        estado_pedido = flujo.get("state")
        if not estado_pedido:
            # Sin state no hay forma de saber que esta respuesta es la nuestra: no se sigue.
            raise AccesoRechazado(
                "state_ausente", "La petición de acceso no trajo un state que comprobar."
            )
        if vuelta.state != estado_pedido:
            # El state es lo que impide que una respuesta de otro sitio se cuele en esta sesión.
            raise AccesoRechazado(
                "state_invalido", "La respuesta del navegador no corresponde a esta petición."
            )
        resultado = motor.completar(flujo, {"code": vuelta.code, "state": vuelta.state})
        if not resultado or resultado.get("error") or not resultado.get("access_token"):
            codigo = _codigo_de_error(resultado or {})
            raise AccesoRechazado(codigo, _detalle_corto(resultado or {}))

        claims = resultado.get("id_token_claims") or {}
        usuario = str(claims.get("preferred_username") or claims.get("upn") or "").strip()
        if not usuario:
            usuario = self._usuario_del_motor(motor)
        if cuenta_esperada and usuario.casefold() != cuenta_esperada.strip().casefold():
            # La cuenta elegida se pide explícitamente y se comprueba: si el navegador entró con
            # otra, no se guarda y se desconecta la que se acaba de añadir.
            self._descartar_ultima(motor, usuario)
            raise CuentaNoCoincide(
                "cuenta_no_coincide",
                f"entro como {usuario}, no como {cuenta_esperada.strip()}; no se ha guardado nada",
            )
        serializada = motor.serializar()
        if serializada:
            self.boveda.guardar_tokens(cache_minima(serializada))
        self.boveda.elegir_cuenta(usuario)
        concedidos = str(resultado.get("scope") or " ".join(self.ajustes.ambitos)).split()
        return {
            "cuenta": usuario,
            "tenant": str(claims.get("tid") or ""),
            "ambitos_concedidos": concedidos,
            "via": self.ajustes.via,
            "alcance": self.ajustes.alcance,
            "guardado_en": "llavero del sistema",
            "caduca_en_segundos": int(resultado.get("expires_in") or 0),
            "aviso": (
                "Permiso de solo lectura si el alcance es lectura. Este módulo no lee ni envía "
                "correo: entrega el acceso, nada más."
            ),
            "secretos_expuestos": False,
        }

    # --- elegir y desconectar -----------------------------------------------------------

    def elegir_cuenta(self, cuenta: str) -> dict[str, Any]:
        motor = self._motor()
        disponibles = {str(item.get("username") or "").casefold() for item in motor.cuentas()}
        if cuenta.strip().casefold() not in disponibles:
            raise AccesoRechazado(
                "cuenta_desconocida", "Esa cuenta no está conectada; conecta primero esa cuenta"
            )
        self.boveda.elegir_cuenta(cuenta.strip())
        return {"cuenta": cuenta.strip(), "elegida": True, "secretos_expuestos": False}

    def desconectar(self, cuenta: str) -> dict[str, Any]:
        """Quita esa cuenta del llavero. No toca la sesión del Campus ni ninguna otra cuenta."""

        motor = self._motor()
        objetivo = cuenta.strip().casefold()
        cuentas = motor.cuentas()
        encontrada = next(
            (item for item in cuentas if str(item.get("username") or "").casefold() == objetivo),
            None,
        )
        restantes = [
            item for item in cuentas if str(item.get("username") or "").casefold() != objetivo
        ]
        if encontrada is not None:
            motor.quitar(encontrada)
        if encontrada is None:
            # No estaba: no se toca ni una entrada. Antes, con una lista vacía en memoria, se
            # borraba la caché guardada sin haber desconectado nada.
            restantes = cuentas
        elif restantes:
            serializada = motor.serializar()
            if serializada:
                self.boveda.guardar_tokens(cache_minima(serializada))
        else:
            self.boveda.borrar_tokens()
        if (self.boveda.cuenta_elegida() or "").casefold() in {"", objetivo}:
            self.boveda.olvidar_cuenta()
        return {
            "cuenta": cuenta.strip(),
            "desconectada": encontrada is not None,
            "quedan": [str(item.get("username") or "") for item in restantes],
            "sesion_del_campus_intacta": True,
            "secretos_expuestos": False,
        }

    # --- interior -----------------------------------------------------------------------

    def _motor(self) -> MotorTokens:
        if self._motor_inyectado is not None:
            return self._motor_inyectado
        return MsalTokens(self.ajustes, self.boveda.leer_tokens())

    def _usuario_del_motor(self, motor: MotorTokens) -> str:
        cuentas = motor.cuentas()
        if cuentas:
            return str(cuentas[-1].get("username") or "")
        return ""

    def _descartar_ultima(self, motor: MotorTokens, usuario: str) -> None:
        """Quita de la lista en memoria la cuenta que acaba de entrar, sin escribir en el llavero.

        Lo que había guardado sigue siendo la verdad; lo que no puede pasar es que una cuenta que
        no era la pedida se quede guardada.
        """

        for item in motor.cuentas():
            if str(item.get("username") or "").casefold() == usuario.casefold():
                motor.quitar(item)


def sesion_desde_entorno(**extra: Any) -> SesionCorreo:
    """La sesión según el entorno; falla con ``AjustesInvalidos`` si no hay aplicación propia."""

    return SesionCorreo(AjustesCorreo.from_env(), **extra)
