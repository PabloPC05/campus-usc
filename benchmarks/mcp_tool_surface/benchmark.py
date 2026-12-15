#!/usr/bin/env python3
"""Tres formas de la misma superficie, medidas en local y sin llamar a ningún modelo.

La pregunta del banco no es «¿cuál acierta más?». Un LLM no se ejecuta aquí —no hay modelo, ni
API de pago, ni ganas de inventar una tasa de acierto—, así que se mide lo que sí se puede medir
sin red y sin opinión:

- cuántos bytes (y tokens estimados) cuesta que un cliente sepa qué hay,
- cuánto tarda el servidor en publicar esa lista,
- si la variante modular llega a todas las herramientas explícitas (paridad: 100 % o fallo),
- cuántos puntos de decisión tiene que resolver quien llama, y
- si el texto de la superficie separa lo que hay que elegir. Esta última no se mide adivinando
  qué candidato «ganaría» una tarea: cada tarea del banco declara qué herramienta la resuelve,
  y se compara la puntuación de ese candidato con la del mejor de sus rivales. Si el margen es
  cero, la superficie no distingue, y ningún modelo arregla un texto que no distingue. La tasa
  de acierto de un modelo no se mide aquí y no se publica. Como comprobación del instrumento se
  informa, aparte, cuántas veces un resolvedor léxico ingenuo acierta la herramienta declarada:
  es una cota de la calidad de la medida, no del servidor.

Los bytes son exactos: el mismo JSON canónico que publica el manifiesto. Los tokens son una
estimación declarada (un byte de cada cuatro, hacia arriba), no un tokenizador, y solo sirven
para comparar estas tres estrategias entre sí, no modelos ni precios.

Uso:

    python3 benchmarks/mcp_tool_surface/benchmark.py              # tabla
    python3 benchmarks/mcp_tool_surface/benchmark.py --json       # todo, para comparar
    python3 benchmarks/mcp_tool_surface/benchmark.py --detalle    # tarea a tarea, para auditar
    python3 benchmarks/mcp_tool_surface/benchmark.py --verificar  # falla si algo se rompe
"""

from __future__ import annotations

import json
import math
import statistics
import sys
import time
import unicodedata
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import superficie
import variante

AQUI = Path(__file__).resolve().parent
TAREAS = AQUI / "tareas.json"

REPETICIONES = 15
CALENTAMIENTO = 3
BYTES_POR_TOKEN = 4.0
# BM25 de manual: satura la repetición y descuenta las descripciones largas, que si no ganan
# por longitud y no por contenido.
K1 = 1.2
B = 0.75
PESO_NOMBRE = 3.0
PESO_DESCRIPCION = 1.0

# Palabras que no distinguen nada, ni en una pregunta ni en una descripción.
_VACIAS = """
algo algun alguna algunas alguno algunos ante antes aqui asi aunque cada como con contra cual
cuales cuando de del desde donde dos el ella ellas ellos en entre era es esa esas ese eso esos
esta estan estas este esto estos ha hasta hay la las le les lo los mas me mi mis mucho muy nada
ni no nos o os otra para pero poco por porque que quien se sea segun ser si sin sobre son su sus
tambien tan te tengo tiene tienen todo todos tu tus un una unas uno unos y ya yo campus
herramienta herramientas operacion servidor dame decir dice existe puedo hacer
"""
VACIAS = frozenset(_VACIAS.split())

