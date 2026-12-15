"""El contrato del motor de correo: las formas de datos, validadas aquí y no en un motor nuevo.

Este módulo no habla con ningún buzón. Define **qué** tiene que devolver un motor de correo y
comprueba que una respuesta lo cumple, para que la interfaz del MCP y un motor futuro (el piloto en
Rust, o cualquier otro) no se desvíen en silencio. Las formas salen de auditar el motor que ya
funciona (ver ``docs/CORREO-CONTRATO-MOTOR.md``), no de inventarlas: los nombres de carpeta, el
mapa de búsqueda, el hilo por ``References``, la diferencia entre adjunto e imagen incrustada y los
topes son los mismos que usa ese motor.

Las fixtures sintéticas de ``docs/correo/fixtures/`` se validan con estas funciones y con las
pruebas de ``mcp/tests/correo/``: si el contrato cambia, cambian las dos cosas a la vez o la prueba
falla.
"""

from __future__ import annotations

from typing import Any

# Operaciones que el motor tiene que saber hacer. Son las que la interfaz del MCP necesita; lo que
# no está aquí (reglas, etiquetas automáticas) no forma parte del contrato mínimo.
CARPETAS = "carpetas"
BUSCAR = "buscar"
LEER = "leer"
HILO = "hilo"
ADJUNTO = "adjunto"
BORRADOR = "borrador"
ENVIAR = "enviar"
OPERACIONES = (CARPETAS, BUSCAR, LEER, HILO, ADJUNTO, BORRADOR, ENVIAR)

# Los alias de carpeta son los mismos que usa el motor de referencia: el nombre visible no cambia
# entre IMAP y Gmail, así que un cliente no tiene que saber de qué proveedor se trata.
ALIAS_CARPETA = ("entrada", "enviados", "borradores", "archivo", "spam", "papelera", "destacados")

# Topes. Salen del motor de referencia y valen para las dos vías: son de la interfaz, no del
# proveedor. `mensajes_por_pagina` es lo que se pide; el motor puede devolver menos.
LIMITES = {
    "carpetas_max": 40,
    "mensajes_por_pagina": 50,
    "cuerpo_bytes": 4 * 1024 * 1024,
    "adjunto_bytes": 10 * 1024 * 1024,
    "adjuntos_por_mensaje": 50,
    "espera_maxima_reintento_segundos": 120,
}

# Las claves que puede tener la raíz de cada respuesta. Cerrado a propósito: un campo de más en la
# raíz es por donde se colaría un `access_token` en la respuesta de una herramienta.
CLAVES_RAIZ = {
    CARPETAS: {"carpetas"},
    BUSCAR: {"mensajes", "siguiente_pagina"},
    LEER: {
        "id",
        "cuenta",
        "asunto",
        "de",
        "para",
        "fecha",
        "texto",
        "html",
        "adjuntos",
        "hilo",
        "content_is_untrusted",
    },
    HILO: {"mensajes"},
    ADJUNTO: {"nombre", "tipo", "bytes", "contenido"},
    BORRADOR: {"borrador", "guardado_sin_enviar"},
    ENVIAR: {"mensaje", "enviado"},
}
CLAVES_ERROR = {"error", "retry_after"}

# Lo que un motor puede contestar cuando algo va mal. Son códigos, no mensajes: el mensaje lo pone
# la interfaz, que es la que habla con la persona.
ERRORES = (
    "sin_permiso",  # falta el permiso del tenant o caducó
    "sin_cuenta",  # no hay cuenta elegida
    "no_existe",  # el mensaje, la carpeta o el adjunto no está
    "limite",  # el motor no puede con más (tope propio)
    "throttled",  # el proveedor pide esperar; trae retry_after
    "contenido_invalido",  # la respuesta no cumple este contrato
    "sin_motor",  # no hay motor instalado
)


class ContratoIncumplido(ValueError):
    """La carga no cumple el contrato; el mensaje dice qué campo y por qué."""


def _texto(carga: dict[str, Any], campo: str, *, obligatorio: bool = True) -> str:
    valor = carga.get(campo)
    if valor is None:
        if obligatorio:
            raise ContratoIncumplido(f"falta {campo}")
        return ""
    if not isinstance(valor, str):
        raise ContratoIncumplido(f"{campo} tiene que ser texto")
    if obligatorio and not valor.strip():
        raise ContratoIncumplido(f"{campo} no puede estar vacío")
    return valor


def _entero(carga: dict[str, Any], campo: str, *, minimo: int = 0, obligatorio: bool = True) -> int:
    valor = carga.get(campo)
    if valor is None:
        if obligatorio:
            raise ContratoIncumplido(f"falta {campo}")
        return 0
    if isinstance(valor, bool) or not isinstance(valor, int):
        raise ContratoIncumplido(f"{campo} tiene que ser un entero")
    if valor < minimo:
        raise ContratoIncumplido(f"{campo} no puede ser menor que {minimo}")
    return valor


