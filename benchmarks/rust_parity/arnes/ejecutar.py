"""Ejecutar casos contra los dos lados y decidir qué es una diferencia significativa.

Un caso es una petición concreta con un fixture y un entorno concretos. Se ejecuta dos
veces —oráculo Python y piloto Rust— y se comparan tres cosas, en este orden de
importancia:

1. **El contrato publicado**: lo que ya congeló `inventario.py`.
2. **La clase de respuesta**: resultado, error de herramienta, error JSON-RPC, con su
   familia (`sesion_requerida`, `validacion`, …) y el campo que nombra. La prosa del error
   es informativa: un piloto idiomático no tiene por qué calcar una frase.
3. **Los efectos**: qué funciones del webservice se pidieron, en qué orden y con qué
   token (huella). Un resultado idéntico con una petición de más no es paridad.

Y una regla contra el autoengaño: si ambos lados devuelven vacío, el caso cuenta como
**no medido**, no como igual. Lo mismo si el oráculo no cumple la expectativa que el
propio caso declara: eso significa que el caso está mal escrito o que el oráculo cambió, y
en los dos casos hay que mirarlo, no taparlo.

Los casos se agrupan por (fixture, entorno) para no arrancar cien procesos: un solo
servidor sirve para toda la superficie, y el registro del Moodle sintético se vacía antes
de cada caso.
"""

from __future__ import annotations

import json
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from . import inventario, proceso, upstream
from .comparar import (
    AVISO,
    GRAVE,
    INFORMATIVO,
    clasificar_diferencia,
    contar,
    diferencias_profundas,
    normalizar,
    ordenar,
    resumen_de_llamada,
)

TIER_CONTRATO = 1
TIER_ERROR = 2
TIER_RESULTADO = 3

_LLAVE_ENTORNO = "entorno"


@dataclass
class Caso:
    """Una prueba con nombre: qué se pide, con qué datos y qué se espera."""

    id: str
    categoria: str
    tier: int = TIER_ERROR
    titulo: str = ""
    fixture: str | None = None
    entorno: dict[str, str] = field(default_factory=dict)
    mascara_fechas: bool = False
    llamadas: list[dict[str, Any]] = field(default_factory=list)
    espera: list[dict[str, Any]] = field(default_factory=list)
    comparacion: dict[str, Any] = field(default_factory=dict)
    aislado: bool = False
    sonda: str | None = None
    notas: str = ""
    origen: str = "corpus"

    @classmethod
    def desde_dict(cls, datos: dict[str, Any], *, origen: str = "corpus") -> Caso:
        return cls(
            id=str(datos["id"]),
            categoria=str(datos.get("categoria") or "resultados"),
            tier=int(datos.get("tier") or TIER_ERROR),
            titulo=str(datos.get("titulo") or ""),
            fixture=datos.get("fixture"),
            entorno={k: str(v) for k, v in (datos.get("entorno") or {}).items() if v},
            mascara_fechas=bool(datos.get("mascara_fechas")),
            llamadas=list(datos.get("llamadas") or []),
            espera=list(datos.get("espera") or []),
            comparacion=dict(datos.get("comparacion") or {}),
            aislado=bool(datos.get("aislado")),
            sonda=datos.get("sonda"),
            notas=str(datos.get("notas") or ""),
            origen=origen,
        )

    def clave_de_grupo(self) -> tuple[str | None, str]:
        return (self.fixture, json.dumps(self.entorno, sort_keys=True))


def cargar_casos(raiz: Path) -> list[Caso]:
    """Los casos escritos a mano, ordenados por id para que dos ejecuciones coincidan."""

    casos: list[Caso] = []
    for ruta in sorted((raiz / "casos").glob("*.json")):
        documento = json.loads(ruta.read_text(encoding="utf-8"))
        for datos in documento.get("casos") or []:
            caso = Caso.desde_dict(datos, origen=ruta.name)
            caso.id = (
                f"{datos.get('grupo') or ruta.stem}/{caso.id}" if datos.get("grupo") else caso.id
            )
            casos.append(caso)
    return sorted(casos, key=lambda caso: caso.id)


