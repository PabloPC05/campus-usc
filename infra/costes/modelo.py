"""Modelo de coste del MCP remoto, con los precios copiados de la documentación oficial.

El objetivo del proyecto es 0–5 EUR/mes, y ese objetivo **no** es una tarifa plana: cada
plataforma cobra por unidades distintas (peticiones, CPU, memoria, disco, salida) y varias
tienen un mínimo mensual que ya consume el presupuesto antes de la primera petición. Este
módulo convierte una carga (`Carga`) en un recibo (`Recibo`) por plataforma, y sirve para
responder a la única pregunta que importa: con 100, 500 o 1000 alumnos, ¿qué se paga y qué
límite se alcanza primero?

Los precios viven en `PLANES` con su URL y la fecha en que se consultaron. Si alguien cambia
un número, tiene que cambiar también la fuente: la prueba `test_infra_remota.py` exige que
cada plan declare URL y fecha, para que el modelo no se convierta en folclore.

Se ejecuta como programa para imprimir la tabla:

    python -m infra.costes.modelo
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Literal

CONSULTADO = "2026-12-15"

URL_WORKERS_PRECIOS = "https://developers.cloudflare.com/workers/platform/pricing/"
URL_WORKERS_LIMITES = "https://developers.cloudflare.com/workers/platform/limits/"
URL_CONTENEDORES_PRECIOS = "https://developers.cloudflare.com/containers/pricing/"
URL_CONTENEDORES_TIPOS = "https://developers.cloudflare.com/containers/platform/limits/"
URL_CLOUD_RUN = "https://cloud.google.com/run/pricing"

#: Supuesto de conversión, no una tarifa publicada: las plataformas facturan en USD y el
#: objetivo está en EUR. Cambiarlo cambia el veredicto de la columna «¿cabe en 5 EUR?».
CAMBIO_USD_EUR = 0.92

Medidor = Literal["workers", "contenedor", "serverless"]


@dataclass(frozen=True, slots=True)
class Cargos:
    """Lo que se paga por unidad *después* de agotar lo incluido."""

    base_usd: float = 0.0
    por_peticion_usd: float = 0.0
    por_cpu_ms_usd: float = 0.0
    por_memoria_gib_s_usd: float = 0.0
    por_disco_gb_s_usd: float = 0.0
    por_egress_gb_usd: float = 0.0


@dataclass(frozen=True, slots=True)
class Incluido:
    """Lo que la plataforma ya cobra dentro del precio base (o del plan gratuito)."""

    peticiones: float = 0.0
    cpu_ms: float = 0.0
    memoria_gib_s: float = 0.0
    disco_gb_s: float = 0.0
    egress_gb: float = 0.0


@dataclass(frozen=True, slots=True)
class Plan:
    clave: str
    nombre: str
    medidor: Medidor
    cargos: Cargos
    incluido: Incluido
    fuente: str
    url_limites: str = ""
    #: Un plan gratuito no factura el exceso: lo bloquea. Si se supera, el plan no sirve.
    tope_peticiones_mes: float | None = None
    #: El tope diario es el que de verdad muerde: 100.000 en un día no se recuperan al siguiente.
    tope_peticiones_dia: float | None = None
    notas: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class Carga:
    """Una hipótesis de uso. Los valores por defecto son una suposición explícita, no un dato."""

    alumnos: int
    peticiones_al_mes: float = 300.0
    cpu_ms: float = 12.0
    bytes_respuesta: float = 4_000.0
    segundos_activo: float | None = None
    memoria_gib: float = 0.25
    disco_gb: float = 2.0
    vcpu: float = 1.0

    @property
    def peticiones(self) -> float:
        return self.alumnos * self.peticiones_al_mes

    @property
    def segundos_por_peticion(self) -> float:
        """Tiempo de instancia despierta por petición: CPU más el arranque y el reparto."""

        if self.segundos_activo is not None:
            return self.segundos_activo
        return self.cpu_ms / 1_000 + 0.05


@dataclass(frozen=True, slots=True)
class Uso:
    peticiones: float = 0.0
    cpu_ms: float = 0.0
    memoria_gib_s: float = 0.0
    disco_gb_s: float = 0.0
    egress_gb: float = 0.0


@dataclass(frozen=True, slots=True)
class Recibo:
    plan: Plan
    carga: Carga
    uso: Uso
    base_usd: float
    peticiones_usd: float
    cpu_usd: float
    memoria_usd: float
    disco_usd: float
    egress_usd: float

    @property
    def total_usd(self) -> float:
        return round(
            self.base_usd
            + self.peticiones_usd
            + self.cpu_usd
            + self.memoria_usd
            + self.disco_usd
            + self.egress_usd,
            6,
        )

    def en_eur(self, cambio: float = CAMBIO_USD_EUR) -> float:
        return round(self.total_usd * cambio, 4)

    @property
    def bloqueado(self) -> bool:
        """El plan gratuito se queda corto: no factura el exceso, deja de servir."""

        mes = self.plan.tope_peticiones_mes
        dia = self.plan.tope_peticiones_dia
        if mes is not None and self.uso.peticiones > mes:
            return True
        return dia is not None and self.uso.peticiones / 30 > dia

    def cabe_en(self, objetivo_eur: float, cambio: float = CAMBIO_USD_EUR) -> bool:
        return not self.bloqueado and self.en_eur(cambio) <= objetivo_eur

    def desglose(self) -> dict[str, float]:
        return {
            "base": round(self.base_usd, 4),
            "peticiones": round(self.peticiones_usd, 4),
            "cpu": round(self.cpu_usd, 4),
            "memoria": round(self.memoria_usd, 4),
            "disco": round(self.disco_usd, 4),
            "egress": round(self.egress_usd, 4),
            "total_usd": self.total_usd,
            "total_eur": self.en_eur(),
        }


# Planes. Los números están copiados de las páginas citadas el 2026-12-15.
WORKERS_GRATIS = Plan(
    clave="workers-free",
    nombre="Cloudflare Workers Free",
    medidor="workers",
    cargos=Cargos(),
    incluido=Incluido(peticiones=100_000 * 30, cpu_ms=10 * 100_000 * 30),
    fuente=URL_WORKERS_PRECIOS,
    url_limites=URL_WORKERS_LIMITES,
    tope_peticiones_mes=100_000 * 30,
    tope_peticiones_dia=100_000,
    notas=(
        "100.000 peticiones al día y 10 ms de CPU por petición; el exceso devuelve error, "
        "no factura.",
        "Sin contenedores, sin cron masivo y sin escrituras: la confirmación de un solo uso "
        "no sobrevive entre instancias.",
    ),
)

WORKERS_PAGADO = Plan(
    clave="workers-paid",
    nombre="Cloudflare Workers Paid (sin contenedor)",
    medidor="workers",
    cargos=Cargos(base_usd=5.0, por_peticion_usd=0.30 / 1_000_000, por_cpu_ms_usd=0.02 / 1_000_000),
    incluido=Incluido(peticiones=10_000_000, cpu_ms=30_000_000),
    fuente=URL_WORKERS_PRECIOS,
    url_limites=URL_WORKERS_LIMITES,
    notas=(
        "Mínimo de 5 USD/mes por cuenta: se paga antes de la primera petición.",
        "Sin coste de salida. 128 MB por isolate y 5 minutos de CPU como máximo.",
    ),
)

WORKERS_PAGADO_CONTENEDOR = Plan(
    clave="workers-paid-container-lite",
    nombre="Workers Paid + Container lite (256 MiB, 1/16 vCPU)",
    medidor="contenedor",
    cargos=Cargos(
        base_usd=5.0,
        por_peticion_usd=0.30 / 1_000_000,
        por_cpu_ms_usd=0.02 / 1_000_000,
        por_memoria_gib_s_usd=0.0000025,
        por_disco_gb_s_usd=0.00000007,
        por_egress_gb_usd=0.025,
    ),
    incluido=Incluido(
        peticiones=10_000_000,
        cpu_ms=30_000_000,
        memoria_gib_s=25 * 3_600,
        disco_gb_s=200 * 3_600,
        egress_gb=1_024,
    ),
    fuente=URL_CONTENEDORES_PRECIOS,
    url_limites=URL_CONTENEDORES_TIPOS,
    notas=(
        "El contenedor se factura cada 10 ms despierto; dormido no cuesta, pero arranca lento.",
        "La memoria y el disco se cobran por lo *aprovisionado*; solo la CPU por lo usado.",
        "1 TB de salida incluida en Norteamérica y Europa.",
    ),
)

CLOUD_RUN = Plan(
    clave="cloud-run-request",
    nombre="Cloud Run (facturación por petición, 0 instancias mínimas)",
    medidor="serverless",
    cargos=Cargos(
        por_peticion_usd=0.40 / 1_000_000,
        por_cpu_ms_usd=0.000024 / 1_000,
        por_memoria_gib_s_usd=0.0000025,
    ),
    incluido=Incluido(peticiones=2_000_000, cpu_ms=180_000 * 1_000, memoria_gib_s=360_000),
    fuente=URL_CLOUD_RUN,
    notas=(
        "Free tier por cuenta de facturación: 180.000 vCPU-s, 360.000 GiB-s y 2 M peticiones.",
        "Con instancias mínimas a 0, cada arranque en frío se paga en latencia, no en dinero.",
        "La salida a internet se factura aparte, con su propio tramo gratuito.",
    ),
)

PLANES: tuple[Plan, ...] = (WORKERS_GRATIS, WORKERS_PAGADO, WORKERS_PAGADO_CONTENEDOR, CLOUD_RUN)


def _gib_s(carga: Carga) -> float:
    return carga.peticiones * carga.segundos_por_peticion * carga.memoria_gib


def _disco_gb_s(carga: Carga) -> float:
    return carga.peticiones * carga.segundos_por_peticion * carga.disco_gb


def uso_de(carga: Carga, plan: Plan) -> Uso:
    """Traduce la misma carga a las unidades que factura cada plataforma."""

    egress_gb = carga.peticiones * carga.bytes_respuesta / 1_000_000_000
    if plan.medidor == "workers":
        return Uso(
            peticiones=carga.peticiones, cpu_ms=carga.peticiones * carga.cpu_ms, egress_gb=egress_gb
        )
    if plan.medidor == "contenedor":
        return Uso(
            peticiones=carga.peticiones,
            cpu_ms=carga.peticiones * carga.cpu_ms,
            memoria_gib_s=_gib_s(carga),
            disco_gb_s=_disco_gb_s(carga),
            egress_gb=egress_gb,
        )
    return Uso(
        peticiones=carga.peticiones,
        cpu_ms=carga.peticiones * carga.segundos_por_peticion * carga.vcpu * 1_000,
        memoria_gib_s=_gib_s(carga),
        egress_gb=egress_gb,
    )


def _facturable(consumido: float, incluido: float) -> float:
    return max(0.0, consumido - incluido)


def recibo(plan: Plan, carga: Carga) -> Recibo:
    uso = uso_de(carga, plan)
    return Recibo(
        plan=plan,
        carga=carga,
        uso=uso,
        base_usd=plan.cargos.base_usd,
        peticiones_usd=_facturable(uso.peticiones, plan.incluido.peticiones)
        * plan.cargos.por_peticion_usd,
        cpu_usd=_facturable(uso.cpu_ms, plan.incluido.cpu_ms) * plan.cargos.por_cpu_ms_usd,
        memoria_usd=_facturable(uso.memoria_gib_s, plan.incluido.memoria_gib_s)
        * plan.cargos.por_memoria_gib_s_usd,
        disco_usd=_facturable(uso.disco_gb_s, plan.incluido.disco_gb_s)
        * plan.cargos.por_disco_gb_s_usd,
        egress_usd=_facturable(uso.egress_gb, plan.incluido.egress_gb)
        * plan.cargos.por_egress_gb_usd,
    )


def comparar(
    alumnos: tuple[int, ...] = (100, 500, 1000),
    *,
    peticiones_al_mes: float = 300.0,
    cpu_ms: float = 12.0,
    bytes_respuesta: float = 4_000.0,
    cambio: float = CAMBIO_USD_EUR,
) -> list[dict[str, object]]:
    """Una fila por plataforma y tamaño de cohorte, con aviso si el plan no llega."""

    filas: list[dict[str, object]] = []
    for plan in PLANES:
        for cohorte in alumnos:
            carga = Carga(
                alumnos=cohorte,
                peticiones_al_mes=peticiones_al_mes,
                cpu_ms=cpu_ms,
                bytes_respuesta=bytes_respuesta,
            )
            r = recibo(plan, carga)
            filas.append(
                {
                    "plan": plan.clave,
                    "alumnos": cohorte,
                    "peticiones": int(uso_de(carga, plan).peticiones),
                    "cpu_ms": int(uso_de(carga, plan).cpu_ms),
                    "total_usd": r.total_usd,
                    "total_eur": round(r.total_usd * cambio, 3),
                    "bloqueado": r.bloqueado,
                    **{f"_{k}": v for k, v in r.desglose().items()},
                }
            )
    return filas


@dataclass(frozen=True, slots=True)
class LimitesAbuso:
    """Cuotas por cuenta. El presupuesto de abuso es lo que cuesta que alguien las agote."""

    peticiones_por_minuto: int
    peticiones_por_dia: int
    bytes_max_respuesta: int = 64_000
    dias: int = 30


def carga_de_abuso(limites: LimitesAbuso, *, cpu_ms: float) -> Carga:
    """El peor caso honesto: una sola cuenta sosteniendo su cuota todo el mes."""

    por_minuto = limites.peticiones_por_minuto * 60 * 24 * limites.dias
    por_dia = limites.peticiones_por_dia * limites.dias
    peticiones = min(por_minuto, por_dia)
    return Carga(
        alumnos=1,
        peticiones_al_mes=peticiones,
        cpu_ms=cpu_ms,
        bytes_respuesta=limites.bytes_max_respuesta,
    )


def presupuesto_abuso(
    plan: Plan,
    limites: LimitesAbuso,
    *,
    cpu_ms: float = 12.0,
    objetivo_eur: float = 5.0,
    cambio: float = CAMBIO_USD_EUR,
) -> dict[str, object]:
    r = recibo(plan, carga_de_abuso(limites, cpu_ms=cpu_ms))
    return {
        "plan": plan.clave,
        "peticiones_peor_caso": int(r.uso.peticiones),
        "total_usd": r.total_usd,
        "total_eur": round(r.total_usd * cambio, 3),
        "cabe_en_objetivo": r.cabe_en(objetivo_eur, cambio),
        "bloqueado": r.bloqueado,
    }


def cupo_que_cabe(
    plan: Plan,
    *,
    cpu_ms: float = 12.0,
    objetivo_eur: float = 5.0,
    cambio: float = CAMBIO_USD_EUR,
    candidatos: tuple[int, ...] = (5, 10, 20, 30, 60, 120, 240, 600),
) -> int | None:
    """La cuota por minuto más alta cuyo peor caso sigue dentro del objetivo."""

    elegido: int | None = None
    for por_minuto in candidatos:
        limites = LimitesAbuso(
            peticiones_por_minuto=por_minuto,
            peticiones_por_dia=por_minuto * 60 * 24,
        )
        prueba = presupuesto_abuso(
            plan, limites, cpu_ms=cpu_ms, objetivo_eur=objetivo_eur, cambio=cambio
        )
        if prueba["cabe_en_objetivo"]:
            elegido = por_minuto
    return elegido


def capacidad_al_mes(
    plan: Plan,
    *,
    cpu_ms: float = 12.0,
    bytes_respuesta: float = 4_000.0,
    objetivo_eur: float = 5.0,
    cambio: float = CAMBIO_USD_EUR,
    techo: int = 100_000_000,
) -> int:
    """Peticiones al mes que caben en el objetivo. Cero si el mínimo ya lo supera.

    El coste es creciente en el tráfico, así que una búsqueda binaria basta y no hay que
    suponer ninguna tarifa plana: lo que se devuelve es el punto donde el recibo toca el
    objetivo, sea por peticiones, por CPU, por memoria, por disco o por salida.
    """

    def cabe(peticiones: float) -> bool:
        carga = Carga(
            alumnos=1,
            peticiones_al_mes=peticiones,
            cpu_ms=cpu_ms,
            bytes_respuesta=bytes_respuesta,
        )
        return recibo(plan, carga).cabe_en(objetivo_eur, cambio)

    if not cabe(401):
        return 0
    bajo, alto = 401, techo
    while bajo < alto:
        medio = (bajo + alto + 1) // 2
        if cabe(medio):
            bajo = medio
        else:
            alto = medio - 1
    return int(bajo)


def tabla_markdown(
    alumnos: tuple[int, ...] = (100, 500, 1000),
    *,
    cambio: float = CAMBIO_USD_EUR,
) -> str:
    lineas = [
        "| Plataforma | Alumnos | Peticiones/mes | USD/mes | EUR/mes | ¿Cabe en 5 EUR? |",
        "|---|---|---|---|---|---|",
    ]
    for fila in comparar(alumnos, cambio=cambio):
        cabe = "no llega" if fila["bloqueado"] else ("sí" if fila["total_eur"] <= 5 else "no")
        lineas.append(
            f"| {fila['plan']} | {fila['alumnos']} | {fila['peticiones']} | "
            f"{fila['total_usd']:.4f} | {fila['total_eur']:.3f} | {cabe} |"
        )
    return "\n".join(lineas)


def _main() -> int:
    print(tabla_markdown())
    print()
    for plan in PLANES:
        tope = capacidad_al_mes(plan)
        etiqueta = f"{tope:,} peticiones/mes".replace(",", ".")
        if plan.tope_peticiones_dia is not None:
            etiqueta += f" (y como máximo {int(plan.tope_peticiones_dia):,}/día)".replace(",", ".")
        print(f"{plan.clave}: cabe hasta {etiqueta} con 5 EUR")
    print()
    for plan in PLANES:
        cupo = cupo_que_cabe(plan)
        if cupo is not None:
            limites = LimitesAbuso(peticiones_por_minuto=cupo, peticiones_por_dia=cupo * 60 * 24)
            abuso = presupuesto_abuso(plan, limites)
            print(
                f"{plan.clave}: cuota {cupo}/min agota {abuso['peticiones_peor_caso']} peticiones "
                f"y cuesta {abuso['total_eur']:.2f} EUR en el peor caso"
            )
        else:
            print(f"{plan.clave}: ninguna cuota de la lista cabe en el objetivo")
    return 0


if __name__ == "__main__":  # pragma: no cover - punto de entrada
    raise SystemExit(_main())
