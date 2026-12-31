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
; An update from the app installs in silence and opens DBased again.
Filename: "{app}\dbased.exe"; Flags: nowait; Check: IsUpdate

[UninstallDelete]
; The version an update replaced, kept to go back with.
Type: filesandordirs; Name: "{app}\previous"

[Code]
// The update from the app (docs/PROJECT.md 33.5): DBased starts this with /SILENT /UPDATE=1 and
// quits.
var
  InstalledExe: String;
  ReopenOnFailure: Boolean;
  Installed: Boolean;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

// A running exe cannot be opened for writing.
function IsFree(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  try
    Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
    Result := True;
  except
    Result := False;
  end;
end;

// Up to 30 seconds, for the DBased that started this to close.
function WaitUntilFree(const Path: String): Boolean;
var
  Attempt: Integer;
begin
  for Attempt := 1 to 60 do
  begin
    Result := IsFree(Path);
    if Result then
      Exit;
    Sleep(500);
  end;
end;

// Text returned here stops the setup before anything is changed.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Previous: String;
begin
  Result := '';
  InstalledExe := ExpandConstant('{app}\dbased.exe');
  if (not IsUpdate) or (not FileExists(InstalledExe)) then
    Exit;
  ReopenOnFailure := True;
  if not WaitUntilFree(InstalledExe) then
  begin
    Result := 'DBased is still running.';
    Exit;
  end;
  Previous := ExpandConstant('{app}\previous');
  if (not ForceDirectories(Previous)) or (not CopyFile(InstalledExe, Previous + '\dbased.exe', False)) then
    Result := 'The running version could not be kept.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

// A failed update opens the version that is there, which then says so.
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if ReopenOnFailure and (not Installed) then
    Exec(InstalledExe, '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

; The uninstaller removes only what was installed: connections and settings in %APPDATA%\dbased,
; the text of the tabs in %LOCALAPPDATA%\dbased and passwords in the Credential Manager stay.
