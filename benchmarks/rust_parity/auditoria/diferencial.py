"""La prueba diferencial de verdad: los dos servidores, el mismo Campus, la misma llamada.

El arnés de #44 tenía tres maneras de no medir nada y las tres se ven aquí:

* arrancaba un binario que no existe con una interfaz que no tiene (adaptador);
* le daba al oráculo un Campus y al piloto otro (campus.py);
* contaba como graves las 96 herramientas que el piloto **declara** no implementar.

Este módulo corre el corpus del arnés sobre las herramientas que el piloto sí publica, con
los dos lados apuntando al mismo Campus sintético, y separa lo que se puede comparar de lo
que no:

* **Resultado y error**: se comparan como en el arnés (clase, familia, campo y estructura).
* **Efectos**: el oráculo hace peticiones HTTP observables; el piloto lleva las fixtures
  dentro del binario, así que su secuencia no se ve desde fuera. Se informa como
  `no_observable`, con la secuencia del oráculo al lado, en vez de inventar un cero que
  parecería una diferencia.
* **Sin sesión**: se ejecuta igual y se compara. Que un lado conteste «falta la sesión» y el
  otro conteste cursos porque su transporte sintético siempre está autenticado **es una
  diferencia real**, y de las que importan.
"""

from __future__ import annotations

import json
import os
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from arnes import comparar, ejecutar, inventario, proceso
from arnes import piloto as piloto_mod

from . import adaptador, declaradas
from . import campus as campus_mod

#: El instante de los dorados de #43: 2025-12-15T10:26:40Z.
AHORA = 1_765_000_000

#: Un token inventado, el mismo que acepta el Campus sintético.
TOKEN = "fixture-token-piloto-0001"

MOTIVO_EFECTOS = (
    "el piloto lleva las fixtures compiladas dentro del binario y no abre ninguna conexión: "
    "su secuencia de peticiones al webservice no es observable desde fuera"
)


@dataclass(frozen=True, slots=True)
class Alcance:
    """Qué herramientas implementa el piloto, leído de sus propios datos."""

    raiz_repo: Path

    @property
    def implementadas(self) -> list[str]:
        carpeta = self.raiz_repo / "rust" / "fixtures" / "protocol" / "tools"
        return sorted(ruta.stem for ruta in carpeta.glob("*.json"))

    def inventario(self) -> dict[str, Any]:
        """El contrato congelado, recortado a lo que el piloto dice implementar."""

        documento = inventario.cargar(
            self.raiz_repo / "benchmarks" / "rust_parity" / "datos" / "inventario_python34.json"
        )
        nombres = set(self.implementadas)
        recortado = dict(documento)
        recortado["herramientas"] = [
            entrada
            for entrada in documento.get("herramientas") or []
            if entrada.get("name") in nombres
        ]
        return recortado


def casos(raiz_arnes: Path, alcance: Alcance) -> tuple[list[ejecutar.Caso], list[str]]:
    """El corpus aplicable al piloto, más sus bordes de esquema; y lo que se queda fuera."""

    implementadas = set(alcance.implementadas)
    todos = ejecutar.cargar_casos(raiz_arnes)
    dentro: list[ejecutar.Caso] = []
    fuera: list[str] = []
    for caso in todos:
        nombres = {str(llamada.get("herramienta")) for llamada in caso.llamadas}
        if not nombres or nombres <= implementadas:
            dentro.append(caso)
        else:
            fuera.append(caso.id)
    for caso in ejecutar.casos_de_superficie(alcance.inventario()):
        # Los bordes de esquema se prueban con sesión: sin token no se mediría el borde,
        # se mediría otra vez «no hay sesión» (que ya tiene su caso propio).
        caso.entorno = {**caso.entorno, "USC_MOODLE_TOKEN": TOKEN}
        dentro.append(caso)
    return sorted(dentro, key=lambda caso: caso.id), fuera


