<#
    Instalador local del paquete nativo del Campus USC — destino {{DESTINO}}.

    Qué hace: comprueba el sha256 de cada binario que viaja en este artefacto, los copia a una carpeta
    privada de tu cuenta y escribe un recibo para poder desinstalarlo entero después.

    Qué no hace, a propósito: no toca la configuración de ningún cliente, no añade nada al PATH, no
    pide permisos de administrador y no descarga nada de la red.

        powershell -ExecutionPolicy Bypass -File .\instalar.ps1
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Raiz C:\ruta
        powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Desinstalar
#>
[CmdletBinding()]
param(
    [string]$Raiz = (Join-Path $env:LOCALAPPDATA 'campus-usc'),
    [switch]$Desinstalar
)

$ErrorActionPreference = 'Stop'

$Paquete = '{{PAQUETE}}'
$Version = '{{VERSION}}'
$Destino = '{{DESTINO}}'
# Los binarios del paquete, en el orden en que viajan, con el sha256 que declara el artefacto.
$Binarios = {{BINARIOS_PS}}

# La raíz, siempre absoluta: con una ruta relativa el recibo guardaría rutas relativas y la
# desinstalación desde otra carpeta no encontraría nada.
$Raiz = [System.IO.Path]::GetFullPath($Raiz)
$Aqui = Split-Path -Parent $MyInvocation.MyCommand.Path
$Carpeta = Join-Path (Join-Path $Raiz $Version) $Destino
$Recibo = Join-Path $Carpeta 'recibo.txt'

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
    foreach ($posible in @($Carpeta, (Join-Path $Raiz $Version), $Raiz)) {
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
$declaradas = @{}
foreach ($linea in (Get-Content -LiteralPath $sumas)) {
    $partes = $linea -split '\s+', 2
    if ($partes.Count -eq 2) {
        $declaradas[$partes[1].Trim()] = $partes[0].Trim().ToLowerInvariant()
    }
}

# Primero se comprueba todo y después se copia algo: un paquete a medias no deja nada instalado.
foreach ($binario in $Binarios) {
    $nombre = $binario.Nombre
    $esperado = $binario.Sha256.ToLowerInvariant()
    $origen = Join-Path $Aqui $nombre
    if (-not (Test-Path -LiteralPath $origen)) {
        Write-Error "falta ${nombre} en el paquete: no se instala nada"
        exit 1
    }
    if (-not $declaradas.ContainsKey($nombre)) {
        Write-Error "SHA256SUMS no menciona ${nombre}: no se instala nada"
        exit 1
    }
    if ($declaradas[$nombre] -ne $esperado) {
        Write-Error "$nombre`: el artefacto dice $esperado y SHA256SUMS $($declaradas[$nombre]): no se instala nada"
        exit 1
    }
    $real = (Get-FileHash -LiteralPath $origen -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($real -ne $esperado) {
        Write-Error "el sha256 de ${nombre} no coincide con el que declara el artefacto: no se instala nada. Esperado $esperado, real $real"
        exit 1
    }
}

New-Item -ItemType Directory -Force -Path $Carpeta | Out-Null
$destinos = @()
foreach ($binario in $Binarios) {
    $origen = Join-Path $Aqui $binario.Nombre
    $destinoBinario = Join-Path $Carpeta $binario.Nombre
    Copy-Item -LiteralPath $origen -Destination $destinoBinario -Force
    $destinos += $destinoBinario
}
Copy-Item -LiteralPath (Join-Path $Aqui 'artefacto.json') -Destination (Join-Path $Carpeta 'artefacto.json') -Force
Copy-Item -LiteralPath (Join-Path $Aqui 'LEEME.md') -Destination (Join-Path $Carpeta 'LEEME.md') -Force
@(
    $destinos
    (Join-Path $Carpeta 'artefacto.json')
    (Join-Path $Carpeta 'LEEME.md')
) | Set-Content -LiteralPath $Recibo -Encoding utf8

Write-Host "Instalado en $Carpeta`:"
foreach ($destinoBinario in $destinos) {
    Write-Host "  $destinoBinario"
}
Write-Host "  $(Join-Path $Carpeta 'artefacto.json')"
Write-Host "  $(Join-Path $Carpeta 'LEEME.md')"
Write-Host "sha256 comprobado de cada binario: sí"
Write-Host ""
Write-Host "Para desinstalarlo entero: powershell -ExecutionPolicy Bypass -File .\instalar.ps1 -Desinstalar"
Write-Host "(no se ha tocado la configuración de ningún cliente)"
Write-Host ""
Write-Host "El servidor habla MCP por stdio y anuncia {{CUANTAS}} herramientas de solo lectura sobre un Campus"
Write-Host "sintético: sin sesión, sin credenciales y sin red. La CLI de fuentes lee páginas guardadas y tampoco"
Write-Host "sale a la red. Para conectarlos a un cliente hay que declararlos en la configuración de ese cliente;"
Write-Host "el LEEME de la carpeta explica qué está comprobado y qué no."