# El nombre de cada herramienta está en inglés y su descripción en gallego o castellano. Para
# comparar una pregunta en castellano con las dos hace falta una tabla que lleve las dos lenguas
# a la misma clave. Es parte del instrumento, se declara entera y no se toca por tarea: si una
# tarea no se distingue, se ve en el detalle y se dice, no se ajusta la tabla hasta que gane.
FAMILIAS: dict[str, tuple[str, ...]] = {
    "sesion": ("sesion", "sesions", "session", "auth", "estado", "status", "login", "acceso"),
    "perfil": ("perfil", "perfils", "profile", "preferences", "preferencia", "preferencias", "yo"),
    "asignatura": (
        "asignatura",
        "asignaturas",
        "curso",
        "cursos",
        "course",
        "courses",
        "subject",
        "subjects",
        "matricula",
        "matriculas",
        "matriculado",
        "matriculados",
    ),
    "grupo": ("grupo", "grupos", "group", "groups", "equipo", "equipos"),
    "companero": ("companero", "companeros", "participant", "participants", "gente"),
    "contenido": (
        "contenido",
        "contenidos",
        "contents",
        "content",
        "temario",
        "tema",
        "temas",
        "seccion",
        "secciones",
        "section",
        "sections",
    ),
    "material": (
        "material",
        "materiales",
        "resource",
        "resources",
        "recurso",
        "recursos",
        "file",
        "files",
        "fichero",
        "ficheros",
        "archivo",
        "archivos",
        "documento",
        "documentos",
    ),
    "descargar": ("descargar", "descarga", "descargas", "download", "downloads", "bajar"),
    "pendiente": ("pendiente", "pendientes", "pending", "work", "trabajo", "deberes"),
    "evento": ("evento", "eventos", "event", "events", "proximo", "proximos", "upcoming"),
    "calendario": ("calendario", "calendarios", "calendar", "agenda", "cita", "citas"),
    "tarea": ("tarea", "tareas", "assignment", "assignments", "practica", "practicas"),
    "entrega": (
        "entrega",
        "entregas",
        "submission",
        "submissions",
        "entregar",
        "submit",
        "enviar",
        "envio",
    ),
    "reabrir": ("reabrir", "reopen", "reabre"),
    "nota": (
        "nota",
        "notas",
        "grade",
        "grades",
        "calificacion",
        "calificaciones",
        "media",
        "suspenso",
        "aprobado",
        "saque",
        "saco",
    ),
    "completado": (
        "completado",
        "completada",
        "completion",
        "completar",
        "completo",
        "avance",
        "progress",
        "terminado",
    ),
    "insignia": ("insignia", "insignias", "badge", "badges", "medalla", "medallas"),
    "aviso": (
        "aviso",
        "avisos",
        "anuncio",
        "anuncios",
        "announcement",
        "announcements",
        "notification",
        "notifications",
        "notificacion",
        "notificaciones",
    ),
    "mensaje": (
        "mensaje",
        "mensajes",
        "message",
        "messages",
        "conversacion",
        "conversaciones",
        "conversation",
        "conversations",
        "contacto",
        "contactos",
        "contact",
        "contacts",
    ),
    "foro": (
        "foro",
        "foros",
        "forum",
        "forums",
        "hilo",
        "hilos",
        "discussion",
        "discussions",
        "discusion",
        "discusiones",
        "post",
        "posts",
        "reply",
        "responder",
        "respuesta",
    ),
    "eleccion": ("eleccion", "choice", "consulta", "encuesta", "voto", "votar"),
    "cuestionario": (
        "cuestionario",
        "cuestionarios",
        "quiz",
        "quizzes",
        "test",
    ),
    "intento": ("intento", "intentos", "attempt", "attempts", "intentar"),
    "examen": ("examen", "examenes", "exam", "exams", "convocatoria"),
    "horario": (
        "horario",
        "horarios",
        "timetable",
        "timetables",
        "schedule",
        "clase",
        "clases",
    ),
    "grado": ("grado", "grados", "degree", "degrees", "carrera", "carreras", "titulacion"),
    "codigo": ("codigo", "codigos", "code", "codes", "locate", "localizar"),
    "cambio": (
        "cambio",
        "cambios",
        "change",
        "changes",
        "snapshot",
        "instantanea",
        "novedad",
        "novedades",
    ),
    "buscar": ("buscar", "busca", "busqueda", "search", "encontrar"),
    "guardar": ("guardar", "save", "guardado"),
    "simular": ("simular", "simulacion", "simulate", "simulation"),
    "ics": ("ics", "icalendar", "exportar", "export"),
    "privado": ("privado", "privados", "private", "personal", "personales"),
    "empezar": ("empezar", "start", "comenzar", "iniciar", "empieza"),
    "terminar": ("terminar", "finish", "acabar", "finalizar"),
    "borrar": ("borrar", "borra", "delete", "eliminar", "quitar", "remove"),
    "leer": ("leer", "read", "lee", "consultar"),
    "listar": ("listar", "lista", "list", "muestrame", "ensename", "muestra", "abreme"),
}


def _tabla_de_conceptos() -> dict[str, str]:
    tabla: dict[str, str] = {}
    for clave, formas in FAMILIAS.items():
        for forma in formas:
            if forma in tabla:
                raise ValueError(f"«{forma}» está en {tabla[forma]} y en {clave}: la tabla miente")
            tabla[forma] = clave
    return tabla


