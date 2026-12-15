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

Las tablas de `INFRA_REMOTO.md` **se imprimen desde aquí** (``python -m infra.costes.modelo``),
y no es una comodidad. La auditoría del commit `84bab02` encontró dos celdas de la tabla de
abuso que no salían de este modelo (D-01: 4,29 EUR donde el modelo daba 0,22 EUR, y 25.920.000
peticiones donde son 259.200.000) y una cifra del contenedor 24/7 sin ninguna función que la
respaldase y sin su CPU (D-02). Por eso ahora cada tabla del documento es una función `tabla_*`
de este módulo, `tests/test_infra_remota.py` compara el texto del documento con esta salida, y
la CPU del contenedor tiene su propio cálculo (`recibo_contenedor_247`). Una tabla editada a
mano rompe la prueba; un número que no salga de aquí no se escribe.

Se ejecuta como programa para imprimir todas las tablas:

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
#: objetivo está en EUR. Cambiarlo cambia el veredicto de la columna «¿cabe en 5 EUR?», y no
#: poco: la base de Workers Paid son 5,00 USD, así que con un cambio de 1,00 USD/EUR está
#: justo en el límite y por encima deja de caber. Por eso `tabla_sensibilidad_cambio` lo dice
#: con números en vez de dejarlo en una nota al pie.
CAMBIO_USD_EUR = 0.92

#: 365 días de 24 h repartidos en 12 meses. Un mes «de 30 días» son 720 h: la diferencia de
#: 10 h no cambia ningún veredicto, pero se declara porque la cifra antigua del documento
#: (6,71 USD) sale con 720 h y la de ahora con 730 h.
HORAS_MES = 730.0
SEGUNDOS_MES = HORAS_MES * 3_600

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
    #: Fecha en que se leyó la página de `fuente`. Por plan y no global: si mañana se revisa una
    #: sola plataforma, la otra no hereda una fecha que nadie comprobó.
    consultado: str = CONSULTADO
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
        "El tramo de CPU incluido que es del contenedor no es el de `incluido.cpu_ms` "
        "(30 M ms, que son del Worker): son 375 vCPU-min, o sea 22,5 M ms de vCPU.",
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
        "Con instancias mínimas a 0, cada arranque en frío se paga en latencia y en vCPU-s.",
        "La salida a internet se factura aparte, con su propio tramo gratuito.",
    ),
)

PLANES: tuple[Plan, ...] = (WORKERS_GRATIS, WORKERS_PAGADO, WORKERS_PAGADO_CONTENEDOR, CLOUD_RUN)

# --- El contenedor encendido: memoria, disco *y* CPU (D-02) -----------------------------
#
# El cálculo antiguo del documento facturaba la memoria y el disco del contenedor `lite`
# despierto todo el mes y no la CPU: 6,71 USD a 720 h. No era una errata de suma, era una
# omisión de una línea del recibo, y por eso no había ninguna función que la respaldase. Aquí
# está la función, con la CPU dentro, y las constantes del tramo incluido que le corresponden.

#: Forma del contenedor `lite` según la página de tipos: 1/16 de vCPU, 256 MiB y 2 GB de disco.
CONTENEDOR_VCPU = 1 / 16
CONTENEDOR_MEMORIA_GIB = 0.25
CONTENEDOR_DISCO_GB = 2.0

#: Tramos incluidos con Workers Paid, en las unidades de la página de precios.
INCLUIDO_MEMORIA_GIB_H = 25.0
INCLUIDO_DISCO_GB_H = 200.0
INCLUIDO_CPU_VCPU_MIN = 375.0
#: 375 vCPU-min en milisegundos de vCPU, que es la unidad de `Cargos.por_cpu_ms_usd`.
INCLUIDO_CPU_MS = INCLUIDO_CPU_VCPU_MIN * 60 * 1_000


