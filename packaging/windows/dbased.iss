; Per-user installer for DBased. Built by scripts/release/package-windows.ps1, which passes
; AppVersion, SourceDir (the staged files) and OutputDir.

[Setup]
; Never change AppId: it is how an upgrade finds the installed version.
AppId={{D0A78E33-9C97-4F0D-AF5C-30E76A2F7DF1}
AppName=DBased
AppVersion={#AppVersion}
AppVerName=DBased {#AppVersion}
AppPublisher=DBased maintainers
AppPublisherURL=https://github.com/caduvarela/dbased
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\DBased
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
LicenseFile={#SourceDir}\LICENSE.txt
SetupIconFile={#SourcePath}\..\..\assets\icon\dbased.ico
UninstallDisplayIcon={app}\dbased.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
OutputDir={#OutputDir}
OutputBaseFilename=dbased-{#AppVersion}-windows-x64-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\DBased"; Filename: "{app}\dbased.exe"
Name: "{autodesktop}\DBased"; Filename: "{app}\dbased.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\dbased.exe"; Description: "{cm:LaunchProgram,DBased}"; Flags: nowait postinstall skipifsilent

; The uninstaller removes only what was installed: connections and settings in %APPDATA%\dbased,
; the text of the tabs in %LOCALAPPDATA%\dbased and passwords in the Credential Manager stay.
