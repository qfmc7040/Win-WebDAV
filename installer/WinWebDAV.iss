; WinWebDAV 0.2.0 Inno Setup script (official installer technology by user direction).
; Build with scripts\build-installer.ps1 (ISCC). Production dist build must NOT define SANDBOX_TEST.
; SANDBOX_TEST is a test-only compile variant writing exclusively below SandboxRoot; see INSTALL.md.

#define MyAppName "WinWebDAV"
#define MyAppVersion "0.2.0"
#define MyAppPublisher "qfmc7040"
#define MyAppURL "https://github.com/qfmc7040/Win-webdav"
#define MyAppId "B7E6B4F2-3C1D-4A5E-9F80-2D6C7A1B9E34"
#define WinFspMsiName "winfsp-2.2.26323.msi"
#define WinFspMsiSize 2220032
; 所有载荷的预期 SHA-256（GUI/CLI、官方 WinFsp MSI、许可文本、第三方通知与 INSTALL.md）均由
; scripts\build-installer.ps1 依据 installer\payload-lock.json 与本构建实际校验的产物生成，并通过 --include 注入。
; 本脚本不保存任何哈希字面量或手写默认值；绕过构建脚本直接用 ISCC 编译会在此处失败。
#ifndef PAYLOAD_HASHES_INJECTED
#error Build with scripts\build-installer.ps1: expected payload hashes are generated from installer\payload-lock.json.
#endif