def _con_reloj(extra: dict[str, str] | None) -> dict[str, str]:
    """Fija el reloj del piloto al mismo instante que el del oráculo."""

    entorno = dict(extra or {})
    entorno["CAMPUS_USC_RS_AHORA"] = str(AHORA)
    return entorno


def _abrir_oraculo(
    raiz_repo: Path,
    caja: proceso.Caja,
    extra: dict[str, str] | None,
    puerto: int | None,
) -> Any:
    """El oráculo por stdio, con el transporte redirigido y el reloj fijo (ver lanzador_reloj)."""

    if puerto is None:
        raise ValueError("el oráculo de esta auditoría siempre corre contra el Campus sintético")
    entorno = adaptador.entorno(caja, extra)
    raiz_arnes = Path(__file__).resolve().parent.parent
    previo = entorno.get("PYTHONPATH", "")
    # `os.pathsep` y no ":": en Windows el separador es ";".
    entorno["PYTHONPATH"] = str(raiz_arnes) + (f"{os.pathsep}{previo}" if previo else "")
    from arnes.transporte_stdio import ServidorStdio

    servidor = ServidorStdio(
        comando=[
            sys.executable,
            "-m",
            "auditoria.lanzador_reloj",
            "--puerto",
            str(puerto),
            "--ahora",
            str(AHORA),
        ],
        entorno=entorno,
        cwd=raiz_repo,
    )
    return servidor.arrancar()


def _contenido(resultado: dict[str, Any] | None) -> list[Any]:
    """El contenido desempaquetado: una lista de valores, no un texto con saltos.

    Comparar el texto mezcla dos preguntas distintas: ¿los datos son los mismos? y ¿vienen
    empaquetados igual? El oráculo devuelve un bloque por elemento (y `structuredContent`);
    el piloto devuelve un bloque con un array. Con esto se pueden separar.
    """

    valores: list[Any] = []
    for bloque in (resultado or {}).get("content") or []:
        if not isinstance(bloque, dict) or bloque.get("type") != "text":
            continue
        texto = bloque.get("text") or ""
        try:
            valor = json.loads(texto)
        except json.JSONDecodeError:
            valores.append(texto)
            continue
        if isinstance(valor, list):
            valores.extend(valor)
        else:
            valores.append(valor)
    return valores


def _resumen(respuesta: Any, *, raiz_temporal: str, puerto: int | None) -> dict[str, Any]:
    bruto = {"result": respuesta.resultado, "error": respuesta.error}
    resumen = comparar.resumen_de_llamada(bruto)
    normalizado = comparar.normalizar(resumen, raiz_temporal=raiz_temporal, puerto=puerto)
    normalizado["contenido"] = comparar.normalizar(
        _contenido(respuesta.resultado), raiz_temporal=raiz_temporal, puerto=puerto
    )
    normalizado["bloques"] = len((respuesta.resultado or {}).get("content") or [])
    return normalizado


def _correr_grupo(
    casos_del_grupo: list[ejecutar.Caso],
    *,
    abrir: Any,
    raiz_fixtures: Path,
    timeout: float = 60.0,
) -> dict[str, ejecutar.Observacion]:
    """Un proceso y un Campus para todo el grupo, igual que hace el arnés."""

    observaciones: dict[str, ejecutar.Observacion] = {}
    if not casos_del_grupo:
        return observaciones
    primero = casos_del_grupo[0]
    caja = proceso.caja_temporal()
    sintetico = campus_mod.CampusSintetico(raiz_fixtures).arrancar()
    servidor = None
    try:
        servidor = abrir(caja, primero.entorno, sintetico.puerto)
        servidor.inicializar()
        for caso in casos_del_grupo:
            sintetico.limpiar()
            llamadas = []
            for llamada in caso.llamadas:
                respuesta = servidor.llamar(
                    str(llamada["herramienta"]),
                    dict(llamada.get("argumentos") or {}),
                    timeout=timeout,
                )
                llamadas.append(
                    _resumen(
                        respuesta,
                        raiz_temporal=str(caja.raiz),
                        puerto=sintetico.puerto,
                    )
                )
            observaciones[caso.id] = ejecutar.Observacion(
                disponible=True,
                llamadas=llamadas,
                efectos=[
                    {"funcion": item["funcion"], "token": item["token"]}
                    for item in sintetico.peticiones
                    if item.get("funcion")
                ],
            )
    finally:
        if servidor is not None:
            servidor.matar()
        sintetico.detener()
        caja.limpiar()
    return observaciones


