#ifndef AppVersion
  #define AppVersion "0.3.2"
#endif

#define WindowsPowerShell "{sys}\WindowsPowerShell\v1.0\powershell.exe"

[Setup]
AppId={{309C4F10-3B78-4825-A974-EC4F7514B817}
AppName=FeatherCam
AppVersion={#AppVersion}
VersionInfoDescription=FeatherCam Setup
VersionInfoTextVersion={#AppVersion}
AppPublisher=mikaelaldy
AppPublisherURL=https://github.com/mikaelaldy/FeatherCam
AppSupportURL=https://github.com/mikaelaldy/FeatherCam/issues
DefaultDirName={autopf}\FeatherCam
DefaultGroupName=FeatherCam
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
SetupIconFile=..\assets\logo\feathercam.ico
UninstallDisplayIcon={app}\feathercam.exe
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=FeatherCam-Setup-x64
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=feathercam.exe
RestartApplications=no
SetupLogging=yes
UninstallLogging=yes

[Files]
Source: "..\desktop\target\release\feathercam.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\driver\install.ps1"; DestDir: "{app}\driver"; Flags: ignoreversion
Source: "..\driver\uninstall.ps1"; DestDir: "{app}\driver"; Flags: ignoreversion
Source: "..\driver\README.md"; DestDir: "{app}\driver"; Flags: ignoreversion
Source: "..\driver\UnityCapture-LICENSE.txt"; DestDir: "{app}\driver"; Flags: ignoreversion
Source: "..\driver\bin\UnityCaptureFilter64.dll"; DestDir: "{app}\driver\bin"; Flags: ignoreversion
Source: "..\docs\GETTING-STARTED.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: "registerdriver"; Description: "Register FeatherCam virtual webcam driver (recommended)"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Icons]
Name: "{autoprograms}\FeatherCam"; Filename: "{app}\feathercam.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\FeatherCam"; Filename: "{app}\feathercam.exe"; WorkingDir: "{app}"; Tasks: desktopicon

Name: "{autoprograms}\Uninstall FeatherCam"; Filename: "{uninstallexe}"

[Run]
Filename: "{#WindowsPowerShell}"; Parameters: "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ""{app}\driver\install.ps1"" -Quiet -Offline"; Tasks: registerdriver; Flags: 64bit runhidden waituntilterminated logoutput; StatusMsg: "Registering FeatherCam virtual webcam driver..."; AfterInstall: VerifyDriverRegistration
Filename: "{app}\feathercam.exe"; WorkingDir: "{app}"; Description: "Launch FeatherCam"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{#WindowsPowerShell}"; Parameters: "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File ""{app}\driver\uninstall.ps1"" -Quiet"; RunOnceId: "UnregisterFeatherCamDriver"; Flags: 64bit runhidden waituntilterminated logoutput

[Code]
var
  DriverRegistrationFailed: Boolean;

function IsDriverClassRegistered(const ClassId: String): Boolean;
var
  ServerPath: String;
begin
  Result := RegQueryStringValue(HKLM64, 'SOFTWARE\Classes\CLSID\' + ClassId + '\InprocServer32', '', ServerPath)
    and (CompareText(ServerPath, ExpandConstant('{app}\driver\bin\UnityCaptureFilter64.dll')) = 0);
end;

procedure VerifyDriverRegistration;
var
  MessageText: String;
begin
  { Inno Setup logs [Run] exit codes and continues, so verify the registration. }
  DriverRegistrationFailed := not (IsDriverClassRegistered('{5C2CD55C-92AD-4999-8666-912BD3E70010}')
    and IsDriverClassRegistered('{5C2CD55C-92AD-4999-8666-912BD3E70011}'));
  if DriverRegistrationFailed then
  begin
    MessageText := 'FeatherCam was installed, but Setup could not register the virtual webcam. ' +
      'Open FeatherCam and click Install driver to retry.';
    Log(MessageText);
    SuppressibleMsgBox(MessageText, mbError, MB_OK, IDOK);
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if DriverRegistrationFailed then
    Result := 10;
end;
