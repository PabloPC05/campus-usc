#!/bin/sh
# Instalador local del paquete nativo del Campus USC — destino {{DESTINO}}.
#
# Qué hace: comprueba el sha256 de cada binario que viaja en este artefacto, los copia a una carpeta
# privada de tu cuenta y escribe un recibo para poder desinstalarlo entero después.
#
# Qué no hace, a propósito: no toca la configuración de ningún cliente, no añade nada al PATH, no
# pide permisos de administrador y no descarga nada de la red.
#
#   ./instalar.sh                     instala
#   ./instalar.sh --raiz DIR          instala en otra carpeta
#   ./instalar.sh --desinstalar       quita lo que instaló
set -eu

PAQUETE="{{PAQUETE}}"
VERSION="{{VERSION}}"
DESTINO="{{DESTINO}}"
# Los binarios del paquete, en el orden en que viajan: una línea por binario, «nombre sha256».
BINARIOS="{{BINARIOS_SH}}"

AQUI=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
RAIZ=${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc
DESINSTALAR=0

ayuda() {
    cat <<FIN
Instalador del paquete nativo del Campus USC ($PAQUETE $VERSION, destino $DESTINO).

  --raiz DIR        instala en DIR (por defecto: \${XDG_DATA_HOME:-~/.local/share}/campus-usc)
  --desinstalar     quita exactamente lo que instaló el recibo
  -h, --ayuda       esto

Instala {{CUANTAS_BINARIOS}} binarios: los que el paquete {{PAQUETE}} declara y verifica con su sha256.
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

# El sha256 que declara el SHA256SUMS del paquete para ese binario, o nada si no está.
declarada_en_sumas() {
    while IFS= read -r linea; do
        case "$linea" in
            "") continue ;;
        esac
        case "$linea" in
            *"  $1") printf '%s\n' "${linea%%  *}" ;;
        esac
    done <"$AQUI/SHA256SUMS"
}

[ -f "$AQUI/SHA256SUMS" ] || {
    echo "falta $AQUI/SHA256SUMS: este paquete no está completo" >&2
    exit 1
}

# Primero se comprueba todo y después se copia algo: un paquete a medias no deja nada instalado.
while IFS=' ' read -r nombre esperado; do
    [ -n "$nombre" ] || continue
    origen="$AQUI/$nombre"
    if [ ! -f "$origen" ]; then
        echo "falta $nombre en el paquete: no se instala nada" >&2
        exit 1
    fi
    declarada=$(declarada_en_sumas "$nombre")
    if [ -z "$declarada" ]; then
        echo "SHA256SUMS no menciona $nombre: no se instala nada" >&2
        exit 1
    fi
    if [ "$declarada" != "$esperado" ]; then
        echo "$nombre: el artefacto dice $esperado y SHA256SUMS $declarada: no se instala nada" >&2
        exit 1
    fi
    real=$(suma_de "$origen") || {
        echo "no hay shasum ni sha256sum en este sistema: no se puede comprobar el binario" >&2
        exit 1
    }
    if [ "$real" != "$esperado" ]; then
        echo "el sha256 de $nombre no coincide con el que declara el artefacto: no se instala nada" >&2
        echo "  esperado: $esperado" >&2
        echo "  real:     $real" >&2
        exit 1
    fi
done <<FIN
$BINARIOS
FIN

mkdir -p "$CARPETA"
: >"$RECIBO"
while IFS=' ' read -r nombre esperado; do
    [ -n "$nombre" ] || continue
    cp -p "$AQUI/$nombre" "$CARPETA/$nombre"
    chmod 755 "$CARPETA/$nombre"
    printf '%s\n' "$CARPETA/$nombre" >>"$RECIBO"
done <<FIN
$BINARIOS
FIN

cp -p "$AQUI/artefacto.json" "$CARPETA/artefacto.json"
cp -p "$AQUI/LEEME.md" "$CARPETA/LEEME.md"
{
    printf '%s\n' "$CARPETA/artefacto.json"
    printf '%s\n' "$CARPETA/LEEME.md"
} >>"$RECIBO"

cat <<FIN
Instalado en $CARPETA:
$(sed 's/^/  /' "$RECIBO")
sha256 comprobado de cada binario: sí

Para desinstalarlo entero: $AQUI/instalar.sh --desinstalar
(no se ha tocado la configuración de ningún cliente)

El servidor habla MCP por stdio y anuncia {{CUANTAS}} herramientas de solo lectura sobre un Campus
sintético: sin sesión, sin credenciales y sin red. La CLI de fuentes lee páginas guardadas y tampoco
sale a la red. Para conectarlos a un cliente hay que declararlos en la configuración de ese cliente;
el LEEME de $CARPETA explica qué está comprobado y qué no.
FIN