def casos_de_superficie(contrato: dict[str, Any]) -> list[Caso]:
    """Un caso por herramienta y por borde declarado en su esquema, sacados del contrato.

    No se escriben a mano: se derivan de `inputSchema`, así que el día que una herramienta
    gane o pierda un parámetro, el corpus del arnés lo refleja sin que nadie se acuerde.
    """

    casos: list[Caso] = []
    for herramienta in contrato.get("herramientas") or []:
        nombre = str(herramienta.get("name"))
        propiedades = (herramienta.get("inputSchema") or {}).get("properties") or {}
        casos.append(
            Caso(
                id=f"superficie/{nombre}/sin-argumentos",
                categoria="errores",
                tier=TIER_ERROR,
                titulo=f"{nombre} sin argumentos: qué contesta el servidor",
                llamadas=[{"herramienta": nombre, "argumentos": {}}],
                origen="superficie",
            )
        )
        for parametro, definicion in sorted(propiedades.items()):
            limites = _limites(definicion)
            if limites is None:
                continue
            minimo, maximo = limites
            for etiqueta, valor in _bordes(minimo, maximo):
                casos.append(
                    Caso(
                        id=f"superficie/{nombre}/{parametro}-{etiqueta}",
                        categoria="paginacion" if parametro in {"limit", "offset"} else "limites",
                        tier=TIER_ERROR,
                        titulo=f"{nombre}: {parametro}={valor} ({etiqueta})",
                        llamadas=[{"herramienta": nombre, "argumentos": {parametro: valor}}],
                        origen="superficie",
                    )
                )
    return casos


def _limites(definicion: dict[str, Any]) -> tuple[int, int] | None:
    if not isinstance(definicion, dict):
        return None
    if definicion.get("type") != "integer":
        return None
    minimo = definicion.get("minimum")
    maximo = definicion.get("maximum")
    if minimo is None and maximo is None:
        return None
    return (
        int(minimo) if isinstance(minimo, (int, float)) else 0,
        int(maximo) if isinstance(maximo, (int, float)) else 0,
    )


def _bordes(minimo: int, maximo: int) -> list[tuple[str, int]]:
    """Los valores del borde y justo fuera: es donde se rompen los `clamp`."""

    bordes: list[tuple[str, int]] = []
    if minimo:
        bordes += [("bajo-minimo", minimo - 1), ("en-minimo", minimo)]
    if maximo:
        bordes += [("en-maximo", maximo), ("sobre-maximo", maximo + 1)]
    return bordes


# --- observación -----------------------------------------------------------------


@dataclass
class Observacion:
    """Lo que un lado hizo con un caso, ya normalizado para comparar."""

    disponible: bool
    motivo: str = ""
    llamadas: list[dict[str, Any]] = field(default_factory=list)
    efectos: list[dict[str, Any]] = field(default_factory=list)
    codigo_salida: int | None = None
    salida: dict[str, Any] = field(default_factory=dict)
    milisegundos: float = 0.0
    stderr: list[str] = field(default_factory=list)

    def como_dict(self) -> dict[str, Any]:
        return {
            "disponible": self.disponible,
            "motivo": self.motivo,
            "llamadas": self.llamadas,
            "efectos": self.efectos,
            "codigo_salida": self.codigo_salida,
            "salida": self.salida,
            "milisegundos": round(self.milisegundos, 3),
            "stderr": self.stderr[-10:],
        }


Abridor = Callable[[proceso.Caja, dict[str, str] | None, int | None], Any]


def _normalizar_llamada(
    respuesta: Any,
    *,
    raiz_temporal: str | None,
    puerto: int | None,
    mascara_fechas: bool,
) -> dict[str, Any]:
    bruto = {"result": respuesta.resultado, "error": respuesta.error}
    resumen = resumen_de_llamada(bruto)
    return normalizar(
        resumen, raiz_temporal=raiz_temporal, puerto=puerto, mascara_fechas=mascara_fechas
    )


def ejecutar_grupo(
    casos: list[Caso],
    *,
    abrir: Abridor,
    raiz_fixtures: Path,
    timeout: float = 60.0,
) -> dict[str, Observacion]:
    """Un solo proceso para todos los casos del grupo (mismo fixture y mismo entorno)."""

    observaciones: dict[str, Observacion] = {}
    if not casos:
        return observaciones
    primero = casos[0]
    fixture = upstream.Fixture.cargar(raiz_fixtures / primero.fixture) if primero.fixture else None
    caja = proceso.caja_temporal()
    sintetico = upstream.ServidorSintetico(fixture).arrancar() if fixture else None
    servidor = None
    try:
        compartibles = [caso for caso in casos if not caso.aislado]
        if compartibles:
            servidor = abrir(caja, primero.entorno, sintetico.puerto if sintetico else None)
            servidor.inicializar()
        for caso in casos:
            if caso.aislado:
                observaciones[caso.id] = _ejecutar_suelto(
                    caso,
                    abrir=abrir,
                    raiz_fixtures=raiz_fixtures,
                    timeout=timeout,
                )
                continue
            observaciones[caso.id] = _ejecutar_en_sesion(
                caso,
                servidor=servidor,
                sintetico=sintetico,
                raiz_fixtures=raiz_fixtures,
                caja=caja,
                timeout=timeout,
            )
    finally:
        if servidor is not None:
            servidor.cerrar()
        if sintetico is not None:
            sintetico.detener()
        caja.limpiar()
    return observaciones


