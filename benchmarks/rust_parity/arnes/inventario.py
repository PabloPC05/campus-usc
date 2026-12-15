"""El contrato congelado: las cien herramientas tal y como las publica el servidor real.

Esto no se escribe a mano. Se captura del oráculo por el mismo transporte que usa un
cliente MCP (`tools/list`, `resources/list`, `prompts/list`) y se guarda con una huella
SHA-256 del documento canónico. A partir de ahí, la pregunta deja de ser «¿se parecen?» y
pasa a ser «¿el piloto publica exactamente esto?», que se puede contestar.

Lo que es grave y lo que no:

* **Grave**: una herramienta que falta, una que sobra, un esquema distinto, anotaciones
  distintas, un recurso o un prompt cambiado. Un cliente decide con eso.
* **Aviso**: el texto de la descripción. El piloto puede redactar distinto sin romper
  nada, pero se cuenta y se mide el tamaño, porque es lo que paga cada cliente al
  conectarse.
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Any

from .comparar import AVISO, GRAVE, canonico, diferencias_profundas

CAMPOS = ("name", "title", "description", "inputSchema", "outputSchema", "annotations")
ESQUEMA = 1


def _limpia(elemento: dict[str, Any]) -> dict[str, Any]:
    return {campo: elemento[campo] for campo in CAMPOS if campo in elemento}


def _bytes_de_tools_list(herramientas: list[dict[str, Any]]) -> int:
    """Lo que ocupa `tools/list`, con la misma serialización que usa el manifiesto."""

    return len(canonico(herramientas).encode("utf-8"))


def capturar(servidor: Any, *, origen: dict[str, Any]) -> dict[str, Any]:
    """La instantánea del contrato, a partir de un servidor ya inicializado."""

    herramientas = sorted(
        (_limpia(item) for item in servidor.listar_herramientas()),
        key=lambda item: str(item.get("name")),
    )
    recursos = sorted(servidor.listar_recursos(), key=lambda item: str(item.get("uri")))
    prompts = sorted(servidor.listar_prompts(), key=lambda item: str(item.get("name")))
    documento: dict[str, Any] = {
        "esquema": ESQUEMA,
        "origen": origen,
        "protocolo": servidor.protocolo,
        "servidor": _servidor(servidor),
        "cuentas": {
            "herramientas": len(herramientas),
            "recursos": len(recursos),
            "prompts": len(prompts),
        },
        "bytes_tools_list": _bytes_de_tools_list(herramientas),
        "herramientas": herramientas,
        "recursos": recursos,
        "prompts": prompts,
    }
    documento["huella"] = hashlib.sha256(
        canonico({"herramientas": herramientas, "recursos": recursos, "prompts": prompts}).encode(
            "utf-8"
        )
    ).hexdigest()
    return documento


def _servidor(servidor: Any) -> dict[str, Any]:
    try:
        info = servidor.inicializar()
    except Exception:  # noqa: BLE001 - un servidor ya inicializado puede no repetir el saludo
        return {}
    return dict(info.get("serverInfo") or {})


def guardar(documento: dict[str, Any], ruta: Path) -> None:
    ruta.parent.mkdir(parents=True, exist_ok=True)
    ruta.write_text(
        json.dumps(documento, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )


def cargar(ruta: Path) -> dict[str, Any]:
    return json.loads(ruta.read_text(encoding="utf-8"))


def diferencias(esperado: dict[str, Any], obtenido: dict[str, Any]) -> list[dict[str, Any]]:
    """Compara dos instantáneas del contrato y clasifica cada separación."""

    encontradas: list[dict[str, Any]] = []

    def _anotar(tipo: str, nombre: str, severidad: str, detalle: Any = None) -> None:
        encontradas.append(
            {"tipo": tipo, "nombre": nombre, "severidad": severidad, "detalle": detalle}
        )

    for campo, clave in (
        ("herramientas", "name"),
        ("recursos", "uri"),
        ("prompts", "name"),
    ):
        por_nombre_esperado = {item.get(clave): item for item in esperado.get(campo) or []}
        por_nombre_obtenido = {item.get(clave): item for item in obtenido.get(campo) or []}
        for nombre in sorted(set(por_nombre_esperado) - set(por_nombre_obtenido), key=str):
            _anotar(f"{campo[:-1]}_faltante", str(nombre), GRAVE)
        for nombre in sorted(set(por_nombre_obtenido) - set(por_nombre_esperado), key=str):
            _anotar(f"{campo[:-1]}_sobrante", str(nombre), GRAVE)
        if campo != "herramientas":
            for nombre in sorted(set(por_nombre_esperado) & set(por_nombre_obtenido), key=str):
                detalle = diferencias_profundas(
                    por_nombre_esperado[nombre], por_nombre_obtenido[nombre]
                )
                if detalle:
                    _anotar(f"{campo[:-1]}_cambiado", str(nombre), GRAVE, detalle[:6])
            continue
        for nombre in sorted(set(por_nombre_esperado) & set(por_nombre_obtenido), key=str):
            referencia = por_nombre_esperado[nombre]
            actual = por_nombre_obtenido[nombre]
            for campo_interno, tipo in (
                ("inputSchema", "esquema_entrada"),
                ("outputSchema", "esquema_salida"),
                ("annotations", "anotaciones"),
            ):
                detalle = diferencias_profundas(
                    referencia.get(campo_interno), actual.get(campo_interno)
                )
                if detalle:
                    _anotar(tipo, str(nombre), GRAVE, detalle[:8])
            if referencia.get("description") != actual.get("description"):
                _anotar(
                    "descripcion",
                    str(nombre),
                    AVISO,
                    {
                        "bytes_esperado": len(str(referencia.get("description") or "").encode()),
                        "bytes_obtenido": len(str(actual.get("description") or "").encode()),
                    },
                )
            if referencia.get("title") != actual.get("title"):
                _anotar("titulo", str(nombre), AVISO)

    cuentas_esperadas = esperado.get("cuentas") or {}
    cuentas_obtenidas = obtenido.get("cuentas") or {}
    if cuentas_esperadas != cuentas_obtenidas:
        _anotar(
            "cuentas",
            "cuentas",
            GRAVE,
            {"esperado": cuentas_esperadas, "obtenido": cuentas_obtenidas},
        )
    if esperado.get("huella") != obtenido.get("huella"):
        _anotar(
            "huella",
            "huella",
            AVISO,
            {"esperado": esperado.get("huella"), "obtenido": obtenido.get("huella")},
        )
    return encontradas


def resumen(documento: dict[str, Any]) -> dict[str, Any]:
    """Los números que se repiten en la documentación, sacados del documento congelado."""

    herramientas = documento.get("herramientas") or []
    solo_lectura = sum(
        1 for item in herramientas if (item.get("annotations") or {}).get("readOnlyHint")
    )
    return {
        "herramientas": len(herramientas),
        "recursos": len(documento.get("recursos") or []),
        "prompts": len(documento.get("prompts") or []),
        "solo_lectura": solo_lectura,
        "con_efecto": len(herramientas) - solo_lectura,
        "bytes_tools_list": documento.get("bytes_tools_list"),
        "huella": documento.get("huella"),
    }


def nombres(documento: dict[str, Any]) -> list[str]:
    return sorted(str(item.get("name")) for item in documento.get("herramientas") or [])