def horas_incluidas(
    *,
    vcpu: float = CONTENEDOR_VCPU,
    memoria_gib: float = CONTENEDOR_MEMORIA_GIB,
    disco_gb: float = CONTENEDOR_DISCO_GB,
) -> dict[str, float]:
    """Cuántas horas despierto cubre cada tramo incluido.

    Las tres dan lo mismo con el contenedor `lite` (100 h): por eso un mes de 730 h paga 630 h
    de memoria, de disco y de CPU. Comprobarlo aquí evita que un cambio de tipo de contenedor
    deje una de las tres cuentas mintiendo.
    """

    return {
        "memoria": INCLUIDO_MEMORIA_GIB_H / memoria_gib,
        "disco": INCLUIDO_DISCO_GB_H / disco_gb,
        "cpu": INCLUIDO_CPU_MS / 1_000 / vcpu / 3_600,
    }


def recibo_contenedor_247(
    *,
    horas: float = HORAS_MES,
    vcpu: float = CONTENEDOR_VCPU,
    memoria_gib: float = CONTENEDOR_MEMORIA_GIB,
    disco_gb: float = CONTENEDOR_DISCO_GB,
    incluir_cpu: bool = True,
    plan: Plan = WORKERS_PAGADO_CONTENEDOR,
) -> Recibo:
    """El contenedor `lite` despierto ``horas`` al mes, sin una sola petición.

    La memoria y el disco se cobran por lo aprovisionado, así que basta el tiempo. La CPU se
    cobra por lo usado, y lo usado no se puede medir aquí (no hay despliegue): se factura el
    **peor caso**, su fracción reservada ocupada el 100 % del tiempo. Es una suposición, y va
    declarada como tal; lo que no es una suposición es que omitirla da un recibo que ninguna
    plataforma va a emitir.

    ``incluir_cpu=False`` reproduce el cálculo antiguo del documento para poder señalar
    exactamente qué omitía: es el defecto D-02, no una opción recomendable.
    """

    segundos = horas * 3_600
    uso = Uso(
        cpu_ms=segundos * vcpu * 1_000 if incluir_cpu else 0.0,
        memoria_gib_s=segundos * memoria_gib,
        disco_gb_s=segundos * disco_gb,
    )
    return Recibo(
        plan=plan,
        carga=Carga(alumnos=0, peticiones_al_mes=0, vcpu=vcpu, memoria_gib=memoria_gib),
        uso=uso,
        base_usd=plan.cargos.base_usd,
        peticiones_usd=0.0,
        # El tramo de CPU del contenedor, no el del Worker: `plan.incluido.cpu_ms` son 30 M ms
        # de CPU de isolate y no se gastan aquí.
        cpu_usd=_facturable(uso.cpu_ms, INCLUIDO_CPU_MS) * plan.cargos.por_cpu_ms_usd,
        memoria_usd=_facturable(uso.memoria_gib_s, plan.incluido.memoria_gib_s)
        * plan.cargos.por_memoria_gib_s_usd,
        disco_usd=_facturable(uso.disco_gb_s, plan.incluido.disco_gb_s)
        * plan.cargos.por_disco_gb_s_usd,
        egress_usd=0.0,
    )


# --- Arranque en frío -------------------------------------------------------------------


@dataclass(frozen=True, slots=True)
class ArranqueFrio:
    """Lo que se supone que tarda en estar listo un proceso dormido. Suposición, no medición."""

    segundos: float = 1.5
    vcpu: float = 1.0
    memoria_gib: float = 0.5


ARRANQUE_FRIO = ArranqueFrio()


def coste_arranque_frio(
    arranque: ArranqueFrio = ARRANQUE_FRIO,
    *,
    plan: Plan = CLOUD_RUN,
    peticiones_por_sesion: int = 10,
    alumnos: int = 1_000,
    peticiones_al_mes: float = 300.0,
    cambio: float = CAMBIO_USD_EUR,
) -> dict[str, float]:
    """Cuánto cuesta despertar una instancia y cuántos arranques se pagan con la carga supuesta.

    Con `minScale: 0` y facturación por petición, el arranque en frío ocurre dentro de una
    petición, así que su CPU **sí** se factura (a 0,000024 USD por vCPU-s), a diferencia de lo
    que decía la primera versión de este documento («se paga en latencia, no en dinero»). Lo
    que hay es un tramo gratuito grande: 180.000 vCPU-s por cuenta.
    """

    cpu_ms = arranque.segundos * arranque.vcpu * 1_000
    memoria_gib_s = arranque.segundos * arranque.memoria_gib
    usd = (
        cpu_ms * plan.cargos.por_cpu_ms_usd
        + memoria_gib_s * plan.cargos.por_memoria_gib_s_usd
        + plan.cargos.por_peticion_usd
    )
    sesiones = alumnos * peticiones_al_mes / peticiones_por_sesion
    return {
        "cpu_ms": cpu_ms,
        "memoria_gib_s": memoria_gib_s,
        "por_arranque_usd": round(usd, 8),
        "por_arranque_eur": round(usd * cambio, 8),
        "arranques_incluidos": round(plan.incluido.cpu_ms / cpu_ms),
        "arranques_al_mes": round(sesiones),
        "coste_mes_usd": round(max(0.0, sesiones - plan.incluido.cpu_ms / cpu_ms) * usd, 4),
        "cpu_ms_al_mes": round(sesiones * cpu_ms),
        "cpu_ms_incluidos": plan.incluido.cpu_ms,
    }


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