[Setup]
AppId={{{#MyAppId}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
AppCopyright=Copyright (c) 2026 qfmc7040. WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos
VersionInfoVersion=0.2.0.0
VersionInfoTextVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription=WinWebDAV 0.2.0 Setup (bundles unmodified official WinFsp 2.2 MSI)
VersionInfoProductName={#MyAppName}
VersionInfoProductTextVersion={#MyAppVersion}
VersionInfoCopyright=Copyright (c) 2026 qfmc7040; WinFsp Copyright (C) Bill Zissimopoulos
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
AllowNoIcons=yes
SetupIconFile=..\crates\winwebdav-app\resources\winwebdav.ico
UninstallDisplayIcon={app}\WinWebDAV.exe
UninstallDisplayName={#MyAppName} {#MyAppVersion}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
SetupLogging=yes
CloseApplications=yes
RestartApplications=no
RestartIfNeededByRun=no
ChangesAssociations=no
ChangesEnvironment=no
Compression=lzma2/max
SolidCompression=yes
LicenseFile=assets\THIRD-PARTY-NOTICES.txt
#ifdef SANDBOX_TEST
; Test-only variant: never registers an uninstall key, never elevates, writes only under SandboxRoot.
PrivilegesRequired=lowest
OutputDir={#SandboxRoot}\build
OutputBaseFilename=WinWebDAV-Setup-sandbox
CreateUninstallRegKey=no
Uninstallable=yes
UsePreviousAppDir=no
DefaultDirName={#SandboxRoot}\ProgramFiles\WinWebDAV
#else
; Production per-machine installer: default %ProgramFiles%\WinWebDAV, normal UAC, Inno uninstall registration.
PrivilegesRequired=admin
OutputDir=..\dist
OutputBaseFilename=WinWebDAV-Setup
DefaultDirName={autopf}\WinWebDAV
UsePreviousAppDir=yes
#endif

[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Dirs]
; 软件默认数据目录（安装目录下 data）。仅授予该子目录修改权限，不改动程序文件或其他系统目录。
; 普通用户运行时可直接把配置、DPAPI 密文与界面设置写入默认目录；数据目录非空时卸载默认保留。
Name: "{app}\data"; Permissions: users-modify

[Files]
; The original official WinFsp MSI is embedded twice from the same untouched source: dontcopy for runtime hash verification and installation via msiexec, and a retained original copy in {app}.
Source: "..\vendor\winfsp\{#WinFspMsiName}"; DestDir: "{tmp}"; DestName: "{#WinFspMsiName}"; Flags: dontcopy
Source: "..\dist\WinWebDAV.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\winwebdav-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE"; Flags: ignoreversion
Source: "..\vendor\winfsp\LICENSE.txt"; DestDir: "{app}\licenses"; DestName: "WinFsp-LICENSE.txt"; Flags: ignoreversion
Source: "assets\licenses\LGPL-3.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "assets\licenses\GPL-3.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "assets\licenses\MIT.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "assets\licenses\Apache-2.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "assets\licenses\Unicode-3.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "assets\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "assets\INSTALL.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\winfsp\{#WinFspMsiName}"; DestDir: "{app}\vendor\winfsp"; Flags: ignoreversion

[Tasks]
; 默认不勾选；交互安装时由用户在“选择附加任务”页明确选择是否创建桌面快捷方式。
; 静默安装默认不创建；需要时显式传 /TASKS="desktopicon" 或 /MERGETASKS="desktopicon"。
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Icons]
#ifdef SANDBOX_TEST
Name: "{#SandboxRoot}\StartMenu\Programs\WinWebDAV\WinWebDAV"; Filename: "{app}\WinWebDAV.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV — WebDAV 虚拟盘/网络驱动器"
Name: "{#SandboxRoot}\StartMenu\Programs\WinWebDAV\WinWebDAV 命令行"; Filename: "{app}\winwebdav-cli.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV 命令行（WebDAV 挂载/诊断）"
; 测试变体只写到 SandboxRoot 下的 Desktop，不触碰真实桌面。
Name: "{#SandboxRoot}\Desktop\WinWebDAV"; Filename: "{app}\WinWebDAV.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV — WebDAV 虚拟盘/网络驱动器"; Tasks: desktopicon
#else
Name: "{commonprograms}\WinWebDAV\WinWebDAV"; Filename: "{app}\WinWebDAV.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV — WebDAV 虚拟盘/网络驱动器"
Name: "{commonprograms}\WinWebDAV\WinWebDAV 命令行"; Filename: "{app}\winwebdav-cli.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV 命令行（WebDAV 挂载/诊断）"
; 仅当用户勾选 desktopicon 任务时创建；普通启动、不带任何参数。
Name: "{autodesktop}\WinWebDAV"; Filename: "{app}\WinWebDAV.exe"; WorkingDir: "{app}"; Comment: "WinWebDAV — WebDAV 虚拟盘/网络驱动器"; Tasks: desktopicon
#endif

[Run]
; Optional final-page launch, never automatic (unchecked) and skipped in silent mode. No --minimized-to-tray here.
Filename: "{app}\WinWebDAV.exe"; Description: "启动 WinWebDAV"; Flags: nowait postinstall skipifsilent unchecked

[Code]
const
  RunRegSubKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunRegValue = 'WinWebDAV';
  UninstallSoftKey = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall';
  MaxProducts = 63;

var
  GLogPath, GMsiLogPath, GAction, GReason, GChosenVersion, GDetectedList: String;
  GCount: Integer;
  GNames: array[0..MaxProducts] of String;
  GVersions: array[0..MaxProducts] of String;
  GCleanUserData: Boolean;

function GetFileAttributesW(lpFileName: String): DWORD; external 'GetFileAttributesW@kernel32.dll stdcall';
function SetFileAttributesW(lpFileName: String; dwFileAttributes: DWORD): Boolean; external 'SetFileAttributesW@kernel32.dll stdcall';

function BoolStr(B: Boolean): String;
begin
  if B then Result := 'True' else Result := 'False';
end;

function GetTempDir: String;
begin
  Result := GetEnv('TEMP');
  if Result = '' then Result := ExpandConstant('{tmp}');
end;

procedure InitLogPath(IsUninstall: Boolean);
begin
#ifdef SANDBOX_TEST
  if IsUninstall then GLogPath := '{#SandboxRoot}\Logs\uninstall.log'
  else GLogPath := '{#SandboxRoot}\Logs\setup.log';
#else
  if IsUninstall then GLogPath := AddBackslash(GetTempDir) + 'WinWebDAV-Uninstall.log'
  else GLogPath := AddBackslash(GetTempDir) + 'WinWebDAV-Setup.log';
#endif
  ForceDirectories(ExtractFileDir(GLogPath));
end;

procedure WriteLog(const Msg: String);
var
  Line: String;
begin
  Line := GetDateTimeString('yyyy-mm-dd hh:nn:ss', '-', ':') + ' [WinWebDAV] ' + Msg;
  SaveStringToFile(GLogPath, Line + #13#10, True);
  Log(Msg);
end;

function GetParamValue(const Prefix: String): String;
var
  I: Integer;
  P: String;
begin
  Result := '';
  for I := 1 to ParamCount do
  begin
    P := ParamStr(I);
    if CompareText(Copy(P, 1, Length(Prefix)), Prefix) = 0 then
    begin
      Result := Trim(Copy(P, Length(Prefix) + 1, Length(P) - Length(Prefix)));
      Exit;
    end;
  end;
end;

function TrimTrailingSlash(const S: String): String;
begin
  Result := S;
  while (Length(Result) > 0) and ((Result[Length(Result)] = '\') or (Result[Length(Result)] = '/')) do
    Delete(Result, Length(Result), 1);
end;

function ParseVersion(const Text: String; var Major, Minor: Integer): Boolean;
var
  T, Tok: String;
  P, I: Integer;
begin
  Result := False;
  Major := -1;
  Minor := -1;
  T := Trim(Text);
  if T = '' then Exit;
  P := Pos('.', T);
  if P <= 1 then Exit;
  Tok := Copy(T, 1, P - 1);
  for I := 1 to Length(Tok) do
    if (Tok[I] < '0') or (Tok[I] > '9') then Exit;
  Major := StrToIntDef(Tok, -1);
  if Major < 0 then Exit;
  T := Copy(T, P + 1, Length(T) - P);
  P := Pos('.', T);
  if P > 0 then Tok := Copy(T, 1, P - 1) else Tok := T;
  if Tok = '' then Exit;
  for I := 1 to Length(Tok) do
    if (Tok[I] < '0') or (Tok[I] > '9') then Exit;
  Minor := StrToIntDef(Tok, -1);
  if Minor < 0 then Exit;
  Result := True;
end;

procedure RecordProduct(const Name, Ver, Source: String);
var
  I: Integer;
begin
  for I := 0 to GCount - 1 do
    if (GNames[I] = Name) and (GVersions[I] = Ver) then Exit;
  if GCount > MaxProducts then Exit;
  GNames[GCount] := Name;
  GVersions[GCount] := Ver;
  GCount := GCount + 1;
  WriteLog('WinFsp detected: ' + Name + ' ' + Ver + ' @ ' + Source);
end;

procedure ScanUninstallRoot(RootKey: Integer; const RootName, SubKey: String);
var
  Names: TArrayOfString;
  I: Integer;
  DN, DV, Key: String;
begin
  if not RegGetSubkeyNames(RootKey, SubKey, Names) then Exit;
  for I := 0 to GetArrayLength(Names) - 1 do
  begin
    Key := SubKey + '\' + Names[I];
    if RegQueryStringValue(RootKey, Key, 'DisplayName', DN) then
      if Uppercase(Copy(Trim(DN), 1, 6)) = 'WINFSP' then
      begin
        if not RegQueryStringValue(RootKey, Key, 'DisplayVersion', DV) then DV := '';
        RecordProduct(Trim(DN), Trim(DV), RootName + '\' + Key);
      end;
  end;
end;

procedure DetectWinFsp;
var
  I, Major, Minor: Integer;
  HasSuitable, HasNewer, HasUnknown, HasOlder: Boolean;
#ifdef SANDBOX_TEST
  Sim: String;
#endif
begin
  GCount := 0;
  GChosenVersion := '';
  GDetectedList := '';
#ifdef SANDBOX_TEST
  Sim := Lowercase(GetParamValue('/SANDBOX-WINFSP='));
  if Sim <> '' then
  begin
    WriteLog('SANDBOX: using simulated WinFsp detection state /SANDBOX-WINFSP=' + Sim + ' (not a real system state)');
    if Sim = 'older' then RecordProduct('WinFsp 2022 (sandbox simulated older)', '2.1.2', 'sandbox simulation')
    else if (Sim = 'same') or (Sim = 'suitable') then RecordProduct('WinFsp 2026 (sandbox simulated suitable)', '2.2.26323', 'sandbox simulation')
    else if Sim = 'newer' then RecordProduct('WinFsp (sandbox simulated newer)', '3.1.0', 'sandbox simulation')
    else if Sim = 'unknown' then RecordProduct('WinFsp (sandbox simulated unknown)', 'future-preview', 'sandbox simulation')
    else if (Sim <> 'none') and (Sim <> 'absent') then WriteLog('WARNING: unknown simulated WinFsp state ignored');
  end else
  begin
    ScanUninstallRoot(HKLM64, 'HKLM64', UninstallSoftKey);
    ScanUninstallRoot(HKLM32, 'HKLM32', UninstallSoftKey);
    ScanUninstallRoot(HKCU, 'HKCU', UninstallSoftKey);
  end;
#else
  ScanUninstallRoot(HKLM64, 'HKLM64', UninstallSoftKey);
  ScanUninstallRoot(HKLM32, 'HKLM32', UninstallSoftKey);
  ScanUninstallRoot(HKCU, 'HKCU', UninstallSoftKey);
#endif
  HasSuitable := False; HasNewer := False; HasUnknown := False; HasOlder := False;
  for I := 0 to GCount - 1 do
  begin
    if GDetectedList <> '' then GDetectedList := GDetectedList + '; ';
    GDetectedList := GDetectedList + GNames[I] + ' ' + GVersions[I];
    if ParseVersion(GVersions[I], Major, Minor) then
    begin
      if (Major = 2) and (Minor = 2) then
      begin
        HasSuitable := True;
        if GChosenVersion = '' then GChosenVersion := GVersions[I];
      end
      else if (Major > 2) or ((Major = 2) and (Minor > 2)) then HasNewer := True
      else HasOlder := True;
    end else HasUnknown := True;
  end;
  if HasSuitable then
  begin
    GAction := 'skip';
    GReason := '检测到合适版本 WinFsp ' + GChosenVersion + '（2.2.x）；跳过随附 MSI，不重装、不降级、不覆盖。';
  end else if HasNewer then
  begin
    GAction := 'warn_newer';
    GReason := '检测到较新 WinFsp 版本（' + GDetectedList + '，高于 2.2.x），尚未在本组合验证；不降级、不运行随附 MSI/不覆盖，继续安装 WinWebDAV 并警告。';
  end else if HasUnknown then
  begin
    GAction := 'warn_unknown';
    GReason := '检测到无法识别版本的现有 WinFsp（' + GDetectedList + '）；为避免破坏不运行随附 MSI，继续安装 WinWebDAV 并警告未验证。';
  end else if HasOlder then
  begin
    GAction := 'install';
    GReason := '已安装旧版 WinFsp（' + GDetectedList + '，低于 2.2）：将通过正常 Windows Installer 流程安装随附官方 winfsp-2.2.26323.msi。';
  end else
  begin
    GAction := 'install';
    GReason := '未检测到已安装的 WinFsp：将通过正常 Windows Installer 流程安装随附官方 winfsp-2.2.26323.msi。';
  end;
end;

function InitializeSetup: Boolean;
var
  Existing, Requested: String;
begin
  Result := True;
  Existing := '';
  Requested := GetParamValue('/DIR=');
#ifdef SANDBOX_TEST
  ForceDirectories('{#SandboxRoot}');
#endif
  InitLogPath(False);
  WriteLog('===== WinWebDAV Setup {#MyAppVersion} starting (Inno Setup) =====');
  WriteLog('MODE: ' + BoolStr(IsAdminInstallMode) + ' admin install mode; silent=' + BoolStr(WizardSilent) + '; 64-bit=' + BoolStr(Is64BitInstallMode));
#ifndef SANDBOX_TEST
  // Refuse a different /DIR= on upgrade: keep one layout so an existing user Run value never becomes stale.
  if Requested <> '' then
  begin
    if RegQueryStringValue(HKLM64, UninstallSoftKey + '\{#MyAppId}_is1', 'InstallLocation', Existing) or
       RegQueryStringValue(HKLM32, UninstallSoftKey + '\{#MyAppId}_is1', 'InstallLocation', Existing) then
      if Existing <> '' then
        if CompareText(TrimTrailingSlash(Existing), TrimTrailingSlash(Requested)) <> 0 then
        begin
          WriteLog('ERROR: upgrade must keep existing install directory ' + Existing + '; /DIR=' + Requested + ' refused.');
          MsgBox('升级/修复必须保持原安装目录：' + Existing + #13#10'不能改到：' + Requested + #13#10'已有自启值因此不会被改为失效路径。', mbError, MB_OK);
          Result := False;
          Exit;
        end;
  end;
#endif
  WriteLog('UPGRADE CHECK requested=[' + Requested + '] existing=[' + Existing + ']');
  DetectWinFsp;
  WriteLog('WINFSP DECISION action=' + GAction + '; detected=[' + GDetectedList + ']; reason=' + GReason);
  Result := True;
end;

function MsiFailureMessage(Code: Integer): String;
begin
  if Code = 1602 then Result := '用户取消了 WinFsp 安装（1602）；已中止 WinWebDAV 安装。'
  else if Code = 1603 then Result := 'Windows Installer 致命错误（1603）；已中止 WinWebDAV 安装。'
  else if Code = 1618 then Result := '另一个 Windows Installer 安装正在进行（1618）；请稍后重试，已中止。'
  else if Code = 1619 then Result := '无法打开随附 MSI（1619）；已中止。'
  else if Code = 1638 then Result := '系统已有另一版本 WinFsp 产品（1638）；已中止，未覆盖。'
  else if Code = 3010 then Result := 'WinFsp 安装成功但要求重启（3010）；重启要求未满足，已中止 WinWebDAV 安装。请重启后重新运行安装程序。'
  else if Code = 1641 then Result := 'Windows Installer 已请求重启（1641）；WinWebDAV 未安装，请重启后重新运行安装程序。'
  else Result := 'WinFsp MSI 返回非零退出码 ' + IntToStr(Code) + '；已中止 WinWebDAV 安装。';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  MsiPath, Hash, Params, Msg: String;
  Code: Integer;
#ifdef SANDBOX_TEST
  Sim: String;
#else
  OK: Boolean;
#endif
begin
  Result := '';
  WriteLog('PRE-INSTALL action=' + GAction + '; ' + GReason);
  if GAction = 'skip' then
  begin
    WriteLog('WINFSP SKIP: ' + GReason);
    Exit;
  end;
  if (GAction = 'warn_newer') or (GAction = 'warn_unknown') then
  begin
    WriteLog('WINFSP WARNING: ' + GReason);
    if not WizardSilent then
      MsgBox(GReason + #13#10#13#10'安装程序不会降级、覆盖或运行随附 MSI；继续安装 WinWebDAV 应用。', mbInformation, MB_OK);
    Exit;
  end;
  WriteLog('WINFSP INSTALL: ' + GReason);
  ExtractTemporaryFile('{#WinFspMsiName}');
  MsiPath := ExpandConstant('{tmp}\{#WinFspMsiName}');
  if not FileExists(MsiPath) then
  begin
    Result := '无法提取内嵌的官方 WinFsp MSI；安装中止。';
    WriteLog('ERROR: extracted MSI missing: ' + MsiPath);
    Exit;
  end;
  Hash := Lowercase(GetSHA256OfFile(MsiPath));
  WriteLog('MSI EXTRACT OK: ' + MsiPath + ' sha256=' + Hash + ' expected={#WinFspMsiSha256} size={#WinFspMsiSize}');
  if Hash <> Lowercase('{#WinFspMsiSha256}') then
  begin
    Result := '随附官方 WinFsp MSI 的 SHA-256 与冻结原件不符；安装中止，绝不修补或重打包原件。';
    WriteLog('ERROR: ' + Result + ' actual=' + Hash);
    Exit;
  end;
  GMsiLogPath := ExtractFileDir(GLogPath) + '\winfsp-msi.log';
  if WizardSilent then Params := '/qn' else Params := '/qb';
  Params := '/i "' + MsiPath + '" ' + Params + ' /norestart /l*v "' + GMsiLogPath + '"';
  WriteLog('MSI COMMAND: "' + ExpandConstant('{sys}\msiexec.exe') + '" ' + Params);
#ifdef SANDBOX_TEST
  Sim := GetParamValue('/SANDBOX-MSI-RESULT=');
  if Sim = '' then Sim := '0';
  Code := StrToIntDef(Sim, 1603);
  WriteLog('SANDBOX: real msiexec is NOT executed; simulated exit code=' + IntToStr(Code) + ' (not proof of a real WinFsp installation).');
#else
  if WizardSilent then
    OK := Exec(ExpandConstant('{sys}\msiexec.exe'), Params, '', 0, ewWaitUntilTerminated, Code)
  else
    OK := Exec(ExpandConstant('{sys}\msiexec.exe'), Params, '', 1, ewWaitUntilTerminated, Code);
  if not OK then
  begin
    Result := '无法启动 msiexec.exe 安装 WinFsp；已中止 WinWebDAV 安装。';
    WriteLog('ERROR: ' + Result);
    Exit;
  end;
  WriteLog('msiexec exit code=' + IntToStr(Code) + '; MSI log=' + GMsiLogPath);
#endif
  if Code <> 0 then
  begin
    Msg := MsiFailureMessage(Code);
    WriteLog('WINFSP MSI FAILED: ' + Msg);
    Result := Msg;
    Exit;
  end;
  WriteLog('WINFSP MSI SUCCESS (code 0).');
#ifndef SANDBOX_TEST
  Sleep(500);
  DetectWinFsp;
  if GAction <> 'skip' then
  begin
    Result := 'msiexec 返回成功，但随后只读检测未发现 2.2.x WinFsp；已中止 WinWebDAV 应用安装。';
    WriteLog('ERROR: ' + Result + ' post-state action=' + GAction);
    Exit;
  end;
  WriteLog('WINFSP POST-INSTALL VERIFIED: ' + GReason);
#else
  WriteLog('SANDBOX: simulated WinFsp MSI success; continuing with sandbox application install.');
#endif
end;

function ShaMatches(const Path, Expected: String): Boolean;
var
  H: String;
begin
  Result := False;
  if not FileExists(Path) then
  begin
    WriteLog('VERIFY missing file: ' + Path);
    Exit;
  end;
  H := Lowercase(GetSHA256OfFile(Path));
  Result := H = Lowercase(Expected);
  if Result then WriteLog('PAYLOAD VERIFIED ' + Path + ' sha256=' + H)
  else WriteLog('VERIFY MISMATCH ' + Path + ' sha256=' + H + ' expected=' + Expected);
end;

function VerifyInstalledPayload: Boolean;
var
  App: String;
begin
  App := ExpandConstant('{app}');
  Result := True;
  if not ShaMatches(App + '\WinWebDAV.exe', '{#AppExeSha256}') then Result := False;
  if not ShaMatches(App + '\winwebdav-cli.exe', '{#CliExeSha256}') then Result := False;
  if not ShaMatches(App + '\vendor\winfsp\{#WinFspMsiName}', '{#WinFspMsiSha256}') then Result := False;
  if not ShaMatches(App + '\LICENSE', '{#ProjectLicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\WinFsp-LICENSE.txt', '{#WinFspLicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\LGPL-3.0.txt', '{#Lgpl30LicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\GPL-3.0.txt', '{#Gpl30LicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\MIT.txt', '{#MitLicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\Apache-2.0.txt', '{#Apache20LicenseSha256}') then Result := False;
  if not ShaMatches(App + '\licenses\Unicode-3.0.txt', '{#Unicode30LicenseSha256}') then Result := False;
  if not ShaMatches(App + '\THIRD-PARTY-NOTICES.txt', '{#ThirdPartyNoticesSha256}') then Result := False;
  if not ShaMatches(App + '\INSTALL.md', '{#InstallGuideSha256}') then Result := False;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  RunVal: String;
begin
  if CurStep = ssPostInstall then
  begin
    WriteLog('POST-INSTALL verifying every installed payload against embedded expected SHA-256 values...');
    if not VerifyInstalledPayload then
    begin
      WriteLog('ERROR: post-install payload verification failed.');
      RaiseException('WinWebDAV 安装后哈希校验失败；安装未成功，请查看日志 ' + GLogPath);
    end;
    WriteLog('INSTALL FILES VERIFIED: all payloads match embedded expected SHA-256 values.');
    WriteLog('AUTOSTART: installer never writes HKCU\...\Run\WinWebDAV.');
#ifdef SANDBOX_TEST
    RunVal := '';
    WriteLog('AUTOSTART: sandbox variant neither reads nor writes real HKCU Run; sandbox value length=' + IntToStr(Length(RunVal)));
#else
    if RegQueryStringValue(HKCU, RunRegSubKey, RunRegValue, RunVal) then
      WriteLog('AUTOSTART: existing user Run\WinWebDAV left untouched by installer.')
    else
      WriteLog('AUTOSTART: Run\WinWebDAV absent (kept absent).');
#endif
    WriteLog('RESULT: SUCCESS action=INSTALL code=0');
  end;
end;

function IsRunValueOurs(const Data, ExpectedExe: String): Boolean;
var
  T, Exe: String;
  P: Integer;
begin
  Result := False;
  T := Trim(Data);
  if T = '' then Exit;
  if T[1] = '"' then
  begin
    T := Copy(T, 2, Length(T) - 1);
    P := Pos('"', T);
    if P <= 0 then Exit;
    Exe := Copy(T, 1, P - 1);
  end
  else
  begin
    P := Pos(' ', T);
    if P > 0 then Exe := Copy(T, 1, P - 1) else Exe := T;
  end;
  Result := CompareText(TrimTrailingSlash(Exe), TrimTrailingSlash(ExpectedExe)) = 0;
end;

procedure CleanCurrentUserRunValue;
var
  Data, Expected: String;
#ifdef SANDBOX_TEST
  RunFile: String;
  RunData: AnsiString;
#endif
begin
  Expected := ExpandConstant('{app}\WinWebDAV.exe');
#ifdef SANDBOX_TEST
  RunFile := '{#SandboxRoot}\SandboxHKCU-Run-WinWebDAV.txt';
  if FileExists(RunFile) and LoadStringFromFile(RunFile, RunData) then
  begin
    Data := RunData;
    if IsRunValueOurs(Data, Expected) then
    begin
      DeleteFile(RunFile);
      WriteLog('RUN sandbox: removed sandbox Run value pointing to installed exe.');
    end else
      WriteLog('RUN sandbox: value points elsewhere; preserved.');
  end else
    WriteLog('RUN sandbox: value absent; nothing to clean.');
#else
  if RegQueryStringValue(HKCU, RunRegSubKey, RunRegValue, Data) then
  begin
    if IsRunValueOurs(Data, Expected) then
    begin
      if RegDeleteValue(HKCU, RunRegSubKey, RunRegValue) then
        WriteLog('RUN removed current-user Run\WinWebDAV (pointed to installed exe).')
      else
        WriteLog('ERROR: failed to delete current-user Run\WinWebDAV.');
    end else
      WriteLog('RUN current-user Run\WinWebDAV points elsewhere or other format; preserved.');
  end else
    WriteLog('RUN current-user Run\WinWebDAV absent; nothing to clean.');
#endif
end;

function IsReparse(const Path: String): Boolean;
var
  Attr: DWORD;
begin
  Attr := GetFileAttributesW(Path);
  Result := (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0);
end;

procedure DeleteOwnedFile(const Path: String; var Removed: Integer; var CleanOK: Boolean);
var
  Attr: DWORD;
begin
  if not FileExists(Path) then Exit;
  Attr := GetFileAttributesW(Path);
  if (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0) then
  begin
    WriteLog('USERDATA skip reparse point (not followed/deleted): ' + Path);
    CleanOK := False;
    Exit;
  end;
  if (Attr <> $FFFFFFFF) and ((Attr and $1) <> 0) then SetFileAttributesW(Path, Attr and (not $1));
  if DeleteFile(Path) then
  begin
    Removed := Removed + 1;
    WriteLog('USERDATA removed app-owned file: ' + Path);
  end else
  begin
    CleanOK := False;
    WriteLog('ERROR: USERDATA delete failed: ' + Path);
  end;
end;

procedure DeleteOwnedPattern(const Dir, Pattern: String; var Removed: Integer; var CleanOK: Boolean);
var
  FindRec: TFindRec;
  Full: String;
begin
  if not FindFirst(AddBackslash(Dir) + Pattern, FindRec) then Exit;
  try
    repeat
      if ((FindRec.Attributes and $10) = 0) and ((FindRec.Attributes and $400) = 0) then
      begin
        Full := AddBackslash(Dir) + FindRec.Name;
        if DeleteFile(Full) then
        begin
          Removed := Removed + 1;
          WriteLog('USERDATA removed app-owned temp file: ' + Full);
        end else
        begin
          CleanOK := False;
          WriteLog('ERROR: USERDATA temp delete failed: ' + Full);
        end;
      end;
    until not FindNext(FindRec);
  finally
    FindClose(FindRec);
  end;
end;

function CleanDataDir(const Dir: String): Boolean;
var
  Secrets: String;
  Removed: Integer;
  CleanOK: Boolean;
  FindRec: TFindRec;
  Full: String;
begin
  Removed := 0;
  CleanOK := True;
  if not DirExists(Dir) then
  begin
    WriteLog('USERDATA directory absent; nothing to clean: ' + Dir);
    Result := True;
    Exit;
  end;
  if IsReparse(Dir) then
  begin
    WriteLog('ERROR: USERDATA root is a reparse point; refuse to follow or delete: ' + Dir);
    Result := False;
    Exit;
  end;
  WriteLog('USERDATA explicit cleanup requested; scope=' + Dir);
  DeleteOwnedFile(Dir + '\config.json', Removed, CleanOK);
  DeleteOwnedFile(Dir + '\mounts.json', Removed, CleanOK);
  DeleteOwnedFile(Dir + '\ui.json', Removed, CleanOK);
  DeleteOwnedFile(Dir + '\storage.json', Removed, CleanOK);
  DeleteOwnedPattern(Dir, '.config.json.*.tmp', Removed, CleanOK);
  DeleteOwnedPattern(Dir, '.mounts.json.*.tmp', Removed, CleanOK);
  DeleteOwnedPattern(Dir, '.ui.json.tmp-*', Removed, CleanOK);
  DeleteOwnedPattern(Dir, '.storage.json.*.tmp', Removed, CleanOK);
  Secrets := Dir + '\secrets';
  if DirExists(Secrets) then
  begin
    if IsReparse(Secrets) then
    begin
      WriteLog('ERROR: USERDATA secrets is a reparse point; skipped without following/deleting: ' + Secrets);
      CleanOK := False;
    end else
    begin
      if FindFirst(AddBackslash(Secrets) + '*.dpapi', FindRec) then
      begin
        try
          repeat
            if ((FindRec.Attributes and $10) = 0) and ((FindRec.Attributes and $400) = 0) then
            begin
              Full := AddBackslash(Secrets) + FindRec.Name;
              if DeleteFile(Full) then
              begin
                Removed := Removed + 1;
                WriteLog('USERDATA removed app-owned secret file: ' + Full);
              end else
              begin
                CleanOK := False;
                WriteLog('ERROR: USERDATA secret delete failed: ' + Full);
              end;
            end;
          until not FindNext(FindRec);
        finally
          FindClose(FindRec);
        end;
      end;
      if not RemoveDir(Secrets) then WriteLog('USERDATA secrets dir retained (contains unknown entries or not empty).');
    end;
  end;
  if RemoveDir(Dir) then WriteLog('USERDATA empty data directory removed.')
  else WriteLog('USERDATA data directory retained (contains unknown entries or not empty).');
  if CleanOK then WriteLog('USERDATA CLEAN OK removed=' + IntToStr(Removed))
  else WriteLog('USERDATA CLEAN INCOMPLETE removed=' + IntToStr(Removed) + ' (see errors above)');
  Result := CleanOK;
end;

function CleanOwnedUserData: Boolean;
var
  LegacyDir, DefaultDir: String;
  LegacyOK, DefaultOK: Boolean;
begin
#ifdef SANDBOX_TEST
  LegacyDir := '{#SandboxRoot}\UserProfile\AppData\Roaming\WinWebDAV';
#else
  LegacyDir := ExpandConstant('{userappdata}\WinWebDAV');
#endif
  DefaultDir := ExpandConstant('{app}\data');
  // 白名单清理仅针对旧版 APPDATA 目录（含定位文件）与安装目录默认 data；
  // 不解析 storage.json 指向的自定义目录，避免显式清理参数被利用删除任意路径。
  LegacyOK := CleanDataDir(LegacyDir);
  DefaultOK := CleanDataDir(DefaultDir);
  Result := LegacyOK and DefaultOK;
end;

function InitializeUninstall: Boolean;
begin
  InitLogPath(True);
  GCleanUserData := False;
  if CompareText(GetParamValue('/CLEANUSERDATA='), '1') = 0 then GCleanUserData := True
  else if CompareText(GetParamValue('/CLEANUSERDATA='), 'true') = 0 then GCleanUserData := True
  else if CompareText(GetParamValue('/CLEANUSERDATA='), '0') = 0 then GCleanUserData := False
  else if CompareText(GetParamValue('/CLEANUSERDATA='), 'false') = 0 then GCleanUserData := False;
  WriteLog('===== WinWebDAV {#MyAppVersion} uninstaller starting =====');
  WriteLog('UNINSTALL: CLEANUSERDATA=' + BoolStr(GCleanUserData) + '; silent=' + BoolStr(UninstallSilent));
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    WriteLog('UNINSTALL: removing app files/shortcuts/uninstall entry via Inno Setup; never removes shared WinFsp.');
    CleanCurrentUserRunValue;
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    if GCleanUserData then
    begin
      if not CleanOwnedUserData then
      begin
        if not UninstallSilent then MsgBox('部分用户数据未能清理；详情见日志：' + GLogPath, mbError, MB_OK);
      end;
    end
    else
      WriteLog('USERDATA default: preserved (no explicit /CLEANUSERDATA=1).');
    WriteLog('WINFSP KEEP: shared WinFsp was not uninstalled by WinWebDAV (no msiexec /x, no WinFsp files/services/registration touched).');
    WriteLog('RESULT: UNINSTALL completed (Inno owns app removal; WinFsp preserved).');
  end;
end;
