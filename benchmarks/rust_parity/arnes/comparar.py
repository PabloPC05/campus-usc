"""Comparar dos servidores MCP: qué cuenta como diferencia y qué no.

El arnés no compara cadenas: compara lo que un cliente nota. Por eso hay tres piezas:

1. **Normalización.** Antes de mirar nada se borra lo que cambia en cada ejecución y no
   significa nada: la ruta del directorio temporal, el puerto del servidor sintético, un
   PID o un reloj. Las fechas *no* se borran por defecto (una diferencia de zona horaria
   es justo lo que hay que ver); un caso tiene que pedirlo con `mascara_fechas`.
2. **Diferencia profunda.** Un recorrido por el JSON que dice la ruta exacta donde dos
   documentos se separan, con `esperado` y `obtenido`.
3. **Clasificación.** Cada diferencia sale `grave`, `aviso` o `informativo` según lo que
   el caso declare. Sin esta pieza el arnés mentiría en las dos direcciones: llamaría
   fallo a un texto de error redactado distinto y llamaría paridad a un esquema cambiado.

Además hay una regla que impide el falso positivo más fácil de todos: **la comparación
vacua**. Si los dos lados devuelven nada, no es «igual», es «no se midió».
"""

from __future__ import annotations

import json
import re
from typing import Any

GRAVE = "grave"
AVISO = "aviso"
INFORMATIVO = "informativo"

_ORDEN = {GRAVE: 0, AVISO: 1, INFORMATIVO: 2}

# Un instante ISO-8601 con hora, que es lo único que cambia entre dos ejecuciones.
_INSTANTE = re.compile(r"\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})?")
_FECHA = re.compile(r"^\d{4}-\d{2}-\d{2}$")


