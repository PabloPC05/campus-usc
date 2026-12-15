"""Las guardas que van por delante de cualquier efecto real: curso, asignatura y aprobación.

Este módulo no habla con la USC, no abre nada y no ejecuta ninguna acción: decide **si** una
acción puede llegar a pedirse. Es lo que el protocolo de validación real exige antes de tocar
el Campus, y está aquí —con sus pruebas— para que la decisión no dependa de la memoria de quien
la ejecute ni de la prisa de una sesión.

Tres reglas, y las tres fallan cerradas:

1. **Curso académico.** Solo 2025/2026. Ni 2026/2027 ni lectura: el curso en el que Pablo está
   matriculado ahora no se abre, no se lista y no se toca. Un identificador de curso que no se
   pueda comprobar por metadato autorizado previo aborta la operación; no se adivina.
2. **Asignatura.** Se trabaja con el identificador que Pablo haya dado y con el metadato ya
   autorizado. Si el identificador no está en ese catálogo, se aborta: **no** se consulta el
   listado global del Campus para averiguar cuál era, porque ese listado arrastra el curso
   actual.
3. **Aprobación humana por acción.** Cada acción con efecto se describe exactamente, se muestra,
   y espera una aprobación humana **independiente y de un solo uso**. Un permiso general no es
   la aprobación de una operación concreta. Sin aprobación disponible, la acción queda pendiente
   y no se ejecuta.

Lo que este módulo **no** hace: ejecutar. Devuelve la acción aprobada y nada más; quien la
ejecute tendrá que ser el flujo legítimo, con la sesión de Pablo y con su aprobación delante.
"""

from __future__ import annotations

import hashlib
import json
from collections.abc import Iterable, Mapping
from dataclasses import dataclass, field

#: El único curso académico sobre el que se permite trabajar.
CURSO_AUTORIZADO = "2025/2026"

#: Los cursos que están explícitamente fuera: ni lectura ni modificación.
CURSOS_BLOQUEADOS = ("2026/2027",)

#: Efectos que el protocolo contempla, y solo con aprobación exacta por acción.
EFECTOS_PERMITIDOS = (
    "lectura_propia",
    "descarga_curso_pasado",
    "entrega_test",
    "finalizacion_reversible",
    "cuestionario_autoevaluacion",
    "correo_entre_direcciones_propias",
)

#: Efectos que no se hacen, ni con aprobación, ni por conveniencia.
EFECTOS_PROHIBIDOS = (
    "mensaje_a_terceros",
    "publicar_foro",
    "calendario",
    "evaluacion_calificada",
    "sobrescribir_entrega",
    "reabrir_intento",
    "borrado",
)


class Bloqueo(Exception):
    """La guarda no deja seguir. El texto explica qué falta y qué NO se ha hecho."""


class CursoNoAutorizado(Bloqueo):
    """El curso académico no es el autorizado, o no se puede comprobar."""


class AsignaturaNoAutorizada(Bloqueo):
    """El identificador no está en el catálogo autorizado; no se busca en el Campus."""


class AccionProhibida(Bloqueo):
    """El efecto pedido no forma parte del protocolo autorizado."""


class AprobacionRequerida(Bloqueo):
    """Falta la aprobación humana de esa acción concreta."""


class AprobacionNoCoincide(Bloqueo):
    """Quien aprueba no está viendo la misma acción que se va a ejecutar."""


class AprobacionYaUsada(Bloqueo):
    """Esa aprobación ya se consumió: una acción, una aprobación."""


def curso_academico(valor: str) -> str:
    """Normaliza un curso académico y comprueba que es el autorizado.

    Acepta `2025/2026` y `2025-2026`; cualquier otra forma se considera no comprobable, que es
    lo mismo que no autorizado. `2026/2027` tiene su propio mensaje porque es el curso que hay
    que dejar quieto, no un formato raro.
    """

    limpio = "".join(caracter for caracter in str(valor or "").strip() if caracter not in " ")
    normalizado = limpio.replace("-", "/").replace("–", "/").replace("_", "/")
    partes = [parte for parte in normalizado.split("/") if parte]
    if len(partes) != 2 or not all(parte.isdigit() and len(parte) == 4 for parte in partes):
        raise CursoNoAutorizado(
            f"curso académico «{valor}» no comprobable: no se trabaja sin saber cuál es"
        )
    inicio, fin = partes
    if int(fin) != int(inicio) + 1:
        raise CursoNoAutorizado(f"curso académico «{valor}» no tiene dos años consecutivos")
    curso = f"{inicio}/{fin}"
    if curso in CURSOS_BLOQUEADOS:
        raise CursoNoAutorizado(
            f"{curso} está fuera de alcance: ni lectura ni modificación en el curso en vigor"
        )
    if curso != CURSO_AUTORIZADO:
        raise CursoNoAutorizado(f"{curso} no es el curso autorizado ({CURSO_AUTORIZADO})")
    return curso


