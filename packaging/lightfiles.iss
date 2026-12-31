; Build with ISCC /DPayload=<directory with the tested Windows binaries> /O<output> lightfiles.iss
#ifndef Payload
#error Supply the prepared Payload directory
#endif
#define BuildVersion GetVersionNumbersString(Payload + "\rustyfiles.exe")
[Setup]
AppId=Kazbo.LightFiles
AppName=LightFiles
AppPublisher=Kazbo
AppVersion={#BuildVersion}
AppVerName=LightFiles {#BuildVersion}
VersionInfoVersion={#BuildVersion}
VersionInfoProductName=LightFiles
DefaultDirName={localappdata}\Programs\LightFiles
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName=LightFiles
UninstallDisplayIcon={app}\rustyfiles.exe
SetupIconFile=..\crates\rf-app\assets\rustyfiles.ico
OutputBaseFilename=LightFiles-Setup-x64
Compression=lzma2/fast
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
ChangesAssociations=yes
UsePreviousAppDir=no

[Files]
Source: "{#Payload}\rustyfiles.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\directlook.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\rustyfiles_dialog.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\rustyfiles-shellguard.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\rustyfiles-elevated.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Payload}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\LightFiles"; Filename: "{app}\rustyfiles.exe"; WorkingDir: "{app}"; Comment: "LightFiles"; IconFilename: "{sys}\explorer.exe"

[Code]
// Remove only integrations that still point into this install. Preserve user profiles and add-ons.
function PointsHere(const Key, Name: String): Boolean;
var
  Value: String;
begin
  Result := RegQueryStringValue(HKCU, Key, Name, Value) and
    (Pos(Lowercase(ExpandConstant('{app}\rustyfiles.exe')), Lowercase(Value)) > 0);
end;

procedure ClearVerb(const Verb: String);
var
  Key: String;
begin
  Key := 'Software\Classes\' + Verb + '\command';
  if PointsHere(Key, '') then begin
    RegDeleteValue(HKCU, Key, '');
    RegDeleteValue(HKCU, Key, 'DelegateExecute');
    RegDeleteKeyIfEmpty(HKCU, Key);
    RegDeleteKeyIfEmpty(HKCU, 'Software\Classes\' + Verb);
  end;
end;

procedure ClearPicker(const ClassID: String);
var
  Key, Dll: String;
  Exe: AnsiString;
begin
  Key := 'Software\Classes\CLSID\' + ClassID + '\InprocServer32';
  if RegQueryStringValue(HKCU, Key, '', Dll) and
    (CompareText(ExtractFileName(Dll), 'rustyfiles_dialog.dll') = 0) and
    LoadStringFromFile(ExtractFilePath(Dll) + 'rustyfiles-exe.txt', Exe) and
    (CompareText(Trim(UTF8Decode(Exe)), ExpandConstant('{app}\rustyfiles.exe')) = 0) then begin
    RegDeleteValue(HKCU, Key, '');
    RegDeleteValue(HKCU, Key, 'ThreadingModel');
    RegDeleteKeyIfEmpty(HKCU, Key);
    RegDeleteKeyIfEmpty(HKCU, 'Software\Classes\CLSID\' + ClassID);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Exts: TArrayOfString;
  I: Integer;
  Key, Owner: String;
begin
  if CurUninstallStep <> usUninstall then exit;
  ClearVerb('Folder\shell\open');
  ClearVerb('Folder\shell\explore');
  ClearVerb('CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow');
  ClearVerb('CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\shell\open');
  ClearVerb('CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\shell\open');
  ClearPicker('{DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}');
  ClearPicker('{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}');
  Key := 'Software\Microsoft\Windows\CurrentVersion\Run';
  if PointsHere(Key, 'rustyfiles') then RegDeleteValue(HKCU, Key, 'rustyfiles');
  if PointsHere('Software\Classes\rustyfiles.Archive\shell\open\command', '') then begin
    Exts := StringSplit('zip,7z,rar,tar,tgz,txz,tzst,tbz2,tbz,gz,bz2,xz,zst', [','], stExcludeEmpty);
    for I := 0 to GetArrayLength(Exts) - 1 do
      RegDeleteValue(HKCU, 'Software\Classes\.' + Exts[I] + '\OpenWithProgids', 'rustyfiles.Archive');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\rustyfiles.Archive');
    if RegQueryStringValue(HKCU, 'Software\RegisteredApplications', 'rustyfiles', Owner) and
      (CompareText(Owner, 'Software\rustyfiles\Capabilities') = 0) then begin
      RegDeleteValue(HKCU, 'Software\RegisteredApplications', 'rustyfiles');
      RegDeleteKeyIncludingSubkeys(HKCU, 'Software\rustyfiles\Capabilities');
    end;
  end;
end;
