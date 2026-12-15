"""La caché de tokens del correo: el llavero del sistema, y si no hay llavero, nada.

La sesión del Campus (``campus_usc_core.credentials``) tiene una salida por archivo privado para
un servidor sin llavero, porque sin eso no hay forma de entrar por SSH. Aquí no la hay, y es a
propósito: lo que se guarda son tokens de un buzón, y un token en claro en el disco de un portátil
compartido vale tanto como la contraseña. Sin llavero utilizable, este módulo **falla cerrado**:
dice qué falta y no escribe nada.

El llavero de Windows (Credential Manager) no admite un valor arbitrariamente grande; por eso la
lista serializada tiene un tope (``AjustesCorreo.max_cache_bytes``) y, si se pasa, se rechaza con
un mensaje que pide desconectar alguna cuenta en vez de guardar a medias.

Aquí no se guarda ninguna identidad en un archivo, ni el correo del alumno: la cuenta elegida
también vive en el llavero.
"""

from __future__ import annotations

import json
from dataclasses import dataclass

import keyring
from keyring.errors import InitError, KeyringError, KeyringLocked, NoKeyringError

SERVICIO = "mcp-usc"
ENTRADA_TOKENS = "correo-lista-de-tokens"
ENTRADA_CUENTA = "correo-cuenta-elegida"

# Un llavero que no existe, que no arranca o que está bloqueado sin pantalla donde desbloquearlo.
_SIN_LLAVERO = (NoKeyringError, KeyringLocked, InitError)

# El almacén nativo de cada sistema. Se compara por el módulo del backend, que es lo único que
# ``keyring`` expone igual en macOS, Windows y Linux; no se importa ninguno, para no arrastrar en
# un sistema el módulo de otro.
ALMACENES_NATIVOS = {
    "keyring.backends.macOS": "el Keychain de macOS",
    "keyring.backends.Windows": "el Administrador de credenciales de Windows",
    "keyring.backends.SecretService": "el Secret Service de Linux (GNOME, KDE)",
    "keyring.backends.libsecret": "el Secret Service de Linux (libsecret)",
    "keyring.backends.kwallet": "la cartera de KDE (KWallet)",
}

# Backends que existen para que ``keyring`` no falle: no guardan nada, o lo guardan donde cualquiera
# lo lee. El de archivo de ``keyrings.alt`` cae en el segundo caso, y es el que más se cuela al
# instalar dependencias: si está activo, los tokens de un buzón quedarían en un fichero en claro.
ALMACENES_SIN_PROTECCION = ("keyrings.", "keyring.backends.fail", "keyring.backends.null")

_MENSAJE_SIN_LLAVERO = (
    "No hay ningún llavero del sistema utilizable, y los tokens del correo no se guardan fuera de "
    "él. En macOS es el Keychain, en Windows el Administrador de credenciales y en Linux el "
    "Secret Service o KWallet: instálalo o desbloquéalo y vuelve a conectar la cuenta."
)


class BovedaError(RuntimeError):
    """La caché de tokens no se puede usar; nunca se cae a un archivo en claro."""


class SinLlavero(BovedaError):
    """No hay llavero del sistema: sin él no se guardan tokens de correo."""


class CacheDemasiadoGrande(BovedaError):
    """La lista de tokens no cabe en una entrada del llavero."""


def llavero_activo() -> Llavero:
    """El llavero nativo del sistema, o ``SinLlavero``. No hay término medio.

    En macOS tiene que ser el Keychain, en Windows el Administrador de credenciales y en Linux el
    Secret Service o KWallet. Un backend que escribe en un archivo, o el que solo sirve para que
    ``keyring`` no reviente, no vale: es exactamente donde no queremos un token de correo.
    """

    try:
        backend = keyring.get_keyring()
    except _SIN_LLAVERO:
        raise SinLlavero(_MENSAJE_SIN_LLAVERO) from None
    except Exception:  # un backend roto no puede tumbar el módulo con su traza
        raise SinLlavero(_MENSAJE_SIN_LLAVERO) from None
    modulo = type(backend).__module__
    if modulo == "keyring.backends.chainer":
        miembros = [_llavero_de(item) for item in getattr(backend, "backends", [])]
        if not miembros:
            raise SinLlavero(_MENSAJE_SIN_LLAVERO)
        nombres = " + ".join(dict.fromkeys(miembro.nombre for miembro in miembros))
        return Llavero(nombre=nombres, modulo="keyring.backends.chainer")
    return _llavero_de(backend)


def _llavero_de(backend: object) -> Llavero:
    modulo = type(backend).__module__
    if modulo.startswith(ALMACENES_SIN_PROTECCION):
        raise SinLlavero(
            "El llavero activo no es el del sistema (" + modulo + "): guarda las credenciales "
            "donde no está protegido. Los tokens del correo no se escriben ahí. Configura el "
            "llavero nativo de tu sistema o desinstala ese backend."
        )
    for conocido, nombre in ALMACENES_NATIVOS.items():
        if modulo == conocido or modulo.startswith(conocido + "."):
            return Llavero(nombre=nombre, modulo=modulo)
    raise SinLlavero(
        "No reconozco el llavero activo (" + modulo + ") como el del sistema, así que no guardo "
        "tokens del correo en él. El nativo es el Keychain en macOS, el Administrador de "
        "credenciales en Windows y el Secret Service o KWallet en Linux."
    )


def estado_llavero() -> dict:
    """Qué almacén se usaría, sin abrirlo y sin leer nada suyo. Para el estado de la herramienta."""

    try:
        activo = llavero_activo()
    except SinLlavero as exc:
        return {"disponible": False, "almacen": None, "modulo": None, "motivo": str(exc)}
    return {
        "disponible": True,
        "almacen": activo.nombre,
        "modulo": activo.modulo,
        "motivo": "",
    }


