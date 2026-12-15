"""Simular la nota de una asignatura: una media ponderada simple con los pesos que pones tú.

The Campus shows each item's grade and, in some courses, a weight. It does not show the rule
that turns those items into the course total: Moodle's aggregation can be a weighted mean of
categories, a natural mean, «drop the lowest», a minimum per item, a bonus… and the USC
exposes no function that says which one a course uses. ``get_my_grades`` returns the numbers
of ``gradereport_user_get_grade_items`` and ``inspect_my_grades`` the report page; neither
carries the formula, and the public teaching guides describe the subject, not the gradebook
Moodle was configured with. Guessing the rule would produce a confident wrong answer, which
is worse than no answer when the question is «¿apruebo?».

So this module only does what is certain: the arithmetic of a plain weighted mean, with the
weights and the hypothetical grades given explicitly, and every other decision printed as an
assumption. It never says «aprobado»: it says whether the *weighted mean* reaches a target,
and the wording in the screens keeps that distance.

Pure standard library, and ``Decimal`` throughout: 33,33 + 33,33 + 33,34 must be exactly 100,
and 0,1 + 0,2 must be 0,3.
"""

from __future__ import annotations

import unicodedata
from collections.abc import Iterable
from dataclasses import dataclass
from decimal import ROUND_CEILING, ROUND_HALF_UP, Decimal, InvalidOperation
from typing import Any

CIEN = Decimal(100)
MAX_DECIMALES = 4

AVISO = "media ponderada simple con tus datos; no es una nota oficial"

# What the result rests on. Fixed texts (ours, not the Campus): they travel in --json so an
# agent can pass them on without inventing the caveats.
SUPUESTOS = (
    "cada parte aporta peso × nota / 100 y la nota final es la suma de esos puntos",
    "las notas van de 0 a la escala que indiques (10 por defecto)",
    "la nota necesaria se redondea hacia arriba y la media, al mostrarla",
)
FUENTES = (
    "los pesos y las notas los escribes tú (--peso, --nota, --minimo)",
    "nada del Campus: no se leyeron tus notas ni se abrió ninguna página",
)
LIMITES = (
    "no es tu nota oficial: el profesorado puede redondear de otra forma o usar otra fórmula",
    "no se aplican reglas de Moodle (media de categorías, descartar la peor nota, bonificaciones…)",
    "tampoco se adivinan mínimos: solo cuentan los que declares con --minimo",
)

ESTADOS = ("sin_pendientes", "asegurado", "alcanzable", "imposible")


class SimulacionError(ValueError):
    """Lo que no se puede calcular sin adivinar; el mensaje se le enseña a la persona."""


@dataclass(frozen=True, slots=True)
class Parte:
    """Una parte de la nota final: su peso (%), la nota que supones y su mínimo."""

    nombre: str
    peso: Decimal
    nota: Decimal | None = None
    minimo: Decimal | None = None

    @property
    def pendiente(self) -> bool:
        return self.nota is None

    def aporta(self) -> Decimal | None:
        """Los puntos que suma al total (peso × nota / 100), exactos, o None si está pendiente."""

        return None if self.nota is None else self.peso * self.nota / CIEN


