# WinWebDAV 0.2.0 安装与使用说明（Inno Setup）

本文件随 WinWebDAV 安装包发布并安装到安装目录。正式安装器由 **Inno Setup 7**（本发布使用 7.2.0-preview-1 的 ISCC.exe）从仓库 `installer\WinWebDAV.iss` 编译为 `dist\WinWebDAV-Setup.exe`。`scripts\build-installer.ps1` 先按 `installer\payload-lock.json` 校验全部输入载荷的 SHA-256，再调用 ISCC；构建不联网、不下载工具。

## 1. 交付物、签名与冻结哈希

- 正式交付：`dist\WinWebDAV-Setup.exe`（单文件 Inno Setup，约 4.5 MB，LZMA2 压缩）；同时保留 `dist\WinWebDAV.exe` 与 `dist\winwebdav-cli.exe`。`winwebdav-vdisk.exe` 是开发自测工具，不进入安装包。
- 系统：Windows 10 / 11 x64。安装 WinFsp 或写 Program Files、HKLM 卸载项、公共开始菜单或桌面快捷方式时由 Inno Setup 管理员清单触发正常 UAC；不绕过 UAC、SmartScreen 或 Windows Installer 安全提示。应用运行时仍不提权、不写 HKLM/Program Files。
- **签名现状**：仓库无发行代码签名证书，安装器与两个应用 exe 未做 Authenticode 签名，Windows 可能显示“未知发布者”；请先核对发布记录 SHA-256，不要绕过安全提示。随附的官方 WinFsp MSI 保留其官方签名与全部原始字节。

安装包 [Files] 内嵌（编译前由构建脚本按 payload-lock 校验 SHA-256/大小；运行时提取后再校验）：

| 载荷 | 大小（字节） | SHA-256 |
| --- | ---: | --- |
| `WinWebDAV.exe`（四页主题 GUI；关于页含完整许可/第三方声明） | 3,103,232 | `a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039` |
| `winwebdav-cli.exe`（`--version`/`--help` 含完整 WinFsp 版权句 + 链接与许可层级声明） | 2,791,424 | `f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716` |
| `winfsp-2.2.26323.msi`（官方原件） | 2,220,032 | `36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19` |
| 根 `LICENSE`（WinWebDAV 自身源码的 MIT 许可原文） | 1,086 | `a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436` |
| `vendor\winfsp\LICENSE.txt` | 36,658 | `68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879` |
| `licenses\LGPL-3.0.txt` | 7,652 | `97628afebc60f026f5c2b25d7491c46a5c4ee61f693e7cfa07fbd2c03605979b` |
| `licenses\MIT.txt` / `Apache-2.0.txt` / `Unicode-3.0.txt` / `GPL-3.0.txt` | 见锁定文件 | 见 `installer\payload-lock.json` |
| `THIRD-PARTY-NOTICES.txt` | 25,510 | `da2273c998635ebed7bd878579e606bfb72424350f70863abfde104304871fa9` |
| `INSTALL.md`（本文件） | 见锁定文件 | 见 `installer\payload-lock.json`；最终 Setup 哈希见 `docs\verification-v2.md` 与 t8 报告 |

官方 WinFsp MSI 在 `[Files]` 中以同一未修改源文件出现两次：一次 `dontcopy` 仅在 `{tmp}` 临时提取用于哈希校验与正常 msiexec 安装；一次正常安装到 `{app}\vendor\winfsp\` 供校验/修复。Inno 仅做无损压缩存储，提取后逐字节还原，不重打包、不改名内容、不打补丁、不重新签名。

## 2. 安装布局

默认按机器安装到 `%ProgramFiles%\WinWebDAV`（Inno `{autopf}\WinWebDAV`）。安装后：

```
%ProgramFiles%\WinWebDAV\
  WinWebDAV.exe                          图形界面主程序（0.2.0）
  winwebdav-cli.exe                      命令行程序（0.2.0）
  unins000.exe / unins000.dat            Inno Setup 生成的标准卸载程序与数据
  LICENSE                                WinWebDAV 自身源码的 MIT 许可原文（与仓库根 LICENSE 逐字节相同）
  THIRD-PARTY-NOTICES.txt                本项目、WinFsp、winfsp/winfsp-sys LGPL 与 Rust 依赖声明
  INSTALL.md                             本说明
  licenses\
    WinFsp-LICENSE.txt                   官方 WinFsp GPLv3 + FLOSS 例外原文（未改）
    LGPL-3.0.txt                         GNU LGPL v3 全文
    GPL-3.0.txt                          GNU GPL v3 全文（LGPLv3 援引；亦含于 WinFsp 许可原文）
    MIT.txt / Apache-2.0.txt / Unicode-3.0.txt   Rust 依赖适用的标准许可全文
  vendor\winfsp\
    winfsp-2.2.26323.msi                 未经修改的官方 WinFsp 2.2 安装器原件（供校验/修复）