CONCEPTO = _tabla_de_conceptos()


@dataclass(frozen=True)
class Candidato:
    """Lo que un cliente ve como una unidad: un nombre, su texto y a qué llega."""

    nombre: str
    titulo: str
    descripcion: str
    herramientas: tuple[str, ...]


@dataclass
class Auditoria:
    """Si el texto de una superficie separa el candidato correcto de sus rivales."""

    detalle: list[dict[str, Any]] = field(default_factory=list)

    @property
    def tareas(self) -> int:
        return len(self.detalle)

    @property
    def distinguidas(self) -> int:
        """Tareas en las que el texto separa el candidato correcto en todos sus pasos."""

        return sum(
            1
            for fila in self.detalle
            if fila["distinguidos"] == fila["total"] and not fila["sin_senal"]
        )

    @property
    def con_colision(self) -> int:
        """Tareas con al menos un paso donde otro candidato puntúa igual o más."""

        return sum(
            1
            for fila in self.detalle
            if fila["distinguidos"] < fila["total"] and not fila["sin_senal"]
        )

    @property
    def sin_senal(self) -> int:
        """Tareas cuya pregunta no usa ninguna palabra del dominio: no hay nada que comparar."""

        return sum(1 for fila in self.detalle if fila["sin_senal"])

    @property
    def competidores_media(self) -> float:
        """Candidatos que puntúan al menos como el correcto: 1 es que no hay rival."""

        con_senal = [fila for fila in self.detalle if not fila["sin_senal"]]
        if not con_senal:
            return 0.0
        return round(statistics.mean(fila["competidores"] for fila in con_senal), 2)

    @property
    def resolvedor_acierta(self) -> int:
        """Cuántas veces un resolvedor léxico ingenuo elige la herramienta declarada.

        Es una cota de la calidad de la medida, no una tasa de acierto del servidor ni de un
        modelo: si sale baja, los empates de arriba hay que leerlos con más cautela.
        """

        return sum(1 for fila in self.detalle if fila["acierta_resolvedor"])


@dataclass
class Medicion:
    estrategia: str
    herramientas: int
    operaciones: int
    bytes_lista: int
    tokens_estimados: int
    latencia_lista_ms: float
    latencia_extra_ms: float
    bytes_extra: int
    cobertura: float
    decisiones_por_paso: float
    llamadas_media: float
    auditoria: Auditoria


def palabras(texto: str) -> list[str]:
    """Minúsculas, sin tildes, solo palabras: el mismo criterio para tarea y superficie."""

    plano = "".join(
        c for c in unicodedata.normalize("NFD", texto.lower()) if unicodedata.category(c) != "Mn"
    )
    limpio = "".join(c if c.isalnum() else " " for c in plano)
    return [palabra for palabra in limpio.split() if len(palabra) > 2 and palabra not in VACIAS]


def conceptos(texto: str) -> set[str]:
    """Las palabras de un texto convertidas a conceptos del dominio."""

    return {CONCEPTO.get(palabra) or _raiz(palabra) for palabra in palabras(texto)}


def _raiz(palabra: str) -> str:
    for sufijo in ("es", "s"):
        if palabra.endswith(sufijo) and len(palabra) - len(sufijo) > 3:
            candidata = palabra[: -len(sufijo)]
            return CONCEPTO.get(candidata, candidata)
    return palabra


def cargar_tareas() -> list[dict[str, Any]]:
    return list(json.loads(TAREAS.read_text(encoding="utf-8"))["tareas"])


def indice_inverso(candidatos: list[Candidato]) -> tuple[dict[str, float], float]:
    """IDF y longitud media: una palabra que está en todos los candidatos no distingue nada."""

    documentos = [conceptos(f"{c.titulo} {c.descripcion}") for c in candidatos]
    total = len(documentos)
    vistos: dict[str, int] = {}
    for documento in documentos:
        for concepto in documento:
            vistos[concepto] = vistos.get(concepto, 0) + 1
    idf = {
        concepto: math.log(1 + (total - frecuencia + 0.5) / (frecuencia + 0.5))
        for concepto, frecuencia in vistos.items()
    }
    largo_medio = statistics.mean(len(d) for d in documentos) if documentos else 1.0
    return idf, max(largo_medio, 1.0)


