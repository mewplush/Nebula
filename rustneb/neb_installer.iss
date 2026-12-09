; Nebula (rustneb) installer (Inno Setup 6)
; Compile com:  "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" neb_installer.iss
; Pré-requisito: target\release\neb.exe construído (cargo build --release)
; e, opcionalmente, vscode-nebula\nebula-language-1.0.9.vsix empacotado
; e os executaveis dos projetos em projetos\builds\*.exe.

#define MyAppName "Nebula"
#define MyAppVersion "1.1.0"
#define MyAppPublisher "mewplush"
#define MyAppURL "https://github.com/mewplush/Nebula"

[Setup]
AppId={{39CD4145-EC75-4360-924B-62F36E43A214}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
DefaultDirName={autopf}\Nebula
DefaultGroupName={#MyAppName}
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=.
OutputBaseFilename=neb_installer
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#MyAppName}
UsePreviousAppDir=no
ChangesEnvironment=yes
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
english.AddToPath=Add Nebula to PATH (type "neb" in any terminal)
english.InstallExt=Install the VS Code extension (nebula-language)
english.IntegrationGroup=System integration:
brazilianportuguese.AddToPath=Adicionar a Nebula ao PATH (digitar "neb" em qualquer terminal)
brazilianportuguese.InstallExt=Instalar a extensão do VS Code (nebula-language)
brazilianportuguese.IntegrationGroup=Integração com o sistema:

[Tasks]
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:IntegrationGroup}"; Flags: checkedonce
Name: "installext"; Description: "{cm:InstallExt}"; GroupDescription: "{cm:IntegrationGroup}"

[Files]
Source: "target\release\neb.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "stdlib\*.neb"; DestDir: "{app}\stdlib"; Flags: ignoreversion
Source: "nebforge\runprog.neb"; DestDir: "{app}\nebforge"; Flags: ignoreversion
Source: "nebforge\driver.neb"; DestDir: "{app}\nebforge"; Flags: ignoreversion
Source: "nebforge\lsp.neb"; DestDir: "{app}\nebforge"; Flags: ignoreversion
Source: "nebforge\compilador\*.neb"; DestDir: "{app}\nebforge\compilador"; Flags: ignoreversion
Source: "nebforge\nativo\*.neb"; DestDir: "{app}\nebforge\nativo"; Flags: ignoreversion
Source: "nebforge\ferramentas\*.neb"; DestDir: "{app}\nebforge\ferramentas"; Flags: ignoreversion
Source: "vscode-nebula\nebula-language-1.0.9.vsix"; DestDir: "{app}"; Flags: ignoreversion
Source: "projetos\builds\fisica2d.exe"; DestDir: "{app}\projetos"; Flags: ignoreversion
Source: "projetos\builds\pong.exe"; DestDir: "{app}\projetos"; Flags: ignoreversion
Source: "projetos\builds\wordle.exe"; DestDir: "{app}\projetos"; Flags: ignoreversion

[InstallDelete]
Type: files; Name: "{app}\neb-old*.exe"

[Icons]
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{group}\Fisica 2D"; Filename: "{app}\projetos\fisica2d.exe"
Name: "{group}\Pong"; Filename: "{app}\projetos\pong.exe"
Name: "{group}\Wordle"; Filename: "{app}\projetos\wordle.exe"

[Code]
const
  EnvKeyUser = 'Environment';
  EnvKeyMachine = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';

function EnvRoot: Integer;
begin
  if IsAdminInstallMode then
    Result := HKEY_LOCAL_MACHINE
  else
    Result := HKEY_CURRENT_USER;
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then
    Result := EnvKeyMachine
  else
    Result := EnvKeyUser;
end;

function PathHasDir(const Dir: String): Boolean;
var
  Paths: String;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Paths) then
    Result := False
  else
    Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';') > 0;
end;

procedure AddToPath(const Dir: String);
var
  Paths: String;
begin
  if PathHasDir(Dir) then
    Exit;
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Paths) then
    Paths := '';
  if (Paths <> '') and (Copy(Paths, Length(Paths), 1) <> ';') then
    Paths := Paths + ';';
  Paths := Paths + Dir;
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Paths);
end;

procedure RemoveFromPath(const Dir: String);
var
  Paths, Wrapped, Needle: String;
  P: Integer;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Paths) then
    Exit;
  Wrapped := ';' + Paths + ';';
  Needle := ';' + Dir + ';';
  P := Pos(Uppercase(Needle), Uppercase(Wrapped));
  if P = 0 then
    Exit;
  Delete(Wrapped, P, Length(Needle) - 1);
  Paths := Copy(Wrapped, 2, Length(Wrapped) - 2);
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Paths);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('installext') then
  begin
    if Exec(ExpandConstant('{cmd}'), '/C code --install-extension "' + ExpandConstant('{app}\nebula-language-1.0.9.vsix') + '"', '', SW_HIDE, ewWaitUntilTerminated, Code) then
      ;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