```

### 快捷方式与可选启动

公共开始菜单始终创建 `WinWebDAV` 文件夹（`{commonprograms}\WinWebDAV`）：`WinWebDAV` → `WinWebDAV.exe` 无参数正常主窗口；`WinWebDAV 命令行` → `winwebdav-cli.exe` 正常打开控制台。

桌面快捷方式为可选，由用户在安装时确认：交互安装的“选择附加任务”页提供默认**不勾选**的“创建桌面快捷方式”，只有勾选后才创建 `{autodesktop}\WinWebDAV.lnk`，目标为 `{app}\WinWebDAV.exe`，不带参数；不勾选则不创建。静默安装默认同样不创建，需要时显式传入 `/TASKS="desktopicon"` 或 `/MERGETASKS="desktopicon"`。

所有快捷方式参数为空，绝不放 `--minimized-to-tray`。完成页有默认**不勾选**的“启动 WinWebDAV”可选启动（静默跳过）。卸载自动删除 Inno 创建的两个开始菜单快捷方式以及（若创建过）桌面快捷方式；开始菜单文件夹含其他文件时保留。

## 3. 交互安装与升级

1. 运行 `WinWebDAV-Setup.exe`；Inno 标准管理员清单请求 UAC，可取消且不写内容。
2. 许可页显示 `THIRD-PARTY-NOTICES.txt`（首部含 WinFsp 完整版权句/仓库链接/GPLv3+FLOSS 例外/winfsp 与 winfsp-sys LGPL-3.0 及源码说明）；中文消息来自 Inno 自带 `ChineseSimplified.isl`。“选择附加任务”页可确认是否创建桌面快捷方式，默认不勾选。
3. `InitializeSetup` 只读检测 WinFsp 并写日志；`PrepareToInstall` 在复制应用文件**之前**安装/跳过 WinFsp（`4）。MSI 失败/取消/要求重启即中止整个安装并返回非零，不复制应用文件、不显示成功。
4. 安装后 `CurStepChanged(ssPostInstall)` 用 SHA-256 逐个复核已安装载荷，不符报错。Inno 自动创建/更新同 AppId 卸载项与 `unins000.exe`。
5. **升级**：Inno 以固定 AppId 识别旧版并按 `UsePreviousAppDir=yes` 保持同一目录；脚本在 `InitializeSetup` 拒绝 `/DIR=` 指向不同目录，因此不会静默留下失效的自启路径；拒绝降级。应用文件由 Inno 更新，不删改 `%APPDATA%\WinWebDAV`；安装器不写/不改/不重新启用 `HKCU\...\Run\WinWebDAV`；不自动转换旧映射、不新增自启。升级失败由 Inno 报错，不显示成功；用户数据保留。
6. **运行中应用**：Inno 配置 `CloseApplications=yes`、`RestartApplications=no`，使用 Windows Restart Manager 标准文件占用流程请求/提示正在使用安装文件的程序正常关闭；正常关闭 GUI 会安全卸载本实例虚拟盘，不重启应用、不使用绕过提示的自定义强杀。静默升级/卸载前建议先正常退出 GUI 与前台 CLI。

## 4. WinFsp 检测与安装（随附官方 MSI）

`InitializeSetup` 只读枚举 HKLM64、HKLM32、HKCU 的 `SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` 子键（`RegGetSubkeyNames` + DisplayName 以 `WinFsp` 开头 + `DisplayVersion`，去重）。本机实测命中 `HKLM\SOFTWARE\WOW6432Node\...\Uninstall\{6C5B526B-1884-4388-B46B-5349A211BDD4}`：`WinFsp 2026`、`2.2.26323`、Publisher `Navimatics LLC`；自定义目录 `E:\WinFsp` 与 `WinFsp.Launcher` 服务保持原样。检测只读，不改其他产品。

