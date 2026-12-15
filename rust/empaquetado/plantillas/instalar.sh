#!/bin/sh
# Instalador local del servidor MCP nativo del Campus USC — destino {{DESTINO}}.
#
# Qué hace: comprueba el sha256 del binario que viaja en este artefacto, lo copia a una carpeta
# privada de tu cuenta y escribe un recibo para poder desinstalarlo entero después.
#
# Qué no hace, a propósito: no toca la configuración de ningún cliente, no añade nada al PATH, no
# pide permisos de administrador y no descarga nada de la red.
#
#   ./instalar.sh                     instala
#   ./instalar.sh --raiz DIR          instala en otra carpeta
#   ./instalar.sh --desinstalar       quita lo que instaló
set -eu

NOMBRE="{{NOMBRE}}"
VERSION="{{VERSION}}"
DESTINO="{{DESTINO}}"
BINARIO="{{BINARIO}}"
SHA256_ESPERADO="{{SHA256}}"

AQUI=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
RAIZ=${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc-mcp
DESINSTALAR=0

ayuda() {
    cat <<FIN
Instalador del servidor MCP nativo del Campus USC ($NOMBRE $VERSION, destino $DESTINO).

  --raiz DIR        instala en DIR (por defecto: \${XDG_DATA_HOME:-~/.local/share}/campus-usc-mcp)
  --desinstalar     quita exactamente lo que instaló el recibo
  -h, --ayuda       esto

No escribe configuración de ningún cliente y no modifica nada fuera de la carpeta que elijas.
FIN
}

while [ $# -gt 0 ]; do
    case "$1" in
        --raiz)
            if [ $# -lt 2 ]; then
                echo "falta el valor de --raiz" >&2
                exit 2
            fi
            RAIZ=$2
            shift 2
            ;;
        --raiz=*)
            RAIZ=${1#--raiz=}
            shift
            ;;
        --desinstalar)
            DESINSTALAR=1
            shift
            ;;
        -h | --ayuda)
            ayuda
            exit 0
            ;;
        *)
            echo "argumento desconocido: $1 (prueba --ayuda)" >&2
            exit 2
            ;;
    esac
done

# La raíz, siempre absoluta: con una ruta relativa el recibo guardaría rutas relativas y la
# desinstalación desde otra carpeta no encontraría nada.
if [ "$DESINSTALAR" -eq 0 ]; then
    mkdir -p "$RAIZ"
fi
if [ -d "$RAIZ" ]; then
    RAIZ=$(CDPATH= cd -- "$RAIZ" && pwd)
fi

CARPETA="$RAIZ/$VERSION/$DESTINO"
RECIBO="$CARPETA/recibo.txt"

if [ "$DESINSTALAR" -eq 1 ]; then
    if [ ! -f "$RECIBO" ]; then
        echo "no hay nada instalado de $VERSION-$DESTINO en $RAIZ" >&2
        exit 1
    fi
    # Solo se borra lo que está dentro de la carpeta de esta versión y este destino. Un recibo
    # manipulado no puede llevarse por delante nada de fuera.
    while IFS= read -r ruta; do
        case "$ruta" in
            "") ;;
            "$CARPETA"/*) rm -f -- "$ruta" ;;
            *)
                echo "el recibo menciona algo fuera de $CARPETA y no se toca: $ruta" >&2
                ;;
        esac
    done <"$RECIBO"
    rm -f -- "$RECIBO"
    # Solo se quitan las carpetas si quedan vacías: otra versión al lado se queda.
    rmdir -- "$CARPETA" 2>/dev/null || true
    rmdir -- "$RAIZ/$VERSION" 2>/dev/null || true
    rmdir -- "$RAIZ" 2>/dev/null || true
    echo "desinstalado: $VERSION-$DESTINO de $RAIZ"
    exit 0
fi

suma_de() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d' ' -f1
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        return 1
    fi
}

REAL=$(suma_de "$AQUI/$BINARIO") || {
    echo "no hay shasum ni sha256sum en este sistema: no se puede comprobar el binario" >&2
    exit 1
}
if [ "$REAL" != "$SHA256_ESPERADO" ]; then
    echo "el sha256 de $BINARIO no coincide con el que declara el artefacto: no se instala nada" >&2
    echo "  esperado: $SHA256_ESPERADO" >&2
    echo "  real:     $REAL" >&2
    exit 1
fi

mkdir -p "$CARPETA"
cp -p "$AQUI/$BINARIO" "$CARPETA/$BINARIO"
chmod 755 "$CARPETA/$BINARIO"
cp -p "$AQUI/artefacto.json" "$CARPETA/artefacto.json"
cp -p "$AQUI/LEEME.md" "$CARPETA/LEEME.md"
{
    printf '%s\n' "$CARPETA/$BINARIO"
    printf '%s\n' "$CARPETA/artefacto.json"
    printf '%s\n' "$CARPETA/LEEME.md"
} >"$RECIBO"

cat <<FIN
Instalado: $CARPETA/$BINARIO
sha256 comprobado: $SHA256_ESPERADO

Para desinstalarlo entero: $AQUI/instalar.sh --desinstalar
(no se ha tocado la configuración de ningún cliente)

Ese binario habla MCP por stdio y anuncia {{CUANTAS}} herramientas de solo lectura sobre un Campus
sintético: sin sesión, sin credenciales y sin red. Para conectarlo a un cliente hay que declararlo
en la configuración de ese cliente; el LEEME de $CARPETA explica qué está comprobado y qué no.
FIN