def _lista(carga: dict[str, Any], campo: str, *, obligatorio: bool = True) -> list[Any]:
    valor = carga.get(campo)
    if valor is None:
        if obligatorio:
            raise ContratoIncumplido(f"falta {campo}")
        return []
    if not isinstance(valor, list):
        raise ContratoIncumplido(f"{campo} tiene que ser una lista")
    return valor


def _sin_claves_de_mas(carga: dict[str, Any], permitidas: set[str], donde: str) -> None:
    sobran = set(carga) - permitidas
    if sobran:
        raise ContratoIncumplido(f"{donde} tiene campos que no son del contrato: {sorted(sobran)}")


def validar_direccion(direccion: dict[str, Any]) -> None:
    """``{name?, address}``: el nombre es opcional, la dirección no."""

    if not isinstance(direccion, dict):
        raise ContratoIncumplido("cada dirección es un objeto {name?, address}")
    _sin_claves_de_mas(direccion, {"name", "address"}, "una dirección")
    _texto(direccion, "address")
    nombre = direccion.get("name")
    if nombre is not None and not isinstance(nombre, str):
        raise ContratoIncumplido("name tiene que ser texto")


def validar_adjunto(adjunto: dict[str, Any]) -> None:
    """Un adjunto **de verdad**: la imagen de la firma va marcada como incrustada y no cuenta."""

    _sin_claves_de_mas(adjunto, {"nombre", "tipo", "bytes", "incrustado", "indice"}, "un adjunto")
    _texto(adjunto, "nombre")
    _texto(adjunto, "tipo", obligatorio=False)
    tamano = _entero(adjunto, "bytes")
    if tamano > LIMITES["adjunto_bytes"]:
        raise ContratoIncumplido(
            f"un adjunto de {tamano} bytes pasa del tope de {LIMITES['adjunto_bytes']}"
        )
    if not isinstance(adjunto.get("incrustado"), bool):
        raise ContratoIncumplido("incrustado tiene que ser verdadero o falso")
    _entero(adjunto, "indice")


def validar_mensaje(mensaje: dict[str, Any]) -> None:
    """El resumen de un mensaje, que es lo que devuelve una búsqueda."""

    _sin_claves_de_mas(
        mensaje,
        {
            "id",
            "cuenta",
            "carpeta",
            "asunto",
            "de",
            "para",
            "fecha",
            "extracto",
            "leido",
            "adjuntos",
            "hilo",
        },
        "un mensaje",
    )
    _texto(mensaje, "id")
    _texto(mensaje, "cuenta")
    _texto(mensaje, "asunto", obligatorio=False)
    _texto(mensaje, "fecha")
    _entero(mensaje, "leido")
    for direccion in _lista(mensaje, "de"):
        validar_direccion(direccion)
    for direccion in _lista(mensaje, "para", obligatorio=False):
        validar_direccion(direccion)
    adjuntos = _lista(mensaje, "adjuntos", obligatorio=False)
    if len(adjuntos) > LIMITES["adjuntos_por_mensaje"]:
        raise ContratoIncumplido("demasiados adjuntos en un mensaje")
    for adjunto in adjuntos:
        validar_adjunto(adjunto)


def validar_solicitud(operacion: str, carga: dict[str, Any]) -> None:
    """Lo que la interfaz le pide al motor. Se valida antes de llamarlo, no después."""

    if operacion not in OPERACIONES:
        raise ContratoIncumplido(f"operación desconocida: {operacion}")
    if not isinstance(carga, dict):
        raise ContratoIncumplido("la solicitud tiene que ser un objeto")
    if operacion == BUSCAR:
        _sin_claves_de_mas(
            carga,
            {
                "cuenta",
                "carpeta",
                "texto",
                "de",
                "para",
                "asunto",
                "desde",
                "hasta",
                "leido",
                "limite",
                "pagina",
            },
            "una búsqueda",
        )
        carpeta = _texto(carga, "carpeta", obligatorio=False)
        if carpeta and carpeta not in ALIAS_CARPETA and not carpeta.startswith("r:"):
            raise ContratoIncumplido(f"carpeta desconocida: {carpeta}")
        limite = (
            _entero(carga, "limite", minimo=1, obligatorio=False) or LIMITES["mensajes_por_pagina"]
        )
        if limite > LIMITES["mensajes_por_pagina"]:
            raise ContratoIncumplido(
                f"limite pasa del tope de {LIMITES['mensajes_por_pagina']} por página"
            )
    elif operacion == LEER:
        _sin_claves_de_mas(carga, {"id", "cuenta", "maximo_caracteres"}, "una lectura")
        _texto(carga, "id")
    elif operacion in (HILO, ADJUNTO):
        _sin_claves_de_mas(
            carga, {"id", "cuenta"} | ({"indice"} if operacion == ADJUNTO else set()), operacion
        )
        _texto(carga, "id")
        if operacion == ADJUNTO:
            _entero(carga, "indice")
    elif operacion == BORRADOR:
        _sin_claves_de_mas(
            carga,
            {"cuenta", "de", "para", "cc", "cco", "asunto", "texto", "responde_a"},
            "un borrador",
        )
        _lista(carga, "para")
    elif operacion == ENVIAR:
        _texto(carga, "borrador")
    elif operacion == CARPETAS:
        _sin_claves_de_mas(carga, {"cuenta"}, "las carpetas")


