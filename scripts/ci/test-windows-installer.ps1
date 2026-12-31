# Proves the installer's whole cycle: silent per-user install, start, upgrade, uninstall with the
# settings kept, and an install by an account that is not an administrator. It changes the machine
# (it creates a user), so it runs only on a throwaway CI runner.
param(
    # The dist and stage directories written by scripts/release/package-windows.ps1.
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'this test changes the machine and runs only in CI' }
$Output = (New-Item -ItemType Directory -Force $Output).FullName

$setup = Get-ChildItem "$Package/dist/*-setup.exe" | Select-Object -First 1
if (-not $setup) { throw 'no installer to test' }
$version = $setup.Name -replace '^dbased-(.*)-windows-x64-setup\.exe$', '$1'
$stage = (Get-ChildItem "$Package/stage" -Directory | Select-Object -First 1).FullName

$install = "$env:LOCALAPPDATA\Programs\DBased"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\DBased.lnk"
$keyName = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{D0A78E33-9C97-4F0D-AF5C-30E76A2F7DF1}_is1'
$silent = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'

function Assert([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw "FAILED: $Message" }
    Write-Host "ok: $Message"
}

function Install([string]$Installer, [string]$Log) {
    $arguments = $silent + "/LOG=$Output\$Log"
    $process = Start-Process $Installer -ArgumentList $arguments -Wait -PassThru
    Assert ($process.ExitCode -eq 0) "$(Split-Path $Installer -Leaf) exited with $($process.ExitCode)"
}

# The uninstaller hands over to a copy of itself and returns early, so wait for the result.
function Wait-Removed([string]$Path) {
    for ($i = 0; $i -lt 60 -and (Test-Path $Path); $i++) { Start-Sleep -Seconds 1 }
    Assert (-not (Test-Path $Path)) "$Path was removed"
}

$settings = "$env:APPDATA\dbased"
New-Item -ItemType Directory -Force $settings | Out-Null
Set-Content "$settings\sentinel.txt" 'kept across upgrade and uninstall'
$sentinel = (Get-FileHash "$settings\sentinel.txt").Hash

