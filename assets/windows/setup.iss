; The installer. `cargo xtask package` compiles it with Inno Setup and passes these in:
;   Version, Source (folder with the files to install), Output (folder), Name (of the result)

#define App "ConjureRGB"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
; Never change this: it is how Windows recognizes an earlier version.
AppId={{1D0C2C1B-7E0B-4C57-9E0B-6C1F5B6A9D42}
AppName={#App}
AppVersion={#Version}
AppPublisher={#App} contributors
AppPublisherURL=https://github.com/Aspenini/ConjureRGB
AppSupportURL=https://github.com/Aspenini/ConjureRGB/issues
VersionInfoVersion={#Version}
; For the current user only, in %LOCALAPPDATA%\Programs. That needs no administrator rights, and
; neither does anything the programs do.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#App}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
; An open window is closed through Windows' Restart Manager. The engine is asked to quit below, so
; that it leaves the lights as chosen.
CloseApplications=yes
RestartApplications=no
SetupIconFile=..\icons\conjure.ico
UninstallDisplayIcon={app}\ConjureRGB.exe
UninstallDisplayName={#App}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Output}
OutputBaseFilename={#Name}

[Tasks]
Name: desktop; Description: "Put a shortcut on the desktop"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion
; Also needed before anything is installed, to ask a running engine to quit.
Source: "{#Source}\conjure.exe"; Flags: dontcopy

[Icons]
Name: "{autoprograms}\{#App}"; Filename: "{app}\ConjureRGB.exe"
Name: "{autodesktop}\{#App}"; Filename: "{app}\ConjureRGB.exe"; Tasks: desktop

[Run]
Filename: "{app}\ConjureRGB.exe"; Description: "Open {#App}"; Flags: postinstall nowait skipifsilent
; The window started this to update itself, and closed.
Filename: "{app}\ConjureRGB.exe"; Flags: nowait; Check: IsUpdate

[Code]
// The engine may have been started from another folder, such as an unpacked portable copy. It is
// stopped all the same, as only one can run.
function StopEngine(Conjure: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(Conjure, 'stop', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  ExtractTemporaryFile('conjure.exe');
  if not StopEngine(ExpandConstant('{tmp}\conjure.exe')) then
    Result := 'ConjureRGB is running and did not quit. Quit it from its icon in the ' +
      'notification area, then try again.';
end;

function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

// An instance with a folder of its own is not the one that starts at sign-in.
function IsIsolated: Boolean;
begin
  Result := GetEnv('CONJURE_HOME') <> '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Command: String;
begin
  // "Start when you sign in" may still point at the folder it was used from before.
  if (CurStep = ssPostInstall) and not IsIsolated and
     RegQueryStringValue(HKCU, '{#RunKey}', '{#App}', Command) then
    RegWriteStringValue(HKCU, '{#RunKey}', '{#App}',
      '"' + ExpandConstant('{app}\conjured.exe') + '"');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  StopEngine(ExpandConstant('{app}\conjure.exe'));
  if RegQueryStringValue(HKCU, '{#RunKey}', '{#App}', Command) and
     (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0) then
    RegDeleteValue(HKCU, '{#RunKey}', '{#App}');
end;