@dataclass(frozen=True, slots=True)
class Simulacion:
    """El resultado: lo que ya sumas, lo que falta y lo que haría falta sacar."""

    partes: tuple[Parte, ...]
    objetivo: Decimal
    escala: Decimal
    decimales: int

    # --- lo que ya se sabe ------------------------------------------------------------

    @property
    def peso_con_nota(self) -> Decimal:
        return _suma(parte.peso for parte in self.partes if parte.nota is not None)

    @property
    def peso_pendiente(self) -> Decimal:
        return CIEN - self.peso_con_nota

    @property
    def pendientes(self) -> tuple[Parte, ...]:
        return tuple(parte for parte in self.partes if parte.pendiente)

    @property
    def puntos(self) -> Decimal:
        """Lo que ya sumas hacia la nota final (peso × nota / 100 de cada parte con nota)."""

        return _suma(aporta for aporta in (parte.aporta() for parte in self.partes) if aporta)

    @property
    def media(self) -> Decimal | None:
        """La media, solo cuando no queda nada pendiente: con huecos no hay una sola media."""

        return None if self.pendientes else self.puntos

    @property
    def maxima(self) -> Decimal:
        """Lo máximo que puede acabar saliendo: lo pendiente, a la nota máxima de la escala."""

        return self.puntos + self.peso_pendiente * self.escala / CIEN

    # --- lo que falta -----------------------------------------------------------------

    @property
    def necesaria(self) -> Decimal | None:
        """Nota que tendrían que sacar por igual todas las pendientes, sin contar mínimos."""

        if not self.pendientes:
            return None
        return (self.objetivo - self.puntos) / (self.peso_pendiente / CIEN)

    @property
    def minimo_pendiente(self) -> Decimal:
        """El mínimo más alto que declaraste entre las partes pendientes (0 si ninguno)."""

        return max(
            (parte.minimo for parte in self.pendientes if parte.minimo is not None),
            default=Decimal(0),
        )

    @property
    def necesaria_con_minimos(self) -> Decimal | None:
        """La nota que hace falta de verdad: la de la media, o tu mínimo si pide más."""

        necesaria = self.necesaria
        return None if necesaria is None else max(necesaria, self.minimo_pendiente)

    @property
    def minimos_incumplidos(self) -> tuple[Parte, ...]:
        """Partes ya calificadas por debajo del mínimo que declaraste."""

        return tuple(
            parte
            for parte in self.partes
            if parte.minimo is not None and parte.nota is not None and parte.nota < parte.minimo
        )

    @property
    def minimo_que_manda(self) -> Parte | None:
        """La parte pendiente con el mínimo más alto: la que decide, si alguno decide."""

        con_minimo = [parte for parte in self.pendientes if parte.minimo is not None]
        if not con_minimo:
            return None
        return max(con_minimo, key=lambda parte: parte.minimo or Decimal(0))

    @property
    def estado(self) -> str:
        """Qué se puede decir de la media ponderada: nunca si la asignatura está aprobada."""

        exigida = self.necesaria_con_minimos
        if exigida is None:
            return "sin_pendientes"
        if exigida > self.escala:
            return "imposible"
        if exigida <= 0:
            return "asegurado"
        return "alcanzable"

    @property
    def alcanza_objetivo(self) -> bool | None:
        """La media llega al objetivo; None mientras haya partes sin nota."""

        return None if self.media is None else self.media >= self.objetivo

    # --- lo que se enseña -------------------------------------------------------------

    def exigida(self) -> Decimal | None:
        """La nota necesaria redondeada hacia arriba: pedir de más, nunca de menos."""

        exigida = self.necesaria_con_minimos
        if exigida is None:
            return None
        return _cuantizar(max(exigida, Decimal(0)), self.decimales, ROUND_CEILING)

    def exigida_por_la_media(self) -> Decimal | None:
        """La misma cuenta sin tus mínimos, para poder decir cuál manda."""

        necesaria = self.necesaria
        if necesaria is None:
            return None
        return _cuantizar(max(necesaria, Decimal(0)), self.decimales, ROUND_CEILING)

    def to_dict(self) -> dict[str, Any]:
        """Lo mismo, para ``--json``: números redondeados, sin ``Decimal`` ni texto de más."""

        return {
            "tipo": "simulacion_notas",
            "aviso": AVISO,
            "escala": _flotante(self.escala, self.decimales),
            "objetivo": _flotante(self.objetivo, self.decimales),
            "decimales": self.decimales,
            "peso_con_nota": _flotante(self.peso_con_nota, self.decimales),
            "peso_pendiente": _flotante(self.peso_pendiente, self.decimales),
            "puntos_con_nota": _flotante(self.puntos, self.decimales),
            "maxima": _flotante(self.maxima, self.decimales),
            "media": _flotante(self.media, self.decimales),
            "necesaria": _flotante(self.exigida(), self.decimales),
            "necesaria_por_la_media": _flotante(self.exigida_por_la_media(), self.decimales),
            "estado": self.estado,
            "alcanza_objetivo": self.alcanza_objetivo,
            "partes": [
                {
                    "nombre": parte.nombre,
                    "peso": _flotante(parte.peso, self.decimales),
                    "nota": _flotante(parte.nota, self.decimales),
                    "minimo": _flotante(parte.minimo, self.decimales),
                    "aporta": _flotante(parte.aporta(), self.decimales),
                    "pendiente": parte.pendiente,
                    "cumple_minimo": (
                        None
                        if parte.minimo is None or parte.nota is None
                        else parte.nota >= parte.minimo
                    ),
                }
                for parte in self.partes
            ],
            "minimos_incumplidos": [parte.nombre for parte in self.minimos_incumplidos],
            "supuestos": list(SUPUESTOS),
            "fuentes": list(FUENTES),
            "limites": list(LIMITES),
        }


