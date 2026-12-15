"""El adaptador entre el arnés de #44 y el binario real de #43.

El contrato escrito en `benchmarks/rust_parity/CONTRATO-PILOTO.md` pide:

    pilot-core --transport stdio [--parity-mock --parity-upstream <url>]

y el binario que existe es otro: `campus-mcp-rs`, sin argumentos, con las fixtures
compiladas dentro y sin ninguna bandera de paridad. Arrancarlo con el comando del contrato
termina en `orden desconocida: --transport` y código 64, así que `initialize` nunca llega y
el arnés se queda en «el servidor cerró la salida».

Este módulo arranca el binario como lo que es y, en vez de fingir que cumple el contrato,
publica sus capacidades de verdad (`capacidades()`), para que el integrador sepa qué hay que
cambiar en cada lado. No modifica ni el arnés ni el piloto: los usa.
"""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from arnes import proceso
from arnes.transporte_stdio import ServidorStdio

#: El nombre real del ejecutable del piloto (#43).
NOMBRE = "campus-mcp-rs"

#: Dónde se busca si no se dice otra cosa. `rust/target` es donde Cargo deja el workspace.
RUTAS_CANDIDATAS = (
    f"rust/target/release/{NOMBRE}",
    f"rust/target/release/{NOMBRE}.exe",
    f"rust/target/debug/{NOMBRE}",
    f"rust/target/debug/{NOMBRE}.exe",
)

#: La misma variable que usa el arnés: una ruta explícita manda sobre la búsqueda.
VARIABLE = "PARIDAD_RUST_PILOTO"