@dataclass(frozen=True, slots=True)
class Asignatura:
    """Una asignatura del curso autorizado, con el metadato que Pablo ya dio por bueno."""

    identificador: str
    nombre: str
    curso: str
    #: De dónde sale el identificador: `pablo`, `metadato_previo`, `fixture`.
    origen: str = "pablo"

    def __post_init__(self) -> None:
        if not str(self.identificador).strip():
            raise AsignaturaNoAutorizada("una asignatura sin identificador no se puede comprobar")
        curso_academico(self.curso)


@dataclass(frozen=True, slots=True)
class Catalogo:
    """El catálogo autorizado: lo único que se mira, en vez del listado del Campus."""

    asignaturas: tuple[Asignatura, ...]

    def por_identificador(self, identificador: object) -> Asignatura:
        buscado = str(identificador).strip()
        for asignatura in self.asignaturas:
            if asignatura.identificador == buscado:
                return asignatura
        raise AsignaturaNoAutorizada(
            f"«{buscado}» no está en el catálogo autorizado: se pide a Pablo, no se busca en "
            "el Campus (el listado global arrastra el curso en vigor)"
        )

    def todas(self) -> tuple[Asignatura, ...]:
        return self.asignaturas


def exigir_todas(catalogo: Catalogo, identificadores: Iterable[object]) -> tuple[Asignatura, ...]:
    """Comprueba una lista entera antes de pedir nada: si una no está, no se pide ninguna."""

    return tuple(catalogo.por_identificador(cada) for cada in identificadores)


