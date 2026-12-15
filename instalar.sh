#!/bin/sh
# Instala campus-usc en Mac o Linux.
#
# El enlace que se le da a un alumno es el de una versión publicada, y ese fichero está fijado:
# dice de qué etiqueta lee `instalar.py` y qué sha256 tiene que dar. Una etiqueta no se mueve, así
# que el instalador que comprueba los wheels es el que se comprobó al publicar.
#
#   curl -LsSf https://github.com/PabloPC05/campus-usc/releases/download/v0.11.0/instalar.sh | sh
#
# Este fichero, tal y como está en el repositorio, no tiene versión: no instala nada hasta que se
# le diga qué, porque «lo último de main» se mueve y no es una versión. Para eso, a sabiendas:
#
#   curl -LsSf https://raw.githubusercontent.com/PabloPC05/campus-usc/main/instalar.sh \
#     | sh -s -- --desarrollo
set -eu
REPO="PabloPC05/campus-usc"

# Las dos marcas que rellena ci/distribucion.py al construir la release. Vacías aquí, que es la
# copia del repositorio. `VERSION` es la etiqueta de la que se lee `instalar.py`; el sha256 es el
# del `instalar.py` de esa etiqueta, y se comprueba antes de ejecutar una sola línea suya.
VERSION=''
INSTALAR_PY_SHA256=''

# El único sitio donde se nombra una rama: el canal de desarrollo, y solo si se pide.
CANAL_DESARROLLO="refs/heads/main"

desarrollo=0
for argumento in "$@"; do
  if [ "$argumento" = "--desarrollo" ]; then
    desarrollo=1
  fi
done

# Se decide antes de tocar la red: sin versión y sin pedir el canal de desarrollo no hay nada que
# instalar, y bajarse el instalador de una rama para averiguarlo sería justo lo que se evita.
if [ -z "$VERSION" ] && [ "$desarrollo" -ne 1 ]; then
  echo "Este instalador es la copia del repositorio y no está fijado a ninguna versión." >&2
  echo "" >&2
  echo "  Una versión publicada se instala con el enlace de su release:" >&2
  echo "    https://github.com/$REPO/releases/download/v<versión>/instalar.sh" >&2
  echo "  Lo último de main, a sabiendas de que se mueve y sin hashes que comprobar:" >&2
  echo "    …/instalar.sh | sh -s -- --desarrollo" >&2
  exit 1
fi

if ! command -v uv >/dev/null 2>&1; then
  echo "Instalando uv, el programa que instala campus (solo la primera vez)…"
  curl -LsSf https://astral.sh/uv/install.sh | sh >/dev/null 2>&1
  PATH="$HOME/.local/bin:$PATH"
  export PATH
fi

if [ -n "$VERSION" ]; then
  REF="refs/tags/v$VERSION"
else
  REF="$CANAL_DESARROLLO"
  echo "  (canal de desarrollo: leo $CANAL_DESARROLLO, que se mueve. Ni versión ni hashes.)" >&2
fi

# `--no-project`: el instalador se ejecuta tal cual, sin que un pyproject.toml del directorio en el
# que estés meta dependencias suyas en el entorno.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
curl -LsSf "https://raw.githubusercontent.com/$REPO/$REF/instalar.py" -o "$tmp/instalar.py"

if [ -n "$VERSION" ]; then
  real=$(uv run --quiet --no-project --python 3.12 python -c \
    'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' \
    "$tmp/instalar.py")
  if [ "$real" != "$INSTALAR_PY_SHA256" ]; then
    echo "El instalar.py de $REF no es el que publicó esa versión." >&2
    echo "  su sha256: $real" >&2
    echo "  el fijado: $INSTALAR_PY_SHA256" >&2
    echo "No se instala nada." >&2
    exit 1
  fi
fi

# The menu asks questions: read the answers from the terminal, not from the curl pipe.
if (exec </dev/tty) 2>/dev/null; then
  uv run --quiet --no-project --python 3.12 "$tmp/instalar.py" "$@" </dev/tty
else
  uv run --quiet --no-project --python 3.12 "$tmp/instalar.py" "$@"
fi
