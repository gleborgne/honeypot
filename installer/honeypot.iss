; Windows installer of HoneyPot (Inno Setup 6). Built by scripts\build-installer.ps1, which passes:
;   /DAppVersion=0.1.0  /DAppExe=<honeypot-desktop.exe>  /DCliExe=<honeypot.exe>
;   /DListenerDir=<folder of honeypot-listener.exe and of its two libraries>
;
; Installs for the current user only: no administrator rights. The data folder
; (%LOCALAPPDATA%\HoneyPot) and the root folder of the user are never touched, even on uninstall.

#ifndef AppVersion
  #error Run scripts\build-installer.ps1 rather than this file directly.
#endif

[Setup]
; Never change AppId: it is how a new version finds and replaces the old one.
AppId={{7C2B6F0E-5B0D-4C55-9C1E-3E0F6A1D9B47}
AppName=HoneyPot
AppVersion={#AppVersion}
AppVerName=HoneyPot {#AppVersion}
AppPublisher=HoneyPot
AppPublisherURL=https://github.com/gleborgne/honeypot
AppUpdatesURL=https://github.com/gleborgne/honeypot/releases
VersionInfoVersion={#VersionNumbers}
PrivilegesRequired=lowest
DefaultDirName={autopf}\HoneyPot
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; Held by the app while it runs (src\crates\honeypot-desktop\src\identity.rs): agents may be at
; work, so the person quits the app, the installer never kills it.
AppMutex=HoneyPot.Desktop.Running
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes
SetupIconFile=..\src\crates\honeypot-desktop\assets\logo\honeypot.ico
UninstallDisplayIcon={app}\honeypot-desktop.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename=HoneyPot-{#AppVersion}-windows-x64-setup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
en.AddToPath=Add the "honeypot" command to the terminal (PATH)
fr.AddToPath=Ajouter la commande « honeypot » au terminal (PATH)

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "path"; Description: "{cm:AddToPath}"; Flags: unchecked

[Files]
; The app looks for honeypot.exe (the service) and honeypot-listener.exe (the dictation) in its own folder.
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "honeypot-desktop.exe"; Flags: ignoreversion
Source: "{#CliExe}"; DestDir: "{app}"; DestName: "honeypot.exe"; Flags: ignoreversion
Source: "{#ListenerDir}\honeypot-listener.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ListenerDir}\sherpa-onnx-c-api.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#ListenerDir}\onnxruntime.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; This shortcut makes the toasts show as "HoneyPot": the app looks for it by this very name.
Name: "{userprograms}\HoneyPot"; Filename: "{app}\honeypot-desktop.exe"; WorkingDir: "{app}"; AppUserModelID: "HoneyPot.Desktop"
Name: "{userdesktop}\HoneyPot"; Filename: "{app}\honeypot-desktop.exe"; WorkingDir: "{app}"; AppUserModelID: "HoneyPot.Desktop"; Tasks: desktopicon

[Registry]
; "Start with my session" is a choice made in the app (src\crates\honeypot-desktop\src\autostart.rs):
; the installer writes nothing, the uninstaller removes it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "HoneyPot"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"; ValueType: none; ValueName: "HoneyPot"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\honeypot-desktop.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,HoneyPot}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvironmentKey = 'Environment';

{ The user PATH without the folder of the app. The other entries keep their text and order. }
function WithoutApp(const Path: String): String;
var
  Rest, Entry: String;
  Cut: Integer;
begin
  Result := '';
  Rest := Path;
  while Rest <> '' do
  begin
    Cut := Pos(';', Rest);
    if Cut = 0 then
      Cut := Length(Rest) + 1;
    Entry := Copy(Rest, 1, Cut - 1);
    Delete(Rest, 1, Cut);
    if (Entry <> '') and
       (CompareText(RemoveBackslashUnlessRoot(Entry), ExpandConstant('{app}')) <> 0) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Entry;
    end;
  end;
end;

procedure SetInPath(const Wanted: Boolean);
var
  Before, After: String;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Before) then
  begin
    { A value that exists but does not read must not be replaced. }
    if RegValueExists(HKCU, EnvironmentKey, 'Path') then
      Exit;
    Before := '';
  end;
  After := Before;
  if Wanted then
  begin
    After := WithoutApp(Before);
    if After <> '' then
      After := After + ';';
    After := After + ExpandConstant('{app}');
  end
  else if Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Before)) > 0 then
    After := WithoutApp(Before);
  if After <> Before then
    RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', After);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetInPath(WizardIsTaskSelected('path'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    SetInPath(False);
end;