@dataclass(frozen=True, slots=True)
class Accion:
    """Una acción con efecto concreto: lo que se va a hacer, sobre qué y con qué reversión."""

    efecto: str
    asignatura: Asignatura
    descripcion: str
    #: Cómo se deshace, o «irreversible» si no se puede: entonces no se ejecuta.
    reversion: str
    #: Qué se toca exactamente (actividad, fichero, buzón…) tal y como se mostrará.
    objetivo: str = ""

    def __post_init__(self) -> None:
        if self.efecto in EFECTOS_PROHIBIDOS:
            raise AccionProhibida(
                f"«{self.efecto}» no forma parte del protocolo autorizado, ni con aprobación"
            )
        if self.efecto not in EFECTOS_PERMITIDOS:
            raise AccionProhibida(
                f"«{self.efecto}» no está declarado como efecto permitido: se aborta"
            )
        curso_academico(self.asignatura.curso)
        if not self.descripcion.strip():
            raise Bloqueo("una acción sin descripción exacta no se puede aprobar")
        if not self.reversion.strip() or self.reversion == "irreversible":
            raise Bloqueo(
                "la acción no tiene reversión escrita: no se ejecuta lo que no se puede deshacer"
            )

    def huella(self) -> str:
        """La huella de lo exacto que se aprueba: si cambia la acción, cambia la aprobación."""

        documento = {
            "efecto": self.efecto,
            "asignatura": self.asignatura.identificador,
            "curso": self.asignatura.curso,
            "descripcion": self.descripcion,
            "objetivo": self.objetivo,
            "reversion": self.reversion,
        }
        crudo = json.dumps(documento, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        return hashlib.sha256(crudo.encode("utf-8")).hexdigest()[:32]

    def ficha(self) -> str:
        """Lo que se le muestra a Pablo antes de pedirle la aprobación. Sin adornos."""

        lineas = [
            f"acción: {self.efecto}",
            f"asignatura: {self.asignatura.nombre} ({self.asignatura.identificador})",
            f"curso: {self.asignatura.curso}",
            f"objetivo: {self.objetivo or '—'}",
            f"qué se hará: {self.descripcion}",
            f"cómo se deshace: {self.reversion}",
            f"huella: {self.huella()}",
        ]
        return "\n".join(lineas)


@dataclass
class Peticion:
    """Una acción esperando aprobación humana. Nace pendiente y muere consumida."""

    accion: Accion
    aprobada_por: str | None = None
    consumida: bool = False
    intentos: int = 0
    notas: list[str] = field(default_factory=list)

    @property
    def huella(self) -> str:
        return self.accion.huella()

    @property
    def aprobada(self) -> bool:
        return self.aprobada_por is not None and not self.consumida


class AprobacionHumana:
    """El registro de aprobaciones: una por acción, de una persona, y de un solo uso.

    `disponible=False` representa «no hay canal humano ahora»: entonces nada se aprueba y nada
    se ejecuta; las peticiones quedan pendientes. No se autoaprueba nunca: el canal humano es
    requisito, no comodidad.
    """

    def __init__(self, *, disponible: bool = True) -> None:
        self.disponible = disponible
        self._peticiones: list[Peticion] = []

    def solicitar(self, accion: Accion) -> Peticion:
        """Registra la acción y devuelve la petición pendiente, con su ficha para mostrar."""

        peticion = Peticion(accion=accion)
        self._peticiones.append(peticion)
        return peticion

    def aprobar(
        self,
        peticion: Peticion,
        *,
        aprobador: str,
        huella_vista: str,
        notas: str = "",
    ) -> Peticion:
        """Aprueba esa acción concreta, y solo si quien aprueba vio la misma huella."""

        if not self.disponible:
            raise AprobacionRequerida(
                "no hay canal humano disponible: la petición queda pendiente, no se aprueba"
            )
        if peticion.consumida:
            raise AprobacionYaUsada("esa aprobación ya se usó: una acción, una aprobación")
        if not str(aprobador or "").strip():
            raise AprobacionRequerida("una aprobación sin persona no es una aprobación")
        if huella_vista != peticion.huella:
            peticion.intentos += 1
            raise AprobacionNoCoincide(
                "la huella aprobada no es la de la acción que se va a ejecutar"
            )
        peticion.aprobada_por = str(aprobador).strip()
        if notas:
            peticion.notas.append(notas)
        return peticion

    def exigir(self, peticion: Peticion) -> Accion:
        """Devuelve la acción lista para ejecutar, o falla cerrado."""

        if not peticion.aprobada:
            raise AprobacionRequerida(
                "la acción no tiene aprobación humana vigente: queda pendiente"
            )
        peticion.consumida = True
        return peticion.accion

    def pendientes(self) -> tuple[Peticion, ...]:
        return tuple(peticion for peticion in self._peticiones if peticion.aprobada_por is None)

    def consumidas(self) -> tuple[Peticion, ...]:
        return tuple(peticion for peticion in self._peticiones if peticion.consumida)


def efecto_prohibido(efecto: str) -> bool:
    """¿Está ese efecto en la lista de lo que no se hace ni con aprobación?"""

    return efecto in EFECTOS_PROHIBIDOS


def resumen(catalogo: Catalogo) -> dict[str, object]:
    """Lo que se puede publicar de un catálogo: identificadores, curso y nada personal."""

    return {
        "curso": CURSO_AUTORIZADO,
        "asignaturas": [
            {
                "identificador": asignatura.identificador,
                "curso": asignatura.curso,
                "origen": asignatura.origen,
            }
            for asignatura in catalogo.todas()
        ],
        "efectos_permitidos": list(EFECTOS_PERMITIDOS),
        "efectos_prohibidos": list(EFECTOS_PROHIBIDOS),
    }


def catalogo_de(documento: Mapping[str, object]) -> Catalogo:
    """Construye el catálogo desde el fichero que Pablo haya autorizado (`guardas.json`)."""

    entradas = documento.get("asignaturas")
    if not isinstance(entradas, list) or not entradas:
        raise AsignaturaNoAutorizada(
            "el catálogo autorizado está vacío: sin asignaturas identificadas no hay validación"
        )
    asignaturas: list[Asignatura] = []
    for entrada in entradas:
        if not isinstance(entrada, Mapping):
            raise AsignaturaNoAutorizada("una entrada del catálogo no es un objeto")
        asignaturas.append(
            Asignatura(
                identificador=str(entrada.get("identificador") or ""),
                nombre=str(entrada.get("nombre") or "sin nombre"),
                curso=str(entrada.get("curso") or ""),
                origen=str(entrada.get("origen") or "pablo"),
            )
        )
    return Catalogo(tuple(asignaturas))


__all__ = [
    "CURSO_AUTORIZADO",
    "CURSOS_BLOQUEADOS",
    "EFECTOS_PERMITIDOS",
    "EFECTOS_PROHIBIDOS",
    "Accion",
    "AccionProhibida",
    "AprobacionHumana",
    "AprobacionNoCoincide",
    "AprobacionRequerida",
    "AprobacionYaUsada",
    "Asignatura",
    "AsignaturaNoAutorizada",
    "Bloqueo",
    "Catalogo",
    "CursoNoAutorizado",
    "Peticion",
    "catalogo_de",
    "curso_academico",
    "efecto_prohibido",
    "exigir_todas",
    "resumen",
]
