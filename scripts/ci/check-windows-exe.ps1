# Fails unless the release exe is a GUI program that starts on a clean Windows: no console
# window and no imports outside what Windows itself ships.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' |
    Select-Object -First 1
if (-not $dumpbin) { throw 'dumpbin.exe was not found' }

$headers = & $dumpbin /headers $Exe
if (-not ($headers -match 'subsystem \(Windows GUI\)')) {
    throw 'the exe is not a GUI subsystem program: it would open a console window'
}

$imports = & $dumpbin /dependents $Exe |
    ForEach-Object { $_.Trim() } |
    Where-Object { $_ -match '^\S+\.dll$' }
Write-Host "Imports:"
$imports | Sort-Object | ForEach-Object { Write-Host "  $_" }

# @NOTE: these come with the Visual C++ redistributable, which a clean Windows may not have.
$runtime = $imports | Where-Object { $_ -match '^(vcruntime|msvcp|concrt|ucrtbase|api-ms-win-crt)' }
if ($runtime) { throw "the exe needs the C runtime DLLs: $($runtime -join ', ')" }

$info = (Get-Item $Exe).VersionInfo
if ($info.ProductName -ne 'DBased') { throw 'the version resource is missing' }
Write-Host "Version resource: $($info.ProductName) $($info.ProductVersion)"