# --- leer lo que escribe la persona ----------------------------------------------------


def numero(texto: Any, *, que: str) -> Decimal:
    """«7,5», «7.5» o «8» → un Decimal exacto. Nada de comas de miles ni de notación rara."""

    limpio = str(texto if texto is not None else "").strip().replace(",", ".").replace(" ", "")
    if not limpio:
        raise SimulacionError(f"Falta el número de {que}.")
    try:
        valor = Decimal(limpio)
    except InvalidOperation:
        raise SimulacionError(
            f"«{texto}» no es un número ({que}): escribe 7,5 o 7.5, con la coma o el punto."
        ) from None
    if not valor.is_finite():
        raise SimulacionError(f"«{texto}» no es un número finito ({que}).")
    return valor


def par(texto: Any, *, que: str) -> tuple[str, Decimal]:
    """«Examen=60» → («Examen», 60). El nombre va antes del primer «=»."""

    nombre, separador, valor = str(texto if texto is not None else "").partition("=")
    if not separador:
        raise SimulacionError(f"«{texto}» no tiene la forma nombre=valor ({que}).")
    nombre = " ".join(nombre.split())
    if not nombre:
        raise SimulacionError(f"Falta el nombre en «{texto}» ({que}).")
    return nombre, numero(valor, que=f"{que} de «{nombre}»")


def clave(nombre: str) -> str:
    """Para comparar nombres: sin mayúsculas, tildes ni espacios de más."""

    plano = unicodedata.normalize("NFKD", str(nombre))
    sin_tildes = "".join(char for char in plano if not unicodedata.combining(char))
    return " ".join(sin_tildes.casefold().split())


def construir(
    pesos: list[str] | tuple[str, ...],
    notas: list[str] | tuple[str, ...] = (),
    minimos: list[str] | tuple[str, ...] = (),
    *,
    escala: Decimal = Decimal(10),
) -> tuple[Parte, ...]:
    """Las partes, en el orden en que escribiste los pesos, ya comprobadas contra la escala."""

    if escala <= 0:
        raise SimulacionError(f"La escala tiene que ser mayor que 0 (--escala {texto(escala)}).")
    partes: list[Parte] = []
    vistas: dict[str, str] = {}
    for trozo in pesos:
        nombre, peso = par(trozo, que="--peso")
        marca = clave(nombre)
        if marca in vistas:
            raise SimulacionError(
                f"«{nombre}» aparece dos veces en --peso: cada parte se escribe una vez."
            )
        vistas[marca] = nombre
        partes.append(Parte(nombre, peso))

    def buscar(trozo: str, opcion: str) -> tuple[int, str, Decimal]:
        nombre, valor = par(trozo, que=opcion)
        posicion = next(
            (index for index, parte in enumerate(partes) if clave(parte.nombre) == clave(nombre)),
            None,
        )
        if posicion is None:
            conocidos = ", ".join(f"{parte.nombre}={texto(parte.peso)}" for parte in partes)
            raise SimulacionError(
                f"«{nombre}» no tiene peso: escribe primero --peso {nombre}=… "
                f"(los que diste: {conocidos or 'ninguno'})."
            )
        return posicion, partes[posicion].nombre, valor

    for trozo in notas:
        posicion, nombre, valor = buscar(trozo, "--nota")
        if not 0 <= valor <= escala:
            raise SimulacionError(
                f"La nota de «{nombre}» es {texto(valor)} y la escala va de 0 a {texto(escala)}."
            )
        partes[posicion] = Parte(nombre, partes[posicion].peso, valor, partes[posicion].minimo)

    for trozo in minimos:
        posicion, nombre, valor = buscar(trozo, "--minimo")
        if not 0 < valor <= escala:
            raise SimulacionError(
                f"El mínimo de «{nombre}» es {texto(valor)}: tiene que estar entre 0 y "
                f"{texto(escala)}."
            )
        partes[posicion] = Parte(nombre, partes[posicion].peso, partes[posicion].nota, valor)

    return tuple(partes)


