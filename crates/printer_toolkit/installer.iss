; Inno Setup script for the Hema Drucker-Toolkit (standalone supporter app).
; 1. build.cmd build --release           (in the repo root)
; 2. "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" crates\printer_toolkit\installer.iss
; Output: installer\hema_printer_toolkit-Setup-<version>.exe

#define AppName "Hema Drucker-Toolkit"
#define AppExeName "hema_printer_toolkit.exe"
#define AppVersion "0.1.0"
#define AppId "{{7F3C1A85-2D9E-4B64-A8F0-5C1D9E6B3A24}"

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Hema
DefaultDirName={autopf}\Hema Drucker-Toolkit
DefaultGroupName={#AppName}
; Per-user install into %LOCALAPPDATA%\Programs -> no admin/UAC needed.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\installer
OutputBaseFilename=hema_printer_toolkit-Setup-{#AppVersion}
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
