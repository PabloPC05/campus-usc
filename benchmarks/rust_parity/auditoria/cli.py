"""La puerta de entrada de la auditoría.

    python -m auditoria.cli capacidades   # qué acepta de verdad el binario
    python -m auditoria.cli superficie    # 4 de 100, recursos, prompts, deriva
    python -m auditoria.cli diferencial   # los dos servidores, el mismo Campus
    python -m auditoria.cli medir         # mismo perfil; carga completa aparte
    python -m auditoria.cli todo          # las cuatro y el informe en markdown

No toca el producto, no abre red fuera de 127.0.0.1, no lee credenciales y no escribe fuera
de `resultados/`. El código de salida es 1 solo si hay un bloqueante según los criterios de
`criterios()`; la ausencia de piloto sale como «no medido» y código 0, porque no medir no es
aprobar ni suspender.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import sys
import time
from pathlib import Path
from typing import Any

from . import adaptador, diferencial, fixtures, integracion, medir, superficie

AQUI = Path(__file__).resolve().parent.parent
RAIZ_REPO = AQUI.parent.parent
RAIZ_SALIDA = AQUI / "resultados" / "auditoria"


def _ahora() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def _entorno() -> dict[str, Any]:
    return {
        "sistema": platform.platform(),
        "maquina": platform.machine(),
        "python": platform.python_version(),
        "nucleos": os.cpu_count(),
    }


def criterios(
    *,
    capacidades: dict[str, Any] | None,
    superficie_doc: dict[str, Any] | None,
    diferencial_doc: dict[str, Any] | None,
) -> dict[str, Any]:
    """Los criterios, escritos como código para que no dependan de cómo suene el informe.

    * **No-go** si el binario no es nativo, si lo publicado no coincide con lo declarado o
      si hay una diferencia grave de comportamiento en un caso catalogado.
    * **Go con condiciones** si lo anterior está limpio: la cobertura es la declarada (4 de
      100), los efectos no son observables y la fase 2 no puede empezar todavía.
    * **No medido** mientras falte el binario: no se aprueba por ausencia de pruebas.
    """

    bloqueantes: list[str] = []
    condiciones: list[str] = []
    if capacidades is not None and not capacidades.get("binario", {}).get("disponible"):
        bloqueantes.append(f"sin binario: {capacidades.get('binario', {}).get('motivo')}")
    if superficie_doc and superficie_doc.get("veredicto") == "no_medido":
        bloqueantes.append(f"superficie no medida: {superficie_doc.get('motivo')}")
    if superficie_doc and superficie_doc.get("veredicto") != "no_medido":
        if superficie_doc["superficie"]["deriva_grave"]:
            bloqueantes.append(
                f"{superficie_doc['superficie']['deriva_grave']} diferencias graves de contrato "
                "en herramientas declaradas"
            )
        if superficie_doc["superficie"]["sobrantes"]:
            bloqueantes.append("el piloto anuncia herramientas que el oráculo no publica")
        if any(
            item["severidad"] == "grave" for item in superficie_doc.get("copias_estaticas") or []
        ):
            bloqueantes.append("las copias estáticas del piloto no coinciden con el oráculo")
        if superficie_doc["superficie"]["recursos_faltantes"]:
            condiciones.append(
                f"{len(superficie_doc['superficie']['recursos_faltantes'])} recursos sin publicar"
            )
        if superficie_doc["superficie"]["prompts_faltantes"]:
            condiciones.append(
                f"{len(superficie_doc['superficie']['prompts_faltantes'])} prompts sin publicar"
            )
        condiciones.append(
            "cobertura declarada: "
            f"{superficie_doc['superficie']['herramientas_publicadas']} de "
            f"{superficie_doc['superficie']['herramientas_del_oraculo']} herramientas"
        )
    if diferencial_doc and diferencial_doc.get("veredicto") == "no_medido":
        bloqueantes.append(f"diferencial no medido: {diferencial_doc.get('motivo')}")
    if diferencial_doc and diferencial_doc.get("veredicto") != "no_medido":
        resumen = diferencial_doc["resumen"]
        if resumen["diferencias_graves"]:
            bloqueantes.append(
                f"{resumen['diferencias_graves']} diferencias graves en "
                f"{resumen['casos']} casos diferenciales"
            )
        if resumen["estados"].get("no_medido_sin_piloto"):
            bloqueantes.append("hay casos que no se midieron")
        if resumen["avisos"]:
            condiciones.append(f"{resumen['avisos']} avisos no graves en el diferencial")
        condiciones.append(
            "efectos del piloto no observables: la paridad de peticiones al webservice no "
            "se puede verificar desde fuera"
        )
    if bloqueantes:
        decision = "no-go"
    elif capacidades is None and superficie_doc is None and diferencial_doc is None:
        decision = "no medido"
    else:
        decision = "go con condiciones"
    return {
        "decision": decision,
        "bloqueantes": bloqueantes,
        "condiciones": condiciones,
        "fase_2_puede_empezar": decision == "go con condiciones",
    }


def _capacidades(raiz: Path) -> dict[str, Any]:
    binario = adaptador.Binario.descubrir(raiz)
    documento = (
        binario.capacidades()
        if binario.disponible
        else {
            "binario": binario.identidad(),
            "pruebas": {},
            "cumple_contrato_de_44": False,
        }
    )
    documento["contrato_del_arnes"] = diferencial.solapamiento_con_el_arnes()
    return documento


def _publicar(documento: dict[str, Any], nombre: str, *, como_json: bool, legible: str) -> None:
    """Una sola salida por stdout: el JSON entero o el resumen, nunca los dos mezclados."""

    if como_json:
        print(json.dumps(documento, ensure_ascii=False))
        return
    print(legible)
    print(f"datos: {_guardar(documento, nombre)}")


def _guardar(documento: dict[str, Any], nombre: str) -> Path:
    RAIZ_SALIDA.mkdir(parents=True, exist_ok=True)
    destino = RAIZ_SALIDA / f"{nombre}.json"
    destino.write_text(json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return destino


def _tabla(filas: list[tuple[str, Any]]) -> str:
    return "\n".join(f"| {clave} | {valor} |" for clave, valor in filas)


def _informe_markdown(documento: dict[str, Any]) -> str:
    criterios = documento["criterios"]
    linea = [
        "# Auditoría independiente del piloto Rust",
        "",
        f"Generado por `benchmarks/rust_parity/auditoria` el {documento['generado']}.",
        "Sin red fuera de 127.0.0.1, sin credenciales, sin llaveros y sin tocar el producto.",
        "",
        "## Decisión",
        "",
        f"**{criterios['decision']}** — fase 2 puede empezar: "
        f"**{'sí' if criterios['fase_2_puede_empezar'] else 'no'}**",
        "",
    ]
    if criterios["bloqueantes"]:
        linea += ["Bloqueantes:", ""]
        linea += [f"- {item}" for item in criterios["bloqueantes"]]
        linea.append("")
    if criterios["condiciones"]:
        linea += ["Condiciones:", ""]
        linea += [f"- {item}" for item in criterios["condiciones"]]
        linea.append("")
    capacidades = documento.get("capacidades") or {}
    if capacidades:
        linea += [
            "## Lo que el binario acepta de verdad",
            "",
            f"Binario: `{capacidades.get('binario', {}).get('ruta')}` "
            f"({capacidades.get('binario', {}).get('bytes')} bytes, "
            f"`{capacidades.get('binario', {}).get('version')}`)",
            "",
            "| prueba | acepta | código |",
            "| --- | --- | --- |",
        ]
        for nombre, prueba in (capacidades.get("pruebas") or {}).items():
            linea.append(
                f"| `{nombre}` | {'sí' if prueba.get('acepta') else 'no'} | "
                f"{prueba.get('codigo', '')} |"
            )
        linea += [
            "",
            f"¿Cumple la línea de órdenes del contrato de #44? "
            f"**{'sí' if capacidades.get('cumple_contrato_de_44') else 'no'}**",
            "",
        ]
    if documento.get("fixtures"):
        linea += [
            "## Fixtures",
            "",
            "```",
            fixtures.resumen_legible(documento["fixtures"]),
            "```",
            "",
        ]
    if documento.get("superficie"):
        sup = documento["superficie"]["superficie"]
        linea += [
            "## Superficie",
            "",
            "| qué | oráculo #34 | piloto #43 |",
            "| --- | --- | --- |",
            f"| herramientas | {sup['herramientas_del_oraculo']} | "
            f"{sup['herramientas_publicadas']} |",
            f"| recursos | {sup['recursos_esperados']} | {sup['recursos_publicados']} |",
            f"| prompts | {sup['prompts_esperados']} | {sup['prompts_publicados']} |",
            f"| bytes de `tools/list` | {sup['bytes_tools_list_oraculo']} | "
            f"{sup['bytes_tools_list_piloto']} |",
            "",
            f"Cobertura declarada: **{sup['cobertura']:.1%}** "
            f"({sup['herramientas_publicadas']} de {sup['herramientas_del_oraculo']}).",
            f"Deriva de contrato en lo publicado: {len(sup['deriva_de_contrato'])} "
            f"(graves: {sup['deriva_grave']}).",
            "",
        ]
    if documento.get("diferencial"):
        dif = documento["diferencial"]
        if dif.get("veredicto") == "no_medido":
            linea += ["## Diferencial", "", f"No medido: {dif.get('motivo')}", ""]
        else:
            resumen = dif["resumen"]
            linea += [
                "## Diferencial",
                "",
                f"Veredicto: **{resumen['veredicto']}** · casos: {resumen['casos']} · "
                f"graves: {resumen['diferencias_graves']} · avisos: {resumen['avisos']}",
                "",
                "| herramienta | estados |",
                "| --- | --- |",
            ]
            for nombre, cuenta in resumen["por_herramienta"].items():
                linea.append(
                    f"| `{nombre}` | "
                    + ", ".join(f"{estado}: {veces}" for estado, veces in cuenta.items())
                    + " |"
                )
            linea.append("")
            if resumen["diferencias_graves"]:
                linea += ["Diferencias graves:", ""]
                for caso in dif["casos"]:
                    for diferencia in caso.get("diferencias") or []:
                        if diferencia.get("severidad") != "grave":
                            continue
                        linea.append(
                            f"- `{caso['caso']}` → `{diferencia['ruta']}` ({diferencia['tipo']})"
                        )
                linea.append("")
    if documento.get("mediciones"):
        linea += [
            "## Medido (mismo perfil)",
            "",
            "```",
            medir.resumen_legible(documento["mediciones"]),
            "```",
            "",
        ]
    return "\n".join(linea)


def _todo(raiz: Path, repeticiones: int) -> int:
    documento: dict[str, Any] = {
        "esquema": 1,
        "generado": _ahora(),
        "entorno": _entorno(),
        "capacidades": _capacidades(raiz),
    }
    documento["superficie"] = superficie.ejecutar_superficie(raiz)
    documento["fixtures"] = fixtures.revisar(raiz)
    documento["integracion"] = integracion.detectar(raiz)
    documento["diferencial"] = diferencial.ejecutar_diferencial(raiz, AQUI)
    documento["mediciones"] = medir.ejecutar_mediciones(raiz, repeticiones=repeticiones)
    documento["criterios"] = criterios(
        capacidades=documento["capacidades"],
        superficie_doc=documento["superficie"],
        diferencial_doc=documento["diferencial"],
    )
    json_destino = _guardar(documento, "auditoria")
    RAIZ_SALIDA.mkdir(parents=True, exist_ok=True)
    md_destino = RAIZ_SALIDA / "AUDITORIA.md"
    md_destino.write_text(_informe_markdown(documento), encoding="utf-8")
    print(medir.resumen_legible(documento["mediciones"]))
    print()
    print(fixtures.resumen_legible(documento["fixtures"]))
    print()
    print(superficie.resumen_legible(documento["superficie"]))
    print()
    print(diferencial.resumen_legible(documento["diferencial"]))
    print()
    print(f"decisión: {documento['criterios']['decision']}")
    for bloqueante in documento["criterios"]["bloqueantes"]:
        print(f"  bloqueante: {bloqueante}")
    for condicion in documento["criterios"]["condiciones"]:
        print(f"  condición: {condicion}")
    print(f"informe: {md_destino}")
    print(f"datos:   {json_destino}")
    return 0


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="auditoria",
        description="Auditoría independiente del piloto Rust contra el oráculo de #34",
    )
    sub = parser.add_subparsers(dest="orden", required=True)
    sub.add_parser("capacidades", help="qué acepta de verdad el binario del piloto")
    for nombre, ayuda in (
        ("superficie", "herramientas, recursos, prompts y deriva de contrato"),
        ("fixtures", "¿se parecen los fixtures a un Moodle?"),
        ("integracion", "conflictos de workspace y registro entre las ramas"),
        ("diferencial", "los dos servidores contra el mismo Campus"),
    ):
        orden = sub.add_parser(nombre, help=ayuda)
        orden.add_argument("--json", action="store_true", help="el documento entero por stdout")
    medidas = sub.add_parser("medir", help="arranque, memoria y latencia con el mismo perfil")
    medidas.add_argument("--repeticiones", type=int, default=5)
    todo = sub.add_parser("todo", help="las cuatro cosas y el informe en markdown")
    todo.add_argument("--repeticiones", type=int, default=5)
    return parser


def main(argv: list[str] | None = None) -> int:
    argumentos = _parser().parse_args(argv)
    raiz = RAIZ_REPO
    como_json = bool(getattr(argumentos, "json", False))

    if argumentos.orden == "capacidades":
        documento = _capacidades(raiz)
        print(json.dumps(documento, ensure_ascii=False, indent=2))
        return 0

    if argumentos.orden == "superficie":
        documento = superficie.ejecutar_superficie(raiz)
        _publicar(
            documento,
            "superficie",
            como_json=como_json,
            legible=superficie.resumen_legible(documento),
        )
        return 1 if documento.get("veredicto") == "diferencias" else 0

    if argumentos.orden == "integracion":
        documento = integracion.detectar(raiz)
        _publicar(
            documento,
            "integracion",
            como_json=como_json,
            legible=integracion.resumen_legible(documento),
        )
        return 1 if documento.get("bloqueantes") else 0

    if argumentos.orden == "fixtures":
        documento = fixtures.revisar(raiz)
        _publicar(
            documento,
            "fixtures",
            como_json=como_json,
            legible=fixtures.resumen_legible(documento),
        )
        return 1 if documento.get("graves") else 0

    if argumentos.orden == "diferencial":
        documento = diferencial.ejecutar_diferencial(raiz, AQUI)
        _publicar(
            documento,
            "diferencial",
            como_json=como_json,
            legible=diferencial.resumen_legible(documento),
        )
        return 1 if (documento.get("resumen") or {}).get("diferencias_graves") else 0

    if argumentos.orden == "medir":
        documento = medir.ejecutar_mediciones(raiz, repeticiones=argumentos.repeticiones)
        _publicar(
            documento,
            "mediciones",
            como_json=como_json,
            legible=medir.resumen_legible(documento),
        )
        return 0

    return _todo(raiz, argumentos.repeticiones)


if __name__ == "__main__":
    sys.exit(main())