def simular(
    partes: list[Parte] | tuple[Parte, ...],
    *,
    objetivo: Decimal = Decimal(5),
    escala: Decimal = Decimal(10),
    decimales: int = 2,
) -> Simulacion:
    """Comprueba las partes y devuelve la simulación. Todo lo que falte, se dice."""

    partes = tuple(partes)
    if not partes:
        raise SimulacionError("No hay ninguna parte: escribe al menos --peso nombre=100.")
    _validar_escala(escala)
    if not 0 < objetivo <= escala:
        raise SimulacionError(
            f"El objetivo {texto(objetivo)} no está entre 0 y la escala {texto(escala)}."
        )
    if not 0 <= decimales <= MAX_DECIMALES:
        raise SimulacionError(f"--decimales admite de 0 a {MAX_DECIMALES}.")
    vistas: dict[str, str] = {}
    for parte in partes:
        marca = clave(parte.nombre)
        if marca in vistas:
            raise SimulacionError(f"«{parte.nombre}» aparece dos veces en --peso.")
        vistas[marca] = parte.nombre
        if not 0 < parte.peso <= CIEN:
            raise SimulacionError(
                f"El peso de «{parte.nombre}» es {texto(parte.peso)} %: tiene que ser mayor que 0 "
                "y como mucho 100."
            )
        if parte.nota is not None and not 0 <= parte.nota <= escala:
            raise SimulacionError(
                f"La nota de «{parte.nombre}» es {texto(parte.nota)} y la escala va de 0 a "
                f"{texto(escala)}."
            )
        if parte.minimo is not None and not 0 < parte.minimo <= escala:
            raise SimulacionError(
                f"El mínimo de «{parte.nombre}» es {texto(parte.minimo)}: tiene que estar entre 0 "
                f"y {texto(escala)}."
            )
    total = _suma(parte.peso for parte in partes)
    if total != CIEN:
        raise SimulacionError(
            f"Los pesos suman {texto(total)} % y tienen que sumar 100 %: no adivino el resto "
            "(reparte el 100 % entre las partes que conozcas)."
        )
    return Simulacion(partes, objetivo, escala, decimales)


# --- números y texto -------------------------------------------------------------------


def texto(valor: Decimal | None, decimales: int = 2, *, vacio: str = "–") -> str:
    """Un número para leer: con coma decimal y redondeo normal (mitad hacia arriba)."""

    if valor is None:
        return vacio
    return format(_cuantizar(Decimal(valor), decimales, ROUND_HALF_UP), "f").replace(".", ",")


def porcentaje(valor: Decimal) -> str:
    """Un peso sin ceros de más: 30 · 33,33 · 2,5."""

    numero_texto = format(Decimal(valor), "f")
    if "." in numero_texto:
        numero_texto = numero_texto.rstrip("0").rstrip(".")
    return numero_texto.replace(".", ",")


def _cuantizar(valor: Decimal, decimales: int, modo: str) -> Decimal:
    return valor.quantize(Decimal(1).scaleb(-decimales), rounding=modo)


def _flotante(valor: Decimal | None, decimales: int, *, arriba: bool = False) -> float | None:
    if valor is None:
        return None
    modo = ROUND_CEILING if arriba else ROUND_HALF_UP
    return float(_cuantizar(Decimal(valor), decimales, modo))


def _suma(valores: Iterable[Decimal]) -> Decimal:
    total = Decimal(0)
    for valor in valores:
        total += valor
    return total


def _validar_escala(escala: Decimal) -> None:
    if not escala > 0:
        raise SimulacionError(f"La escala tiene que ser mayor que 0 (--escala {texto(escala)}).")


__all__ = [
    "AVISO",
    "ESTADOS",
    "FUENTES",
    "LIMITES",
    "Parte",
    "SUPUESTOS",
    "Simulacion",
    "SimulacionError",
    "clave",
    "construir",
    "numero",
    "par",
    "porcentaje",
    "simular",
    "texto",
]
