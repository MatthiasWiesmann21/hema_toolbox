; Inno Setup script for the Hema Toolbox (launcher + bundled tools).
; 1. build.cmd build --release
; 2. stage_bundle.cmd
; 3. "%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer.iss
; Output: installer\hema_toolbox-Setup-<version>.exe

#define AppName "Hema Toolbox"
#define AppExeName "hema_toolbox.exe"
#define AppVersion "0.1.0"
#define AppId "{{C2B501F1-30BE-499A-B2EB-05CF92F1EA36}"

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Hema
DefaultDirName={autopf}\Hema Toolbox
DefaultGroupName={#AppName}
; Per-user install into %LOCALAPPDATA%\Programs -> no admin/UAC needed.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=installer
OutputBaseFilename=hema_toolbox-Setup-{#AppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; release.cmd defines SIGN when a certificate is configured (see sign.cmd).
#ifdef SIGN
SignTool=hema
SignedUninstaller=yes
#endif
UninstallDisplayIcon={app}\{#AppExeName}
; Running tools are detected via their exe files and closed/restarted.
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
Source: "staging\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "staging\tools\*";       DestDir: "{app}\tools"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "staging\installers\*";  DestDir: "{app}\installers"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\{#AppName}";                       Filename: "{app}\{#AppExeName}"
Name: "{group}\{cm:UninstallProgram,{#AppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}";                 Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