def limites_de_cuota(por_minuto: int, por_dia: int | None = None) -> LimitesAbuso:
    """Una cuota por minuto y, si existe, un tope diario. Sin tope diario, el mes es 60·24·30."""

    return LimitesAbuso(
        peticiones_por_minuto=por_minuto,
        peticiones_por_dia=por_dia if por_dia is not None else por_minuto * 60 * 24,
    )


#: Las cuotas que se comparan en el documento. El tope diario, cuando lo hay, es el que muerde.
CUOTAS_DE_ABUSO: tuple[tuple[int, int | None, str], ...] = (
    (60, 2_000, "60/min y 2.000/día"),
    (60, None, "60/min sin tope diario"),
    (6_000, None, "6.000/min sin tope diario"),
)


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
        limites = limites_de_cuota(por_minuto)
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
    techo: int = 1_000_000_000,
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


# --- Veredicto por opción ---------------------------------------------------------------


def veredictos(
    *,
    alumnos: int = 1_000,
    peticiones_al_mes: float = 300.0,
    objetivo_eur: float = 5.0,
    cambio: float = CAMBIO_USD_EUR,
) -> list[dict[str, object]]:
    """Qué opción cabe en el objetivo y cuál no, con el número delante.

    Se incluye el contenedor 24/7 aunque no sea un `Plan` con carga: es la opción que el
    documento recomendaba sin haberla sumado entera, y su veredicto es el que más cambia.
    """

    carga = Carga(alumnos=alumnos, peticiones_al_mes=peticiones_al_mes)
    filas: list[dict[str, object]] = []

    def añadir(opcion: str, r: Recibo, nota: str) -> None:
        filas.append(
            {
                "opcion": opcion,
                "usd": r.total_usd,
                "eur": r.en_eur(cambio),
                "cabe": r.cabe_en(objetivo_eur, cambio),
                "nota": nota,
            }
        )

    añadir(
        "Workers Free (WASM)",
        recibo(WORKERS_GRATIS, carga),
        "0 EUR hasta 100.000 peticiones/día; la compatibilidad del gateway no está "
        "demostrada y no admite escrituras",
    )
    añadir(
        "Workers Paid, sin contenedor",
        recibo(WORKERS_PAGADO, carga),
        "la base de 5,00 USD se paga antes de la primera petición",
    )
    añadir(
        "Cloud Run por petición (minScale 0)",
        recibo(CLOUD_RUN, carga),
        "0 EUR hasta agotar 2 M peticiones y 180.000 vCPU-s incluidos",
    )
    dormido = Recibo(
        plan=WORKERS_PAGADO_CONTENEDOR,
        carga=Carga(alumnos=0, peticiones_al_mes=0),
        uso=Uso(),
        base_usd=WORKERS_PAGADO_CONTENEDOR.cargos.base_usd,
        peticiones_usd=0.0,
        cpu_usd=0.0,
        memoria_usd=0.0,
        disco_usd=0.0,
        egress_usd=0.0,
    )
    añadir(
        "Workers Paid + contenedor dormido",
        dormido,
        "solo la base; dormido no se factura, pero arranca lento",
    )
    añadir(
        "Workers Paid + contenedor 24/7 (con CPU)",
        recibo_contenedor_247(),
        "no cabe: memoria, disco y CPU de 730 h superan el objetivo sin recibir una petición",
    )
    return filas