def puntuar(
    consulta: set[str], candidato: Candidato, idf: dict[str, float], largo_medio: float
) -> float:
    """BM25 con el nombre pesando triple: lo que un cliente ve y lo que el texto dice."""

    en_nombre = conceptos(candidato.titulo)
    en_descripcion = conceptos(candidato.descripcion)
    documento = en_nombre | en_descripcion
    largo = len(documento) or 1
    total = 0.0
    for concepto in consulta & documento:
        frecuencia = (PESO_NOMBRE if concepto in en_nombre else 0.0) + (
            PESO_DESCRIPCION if concepto in en_descripcion else 0.0
        )
        denominador = frecuencia + K1 * (1 - B + B * largo / largo_medio)
        total += idf.get(concepto, 0.0) * frecuencia * (K1 + 1) / denominador
    return total


def evaluar(consulta: set[str], candidatos: list[Candidato]) -> list[tuple[float, str]]:
    """La puntuación de todos los candidatos, de mayor a menor y con desempate estable."""

    idf, largo_medio = indice_inverso(candidatos)
    return sorted(
        (
            (puntuar(consulta, candidato, idf, largo_medio), candidato.nombre)
            for candidato in candidatos
        ),
        key=lambda par: (-par[0], par[1]),
    )


def candidatos_explicitos(inventario: dict[str, Any]) -> list[Candidato]:
    return [
        Candidato(r["nombre"], r["nombre"], r["descripcion"], (r["nombre"],))
        for r in inventario["registros"]
    ]


def candidatos_modulos() -> list[Candidato]:
    """Un módulo se presenta con su resumen y el de sus operaciones: es el texto que lleva."""

    candidatos = []
    for modulo in variante.especificacion()["modulos"]:
        resumen = " ".join([modulo["resumen"]] + [o["resumen"] for o in modulo["operaciones"]])
        herramientas = tuple(
            herramienta
            for operacion in modulo["operaciones"]
            for herramienta in operacion["herramientas"]
        )
        nombre = f"campus_{modulo['id']}"
        candidatos.append(Candidato(nombre, nombre, resumen, herramientas))
    return candidatos


def candidatos_operaciones() -> list[Candidato]:
    """El catálogo del descubrimiento: módulo.operación y su resumen."""

    return [Candidato(o.ruta, o.ruta, o.resumen, o.herramientas) for o in variante.operaciones()]


def auditar(tareas: list[dict[str, Any]], candidatos: list[Candidato]) -> Auditoria:
    """Para cada tarea, si el texto del candidato correcto gana a todos sus rivales.

    No se adivina quién ganaría: la tarea declara qué herramienta la resuelve y se compara la
    puntuación del candidato que la contiene con la del mejor rival. Hay tres desenlaces y son
    distintos a propósito:

    distinguida  el correcto puntúa más que cualquier rival en todos sus pasos.
    colisión     alguien puntúa igual o más: el texto no separa dos candidatos.
    sin señal    el correcto no puntúa nada: la pregunta no usa ninguna palabra del dominio.
                 No es un empate de la superficie, es que no hay nada que comparar, y contarlo
                 como colisión inflaría el problema.
    """

    auditoria = Auditoria()
    for tarea in tareas:
        consulta = conceptos(tarea["enunciado"])
        puntuaciones = evaluar(consulta, candidatos)
        por_nombre = {nombre: puntuacion for puntuacion, nombre in puntuaciones}
        distinguidos = 0
        competidores = 1
        sin_senal = False
        for paso in tarea["pasos"]:
            propios = [c for c in candidatos if paso in c.herramientas]
            if not propios:
                continue
            nombres_propios = {p.nombre for p in propios}
            propio = max(por_nombre.get(nombre, 0.0) for nombre in nombres_propios)
            if propio <= 0:
                sin_senal = True
                continue
            ajenos = [
                puntuacion for puntuacion, nombre in puntuaciones if nombre not in nombres_propios
            ]
            if propio > max(ajenos, default=0.0):
                distinguidos += 1
            competidores = max(
                competidores,
                sum(
                    1
                    for puntuacion, nombre in puntuaciones
                    if puntuacion >= propio - 1e-12 and nombre not in nombres_propios
                )
                + 1,
            )
        ganador = puntuaciones[0][1] if puntuaciones else None
        alcanzables = set()
        for candidato in candidatos:
            if candidato.nombre == ganador:
                alcanzables = set(candidato.herramientas)
        auditoria.detalle.append(
            {
                "tarea": tarea["id"],
                "pasos": tarea["pasos"],
                "distinguidos": distinguidos,
                "total": len(tarea["pasos"]),
                "competidores": 1 if sin_senal else competidores,
                "sin_senal": sin_senal,
                "ganador": ganador,
                "acierta_resolvedor": bool(set(tarea["pasos"]) & alcanzables),
            }
        )
    return auditoria