def canonico(valor: Any) -> str:
    """El mismo texto para el mismo contenido: claves ordenadas, sin espacios de más."""

    return json.dumps(valor, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def normalizar(
    valor: Any,
    *,
    raiz_temporal: str | None = None,
    puerto: int | None = None,
    mascara_fechas: bool = False,
) -> Any:
    """Copia con lo volátil sustituido por una marca estable."""

    if isinstance(valor, str):
        texto = valor
        if raiz_temporal:
            texto = texto.replace(raiz_temporal, "<caja>")
        if puerto:
            texto = re.sub(rf"(?<!\d){puerto}(?!\d)", "<puerto>", texto)
        if mascara_fechas and not _FECHA.fullmatch(texto):
            texto = _INSTANTE.sub("<instante>", texto)
        return texto
    if isinstance(valor, dict):
        return {
            clave: normalizar(
                item,
                raiz_temporal=raiz_temporal,
                puerto=puerto,
                mascara_fechas=mascara_fechas,
            )
            for clave, item in valor.items()
        }
    if isinstance(valor, list):
        return [
            normalizar(
                item,
                raiz_temporal=raiz_temporal,
                puerto=puerto,
                mascara_fechas=mascara_fechas,
            )
            for item in valor
        ]
    return valor


def diferencias_profundas(esperado: Any, obtenido: Any, ruta: str = "$") -> list[dict[str, Any]]:
    """Dónde se separan dos documentos JSON, con la ruta de cada separación."""

    if isinstance(esperado, dict) and isinstance(obtenido, dict):
        encontradas: list[dict[str, Any]] = []
        for clave in sorted(set(esperado) | set(obtenido)):
            subruta = f"{ruta}.{clave}"
            if clave not in obtenido:
                encontradas.append({"ruta": subruta, "tipo": "falta", "esperado": esperado[clave]})
            elif clave not in esperado:
                encontradas.append({"ruta": subruta, "tipo": "sobra", "obtenido": obtenido[clave]})
            else:
                encontradas += diferencias_profundas(esperado[clave], obtenido[clave], subruta)
        return encontradas
    if isinstance(esperado, list) and isinstance(obtenido, list):
        if len(esperado) != len(obtenido):
            return [
                {
                    "ruta": ruta,
                    "tipo": "longitud",
                    "esperado": len(esperado),
                    "obtenido": len(obtenido),
                }
            ]
        encontradas = []
        for indice, (izquierda, derecha) in enumerate(zip(esperado, obtenido, strict=True)):
            encontradas += diferencias_profundas(izquierda, derecha, f"{ruta}[{indice}]")
        return encontradas
    if type(esperado) is not type(obtenido):
        return [
            {
                "ruta": ruta,
                "tipo": "tipo",
                "esperado": type(esperado).__name__,
                "obtenido": type(obtenido).__name__,
            }
        ]
    if (
        isinstance(esperado, float)
        and isinstance(obtenido, float)
        and abs(esperado - obtenido) <= 1e-9 * max(1.0, abs(esperado))
    ):
        return []
    if esperado != obtenido:
        return [{"ruta": ruta, "tipo": "valor", "esperado": esperado, "obtenido": obtenido}]
    return []


# --- clasificación de errores de herramienta --------------------------------------

# Un cliente no lee el texto: distingue «no hay sesión» de «te falta un parámetro». Estas
# familias son lo que se compara; la prosa queda como informativa.
_FAMILIAS = (
    (
        "sesion_requerida",
        re.compile(r"no hay una sesi[oó]n|authenticationrequired|inicia sesi", re.I),
    ),
    ("capacidad", re.compile(r"no habilita estas funciones|accessexception|capability", re.I)),
    ("confirmacion_requerida", re.compile(r"confirmaci[oó]n|confirm_|requiere confirmar", re.I)),
    ("validacion", re.compile(r"validation error|field required|input should be|invalid", re.I)),
    ("no_encontrado", re.compile(r"not found|no existe|no encontrad", re.I)),
    ("limite", re.compile(r"l[ií]mite|too (large|long)|excede|supera", re.I)),
    ("politica", re.compile(r"no permitida|pol[ií]tica de destinos|unsafe", re.I)),
    ("red", re.compile(r"timeout|connection|conexi[oó]n|network", re.I)),
)


def familia_de_error(texto: str) -> str:
    for nombre, patron in _FAMILIAS:
        if patron.search(texto):
            return nombre
    return "otro"


def campo_de_validacion(texto: str) -> str | None:
    """En un error de validación de pydantic, el nombre del campo que falta o sobra."""

    coincidencia = re.search(r"\n([A-Za-z_][A-Za-z0-9_]*)\n", texto)
    return coincidencia.group(1) if coincidencia else None


def texto_de_resultado(resultado: dict[str, Any] | None) -> str:
    """El texto plano de un `tools/call`: los `content` de tipo text, unidos."""

    if not resultado:
        return ""
    partes = [
        bloque.get("text") or ""
        for bloque in resultado.get("content") or []
        if isinstance(bloque, dict) and bloque.get("type") == "text"
    ]
    return "\n".join(partes).strip()


def es_vacuo(resultado: dict[str, Any] | None, error: dict[str, Any] | None) -> bool:
    """Cierto si la respuesta no dice nada: ni contenido, ni error, ni estructura."""

    if error is not None:
        return False
    if not resultado:
        return True
    contenido = resultado.get("content")
    if contenido is None:
        return not resultado
    return isinstance(contenido, list) and len(contenido) == 0


def resumen_de_llamada(respuesta_bruta: dict[str, Any] | None) -> dict[str, Any]:
    """Cómo se compara una respuesta `tools/call`: sin prosa, con la familia de error."""

    if respuesta_bruta is None:
        return {"clase": "sin_respuesta"}
    error = respuesta_bruta.get("error")
    resultado = respuesta_bruta.get("result")
    if error is not None:
        return {
            "clase": "error_jsonrpc",
            "codigo": error.get("code"),
            "familia": familia_de_error(str(error.get("message") or "")),
            "texto": str(error.get("message") or ""),
        }
    texto = texto_de_resultado(resultado)
    es_error = bool((resultado or {}).get("isError"))
    return {
        "clase": "error_herramienta" if es_error else "resultado",
        "familia": familia_de_error(texto) if es_error else None,
        "campo": campo_de_validacion(texto) if es_error else None,
        "texto": texto,
        "estructurado": (resultado or {}).get("structuredContent"),
        "vacuo": es_vacuo(resultado, None),
    }


def clasificar_diferencia(diferencia: dict[str, Any], reglas: dict[str, Any]) -> str:
    """La severidad de una diferencia, según lo que el caso declare para esa ruta."""

    por_ruta: dict[str, str] = reglas.get("severidad_por_ruta") or {}
    for patron, severidad in por_ruta.items():
        if re.search(patron, diferencia["ruta"]):
            return severidad
    return reglas.get("severidad_por_defecto", GRAVE)


def ordenar(diferencias: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return sorted(
        diferencias,
        key=lambda item: (_ORDEN.get(item.get("severidad", GRAVE), 9), item.get("ruta", "")),
    )


def contar(diferencias: list[dict[str, Any]]) -> dict[str, int]:
    cuenta = {GRAVE: 0, AVISO: 0, INFORMATIVO: 0}
    for diferencia in diferencias:
        severidad = diferencia.get("severidad", GRAVE)
        cuenta[severidad] = cuenta.get(severidad, 0) + 1
    return cuenta