| 检测结果 | 动作 |
| --- | --- |
| 已装 2.2.x（本机 2.2.26323） | **跳过**：不提取执行 MSI、不重装、不降级、不覆盖、不触碰现有 WinFsp 目录/服务；日志记录版本与跳过原因，继续安装应用。 |
| 高于 2.2（如 3.x） | 不降级、不覆盖、不运行随附 MSI；交互提示 + 日志警告“较新版本尚未在本组合验证”，静默只记日志；继续安装应用。 |
| 版本无法识别 | 不覆盖、警告未验证并继续安装应用。 |
| 未安装或低于 2.2（如 2.1.x） | `PrepareToInstall` 提取内嵌 MSI 到 `{tmp}\winfsp-2.2.26323.msi`，`GetSHA256OfFile` 与冻结值 `36ce01f9…` 比对，不符立即中止；相符则正常调用 `%SystemRoot%\System32\msiexec.exe /i "<临时MSI>" /qn /norestart /l*v "%TEMP%\winfsp-msi.log"`（交互用 `/qb` 基本进度界面，可正常取消）并等待。成功后再只读检测确认 2.2.x 存在。 |

- MSI 返回 `1602` 取消、`1603` 致命错误、`1618` 另一安装进行中、`1638` 另一版本、`3010`/`1641` 要求重启或其他非零：返回中文错误并**中止整个 WinWebDAV 安装**（非零退出），不复制应用文件、不写快捷方式。`/norestart` 禁止自动重启；要求重启请重启后重跑。绝不显示成功。
- MSI 返回 0 但随后未检出 2.2.x：同样中止应用安装。
- 安装器不静默改 WebClient 策略、不写自启 Run、不修改代理/证书、不替换已有 WinFsp 安装目录；应用运行时从不提权。

## 5. 命令与退出码（Inno Setup）

正式安装器接受 Inno 标准命令行；在管理员 PowerShell 中运行真实安装（参数值按 Windows 规则加引号）：

```powershell
# 交互安装（默认 %ProgramFiles%\WinWebDAV）
.\WinWebDAV-Setup.exe

# 静默安装；Inno 自身日志 (/LOG=) 与脚本日志 (%TEMP%\WinWebDAV-Setup.log) 分别保留
Start-Process -FilePath .\WinWebDAV-Setup.exe -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-install.log"' -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Setup.log" -Tail 90
Get-Content C:\Temp\ww-inno-install.log -Tail 30

# 仅全新安装可用 /DIR= 自定义目录（末级目录名必须为 WinWebDAV；升级须沿用原目录）
Start-Process -FilePath .\WinWebDAV-Setup.exe -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/DIR="D:\Apps\WinWebDAV"' -Verb RunAs -Wait

# Inno 官方帮助/版本信息
.\WinWebDAV-Setup.exe /HELP
(Get-Item .\WinWebDAV-Setup.exe).VersionInfo | Select-Object FileVersion,ProductVersion,ProductName,FileDescription
```

常用 Inno 参数：`/SILENT`（进度条无提问）、`/VERYSILENT`（完全无界面，推荐脚本）、`/SUPPRESSMSGBOXES`、`/NORESTART`、`/NOCANCEL`、`/SP-`、`/LOG="文件"`、`/DIR="目录"`、`/NOICONS`、`/TASKS="desktopicon"` 或 `/MERGETASKS="desktopicon"`（显式创建桌面快捷方式；静默默认不创建）、`/LANG=chinesesimplified`、`/LOADINF="/SAVEINF"`。脚本固定日志 `%TEMP%\WinWebDAV-Setup.log`（追加、每行带时间）；WinFsp MSI 详细日志 `%TEMP%\winfsp-msi.log`。

退出码采用 Inno Setup：0 成功；1 初始化失败；2 用户在实际安装前取消；3/4 安装阶段致命错误；5 用户安装中取消；7 准备安装（Preparing to Install）失败；8 安装失败；其他以 Inno 官方说明为准。脚本的 WinFsp 失败通过 `PrepareToInstall` 返回非空错误中止；在中文界面测试变体中实测进程退出码为 7（非零、不显示成功、未复制应用文件），不冒充原始 msiexec 码；具体 MSI 原因见脚本日志中的 `WINFSP MSI FAILED`。脚本日志包含 `WINFSP DECISION`、`WINFSP SKIP/WARNING/INSTALL`、`MSI COMMAND`、`msiexec exit code`、`INSTALL FILES VERIFIED`、`RESULT: SUCCESS action=INSTALL code=0` 或错误行。