# An older version to upgrade from: the same files under a lower version number.
$old = "$env:RUNNER_TEMP\old-installer"
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Q '/DAppVersion=0.0.1' "/DSourceDir=$stage" `
    "/DOutputDir=$old" packaging/windows/dbased.iss
Assert ($LASTEXITCODE -eq 0) 'built the older installer'

Install "$old\dbased-0.0.1-windows-x64-setup.exe" 'install-old.log'
Assert (Test-Path "$install\dbased.exe") "installed into $install"
Assert (Test-Path $shortcut) 'Start menu entry created'
Assert ((Get-ItemProperty "HKCU:\$keyName").DisplayVersion -eq '0.0.1') 'registered for the user'
Assert (-not (Test-Path "HKLM:\$keyName")) 'nothing registered machine-wide'

Install $setup.FullName 'upgrade.log'
Assert ((Get-ItemProperty "HKCU:\$keyName").DisplayVersion -eq $version) "upgraded to $version"
foreach ($file in 'dbased.exe', 'LICENSE.txt', 'THIRD-PARTY-LICENSES.txt') {
    Assert (Test-Path "$install\$file") "$file installed"
}

& "$PSScriptRoot\smoke-windows.ps1" "$install\dbased.exe" "$Output\installed"

# A picture of the icon the shell takes from the exe, to be looked at in the artifact.
Add-Type -AssemblyName System.Drawing
[System.Drawing.Icon]::ExtractAssociatedIcon("$install\dbased.exe").ToBitmap().Save("$Output\exe-icon.png")

# The update from the app (docs/PROJECT.md 33.5): the setup as DBased starts it before quitting.
$update = '/SILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/UPDATE=1'
# The text of the tabs lives here and must still be there afterwards.
$session = "$env:LOCALAPPDATA\dbased"
New-Item -ItemType Directory -Force $session | Out-Null
Set-Content "$session\update-sentinel.txt" 'kept across an update'

function Get-Installed { Get-Process dbased -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$install\dbased.exe" } }

function Stop-Installed {
    Get-Installed | Stop-Process -Force
    for ($i = 0; $i -lt 30 -and (Get-Installed); $i++) { Start-Sleep -Seconds 1 }
}

# Waits for the setup alone: `Start-Process -Wait` would also wait for the DBased it opens.
function Invoke-Update([string]$Log) {
    $process = Start-Process $setup.FullName -ArgumentList ($update + "/LOG=$Output\$Log") -PassThru
    $null = $process.Handle
    Assert ($process.WaitForExit(180000)) "the update ($Log) finished"
    return $process.ExitCode
}

Install "$old\dbased-0.0.1-windows-x64-setup.exe" 'reinstall-old.log'

# A DBased that does not close stops the update with nothing changed.
Start-Process "$install\dbased.exe"
Start-Sleep -Seconds 5
Assert ((Invoke-Update 'update-locked.log') -ne 0) 'the update of a running exe failed'
Assert ((Get-ItemProperty "HKCU:\$keyName").DisplayVersion -eq '0.0.1') 'the old version is still installed'
Stop-Installed

Assert ((Invoke-Update 'update.log') -eq 0) 'the update succeeded'
Assert ((Get-ItemProperty "HKCU:\$keyName").DisplayVersion -eq $version) "updated to $version"
Assert (Test-Path "$install\previous\dbased.exe") 'the replaced version was kept'
Start-Sleep -Seconds 5
Assert ([bool](Get-Installed)) 'DBased was opened again'
Stop-Installed
Assert (Test-Path "$session\update-sentinel.txt") 'the session folder survived'

$uninstaller = Start-Process "$install\unins000.exe" -ArgumentList $silent -Wait -PassThru
Assert ($uninstaller.ExitCode -eq 0) "uninstaller exited with $($uninstaller.ExitCode)"
Wait-Removed $install
Wait-Removed $shortcut
Assert (-not (Test-Path "HKCU:\$keyName")) 'uninstall entry removed'
Assert ((Get-FileHash "$settings\sentinel.txt").Hash -eq $sentinel) 'settings survived'

# The runner account is an administrator, so repeat with one that is not.
$user = 'dbased-test'
$password = ConvertTo-SecureString "Aa1!$([guid]::NewGuid().ToString('N').Substring(0, 20))" -AsPlainText -Force
New-LocalUser $user -Password $password | Out-Null
try {
    Add-LocalGroupMember -Group 'Users' -Member $user
    $admins = (Get-LocalGroupMember -Group 'Administrators').Name
    Assert (-not ($admins -like "*\$user")) 'the test user is not an administrator'
    $credential = New-Object pscredential ".\$user", $password
    $shared = (New-Item -ItemType Directory -Force "$env:PUBLIC\dbased-test").FullName
    Copy-Item $setup.FullName "$shared\setup.exe"
    & icacls $shared /grant "${user}:(OI)(CI)M" | Out-Null

    function Invoke-AsUser([string]$File, [string[]]$Arguments) {
        $process = Start-Process $File -ArgumentList $Arguments -Credential $credential `
            -LoadUserProfile -UseNewEnvironment -WorkingDirectory $shared -Wait -PassThru
        Assert ($process.ExitCode -eq 0) "$(Split-Path $File -Leaf) as a normal user exited with $($process.ExitCode)"
    }

    Invoke-AsUser "$shared\setup.exe" ($silent + "/LOG=$shared\install.log")
    Copy-Item "$shared\install.log" "$Output\normal-user-install.log"
    $sid = (Get-LocalUser $user).SID.Value
    $profilePath = (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$sid").ProfileImagePath
    $theirs = "$profilePath\AppData\Local\Programs\DBased"
    Assert (Test-Path "$theirs\dbased.exe") "installed into $theirs"
    Assert (-not (Test-Path "HKLM:\$keyName")) 'still nothing registered machine-wide'
    Invoke-AsUser "$theirs\unins000.exe" $silent
    Wait-Removed "$theirs\dbased.exe"
}
finally {
    Remove-LocalUser $user
}
