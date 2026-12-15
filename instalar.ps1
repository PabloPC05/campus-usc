# Instala campus-usc en Windows.
#
# El enlace que se le da a un alumno es el de una versión publicada, y ese fichero está fijado:
# dice de qué etiqueta lee `instalar.py` y qué sha256 tiene que dar. Una etiqueta no se mueve, así
# que el instalador que comprueba los wheels es el que se comprobó al publicar.
#
#   powershell -ExecutionPolicy ByPass -c "irm https://github.com/PabloPC05/campus-usc/releases/download/v0.11.0/instalar.ps1 | iex"
#
# Este fichero, tal y como está en el repositorio, no tiene versión: no instala nada hasta que se
# le diga qué. Para lo último de main, a sabiendas (una tubería a `iex` no puede recibir
# argumentos, así que se crea el bloque y se le pasan):
#
#   $texto = irm https://raw.githubusercontent.com/PabloPC05/campus-usc/main/instalar.ps1
#   & ([scriptblock]::Create($texto)) --desarrollo
$ErrorActionPreference = "Stop"
$repo = "PabloPC05/campus-usc"

# Las dos marcas que rellena ci/distribucion.py al construir la release. Vacías aquí, que es la
# copia del repositorio. $VERSION es la etiqueta de la que se lee instalar.py; el sha256 es el del
# instalar.py de esa etiqueta, y se comprueba antes de ejecutar una sola línea suya.
$VERSION = ''
$INSTALAR_PY_SHA256 = ''

# El único sitio donde se nombra una rama: el canal de desarrollo, y solo si se pide.
$CANAL_DESARROLLO = "refs/heads/main"

$desarrollo = ($args -contains "--desarrollo")

# Se decide antes de tocar la red: sin versión y sin pedir el canal de desarrollo no hay nada que
# instalar, y bajarse el instalador de una rama para averiguarlo sería justo lo que se evita.
if (-not $VERSION -and -not $desarrollo) {
    Write-Host "Este instalador es la copia del repositorio y no está fijado a ninguna versión."
    Write-Host ""
    Write-Host "  Una versión publicada se instala con el enlace de su release:"
    Write-Host "    https://github.com/$repo/releases/download/v<versión>/instalar.ps1"
    Write-Host "  Lo último de main, a sabiendas de que se mueve y sin hashes que comprobar:"
    Write-Host "    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/$repo/$CANAL_DESARROLLO/instalar.ps1))) --desarrollo"
    exit 1
}

if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
    Write-Host "Instalando uv, el programa que instala campus (solo la primera vez)..."
    powershell -ExecutionPolicy ByPass -c "irm https://astral.sh/uv/install.ps1 | iex" | Out-Null
    $env:Path = "$HOME\.local\bin;$env:Path"
}

if ($VERSION) {
    $ref = "refs/tags/v$VERSION"
} else {
    $ref = $CANAL_DESARROLLO
    Write-Host "  (canal de desarrollo: leo $CANAL_DESARROLLO, que se mueve. Ni versión ni hashes.)"
}

# --no-project: el instalador se ejecuta tal cual, sin que un pyproject.toml del directorio en el
# que estés meta dependencias suyas en el entorno.
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("campus-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $script = Join-Path $tmp "instalar.py"
    Invoke-RestMethod "https://raw.githubusercontent.com/$repo/$ref/instalar.py" -OutFile $script
    if ($VERSION) {
        $real = (Get-FileHash -Algorithm SHA256 -Path $script).Hash.ToLower()
        if ($real -ne $INSTALAR_PY_SHA256) {
            Write-Host "El instalar.py de $ref no es el que publicó esa versión."
            Write-Host "  su sha256: $real"
            Write-Host "  el fijado: $INSTALAR_PY_SHA256"
            Write-Host "No se instala nada."
            exit 1
        }
    }
    uv run --quiet --no-project --python 3.12 $script @args
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