## 6. 卸载与数据策略

入口：Windows“设置 → 应用 → 已安装的应用”中的 WinWebDAV（Inno 卸载项），或运行安装目录下 `unins000.exe`：

```powershell
# 交互卸载；未传 /CLEANUSERDATA=1 时保留用户数据
& "$env:ProgramFiles\WinWebDAV\unins000.exe"

# 无界面卸载，默认保留用户数据（管理员，正常 UAC）
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-uninstall.log"' -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Uninstall.log" -Tail 70

# 仅当明确要同时删除本应用用户数据时（不可恢复）：卸载器识别自定义开关 /CLEANUSERDATA=1
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLEANUSERDATA=1','/LOG="C:\Temp\ww-inno-uninstall-clean.log"' -Verb RunAs -Wait
```

- **Inno 自动移除**：`[Files]` 安装的载荷（两个 exe、LICENSE、INSTALL/声明/许可、`vendor\winfsp` 原始 MSI）、`unins000.exe`/`unins000.dat`、Inno 创建的开始菜单快捷方式与空文件夹、桌面快捷方式（仅安装时选择了创建才存在）、卸载注册项。只删自己安装的文件；用户放入的未知文件保留，目录非空则保留并在卸载日志说明。
- **共享 WinFsp 永不卸载**：脚本没有任何 `msiexec /x` 或删除 WinFsp 文件/服务/注册项代码；日志记录 `WINFSP KEEP`。需要移除请自行走官方 WinFsp 卸载流程。
- **Run 值清理**（`CurUninstallStepChanged(usUninstall)`）：只读当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 的 `WinWebDAV`；仅当 REG_SZ 数据解析出的 exe 路径等于 `{app}\WinWebDAV.exe`（如 `"<安装目录>\WinWebDAV.exe" --minimized-to-tray`）才删该值。其他程序/值/指向别处的同名值保留。若用其他管理员账户提权，仅清该管理员 hive；原用户残留需手动删除。安装器从不写 Run。测试变体用沙箱文件模拟，见 `8。
- **运行中 GUI/CLI**：Inno 标准 Restart Manager 文件占用流程；正常退出 GUI 会安全卸载本实例虚拟盘。前台 CLI WinFsp 宿主请先在终端 `Ctrl+C` 正常退出；卸载器不跨进程卸载其他进程的虚拟盘、不强杀。文件占用导致失败时由 Inno 报错/中止。
- **用户数据默认保留**：`%APPDATA%\WinWebDAV`（`config.json`、`mounts.json`、`ui.json`、`secrets\*.dpapi`）。未显式 `/CLEANUSERDATA=1` 时交互/静默卸载均不删除，重装/升级复用。该目录含账号 URL 与 DPAPI 密文，不再需要可确认后手动删除。
- **显式清理 `/CLEANUSERDATA=1`**（仅卸载器识别，大小写不敏感，`=true` 等价，`=0`/`=false` 不清理）：范围严格限于当前用户（或沙箱变体）`%APPDATA%\WinWebDAV`：
  - 常规文件白名单：`config.json`、`mounts.json`、`ui.json`；
  - 应用原子写遗留临时文件模式：`.config.json.*.tmp`、`.mounts.json.*.tmp`、`.ui.json.tmp-*`；
  - `secrets\*.dpapi`（仅该目录下常规文件）。
  - 通过 `GetFileAttributesW` 检查 `FILE_ATTRIBUTE_REPARSE_POINT（0x400）`：根目录若是重解析点整体拒绝；`secrets` 若是重解析点则跳过、不跟随并报告清理不完整；匹配文件/临时文件是重解析点也跳过。未知文件、其他后缀、子目录不删；只尝试移除空目录，仍有未知条目则保留。不跟随 junction/symlink 到目录外；不删服务器文件、外部映射、他人快捷方式。残留的本应用命名网络位置快捷方式可在 Explorer 手动移除。清理结果与失败写入 `%TEMP%\WinWebDAV-Uninstall.log`，交互模式有失败会提示。

## 7. WinWebDAV v2 使用要点（随附文档摘要）

- **四页主题原生界面**：主窗口使用主题化原生 Win32 控件，固定导航顺序 **首页 → 挂载 → 设置 → 关于**（默认显示首页）。
  - **首页 · 连接 WebDAV**：选择已保存配置或填写连接信息（配置名、URL、盘符、用户名、密码、记住密码）；提供连接、保存配置、删除配置/新建配置入口。默认挂载方式与关闭偏好在“设置”调整；保存配置/记住密码只在实际挂载成功后生效。
  - **挂载管理**：只读展示驱动器的盘符、方式、归属、真实容量文字与远程名；提供刷新、断开本应用自有挂载、在资源管理器中打开所选驱动器等操作；外部映射/其他进程虚拟盘只读。
  - **设置**：默认挂载方式（WinFsp/WebClient）、登录 Windows 后自动启动复选框（默认未勾选）、点击主窗口关闭按钮时的偏好（每次询问/最小化到托盘/直接关闭），持久化于 `ui.json`；选择即尽力保存，失败回滚并提示，不影响已有挂载；自启仅由该显式复选框写当前用户 Run。
  - **关于 WinWebDAV**：只读展示著作权与许可层级、WinFsp 精确版权句/官方仓库链接、winfsp-rs 上游链接、项目仓库/作者链接及第三方声明全文（编译期内嵌完整 `THIRD-PARTY-NOTICES.txt` 与摘要），离线可读；链接为固定 HTTPS，仅用户实际点击才打开。
- **默认 WinFsp 模式（应用内虚拟磁盘）**：GUI 默认 WinFsp；应用内 `winwebdav-fs` 引擎调用已安装官方 WinFsp 2.2，把 WebDAV 呈现为 D:–Z: 本地卷；数据面不经 WebClient/WNet、不写 `mounts.json`。运行时需要 WinFsp 2.2.x，缺失明确报 `WINFS_UNAVAILABLE`，不静默回退。
- **显式 WebClient 回退**：界面选择兼容模式；容量显示“容量未知（WebClient 兼容模式不读取服务端配额）”。旧 v1 `mounts.json` 与网络位置快捷方式只在该模式使用。CLI 默认 WinFsp，显式 `--mode webclient` 才使用 WebClient；`winwebdav-cli --help`/`--version` 可查看。`--version`/`-V` 为多行输出：首行仍精确为 `winwebdav-cli 0.2.0`，空行后附共享许可声明；`--help`/`-h`/`mount --help` 末尾附同一公告块（完整 WinFsp 句 + URL + MIT/LGPL 层级）；`list`/`status`/`mount` 的机器输出不追加公告。
- **容量（2A 真实配额）**：WinFsp 模式按服务器 RFC 4331 配额属性显示 Known(total/free/used) 真实文字或 Unknown；Unknown 时卷信息 0/0，不伪造、不回退 C: 盘。Explorer 容量条/卷信息有系统限制，以应用内文字为准；WebClient 不读配额。
- **许可可见声明**：GUI 的“关于 WinWebDAV”页与 `winwebdav-cli --version`/`--help` 公告都显示完整句 “WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos” 与链接 https://github.com/winfsp/winfsp 。GUI 关于页实际可见四行：①完整版权句；②官方链接（可读/可点击固定 https）；③“WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。”；④“WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。”，并另列项目/作者/winfsp-rs 链接与内嵌完整声明。WinFsp 是独立第三方组件（GPLv3 + FLOSS 例外）；MIT 只描述项目自有源码，不能将整个二进制描述为仅 MIT。完整原文见本目录 licenses\\ 与 THIRD-PARTY-NOTICES.txt。
- **托盘、关闭与自启（5C）**：原生 Win32 托盘；关闭对话框三分支并可记住选择到 `ui.json`；`--minimized-to-tray` 仅用于登录自启。开机自启默认不勾选；仅用户显式勾选才写当前用户 `HKCU\Run\WinWebDAV` = `"<exe路径>" --minimized-to-tray`。5C 仅在 HTTPS+已保存 DPAPI 密码+上次仍挂载记录时按 mode 后台重挂，失败非阻塞；显式退出/托盘退出清理自动重挂记录并安全卸载自有盘。安装器不改这些设置。
- **已知限制摘要**：可写卷整文件候选镜像 PUT（单句柄上限约 32 MiB、非增量）；跨句柄缓存一致性、真实服务异步删除可见延迟等由应用文档说明；现状见发布说明/ADR-0003。安装器不改变应用行为。

## 8. 隔离验证变体（不发行；非管理员）

正式 `dist\WinWebDAV-Setup.exe` **不含沙箱模式**，正式安装永远按真实机器/管理员流程运行，不使用模拟。为了非管理员验收不触碰真实 Program Files/HKLM/HKCU/公共开始菜单/APPDATA，可用同一 `.iss` 加预处理器定义编译测试专用变体：

```powershell
.\scripts\build-installer.ps1 -TestBuild -SandboxRoot "$PWD\target\t8-inno-sandbox"
# 产物 target\t8-inno-sandbox\build\WinWebDAV-Setup-sandbox.exe，不写入 dist
```

测试变体以 `SANDBOX_TEST` 条件编译：`PrivilegesRequired=lowest`、`CreateUninstallRegKey=no`、`{app}` 默认 `<SandboxRoot>\ProgramFiles\WinWebDAV`、快捷方式 `<SandboxRoot>\StartMenu\Programs\WinWebDAV`（可选桌面快捷方式写到 `<SandboxRoot>\Desktop\WinWebDAV.lnk`）、日志 `<SandboxRoot>\Logs\setup.log` / `uninstall.log`、Run 清理用 `<SandboxRoot>\SandboxHKCU-Run-WinWebDAV.txt` 模拟、用户数据 `<SandboxRoot>\UserProfile\AppData\Roaming\WinWebDAV`。仅测试变体识别：

- `/SANDBOX-WINFSP=<none|older|same|newer|unknown>`：模拟检测结果；省略则真实只读扫描注册表。
- `/SANDBOX-MSI-RESULT=<码>`：模拟 msiexec 退出码（默认 0）；测试变体**绝不启动真实 msiexec**。模拟成功只写日志，不是真实 Windows Installer/WinFsp 安装验证。

沙箱通过只能证明脚本控制流、载荷提取哈希、快捷方式/文件/卸载器行为等；真实 UAC、Program Files ACL、真实 WinFsp 缺失/旧版分支、真实 HKLM 卸载项与真实 HKCU Run 必须由验收人按 `9 在管理员测试机验证。

