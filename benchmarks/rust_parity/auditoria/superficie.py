"""Superficie: qué publica el piloto, qué publica el oráculo y qué se declara fuera.

La comparación de las cien herramientas contra cuatro no dice nada sobre la calidad del
piloto: dice cuánto alcance falta. Mezclarla con las diferencias de comportamiento (como
hacía el contrato del arnés) produce dos errores opuestos: un informe con 96 «graves» que
nadie puede leer, y la tentación de llamar «paridad» a lo que solo cubre cuatro casos.

Aquí se separa en tres cestas que no se suman:

1. **Fuera de alcance declarado** — herramientas del oráculo que el piloto no anuncia. No es
   un fallo de paridad; es la fase que queda por migrar, y se cuenta.
2. **Deriva de contrato** — una herramienta que el piloto anuncia con otro esquema, otras
   anotaciones o un título distinto. Eso sí rompe clientes y es grave.
3. **Recursos y prompts** — el oráculo publica 4 y 4; el piloto, ninguno. Un cliente que los
   pida recibe un error, así que es un hueco del piloto, no una diferencia de redacción.

Y una comprobación estática que no necesita binario: los JSON que el piloto copia del
oráculo (`rust/fixtures/protocol/tools/*.json`) tienen que seguir coincidiendo con el
contrato congelado. Si alguien regenera uno y se olvida del otro, se ve aquí.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from arnes import comparar, inventario

from . import adaptador


def _por_nombre(entradas: list[dict[str, Any]], clave: str) -> dict[str, dict[str, Any]]:
    return {str(entrada.get(clave)): entrada for entrada in entradas}


def comparar_copias_estaticas(raiz_repo: Path) -> list[dict[str, Any]]:
    """¿Siguen siendo iguales los JSON copiados a `rust/fixtures/protocol/tools/`?

    Es la comprobación que no necesita arrancar nada y que detecta el fallo más silencioso:
    un dorado regenerado en un lado y no en el otro.
    """

    carpeta = raiz_repo / "rust" / "fixtures" / "protocol" / "tools"
    documento = inventario.cargar(
        raiz_repo / "benchmarks" / "rust_parity" / "datos" / "inventario_python34.json"
    )
    referencia = _por_nombre(documento.get("herramientas") or [], "name")
    diferencias: list[dict[str, Any]] = []
    for ruta in sorted(carpeta.glob("*.json")):
        copia = json.loads(ruta.read_text(encoding="utf-8"))
        nombre = str(copia.get("name") or ruta.stem)
        esperado = referencia.get(nombre)
        if esperado is None:
            diferencias.append(
                {
                    "tipo": "herramienta_desconocida",
                    "nombre": nombre,
                    "severidad": comparar.GRAVE,
                    "detalle": "el piloto copia una herramienta que el oráculo no publica",
                }
            )
            continue
        for campo, tipo in (
            ("inputSchema", "esquema_entrada"),
            ("outputSchema", "esquema_salida"),
            ("annotations", "anotaciones"),
        ):
            detalle = comparar.diferencias_profundas(esperado.get(campo), copia.get(campo))
            if detalle:
                diferencias.append(
                    {
                        "tipo": tipo,
                        "nombre": nombre,
                        "severidad": comparar.GRAVE,
                        "detalle": detalle[:8],
                    }
                )
        if esperado.get("description") != copia.get("description"):
            diferencias.append(
                {
                    "tipo": "descripcion",
                    "nombre": nombre,
                    "severidad": comparar.AVISO,
                    "detalle": {
                        "bytes_esperado": len(str(esperado.get("description") or "").encode()),
                        "bytes_obtenido": len(str(copia.get("description") or "").encode()),
                    },
                }
            )
    return diferencias


def comparar_superficie(
    esperado: dict[str, Any], actual: dict[str, Any], implementadas: list[str]
) -> dict[str, Any]:
    """Tres cestas: fuera de alcance, deriva de contrato, recursos y prompts."""

    anunciadas = _por_nombre(actual.get("herramientas") or [], "name")
    declaradas = set(implementadas)
    fuera_de_alcance = sorted(
        set(_por_nombre(esperado.get("herramientas") or [], "name")) - set(anunciadas)
    )
    sobrantes = sorted(
        set(anunciadas) - set(_por_nombre(esperado.get("herramientas") or [], "name"))
    )
    no_declaradas = sorted(set(anunciadas) - declaradas)

    deriva: list[dict[str, Any]] = []
    referencia = _por_nombre(esperado.get("herramientas") or [], "name")
    for nombre in sorted(anunciadas.keys() & referencia.keys()):
        for campo, tipo in (
            ("inputSchema", "esquema_entrada"),
            ("outputSchema", "esquema_salida"),
            ("annotations", "anotaciones"),
        ):
            detalle = comparar.diferencias_profundas(
                referencia[nombre].get(campo), anunciadas[nombre].get(campo)
            )
            if detalle:
                deriva.append(
                    {
                        "tipo": tipo,
                        "nombre": nombre,
                        "severidad": comparar.GRAVE,
                        "detalle": detalle[:8],
                    }
                )
        if referencia[nombre].get("description") != anunciadas[nombre].get("description"):
            deriva.append(
                {
                    "tipo": "descripcion",
                    "nombre": nombre,
                    "severidad": comparar.AVISO,
                    "detalle": {
                        "bytes_esperado": len(
                            str(referencia[nombre].get("description") or "").encode()
                        ),
                        "bytes_obtenido": len(
                            str(anunciadas[nombre].get("description") or "").encode()
                        ),
                    },
                }
            )
        if referencia[nombre].get("title") != anunciadas[nombre].get("title"):
            deriva.append({"tipo": "titulo", "nombre": nombre, "severidad": comparar.AVISO})

    recursos_faltantes = sorted(
        set(_por_nombre(esperado.get("recursos") or [], "uri"))
        - set(_por_nombre(actual.get("recursos") or [], "uri"))
    )
    prompts_faltantes = sorted(
        set(_por_nombre(esperado.get("prompts") or [], "name"))
        - set(_por_nombre(actual.get("prompts") or [], "name"))
    )

    totales = len(esperado.get("herramientas") or [])
    publicadas = len(anunciadas)
    return {
        "herramientas_del_oraculo": totales,
        "herramientas_publicadas": publicadas,
        "cobertura": round(publicadas / totales, 4) if totales else 0.0,
        "declaradas_implementadas": sorted(declaradas),
        "fuera_de_alcance": fuera_de_alcance,
        "sobrantes": sobrantes,
        "no_declaradas": no_declaradas,
        "deriva_de_contrato": deriva,
        "deriva_grave": sum(1 for item in deriva if item["severidad"] == comparar.GRAVE),
        "recursos_esperados": len(esperado.get("recursos") or []),
        "recursos_publicados": len(actual.get("recursos") or []),
        "recursos_faltantes": recursos_faltantes,
        "prompts_esperados": len(esperado.get("prompts") or []),
        "prompts_publicados": len(actual.get("prompts") or []),
        "prompts_faltantes": prompts_faltantes,
        "bytes_tools_list_oraculo": esperado.get("bytes_tools_list"),
        "bytes_tools_list_piloto": actual.get("bytes_tools_list"),
        "protocolo_oraculo": esperado.get("protocolo"),
        "protocolo_piloto": actual.get("protocolo"),
    }


def ejecutar_superficie(raiz_repo: Path) -> dict[str, Any]:
    """Captura el contrato del piloto y lo compara con el congelado del oráculo."""

    ruta_inventario = (
        raiz_repo / "benchmarks" / "rust_parity" / "datos" / "inventario_python34.json"
    )
    esperado = inventario.cargar(ruta_inventario)
    binario = adaptador.Binario.descubrir(raiz_repo)
    estaticas = comparar_copias_estaticas(raiz_repo)
    if not binario.disponible:
        return {
            "esquema": 1,
            "veredicto": "no_medido",
            "motivo": binario.motivo,
            "copias_estaticas": estaticas,
        }
    from arnes import proceso

    caja = proceso.caja_temporal()
    try:
        servidor = binario.abrir(caja)
        servidor.inicializar()
        actual = inventario.capturar(servidor, origen={"tipo": "piloto-rust"})
        servidor.cerrar()
    finally:
        caja.limpiar()
    desde_fixtures = sorted(
        ruta.stem
        for ruta in (raiz_repo / "rust" / "fixtures" / "protocol" / "tools").glob("*.json")
    )
    superficie = comparar_superficie(esperado, actual, desde_fixtures)
    bloqueantes = []
    if superficie["deriva_grave"]:
        bloqueantes.append(f"{superficie['deriva_grave']} diferencias graves de contrato")
    if superficie["sobrantes"] or superficie["no_declaradas"]:
        bloqueantes.append("el piloto anuncia herramientas que no declara")
    if superficie["recursos_faltantes"]:
        bloqueantes.append(f"{len(superficie['recursos_faltantes'])} recursos sin publicar")
    if superficie["prompts_faltantes"]:
        bloqueantes.append(f"{len(superficie['prompts_faltantes'])} prompts sin publicar")
    if any(item["severidad"] == comparar.GRAVE for item in estaticas):
        bloqueantes.append("las copias estáticas del piloto no coinciden con el contrato")
    return {
        "esquema": 1,
        "veredicto": "diferencias" if bloqueantes else "igual_en_lo_publicado",
        "piloto": binario.identidad(),
        "copias_estaticas": estaticas,
        "superficie": superficie,
        "bloqueantes": bloqueantes,
    }


def resumen_legible(documento: dict[str, Any]) -> str:
    if documento.get("veredicto") == "no_medido":
        return f"superficie: no medido · {documento.get('motivo')}"
    superficie = documento["superficie"]
    lineas = [
        "superficie: "
        f"{superficie['herramientas_publicadas']}/{superficie['herramientas_del_oraculo']} "
        f"herramientas ({superficie['cobertura']:.1%})  ·  "
        f"recursos {superficie['recursos_publicados']}/{superficie['recursos_esperados']}  ·  "
        f"prompts {superficie['prompts_publicados']}/{superficie['prompts_esperados']}",
        f"  deriva de contrato: {len(superficie['deriva_de_contrato'])} "
        f"(graves: {superficie['deriva_grave']})",
        f"  fuera de alcance declarado: {len(superficie['fuera_de_alcance'])}",
    ]
    for bloqueante in documento.get("bloqueantes") or []:
        lineas.append(f"  bloqueante: {bloqueante}")
    return "\n".join(lineas)


__all__ = [
    "comparar_copias_estaticas",
    "comparar_superficie",
    "ejecutar_superficie",
    "resumen_legible",
]
