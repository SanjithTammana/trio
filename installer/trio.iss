; Trio for Windows: a per-user installer (no administrator rights), built with Inno Setup 6.
;
;   iscc /DAppVersion=0.3.0 /DBinDir=..\target\x86_64-pc-windows-msvc\release /O..\dist installer\trio.iss
;
; It installs trio, trio-start and trio-app into %USERPROFILE%\.trio\bin, the folder `trio setup`
; uses (trio-start and the plugin hooks expect it there), adds that folder to the user PATH, and
; puts Trio in the Start menu. Uninstall removes the programs, the shortcuts and the PATH entry;
; your rooms (each project's .trio folder) and settings in %USERPROFILE%\.trio stay.

#ifndef Arch
  #define Arch "x64compatible"
#endif
#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#ifndef OutputName
  #define OutputName "trio-" + AppVersion + "-windows-x64-setup"
#endif

[Setup]
AppId={{8B1E6C2A-5F3D-4B7A-9C11-2E7D4A6F9B30}
AppName=Trio
AppVersion={#AppVersion}
AppVerName=Trio {#AppVersion}
AppPublisher=Sanjith Tammana
AppPublisherURL=https://github.com/SanjithTammana/trio
AppSupportURL=https://github.com/SanjithTammana/trio/issues
AppUpdatesURL=https://github.com/SanjithTammana/trio/releases
DefaultDirName={%USERPROFILE}\.trio\bin
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
; x64compatible by default; the ARM64 build passes /DArch=arm64.
ArchitecturesAllowed={#Arch}
ArchitecturesInstallIn64BitMode={#Arch}
OutputBaseFilename={#OutputName}
SetupIconFile=trio.ico
UninstallDisplayIcon={app}\trio.ico
UninstallDisplayName=Trio
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; A running room server keeps running: its trio.exe is moved aside (see MoveAside), not closed.
CloseApplications=no
ChangesEnvironment=yes

[Tasks]
Name: "addtopath"; Description: "Add Trio to my PATH (for Claude Code, Codex and terminals)"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#BinDir}\trio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\trio-start.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\trio-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "trio.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Trio"; Filename: "{app}\trio-app.exe"; WorkingDir: "{app}"; IconFilename: "{app}\trio.ico"; Comment: "Group chat for you and your coding agents"
Name: "{autodesktop}\Trio"; Filename: "{app}\trio-app.exe"; WorkingDir: "{app}"; IconFilename: "{app}\trio.ico"; Comment: "Group chat for you and your coding agents"; Tasks: desktopicon

[Run]
Filename: "{app}\trio-app.exe"; WorkingDir: "{app}"; Description: "Open Trio"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Copies moved aside by an upgrade while they were running.
Type: files; Name: "{app}\trio.exe.old-*"
Type: files; Name: "{app}\trio-start.exe.old-*"
Type: files; Name: "{app}\trio-app.exe.old-*"
Type: dirifempty; Name: "{app}\licenses"
Type: dirifempty; Name: "{app}"

[Messages]
ConfirmUninstall=Remove %1? This closes Trio's windows and room servers. Your rooms (the .trio folder in each project) and your settings stay.

[Code]
const
  EnvKey = 'Environment';

function GetTickCount: DWord; external 'GetTickCount@kernel32.dll stdcall';

{ A PATH entry compared the way Windows does: case-insensitive, trailing backslash ignored. }
function SamePathEntry(A, B: string): Boolean;
begin
  A := Lowercase(Trim(A));
  B := Lowercase(Trim(B));
  while (Length(A) > 3) and (A[Length(A)] = '\') do A := Copy(A, 1, Length(A) - 1);
  while (Length(B) > 3) and (B[Length(B)] = '\') do B := Copy(B, 1, Length(B) - 1);
  Result := (A <> '') and (A = B);
end;

{ The raw user PATH (REG_EXPAND_SZ, never expanded here) without entries equal to Dir.
  Found is set when one was there. Other entries are kept byte for byte. }
function PathWithout(Raw, Dir: string; var Found: Boolean): string;
var
  Rest, Entry: string;
  P: Integer;
begin
  Result := '';
  Found := False;
  Rest := Raw;
  while Rest <> '' do
  begin
    P := Pos(';', Rest);
    if P = 0 then
    begin
      Entry := Rest;
      Rest := '';
    end else
    begin
      Entry := Copy(Rest, 1, P - 1);
      Rest := Copy(Rest, P + 1, Length(Rest));
    end;
    if SamePathEntry(Entry, Dir) then
      Found := True
    else if Entry <> '' then
    begin
      if Result <> '' then Result := Result + ';';
      Result := Result + Entry;
    end;
  end;
end;

procedure AddToPath(Dir: string);
var
  Raw, Rest: string;
  Found: Boolean;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Raw) then Raw := '';
  Rest := PathWithout(Raw, Dir, Found);
  if Found then Exit;
  if (Raw <> '') and (Raw[Length(Raw)] <> ';') then Raw := Raw + ';';
  if not RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Raw + Dir) then
    Log('Could not add ' + Dir + ' to the user PATH');
end;

procedure RemoveFromPath(Dir: string);
var
  Raw, Rest: string;
  Found: Boolean;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Raw) then Exit;
  Rest := PathWithout(Raw, Dir, Found);
  if Found and not RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Rest) then
    Log('Could not remove ' + Dir + ' from the user PATH');
end;

{ Windows lets a running program be renamed but not overwritten. A copy in use (a room server
  started at login, an open window) is renamed to <name>.old-<digits>, the name `trio setup`
  sweeps, and keeps running until it exits; the new copy is installed beside it. }
procedure MoveAside(Name: string);
var
  F: string;
begin
  F := ExpandConstant('{app}\') + Name;
  if FileExists(F) and not DeleteFile(F) then
    if not RenameFile(F, F + '.old-' + IntToStr(GetTickCount)) then
      Log('Could not move ' + F + ' aside');
end;

{ Remove copies moved aside earlier; ones still running stay until next time. }
procedure SweepAside(Name: string);
var
  R: TFindRec;
begin
  if FindFirst(ExpandConstant('{app}\') + Name + '.old-*', R) then
  try
    repeat
      DeleteFile(ExpandConstant('{app}\') + R.Name);
    until not FindNext(R);
  finally
    FindClose(R);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    SweepAside('trio.exe');
    SweepAside('trio-start.exe');
    SweepAside('trio-app.exe');
    MoveAside('trio.exe');
    MoveAside('trio-start.exe');
    MoveAside('trio-app.exe');
  end;
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

{ Stop Trio's own processes, those running from this folder only, so their files can go. }
procedure StopTrio();
var
  Code: Integer;
  Dir: string;
begin
  Dir := ExpandConstant('{app}');
  StringChangeEx(Dir, '''', '''''', True);
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process trio,trio-app -ErrorAction SilentlyContinue | ' +
    'Where-Object { $_.Path -and ((Split-Path $_.Path) -eq ''' + Dir + ''') } | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopTrio();
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