def _preparar(
    caso: Caso, raiz_fixtures: Path
) -> tuple[upstream.ServidorSintetico | None, int | None]:
    if not caso.fixture:
        return None, None
    fixture = upstream.Fixture.cargar(raiz_fixtures / caso.fixture)
    sintetico = upstream.ServidorSintetico(fixture).arrancar()
    return sintetico, sintetico.puerto


def _ejecutar_en_sesion(
    caso: Caso,
    *,
    servidor: Any,
    sintetico: upstream.ServidorSintetico | None,
    raiz_fixtures: Path,
    caja: proceso.Caja,
    timeout: float,
) -> Observacion:
    if sintetico is not None:
        sintetico.limpiar()
    inicio = time.perf_counter()
    llamadas = []
    for llamada in caso.llamadas:
        respuesta = servidor.llamar(
            str(llamada["herramienta"]),
            dict(llamada.get("argumentos") or {}),
            timeout=timeout,
        )
        llamadas.append(
            _normalizar_llamada(
                respuesta,
                raiz_temporal=str(caja.raiz),
                puerto=sintetico.puerto if sintetico else None,
                mascara_fechas=caso.mascara_fechas,
            )
        )
    return Observacion(
        disponible=True,
        llamadas=llamadas,
        efectos=_efectos(sintetico) if sintetico else [],
        milisegundos=(time.perf_counter() - inicio) * 1000.0,
    )


def _ejecutar_suelto(
    caso: Caso,
    *,
    abrir: Abridor,
    raiz_fixtures: Path,
    timeout: float,
) -> Observacion:
    """Caso con su propio proceso y su propio fixture: para lo que no admite reutilizar."""

    sintetico, puerto = _preparar(caso, raiz_fixtures)
    caja = proceso.caja_temporal()
    servidor = None
    try:
        servidor = abrir(caja, caso.entorno, puerto)
        servidor.inicializar()
        inicio = time.perf_counter()
        llamadas = []
        for llamada in caso.llamadas:
            if sintetico is not None:
                sintetico.limpiar()
            respuesta = servidor.llamar(
                str(llamada["herramienta"]),
                dict(llamada.get("argumentos") or {}),
                timeout=timeout,
            )
            llamadas.append(
                _normalizar_llamada(
                    respuesta,
                    raiz_temporal=str(caja.raiz),
                    puerto=puerto,
                    mascara_fechas=caso.mascara_fechas,
                )
            )
        efectos = _efectos(sintetico) if sintetico else []
        milisegundos = (time.perf_counter() - inicio) * 1000.0
        codigo = servidor.cerrar()
        return Observacion(
            disponible=True,
            llamadas=llamadas,
            efectos=efectos,
            codigo_salida=codigo,
            milisegundos=milisegundos,
            stderr=list(servidor.stderr),
        )
    finally:
        if servidor is not None:
            servidor.matar()
        if sintetico is not None:
            sintetico.detener()
        caja.limpiar()


def _efectos(sintetico: upstream.ServidorSintetico) -> list[dict[str, Any]]:
    """Sólo lo que importa de cada petición: la función y el token usado."""

    return [
        {"funcion": item["funcion"], "token": item["token"], "metodo": item["metodo"]}
        for item in sintetico.peticiones
    ]


# --- comparación de un caso ------------------------------------------------------


