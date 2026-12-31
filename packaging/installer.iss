; Per-user installer, without administrator rights. build.ps1 -Installer passes the defines.
#define App "TinyToys"
#define Url "https://github.com/natra19/TinyToys"

[Setup]
; never change the id: Windows and later installers find the installed copy by it
AppId={{6C122A8C-8C0D-4646-8514-76253F012161}
AppName={#App}
AppVersion={#Version}
AppVerName={#App} {#Version}
AppPublisher=NaTra19
AppPublisherURL={#Url}
AppSupportURL={#Url}/issues
AppUpdatesURL={#Url}/releases
VersionInfoVersion={#Version}
DefaultDirName={autopf}\{#App}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
CloseApplications=force
RestartApplications=no
SetupIconFile=..\apps\tinytoys\ui\logo\TinyToys.ico
UninstallDisplayIcon={app}\tinytoys.exe
WizardStyle=modern dynamic
SolidCompression=yes
OutputDir={#OutDir}
OutputBaseFilename=TinyToys_{#Version}_x64_setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[InstallDelete]
; the name holds a version, so an update would leave the old one behind
Type: files; Name: "{app}\PresentMon-*"

[Files]
Source: "{#Layout}\tinytoys.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Layout}\PresentMon-*"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Layout}\*.txt"; DestDir: "{app}"; Excludes: "PresentMon-*"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#App}"; Filename: "{app}\tinytoys.exe"
Name: "{autodesktop}\{#App}"; Filename: "{app}\tinytoys.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\tinytoys.exe"; Description: "{cm:LaunchProgram,{#App}}"; Flags: nowait postinstall skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function RmStartSession(var Session: DWORD; Flags: DWORD; Key: String): DWORD;
  external 'RmStartSession@rstrtmgr.dll stdcall';
function RmRegisterResources(Session, Files: DWORD; var FileName: String;
  Apps, AppList, Services, ServiceList: DWORD): DWORD;
  external 'RmRegisterResources@rstrtmgr.dll stdcall';
function RmShutdown(Session, Flags, Callback: DWORD): DWORD;
  external 'RmShutdown@rstrtmgr.dll stdcall';
function RmEndSession(Session: DWORD): DWORD;
  external 'RmEndSession@rstrtmgr.dll stdcall';

{ Setup closes a running copy by itself, the uninstaller does not. Only this copy is closed. }
procedure CloseRunningCopy(Exe: String);
var
  Session: DWORD;
begin
  if RmStartSession(Session, 0, StringOfChar(#0, 33)) <> 0 then Exit;
  if RmRegisterResources(Session, 1, Exe, 0, 0, 0, 0) = 0 then
    RmShutdown(Session, 1, 0);
  RmEndSession(Session);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Exe, Command: String;
begin
  if Step <> usUninstall then Exit;
  Exe := ExpandConstant('{app}\tinytoys.exe');
  CloseRunningCopy(Exe);
  { "Start with Windows" is written by the app; another copy may own the entry }
  if RegQueryStringValue(HKCU, RunKey, 'TinyToys', Command) and
     (Pos(Lowercase(Exe), Lowercase(Command)) > 0) then
    RegDeleteValue(HKCU, RunKey, 'TinyToys');
end;