@dataclass(frozen=True, slots=True)
class Llavero:
    """El almacén del sistema que se va a usar, con su nombre legible."""

    nombre: str
    modulo: str


def _comprobar_cuenta(cuenta: str) -> str:
    limpia = cuenta.strip()
    if not limpia or len(limpia) > 200 or any(caracter in limpia for caracter in "\r\n\0"):
        raise BovedaError("El identificador de cuenta no es válido")
    return limpia


class BovedaTokens:
    """Una entrada del llavero con la lista de tokens serializada, más la cuenta elegida."""

    def __init__(self, servicio: str = SERVICIO, max_bytes: int = 2_400) -> None:
        if not 1_024 <= max_bytes <= 65_536:
            raise BovedaError("max_bytes fuera de rango")
        self.servicio = servicio
        self.max_bytes = max_bytes

    # --- lectura y escritura de la lista de tokens -------------------------------------

    def leer_tokens(self) -> str | None:
        llavero_activo()
        try:
            valor = keyring.get_password(self.servicio, ENTRADA_TOKENS)
        except _SIN_LLAVERO:
            raise SinLlavero(
                "No hay llavero del sistema, y los tokens del correo no se guardan fuera de él. "
                "Instala o desbloquea el llavero (Keychain, Credential Manager o libsecret) y "
                "vuelve a conectar la cuenta."
            ) from None
        except (KeyringError, OSError, ValueError):
            raise BovedaError(
                "No se pudo leer el llavero del sistema; no se ha tocado ningún token."
            ) from None
        except Exception:
            # El backend de Windows relanza `pywintypes.error`, que no es KeyringError. Cualquier
            # fallo del almacén se cuenta igual, sin arrastrar su traza ni su mensaje.
            raise BovedaError(
                "El llavero del sistema falló al leer; no se ha tocado nada."
            ) from None
        if valor is not None and len(valor.encode("utf-8")) > self.max_bytes:
            raise CacheDemasiadoGrande(
                "La lista de tokens guardada no cabe en el llavero. Desconecta una cuenta y "
                "vuelve a conectar la que uses."
            )
        return valor

    def guardar_tokens(self, serializada: str) -> None:
        llavero_activo()
        datos = serializada.encode("utf-8")
        if len(datos) > self.max_bytes:
            raise CacheDemasiadoGrande(
                "La lista de tokens no cabe en el llavero. Desconecta alguna cuenta antes de "
                "conectar otra."
            )
        try:
            keyring.set_password(self.servicio, ENTRADA_TOKENS, serializada)
        except _SIN_LLAVERO:
            raise SinLlavero(
                "No hay llavero del sistema, y los tokens del correo no se escriben en un archivo. "
                "No se ha guardado nada."
            ) from None
        except (KeyringError, OSError, ValueError):
            raise BovedaError("No se pudo escribir en el llavero del sistema.") from None
        except Exception:
            raise BovedaError(
                "El llavero del sistema rechazó el valor (en Windows, el Administrador de "
                "credenciales no admite una entrada grande). No se ha guardado nada: desconecta "
                "alguna cuenta y vuelve a conectar."
            ) from None

    def borrar_tokens(self) -> None:
        self._borrar(ENTRADA_TOKENS)

    def hay_tokens(self) -> bool:
        return self.leer_tokens() is not None

    # --- la cuenta elegida, explícitamente ---------------------------------------------

    def cuenta_elegida(self) -> str | None:
        llavero_activo()
        try:
            return keyring.get_password(self.servicio, ENTRADA_CUENTA)
        except _SIN_LLAVERO:
            raise SinLlavero(
                "No hay llavero del sistema: no hay cuenta de correo elegida."
            ) from None
        except (KeyringError, OSError, ValueError):
            raise BovedaError("No se pudo leer el llavero del sistema.") from None
        except Exception:
            raise BovedaError("El llavero del sistema falló al leer.") from None

    def elegir_cuenta(self, cuenta: str) -> None:
        llavero_activo()
        limpia = _comprobar_cuenta(cuenta)
        try:
            keyring.set_password(self.servicio, ENTRADA_CUENTA, limpia)
        except _SIN_LLAVERO:
            raise SinLlavero("No hay llavero del sistema: no se puede fijar la cuenta.") from None
        except (KeyringError, OSError, ValueError):
            raise BovedaError("No se pudo escribir en el llavero del sistema.") from None
        except Exception:
            raise BovedaError(
                "El llavero del sistema rechazó el valor (en Windows, el Administrador de "
                "credenciales no admite una entrada grande). No se ha guardado nada: desconecta "
                "alguna cuenta y vuelve a conectar."
            ) from None

    def olvidar_cuenta(self) -> None:
        self._borrar(ENTRADA_CUENTA)

    # --- utilidades ---------------------------------------------------------------------

    def _borrar(self, entrada: str) -> None:
        try:
            keyring.delete_password(self.servicio, entrada)
        except (keyring.errors.PasswordDeleteError, *_SIN_LLAVERO):
            return
        except (KeyringError, OSError, ValueError):
            raise BovedaError("No se pudo borrar del llavero del sistema.") from None
        except Exception:
            raise BovedaError("El llavero del sistema falló al borrar.") from None


def leer_json(texto: str | None) -> dict:
    """La lista serializada como diccionario; una lista ilegible falla cerrada."""

    if not texto:
        return {}
    try:
        datos = json.loads(texto)
    except ValueError:
        raise BovedaError(
            "La lista de tokens guardada no se puede leer. Desconecta la cuenta y vuelve a "
            "conectar; no se ha tocado nada."
        ) from None
    if not isinstance(datos, dict):
        raise BovedaError("La lista de tokens guardada no tiene la forma esperada.")
    return datos