def medir_latencia(construir) -> float:
    for _ in range(CALENTAMIENTO):
        construir()
    tiempos = []
    for _ in range(REPETICIONES):
        inicio = time.perf_counter()
        construir()
        tiempos.append((time.perf_counter() - inicio) * 1000)
    return round(statistics.median(tiempos), 4)


def bytes_de(payload: Any) -> int:
    return len(superficie.serializar(payload))


def llamadas_media(tareas: list[dict[str, Any]]) -> float:
    if not tareas:
        return 0.0
    return round(statistics.mean(len(t["pasos"]) for t in tareas), 2)


def operacion_de(herramienta: str) -> variante.Operacion:
    for operacion in variante.operaciones():
        if herramienta in operacion.herramientas:
            return operacion
    raise KeyError(f"{herramienta} no está en la variante")


def decisiones_por_paso(estrategia: str, tareas: list[dict[str, Any]]) -> float:
    """Elecciones que hay que resolver antes de cada llamada, con la superficie delante.

    explícitas:     una (el nombre, entre 100).
    módulos:        dos (módulo y operación) y una tercera si la operación agrupa herramientas.
    descubrimiento: dos (operación del catálogo y herramienta); el catálogo es una llamada, no
                    una elección, y se cuenta en `llamadas_media`.
    """

    decisiones = []
    for tarea in tareas:
        for paso in tarea["pasos"]:
            agrupa = len(operacion_de(paso).herramientas) > 1
            if estrategia == "explicitas":
                decisiones.append(1)
            elif estrategia == "modulos":
                decisiones.append(3 if agrupa else 2)
            else:
                decisiones.append(2 if agrupa else 1)
    return round(statistics.mean(decisiones), 2) if decisiones else 0.0


def cobertura(inventario: dict[str, Any]) -> float:
    """Qué parte de la superficie explícita alcanza la variante. Con paridad, 1.0 o fallo."""

    fallos = superficie.validar_paridad(con_18=True)
    if fallos:
        raise SystemExit("Paridad rota:\n  - " + "\n  - ".join(fallos))
    alcanzadas = sum(1 for r in inventario["registros"] if r["modulo"])
    return round(alcanzadas / len(inventario["registros"]), 4)


def medir_explicitas(inventario: dict[str, Any], tareas: list[dict[str, Any]]) -> Medicion:
    """Lo que hay hoy: el `tools/list` real, con sus esquemas, sin recortar nada."""

    import asyncio

    from mcp_usc.manifest import build_manifest

    publicadas = superficie.registros_completos(con_18=True)

    def construir() -> int:
        return bytes_de(asyncio.run(build_manifest())["tools"])

    return Medicion(
        estrategia="explicitas",
        herramientas=len(publicadas),
        operaciones=len(publicadas),
        bytes_lista=bytes_de(publicadas),
        tokens_estimados=math.ceil(bytes_de(publicadas) / BYTES_POR_TOKEN),
        latencia_lista_ms=medir_latencia(construir),
        latencia_extra_ms=0.0,
        bytes_extra=0,
        cobertura=cobertura(inventario),
        decisiones_por_paso=decisiones_por_paso("explicitas", tareas),
        llamadas_media=llamadas_media(tareas),
        auditoria=auditar(tareas, candidatos_explicitos(inventario)),
    )


def medir_modulos(inventario: dict[str, Any], tareas: list[dict[str, Any]]) -> Medicion:
    publicadas = variante.herramientas_de_modulos()
    return Medicion(
        estrategia="modulos",
        herramientas=len(publicadas),
        operaciones=len(variante.operaciones()),
        bytes_lista=bytes_de(publicadas),
        tokens_estimados=math.ceil(bytes_de(publicadas) / BYTES_POR_TOKEN),
        latencia_lista_ms=medir_latencia(lambda: bytes_de(publicadas)),
        latencia_extra_ms=0.0,
        bytes_extra=0,
        cobertura=cobertura(inventario),
        decisiones_por_paso=decisiones_por_paso("modulos", tareas),
        llamadas_media=llamadas_media(tareas),
        auditoria=auditar(tareas, candidatos_modulos()),
    )