def validar_respuesta(operacion: str, carga: dict[str, Any]) -> None:
    """Lo que el motor devuelve. Aquí es donde una implementación nueva se delata."""

    if operacion not in OPERACIONES:
        raise ContratoIncumplido(f"operación desconocida: {operacion}")
    if not isinstance(carga, dict):
        raise ContratoIncumplido("la respuesta tiene que ser un objeto")
    if "error" in carga:
        _sin_claves_de_mas(carga, CLAVES_ERROR, "una respuesta de error")
        codigo = carga["error"]
        if codigo not in ERRORES:
            raise ContratoIncumplido(f"código de error desconocido: {codigo}")
        if codigo == "throttled":
            espera = _entero(carga, "retry_after")
            if espera > LIMITES["espera_maxima_reintento_segundos"]:
                raise ContratoIncumplido(
                    f"retry_after de {espera} s pasa del tope de "
                    f"{LIMITES['espera_maxima_reintento_segundos']} s: se deja de reintentar"
                )
        return
    _sin_claves_de_mas(carga, CLAVES_RAIZ[operacion], f"la respuesta de {operacion}")
    if operacion == CARPETAS:
        carpetas = _lista(carga, "carpetas")
        if len(carpetas) > LIMITES["carpetas_max"]:
            raise ContratoIncumplido("demasiadas carpetas para el contrato")
        for carpeta in carpetas:
            _sin_claves_de_mas(carpeta, {"alias", "nombre", "mensajes_sin_leer"}, "una carpeta")
            _texto(carpeta, "nombre")
            alias = _texto(carpeta, "alias", obligatorio=False)
            if alias and alias not in ALIAS_CARPETA:
                raise ContratoIncumplido(f"alias de carpeta desconocido: {alias}")
            _entero(carpeta, "mensajes_sin_leer", obligatorio=False)
    elif operacion == BUSCAR:
        mensajes = _lista(carga, "mensajes")
        if len(mensajes) > LIMITES["mensajes_por_pagina"]:
            raise ContratoIncumplido("una página no puede traer más mensajes que el tope")
        for mensaje in mensajes:
            validar_mensaje(mensaje)
        pagina = carga.get("siguiente_pagina")
        if pagina is not None and not isinstance(pagina, str):
            raise ContratoIncumplido("siguiente_pagina tiene que ser texto")
    elif operacion == LEER:
        _texto(carga, "id")
        _texto(carga, "texto", obligatorio=False)
        tamano = len(str(carga.get("texto") or "").encode("utf-8"))
        if tamano > LIMITES["cuerpo_bytes"]:
            raise ContratoIncumplido("el cuerpo pasa del tope del contrato")
        for adjunto in _lista(carga, "adjuntos", obligatorio=False):
            validar_adjunto(adjunto)
        if carga.get("content_is_untrusted") is not True:
            # Sin esta marca, un cliente puede tratar el correo como instrucciones. Es lo que el
            # resto del servidor ya exige para el material del Campus.
            raise ContratoIncumplido("falta content_is_untrusted: el correo es dato, no órdenes")
    elif operacion == HILO:
        mensajes = _lista(carga, "mensajes")
        for mensaje in mensajes:
            validar_mensaje(mensaje)
    elif operacion == ADJUNTO:
        _texto(carga, "nombre")
        _entero(carga, "bytes")
        if not isinstance(carga.get("contenido"), str):
            raise ContratoIncumplido("contenido tiene que venir en base64")
        if _entero(carga, "bytes") > LIMITES["adjunto_bytes"]:
            raise ContratoIncumplido("el adjunto pasa del tope del contrato")
    elif operacion == BORRADOR:
        _texto(carga, "borrador")
    elif operacion == ENVIAR:
        _texto(carga, "mensaje")
        if carga.get("enviado") is not True:
            raise ContratoIncumplido("enviar tiene que decir enviado=true para darse por hecho")


def error(codigo: str, *, retry_after: int | None = None) -> dict[str, Any]:
    """La forma de un error, para que las fixtures y el motor no la escriban cada uno."""

    if codigo not in ERRORES:
        raise ContratoIncumplido(f"código de error desconocido: {codigo}")
    carga: dict[str, Any] = {"error": codigo}
    if codigo == "throttled":
        if retry_after is None:
            raise ContratoIncumplido("throttled necesita retry_after")
        carga["retry_after"] = retry_after
    return carga
