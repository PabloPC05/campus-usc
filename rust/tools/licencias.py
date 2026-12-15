"""Comprueba la licencia de todo el grafo de dependencias del piloto Rust.

Lee `cargo metadata --format-version 1 --locked` y nada más: el grafo que se comprueba es el que
sale del `Cargo.lock` commiteado, con las dependencias transitivas dentro. También las que sólo se
compilan en otro sistema, y eso es a propósito: una crate de Windows acaba en el binario de
Windows, aunque esta comprobación corra en Linux. Los paquetes del propio workspace (`campus-*`)
quedan fuera, porque su licencia la fija `[workspace.package]` y no se negocia crate a crate.

La política es una lista blanca de identificadores SPDX. Una expresión se resuelve así:

    MIT OR Apache-2.0                      basta con que una de las dos esté permitida
    (MIT OR Apache-2.0) AND Unicode-3.0    tienen que estarlo todas
    Apache-2.0 WITH LLVM-exception         la licencia base y la excepción, las dos
    MIT/Apache-2.0                         forma antigua de Cargo para `MIT OR Apache-2.0`

Que una disyunción se acepte con una sola opción permitida no es laxitud: es la elección que hace
quien redistribuye el binario, y es justo lo que la propia crate le ofrece. Una conjunción no tiene
esa salida: si pide dos licencias, hay que cumplir las dos.

Uso, desde `rust/`:

    python3 tools/licencias.py

Sale con 1 y la lista de los que no cumplen si alguno se queda fuera de la lista blanca. Si todo
está en orden, escribe la tabla corta de los paquetes que no son MIT/Apache-2.0 y cuenta el resto:
lo que se revisa a mano es lo raro, no las doscientas líneas de siempre.

Lo que NO comprueba, para que nadie se fíe de más:

- No lee ni valida el texto de ninguna licencia. Sólo la expresión declarada en el manifiesto del
  paquete, que puede estar incompleta o directamente equivocada.
- No abre `license-file`. Un paquete que no declara expresión y sólo trae fichero se para y se
  revisa a mano; el fichero, aquí, no se mira.
- No comprueba avisos de copyright, ficheros `NOTICE`, licencias de terceros embebidas dentro de
  una crate, ni la licencia del código que se enlaza del sistema (`libdbus-1`, el Keychain).
- No sustituye a una revisión legal. Antes de distribuir un binario, alguien tiene que leer esto.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[1]

# Lista blanca: permisivas y las de fichero único que el piloto ya usa a sabiendas.
#
# Las cuatro últimas entraron al consolidar la base, y cada una tiene su dueño y su motivo:
#
#   BSL-1.0          Boost, permisiva y aceptada por la FSF. La traen `clipboard-win` y `error-code`,
#                    que son de `egui`/`eframe` en Windows (#51).
#   OFL-1.1          SIL Open Font License, la de las fuentes que `epaint_default_fonts` incrusta.
#   Ubuntu-font-1.0  la de la fuente Ubuntu, en ese mismo paquete.
#   CDLA-Permissive-2.0  la de los datos de `webpki-roots` (las raíces de confianza), del
#                    transporte HTTP (#47).
#
# Que se acepten aquí no significa que no haya nada que hacer: la OFL pide que su texto viaje con
# las fuentes. Quien empaquete (#61/#65) tiene que incluir las licencias de esas fuentes en el
# paquete; este script comprueba la expresión declarada, no el texto, y así está dicho arriba.
PERMITIDAS = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "CC0-1.0",
        "MPL-2.0",
        "Unlicense",
        "Unicode-3.0",
        "BSL-1.0",
        "OFL-1.1",
        "Ubuntu-font-1.0",
        "CDLA-Permissive-2.0",
    }
)

# Excepciones que se aceptan detrás de `WITH`. La lista es corta porque la del piloto lo es.
EXCEPCIONES = frozenset({"LLVM-exception"})

# Lo que no merece una fila en la tabla: MIT y Apache-2.0, en cualquier orden y con cualquier
# conectiva. Todo lo demás se escribe, aunque cumpla.
COTIDIANAS = frozenset({"MIT", "Apache-2.0"})

TOKEN = re.compile(r"\(|\)|/|[A-Za-z0-9.+-]+")


def metadatos() -> dict:
    """El grafo resuelto del `Cargo.lock`, tal cual lo devuelve Cargo."""
    try:
        proceso = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked"],
            cwd=RAIZ,
            check=True,
            capture_output=True,
            text=True,
        )
    except FileNotFoundError:
        raise SystemExit(
            "no hay `cargo` en el PATH: esto se ejecuta donde se compila el piloto"
        ) from None
    except subprocess.CalledProcessError as error:
        raise SystemExit(f"`cargo metadata` falló:\n{error.stderr.strip()}") from None
    return json.loads(proceso.stdout)


class Analizador:
    """Analizador descendente de una expresión SPDX sencilla.

    El orden de precedencia es el de SPDX: `AND` liga más que `OR`, y los paréntesis mandan. Cada
    método devuelve si lo que acaba de leer cumple la lista blanca, y va apuntando los
    identificadores vistos para saber después si el paquete es de los cotidianos.
    """

    def __init__(self, tokens: list[str]) -> None:
        self._tokens = tokens
        self._pos = 0
        self.identificadores: set[str] = set()
        self.excepciones: set[str] = set()

    def pendiente(self) -> int:
        """Tokens que quedaron sin consumir: si no es 0, la expresión no se entendió."""
        return len(self._tokens) - self._pos

    def expresion(self) -> bool:
        """`termino (OR termino)*`, y la barra antigua como si fuera `OR`."""
        conforme = self._termino()
        while self._mirar() in ("OR", "/"):
            self._pos += 1
            conforme = self._termino() or conforme
        return conforme

    def _termino(self) -> bool:
        conforme = self._factor()
        while self._mirar() == "AND":
            self._pos += 1
            conforme = self._factor() and conforme
        return conforme

    def _factor(self) -> bool:
        token = self._siguiente()
        if token == "(":
            conforme = self.expresion()
            if self._siguiente() != ")":
                raise ValueError("paréntesis sin cerrar")
            return conforme
        if token in {"AND", "OR", "WITH", ")", "/"}:
            raise ValueError(f"operador inesperado: {token}")
        self.identificadores.add(token)
        permitida = token in PERMITIDAS
        if self._mirar() == "WITH":
            self._pos += 1
            excepcion = self._siguiente()
            self.excepciones.add(excepcion)
            return permitida and excepcion in EXCEPCIONES
        return permitida

    def _mirar(self) -> str | None:
        if self._pos >= len(self._tokens):
            return None
        return self._tokens[self._pos]

    def _siguiente(self) -> str:
        if self._pos >= len(self._tokens):
            raise ValueError("la expresión se acaba antes de tiempo")
        token = self._tokens[self._pos]
        self._pos += 1
        return token


def analizar(expresion: str) -> tuple[bool, set[str], set[str]]:
    """Devuelve (cumple, identificadores, excepciones) de una expresión de licencia."""
    tokens = TOKEN.findall(expresion)
    if not tokens:
        raise ValueError("expresión vacía")
    analizador = Analizador(tokens)
    conforme = analizador.expresion()
    if analizador.pendiente():
        raise ValueError("sobran tokens: la expresión no es una de las que este script entiende")
    return conforme, analizador.identificadores, analizador.excepciones


def cotidiana(identificadores: set[str], excepciones: set[str]) -> bool:
    """Si la licencia es MIT y/o Apache-2.0 sin nada más: esas no van a la tabla."""
    return bool(identificadores) and identificadores <= COTIDIANAS and not excepciones


def main() -> int:
    grafo = metadatos()
    propias = set(grafo.get("workspace_members", []))
    externas = [
        paquete
        for paquete in grafo["packages"]
        if paquete["id"] not in propias and not paquete["name"].startswith("campus-")
    ]
    externas.sort(key=lambda paquete: (paquete["name"], paquete["version"]))

    incumplen: list[tuple[str, str, str, str]] = []
    tabla: list[tuple[str, str, str]] = []
    for paquete in externas:
        nombre = paquete["name"]
        version = paquete["version"]
        licencia = paquete.get("license")
        fichero = paquete.get("license_file")
        if not licencia:
            motivo = (
                f"sólo fichero de licencia: {fichero}" if fichero else "sin licencia declarada"
            )
            incumplen.append((nombre, version, licencia or "—", motivo))
            continue
        try:
            conforme, identificadores, excepciones = analizar(licencia)
        except ValueError as error:
            incumplen.append((nombre, version, licencia, f"expresión no reconocida: {error}"))
            continue
        if not conforme:
            incumplen.append((nombre, version, licencia, "fuera de la lista blanca"))
        if not cotidiana(identificadores, excepciones):
            tabla.append((nombre, version, licencia))

    print(
        f"grafo: {len(externas)} dependencias externas; "
        f"{len(grafo['packages']) - len(externas)} paquetes del workspace quedan fuera"
    )
    if tabla:
        ancho_nombre = max(len(nombre) for nombre, _, _ in tabla)
        ancho_version = max(len(version) for _, version, _ in tabla)
        print(f"\nfuera de MIT/Apache-2.0 ({len(tabla)}), el resto se cuenta sin tabla:\n")
        cabecera = ("paquete".ljust(ancho_nombre), "versión".ljust(ancho_version), "licencia")
        print("  " + "  ".join(cabecera))
        for nombre, version, licencia in tabla:
            print(f"  {nombre.ljust(ancho_nombre)}  {version.ljust(ancho_version)}  {licencia}")
    print(f"\nMIT y/o Apache-2.0, sin tabla: {len(externas) - len(tabla)}")

    if incumplen:
        print("\nlicencias fuera de la lista blanca:", file=sys.stderr)
        for nombre, version, licencia, motivo in incumplen:
            print(f"  {nombre} {version}: {licencia} ({motivo})", file=sys.stderr)
        print(
            "\nlista blanca: " + ", ".join(sorted(PERMITIDAS)),
            file=sys.stderr,
        )
        print(
            "excepciones de `WITH` admitidas: " + ", ".join(sorted(EXCEPCIONES)),
            file=sys.stderr,
        )
        return 1
    print("todas las dependencias del grafo están en la lista blanca")
    return 0


if __name__ == "__main__":
    sys.exit(main())