def _agrupar(casos_del_corpus: list[ejecutar.Caso]) -> list[list[ejecutar.Caso]]:
    grupos: dict[tuple[str | None, str], list[ejecutar.Caso]] = {}
    for caso in casos_del_corpus:
        grupos.setdefault(caso.clave_de_grupo(), []).append(caso)
    return [sorted(grupo, key=lambda caso: caso.id) for grupo in grupos.values()]


def _refinar(
    veredicto: dict[str, Any],
    caso: ejecutar.Caso,
    oraculo: ejecutar.Observacion,
    piloto: ejecutar.Observacion | None,
    *,
    con_esquema_de_salida: set[str],
) -> None:
    """Ajusta la severidad de cada diferencia a lo que de verdad rompe un cliente.

    El arnés compara el texto entero y llama grave a cualquier separación. Eso mezcla tres
    preguntas que hay que separar: ¿el contenido es el mismo?, ¿viene empaquetado igual?, y
    ¿la prosa del error dice lo mismo? La regla, escrita para que se pueda discutir:

    * **efectos** → informativo: el piloto no habla con el Campus sintético, no se observan.
    * **texto** con el mismo contenido → aviso: cambia el empaquetado, no el dato.
    * **estructurado** ausente con `outputSchema` declarado → grave: el contrato lo promete.
    * **cualquier ruta declarada en el ledger** → aviso, citando la declaración.
    """

    nombre_por_indice = {
        posicion: str(llamada.get("herramienta")) for posicion, llamada in enumerate(caso.llamadas)
    }
    patron = re.compile(r"\$\.llamadas\[(\d+)\]")

    def herramienta_de(ruta: str) -> str:
        encontrado = patron.search(ruta)
        return nombre_por_indice.get(int(encontrado.group(1)), "") if encontrado else ""

    contenido_igual: dict[int, bool] = {}
    if piloto is not None:
        for posicion, (izquierda, derecha) in enumerate(
            zip(oraculo.llamadas, piloto.llamadas, strict=False)
        ):
            # Vacío no es igual: si los dos lados no devuelven nada, el caso no mide
            # contenido aunque el JSON coincida.
            contenido_igual[posicion] = (
                bool(izquierda.get("contenido"))
                and comparar.diferencias_profundas(
                    izquierda.get("contenido"), derecha.get("contenido")
                )
                == []
            )

    funciones = [str(item.get("funcion")) for item in oraculo.efectos if item.get("funcion")]
    diferencias: list[dict[str, Any]] = []
    for original in veredicto.get("diferencias") or []:
        diferencia = dict(original)
        # Lo que no encaja en ninguna regla sigue siendo grave: el defecto es no saber qué
        # es, no dar por bueno lo desconocido.
        diferencia.setdefault("severidad", comparar.GRAVE)
        ruta = str(diferencia.get("ruta"))
        herramienta = herramienta_de(ruta)
        indice = int(patron.search(ruta).group(1)) if patron.search(ruta) else -1
        declarada = declaradas.buscar(herramienta, ruta)
        if ruta == "$.efectos":
            diferencia.update(
                {
                    "severidad": comparar.INFORMATIVO,
                    "no_observable": True,
                    "motivo": MOTIVO_EFECTOS,
                    "efectos_del_oraculo": funciones,
                    "obtenido": "no observable",
                }
            )
        elif declarada:
            diferencia["severidad"] = comparar.AVISO
            diferencia["declarada"] = declarada
        elif ruta.endswith(".bloques"):
            diferencia["severidad"] = comparar.INFORMATIVO
            diferencia["motivo"] = "cuántos bloques de contenido: empaquetado, no dato"
        elif ruta.endswith(".contenido"):
            diferencia["severidad"] = comparar.GRAVE
            diferencia["motivo"] = "el contenido desempaquetado no coincide"
        elif ruta.endswith(".texto") and contenido_igual.get(indice):
            diferencia["severidad"] = comparar.AVISO
            diferencia["motivo"] = (
                "mismo contenido con otro empaquetado: el oráculo manda un bloque por "
                "elemento y el piloto un bloque con un array"
            )
        elif ruta.endswith(".estructurado") and herramienta in con_esquema_de_salida:
            diferencia["severidad"] = comparar.GRAVE
            diferencia["motivo"] = (
                "el contrato congelado declara `outputSchema` para esta herramienta y el "
                "piloto no devuelve `structuredContent`"
            )
        diferencias.append(diferencia)
    veredicto["diferencias"] = comparar.ordenar(diferencias)
    veredicto["cuentas"] = comparar.contar(diferencias)
    veredicto["efectos_del_oraculo"] = funciones
    veredicto["estado"] = (
        "con_diferencias"
        if any(item["severidad"] == comparar.GRAVE for item in diferencias)
        else ("igual_con_avisos" if diferencias else "igual")
    )