def comparar_caso(caso: Caso, oraculo: Observacion, piloto: Observacion | None) -> dict[str, Any]:
    """Las diferencias de un caso, con su severidad, y el veredicto."""

    resultado: dict[str, Any] = {
        "caso": caso.id,
        "categoria": caso.categoria,
        "tier": caso.tier,
        "origen": caso.origen,
        "estado": "medido",
        "diferencias": [],
    }
    problemas_de_espera = _comprobar_espera(caso, oraculo)
    if problemas_de_espera:
        resultado["estado"] = "expectativa_incumplida"
        resultado["diferencias"] = [
            {"ruta": "espera", "tipo": "expectativa", "detalle": texto, "severidad": GRAVE}
            for texto in problemas_de_espera
        ]
        return resultado

    if _todo_vacio(oraculo):
        resultado["estado"] = "vacio_en_oraculo"
        resultado["diferencias"] = [
            {
                "ruta": "oraculo",
                "tipo": "vacio",
                "detalle": "el oráculo no devolvió contenido ni error: el caso no mide nada",
                "severidad": GRAVE,
            }
        ]
        return resultado

    if piloto is None or not piloto.disponible:
        resultado["estado"] = "no_medido_sin_piloto"
        resultado["motivo"] = piloto.motivo if piloto is not None else "sin piloto"
        return resultado

    reglas = dict(caso.comparacion or {})
    reglas.setdefault("severidad_por_defecto", GRAVE)
    diferencias: list[dict[str, Any]] = []
    for indice, (izquierda, derecha) in enumerate(
        zip(oraculo.llamadas, piloto.llamadas, strict=False)
    ):
        for diferencia in diferencias_profundas(izquierda, derecha, f"$.llamadas[{indice}]"):
            diferencia["severidad"] = clasificar_diferencia(diferencia, reglas)
            diferencias.append(diferencia)
    if len(oraculo.llamadas) != len(piloto.llamadas):
        diferencias.append(
            {
                "ruta": "$.llamadas",
                "tipo": "longitud",
                "esperado": len(oraculo.llamadas),
                "obtenido": len(piloto.llamadas),
                "severidad": GRAVE,
            }
        )
    diferencias += _diferencias_de_efectos(caso, oraculo, piloto, reglas)
    resultado["diferencias"] = ordenar(diferencias)
    resultado["cuentas"] = contar(diferencias)
    if any(diferencia["severidad"] == GRAVE for diferencia in diferencias):
        resultado["estado"] = "con_diferencias"
    else:
        resultado["estado"] = "igual"
    return resultado


def _todo_vacio(observacion: Observacion) -> bool:
    if not observacion.llamadas:
        return False
    return all(
        llamada.get("clase") == "resultado" and llamada.get("vacuo")
        for llamada in observacion.llamadas
    )


def _comprobar_espera(caso: Caso, observacion: Observacion) -> list[str]:
    """¿El oráculo hace lo que el propio caso dice que debería? Si no, el caso está mal."""

    problemas: list[str] = []
    for indice, esperado in enumerate(caso.espera):
        if indice >= len(observacion.llamadas):
            problemas.append(f"esperaba una llamada {indice} y no la hubo")
            continue
        obtenido = observacion.llamadas[indice]
        for campo, valor in esperado.items():
            if campo in {"notas"}:
                continue
            if obtenido.get(campo) != valor:
                problemas.append(
                    f"llamada {indice}: se esperaba {campo}={valor!r} y el oráculo dio "
                    f"{obtenido.get(campo)!r}"
                )
    return problemas


def _diferencias_de_efectos(
    caso: Caso,
    oraculo: Observacion,
    piloto: Observacion,
    reglas: dict[str, Any],
) -> list[dict[str, Any]]:
    """Si el piloto habla con el Campus de otra forma, eso es una diferencia."""

    modo = str(reglas.get("efectos") or "exactos")
    izquierda = [(item.get("funcion"), item.get("token")) for item in oraculo.efectos]
    derecha = [(item.get("funcion"), item.get("token")) for item in piloto.efectos]
    if izquierda == derecha:
        return []
    diferencias: list[dict[str, Any]] = []
    severidad = INFORMATIVO if modo == "ignorar" else (AVISO if modo == "subconjunto" else GRAVE)
    if modo == "subconjunto" and set(derecha) <= set(izquierda) and len(derecha) <= len(izquierda):
        severidad = INFORMATIVO
    if modo != "ignorar":
        diferencias.append(
            {
                "ruta": "$.efectos",
                "tipo": "efectos",
                "esperado": izquierda,
                "obtenido": derecha,
                "severidad": severidad,
            }
        )
    return diferencias


# --- cobertura -------------------------------------------------------------------


