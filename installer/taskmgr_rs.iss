; TaskMgr Rs — Inno Setup 6 Installer Script
#ifndef MyAppVersion
  #define MyAppVersion "1.2.1"
#endif

[Setup]
AppId={{8D7B4A2E-1B3C-4E9F-9E55-2F8A1C7E3D91}
AppName=TaskMgr Rs
AppVersion={#MyAppVersion}
AppPublisher=Leandro P.
AppPublisherURL=https://github.com/leandrop2103/taskmgr_rs
AppSupportURL=https://github.com/leandrop2103/taskmgr_rs/issues
AppUpdatesURL=https://github.com/leandrop2103/taskmgr_rs/releases
DefaultDirName={autopf}\TaskMgrRs
DefaultGroupName=TaskMgr Rs
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=TaskMgrRs-Setup-{#MyAppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Iniciar minimizado com o Windows / Start minimized with Windows"; GroupDescription: "Sistema / System:"; Flags: unchecked

[Files]
Source: "..\dist\taskmgr_rs.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.pt-BR.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\TaskMgr Rs"; Filename: "{app}\taskmgr_rs.exe"
Name: "{autodesktop}\TaskMgr Rs"; Filename: "{app}\taskmgr_rs.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "TaskMgrRs"; ValueData: """{app}\taskmgr_rs.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\taskmgr_rs.exe"; Description: "{cm:LaunchProgram,TaskMgr Rs}"; Flags: nowait postinstall skipifsilent runascurrentuser