# --- Tablas del documento ---------------------------------------------------------------
#
# Cada `tabla_*` devuelve el bloque Markdown exacto que se pega en INFRA_REMOTO.md, y la prueba
# comprueba que el documento lo contiene tal cual. Es el arreglo de D-01: la tabla no se copia
# a mano, se imprime.


def _n(valor: float, decimales: int = 2) -> str:
    """Número con coma decimal y punto de millar, como se escribe en el resto del documento."""

    texto = f"{valor:,.{decimales}f}"
    return texto.replace(",", "\x00").replace(".", ",").replace("\x00", ".")


def _importe(usd: float, cambio: float = CAMBIO_USD_EUR) -> str:
    return f"{_n(usd, 2)} USD / {_n(usd * cambio, 2)} EUR"


def _cabe(usd: float, cambio: float = CAMBIO_USD_EUR) -> str:
    return "sí" if usd * cambio <= 5.0 else "no"


def tabla_volumen(
    alumnos: tuple[int, ...] = (100, 500, 1000),
    *,
    cambio: float = CAMBIO_USD_EUR,
) -> str:
    """Coste con la carga base: 300 peticiones por alumno y mes, 12 ms de CPU."""

    por_plan: dict[str, dict[int, str]] = {p.clave: {} for p in PLANES}
    for fila in comparar(alumnos, cambio=cambio):
        clave = str(fila["plan"])
        cohorte = int(str(fila["alumnos"]))
        usd = float(str(fila["total_usd"]))
        por_plan[clave][cohorte] = "no llega" if fila["bloqueado"] else _importe(usd, cambio)
    cabecera = "| Plataforma | " + " | ".join(str(a) for a in alumnos) + " |"
    lineas = [cabecera, "|---" * (len(alumnos) + 1) + "|"]
    for plan in PLANES:
        celdas = " | ".join(por_plan[plan.clave][a] for a in alumnos)
        lineas.append(f"| {plan.nombre} | {celdas} |")
    return "\n".join(lineas)


def _motivo_del_limite(plan: Plan, tope: int) -> str:
    """Qué sumandos del recibo están en el punto de corte, o qué tope duro lo impide."""

    pasado = recibo(plan, Carga(alumnos=1, peticiones_al_mes=tope * 1.02))
    if pasado.bloqueado:
        if plan.tope_peticiones_dia is not None:
            dia = _n(plan.tope_peticiones_dia, 0).split(",")[0]
            return f"el tope de {dia}/día, que no se factura: deja de servir"
        return "el tope del plan gratuito"
    d = recibo(plan, Carga(alumnos=1, peticiones_al_mes=tope)).desglose()
    nombres = {"base": "base", "peticiones": "peticiones", "cpu": "CPU", "memoria": "memoria"}
    partes = [nombre for clave, nombre in nombres.items() if float(d[clave]) > 1e-9]
    if not partes:
        return "los tramos incluidos"
    return " + ".join(partes)


def tabla_capacidad(
    *,
    cambio: float = CAMBIO_USD_EUR,
    objetivo_eur: float = 5.0,
) -> str:
    """Dónde se toca el objetivo: peticiones al mes y qué sumando lo corta."""

    lineas = ["| Plataforma | Peticiones/mes que caben | Qué lo limita |", "|---|---|---|"]
    for plan in PLANES:
        tope = capacidad_al_mes(plan, cambio=cambio, objetivo_eur=objetivo_eur)
        lineas.append(f"| {plan.nombre} | {_n(tope, 0)} | {_motivo_del_limite(plan, tope)} |")
    return "\n".join(lineas)


def tabla_sensibilidad_cpu(
    cpus: tuple[float, ...] = (12.0, 50.0, 120.0),
    *,
    cambio: float = CAMBIO_USD_EUR,
) -> str:
    """Lo que más mueve la aguja: la CPU que se supone a cada petición."""

    lineas = ["| CPU por petición | Workers Paid | Cloud Run |", "|---|---|---|"]
    for ms in cpus:
        pagado = capacidad_al_mes(WORKERS_PAGADO, cpu_ms=ms, cambio=cambio)
        run = capacidad_al_mes(CLOUD_RUN, cpu_ms=ms, cambio=cambio)
        lineas.append(f"| {_n(ms, 0)} ms | {_n(pagado, 0)} | {_n(run, 0)} |")
    return "\n".join(lineas)


