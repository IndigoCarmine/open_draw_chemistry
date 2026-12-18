; Inno Setup script -- builds the Windows installer.
;
; Build locally with:
;   iscc installer\windows.iss
; Override the version at build time (this is what CI does):
;   iscc /DMyAppVersion=1.2.3 installer\windows.iss
;
; Installs the folder scripts/stage-windows.sh lays out (target\stage\windows: the
; executable and the app-local Visual C++ runtime), so run `cargo build --release` and
; `bash scripts/stage-windows.sh` first. Override the folder with /DStageDir=... Output lands
; in dist\.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#define MyAppName "Open DrawChemistry"
#define MyAppPublisher "IndigoCarmine"
#define MyAppURL "https://github.com/IndigoCarmine/open_draw_chemistry"
#define MyAppExeName "open_draw_chemistry.exe"

#ifndef StageDir
  #define StageDir "..\target\stage\windows"
#endif

; "x64compatible" (native x64 + ARM64 running x64 code) is preferred, but it only
; exists on Inno Setup 6.3+; older compilers error on it, so fall back to "x64".
#if Ver >= EncodeVer(6,3,0)
  #define ArchId "x64compatible"
#else
  #define ArchId "x64"
#endif

[Setup]
; A stable AppId is what makes upgrades replace the previous install instead of
; stacking up alongside it. Generate your own GUID and then never change it.
AppId={{6F4D1816-8E52-4698-955B-A19E832D150F}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
; Lets the user pick a per-user install (no admin rights needed) or machine-wide.
PrivilegesRequiredOverridesAllowed=dialog commandline
OutputDir=..\dist
OutputBaseFilename=open-draw-chemistry-{#MyAppVersion}-windows-x64-setup
SetupIconFile=..\resources\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed={#ArchId}
ArchitecturesInstallIn64BitMode={#ArchId}
; The .odchem association ([Registry] below): Explorer is told to pick it up (and to drop it at
; uninstall).
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
; Checked by default: .odchem is the app's own format, which nothing else opens. ChemDraw's .cdx
; and .cdxml are deliberately not associated, so that ChemDraw keeps them.
Name: "associate"; Description: "{cm:AssocFileExtension,{#MyAppName},.odchem}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; The staged app (scripts/stage-windows.sh), the same files as the portable zip: the executable
; and msvcp140, vcruntime140 and vcruntime140_1.dll, the Visual C++ runtime deployed app-local,
; so that neither a clean machine nor a per-user (non-admin) install needs vc_redist.x64.exe;
; and LICENSE and THIRD-PARTY-LICENSES.txt, the notices the licenses require to go with the app.
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\resources\icon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Versions up to the OpenBabel removal installed OpenBabel's DLLs, .obf plugins and data
; directory beside the executable; an upgrade over such an install removes them.
Type: files; Name: "{app}\openbabel-3.dll"
Type: files; Name: "{app}\inchi.dll"
Type: files; Name: "{app}\*.obf"
Type: filesandordirs; Name: "{app}\data"

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\icon.ico"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[Run]
; The OLE server for ChemDraw objects in Word/PowerPoint (per user, HKCU\Software\Classes):
; registers this app's class, and points ChemDraw's class here only when ChemDraw is absent.
Filename: "{app}\{#MyAppExeName}"; Parameters: "--register-ole"; StatusMsg: "Registering the OLE server..."; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Removes exactly what --register-ole wrote. `runasoriginaluser` is valid only in [Run] (and
; ExecAsOriginalUser is not supported at uninstall time; see
; https://jrsoftware.org/ishelp/topic_runsection.htm), so this runs as the uninstaller's user,
; who after an install elevated with another administrator account is not the user [Run]
; registered. --unregister-ole therefore also removes the registration of every other logged-on
; user whose server is this executable, and each start of the app removes a registration whose
; executable is gone (see src/ole_server/register.rs).
Filename: "{app}\{#MyAppExeName}"; Parameters: "--unregister-ole"; Flags: runhidden waituntilterminated; RunOnceId: "UnregisterOle"

[Registry]
; .odchem, the app's own document (a ZIP; see src/io/package.rs), opens here on a double-click:
; the app opens every file named on its command line. HKA is HKLM for a machine-wide install and
; HKCU for a per-user one, so both work and the uninstaller removes what its install wrote.
;
; The ProgID is OpenDrawChemistry.Package, not the OLE server's OpenDrawChemistry.Document:
; --register-ole writes that one's default value and --unregister-ole deletes it whole, which
; would take the association with it.
Root: HKA; Subkey: "Software\Classes\.odchem"; ValueType: string; ValueName: ""; ValueData: "OpenDrawChemistry.Package"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.odchem\OpenWithProgids"; ValueType: string; ValueName: "OpenDrawChemistry.Package"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: associate
Root: HKA; Subkey: "Software\Classes\OpenDrawChemistry.Package"; ValueType: string; ValueName: ""; ValueData: "{#MyAppName} document"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\OpenDrawChemistry.Package\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\OpenDrawChemistry.Package\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: associate
; The app in Explorer's "Open with" list for .odchem.
Root: HKA; Subkey: "Software\Classes\Applications\{#MyAppExeName}"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Applications\{#MyAppExeName}\SupportedTypes"; ValueType: string; ValueName: ".odchem"; ValueData: ""; Tasks: associate