## 9. 手动验收命令（真实管理员环境；本开发会话未执行）

以下由验收人在可提权的真实 Windows 11 x64 测试机运行；先备份并记录快照。切勿为测试从日常机器卸载 WinFsp。示例 `E:\交付\WinWebDAV-Setup.exe` 替换为实际路径。

```powershell
# 0) 运行前只读快照
$setup='E:\交付\WinWebDAV-Setup.exe'
Get-FileHash $setup -Algorithm SHA256 | Format-List
Get-AuthenticodeSignature $setup | Format-List Status,StatusMessage
Get-AuthenticodeSignature 'E:\交付\vendor\winfsp\winfsp-2.2.26323.msi' | Format-List Status,SignerCertificate
$appData=Join-Path $env:APPDATA 'WinWebDAV'
$snap='C:\Temp\ww-before.json'; if(Test-Path $appData){Get-ChildItem $appData -Recurse -Force | Select-Object FullName,Length,LastWriteTime | ConvertTo-Json | Set-Content $snap}
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WinWebDAV*' -ErrorAction SilentlyContinue | Format-List
Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name WinWebDAV -ErrorAction SilentlyContinue | Format-List
Get-Service WinFsp.Launcher | Format-List Name,Status,StartType

# 1) 真实默认安装（已装 WinFsp 2.2.x 时脚本日志应为 WINFSP DECISION action=skip）
$inLog='C:\Temp\ww-install.log'
Start-Process -FilePath $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',"/LOG=$inLog" -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Setup.log" -Tail 90
Get-Content $inLog -Tail 30
Get-ChildItem "$env:ProgramFiles\WinWebDAV" -Recurse -File | Select-Object FullName,Length | Format-Table -AutoSize
Get-FileHash "$env:ProgramFiles\WinWebDAV\WinWebDAV.exe","$env:ProgramFiles\WinWebDAV\winwebdav-cli.exe","$env:ProgramFiles\WinWebDAV\vendor\winfsp\winfsp-2.2.26323.msi","$env:ProgramFiles\WinWebDAV\LICENSE","$env:ProgramFiles\WinWebDAV\licenses\WinFsp-LICENSE.txt","$env:ProgramFiles\WinWebDAV\THIRD-PARTY-NOTICES.txt","$env:ProgramFiles\WinWebDAV\INSTALL.md" -Algorithm SHA256 | Format-List
$ws=New-Object -ComObject WScript.Shell
$ws.CreateShortcut("$env:ProgramData\Microsoft\Windows\Start Menu\Programs\WinWebDAV\WinWebDAV.lnk") | Format-List TargetPath,Arguments,WorkingDirectory
$ws.CreateShortcut("$env:ProgramData\Microsoft\Windows\Start Menu\Programs\WinWebDAV\WinWebDAV 命令行.lnk") | Format-List TargetPath,Arguments,WorkingDirectory
# 可选桌面快捷方式：上述 /VERYSILENT 未传 /TASKS，默认不应创建；交互安装勾选或静默追加 '/TASKS="desktopicon"' 后才应存在，目标为 WinWebDAV.exe 且参数为空
$desktopLnk=Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'WinWebDAV.lnk'
Test-Path $desktopLnk   # 默认静默安装应为 False
if (Test-Path $desktopLnk) { $ws.CreateShortcut($desktopLnk) | Format-List TargetPath,Arguments,WorkingDirectory }
Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue | Where-Object DisplayName -match '^WinWebDAV' | Format-List DisplayName,DisplayVersion,Publisher,InstallLocation,UninstallString,QuietUninstallString
Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name WinWebDAV -ErrorAction SilentlyContinue  # 安装器不应新增
Get-Service WinFsp.Launcher | Format-List Name,Status,StartType   # 保持运行，WinFsp 注册信息原样
# 手动从开始菜单启动 WinWebDAV -> 正常 GUI 无 --minimized-to-tray；导航 首页/挂载/设置/关于；关于页可见四行许可声明+链接+完整声明
# CLI --version -> 首行精确 winwebdav-cli 0.2.0，随后多行许可公告（完整 WinFsp 句+URL+MIT/LGPL 层级）；--help 末尾同公告

# 2) 升级（新版 setup 放另一个文件，仍同一 AppId/同一目录）
'{"sentinel":"keep-me"}' | Set-Content "$env:APPDATA\WinWebDAV\installer-upgrade-sentinel.json"
Start-Process -FilePath '.\WinWebDAV-Setup-new.exe' -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-upgrade.log"' -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Setup.log" -Tail 90
Get-Content "$env:APPDATA\WinWebDAV\installer-upgrade-sentinel.json"   # 仍为 keep-me；原 config/secrets/mounts/ui 未被删改
# 若此前通过应用 GUI 勾选自启 -> Run 值仍指向同一安装路径；未勾选则仍不存在。升级未写 Run、未重装 WinFsp、未转换旧映射。

# 3) 静默卸载，默认保留 APPDATA（先正常退出 WinWebDAV GUI/CLI）
$before='C:\Temp\ww-data-before.json'; Get-ChildItem $appData -Recurse -Force | Select-Object FullName,Length | ConvertTo-Json | Set-Content $before
$unLog='C:\Temp\ww-uninstall.log'
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART',"/LOG=$unLog" -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Uninstall.log" -Tail 70
Test-Path "$env:ProgramFiles\WinWebDAV"   # False（无未知残留时）
Test-Path "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\WinWebDAV" # False
Test-Path $desktopLnk # False；若安装时选择了创建桌面快捷方式，卸载后也应删除
Get-ChildItem $appData -Recurse -Force | Select-Object FullName,Length | ConvertTo-Json  # 数据仍在
Get-Service WinFsp.Launcher | Format-List Name,Status,StartType   # WinFsp 仍保留运行；官方 WinFsp 注册项仍在
# 若原先 Run\WinWebDAV 指向已安装 exe -> 应已删除；不得删除其他 Run 值

# 4) 显式清理用户数据（仅专用测试机/已备份；不可恢复）
Start-Process -FilePath $setup -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -Verb RunAs -Wait   # 重装，复用保留数据
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLEANUSERDATA=1','/LOG="C:\Temp\ww-clean.log"' -Verb RunAs -Wait
Get-Content "$env:TEMP\WinWebDAV-Uninstall.log" -Tail 80
Test-Path "$env:APPDATA\WinWebDAV"   # False（仅有本应用常规文件且无未知残留时）
Get-Service WinFsp.Launcher | Format-List Name,Status,StartType   # 仍保留

# 5) 仅可在可丢弃的干净 VM/快照中验证未装或旧版 WinFsp：
#    确认 WinFsp 未装或 <2.2 后运行 setup；日志应有 MSI EXTRACT OK sha256=36ce...、MSI COMMAND ... /qn /norestart ...、
#    msiexec exit code=0、WINFSP POST-INSTALL VERIFIED；完成后 WinFsp.Launcher 应运行；再次安装日志为 skip。
#    切勿为测试从日常机器卸载 WinFsp。
```