def medir_descubrimiento(inventario: dict[str, Any], tareas: list[dict[str, Any]]) -> Medicion:
    """Dos herramientas y un catálogo: la lista es mínima y el catálogo se paga aparte."""

    publicadas = variante.herramienta_de_descubrimiento()
    catalogo = catalogo_de_descubrimiento()
    return Medicion(
        estrategia="descubrimiento",
        herramientas=len(publicadas),
        operaciones=len(catalogo),
        bytes_lista=bytes_de(publicadas),
        tokens_estimados=math.ceil(bytes_de(publicadas) / BYTES_POR_TOKEN),
        latencia_lista_ms=medir_latencia(lambda: bytes_de(publicadas)),
        latencia_extra_ms=medir_latencia(lambda: bytes_de(catalogo)),
        bytes_extra=bytes_de(catalogo),
        cobertura=cobertura(inventario),
        decisiones_por_paso=decisiones_por_paso("descubrimiento", tareas),
        # Una llamada más, el catálogo: se pide una vez por conversación, no por tarea.
        llamadas_media=round(llamadas_media(tareas) + 1, 2),
        auditoria=auditar(tareas, candidatos_operaciones()),
    )


def catalogo_de_descubrimiento() -> list[dict[str, Any]]:
    return [
        {
            "operacion": operacion.ruta,
            "efecto": operacion.efecto,
            "resumen": operacion.resumen,
            "herramientas": list(operacion.herramientas),
        }
        for operacion in variante.operaciones()
    ]


def verificar(inventario: dict[str, Any], mediciones: list[Medicion]) -> list[str]:
    """Lo que tiene que ser verdad siempre, con nombre y apellidos si deja de serlo."""

    fallos = superficie.validar_paridad(con_18=True)
    nombres = {r["nombre"] for r in inventario["registros"]}
    declaradas = {h for operacion in variante.operaciones() for h in operacion.herramientas}
    if declaradas - nombres:
        fallos.append(
            f"la variante declara herramientas inexistentes: {sorted(declaradas - nombres)}"
        )
    if nombres - declaradas:
        fallos.append(f"herramientas sin operación: {sorted(nombres - declaradas)}")
    if inventario["conteos"]["vivas"] != 94:
        vivas = inventario["conteos"]["vivas"]
        fallos.append(f"la superficie viva debería tener 94 herramientas, tiene {vivas}")
    if inventario["conteos"]["registros"] != 100:
        fallos.append(
            f"con la proyección de #18 deberían ser 100, son {inventario['conteos']['registros']}"
        )
    operaciones = len(variante.operaciones())
    if operaciones > 26:
        fallos.append(f"la hipótesis era 15–25 operaciones (26 con la pasarela), hay {operaciones}")
    for operacion in variante.operaciones():
        if not operacion.herramientas:
            fallos.append(f"{operacion.ruta} no declara ninguna herramienta")
        if len(set(operacion.herramientas)) != len(operacion.herramientas):
            fallos.append(f"{operacion.ruta} repite herramientas")
    for tarea in cargar_tareas():
        if not tarea["pasos"]:
            fallos.append(f"la tarea {tarea['id']} no declara pasos")
        for paso in tarea["pasos"]:
            if paso not in nombres:
                fallos.append(f"la tarea {tarea['id']} pide {paso}, que no está en la superficie")

    if superficie.inventariar(con_18=True) != superficie.inventariar(con_18=True):
        fallos.append("el inventario no es determinista: dos lecturas dan cosas distintas")
    if bytes_de(variante.herramientas_de_modulos()) != bytes_de(variante.herramientas_de_modulos()):
        fallos.append("la superficie de módulos no es determinista")
    if any(m.cobertura != 1.0 for m in mediciones):
        fallos.append("alguna estrategia no cubre el 100 % de la superficie")
    if any(m.herramientas < 1 for m in mediciones):
        fallos.append("alguna estrategia no publica nada")
    return fallos


