; Installationsprogramm für Windows (Inno Setup 6.4 oder neuer)
; iscc /DVersion=0.1.0 packaging\windows\pixelflop.iss
#ifndef Version
  #error Bitte /DVersion=... angeben
#endif

[Setup]
AppId={{7E0B6C52-3E0C-4C2B-9C55-6F1B6E2C41A7}
AppName=PixelFlop
AppVersion={#Version}
AppVerName=PixelFlop {#Version}
AppPublisher=jayjojayson
AppPublisherURL=https://github.com/jayjojayson/PixelFlop
AppSupportURL=https://github.com/jayjojayson/PixelFlop/issues
VersionInfoVersion={#Version}
; Ohne Administratorrechte: So laufen auch Updates ohne Rückfrage durch.
PrivilegesRequired=lowest
DefaultDirName={autopf}\PixelFlop
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
SetupIconFile=..\icons\pixelflop.ico
UninstallDisplayIcon={app}\pixelflop.exe
UninstallDisplayName=PixelFlop
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\..\dist
OutputBaseFilename=PixelFlop-{#Version}-windows-x64-setup

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
de.Associate=PixelFlop-Dateien (.pfp, .pf3d, .pfext) mit PixelFlop öffnen
en.Associate=Open PixelFlop files (.pfp, .pf3d, .pfext) with PixelFlop
fr.Associate=Ouvrir les fichiers PixelFlop (.pfp, .pf3d, .pfext) avec PixelFlop
es.Associate=Abrir los archivos de PixelFlop (.pfp, .pf3d, .pfext) con PixelFlop
de.Project=PixelFlop-Projekt
en.Project=PixelFlop Project
fr.Project=Projet PixelFlop
es.Project=Proyecto de PixelFlop
de.RemoveData=Sollen auch die Einstellungen und automatischen Sicherungen von PixelFlop gelöscht werden?%n%nDeine gespeicherten Bilder bleiben in jedem Fall erhalten.
en.RemoveData=Also delete PixelFlop's settings and automatic backups?%n%nYour saved images are kept either way.
fr.RemoveData=Supprimer aussi les réglages et les sauvegardes automatiques de PixelFlop ?%n%nVos images enregistrées sont conservées dans tous les cas.
es.RemoveData=¿Eliminar también los ajustes y las copias automáticas de PixelFlop?%n%nTus imágenes guardadas se conservan en cualquier caso.

[Tasks]
Name: "associate"; Description: "{cm:Associate}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\..\target\x86_64-pc-windows-msvc\release\pixelflop.exe"; DestDir: "{app}"; Flags: ignoreversion
; Für die Kommandozeile und den MCP-Server: Das Fensterprogramm hat unter Windows keine Konsole.
Source: "..\..\target\x86_64-pc-windows-msvc\release\pixelflop-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\dist\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\PixelFlop"; Filename: "{app}\pixelflop.exe"
Name: "{autodesktop}\PixelFlop"; Filename: "{app}\pixelflop.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.pfp"; ValueType: string; ValueData: "PixelFlop.Project"; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.pf3d"; ValueType: string; ValueData: "PixelFlop.Project"; Flags: uninsdeletevalue; Tasks: associate
; Endungen bis 0.3.4
Root: HKA; Subkey: "Software\Classes\.pixelflop"; ValueType: string; ValueData: "PixelFlop.Project"; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.pixelflop3d"; ValueType: string; ValueData: "PixelFlop.Project"; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.pfext"; ValueType: string; ValueData: "PixelFlop.Project"; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\PixelFlop.Project"; ValueType: string; ValueData: "{cm:Project}"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\PixelFlop.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\pixelflop.exe,0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\PixelFlop.Project\shell\open\command"; ValueType: string; ValueData: """{app}\pixelflop.exe"" ""%1"""; Tasks: associate
; „Öffnen mit“ für Bilder, ohne die bisherige Zuordnung zu ändern
Root: HKA; Subkey: "Software\Classes\Applications\pixelflop.exe\shell\open\command"; ValueType: string; ValueData: """{app}\pixelflop.exe"" ""%1"""; Flags: uninsdeletekey

[Run]
Filename: "{app}\pixelflop.exe"; Description: "{cm:LaunchProgram,PixelFlop}"; Flags: nowait postinstall skipifsilent
; Nach einem Update aus der App heraus wieder starten
Filename: "{app}\pixelflop.exe"; Flags: nowait; Check: IsUpdate

[Code]
function OpenProcess(Access: DWORD; Inherit: BOOL; Id: DWORD): THandle; external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(H: THandle; Ms: DWORD): DWORD; external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(H: THandle): BOOL; external 'CloseHandle@kernel32.dll stdcall';

function IsUpdate: Boolean;
begin
  Result := StrToIntDef(ExpandConstant('{param:WAITPID|0}'), 0) > 0;
end;

{ Wartet, bis sich die App nach der Update-Bestätigung selbst beendet hat. }
function InitializeSetup: Boolean;
var
  H: THandle;
begin
  Result := True;
  if IsUpdate then
  begin
    H := OpenProcess($00100000, False, StrToIntDef(ExpandConstant('{param:WAITPID|0}'), 0));
    if H <> 0 then
    begin
      Result := WaitForSingleObject(H, 120000) = 0;
      CloseHandle(H);
    end;
  end;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and not UninstallSilent then
    if MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\PixelFlop'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\PixelFlop'), True, True, True);
    end;
end;
