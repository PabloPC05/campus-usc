"""La puerta de entrada del arnés.

    python3 -m arnes.cli congelar          # fija el contrato del oráculo (una vez por cambio)
    python3 -m arnes.cli verificar         # ejecuta casos y compara (lo normal)
    python3 -m arnes.cli medir             # arranque, memoria, latencia y tamaño
    python3 -m arnes.cli contrato          # sólo la comparación del contrato

Nada de aquí toca el producto: se habla con el oráculo y con el piloto como un cliente
MCP más. El código de salida es 1 si hay diferencias graves, si una expectativa del
propio corpus no se cumple o si un caso no mide nada. La ausencia de piloto **no** es un
fallo: es un informe que dice «no medido», y así lo imprime.
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path
from typing import Any

from . import ejecutar, informe, inventario, medir, oraculo, proceso
from . import piloto as piloto_mod

AQUI = Path(__file__).resolve().parent.parent
RAIZ_REPO = AQUI.parent.parent
RUTA_INVENTARIO = AQUI / "datos" / "inventario_python34.json"
RUTA_FIXTURES = AQUI / "fixtures"
RUTA_RESULTADOS = AQUI / "resultados"


# --- fábricas ---------------------------------------------------------------------


def _abrir_oraculo(raiz: Path) -> Any:
    def _abrir(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None) -> Any:
        return oraculo.Oraculo(raiz_repo=raiz, puerto_sintetico=puerto).abrir(caja, extra=extra)

    return _abrir


def _abrir_piloto(binario: piloto_mod.Piloto) -> Any:
    def _abrir(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None) -> Any:
        return binario.abrir(caja, puerto_sintetico=puerto, extra=extra)

    return _abrir


def _elegir_piloto(argumento: str | None) -> piloto_mod.Piloto:
    if argumento:
        ruta = Path(argumento).expanduser()
        if not ruta.is_file():
            return piloto_mod.Piloto(None, f"no existe el binario {ruta}")
        problema = piloto_mod._comprobar_ejecutable(ruta)  # noqa: SLF001 - misma casa
        return piloto_mod.Piloto(None, problema) if problema else piloto_mod.Piloto(ruta)
    return piloto_mod.Piloto.buscar(RAIZ_REPO)


# --- congelar ---------------------------------------------------------------------


def _congelar(argumentos: argparse.Namespace) -> int:
    caja = proceso.caja_temporal()
    try:
        servidor = oraculo.Oraculo(raiz_repo=RAIZ_REPO).abrir(caja)
        servidor.inicializar()
        documento = inventario.capturar(
            servidor,
            origen={
                "tipo": "oraculo-python",
                "revision": oraculo.revision(RAIZ_REPO),
                "comando": servidor.comando,
            },
        )
        servidor.cerrar()
    finally:
        caja.limpiar()
    destino = Path(argumentos.salida) if argumentos.salida else RUTA_INVENTARIO
    inventario.guardar(documento, destino)
    resumen = inventario.resumen(documento)
    print(f"contrato congelado en {destino}")
    for clave, valor in resumen.items():
        print(f"  {clave}: {valor}")
    return 0


# --- contrato ---------------------------------------------------------------------


def _comparar_contrato() -> dict[str, Any]:
    if not RUTA_INVENTARIO.exists():
        return {
            "estado": "sin_congelar",
            "congelado": None,
            "vigente": None,
            "diferencias": [],
            "graves": 0,
            "mensaje": f"no hay contrato congelado en {RUTA_INVENTARIO}; ejecuta `congelar`",
        }
    esperado = inventario.cargar(RUTA_INVENTARIO)
    caja = proceso.caja_temporal()
    try:
        servidor = oraculo.Oraculo(raiz_repo=RAIZ_REPO).abrir(caja)
        servidor.inicializar()
        actual = inventario.capturar(
            servidor,
            origen={"tipo": "oraculo-python", "revision": oraculo.revision(RAIZ_REPO)},
        )
        servidor.cerrar()
    finally:
        caja.limpiar()
    diferencias = inventario.diferencias(esperado, actual)
    graves = sum(1 for diferencia in diferencias if diferencia.get("severidad") == "grave")
    return {
        "estado": "igual" if not diferencias else "diferencias",
        "congelado": inventario.resumen(esperado),
        "vigente": inventario.resumen(actual),
        "diferencias": diferencias,
        "graves": graves,
    }


# --- verificar --------------------------------------------------------------------


def _contrato_del_piloto(binario: piloto_mod.Piloto) -> dict[str, Any]:
    """Lo que el piloto publica, comparado con el contrato congelado.

    Sin esto, un piloto que sirve ochenta herramientas en vez de cien saldría «igual» en
    todos los casos que sí implementa: la comparación de casos no puede ver lo que no
    existe. Anclar la superficie aquí es lo que impide tapar herramientas que faltan.
    """

    esperado = inventario.cargar(RUTA_INVENTARIO)
    caja = proceso.caja_temporal()
    try:
        servidor = binario.abrir(caja)
        servidor.inicializar()
        actual = inventario.capturar(servidor, origen={"tipo": "piloto-rust"})
        servidor.cerrar()
    finally:
        caja.limpiar()
    diferencias = inventario.diferencias(esperado, actual)
    graves = sum(1 for diferencia in diferencias if diferencia.get("severidad") == "grave")
    return {
        "estado": "igual" if not diferencias else "diferencias",
        "publicado": inventario.resumen(actual),
        "diferencias": diferencias,
        "graves": graves,
    }


def _casos(argumentos: argparse.Namespace, contrato: dict[str, Any]) -> list[ejecutar.Caso]:
    casos = ejecutar.cargar_casos(AQUI)
    if not argumentos.sin_superficie and contrato.get("vigente"):
        casos += ejecutar.casos_de_superficie(
            inventario.cargar(RUTA_INVENTARIO) if RUTA_INVENTARIO.exists() else {"herramientas": []}
        )
    if argumentos.caso:
        casos = [caso for caso in casos if argumentos.caso in caso.id]
    return casos


def _verificar(argumentos: argparse.Namespace) -> int:
    empezado = time.perf_counter()
    contrato = _comparar_contrato()
    if contrato["estado"] == "sin_congelar":
        print(contrato["mensaje"], file=sys.stderr)
        return 2

    binario = _elegir_piloto(argumentos.piloto)
    abrir_oraculo = _abrir_oraculo(RAIZ_REPO)
    abrir_piloto = _abrir_piloto(binario) if binario.disponible else None
    if binario.disponible:
        contrato["piloto"] = _contrato_del_piloto(binario)

    todos = _casos(argumentos, contrato)
    sondas = [caso for caso in todos if caso.sonda]
    normales = [caso for caso in todos if not caso.sonda]

    observaciones_oraculo: dict[str, ejecutar.Observacion] = {}
    observaciones_piloto: dict[str, ejecutar.Observacion] = {}
    for grupo in _agrupar(normales):
        observaciones_oraculo.update(
            ejecutar.ejecutar_grupo(grupo, abrir=abrir_oraculo, raiz_fixtures=RUTA_FIXTURES)
        )
        if abrir_piloto is not None:
            observaciones_piloto.update(
                ejecutar.ejecutar_grupo(grupo, abrir=abrir_piloto, raiz_fixtures=RUTA_FIXTURES)
            )

    veredictos = []
    for caso in normales:
        veredictos.append(
            ejecutar.comparar_caso(
                caso,
                observaciones_oraculo.get(caso.id, ejecutar.Observacion(disponible=False)),
                observaciones_piloto.get(caso.id) if abrir_piloto else None,
            )
        )
    for caso in sondas:
        observado_oraculo = ejecutar.caso_de_sonda(caso, abrir_oraculo)
        observado_piloto = (
            ejecutar.caso_de_sonda(caso, abrir_piloto) if abrir_piloto is not None else None
        )
        veredictos.append(ejecutar.comparar_sonda(caso, observado_oraculo, observado_piloto))

    nombres = inventario.nombres(inventario.cargar(RUTA_INVENTARIO))
    cobertura = ejecutar.cobertura(todos, veredictos, nombres)
    global_ = ejecutar.veredicto_global(veredictos)
    documento = informe.construir(
        oraculo={
            "tipo": "oraculo-python",
            "comando": oraculo.Oraculo(raiz_repo=RAIZ_REPO).comando,
            "revision": oraculo.revision(RAIZ_REPO),
            "transporte_redirigido": True,
        },
        piloto=binario.identidad(),
        contrato=contrato,
        veredictos=veredictos,
        cobertura=cobertura,
        global_=global_,
        duracion_s=time.perf_counter() - empezado,
    )

    if argumentos.json:
        print(json.dumps(documento, ensure_ascii=False, indent=2))
    else:
        print(informe.consola(documento))
    if not argumentos.sin_guardar:
        carpeta = Path(argumentos.salida) if argumentos.salida else RUTA_RESULTADOS
        ruta_json, ruta_md = informe.guardar(documento, carpeta)
        if not argumentos.json:
            print(f"informe: {ruta_md}")

    return 1 if _hay_fallo(contrato, veredictos) else 0


def _agrupar(casos: list[ejecutar.Caso]) -> list[list[ejecutar.Caso]]:
    grupos: dict[tuple[str | None, str], list[ejecutar.Caso]] = {}
    for caso in casos:
        grupos.setdefault(caso.clave_de_grupo(), []).append(caso)
    return [sorted(grupo, key=lambda caso: caso.id) for grupo in grupos.values()]


def _hay_fallo(contrato: dict[str, Any], veredictos: list[dict[str, Any]]) -> bool:
    if contrato.get("graves"):
        return True
    if (contrato.get("piloto") or {}).get("graves"):
        return True
    return any(
        veredicto["estado"] in {"con_diferencias", "expectativa_incumplida", "vacio_en_oraculo"}
        for veredicto in veredictos
    )


# --- medir ------------------------------------------------------------------------


def _medir(argumentos: argparse.Namespace) -> int:
    binario = _elegir_piloto(argumentos.piloto)
    medido_oraculo = medir.medir_lado(
        lado="oráculo Python",
        abrir=_abrir_oraculo(RAIZ_REPO),
        caja_factory=proceso.caja_temporal,
        repeticiones=argumentos.repeticiones,
    )
    medido_piloto = None
    if binario.disponible:
        medido_piloto = medir.medir_lado(
            lado="piloto Rust",
            abrir=_abrir_piloto(binario),
            caja_factory=proceso.caja_temporal,
            binario=binario.ruta,
            repeticiones=argumentos.repeticiones,
        )
    mediciones = medir.tabla(medido_oraculo, medido_piloto)
    documento = {
        "esquema": 1,
        "generado": informe.ahora(),
        "entorno": informe.entorno_actual(),
        "lado_piloto": binario.identidad(),
        "mediciones": mediciones,
    }
    if argumentos.json:
        print(json.dumps(documento, ensure_ascii=False, indent=2))
    else:
        print(medir.resumen_legible(mediciones))
        for nota in mediciones["notas"]:
            print(f"  nota: {nota}")
    if not argumentos.sin_guardar:
        carpeta = Path(argumentos.salida) if argumentos.salida else RUTA_RESULTADOS
        carpeta.mkdir(parents=True, exist_ok=True)
        destino = carpeta / "mediciones.json"
        destino.write_text(
            json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        if not argumentos.json:
            print(f"mediciones: {destino}")
    return 0


# --- argparse ---------------------------------------------------------------------


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="paridad",
        description="Arnés diferencial entre el oráculo Python (#34) y el piloto Rust",
    )
    sub = parser.add_subparsers(dest="orden", required=True)

    congelar = sub.add_parser("congelar", help="fija el contrato del oráculo en datos/")
    congelar.add_argument("--salida", help="ruta alternativa del JSON congelado")
    congelar.set_defaults(func=_congelar)

    verificar = sub.add_parser("verificar", help="ejecuta el corpus y compara los dos lados")
    verificar.add_argument("--piloto", help="ruta del binario rust/pilot-core")
    verificar.add_argument("--caso", help="sólo los casos cuyo id contenga este texto")
    verificar.add_argument("--sin-superficie", action="store_true", help="sin casos derivados")
    verificar.add_argument("--sin-guardar", action="store_true", help="no escribe informe")
    verificar.add_argument("--salida", help="carpeta de informes")
    verificar.add_argument("--json", action="store_true", help="el informe entero por stdout")
    verificar.set_defaults(func=_verificar)

    medidas = sub.add_parser("medir", help="arranque, memoria, latencia y tamaño")
    medidas.add_argument("--piloto", help="ruta del binario rust/pilot-core")
    medidas.add_argument("--repeticiones", type=int, default=5)
    medidas.add_argument("--sin-guardar", action="store_true")
    medidas.add_argument("--salida", help="carpeta de resultados")
    medidas.add_argument("--json", action="store_true")
    medidas.set_defaults(func=_medir)

    contrato = sub.add_parser("contrato", help="sólo la comparación del contrato congelado")
    contrato.add_argument("--json", action="store_true")
    contrato.set_defaults(func=_solo_contrato)
    return parser


def _solo_contrato(argumentos: argparse.Namespace) -> int:
    resultado = _comparar_contrato()
    if argumentos.json:
        print(json.dumps(resultado, ensure_ascii=False, indent=2))
    else:
        if resultado["estado"] == "sin_congelar":
            print(resultado["mensaje"])
            return 2
        print(f"contrato: {resultado['estado']}  ·  graves: {resultado['graves']}")
        for diferencia in resultado["diferencias"]:
            print(f"  ({diferencia['severidad']}) {diferencia['tipo']}: {diferencia['nombre']}")
    return 1 if resultado.get("graves") else 0


def main(argv: list[str] | None = None) -> int:
    argumentos = _parser().parse_args(argv)
    return int(argumentos.func(argumentos))


if __name__ == "__main__":
    sys.exit(main())