def cobertura(
    casos: list[Caso], veredictos: list[dict[str, Any]], nombres: list[str]
) -> dict[str, Any]:
    """Qué herramienta quedó medida, en qué nivel, y cuáles no se tocaron.

    El informe publica esto tal cual: una paridad parcial no se puede leer como completa
    si el listado de lo no medido está en la misma página.
    """

    por_herramienta: dict[str, int] = {nombre: 0 for nombre in nombres}
    categorias: dict[str, int] = {}
    for caso in casos:
        for llamada in caso.llamadas:
            nombre = str(llamada.get("herramienta"))
            if nombre in por_herramienta:
                por_herramienta[nombre] = max(por_herramienta[nombre], caso.tier)
    for veredicto in veredictos:
        categorias[veredicto["categoria"]] = categorias.get(veredicto["categoria"], 0) + 1
    sin_tocar = sorted(nombre for nombre, tier in por_herramienta.items() if tier == 0)
    solo_errores = sorted(nombre for nombre, tier in por_herramienta.items() if tier == TIER_ERROR)
    con_resultado = sorted(
        nombre for nombre, tier in por_herramienta.items() if tier == TIER_RESULTADO
    )
    return {
        "herramientas_totales": len(nombres),
        "con_resultado": len(con_resultado),
        "solo_errores_y_limites": len(solo_errores),
        "sin_tocar": len(sin_tocar),
        "sin_tocar_lista": sin_tocar,
        "con_resultado_lista": con_resultado,
        "por_categoria": dict(sorted(categorias.items())),
        "por_tier": {
            "contrato": sum(1 for caso in casos if caso.tier == TIER_CONTRATO),
            "error": sum(1 for caso in casos if caso.tier == TIER_ERROR),
            "resultado": sum(1 for caso in casos if caso.tier == TIER_RESULTADO),
        },
    }


def veredicto_global(veredictos: list[dict[str, Any]]) -> dict[str, Any]:
    estados: dict[str, int] = {}
    for veredicto in veredictos:
        estados[veredicto["estado"]] = estados.get(veredicto["estado"], 0) + 1
    graves = sum(
        1
        for veredicto in veredictos
        for diferencia in veredicto.get("diferencias") or []
        if diferencia.get("severidad") == GRAVE
    )
    return {
        "estados": dict(sorted(estados.items())),
        "diferencias_graves": graves,
        "veredicto": _resumen_veredicto(estados, graves),
    }


def _resumen_veredicto(estados: dict[str, int], graves: int) -> str:
    if graves:
        return "diferencias"
    if estados.get("no_medido_sin_piloto") == sum(estados.values()):
        return "no_medido"
    if estados.get("no_medido_sin_piloto"):
        return "parcial"
    return "igual"


__all__ = [
    "Caso",
    "Observacion",
    "cargar_casos",
    "casos_de_superficie",
    "cobertura",
    "comparar_caso",
    "ejecutar_grupo",
    "veredicto_global",
    "inventario",
]


# --- sondas del protocolo --------------------------------------------------------


def caso_de_sonda(caso: Caso, abrir: Callable[..., Any]) -> dict[str, Any]:
    """Corre una sonda con su propio proceso: no comparte sesión con nadie."""

    from . import protocolo

    return protocolo.ejecutar(str(caso.sonda), abrir, extra=caso.entorno or None)


def comparar_sonda(
    caso: Caso, oraculo: dict[str, Any], piloto: dict[str, Any] | None
) -> dict[str, Any]:
    """El mismo formato de veredicto que un caso normal, para un resultado de sonda."""

    resultado: dict[str, Any] = {
        "caso": caso.id,
        "categoria": caso.categoria,
        "tier": caso.tier,
        "origen": caso.origen,
        "estado": "medido",
        "observacion": oraculo,
        "diferencias": [],
    }
    if piloto is None:
        resultado["estado"] = "no_medido_sin_piloto"
        resultado["motivo"] = "sin piloto"
        return resultado
    reglas = dict(caso.comparacion or {})
    reglas.setdefault("severidad_por_defecto", GRAVE)
    diferencias = []
    for diferencia in diferencias_profundas(oraculo, piloto, "$.sonda"):
        diferencia["severidad"] = clasificar_diferencia(diferencia, reglas)
        diferencias.append(diferencia)
    resultado["diferencias"] = ordenar(diferencias)
    resultado["cuentas"] = contar(diferencias)
    resultado["estado"] = (
        "con_diferencias" if any(item["severidad"] == GRAVE for item in diferencias) else "igual"
    )
    return resultado
