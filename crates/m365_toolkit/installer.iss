; Inno Setup script for the Hema M365 Toolkit (standalone supporter app).
; 1. build.cmd build --release           (in the repo root)
; 2. "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" crates\m365_toolkit\installer.iss
; Output: installer\hema_m365_toolkit-Setup-<version>.exe

#define AppName "Hema M365 Toolkit"
#define AppExeName "hema_m365_toolkit.exe"
#define AppVersion "0.1.0"
#define AppId "{{5D2A7E19-6C4B-4F83-9B1E-2A8C5F0D3E71}"

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Hema
DefaultDirName={autopf}\Hema M365 Toolkit
DefaultGroupName={#AppName}
; Per-user install into %LOCALAPPDATA%\Programs -> no admin/UAC needed.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\installer
OutputBaseFilename=hema_m365_toolkit-Setup-{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; release.cmd defines SIGN when a certificate is configured (see sign.cmd).
#ifdef SIGN
SignTool=hema
SignedUninstaller=yes
#endif
UninstallDisplayIcon={app}\{#AppExeName}
CloseApplications=yes
ShowLanguageDialog=yes
LanguageDetectionMethod=none

[Languages]
Name: "german";  MessagesFile: "compiler:Languages\German.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "french";  MessagesFile: "compiler:Languages\French.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\target\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}";                       Filename: "{app}\{#AppExeName}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}";                 Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
