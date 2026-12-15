<#
    Instalador local de los dos binarios nativos del Campus USC — destino {{DESTINO}}.

    Qué hace: comprueba el sha256 de los dos binarios que viajan en este artefacto —contra
    SHA256SUMS y contra el que declara el artefacto—, los copia a una carpeta privada de tu cuenta y
    escribe un recibo para poder desinstalarlos enteros después.

    Qué no hace, a propósito: no toca la configuración de ningún cliente, no añade nada al PATH, no
    pide permisos de administrador, no abre ninguna ventana y no descarga nada de la red.

        powershell -ExecutionPolicy Bypass -File .\instalar.ps1
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Raiz C:\ruta
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Desinstalar
#>
[CmdletBinding()]
param(
    [string]$Raiz = (Join-Path $env:LOCALAPPDATA '{{PRODUCTO}}'),
    [switch]$Desinstalar
)

$ErrorActionPreference = 'Stop'

$Producto = '{{PRODUCTO}}'
$Version = '{{VERSION}}'
$Destino = '{{DESTINO}}'
$Componentes = @('{{MCP_RUTA}}', '{{UI_RUTA}}')
$Declarados = @{
    '{{MCP_RUTA}}' = '{{MCP_SHA256}}'
    '{{UI_RUTA}}' = '{{UI_SHA256}}'
}

# La raíz, siempre absoluta: con una ruta relativa el recibo guardaría rutas relativas y la
# desinstalación desde otra carpeta no encontraría nada.
$Raiz = [System.IO.Path]::GetFullPath($Raiz)
$Aqui = Split-Path -Parent $MyInvocation.MyCommand.Path
$Carpeta = Join-Path (Join-Path $Raiz $Version) $Destino
$Recibo = Join-Path $Carpeta 'recibo.txt'

function Get-DestinoComponente([string]$Cual) {
    return [System.IO.Path]::Combine($Carpeta, ($Cual -replace '/', '\'))
}

if ($Desinstalar) {
    if (-not (Test-Path -LiteralPath $Recibo)) {
        Write-Error "no hay nada instalado de $Version-$Destino en $Raiz"
        exit 1
    }
    # Solo se borra lo que está dentro de la carpeta de esta versión y este destino.
    $prefijo = [System.IO.Path]::GetFullPath($Carpeta) + [System.IO.Path]::DirectorySeparatorChar
    foreach ($ruta in (Get-Content -LiteralPath $Recibo)) {
        if (-not $ruta) { continue }
        $completa = [System.IO.Path]::GetFullPath($ruta)
        if ($completa.StartsWith($prefijo, [System.StringComparison]::OrdinalIgnoreCase)) {
            if (Test-Path -LiteralPath $completa) {
                Remove-Item -LiteralPath $completa -Force
            }
        }
        else {
            Write-Warning "el recibo menciona algo fuera de la carpeta y no se toca: $completa"
        }
    }
    Remove-Item -LiteralPath $Recibo -Force
    # Solo se quitan las carpetas si quedan vacías: otra versión al lado se queda.
    $posibles = @(
        (Join-Path $Carpeta 'bin')
        $Carpeta
        (Join-Path $Raiz $Version)
        $Raiz
    )
    foreach ($posible in $posibles) {
        if ((Test-Path -LiteralPath $posible) -and -not (Get-ChildItem -LiteralPath $posible -Force)) {
            Remove-Item -LiteralPath $posible -Force
        }
    }
    Write-Host "desinstalado: $Version-$Destino de $Raiz"
    exit 0
}

$sumas = Join-Path $Aqui 'SHA256SUMS'
if (-not (Test-Path -LiteralPath $sumas)) {
    Write-Error "falta ${sumas}: este paquete no está completo"
    exit 1
}
$lineas = Get-Content -LiteralPath $sumas

# Los dos se comprueban antes de copiar ninguno: o se instala el par entero o no se instala nada.
foreach ($componente in $Componentes) {
    $fichero = Join-Path $Aqui $componente
    if (-not (Test-Path -LiteralPath $fichero)) {
        Write-Error "falta ${componente}: este paquete no está completo"
        exit 1
    }
    $declarado = $null
    foreach ($linea in $lineas) {
        $partes = $linea.Trim() -split '\s+'
        if ($partes.Count -ge 2 -and $partes[$partes.Count - 1] -eq $componente) {
            $declarado = $partes[0].ToLowerInvariant()
        }
    }
    if (-not $declarado) {
        Write-Error "SHA256SUMS no menciona $componente"
        exit 1
    }
    $esperado = $Declarados[$componente]
    if (-not $esperado) {
        Write-Error "el artefacto no declara el sha256 de $componente"
        exit 1
    }
    $real = (Get-FileHash -LiteralPath $fichero -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($real -ne $declarado -or $real -ne $esperado.ToLowerInvariant()) {
        Write-Error "el sha256 de $componente no coincide con el que declara el artefacto: no se instala nada. Esperado $esperado, en SHA256SUMS $declarado, real $real"
        exit 1
    }
}

New-Item -ItemType Directory -Force -Path (Join-Path $Carpeta 'bin') | Out-Null
$instalados = @()
foreach ($componente in $Componentes) {
    $destinoComponente = Get-DestinoComponente $componente
    Copy-Item -LiteralPath (Join-Path $Aqui $componente) -Destination $destinoComponente -Force
    $instalados += $destinoComponente
}
$instalados | Set-Content -LiteralPath $Recibo -Encoding utf8

Write-Host 'Instalado en la carpeta bin de esta versión:'
foreach ($ruta in $instalados) {
    Write-Host "  $ruta"
}
Write-Host 'sha256 comprobados: los dos, contra SHA256SUMS y contra artefacto.json'
Write-Host ''
Write-Host 'Para desinstalarlos enteros: powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Desinstalar'
Write-Host '(no se ha tocado la configuración de ningún cliente y no se ha abierto ninguna ventana)'
Write-Host ''
Write-Host 'El servidor habla MCP por stdio y anuncia {{CUANTAS}} herramientas de solo lectura sobre un Campus'
Write-Host 'sintético: sin sesión, sin credenciales y sin red. La ventana es un programa aparte y solo se abre'
Write-Host 'cuando la lanza una persona. Para conectar el servidor a un cliente hay que declararlo en la'
Write-Host "configuración de ese cliente; el LEEME de $Carpeta explica qué está comprobado y qué no."