_MAGICOS = (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\x7fELF", b"MZ")


def entorno(caja: proceso.Caja, extra: dict[str, str] | None = None) -> dict[str, str]:
    """El entorno de la caja, con lo que Windows necesita y `arnes.proceso` no pone.

    En POSIX basta `HOME`; en Windows `Path.home()` sale de `USERPROFILE`, y los temporales
    de `TEMP`/`TMP`. Sin esto, un servidor arrancado en Windows escribiría en el perfil real
    de la máquina que lo lanza, que es exactamente lo que el arnés quiere impedir.
    """

    base = proceso.entorno_limpio(caja, extra)
    base["USERPROFILE"] = str(caja.inicio)
    base["APPDATA"] = str(caja.inicio / "AppData" / "Roaming")
    base["LOCALAPPDATA"] = str(caja.inicio / "AppData" / "Local")
    base["TEMP"] = str(caja.raiz)
    base["TMP"] = str(caja.raiz)
    return base


def es_ejecutable_nativo(ruta: Path) -> bool:
    """¿La cabecera es Mach-O, ELF o PE? Un guion de Python daría paridad falsa."""

    try:
        cabecera = ruta.open("rb").read(4)
    except OSError:
        return False
    return cabecera.startswith(_MAGICOS)


@dataclass(frozen=True, slots=True)
class Binario:
    """El ejecutable del piloto, o el motivo por el que no se puede usar."""

    ruta: Path | None
    motivo: str = ""

    @property
    def disponible(self) -> bool:
        return self.ruta is not None

    @classmethod
    def descubrir(cls, raiz_repo: Path) -> Binario:
        declarado = os.environ.get(VARIABLE, "").strip()
        if declarado:
            crudo = Path(declarado).expanduser()
            # Absoluta de verdad: `abrir()` cambia el directorio de trabajo al del binario,
            # así que una ruta relativa dejaría de resolverse. El arnés documenta una ruta
            # relativa y por eso su invocación publicada no funciona (ver AUDITORIA.md).
            ruta = crudo if crudo.is_absolute() else (Path.cwd() / crudo)
            ruta = ruta.resolve()
            if not ruta.is_file():
                return cls(None, f"{VARIABLE} apunta a algo que no es un fichero: {ruta}")
            if not es_ejecutable_nativo(ruta):
                return cls(None, f"{ruta} no es un ejecutable nativo")
            return cls(ruta)
        for candidata in RUTAS_CANDIDATAS:
            ruta = (raiz_repo / candidata).resolve()
            if ruta.is_file():
                if not es_ejecutable_nativo(ruta):
                    return cls(None, f"{ruta} no es un ejecutable nativo")
                return cls(ruta)
        return cls(
            None,
            "no hay binario del piloto: se buscó "
            + ", ".join(RUTAS_CANDIDATAS)
            + f" y la variable {VARIABLE}",
        )

    # --- arranque -----------------------------------------------------------------

    def comando(self) -> list[str]:
        """Sin argumentos: es la forma en que el binario arranca el servidor por stdio."""

        if self.ruta is None:
            raise FileNotFoundError(self.motivo)
        return [str(self.ruta)]

    def abrir(
        self,
        caja: proceso.Caja,
        extra: dict[str, str] | None = None,
        puerto: int | None = None,
        *,
        protocolo: str = "2025-06-18",
    ) -> ServidorStdio:
        """Abre el servidor como lo abre un cliente: sin banderas, por stdin/stdout.

        `puerto` se acepta para encajar con la firma del arnés y se ignora a propósito: el
        piloto no tiene transporte HTTP, así que las peticiones al Campus sintético no se
        pueden observar desde fuera. Inventar la bandera sería mentir sobre lo que se mide.
        """

        del puerto  # el piloto no habla HTTP; se documenta en `identidad()`
        if self.ruta is None:
            raise FileNotFoundError(self.motivo)
        servidor = ServidorStdio(
            comando=self.comando(),
            entorno=entorno(caja, extra),
            cwd=self.ruta.parent,
            protocolo=protocolo,
        )
        return servidor.arrancar()

    # --- identidad y capacidades --------------------------------------------------

    def _ejecutar(self, argumentos: list[str]) -> tuple[int, str, str]:
        if self.ruta is None:
            raise FileNotFoundError(self.motivo)
        completado = subprocess.run(  # noqa: S603 - ruta absoluta ya validada
            [str(self.ruta), *argumentos],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=30,
            check=False,
        )
        return completado.returncode, completado.stdout, completado.stderr

    def identidad(self) -> dict[str, Any]:
        if self.ruta is None:
            return {"tipo": "piloto-rust", "disponible": False, "motivo": self.motivo}
        version = ""
        try:
            codigo, salida, _ = self._ejecutar(["--version"])
            version = salida.strip() if codigo == 0 else ""
        except (OSError, subprocess.SubprocessError):
            version = ""
        datos = self.ruta.read_bytes()
        return {
            "tipo": "piloto-rust",
            "disponible": True,
            "ruta": str(self.ruta),
            "bytes": len(datos),
            "sha256": hashlib.sha256(datos).hexdigest(),
            "version": version,
            "comando": self.comando(),
            "transporte": "fixtures compiladas (sin red, sin HTTP observable)",
        }

    def capacidades(self) -> dict[str, Any]:
        """Qué acepta de verdad el binario, probado ejecutándolo.

        Está aquí y no en la prosa del informe porque es la pregunta que decide si el
        contrato de #44 se cumple: `--transport` y `--parity-mock` son lo que el arnés pasa
        siempre, y son justo lo que este binario no entiende.
        """

        pruebas: dict[str, dict[str, Any]] = {}
        for etiqueta, argumentos in (
            ("version", ["--version"]),
            ("manifest", ["manifest"]),
            ("transport_stdio", ["--transport", "stdio"]),
            ("parity_mock", ["--parity-mock", "--parity-upstream", "http://127.0.0.1:1"]),
        ):
            try:
                codigo, salida, error = self._ejecutar(argumentos)
            except (OSError, subprocess.SubprocessError) as exc:
                pruebas[etiqueta] = {"acepta": False, "detalle": str(exc)}
                continue
            pruebas[etiqueta] = {
                "acepta": codigo == 0,
                "codigo": codigo,
                "stdout": salida[:200],
                "stderr": error[:200],
            }
            if etiqueta == "manifest" and codigo == 0:
                try:
                    documento = json.loads(salida)
                    pruebas[etiqueta]["herramientas"] = len(documento.get("tools") or [])
                    pruebas[etiqueta]["manifiesto"] = sorted(
                        str(item.get("name")) for item in documento.get("tools") or []
                    )
                except json.JSONDecodeError:
                    pruebas[etiqueta]["herramientas"] = None
        return {
            "binario": self.identidad(),
            "pruebas": pruebas,
            "cumple_contrato_de_44": bool(
                pruebas.get("transport_stdio", {}).get("acepta")
                and pruebas.get("parity_mock", {}).get("acepta")
            ),
        }


@dataclass
class Observacion:
    """Lo que el adaptador no puede ver, dicho en voz alta en cada informe."""

    notas: list[str] = field(default_factory=list)