## 10. 许可与声明

- **WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos**
- WinFsp 项目：https://github.com/winfsp/winfsp
- **WinFsp 是独立第三方项目**（Copyright (C) Bill Zissimopoulos），以 GPLv3 发布并附 FLOSS 例外；官方原件与 GPLv3+例外原文见 `vendor\winfsp\winfsp-2.2.26323.msi` 与 `licenses\WinFsp-LICENSE.txt`。本项目不拥有 WinFsp 也不为其担保；本项目自身源码的 MIT 属 FLOSS，不与专有组件混合分发。
- **winfsp / winfsp-sys crates：LGPL-3.0-only（发行二进制还包含这些组件）**，上游 https://github.com/SnowflakePowered/winfsp-rs 。两个应用 exe 静态链接 `winfsp 0.13.3+winfsp-2.1`（未修改；上游 crates.io 归档 SHA-256 `ab763d812d25be5ff6538bb8fa54339b5a210f5f2c26dfb589760563ee77d1d6`，与 Cargo.lock checksum 一致）与 `winfsp-sys 0.12.2+winfsp-2.1`（上游 crates.io 归档 SHA-256 `ccbd5e0f3ca3a2e672a38993120c825247360be56d5592e122f02dbe17595f3a`；本项目使用源码树 `vendor/winfsp-sys` 的本地修改版：相对上游仅 `Cargo.toml` 与 `build.rs` 两文件改动——移除 bindgen 构建依赖改用预生成绑定，`src/bindings.rs`、`src/lib.rs` 未改；详见 `THIRD-PARTY-NOTICES.txt`）。LGPL-3.0 全文 `licenses\LGPL-3.0.txt`，所援引 GPLv3 全文 `licenses\GPL-3.0.txt`。
- **LGPL 对应源码/重链接材料状态**：未修改的 `winfsp` 上游源码可从其仓库/crates.io 获取（版本与校验和见上）；修改后的完整 `vendor/winfsp-sys`、`Cargo.lock`、构建与安装脚本等位于本项目源码树。项目声明的源码仓库地址为 https://github.com/qfmc7040/Win-webdav ，但**截至本版本打包，安装包本身只携带二进制、官方 MSI 原件与许可/声明文本，不附完整对应源码归档；v2 源码是否已提交/打标签并公开可匿名访问，须由发布负责人实际发布后核实**。在发布负责人实际提供与所持二进制对应的完整源码归档/可核验发布标签及 LGPLv3 要求的可重链接材料（或经法务确认的替代合规方案）前，不能仅凭本说明、仓库地址或开发机路径视为已履行 LGPLv3 义务；确切发布状态以发布记录为准。
- **Rust 第三方 crates**：Windows x64 release 实际依赖图共 114 个 crates（含 winfsp；winfsp-sys 单列），名称、版本、声明许可、Cargo.lock SHA-256、上游链接见 `THIRD-PARTY-NOTICES.txt`；适用 MIT、Apache-2.0、Unicode-3.0 等全文在 `licenses\`。Cargo.lock 中其他平台条件条目未进入 Windows 构建图、未分发，未在离线环境猜测其许可。
- **本项目 WinWebDAV 自有源码**：WinWebDAV 自身源码采用 MIT License，Copyright (c) 2026 qfmc7040，全文根 `LICENSE` 逐字节保留仓库原文。MIT 只描述项目自有源码；发行二进制还包含 LGPL-3.0-only 组件 `winfsp` 与 `winfsp-sys`（静态链接），并随附独立第三方 WinFsp 官方安装器（GPLv3 + FLOSS 例外），因此不能把发行二进制或整个安装物描述为“仅 MIT”或“全部 MIT”。
- **Inno Setup**：安装器由 Inno Setup 7（7.2.0-preview-1）编译；Inno Setup 版权归 Jordan Russell、Martijn Laan 等作者，https://jrsoftware.org/isinfo.php ，适用 Inno Setup License。编译生成的安装器运行库随 `WinWebDAV-Setup.exe` 分发，不包含 Inno Setup 自身源代码。
- 本说明与声明是许可/源码提供说明，不构成法律意见；合规结论由独立评审给出。