def ejecutar_diferencial(raiz_repo: Path, raiz_arnes: Path) -> dict[str, Any]:
    """Corre el corpus aplicable en los dos lados y devuelve el documento del informe."""

    alcance = Alcance(raiz_repo)
    binario = adaptador.Binario.descubrir(raiz_repo)
    if not binario.disponible:
        return {
            "esquema": 1,
            "veredicto": "no_medido",
            "motivo": binario.motivo,
            "alcance": {"implementadas": alcance.implementadas},
            "casos": [],
        }

    def abrir_oraculo(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None):
        return _abrir_oraculo(raiz_repo, caja, extra, puerto)

    def abrir_piloto(caja: proceso.Caja, extra: dict[str, str] | None, puerto: int | None):
        return binario.abrir(caja, _con_reloj(extra), puerto)

    aplicables, fuera = casos(raiz_arnes, alcance)
    con_esquema_de_salida = {
        str(entrada.get("name"))
        for entrada in alcance.inventario().get("herramientas") or []
        if entrada.get("outputSchema")
    }
    raiz_fixtures = raiz_repo / "rust" / "fixtures" / "synthetic"
    veredictos: list[dict[str, Any]] = []
    for grupo in _agrupar(aplicables):
        observado_oraculo = _correr_grupo(grupo, abrir=abrir_oraculo, raiz_fixtures=raiz_fixtures)
        observado_piloto = _correr_grupo(grupo, abrir=abrir_piloto, raiz_fixtures=raiz_fixtures)
        for caso in grupo:
            oraculo_observado = observado_oraculo.get(caso.id)
            if oraculo_observado is None:
                continue
            observado_piloto_caso = observado_piloto.get(caso.id)
            veredicto = ejecutar.comparar_caso(caso, oraculo_observado, observado_piloto_caso)
            _refinar(
                veredicto,
                caso,
                oraculo_observado,
                observado_piloto_caso,
                con_esquema_de_salida=con_esquema_de_salida,
            )
            veredictos.append(veredicto)

    resumen = _resumen_global(veredictos, alcance.implementadas)
    return {
        "esquema": 1,
        "veredicto": resumen["veredicto"],
        "piloto": binario.identidad(),
        "alcance": {
            "implementadas": alcance.implementadas,
            "casos_aplicables": len(aplicables),
            "casos_fuera_de_alcance": fuera,
        },
        "no_observable": [MOTIVO_EFECTOS],
        "casos": veredictos,
        "resumen": resumen,
    }