def tabla_contenedor_247(*, cambio: float = CAMBIO_USD_EUR) -> str:
    """El contenedor encendido, con y sin la CPU que el documento omitía (D-02)."""

    lineas = [
        "| Estado del contenedor | Horas/mes | CPU en el recibo | USD/mes | EUR/mes "
        "| ¿Cabe en 5 EUR? |",
        "|---|---|---|---|---|---|",
    ]
    filas = (
        ("Dormido (solo la base de Workers Paid)", 0.0, "—", 5.0),
        (
            "24/7, cálculo antiguo del documento (sin CPU)",
            HORAS_MES,
            "no",
            recibo_contenedor_247(incluir_cpu=False).total_usd,
        ),
        (
            "24/7, peor caso (fracción reservada ocupada todo el mes)",
            HORAS_MES,
            "sí",
            recibo_contenedor_247().total_usd,
        ),
    )
    for estado, horas, cpu, usd in filas:
        lineas.append(
            f"| {estado} | {_n(horas, 0)} | {cpu} | {_n(usd, 2)} | {_n(usd * cambio, 2)} | "
            f"{_cabe(usd, cambio)} |"
        )
    return "\n".join(lineas)


def tabla_abuso(*, cambio: float = CAMBIO_USD_EUR, cpu_ms: float = 12.0) -> str:
    """El peor caso de abuso por cuenta, con la corrección de D-01 hecha por el modelo."""

    lineas = [
        "| Cuota por cuenta | Peticiones/mes de una sola cuenta | Workers Paid | Cloud Run |",
        "|---|---|---|---|",
    ]
    for por_minuto, por_dia, etiqueta in CUOTAS_DE_ABUSO:
        limites = limites_de_cuota(por_minuto, por_dia)
        pagado = presupuesto_abuso(WORKERS_PAGADO, limites, cpu_ms=cpu_ms, cambio=cambio)
        run = presupuesto_abuso(CLOUD_RUN, limites, cpu_ms=cpu_ms, cambio=cambio)
        peticiones = int(str(pagado["peticiones_peor_caso"]))
        celdas = []
        for prueba in (pagado, run):
            eur = float(str(prueba["total_eur"]))
            veredicto = "cabe" if prueba["cabe_en_objetivo"] else "no cabe"
            celdas.append(f"{_n(eur, 2)} EUR ({veredicto})")
        lineas.append(f"| {etiqueta} | {_n(peticiones, 0)} | {celdas[0]} | {celdas[1]} |")
    return "\n".join(lineas)


def tabla_arranque_frio(*, cambio: float = CAMBIO_USD_EUR) -> str:
    """Coste de un arranque en frío y cuántos se pagan con la carga supuesta."""

    datos = coste_arranque_frio(cambio=cambio)
    lineas = ["| Concepto | Valor |", "|---|---|"]
    lineas.append(
        "| CPU facturada por arranque | "
        f"{_n(float(str(datos['cpu_ms'])), 0)} ms de vCPU "
        f"({_n(ARRANQUE_FRIO.segundos, 1)} s a {_n(ARRANQUE_FRIO.vcpu, 0)} vCPU) |"
    )
    lineas.append(
        "| Memoria facturada por arranque | "
        f"{_n(float(str(datos['memoria_gib_s'])), 2)} GiB-s "
        f"({_n(ARRANQUE_FRIO.memoria_gib, 2)} GiB aprovisionados) |"
    )
    lineas.append(
        "| Coste de un arranque | "
        f"{_n(float(str(datos['por_arranque_usd'])), 6)} USD ≈ "
        f"{_n(float(str(datos['por_arranque_eur'])), 6)} EUR |"
    )
    lineas.append(
        "| Arranques que cubre el tramo gratuito | "
        f"{_n(float(str(datos['arranques_incluidos'])), 0)} |"
    )
    lineas.append(
        "| Arranques con la carga supuesta (1.000 alumnos, una sesión cada 10 peticiones) | "
        f"{_n(float(str(datos['arranques_al_mes'])), 0)} |"
    )
    lineas.append(
        "| Coste mensual de esos arranques | "
        f"{_n(float(str(datos['coste_mes_usd'])), 2)} USD ≈ "
        f"{_n(float(str(datos['coste_mes_usd'])) * cambio, 2)} EUR "
        f"(consumen {_n(float(str(datos['cpu_ms_al_mes'])), 0)} de los "
        f"{_n(float(str(datos['cpu_ms_incluidos'])), 0)} ms de vCPU incluidos) |"
    )
    return "\n".join(lineas)


