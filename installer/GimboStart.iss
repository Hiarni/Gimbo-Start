; Gimbo Start Setup (Inno Setup 6)
;   iscc /DAppVersion=X.Y.Z /DSourceDir=..\dist\GimboStart-X.Y.Z installer\GimboStart.iss
; For the user's own account, without administrator rights, into %LOCALAPPDATA%\Programs: the app
; updates itself there. AppId never changes (updates, uninstall).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\GimboStart-" + AppVersion
#endif
#define AppName "Gimbo Start"
#define AppExe "GimboStart.exe"
#define RepoUrl "https://github.com/Hiarni/Gimbo-Start"
#if Pos("-", AppVersion) > 0
  #define NumVersion Copy(AppVersion, 1, Pos("-", AppVersion) - 1)
#else
  #define NumVersion AppVersion
#endif

[Setup]
AppId={{B7C41E52-90D3-4F6A-8E1B-3A5D72C9F014}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Hiarni
AppPublisherURL=https://github.com/Hiarni
AppSupportURL={#RepoUrl}/issues
AppUpdatesURL={#RepoUrl}/releases
AppCopyright=Copyright (c) 2026 Hiarni
VersionInfoVersion={#NumVersion}
VersionInfoProductVersion={#NumVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
VersionInfoCompany=Hiarni
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
WizardStyle=modern
WizardImageFile=installerWizard.bmp
WizardSmallImageFile=installerWizardSmall.bmp
SetupIconFile=..\assets\GimboStart.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=Gimbo-Start-Setup-v{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
LZMANumBlockThreads=4
CloseApplications=no
RestartApplications=no
ShowLanguageDialog=auto
LanguageDetectionMethod=uilanguage

[Languages]
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
de.Autostart=Mit Windows starten
en.Autostart=Start with Windows
de.Settings=Einstellungen und Anheftungen ebenfalls löschen?
de.StillRunning=Gimbo Start läuft noch und lässt sich nicht beenden. Bitte beende es und starte das Setup erneut.
en.StillRunning=Gimbo Start is still running and does not end. Please quit it and run the setup again.
en.Settings=Delete settings and pins as well?

[Tasks]
; preselected: a start menu that is missing after signing in helps nobody
Name: "autostart"; Description: "{cm:Autostart}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; a silent update starts it again only if it was running
Filename: "{app}\{#AppExe}"; Parameters: "--autostart"; Flags: nowait; Check: StartAgain

[Registry]
; the same entry as the switch in the app
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "GimboStart"; ValueData: """{app}\{#AppExe}"" --autostart"; Tasks: autostart; Check: AutostartAsked
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "GimboStart"; Flags: deletevalue; Tasks: not autostart; Check: AutostartAsked
; (removed in ForgetUs: a portable copy may have taken it over)

[UninstallRun]
; the task that starts it right after signing in
Filename: "{app}\{#AppExe}"; Parameters: "--forget-autostart"; RunOnceId: "Autostart"

[UninstallDelete]
; made by the app itself when it updates
Type: files; Name: "{app}\{#AppExe}.old"
Type: files; Name: "{app}\{#AppExe}.*.old"
Type: files; Name: "{app}\{#AppExe}.new"
Type: filesandordirs; Name: "{localappdata}\GimboStart\update"
Type: dirifempty; Name: "{localappdata}\GimboStart"

[Code]
const
  { the second one: started with Windows, it still waits for the drive of its settings }
  Running = 'Local\GimboStart,Local\GimboStart-Wait';

var
  Known, Shown, WasRunning: Boolean;

function InitializeSetup(): Boolean;
begin
  Known := RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B7C41E52-90D3-4F6A-8E1B-3A5D72C9F014}_is1');
  Result := True;
end;

{ When updating, the switch in the app counts, not the tick of the first installation }
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpSelectTasks) or WizardSilent or Shown then
    Exit;
  Shown := True;
  if not Known then
    Exit;
  if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'GimboStart') then
    WizardSelectTasks('autostart')
  else
    WizardSelectTasks('!autostart');
end;

{ A silent update asked nobody: autostart stays as it is }
function AutostartAsked(): Boolean;
begin
  Result := not (Known and WizardSilent);
end;

function StartAgain(): Boolean;
begin
  Result := WizardSilent and WasRunning;
end;

{ Asks the running copy to end, so the taskbar gets Windows' own button back, and waits until its
  file is free }
function EndApp(): Boolean;
var
  Code, I: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\{#AppExe}');
  Result := True;
  WasRunning := CheckForMutexes(Running);
  if not WasRunning then
    Exit;
  { A portable copy runs from elsewhere: the new program tells it to end }
  if not FileExists(Exe) then
  begin
    if IsUninstaller then
      Exit;
    ExtractTemporaryFile('{#AppExe}');
    Exe := ExpandConstant('{tmp}\{#AppExe}');
  end;
  Exec(Exe, '--quit --setup', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 50 do
  begin
    if not CheckForMutexes(Running) then
      Break;
    Sleep(100);
  end;
  Sleep(300);
  Result := not CheckForMutexes(Running);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not EndApp() then
    Result := CustomMessage('StillRunning');
end;

{ The start with Windows and "Pin to Gimbo Start" in the Explorer, as far as they lead to this copy }
function Ours(Key, Name: String): Boolean;
var
  S: String;
begin
  Result := RegQueryStringValue(HKCU, Key, Name, S) and (Pos(Lowercase(ExpandConstant('"{app}\{#AppExe}"')), Lowercase(S)) = 1);
end;

procedure ForgetUs();
var
  Run, Shell: String;
begin
  Run := 'Software\Microsoft\Windows\CurrentVersion\Run';
  if Ours(Run, 'GimboStart') then
    RegDeleteValue(HKCU, Run, 'GimboStart');
  Shell := 'Software\Classes\AllFilesystemObjects\shell\GimboStart.Pin';
  if Ours(Shell + '\command', '') then
    RegDeleteKeyIncludingSubkeys(HKCU, Shell);
  Shell := 'Software\Classes\Drive\shell\GimboStart.Pin';
  if Ours(Shell + '\command', '') then
    RegDeleteKeyIncludingSubkeys(HKCU, Shell);
end;

{ What is left then belongs to another copy. The list of an older setup removes it all the same: put back after that }
var
  Others: array[0..8] of String;

function OtherKey(I: Integer): String;
begin
  Result := 'Software\Microsoft\Windows\CurrentVersion\Run';
  if I > 0 then
    Result := 'Software\Classes\AllFilesystemObjects\shell\GimboStart.Pin';
  if I > 4 then
    Result := 'Software\Classes\Drive\shell\GimboStart.Pin';
  if (I = 4) or (I = 8) then
    Result := Result + '\command';
end;

function OtherName(I: Integer): String;
begin
  Result := '';
  if I = 0 then
    Result := 'GimboStart';
  if (I = 1) or (I = 5) then
    Result := 'MUIVerb';
  if (I = 2) or (I = 6) then
    Result := 'Icon';
  if (I = 3) or (I = 7) then
    Result := 'MultiSelectModel';
end;

procedure KeepOthers(Back: Boolean);
var
  I: Integer;
  S: String;
begin
  for I := 0 to 8 do
    if not Back then
    begin
      S := '';
      if not RegQueryStringValue(HKCU, OtherKey(I), OtherName(I), S) then
        S := '';
      Others[I] := S;
    end
    else if (Others[I] <> '') and not RegQueryStringValue(HKCU, OtherKey(I), OtherName(I), S) then
      RegWriteStringValue(HKCU, OtherKey(I), OtherName(I), Others[I]);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Dir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    EndApp();
    ForgetUs();
    KeepOthers(False);
  end;
  if CurUninstallStep <> usPostUninstall then
    Exit;
  KeepOthers(True);
  Dir := ExpandConstant('{userappdata}\GimboStart');
  if DirExists(Dir) and not UninstallSilent then
    if MsgBox(CustomMessage('Settings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Dir, True, True, True);
end;