def tabla(mediciones: list[Medicion], inventario: dict[str, Any]) -> str:
    lineas = [
        f"superficie: {inventario['conteos']['registros']} registros "
        f"({inventario['conteos']['vivas']} vivas + "
        f"{inventario['conteos']['proyectadas_18']} de #18); "
        f"tokens a bytes/{int(BYTES_POR_TOKEN)}, estimados y no medidos con tokenizador",
        "",
        f"{'estrategia':16} {'herram.':>7} {'opera.':>7} {'bytes':>7} {'extra':>7} {'tokens≈':>8} "
        f"{'listar ms':>10} {'cober.':>7} {'dec./paso':>10} {'llamadas':>9}",
    ]
    for m in mediciones:
        lineas.append(
            f"{m.estrategia:16} {m.herramientas:7d} {m.operaciones:7d} {m.bytes_lista:7d} "
            f"{m.bytes_extra:7d} {m.tokens_estimados:8d} {m.latencia_lista_ms:10.4f} "
            f"{m.cobertura:7.2f} {m.decisiones_por_paso:10.2f} {m.llamadas_media:9.2f}"
        )
    lineas += [
        "",
        "¿el texto de la superficie separa lo que hay que elegir? (no es acierto de un modelo)",
        f"{'estrategia':16} {'tareas':>7} {'distingu.':>10} {'colisión':>9} {'sin señal':>10} "
        f"{'rivales':>8} {'resolvedor':>11}",
    ]
    for m in mediciones:
        auditoria = m.auditoria
        lineas.append(
            f"{m.estrategia:16} {auditoria.tareas:7d} {auditoria.distinguidas:10d} "
            f"{auditoria.con_colision:9d} {auditoria.sin_senal:10d} "
            f"{auditoria.competidores_media:8.2f} {auditoria.resolvedor_acierta:11d}"
        )
    lineas += ["", "efectos declarados en la superficie (anotaciones, no nombres):"]
    for efecto, cantidad in inventario["conteos"]["por_efecto"].items():
        lineas.append(f"  {efecto:20} {cantidad}")
    choques = variante.choques_de_tipo()
    total_choques = sum(len(v) for v in choques.values())
    lineas += [
        "",
        f"parámetros que chocan de tipo dentro de un módulo: {total_choques}",
    ]
    for modulo, parametros in choques.items():
        lineas.append(f"  {modulo:16} {', '.join(parametros)}")
    return "\n".join(lineas)


def detalle(medicion: Medicion) -> str:
    lineas = [f"{medicion.estrategia}: tarea -> pasos distinguidos / total, rivales"]
    for fila in medicion.auditoria.detalle:
        marca = "" if fila["distinguidos"] == fila["total"] else "  <- colisión"
        lineas.append(
            f"  {fila['tarea']:24} {fila['distinguidos']}/{fila['total']}  "
            f"rivales={fila['competidores'] - 1}  ganador={fila['ganador']}{marca}"
        )
    return "\n".join(lineas)


def main(argv: list[str] | None = None) -> int:
    argumentos = list(sys.argv[1:] if argv is None else argv)
    inventario = superficie.inventariar(con_18=True)
    tareas = cargar_tareas()
    mediciones = [
        medir_explicitas(inventario, tareas),
        medir_modulos(inventario, tareas),
        medir_descubrimiento(inventario, tareas),
    ]
    if "--verificar" in argumentos:
        fallos = verificar(inventario, mediciones)
        if fallos:
            print("Fallos:", file=sys.stderr)
            for fallo in fallos:
                print(f"  - {fallo}", file=sys.stderr)
            return 1
        print("Se cumple lo comprobable: paridad, determinismo, tareas, cobertura y operaciones.")
        return 0
    if "--json" in argumentos:
        print(
            json.dumps(
                {
                    "inventario": inventario["conteos"],
                    "bytes_contrato": inventario["bytes_contrato"],
                    "estimacion_tokens": (
                        f"bytes/{int(BYTES_POR_TOKEN)}, declarada; no es un tokenizador"
                    ),
                    "mediciones": [
                        {
                            **{k: v for k, v in m.__dict__.items() if k != "auditoria"},
                            "texto": {
                                "tareas": m.auditoria.tareas,
                                "distinguidas": m.auditoria.distinguidas,
                                "con_colision": m.auditoria.con_colision,
                                "sin_senal": m.auditoria.sin_senal,
                                "competidores_media": m.auditoria.competidores_media,
                                "resolvedor_acierta": m.auditoria.resolvedor_acierta,
                            },
                        }
                        for m in mediciones
                    ],
                    "choques_de_tipo": variante.choques_de_tipo(),
                },
                ensure_ascii=False,
                indent=2,
                sort_keys=True,
            )
        )
        return 0
    print(tabla(mediciones, inventario))
    if "--detalle" in argumentos:
        for medicion in mediciones:
            print()
            print(detalle(medicion))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