def _resumen_global(veredictos: list[dict[str, Any]], implementadas: list[str]) -> dict[str, Any]:
    estados: dict[str, int] = {}
    por_herramienta: dict[str, dict[str, int]] = {}
    for veredicto in veredictos:
        estados[veredicto["estado"]] = estados.get(veredicto["estado"], 0) + 1
        nombre = str(veredicto["caso"]).split("/")[1] if "/" in veredicto["caso"] else "protocolo"
        cuenta = por_herramienta.setdefault(nombre, {})
        cuenta[veredicto["estado"]] = cuenta.get(veredicto["estado"], 0) + 1
    graves = sum(
        1
        for veredicto in veredictos
        for diferencia in veredicto.get("diferencias") or []
        if diferencia.get("severidad") == comparar.GRAVE
    )
    avisos = sum(
        1
        for veredicto in veredictos
        for diferencia in veredicto.get("diferencias") or []
        if diferencia.get("severidad") == comparar.AVISO
    )
    medidos = sum(1 for veredicto in veredictos if veredicto["estado"] != "no_medido_sin_piloto")
    if not veredictos:
        veredicto = "no_medido"
    elif graves:
        veredicto = "diferencias"
    elif medidos == 0:
        veredicto = "no_medido"
    elif medidos < len(veredictos):
        veredicto = "parcial"
    elif avisos:
        veredicto = "igual_con_avisos"
    else:
        veredicto = "igual"
    return {
        "casos": len(veredictos),
        "estados": dict(sorted(estados.items())),
        "diferencias_graves": graves,
        "avisos": avisos,
        "por_herramienta": {
            nombre: dict(sorted(dict(cuenta).items()))
            for nombre, cuenta in sorted(por_herramienta.items())
        },
        "veredicto": veredicto,
    }


def resumen_legible(documento: dict[str, Any]) -> str:
    """Una tabla corta para la terminal; los detalles quedan en el JSON."""

    if documento.get("veredicto") == "no_medido":
        return f"diferencial: no medido · {documento.get('motivo')}"
    resumen = documento["resumen"]
    lineas = [
        f"diferencial: {resumen['veredicto']}  ·  casos: {resumen['casos']}  ·  "
        f"graves: {resumen['diferencias_graves']}  ·  avisos: {resumen['avisos']}",
        f"  alcance: {len(documento['alcance']['implementadas'])} herramientas del piloto, "
        f"{len(documento['alcance']['casos_fuera_de_alcance'])} casos fuera",
    ]
    for nombre, cuenta in resumen["por_herramienta"].items():
        compacto = ", ".join(f"{estado}={veces}" for estado, veces in cuenta.items())
        lineas.append(f"  {nombre:24s} {compacto}")
    return "\n".join(lineas)


def guardar(documento: dict[str, Any], destino: Path) -> Path:
    destino.parent.mkdir(parents=True, exist_ok=True)
    destino.write_text(json.dumps(documento, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return destino


def solapamiento_con_el_arnes() -> dict[str, Any]:
    """Compara la lista de herramientas del adaptador con la que busca el arnés.

    Sirve para dejar por escrito, sin abrir el código del otro, que las dos listas de
    candidatos no coinciden: el arnés busca `pilot-core` y el piloto es `campus-mcp-rs`.
    """

    return {
        "el_arnes_busca": list(piloto_mod.RUTAS_CANDIDATAS),
        "el_piloto_es": list(adaptador.RUTAS_CANDIDATAS),
        "coinciden": sorted(piloto_mod.RUTAS_CANDIDATAS) == sorted(adaptador.RUTAS_CANDIDATAS),
    }


__all__ = [
    "Alcance",
    "casos",
    "ejecutar_diferencial",
    "guardar",
    "resumen_legible",
    "solapamiento_con_el_arnes",
]