def tabla_sensibilidad_cambio(cambios: tuple[float, ...] = (0.85, 0.92, 1.0)) -> str:
    """El cambio USD→EUR es un supuesto, y en una fila cambia el veredicto: se ve aquí."""

    base = recibo(WORKERS_PAGADO, Carga(alumnos=1000, peticiones_al_mes=300)).total_usd
    run = float(str(presupuesto_abuso(CLOUD_RUN, limites_de_cuota(60), cambio=1.0)["total_usd"]))
    contenedor = recibo_contenedor_247().total_usd
    lineas = [
        "| Cambio USD→EUR | Workers Paid (5,00 USD de base) | Cloud Run con 60/min sin tope "
        f"({_n(run, 2)} USD) | Contenedor 24/7 ({_n(contenedor, 2)} USD) |",
        "|---|---|---|---|",
    ]
    for cambio in cambios:
        lineas.append(
            f"| {_n(cambio, 2)} | {_n(base * cambio, 2)} EUR ({_cabe(base, cambio)}) | "
            f"{_n(run * cambio, 2)} EUR ({_cabe(run, cambio)}) | "
            f"{_n(contenedor * cambio, 2)} EUR ({_cabe(contenedor, cambio)}) |"
        )
    return "\n".join(lineas)


def tabla_veredictos(*, cambio: float = CAMBIO_USD_EUR) -> str:
    """La conclusión con números: qué opción cabe en 5 EUR/mes y cuál no."""

    lineas = [
        "| Opción | USD/mes | EUR/mes | ¿Cabe en 5 EUR/mes? | Qué decide |",
        "|---|---|---|---|---|",
    ]
    for fila in veredictos(cambio=cambio):
        usd = float(str(fila["usd"]))
        lineas.append(
            f"| {fila['opcion']} | {_n(usd, 2)} | {_n(usd * cambio, 2)} | "
            f"{'sí' if fila['cabe'] else 'no'} | {fila['nota']} |"
        )
    return "\n".join(lineas)


def tablas(cambio: float = CAMBIO_USD_EUR) -> dict[str, str]:
    """Todas las tablas del documento, por nombre. `_main` las imprime; la prueba las compara."""

    return {
        "volumen": tabla_volumen(cambio=cambio),
        "capacidad": tabla_capacidad(cambio=cambio),
        "sensibilidad_cpu": tabla_sensibilidad_cpu(cambio=cambio),
        "contenedor_247": tabla_contenedor_247(cambio=cambio),
        "abuso": tabla_abuso(cambio=cambio),
        "arranque_frio": tabla_arranque_frio(cambio=cambio),
        "sensibilidad_cambio": tabla_sensibilidad_cambio(),
        "veredictos": tabla_veredictos(cambio=cambio),
    }


def _main() -> int:
    for nombre, tabla in tablas().items():
        print(f"### {nombre}")
        print()
        print(tabla)
        print()
    print("### capacidad y cuota recomendada")
    print()
    for plan in PLANES:
        cupo = cupo_que_cabe(plan)
        if cupo is None:
            print(f"{plan.clave}: ninguna cuota de la lista cabe en el objetivo")
            continue
        abuso = presupuesto_abuso(plan, limites_de_cuota(cupo))
        print(
            f"{plan.clave}: con {cupo}/min el peor caso son "
            f"{_n(float(str(abuso['peticiones_peor_caso'])), 0)} peticiones y "
            f"{_n(float(str(abuso['total_eur'])), 2)} EUR"
        )
    print()
    print(
        "Conversión USD→EUR: supuesto de "
        f"{_n(CAMBIO_USD_EUR, 2)}, no una tarifa. Con 1,00 USD/EUR la base de Workers Paid "
        "está justo en el objetivo y por encima deja de caber."
    )
    return 0


if __name__ == "__main__":  # pragma: no cover - punto de entrada
    raise SystemExit(_main())
