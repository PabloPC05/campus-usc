#!/bin/sh
# Instalador local de los dos binarios nativos del Campus USC — destino {{DESTINO}}.
#
# Qué hace: comprueba el sha256 de los dos binarios que viajan en este artefacto —contra SHA256SUMS
# y contra el que declara el artefacto—, los copia a una carpeta privada de tu cuenta y escribe un
# recibo para poder desinstalarlos enteros después.
#
# Qué no hace, a propósito: no toca la configuración de ningún cliente, no añade nada al PATH, no
# pide permisos de administrador, no abre ninguna ventana y no descarga nada de la red.
#
#   ./instalar.sh                     instala los dos binarios
#   ./instalar.sh --raiz DIR          instala en otra carpeta
#   ./instalar.sh --desinstalar       quita lo que instaló el recibo
set -eu

PRODUCTO="{{PRODUCTO}}"
VERSION="{{VERSION}}"
DESTINO="{{DESTINO}}"
COMPONENTES="{{MCP_RUTA}} {{UI_RUTA}}"

AQUI=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
RAIZ=${XDG_DATA_HOME:-$HOME/.local/share}/$PRODUCTO
DESINSTALAR=0

ayuda() {
    cat <<FIN
Instalador de los dos binarios nativos del Campus USC ($PRODUCTO $VERSION, destino $DESTINO).

  --raiz DIR        instala en DIR (por defecto: \${XDG_DATA_HOME:-~/.local/share}/$PRODUCTO)
  --desinstalar     quita exactamente lo que instaló el recibo
  -h, --ayuda       esto

Deja el servidor MCP y la ventana en DIR/$VERSION/$DESTINO/bin/ y no escribe configuración de
ningún cliente, no toca el PATH, no abre ninguna ventana y no modifica nada fuera de esa carpeta.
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

desinstalar() {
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
    rmdir -- "$CARPETA/bin" 2>/dev/null || true
    rmdir -- "$CARPETA" 2>/dev/null || true
    rmdir -- "$RAIZ/$VERSION" 2>/dev/null || true
    rmdir -- "$RAIZ" 2>/dev/null || true
    echo "desinstalado: $VERSION-$DESTINO de $RAIZ"
}

if [ "$DESINSTALAR" -eq 1 ]; then
    desinstalar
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

# El hash que el propio artefacto declara para cada componente.
hash_embebido() {
    case "$1" in
        "{{MCP_RUTA}}") printf '%s' "{{MCP_SHA256}}" ;;
        "{{UI_RUTA}}") printf '%s' "{{UI_SHA256}}" ;;
        *) return 1 ;;
    esac
}

# El hash que declara SHA256SUMS para esa ruta, leído desde la raíz del artefacto.
hash_declarado() {
    buscada=$1
    while IFS= read -r linea || [ -n "$linea" ]; do
        declarada=${linea%% *}
        cual=${linea##* }
        if [ "$cual" = "$buscada" ]; then
            printf '%s' "$declarada"
            return 0
        fi
    done <"$AQUI/SHA256SUMS"
    return 1
}

if [ ! -f "$AQUI/SHA256SUMS" ]; then
    echo "falta $AQUI/SHA256SUMS: este paquete no está completo" >&2
    exit 1
fi

# Los dos se comprueban antes de copiar ninguno: o se instala el par entero o no se instala nada.
for componente in $COMPONENTES; do
    if [ ! -f "$AQUI/$componente" ]; then
        echo "falta $componente: este paquete no está completo" >&2
        exit 1
    fi
    esperado=$(hash_embebido "$componente") || {
        echo "el artefacto no declara el sha256 de $componente" >&2
        exit 1
    }
    declarado=$(hash_declarado "$componente") || {
        echo "SHA256SUMS no menciona $componente" >&2
        exit 1
    }
    real=$(suma_de "$AQUI/$componente") || {
        echo "no hay shasum ni sha256sum en este sistema: no se puede comprobar $componente" >&2
        exit 1
    }
    if [ "$real" != "$declarado" ] || [ "$real" != "$esperado" ]; then
        echo "el sha256 de $componente no coincide con el que declara el artefacto: no se instala nada" >&2
        echo "  declarado en el artefacto:  $esperado" >&2
        echo "  declarado en SHA256SUMS:    $declarado" >&2
        echo "  real:                       $real" >&2
        exit 1
    fi
done

mkdir -p "$CARPETA/bin"
for componente in $COMPONENTES; do
    cp -p "$AQUI/$componente" "$CARPETA/$componente"
    chmod 755 "$CARPETA/$componente"
done
{
    for componente in $COMPONENTES; do
        printf '%s\n' "$CARPETA/$componente"
    done
} >"$RECIBO"

echo "Instalado en $CARPETA/bin:"
for componente in $COMPONENTES; do
    echo "  $componente"
done
echo "sha256 comprobados: los dos, contra SHA256SUMS y contra artefacto.json"
echo
echo "Para desinstalarlos enteros: $AQUI/instalar.sh --desinstalar"
echo "(no se ha tocado la configuración de ningún cliente y no se ha abierto ninguna ventana)"
echo
cat <<FIN
El servidor habla MCP por stdio y anuncia {{CUANTAS}} herramientas de solo lectura sobre un Campus
sintético: sin sesión, sin credenciales y sin red. La ventana es un programa aparte y solo se abre
cuando la lanza una persona. Para conectar el servidor a un cliente hay que declararlo en la
configuración de ese cliente; el LEEME de $CARPETA explica qué está comprobado y qué no.
FIN
