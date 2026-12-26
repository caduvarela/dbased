# Builds the installer and the portable zip from a release exe. Needs Inno Setup 6, jq, and the
# repository root as working directory. The staged files stay in <Output>\stage.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Licenses,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'

$version = cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages[] | select(.name == "dbased-app") | .version'
if ($LASTEXITCODE -ne 0) { throw 'could not read the version from Cargo.toml' }

$dist = (New-Item -ItemType Directory -Force "$Output/dist").FullName
$name = "dbased-$version-windows-x64"
$stage = (New-Item -ItemType Directory -Force "$Output/stage/$name").FullName
Copy-Item $Exe "$stage/dbased.exe"
Copy-Item LICENSE "$stage/LICENSE.txt"
Copy-Item README.md "$stage/README.md"
Copy-Item $Licenses "$stage/THIRD-PARTY-LICENSES.txt"

Compress-Archive -Path $stage -DestinationPath "$dist/$name.zip" -Force

$compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
& $compiler /Qp "/DAppVersion=$version" "/DSourceDir=$stage" "/DOutputDir=$dist" `
    packaging/windows/dbased.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with code $LASTEXITCODE" }
