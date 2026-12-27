# WinWebDAV v2

**WinWebDAV 0.2.0** 是一个用 Rust 编写的 Windows 桌面工具：在应用进程内通过官方 **WinFsp 2.2** 把 WebDAV 地址呈现为本地磁盘盘符（默认），也可以显式选择 **Windows WebClient 兼容模式**。它提供原生 Win32 中文界面、独立 CLI、托盘与关闭策略、登录自启与受控自动重挂、真实配额展示，以及随附官方 WinFsp 安装器的安装程序。

> 本文档描述 **v2（0.2.0）**。v1（0.1.0）的冻结历史文档仍保留在 [docs/](docs/)；两者冲突处以 v2 的 [ADR-0003](docs/adr-0003-winfsp-v2.md)、[requirements-v2.md](docs/requirements-v2.md) 和 [verification-v2.md](docs/verification-v2.md) 为准。v1 文档不再代表当前行为。

## 发布状态与阅读提示（请先读）

- **当前最终冻结交付物（2026-12-27 14:48 重打包）**：[WinWebDAV.exe](dist/WinWebDAV.exe) <code>a2704bd7…</code>（3,103,232 B，四页主题原生 Win32 GUI）、[winwebdav-cli.exe](dist/winwebdav-cli.exe) <code>f064eea7…</code>（2,791,424 B）、[WinWebDAV-Setup.exe](dist/WinWebDAV-Setup.exe) <code>baf4d56a…</code>（4,605,077 B，Inno Setup 7.2.0-preview-1 重编）；完整哈希见[第 3 节](#3-交付产物与冻结哈希)。代码与文档版本为 **0.2.0**。**旧冻结物 GUI <code>f914478f…</code> / CLI <code>d33a1743…</code> / Setup <code>2876a993…</code> 与旧 README <code>811fb71c…</code> 仅作为历史记录归档**，不再交付；旧报告 §1–§15 的 AC 判定/计数绑定旧物，不直接作为本次最终发行物结论。
- **最终验证状态：不是“全部通过”，t9-S4/t11 尚待完成**。[docs/verification-v2.md](docs/verification-v2.md) 现含原 t9 报告快照（§1–§12）、补充复查 t9-S1/S2（§13–§14，绑定旧 f914/d33/2876 + README 811f）与阶段性记录 t9-S3（§15，明确不构成最终绑定）。**对最终三件新哈希（a270…/f064…/baf4…）及本版 README 的 verifier 最终只读复核 t9-S4 尚未落盘；最终发布/AC 结论由 t11 独立评审判定。** 已完成的候选/实现证据：最终源码树门禁 fmt/clippy 通过、cargo test **246 passed / 0 failed**；verifier 对 CLI 候选 <code>f064…</code> 独立复核许可/PE/status **49/49 PASS**、独立回环 WinFsp E2E **73/73 PASS**、WebClient 回退 **17 PASS / 1 BLOCKED**；platform-dev 对 GUI <code>a270…</code> 实际运行四套探针（visibility **93 checks PASS**、license 探针 PASS、tray **8/8**、autostart **6/6**），生成四页截图；最终 Setup 由 release-dev 两次构建同哈希并运行非管理员沙箱回归（团队证据）。这些是候选/实现阶段与团队证据，**不等于 verifier 已对最终发行物完成独立绑定或全部通过**。仍有未验证项：最终 CLI <code>f064…</code> 未重跑真实授权 123pan（真实服务证据仅为此前团队用旧 CLI <code>d33…</code> 的运行）；真实 HKCU Run 写入未独立实测；WebClient 经盘符读内容仍 BLOCKED；正式管理员安装/真实 msiexec 未验证；GUI 挂载页快捷切换/打开所选的真实成功路径与关于页链接实际点击未独立实测；真实 5C WinFsp 成功重挂未端到端验证等（详见 §13）。
- **许可证不是“全部 MIT”，且发布合规风险仍在**：WinWebDAV **自身源码**采用 MIT；**发行的二进制还包含/静态链接 LGPL-3.0-only 组件 `winfsp` 与 `winfsp-sys`**；随附独立第三方 WinFsp 为 **GPLv3 + FLOSS 例外**。最终 GUI/CLI 已补全可见声明并统一措辞；但 **BLK-01（LGPL 对应源码/重链接材料尚未实际公开交付）与 BLK-03（未签名、正式管理员安装未验收）仍未解除**；BLK-02 的界面/文档措辞整改已落地，是否关闭由 t11 复核。详见[第 15 节](#15-许可与第三方声明)。
- **发行物未做 Authenticode 代码签名**：Windows 可能提示“未知发布者”。请以本 README 与验证报告中的 SHA-256 核对产物，不要绕过 UAC/SmartScreen。官方 WinFsp MSI 保留其官方签名与原始字节。
- README 中的账号、口令、地址、盘符与文件名示例均为占位符或合成测试数据；仓库不包含任何真实服务凭据。

## 目录

1. [项目简介与 v2 功能](#1-项目简介与-v2-功能)
2. [系统要求与运行前提](#2-系统要求与运行前提)
3. [交付产物与冻结哈希](#3-交付产物与冻结哈希)
4. [安装、升级与卸载](#4-安装升级与卸载)
5. [GUI 快速开始](#5-gui-快速开始)
6. [挂载模式：默认 WinFsp 与显式 WebClient 回退](#6-挂载模式默认-winfsp-与显式-webclient-回退)
7. [容量策略 2A：真实配额、未知与 Explorer 限制](#7-容量策略-2a真实配额未知与-explorer-限制)
8. [托盘、关闭弹窗、记住选择与恢复](#8-托盘关闭弹窗记住选择与恢复)
9. [开机自启与 5C 自动重挂](#9-开机自启与-5c-自动重挂)
10. [CLI v2 用法](#10-cli-v2-用法)
11. [从源码构建与测试](#11-从源码构建与测试)
12. [本地状态文件与安全边界](#12-本地状态文件与安全边界)
13. [已知限制与未验证项](#13-已知限制与未验证项)
14. [故障排查](#14-故障排查)
15. [许可与第三方声明](#15-许可与第三方声明)
16. [验证证据、复现与目录结构](#16-验证证据复现与目录结构)
17. [历史 v1 文档与契约索引](#17-历史-v1-文档与契约索引)

---

## 1. 项目简介与 v2 功能

v1 依赖系统 WebClient 把 WebDAV 映射为网络驱动器，受 WebClient 服务/策略、约 50 MB 单文件上限、Explorer 容量回退系统盘数字等限制。v2 在应用内加入 WebDAV 引擎与 WinFsp 文件系统（<code>crates/winwebdav-fs</code>），由官方 WinFsp 2.2 呈现为**本地卷**；WebClient 保留为兼容回退。最终 GUI 采用主题化原生 Win32 **四页**界面：**首页（连接 WebDAV）→ 挂载（驱动器管理）→ 设置 → 关于**。

| 能力 | v2 行为 |
| --- | --- |
| 默认挂载（WinFsp） | 应用内 <code>winwebdav-fs</code> 直接经 HTTPS（或显式允许的 HTTP）访问 WebDAV，经 WinFsp 2.2 在 D:–Z: 呈现为本地固定盘；数据面不依赖 WebClient/WNet，不写 <code>mounts.json</code> |
| 兼容回退（WebClient） | GUI 在“设置”页选择默认“WebClient 兼容模式”或“首页”连接时显式选择，CLI 用 <code>--mode webclient</code>；保留 v1 的 WNet 映射、网络位置快捷方式、<code>mounts.json</code> 归属保护与错误语义 |
| 显式模式、不静默切换 | WinFsp 2.2 不可用时返回 <code>WINFS_UNAVAILABLE</code> 并提示安装或**由用户显式**切换 WebClient；WebClient 失败也不会自动改用 WinFsp |
| 真实容量（2A） | 仅当服务器同时给出合法 RFC 4331 <code>quota-used-bytes</code> 与 <code>quota-available-bytes</code> 才报告真实的总计/已用/可用；否则明确显示 <code>容量未知（服务端未提供配额）</code>，绝不回退 C: 或伪造 |
| 读写虚拟盘 | 列目录、读/Range、新建/覆盖、整文件提交写入、截断、中文路径、子目录、文件/目录重命名、删除；限制见[第 13 节](#13-已知限制与未验证项) |
| 四页主题原生界面 | 真实原生 Win32 控件 + owner-draw 左侧导航（首页/挂载/设置/关于），1000×760 DIP 窗口、卡片分组、主副标题、品牌蓝选中态与键盘焦点虚线；控件创建一次、按页显示，状态栏跨页保留；默认首页。详见 §5 与截图 |
| 原生 Win32 托盘 | 系统托盘图标、右键菜单（显示主窗口/挂载状态/关闭时每次询问/退出）、双击恢复、Explorer 重启后 <code>TaskbarCreated</code> 恢复 |
| 关闭弹窗与记忆 | 点关闭按钮弹原生任务对话框：**最小化到托盘 / 直接关闭 / 取消** + “记住我的选择”；设置存 <code>ui.json</code>。“设置”页关闭行为三单选与托盘菜单“关闭时每次询问”双向同步，选择即时尽力保存、失败回滚并提示 |
| 安全退出 | 直接关闭/托盘退出先卸载本实例托管的盘符；失败不退出、不清记录、显示错误；Windows 注销/关机不弹窗、保留自动重挂记录 |
| 开机自启与 5C | “设置”页复选框“登录 Windows 后自动启动（最小化到托盘）”默认关闭；仅显式勾选写当前用户 <code>HKCU\...\Run\WinWebDAV</code>；<code>--minimized-to-tray</code> 启动时按严格资格用 DPAPI 已保存密码重挂上次仍挂载的 HTTPS 配置，失败只做非阻塞托盘提示 |
| 安装程序 7B | Inno Setup 7 构建的 <code>WinWebDAV-Setup.exe</code>，随附未经修改的官方 <code>winfsp-2.2.26323.msi</code>、许可原文、第三方声明与开始菜单快捷方式；默认按机器安装、需正常 UAC |
| 许可可见性 | “关于 WinWebDAV”页四行可见声明：WinFsp 精确版权句、官方仓库链接、准确区分“自身源码 MIT / 发行二进制含 LGPL-3.0-only 组件”、第三方声明指引；另列项目仓库、作者 GitHub、winfsp-rs 上游固定 HTTPS 链接与内嵌完整第三方声明。CLI <code>--version</code>/<code>--help</code> 追加同一完整许可公告；安装目录/安装包携带 MIT、LGPL-3.0、GPL-3.0 等原文与 <code>THIRD-PARTY-NOTICES.txt</code> |

契约与需求基线：[ADR-0003](docs/adr-0003-winfsp-v2.md)（架构、公共 API、状态 schema、生命周期）、[requirements-v2.md](docs/requirements-v2.md)（FR-V2-01..39、NFR-V2、AC-V2-01..33）、[verification-v2.md](docs/verification-v2.md)（独立验证实测与候选阶段记录）、[review-v2.md](docs/review-v2.md)（t11 独立评审/整改要求与 M1–M4、BLK 记录）。v1 的 [ADR-0001](docs/adr-0001-mount-architecture.md)、[ADR-0002](docs/adr-0002-network-location-and-capacity.md)、[requirements.md](docs/requirements.md)、[test-plan.md](docs/test-plan.md)、[verification.md](docs/verification.md)、[review.md](docs/review.md) 仅作历史记录。

---

## 2. 系统要求与运行前提

| 项目 | 要求 / 说明 |
| --- | --- |
| 操作系统 | Windows 10/11 x64 为设计目标；**v2 实测环境只有 Windows 11 x64 build 26300（非管理员会话）**。Windows 10、其他 Windows 11 版本、ARM64、x86 未验证，不宣称通过 |
| 默认模式运行时 | 已安装的官方 **WinFsp 2.2.x**（本机实测官方 DLL 文件版本 <code>2.2.26323.ada6de1</code>，<code>FspVersion</code> 2.2）；<code>WinFsp.Launcher</code>/驱动可由普通非管理员用户会话使用。未安装或版本不符时应用仍能启动并明确报错，可显式改用 WebClient 模式 |
| 安装 WinFsp | 随附官方 MSI 由安装程序在需要时通过正常 Windows Installer 流程安装，需管理员/UAC；应用运行时**不提权**、不安装驱动/服务、不写 HKLM |
| WebClient 回退 | 仅当显式选择 WebClient 模式时需要系统 WebClient（WebDAV 重定向器）与 <code>mpr.dll</code> 等组件；WinFsp 默认模式不依赖 WebClient 数据面 |
| WebDAV 服务 | 可访问的 http/https WebDAV 服务。WinFsp 模式由应用内引擎直连（系统信任链校验证书/主机名，不忽略证书错误）；WebClient 模式受系统 WebClient 认证/策略/方法兼容性约束 |
| 盘符 | 至少一个 D:–Z: 空闲候选；A:/B:/C: 永不挂载；本地卷、光驱、外部网络映射、其他进程/软件的虚拟盘均视为占用，不覆盖、不接管 |
| 权限 | 运行 GUI/CLI 只需普通用户权限：读写 <code>%APPDATA%\WinWebDAV</code>；开机自启仅写当前用户 HKCU Run；WinFsp 运行时由已安装的官方驱动提供 |
| 网络 | 能访问目标 WebDAV 服务；应用无遥测，不访问其他网络服务。官方 WinFsp 检测/安装只在安装器中发生 |
| 安装程序 | 正式 <code>WinWebDAV-Setup.exe</code> 为按机器安装（<code>%ProgramFiles%\WinWebDAV</code>），需正常 UAC；未签名，详见第 3、4 节 |
| 构建/测试（可选） | Rust <code>1.101.0-x86_64-pc-windows-msvc</code>（rustfmt/clippy）、项目级离线缓存；安装程序另需 Inno Setup 7 的 <code>ISCC.exe</code>（本发布 7.2.0-preview-1）。运行预编译产物不需要 Rust/Python/Node |

**WinFsp 必须来自官方安装，不随应用复制 DLL。** dist 只包含应用 exe 与安装包，不含 <code>winfsp-x64.dll</code>。应用 exe 对 <code>winfsp-x64.dll</code> 仅延迟加载：即使机器未安装 WinFsp，GUI/CLI 也能启动并给出中文错误，而不是加载失败。仓库 <code>vendor/winfsp-sys</code> 内用于链接的 2.1 时代辅助 DLL 不进入 dist/安装包；运行时只加载已安装官方 WinFsp 2.2 的 DLL，版本探测拒绝 2.1。

---

## 3. 交付产物与冻结哈希

以下为 **2026-12-27 14:48 最终重打包**的交付物（t10 在更新本文档时直接对磁盘重新计算 SHA-256/字节数；旧物已归档为历史，见下）：

| 产物 | 说明 | 字节数 | SHA-256 |
| --- | --- | ---: | --- |
| [dist/WinWebDAV.exe](dist/WinWebDAV.exe) | 四页主题原生 Win32 GUI（首页/挂载/设置/关于），版本 0.2.0；关于页含完整 WinFsp 版权句、官方链接、许可层级与内嵌第三方声明；静态 CRT，<code>winfsp-x64.dll</code> 仅延迟加载；含 M1–M4/D2 等源码修复 | 3,103,232 | <code>a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039</code> |
| [dist/winwebdav-cli.exe](dist/winwebdav-cli.exe) | 控制台 CLI，版本 0.2.0；<code>--version</code>/<code>--help</code> 追加完整许可公告；静态 CRT，<code>winfsp-x64.dll</code> 仅延迟加载；含 fs/core 修复 | 2,791,424 | <code>f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716</code> |
| [dist/WinWebDAV-Setup.exe](dist/WinWebDAV-Setup.exe) | Inno Setup 7（7.2.0-preview-1）正式重编安装程序；内嵌上述 GUI/CLI、更新后的 INSTALL/声明/许可与官方 MSI；release-dev 两次生产构建同哈希 | 4,605,077 | <code>baf4d56ac6280caabadb4c32607f8d16bed0b73b54b6f57c4b88e3d8b0e39fa6</code> |
| [vendor/winfsp/winfsp-2.2.26323.msi](vendor/winfsp/winfsp-2.2.26323.msi) | 官方 WinFsp 2.2 安装器原件（未修改；随安装包内嵌/安装，也可用于修复） | 2,220,032 | <code>36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19</code> |
| [vendor/winfsp/LICENSE.txt](vendor/winfsp/LICENSE.txt) | WinFsp 许可原文：GPLv3 全文 + FLOSS 例外；安装后为 <code>licenses\WinFsp-LICENSE.txt</code> | 36,658 | <code>68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879</code> |
| [LICENSE](LICENSE) | WinWebDAV **自身源码**的 MIT 原文（保持原样，未修改；不代表二进制仅 MIT） | 1,086 | <code>a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436</code> |
| [installer/assets/THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt) | 更新后的第三方声明（许可结构三条、WinFsp、LGPL crates 单行校验和、源码状态、114 crates）；安装后为 <code>THIRD-PARTY-NOTICES.txt</code> | 25,510 | <code>da2273c998635ebed7bd878579e606bfb72424350f70863abfde104304871fa9</code> |
| [installer/assets/INSTALL.md](installer/assets/INSTALL.md) | 更新后的安装与使用说明（四页 GUI、CLI 多行许可公告、M1–M4 等同步文本、许可/源码状态）；安装后为 <code>INSTALL.md</code> | 29,726 | <code>11d8235a6478d806f930ff66f77b65ad84c11a4360a4fc06d3fc76b7756f267c</code> |

说明：

- **最终版本身份**：上述 GUI <code>a2704bd7…</code> / CLI <code>f064eea7…</code> / Setup <code>baf4d56a…</code> 为 2026-12-27 14:46–14:48 落盘的最终交付。最终源码包含四页主题 GUI、CLI/GUI 许可公告整改、fs M1–M4 与 D2 修复。安装器载荷锁 [installer/payload-lock.json](installer/payload-lock.json) 已同步为最终载荷（SHA-256 <code>6c2d2aceab7b52d9b972def4da9e17ec2438cd9341cf86050bb2a08608c0c788</code>）。
- **旧记录仅为历史，不得再当最终交付**：
  - 旧冻结 <code>f914478f…</code>（GUI 3,049,472 B，三行许可、单窗口旧布局）、<code>d33a1743…</code>（CLI 2,782,720 B，<code>--version</code> 仅单行、无许可公告）、<code>2876a993…</code>（Setup 4,590,296 B）与旧 README <code>811fb71c…</code>：verifier 的 t9-S1/S2 结论（旧快照改判后纯 PASS 13、受限 16、未验证 4、FAIL 0）只绑定这些旧物；它们已被本次最终重打包取代，旧报告章节保留为历史事实。
  - 中间候选 <code>e5c1f6b2…</code>（旧布局三/四行许可修订 GUI）已被四页 GUI 需求取代，从未成为交付物；<code>f064eea7…</code> 是最终 CLI，从候选阶段证据连续到最终落盘；<code>target/ui-license-fix-final</code>、<code>target/ui4-candidate</code>、<code>target/blk02-cli-evidence-final</code> 等为构建/取证目录，不替代 <code>dist/</code>。
  - 更早归档 <code>e845652c…</code>/<code>cd3e7a9e…</code> 亦仅作历史取证。
- **验证状态**：verifier 已对 CLI 候选 <code>f064…</code> 做独立许可/PE/status 审计（49/49）、源码门禁与功能回归，对 GUI <code>a270…</code> 的最终四页独立复核由 **t9-S4** 在最终产物与本文档稳定后执行并追加；release-dev 已做最终生产构建（两次同哈希）与新载荷沙箱回归（团队证据）。在 t9-S4 与 t11 结论落盘前，不把候选/实现/团队证据写成最终全部 AC 通过。
- **版本输出事实**：<code>winwebdav-cli.exe --version</code> 首行仍精确为 <code>winwebdav-cli 0.2.0</code>，其后空行 + 许可公告（共 7 行、651 B）；<code>--help</code>/<code>-h</code>/<code>mount --help</code> 末尾追加同一许可块（8593 B）；GUI 标题保持 <code>WinWebDAV v0.2.0 — WebDAV 网络驱动器</code>，版本来自 workspace 包元数据。详见 §10、§15。
- <code>dist/</code>、<code>target/</code> 被 <code>.gitignore</code> 忽略，不属于 Git 跟踪内容；本工作区磁盘上存在最终产物。最终 GUI <code>a270…</code> 与平台构建输出 <code>target/ui4-candidate/WinWebDAV.exe</code>/<code>target/release/WinWebDAV.exe</code> 字节相同；旧物 O4 的“重建差 24 字节 PE 元数据”仅为旧 f914 观察，不套用于本次最终哈希；仍**不要用任何重新构建物覆盖已冻结 dist**，除非发布负责人重新冻结并同步 payload 锁。
- 本文档更新只读核对磁盘哈希、最终产物/证据与公开文档；没有修改 dist、产品源码、LICENSE、安装器资产或 verifier 报告，也没有重跑管理员安装或真实服务。可用 PowerShell 复核：

~~~powershell
Get-FileHash .\dist\WinWebDAV.exe, .\dist\winwebdav-cli.exe, .\dist\WinWebDAV-Setup.exe, .\vendor\winfsp\winfsp-2.2.26323.msi -Algorithm SHA256 |
  Format-Table Hash, Path -AutoSize
~~~

---

## 4. 安装、升级与卸载

正式安装由 [installer/WinWebDAV.iss](installer/WinWebDAV.iss) 经 [scripts/build-installer.ps1](scripts/build-installer.ps1) 编译为 <code>dist/WinWebDAV-Setup.exe</code>。**完整安装/手工验收说明**随安装程序发布为 <code>INSTALL.md</code>，仓库源文件是 [installer/assets/INSTALL.md](installer/assets/INSTALL.md)；下文是用户摘要，细节（静默参数、日志路径、正式管理员手动验收命令）以该说明为准。

### 4.1 安装程序做什么

1. **正常 UAC 提权**：正式包 <code>PrivilegesRequired=admin</code>、默认 <code>{autopf}\WinWebDAV</code>（通常 <code>C:\Program Files\WinWebDAV</code>）。可取消，取消不写内容；不绕过 UAC/SmartScreen/Windows Installer 提示。安装/写 Program Files、HKLM 卸载项、公共开始菜单是安装器行为；**应用运行时仍不提权、不写 HKLM**。
2. **只读检测已装 WinFsp**（HKLM64/HKLM32/HKCU Uninstall 项，匹配 <code>WinFsp*</code> 的 DisplayName/DisplayVersion，去重）：
   - 已装 **2.2.x**（本机实测 WinFsp 2026 / 2.2.26323）：**跳过**，不提取执行 MSI、不重装、不降级、不覆盖、不触碰其安装目录/服务。
   - 已装**高于 2.2**或版本无法识别：不降级、不运行随附 MSI；交互/日志给出“尚未在本组合验证”的警告后继续安装应用。
   - **未安装或低于 2.2**（含 2.1）：在复制应用文件之前，从安装包提取内嵌 MSI，校验 SHA-256 必须等于 <code>36ce01f9…</code>，然后正常调用 <code>msiexec.exe /i ... /qn /norestart</code>（交互版用基本进度界面）安装官方 WinFsp 2.2。取消、失败、要求重启或安装后仍未检出 2.2.x → **中止整个安装并返回非零**，不复制应用文件、不写快捷方式、不显示成功。
3. **复制载荷**：两个 exe、<code>LICENSE</code>、<code>INSTALL.md</code>、<code>THIRD-PARTY-NOTICES.txt</code>、<code>licenses\</code> 各许可原文、<code>vendor\winfsp\winfsp-2.2.26323.msi</code>（与内嵌源同一未修改字节）。安装后逐项复核 SHA-256。
4. **开始菜单**：公共程序菜单创建 <code>WinWebDAV</code> 文件夹，含 <code>WinWebDAV</code>（指向安装目录 <code>WinWebDAV.exe</code>，无参数，正常显示主窗口）与 <code>WinWebDAV 命令行</code>（指向 <code>winwebdav-cli.exe</code>，打开控制台）。**不创建桌面快捷方式；快捷方式不带 <code>--minimized-to-tray</code>**。完成页“启动 WinWebDAV”默认不勾选。
5. **安装器不写自启、不启用任何自动重挂、不转换旧映射**；不改 WebClient 策略、代理、证书；不替换已有 WinFsp 目录。官方 MSI 在压缩存储中无损携带，提取后逐字节还原，不重打包、不修改、不重新签名。

安装后的默认目录布局：

~~~text
%ProgramFiles%\WinWebDAV\
  WinWebDAV.exe                        GUI 0.2.0
  winwebdav-cli.exe                    CLI 0.2.0
  unins000.exe / unins000.dat          标准卸载程序与数据
  LICENSE                              本项目 MIT 原文（与仓库根 LICENSE 逐字节相同）
  INSTALL.md                           安装与使用说明（管理员手动验收、限制）
  THIRD-PARTY-NOTICES.txt              本项目、WinFsp、winfsp/winfsp-sys LGPL 与 Rust 依赖声明
  licenses\WinFsp-LICENSE.txt          官方 WinFsp GPLv3 + FLOSS 例外原文（未改）
  licenses\LGPL-3.0.txt / GPL-3.0.txt / MIT.txt / Apache-2.0.txt / Unicode-3.0.txt
  vendor\winfsp\winfsp-2.2.26323.msi   未经修改的官方 WinFsp 2.2 安装器原件
~~~

### 4.2 交互/静默安装命令

~~~powershell
# 交互安装（默认 %ProgramFiles%\WinWebDAV）
.\dist\WinWebDAV-Setup.exe

# 静默安装（管理员 PowerShell；参数值按 Windows 规则引用）
Start-Process -FilePath .\dist\WinWebDAV-Setup.exe -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-install.log"' -Verb RunAs -Wait

# 仅全新安装可用 /DIR= 自定义目录（末级目录名须为 WinWebDAV；升级沿用原目录）
Start-Process -FilePath .\dist\WinWebDAV-Setup.exe -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/DIR="D:\Apps\WinWebDAV"' -Verb RunAs -Wait
~~~

- 常用 Inno 标准参数：<code>/SILENT</code>、<code>/VERYSILENT</code>、<code>/SUPPRESSMSGBOXES</code>、<code>/NORESTART</code>、<code>/NOCANCEL</code>、<code>/SP-</code>、<code>/LOG="文件"</code>、<code>/DIR="目录"</code>、<code>/NOICONS</code>、<code>/LANG=chinesesimplified</code>。脚本固定日志 <code>%TEMP%\WinWebDAV-Setup.log</code>（追加、带时间）；WinFsp MSI 安装日志 <code>%TEMP%\winfsp-msi.log</code>（仅真实安装 WinFsp 分支）。
- 退出码采用 Inno Setup 约定（0 成功；1 初始化失败；2 用户安装前取消；3/4 安装阶段致命错误；5 用户安装中取消；7 准备安装失败——WinFsp 失败经 PrepareToInstall 返回错误中止，release-dev 在中文界面沙箱测试变体中实测退出码为 7；8 安装失败；其他见官方说明）；失败时脚本日志含 <code>WINFSP MSI FAILED</code> 等错误行，不显示成功。正式管理员包未实机运行，退出码以 Inno 及 INSTALL.md 为准。
- 当前签名现状：**应用 exe 与安装器均未做 Authenticode 签名**，UAC 可能显示“未知发布者”；官方 WinFsp MSI 保留其原始签名。请核对哈希后运行，不要绕过安全提示。
- **验证范围提醒**：正式管理员安装、真实 <code>msiexec</code> 安装 WinFsp、真实 UAC/Program Files/HKLM 卸载项/公共开始菜单在本开发会话**未执行**（非管理员）。已做的是：最终 Setup <code>baf4d56a…</code> 由 release-dev 以 Inno 7.2.0-preview-1 两次生产构建同哈希并同步最终 <code>payload-lock.json</code>；最终载荷哈希/沙箱回归为发布团队证据（<code>target/t8-evidence/final-ui4-sandbox-regression.json</code>：安装/检测 WinFsp 2.2 跳过/模拟 MSI 失败/快捷方式/卸载默认保留与显式清理/Run 白名单等控制流，不是正式发行包管理员安装）；旧 Setup <code>2876…</code> 的 verifier 静态复核属历史。最终 Setup 的独立复核归 t9-S4，详见第 13 节与 [INSTALL.md §8–9](installer/assets/INSTALL.md)。在真实管理员测试机上的手动验收命令见该说明 §9（本会话未执行）。

### 4.3 升级

- 再次运行新版安装程序：Inno 以固定 AppId 识别旧版、保持同一安装目录，拒绝 <code>/DIR=</code> 改到不同目录，拒绝降级；替换应用文件与卸载项，更新开始菜单快捷方式。
- **保留用户数据**：不删除、不重置 <code>%APPDATA%\WinWebDAV</code> 的 <code>config.json</code>、<code>secrets\*.dpapi</code>、<code>mounts.json</code>、<code>ui.json</code>。旧 v1 配置/密文/mounts 直接复用；不自动把旧 WebClient 映射转成 WinFsp，也不因升级自动 5C 重挂旧映射。
- **自启**：安装/升级从不写、改或重新启用 <code>HKCU\...\Run\WinWebDAV</code>。先前由应用勾选的值若指向同一安装路径继续有效；安装器不允许更改安装目录，因此不会静默留下失效旧路径。未勾选则仍不存在。
- 升级时若应用正在运行，Inno 使用 Windows Restart Manager 标准文件占用流程请求/提示正常关闭（<code>CloseApplications=yes</code>、<code>RestartApplications=no</code>）；正常关闭 GUI 会安全卸载本实例虚拟盘。静默升级/卸载前建议先正常退出 GUI 与前台 CLI。

### 4.4 卸载与数据策略

入口：Windows“设置 → 应用 → 已安装的应用”中的 WinWebDAV（或安装目录 <code>unins000.exe</code>）。

~~~powershell
# 交互卸载（默认保留用户数据）
& "$env:ProgramFiles\WinWebDAV\unins000.exe"

# 无界面卸载；未传 /CLEANUSERDATA=1 时保留用户数据（管理员，正常 UAC）
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/LOG="C:\Temp\ww-inno-uninstall.log"' -Verb RunAs -Wait

# 仅当明确要同时删除本应用用户数据时（不可恢复）：卸载器识别 /CLEANUSERDATA=1
Start-Process -FilePath "$env:ProgramFiles\WinWebDAV\unins000.exe" -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/CLEANUSERDATA=1','/LOG="C:\Temp\ww-inno-uninstall-clean.log"' -Verb RunAs -Wait
~~~

| 项目 | 默认卸载行为 |
| --- | --- |
| 程序与安装器资产 | 删除安装目录中由安装器安装的 exe、LICENSE、INSTALL、声明、许可、<code>vendor\winfsp</code> 的 MSI 副本、<code>unins000.*</code>、卸载注册项、公共开始菜单本应用快捷方式与空文件夹。只删自己安装的文件；用户放入的未知文件/非空目录保留并在日志说明 |
| 共享 WinFsp | **永不卸载、不删除其文件/服务/注册项**；日志记录 <code>WINFSP KEEP</code>。需要移除时请自行走官方 WinFsp 卸载流程 |
| 当前用户自启值 | 只读 <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run</code> 的 <code>WinWebDAV</code>；仅当 REG_SZ 解析出的 exe 路径等于本安装目录 <code>WinWebDAV.exe</code> 时才删除。其它值、其它路径同名值保留。若以另一个管理员账户提权卸载，只清该管理员 hive；原用户的残留值需手动删除（或由原用户运行应用取消勾选） |
| 用户数据 <code>%APPDATA%\WinWebDAV</code> | **默认保留**（<code>config.json</code>、<code>mounts.json</code>、<code>ui.json</code>、<code>secrets\*.dpapi</code>），重装/升级可复用。该目录含账号 URL 与 DPAPI 密文（无明文密码），不再需要时可在确认后手动删除整个目录 |
| 显式 <code>/CLEANUSERDATA=1</code> | 仅卸载器识别（大小写不敏感，<code>=true</code> 等价，<code>=0</code>/<code>=false</code> 不清理）。严格限于当前用户（或沙箱）<code>%APPDATA%\WinWebDAV</code>：白名单 <code>config.json</code>、<code>mounts.json</code>、<code>ui.json</code>、应用原子写遗留临时文件模式（<code>.config.json.*.tmp</code>、<code>.mounts.json.*.tmp</code>、<code>.ui.json.tmp-*</code>）、<code>secrets\*.dpapi</code>。检查重解析点：根若是 junction/symlink 整体拒绝；<code>secrets</code>/文件是重解析点则跳过并报告；不跟随目录到外部；未知文件/其它后缀/子目录保留，只移空目录。不删 WebDAV 服务器文件、外部映射、他人网络位置快捷方式；异常残留的 <code>WinWebDAV (盘符).lnk</code> 可在 Explorer 手动移除。结果写 <code>%TEMP%\WinWebDAV-Uninstall.log</code> |
| 运行中的 GUI/CLI | 标准 Restart Manager 文件占用流程；前台 CLI WinFsp 宿主请先在该终端 Ctrl+C 正常退出。卸载器不跨进程卸载别的进程虚拟盘、不强杀 |

> 卸载的默认保留/显式清理行为由 release-dev 沙箱变体最终回归团队证据覆盖；正式管理员卸载未由 verifier 实机执行（AC-V2-29 未验证）。在专用测试机按 [INSTALL.md §9](installer/assets/INSTALL.md) 手动验收后再删除真实数据。

---

## 5. GUI 快速开始（四页主题界面）

最终 GUI（<code>a2704bd7…</code>）是原生 Win32 四页应用：左侧品牌标题/副标题 + 四个 owner-draw 导航（真实 <code>BUTTON</code> 类，当前页品牌蓝底白字、未选中浅灰蓝底深字、键盘焦点虚线），右侧内容区按页显示；顶部标题与底部状态条/状态标签**跨页始终可见、切页不清空状态消息**。窗口 1000×760 DIP，卡片分组、主副标题与提示灰，支持 96/120/144/168/192 DPI 布局。控件只创建一次，切页用 <code>ShowWindow</code> 仅显示当前页；隐藏页不参与命中/Tab。默认显示**首页**。普通启动显示主窗口，不执行自动重挂；带 <code>--minimized-to-tray</code> 启动隐藏到托盘并按第 9 节执行 5C。

| 导航顺序 | 页面 | 功能与操作 |
| --- | --- | --- |
| 1 | **首页**（仅连接 WebDAV） | 只放核心连接功能：已保存配置选择/新建配置、配置名、URL、盘符（自动或指定 D:–Z:）、用户名、密码（掩码）、“记住密码（使用当前用户 DPAPI 加密保存）”、连接、保存配置、删除配置及提示。默认挂载方式/关闭偏好在“设置”；列表/自启/许可不在首页显示也不可命中。只有实际连接成功且显式勾选时才保存新输入密码；取消记住/保存/身份变化按 v1 规则清除旧密文。回车仅在首页触发连接。 |
| 2 | **挂载**（驱动器管理） | 只读驱动器列表真实五列（盘符、方式、归属、真实容量文字、远程名）；**刷新**重新读取统一列表与 WinFsp 可用性；**断开**只卸载本应用自有且归属匹配的挂载（外部映射/其他进程虚拟盘不可断开）；**切换到此盘（资源管理器）** 在资源管理器中打开当前选中的本应用自有挂载盘。列表**双击**或选中后按 **Enter** 同样走快捷切换并复用原归属校验；无选中时“断开/切换”禁用。快捷切换绝不自动断开其他盘。 |
| 3 | **设置** | ① 默认挂载方式（WinFsp/WebClient）与 ui.json 初值一致；更改即尽力原子保存，失败回滚下拉选择并提示，本次仅保留旧值；② “登录 Windows 后自动启动（最小化到托盘）”原生复选框（默认未勾选，仅用户显式操作写/删 HKCU Run，详见 §9）；③ 关闭按钮行为**三单选**：<b>每次询问 / 最小化到托盘 / 直接关闭</b>，选择即尽力保存 <code>close_action</code> 并同步托盘菜单“关闭时每次询问”勾选状态；保存失败回滚单选并提示；托盘菜单恢复询问也回写同一设置并同步单选。关闭弹窗“记住我的选择”、取消不改写、失败回退每次询问等语义不变（§8）。 |
| 4 | **关于**（仅本页可见） | 只读展示四行许可声明（见 §15：完整 WinFsp 版权句、官方仓库可读/可点击链接、区分自身源码 MIT 与发行二进制含 LGPL-3.0-only 组件、WinFsp 独立第三方/完整声明见安装目录）；另列 **项目仓库**、**作者 GitHub 主页**、**winfsp-rs 上游** 三个固定编译期 HTTPS 链接，以及只读可滚动详情框——编译期内嵌**完整** <code>THIRD-PARTY-NOTICES.txt</code> 与结构化摘要（著作权、MIT、WinFsp GPLv3+FLOSS、winfsp 与本地修改的 winfsp-sys 等 LGPL-3.0-only 组件、上游/源码/声明、Rust 依赖、Inno Setup 7、不能称仅 MIT）。离线可读；链接仅用户实际点击才打开，探针不点击外部链接。 |

常用流程：

1. **首次挂载**：启动 → 首页填写 URL/用户名/密码/盘符（可先用默认 WinFsp）→ 点击“连接”。WinFsp 模式先校验输入与凭据、探测 WinFsp/选盘/根 PROPFIND 预检后启动虚拟盘；成功后在“挂载”页看到盘符、模式与容量真实文字，资源管理器出现本地磁盘（如 <code>WinWebDAV (Y:)</code>）。WebClient 模式成功另创建网络位置快捷方式（仅该模式）。HTTP 需风险确认，取消不挂载；不绕过 TLS。
2. **查看/管理**：切到“挂载”刷新；选中本应用自有盘点“切换到此盘”、双击列表项或按 Enter 打开资源管理器；点“断开”只卸载该盘；关闭行为见 §8。外部映射/外部本地卷只读展示或忽略，绝不由本应用断开。
3. **调整默认设置**：切到“设置”改默认挂载方式、自启或关闭行为；即时保存失败会回滚并提示；托盘菜单与设置页保持同步。WinFsp 不可用时的错误/显式切换提示见 §6。
4. **查看许可与声明**：切到“关于”阅读四行声明、项目/作者/上游链接及内嵌完整第三方声明；CLI 用户见 §10 的 <code>--version</code>/<code>--help</code> 公告。
5. **键盘**：Tab 只在当前页可操作控件间循环；隐藏页不参与；Enter 在首页触发连接、在挂载列表触发快捷切换、在按钮/单选/导航上激活对应控件，非首页其他 Enter 不会误触隐藏的连接；Esc/关闭按钮/托盘策略保持。

**四页截图**（platform-dev 用 PrintWindow 生成的非空 PNG，位于 [docs/images/ui-four-pages](docs/images/ui-four-pages/)；供查看主题布局，非人工逐像素审美验收）：

| 首页 | 挂载 |
| --- | --- |
| ![四页 GUI 首页：连接 WebDAV](docs/images/ui-four-pages/01-home.png) | ![四页 GUI 挂载页：驱动器列表与管理](docs/images/ui-four-pages/02-mount.png) |

| 设置 | 设置保存失败回滚 | 关于 |
| --- | --- | --- |
| ![四页 GUI 设置页](docs/images/ui-four-pages/03-settings.png) | ![设置保存失败回滚提示](docs/images/ui-four-pages/03b-settings-rollback.png) | ![四页 GUI 关于页：许可声明与链接](docs/images/ui-four-pages/04-about.png) |

**托盘**仍提供“显示主窗口”、只读挂载状态、恢复“关闭时每次询问”和“退出”（§8）；四页界面与托盘/关闭/自启探针的实测范围与未验证项见 §13。

> 快速环境自检（只读，不挂载）：
>
> ~~~powershell
> .\dist\winwebdav-cli.exe --version   # 首行 winwebdav-cli 0.2.0，空行后为许可公告（多行，见 §10）
> .\dist\winwebdav-cli.exe status      # 首行 WINFS<TAB>available<TAB>2.2
> ~~~
>
> 若 <code>unavailable</code> 见第 14 节。本机管理员/服务状态可用 <code>Get-Service WinFsp.Launcher</code> 只读检查。

---

## 6. 挂载模式：默认 WinFsp 与显式 WebClient 回退

<code>MountMode</code> 只有两个显式值：<code>WinFsp</code>（默认，应用内虚拟盘）与 <code>WebClient</code>（系统 WebClient 重定向器兼容回退）。**没有自动模式，也没有静默回退。**

| 维度 | WinFsp（默认） | WebClient（显式兼容回退） |
| --- | --- | --- |
| 数据面 | 应用进程内 <code>winwebdav-fs</code> → HTTPS（或显式允许的 HTTP）直连 WebDAV | Windows WebClient（WNet）→ WebDAV |
| 资源管理器/系统识别 | 本地卷/本地固定盘：<code>WinWebDAV (Y:)</code> Type Local Disk，<code>GetDriveTypeW=3</code>，<code>Win32_LogicalDisk</code> DriveType 3；不是 WNet 映射 | 网络驱动器：<code>GetDriveTypeW=4</code>，WNet 远端为 WebDAV UNC；另在当前用户 <code>Network Shortcuts</code> 创建 <code>WinWebDAV (X).lnk</code> → <code>X:\</code> |
| 运行时依赖 | 官方 WinFsp 2.2.x（已安装）；不依赖 WebClient 服务/策略 | WebClient 服务/mpr.dll；不依赖 WinFsp |
| 状态文件 | 不读写 <code>mounts.json</code>，不新增映射记录；不创建网络位置快捷方式；GUI 仍只维护自己的 ui.json/Run | v1 语义：成功写 <code>mounts.json</code>、归属匹配才可卸载、失败保留记录/回滚、快捷方式按本应用命名清理 |
| 容量 | 2A：RFC 4331 有效 → Known；否则 Unknown，卷信息 total=free=0，不回退本地盘 | 应用不读取服务端配额，GUI/统一视图显示 <code>容量未知（WebClient 兼容模式不读取服务端配额）</code>；CLI 兼容模式不打印容量；Explorer/WMI 可能显示本地 C: 风格伪值，不能当真实容量 |
| 生命周期 | 虚拟盘随托管进程存活；GUI 退出安全卸载自有盘；CLI 默认前台常驻，Ctrl+C 安全卸载后盘符消失 | 映射由 Windows 会话保持；CLI 一次性进程退出后映射保留，直到显式卸载/注销/重启；GUI 显式退出只断开本实例创建并归属匹配的 WebClient 映射 |
| CLI | <code>mount</code> 省略 <code>--mode</code> 或 <code>--mode winfsp</code>：前台常驻，成功三行输出 | <code>--mode webclient</code>：v1 一次性退出、单行输出、映射保留 |
| 适用 | 日常默认；需要真实配额、本地盘语义、减少 WebClient 策略限制时 | 未安装 WinFsp 但需临时兼容、旧脚本/排障、验证 v1 行为；受 WebClient 策略/约 50 MB/方法兼容限制 |

### 6.1 “不静默切换”的精确行为

- **WinFsp 模式失败**：
  - 输入校验（URL/协议、HTTP 门禁、用户名/密码、已保存密码 DPAPI 解密与身份校验）沿用 v1 错误码，且发生在 WinFsp 可用性检查之前。
  - WinFsp 2.2 未安装、加载失败、驱动不可用或版本不是 2.2.x → <code>ERROR\tWINFS_UNAVAILABLE\t…</code>（核心 <code>ErrorCode::WinFspUnavailable</code>），GUI 状态/错误区显示中文原因与两条出路：安装官方 WinFsp 2.2 后重试，**或由用户显式**把挂载方式切到 WebClient 兼容模式。不会自动改下拉框、不会自动重试 WebClient、不会调用 WNet、不会写 mounts.json。
  - WinFsp 可用但认证/网络/盘符占用/文件系统等失败 → 相应既有错误（<code>AUTHENTICATION_FAILED</code>、<code>NETWORK_ERROR</code>、<code>DRIVE_IN_USE</code>、<code>MOUNT_FAILED</code> 等）；仍是 WinFsp 模式失败，不切换。
- **WebClient 模式失败**：沿用 v1 返回 <code>WEBCLIENT_UNAVAILABLE</code> 等；不自动改用 WinFsp。用户可手动切到 WinFsp 后重试。
- **CLI**：<code>--mode</code> 仅 <code>mount</code> 接受，大小写精确为 <code>winfsp</code>/<code>webclient</code>，省略默认 <code>winfsp</code>；其它值/缺值/重复冲突为用法错误退出 2。CLI 不读取 ui.json，环境变量不能隐式改模式。
- **GUI 默认偏好**：<code>ui.json.default_mount_mode</code> 缺省/缺失为 <code>winfsp</code>；用户切换下拉框时立即尽力保存，保存失败只提示、本次选择仍有效。5C 自动重挂按每条记录自身的 mode，不随默认偏好改变。
- **5C**：自动重挂只尝试记录的模式；<code>WINFS_UNAVAILABLE</code> 只非阻塞提示并保留记录，绝不改走 WebClient。

### 6.2 盘符与所有权

- 两种模式都只接受 D:–Z:（单个 ASCII 字母，可带一个冒号，大小写均可，规范为大写）；显式盘符被任何本地卷/光驱/可移动盘/外部映射/其他虚拟盘占用 → <code>DRIVE_IN_USE</code>；自动模式从 Z 到 D 降序取第一个空闲候选，无则 <code>NO_FREE_DRIVE_LETTER</code>。
- WinFsp 管理器只卸载自己表内创建的虚拟盘（<code>Mounted</code>，或主机线程异常退出后的 <code>Failed</code> 仅回收表项）。本进程看不到/不会停止另一进程托管的虚拟盘，也不会触碰外部映射或任意本地卷：<code>unmount</code> 目标为外部卷时返回 <code>NOT_MANAGED</code>，盘符不存在返回 <code>NOT_CONNECTED</code>。本轮测试默认使用空闲非 Z 盘符（如 Y:/X:/V:），从未操作既有 Z: 或用户其他卷。
- 既有的外部映射（如机器原有的 Z:）与外部本地卷始终只读保护。v1 迁移来的旧 WebClient 映射不会被自动转成 WinFsp 或接管；在 WebClient 模式下按 v1 规则显示/卸载。

---

## 7. 容量策略 2A：真实配额、未知与 Explorer 限制

应用内 WinFsp 引擎在 PROPFIND 中请求 RFC 4331 的 <code>DAV:quota-used-bytes</code> 与 <code>DAV:quota-available-bytes</code>。**只有同一成功 <code>DAV:propstat</code> 中两项都出现且都解析为合法 u64、相加不溢出且总量大于 0** 时，才报告：

- <code>total_bytes = used + available</code>；
- <code>used_bytes = used</code>；<code>free_bytes = available</code>（恒有 free + used = total，均为服务端报告的快照）。

其它所有非 Known 情形对外一律为 **Unknown**；应用**绝不**用 0、<code>u64::MAX</code>、固定占位、C:/D:/E: 等本地盘容量或过期缓存填充真实值。

### 7.1 最终实现的严格解析与 D2/M1 修复（2A）

- **最终源码已修复**：相对旧冻结 <code>f914…/d33…</code>，最终源码 <code>crates/winwebdav-fs/src/dav.rs</code> 已按 [ADR-0003 §6.1](docs/adr-0003-winfsp-v2.md)（第 400 行）与 [requirements-v2.md](docs/requirements-v2.md) FR-V2-20/AC-V2-14 重写 RFC 4331 配额解析（t11 审查指出的 **M1** 与旧快照的 **D2** 均在最终源码修复并进入最终 GUI <code>a270…</code>/CLI <code>f064…</code>）：
  - **范围与命名空间**：只检查 <code>DAV:</code> 命名空间元素（含 <code>DAV:multistatus</code>），不把其它命名空间同名元素当配额；只评估**根资源**对应的 <code>DAV:response</code>（按请求 target 的 href 匹配，找不到才退回首个响应），子目录/其它子响应即使返回合法配额也不作为整卷容量；只取根响应内成功 HTTP 状态的 <code>DAV:propstat</code>，两个属性必须来自同一成功 propstat 下直接 <code>DAV:prop</code> 的直接 <code>DAV:</code> 子元素，不跨 propstat/响应拼接。
  - **严格数值**：值去首尾 ASCII 空白后必须全部为 ASCII 数字（空元素不算 0；<code>+100</code>、负数、小数、非数字、混合文本、嵌套元素均非法；溢出 <code>u64</code> 为非法）。仅同一成功 propstat 两项都合法、<code>checked_add</code> 成功且 <code>total&gt;0</code> → <code>Known{total_bytes=used+available, free_bytes=available, used_bytes=used}</code>。
  - **内部 Unknown 原因（已与冻结契约对齐）**：两边都有合法数字但未形成同一成功 propstat 的有效配对（被拆散/溢出/total==0）→ <code>Invalid</code>；仅一边有效（另一边缺失、空或非法）→ <code>Incomplete</code>；两边都无有效数字但存在非空非法内容 → <code>Invalid</code>；两属性都缺失或为空（含一缺失一空）→ <code>NotProvided</code>。全部对外仍返回同一 <code>容量未知（服务端未提供配额）</code>，卷信息 total/free=0。
- **历史 D2/M1 记录**：旧冻结 <code>f914…/d33…/2876…</code> 的 <code>dav.rs</code> 曾有两节点均为空或一空一值错记 <code>Invalid</code> 等 D2 偏差（以及 t11 review-v2 的 M1 更宽解析问题）；旧 README <code>811fb71c…</code> §7.1 曾作为低影响已知偏差披露，verifier t9-S1 据此把**旧快照**的 AC-V2-14 记 PASS（受限）。这些只对旧物成立并保留为历史；**最终交付已换为修复后的新源码/新二进制，旧偏差不再代表当前实现**。修复的最终复审由 t11/verifier 新结论确认，本 README 不自行改判。
- **测试与证据**：最终 <code>dav.rs</code> 单测更新为符合契约的期望并新增 M1/D2 表驱动回归（非 DAV 命名空间、child-only quota、root absent child valid、根优先、属性拆多个 propstat、<code>+100</code>、两空、一空一值、一非法一值、溢出/0 等）；最终源码 <code>cargo test --workspace --locked --offline</code> 报告 **246 passed / 0 failed**（含 fs 37 项）。对最终 CLI 候选 <code>f064…</code> 的 verifier 独立 E2E 73/73 与旧报告 Known/7 种 Unknown 外部观察保持相同文案/卷信息；真实服务 Known 仍不可得（仅合成夹具/单测）。

### 7.2 精确文字

| 状态 | GUI 托盘/状态区、CLI <code>CAPACITY</code>/<code>status</code> 的真实文字 |
| --- | --- |
| Known（例：used=268,435,456；available=805,306,368） | <code>容量：总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB</code>（IEC 二进制单位；B 无小数，KiB/MiB/GiB/TiB 两位小数；总计/已用/可用顺序固定） |
| Unknown（服务端未提供/不完整/非法） | <code>容量未知（服务端未提供配额）</code> |
| WebClient 兼容模式（含外部 WNet 映射） | <code>容量未知（WebClient 兼容模式不读取服务端配额）</code> |

GUI 对未知容量的自有 WinFsp 盘还会提示：<code>容量未知时资源管理器可能不显示容量条或显示 0 字节，那不是网盘真实容量；本应用不会用本地盘容量或占位值冒充。</code> CLI 的 <code>--mode winfsp</code> 在挂载成功后打印 <code>CAPACITY\t&lt;上述文字&gt;</code>；<code>webclient</code> 兼容模式保持 v1 输出、不打印容量数字，避免误报。

### 7.3 卷信息、系统工具与 Explorer 的实际表现（实测记录）

t9 用受控回环 WebDAV 夹具分别设置根 PROPFIND 配额属性，经旧冻结 CLI <code>d33…</code> 在 WinFsp 模式挂载到 Y: 观察；verifier 在 t9-S3 又用最终 CLI 候选 <code>f064…</code> 独立复跑同一独立回环 E2E（73/73 PASS，含 Known 与 7 种 Unknown、读写/三方哈希/卸载清理）。下表为受控夹具外部观察（absent Unknown 主场景省略 <code>--mode</code> 验证默认即 winfsp，Known 及其余受控 Unknown 场景显式 <code>--mode winfsp</code>）：

| 观察面 | Known 夹具（used=256 MiB，available=768 MiB） | Unknown（无配额属性或 7 种无效情况） |
| --- | --- | --- |
| CLI <code>CAPACITY</code> | 真实文字“总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB” | <code>容量未知（服务端未提供配额）</code> |
| <code>GetDiskFreeSpaceExW</code> total / free / available | 1,073,741,824 / 805,306,368 / 805,306,368 | 0 / 0 / 0（无容量哨兵，不是真实容量） |
| WMI <code>Win32_LogicalDisk</code> Size / FreeSpace | 1,073,741,824 / 805,306,368 | Size=0，FreeSpace=0 |
| <code>Get-PSDrive</code> Used / Free | 268,435,456 / 805,306,368 | Used=0，Free=0 |
| Shell“此电脑”/DriveType | <code>WinWebDAV (Y:)</code>，Type Local Disk，DriveType=3 | 同左，Local Disk |
| <code>Get-Volume</code> | **不返回 Y:**（该 cmdlet 未列出此 WinFsp 卷） | 同样不返回 Y: |

逐项测试的 Unknown 情形：absent、两项空元素、仅 used、仅 available、used 非数字、used=0 且 available=0、两项均为合法 u64 但 used=u64::MAX 且 available=1 导致 used+available 溢出；全部输出固定未知文案且卷信息 0/0，绝不读取 C:/D:/E: 容量填充。Known 数值从服务端配额一路贯通到 CLI 文案、WinFsp 卷信息、<code>GetDiskFreeSpaceExW</code>、<code>Get-PSDrive</code>、WMI，证明非本地盘派生。

**真实 123pan 的证据边界（团队历史证据，仅旧冻结 CLI <code>d33…</code>；最终 CLI f064… 未重跑真实服务）**：授权 123pan 的 PROPFIND 对配额属性返回空/不提供（ADR-0002 与 t3/t4 团队实测）。此前队长在运行时提供授权凭据，经**旧冻结** CLI <code>d33a1743…</code>（不是最终 <code>f064eea7…</code>）在隔离 APPDATA、WinFsp 模式挂载到 V:：容量显示 <code>容量未知（服务端未提供配额）</code>/零卷信息；读取经 HTTP 预置的 3750 B 种子；写入 2048 B 新文件且远端字节一致；Ctrl+Break 后 exit 0、<code>UNMOUNTED</code>、V: 消失；清理后根条目恢复 75。这是团队运行时证据，verifier 未获真实凭据、未独立复跑，也未取得真实 123pan 的 Explorer/WMI/Get-PSDrive 原始快照。**最终重打包的 <code>f064…</code>/<code>a270…</code>（含 M1–M4/D2 源码修复）尚未在真实授权 123pan 上重跑；verifier 对最终 CLI 候选的独立 73/73 E2E 是本地受控回环夹具结果。** 因此真实服务项仍为未验证/团队历史证据，不能写成最终实机全部通过。真实 123pan **不提供**非零 Known 配额，Known 路径仅由合成受控夹具与单测验证。

**Explorer 限制（重要）**：

- Unknown 时应用向 WinFsp 报 total=0/free=0；资源管理器/Windows 工具可能**不显示容量条、显示 0 字节、显示空/不可用**，显示方式随系统版式而异。本会话未对 Explorer 图形容量条截图（无 CUA）；但 <code>Get-PSDrive</code>/WMI 的 0 已证明是哨兵而非真实容量。**不要把 0 字节当成网盘真实容量，也不要因 <code>Get-Volume</code> 无条目就推断挂载失败**（Shell/DriveType/PSDrive/WMI/盘符访问均正常）。
- **WebClient 对照**：挂载 X: 时 Windows 报告的 <code>Get-PSDrive</code> Used≈181.97 GB、Free≈32.79 GB、WMI Size≈214.75 GB、FileSystem=FAT 等是 WebClient/本地系统盘风格伪值（夹具未提供任何配额），与应用无关。本应用在 WebClient 模式只显示兼容模式未知文案，绝不把 Explorer/WMI/PSDrive 数字读入或称为真实。v1 的 ADR-0002 记录同一类 123pan C: 回退现象。
- **唯一可信的真实容量来源**是服务端 RFC 4331 两项同时合法时的应用报告（GUI 托盘/状态区、CLI <code>CAPACITY</code>/<code>status</code>）。Explorer 的容量条是否出现、WMI/PSDrive 数字均只作 OS 显示观察，不作为 2A 真值。

---

## 8. 托盘、关闭弹窗、记住选择与恢复

### 8.1 原生托盘图标与菜单

- 进程运行期间（无论普通启动还是 <code>--minimized-to-tray</code>）在任务栏通知区域有原生 Win32 托盘图标（<code>Shell_NotifyIconW</code>，NIM_ADD/MODIFY/DELETE）；退出时移除（NIM_DELETE）。Explorer 重启后通过 <code>TaskbarCreated</code> 恢复图标。提示与菜单只含盘符/模式/容量文字，不含账号、密码、令牌或远程 URL。
- **双击托盘图标**或右键菜单“显示主窗口”恢复并前置主窗口（隐藏时 <code>SW_SHOW</code>，已最小化时 <code>SW_RESTORE</code>）。
- **右键菜单**（原生 <code>TrackPopupMenu</code>）包含：
  1. <code>显示主窗口</code>（默认项）；
  2. 只读挂载状态区：无挂载时显示 <code>未挂载任何盘符</code>；有挂载时逐项显示如 <code>Y:（WinFsp）容量未知（服务端未提供配额）</code>、<code>Y:（WinFsp）容量：总计 …，已用 …，可用 …</code>、WebClient 项显示其兼容模式未知文案。状态项只读，不触发卸载；
  3. <code>关闭时每次询问</code>（复选项/设置入口）：选择后立即把 <code>close_action</code> 恢复为 <code>"ask"</code> 并原子保存；保存失败会提示，本次内存值恢复，但下次启动可能仍按旧设置；
  4. 分隔线后的 <code>退出</code>：走统一安全退出（不弹关闭选择框、不额外询问是否记住）。
- 若启动时托盘图标创建失败导致隐藏模式完全不可见，应用会回退显示主窗口并提示，而不是留下无入口的隐形进程（该回退路径仅有代码/单测覆盖，未注入真实失败验证）。自动重挂失败的提示使用托盘气泡（<code>NIF_INFO</code>/NIM_MODIFY）与主窗口状态区，不弹模态框阻塞。

### 8.2 点关闭按钮时的行为

关闭主窗口不等于退出进程。只有显式安全退出完成或致命启动错误才结束消息循环并移除托盘图标。点击主窗口关闭按钮（<code>WM_CLOSE</code>）按 <code>close_action</code> 处理：

| <code>close_action</code> / 状态 | 行为 |
| --- | --- |
| 挂载/卸载/安全退出进行中 | 不弹关闭选择；忽略或提示操作进行中；不会并发启动第二次退出 |
| <code>minimize_to_tray</code> | 不弹窗，立即隐藏到托盘（<code>SW_HIDE</code>，无任务栏按钮）；进程、消息循环、托盘与全部挂载继续运行，不卸载、不清自动重挂记录 |
| <code>exit</code> | 不弹窗，直接进入 8.3 安全退出 |
| <code>ask</code>（含 ui.json 损坏/不可写的回退） | 弹原生 Win32 任务对话框（<code>TaskDialogIndirect</code>），按钮：<b>最小化到托盘</b>、<b>直接关闭</b>、<b>取消</b>，以及复选框 <b>记住我的选择</b>（默认未勾选）；默认按钮与 Esc/标题栏关闭均为取消 |

- 选“最小化到托盘”或“直接关闭”时若勾选“记住我的选择”：先尝试把对应值 <code>minimize_to_tray</code>/<code>exit</code> 原子写入 ui.json，再按所选动作执行；保存失败时本次动作仍执行，但内存回退为每次询问并给出非阻塞提示，下次仍询问。不勾选时本次按选择执行、设置仍保持 <code>ask</code>。
- 选“取消”或 Esc：窗口保持/恢复可见，不退出、不卸载；即使用户勾选了复选框也**绝不保存**。
- 只有最小化到托盘/直接关闭可被记住；取消、默认值或对话框 API 失败不会被写成记忆值。
- **恢复为每次询问**：在“设置”页关闭行为三单选选回“每次询问”，或点托盘菜单 <code>关闭时每次询问</code>（两者即时同步并尽力保存 <code>close_action="ask"</code>），或编辑 ui.json 设为 <code>"ask"</code>。恢复后下一次点关闭按钮会再次弹三选一对话框。设置页单选/托盘勾选由统一 sync 逻辑保持一致；保存失败会回滚并提示，不改已有挂载。

### 8.3 统一安全退出（直接关闭 / 托盘退出）

1. 进入“正在安全退出/正在断开”状态，后台线程调用核心 <code>shutdown()</code>；UI 继续响应重绘，忽略重复关闭请求。
2. <code>shutdown()</code> 只处理**本 GUI 实例自己创建且仍属于自己的挂载**：全部自有 WinFsp 虚拟盘（含异常后仅回收表项）与本实例成功挂载的 WebClient 映射。外部映射、其他进程/其他软件的虚拟盘、旧 v1/CLI 创建的映射不在本实例账本，不触碰。
3. 全部卸载成功（<code>failed</code> 为空）：清空 ui.json 的 <code>auto_remount</code> 为 <code>[]</code> 并保存（保留 <code>close_action</code>/<code>default_mount_mode</code>；清理结果写入失败会提示可能下次仍按旧记录重试，但不把卸载失败说成成功），移除托盘图标、销毁窗口、正常退出 0。
4. 任一卸载失败（例如 WebClient 断开被拒、WinFsp 停止失败、归属状态文件损坏）或 <code>shutdown()</code> 整体错误：**不退出、不清空自动重挂记录、不移除托盘图标**；恢复/显示主窗口并显示每个失败盘符/模式/中文原因。请关闭占用文件的程序后重试退出，或取消继续使用。不会静默强杀或报告“安全退出成功”。
5. 显式单盘“断开”调用 <code>unmount_v2</code>：成功只移除对应配置的自动重挂记录；失败保留记录并显示错误，不退出。

**为什么直接关闭后下次不会自动恢复？** <code>auto_remount</code> 表示“最后一次已知仍在使用、期望下次登录恢复的挂载意图”。显式退出（直接关闭或托盘退出）已经安全卸载了本实例盘符，因此成功后清空意图，下次登录只启动到托盘、不自动重挂。只有 **Windows 注销/关机/重启导致的会话结束、崩溃、强杀/断电等未经过显式退出清理的终止**才保留记录成为下次 5C 的输入。若希望下次登录自动恢复，正常用法是**最小化到托盘保持运行，直到 Windows 注销/关机/重启**（而非先直接关闭应用）；或用 <code>--minimized-to-tray</code> 在异常终止后恢复。此语义为 ADR-0003 §9.4 冻结契约。

### 8.4 Windows 注销 / 关机 / 重启

收到 <code>WM_QUERYENDSESSION</code> 不弹关闭选择、不阻止会话结束；<code>WM_ENDSESSION</code> 时不弹任何阻塞对话框、不改 close_action、**不清空 auto_remount**；尽力在系统时限内停止自有虚拟盘、移除托盘图标后让进程结束。即使来不及完成，进程终止会使应用内虚拟盘消失，Windows 会话结束清理网络映射；挂载成功时已写入的自动重挂记录保留供下次登录使用。

---

## 9. 开机自启与 5C 自动重挂

### 9.1 开机自启注册表契约

| 项目 | 精确值 |
| --- | --- |
| 键 | <code>HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run</code>（仅当前用户 HKCU；不写 HKLM、计划任务、服务或启动文件夹） |
| 值名 | <code>WinWebDAV</code>（REG_SZ，大小写精确） |
| 数据 | <code>"&lt;当前 WinWebDAV.exe 绝对路径&gt;" --minimized-to-tray</code>。路径取当前运行 exe 的 <code>GetModuleFileNameW</code>，用 ASCII 双引号包裹，后跟一个空格与该参数；不含 cmd/PowerShell 包装或其它参数。例：<code>"C:\Program Files\WinWebDAV\WinWebDAV.exe" --minimized-to-tray</code> |
| 默认 | 关闭；安装器与升级从不写该值；首次安装后真实 Run 中不存在 <code>WinWebDAV</code> |

- “设置”页原生复选框文本：<code>登录 Windows 后自动启动（最小化到托盘）</code>，默认未勾选（首页/其他页隐藏；不参与隐藏页命中/Tab）。启动时只读观察：仅当值存在且数据等于“当前 exe 绝对路径加引号 + 空格 + <code>--minimized-to-tray</code>”才显示已勾选；若同名值指向其它路径/参数，显示未勾选并给出提示，不自动改写（除非用户明确勾选）。
- **只有用户显式点击勾选**才写入/更新为上述格式；取消勾选才删除该值（不存在也成功）。写入/删除失败（如拒绝访问）时恢复复选框状态并显示可读错误，不崩溃、不谎称成功。应用只管理这一个值名，不动其它 Run 值。
- 可在命令行手动使用相同的 <code>--minimized-to-tray</code> 启动，效果等同自启入口，无需先写注册表。

### 9.2 <code>--minimized-to-tray</code> 行为

- 启动时不显示主窗口、不创建可见任务栏按钮、不抢前台；仅创建托盘图标并进入消息循环。若托盘创建失败会回退显示主窗口并提示。
- **只有带该参数的启动才执行 5C 自动重挂**；普通无参启动始终显示主窗口、不自动挂载、不写 ui.json 记录（即使 ui.json 中已有合格记录也不重挂；若随后通过显式 clean 退出，会按 8.3 清空全部记录）。
- 用户从托盘恢复主窗口后，关闭按钮仍按 <code>close_action</code> 处理；托盘“退出”仍是显式安全退出。

### 9.3 ui.json 与自动重挂记录

UI 设置文件为 <code>%APPDATA%\WinWebDAV\ui.json</code>，仅 GUI 读写，不含密码/密文/令牌/URL/用户名。完整 schema：

~~~json
{
  "schema_version": 1,
  "close_action": "ask",
  "default_mount_mode": "winfsp",
  "auto_remount": [
    { "profile_id": "p_0123456789abcdef", "mode": "winfsp" }
  ]
}
~~~

- <code>schema_version</code> 仅接受整数 <code>1</code>；<code>close_action</code> 为 <code>"ask"</code>/<code>"minimize_to_tray"</code>/<code>"exit"</code>；<code>default_mount_mode</code> 为 <code>"winfsp"</code>/<code>"webclient"</code>；<code>auto_remount</code> 为数组，每项含 <code>profile_id</code>（<code>p_</code> + 16 位小写十六进制）与 <code>mode</code>（同模式枚举），同一 profile_id 至多一项。**记录只有 profile_id + mode，不保存密码、密文、URL、用户名或盘符**；真实密码只由核心通过当前用户 DPAPI 解密给挂载使用。未知多余字段读取时忽略。
- 缺文件：全部默认（ask / winfsp / 空列表），无提示。缺单个字段按默认。任何已识别字段类型/枚举/条目格式非法、schema 版本不支持、坏 JSON、不可读：**整份无效**，内存全部回退默认，尤其 <code>auto_remount=[]</code>（本次绝不从损坏文件部分自动挂载），启动非阻塞提示、不崩溃、不自动覆盖损坏原文件；用户显式修改设置后才原子写合法新文件。未知字段不导致失效。
- 写失败：保留旧文件不被截断；关闭行为的内存值回退为 <code>ask</code>（本次已选动作仍执行，下次重新询问并提示）；模式偏好保存失败只提示，本次选择仍有效；自动重挂记录写失败会提示可能影响下次恢复，不谎报已保存。写入采用临时文件+原子替换。

### 9.4 5C 自动重挂的严格前提

仅在带 <code>--minimized-to-tray</code> 启动、<code>ui.json</code> 有效且 <code>auto_remount</code> 非空时，后台线程按数组顺序逐项尝试（不阻塞托盘创建/消息循环/窗口恢复，不与用户手动连接并发）：

对每一项 <code>{profile_id, mode}</code>：

1. 调用核心读取已保存配置 <code>get_profile(profile_id)</code>。配置已不存在（<code>PROFILE_NOT_FOUND</code>）→ 不挂载，移除该失效项（尽力保存），托盘/状态区非阻塞提示。
2. <code>has_saved_password == false</code> → **绝不挂载**；不使用空密码、不使用曾经输入但未勾选的密码、不弹输入框。移除记录并尽力保存，非阻塞提示。
3. 配置 URL 为 <code>http://</code>（规范化后非 https）→ **绝不自动挂载**；明文 HTTP 每次都需要显式允许，条目没有也不推定长期同意。移除记录并可非阻塞提示“明文 HTTP 配置不会自动重挂，请手动连接并确认风险”；不弹风险框阻塞启动。
4. 其余（HTTPS + 配置存在 + 有 DPAPI 保存密码）：按配置的 URL、用户名、盘符偏好（Auto→自动 Z→D，Fixed→指定）与 <b>记录中的 mode</b> 构造请求，密码来源为 <code>Saved{profile_id}</code>（仅核心用当前用户 DPAPI 解密）。例如记录 mode=winfsp 时即使默认偏好是 webclient 也只尝试 WinFsp；反之亦然。
   - 成功：纳入本 GUI 实例的可见挂载与退出账本，记录保留（不重复）；可正常手动断开/退出。若目标盘符已被占用（含已有映射/外部盘符）→ 正常挂载失败 <code>DRIVE_IN_USE</code>，不接管、不驱逐已有映射，按失败处理。
   - 失败（<code>WINFS_UNAVAILABLE</code>、<code>WEBCLIENT_UNAVAILABLE</code>、<code>NETWORK_ERROR</code>、<code>AUTHENTICATION_FAILED</code>、<code>CREDENTIAL_PROTECTION_FAILED</code>、<code>DRIVE_IN_USE</code>、<code>NO_FREE_DRIVE_LETTER</code>、<code>CONFIG_CORRUPT</code> 等）：**非阻塞**——托盘气泡（NIM_MODIFY + NIF_INFO）与主窗口状态区显示配置名/模式/中文原因摘要，绝不 MessageBox、不崩溃、不自动切另一模式；**记录保留**（仍标记上次期望，供下次带该项目启动时重试），继续下一项。不实现自动定时重试循环。
5. 自动阶段失败不影响托盘常驻或手动操作；用户手动成功连接同一配置会按实际模式更新记录。

**绝不会自动挂载**：从未实际成功挂载的已保存配置、仅在下拉框选中但未连接的配置、没有保存密码的配置、明文 HTTP 配置、记录缺失/损坏/未知版本的 ui.json、其他用户数据、外部映射、旧 v1 <code>mounts.json</code> 中无 ui.json 记录的映射、其他程序创建的卷。自动重挂不读取旧 mounts.json 作为触发源。

### 9.5 自动重挂记录的维护

| 事件 | 对 <code>auto_remount</code> 的影响 |
| --- | --- |
| GUI 手动或自动挂载成功，对应一个已保存配置，且核心确认该配置 <code>has_saved_password=true</code> | upsert <code>{profile_id, mode=实际成功模式}</code> 并原子保存。若本次是首次勾选“记住密码”：须连接成功后 <code>store_password</code> 成功、确认有保存密码，才写记录；密码保存失败/未勾选则清除该配置旧记录 |
| 直接输入 URL/用户名、无保存配置 | 不记录、不自动重挂 |
| GUI 显式断开成功 | 移除对应配置的记录并保存；失败不改记录 |
| 取消“记住密码”保存成功、密码被清除、删除配置成功 | 移除该配置记录并保存（下次即使有残留也因无保存密码/配置不存在不挂载并清理） |
| 显式安全退出（直接关闭/托盘退出）完全成功 | **清空全部 auto_remount 为 []** 并保存；退出正常 0。有卸载失败则不退出、不清空 |
| Windows 注销/关机/重启（WM_ENDSESSION） | 不弹窗、不改记录；记录保留供下次登录 |
| 崩溃、强杀、断电 | 进程无法清理；上次成功挂载时已写入的记录保留，供下次自启尝试 |
| 自动重挂失败/跳过（无密码、HTTP、配置丢失） | 失败项记录保留；无密码/HTTP/配置丢失项移除；均非阻塞提示 |

**验证现状**：5C 的资格过滤、记录维护、跳过/清理、失败保留、非阻塞与模式不回退由 app L0 表驱动测试与隔离探针（fake core/假 DPAPI）覆盖：探针观察到 3 个不合格项被跳过清理、1 个 WinFsp 项网络失败后非阻塞保留、未回退 WebClient、未写 mounts.json、隐藏托盘存活，随后显式退出清空记录。**真实 WinFsp 成功自动重挂端到端、真实授权网络在登录时自动重挂未验证**；真实 HKCU Run 写入/删除/重启重读未由 verifier 独立实测（见第 13 节）。

---

## 10. CLI v2 用法

<code>winwebdav-cli.exe</code> 是独立控制台程序（版本 0.2.0），与 GUI 共享核心服务但**不读写 ui.json、不写 HKCU Run、不执行 5C**。实际帮助可用 <code>winwebdav-cli.exe --help</code> 查看；以下为冻结语法的摘要。

### 10.1 命令语法

~~~text
winwebdav-cli --help | -h
winwebdav-cli --version | -V
winwebdav-cli list
winwebdav-cli status
winwebdav-cli mount <URL> --username <NAME> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli mount --profile <PROFILE_ID> [--mode winfsp|webclient] [--drive <LETTER>] [--password-stdin | --password-env <VAR>] [--allow-http]
winwebdav-cli unmount <DRIVE>
~~~

- <code>--version</code> / <code>-V</code>（BLK-02 许可公告整改后）：成功 exit 0、stderr 空；stdout **共 7 行 / 651 B**：首行仍精确为 <code>winwebdav-cli 0.2.0</code>，第二行为空行，其后为完整许可公告（见 §15.2）。<code>--version extra</code> 仍为用法错误 exit 2、stdout 空、stderr 单行 USAGE。仅按总字节数/必须恰好一行解析版本的旧脚本应改为读取首行。<code>--help</code>/<code>-h</code>/<code>mount --help</code>：旧帮助全文原样保留，末尾空行后追加同一许可块（候选实测 8593 B，三个入口逐字节相同）。
- <code>--mode &lt;winfsp|webclient&gt;</code>：仅 <code>mount</code> 接受；精确小写；**省略默认 <code>winfsp</code>**；其它值/缺值/重复冲突为用法错误退出 2。CLI 不读取 ui.json，环境变量不能隐式改模式。模式失败绝不自动切换。
- 直接模式必须有 URL 与 <code>--username</code>；配置模式 <code>--profile p_…</code> 与 URL 位置参数互斥且不接受 <code>--username</code>，读取已保存的非敏感 URL/用户名/盘符偏好；未给密码来源时使用该配置的 DPAPI 保存密码（<code>Saved</code>），没有/身份不符返回 <code>SAVED_PASSWORD_UNAVAILABLE</code>，不回退空密码；显式 stdin/env 覆写优先。
- 密码只能来自 <code>--password-stdin</code>、<code>--password-env &lt;VAR&gt;</code> 或核心已保存的 DPAPI 配置；**不接受 <code>--password</code>/<code>-p</code> 等明文 argv**，未知选项不回显其后的值。<code>--password-stdin</code> 读至 EOF 的 UTF-8，仅去掉末尾至多一个 CRLF/LF/CR，其余原样（含空格、Tab、内部换行、非 ASCII）；EOF 为空即空密码。<code>--password-env</code> 原样读取 Unicode 值，不裁剪；变量缺失/非 Unicode 为用法错误。注意环境变量对本用户其他进程可能可读，生产/CI 请用密钥库或受控注入；不要把真实密码写进命令行历史或脚本文件。
- <code>--drive &lt;LETTER&gt;</code>：D:–Z:，可带冒号、大小写均可；省略时配置模式沿用偏好，直接模式自动 Z→D 取第一个空闲。占用返回 <code>DRIVE_IN_USE</code>。
- <code>--allow-http</code>：仅 <code>http://</code> 需要；未带时返回 <code>INSECURE_HTTP_NOT_ALLOWED</code>（不调用后端）；带了且为 http 时在挂载前向 stderr 打印一次 <code>WARNING\tINSECURE_HTTP\t…</code>。HTTP 仍可能受系统策略限制（WebClient 的 <code>BasicAuthLevel</code> 等）；推荐 HTTPS。

### 10.2 mount 的两种行为（重要差异）

**A. 默认/显式 <code>--mode winfsp</code>：前台常驻，不是一次性命令。** CLI 进程自己在进程内托管虚拟盘；成功时 stdout 依次打印三行（UTF-8 + LF，无 ANSI 颜色）：

~~~text
MOUNTED<TAB><盘符><TAB><规范化URL>
MODE<TAB>winfsp
CAPACITY<TAB><容量真实文字>
~~~

例如对不提供配额的服务第三行为 <code>CAPACITY\t容量未知（服务端未提供配额）</code>；受控 Known 夹具为 <code>CAPACITY\t容量：总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB</code>。若为显式允许的 http，stderr 在之前打印且仅打印一次 <code>WARNING\tINSECURE_HTTP\t…</code>。随后进程**持续运行**（不退出、不自动转入后台），虚拟盘由该进程存活；资源管理器/其他程序可正常使用盘符。请按 <code>Ctrl+C</code>（或 Ctrl+Break）触发安全卸载：

- 第一次终止事件：在允许时限内调用核心 <code>shutdown()</code> 卸载本进程自有虚拟盘。成功则 stdout 追加一行 <code>UNMOUNTED\t&lt;盘符&gt;</code>，进程退出 0；盘符、进程消失，隔离 APPDATA 不产生 mounts.json/ui.json。
- 若清理失败：stderr 追加 <code>ERROR\tUNMOUNT_FAILED\t…</code>，退出 1；进程终止后其进程内虚拟盘由系统回收，不留下跨进程卷。第二次 Ctrl+C/关闭控制台/处理超时允许立即终止，不再保证额外输出。
- 脚本/后台运行必须自行保持该前台进程存活（例如受控作业）；不要误以为打印 <code>MOUNTED</code> 后命令已经返回。默认 <code>mount</code> 在测试/演示中会“停在那里服务”，这是设计行为。
- <code>WINFS_UNAVAILABLE</code> 时输出 <code>ERROR\tWINFS_UNAVAILABLE\t中文说明</code> 退出 1，消息提示安装官方 WinFsp 2.2 或显式使用 <code>--mode webclient</code>，不会自动改模式。

**B. <code>--mode webclient</code>：v1 兼容一次性行为。** 成功只向 stdout 输出恰一行 <code>MOUNTED\t&lt;盘符&gt;\t&lt;规范化URL&gt;</code>，进程退出 0；映射由 Windows 会话保持，直到显式 <code>unmount</code>、注销或重启。不打印 <code>MODE</code>/<code>CAPACITY</code>，不误报容量。成功时创建 <code>mounts.json</code> 记录与网络位置快捷方式，失败回滚同 v1。仅 http 允许时 stderr 仍有那一条警告。

**迁移提示（旧 v1 脚本）**：v1 的 <code>winwebdav-cli mount …</code> 默认是一次性 WebClient 挂载；v2 默认已改为 WinFsp 前台常驻。依赖“命令成功后退出、映射保留”的旧脚本必须显式加 <code>--mode webclient</code>：

~~~bash
# 兼容旧行为的 WebClient 一次性挂载（密码从运行时环境读取，不写入 argv/文件）
printf '%s\n' "$WEBDAV_PASSWORD" | ./dist/winwebdav-cli.exe mount https://dav.example.com/dav --username alice --mode webclient --drive W:
./dist/winwebdav-cli.exe list
./dist/winwebdav-cli.exe unmount W:
~~~

> 上面 Linux 风格管道仅示意 stdin 密码来源；在 Windows PowerShell 中可用 <code>--password-env WEBDAV_PASSWORD</code> 或 <code>Get-Content -Raw</code> 管道并按 v1 规则仅去一个行结束符。不要把真实口令写进命令历史。

### 10.3 status（只读摘要）

<code>winwebdav-cli status</code> 不挂载/不卸载/不写任何状态文件，成功退出 0（即使 WinFsp 不可用也退出 0，报告状态）。输出行（字段以真实 TAB 分隔）：

- 首行：<code>WINFS\t&lt;available|unavailable&gt;\t&lt;版本或原因&gt;</code>。可用版本形如 <code>WINFS\tavailable\t2.2</code>（本机实测）；不可用第三列为 <code>NotInstalled</code>、<code>UnsupportedVersion:&lt;found&gt;</code> 或 <code>LoadFailed</code>。
- 随后对统一驱动器列表每项一行，按盘符升序：<code>DRIVE\t&lt;盘符&gt;\t&lt;winfsp|webclient&gt;\t&lt;managed|external&gt;\t&lt;display_text()&gt;\t&lt;remote_name&gt;</code>。WinFsp 自有项 remote 为规范化 URL；WebClient 项为 Windows 原始远程名；容量列使用第 7 节真实文字；无驱动器时只有 WINFS 首行。
- 只读错误（如 mounts.json 损坏、APPDATA 不可用）→ stdout 空、stderr <code>ERROR\t&lt;码&gt;\t…</code>、退出 1。

**跨进程限制**：WinFsp 虚拟盘是托管进程内的本地卷，不是 WNet 连接。独立运行 <code>status</code>/<code>list</code> 的新进程看不到另一个前台 CLI 或 GUI 正在托管的 WinFsp 盘；它们只列出该新进程自身可见的挂载（通常只有 WNet 网络驱动器/外部映射）与 WinFsp 可用性。要看某个 GUI 正在托管的完整状态，请看该 GUI 的主窗口/托盘；要验证前台 CLI 的虚拟盘，请看盘符/Shell/DriveType 或在其进程内日志。测试中独立 <code>status</code> 基线输出为 <code>WINFS\tavailable\t2.2</code> 一行。

### 10.4 list 与 unmount

- <code>list</code>：保持 v1 精确格式/语义，只读列出当前 **WNet 网络驱动器**（含外部映射），每行 <code>&lt;盘符&gt;\t&lt;managed|external&gt;\t&lt;Windows 报告的原始远程名&gt;</code>，按盘符升序，无则零行。WinFsp 虚拟盘不是 WNet 连接，新进程的 <code>list</code> 看不到其他进程托管的虚拟盘（help 已注明）。<code>list</code> 不清理失效记录、不修改映射。
- <code>unmount &lt;DRIVE&gt;</code>：v2 统一卸载入口，成功 stdout 恰一行 <code>UNMOUNTED\t&lt;盘符&gt;</code>，退出 0。
  - 对**本进程自有** WinFsp 虚拟盘：停止并卸载（一次性的 CLI 进程通常没有自己的虚拟盘，因此对外部进程托管的盘不适用）。
  - 对 <b>WebClient</b>：仅当该盘是本应用托管且远程匹配（v1 归属判定）才断开并清除记录/快捷方式；外部映射或本地卷返回 <code>NOT_MANAGED</code>，盘符不存在返回 <code>NOT_CONNECTED</code>。
  - **对另一个进程正在托管的 WinFsp 虚拟盘**：独立执行的 <code>winwebdav-cli unmount Y:</code> 不能停止它，返回 <code>ERROR\tNOT_MANAGED\t…</code> 退出 1，消息提示到托管窗口按 Ctrl+C 或安全退出；宿主 CLI 继续存活、盘仍可读。这是所有权保护，不是缺陷。要停止前台 CLI WinFsp 挂载，请回到其终端按 Ctrl+C（或结束该宿主进程）；GUI 挂载请在 GUI 中断开或退出。没有 <code>--force</code>。v2 不提供跨进程控制另一个进程虚拟盘的守护服务/命名管道。
- 实测：默认 WinFsp 挂载 Y: 后从新进程执行 <code>unmount Y:</code> → 退出 1、stdout 空、stderr 单行 NOT_MANAGED；Ctrl+Break 宿主 → 退出 0、追加唯一 <code>UNMOUNTED Y:</code>、盘符消失。WebClient 回退挂载 X: 后 <code>unmount X:</code> → 退出 0、映射/盘符/快捷方式/mounts 记录清理。旧冻结 CLI <code>d33…</code> 的独立回环 E2E 为 73/73，WebClient 回退 17 项清理检查通过（内容读取 BLOCKED）；verifier t9-S3 用最终 CLI 候选 <code>f064…</code> 重跑独立 WinFsp E2E <b>73/73 PASS</b>、WebClient <b>17 PASS / 1 BLOCKED</b>，许可/PE/status 审计 49/49。最终三件哈希绑定待 t9-S4。

### 10.5 输出、退出码与示例

- 输出 UTF-8 + LF、无 ANSI；成功结果只写 stdout；警告/诊断/错误只写 stderr。失败时 stdout 为空（前台模式已输出 MOUNTED/MODE/CAPACITY 后收到终止信号而清理失败时例外：stdout 已有前述行，stderr 追加 ERROR，退出 1）。
- 退出码：<code>0</code> 成功/帮助/版本/<code>status</code> 只读完成（含 WinFsp 不可用）/WinFsp 前台收到终止信号并安全卸载完成；<code>1</code> 核心操作失败或前台安全卸载失败，stderr 单行 <code>ERROR\t&lt;错误码&gt;\t&lt;中文单行&gt;</code>（如 <code>INVALID_URL</code>、<code>AUTHENTICATION_FAILED</code>、<code>WINFS_UNAVAILABLE</code>、<code>NOT_MANAGED</code>、<code>UNMOUNT_FAILED</code>）；<code>2</code> 用法/参数/输入编码错误，stderr <code>ERROR\tUSAGE\t…</code>，stdout 空。

~~~powershell
# 只读状态（不挂载）
.\dist\winwebdav-cli.exe status
.\dist\winwebdav-cli.exe list

# 默认 WinFsp：前台常驻挂载到 V:；口令由运行时环境变量提供（此处变量名是占位符，不是真实口令）
.\dist\winwebdav-cli.exe mount https://dav.example.com/dav --username alice --drive V: --password-env WEBDAV_PASSWORD
# 输出三行 MOUNTED / MODE winfsp / CAPACITY … 后保持运行；在终端按 Ctrl+C 安全卸载，见 UNMOUNTED V: 后退出 0。

# 已保存配置 + 显式 WebClient 一次性兼容挂载（密码由核心 DPAPI 解密，不传明文）
.\dist\winwebdav-cli.exe mount --profile p_0123456789abcdef --mode webclient --drive W:
.\dist\winwebdav-cli.exe unmount W:

# 明文 HTTP 需显式允许（仅可信网络；仍受系统策略约束）
.\dist\winwebdav-cli.exe mount http://192.168.1.20:8080/dav --username bob --mode webclient --allow-http
~~~

- **许可公告输出事实（最终 CLI f064… 候选实际运行）**：<code>--version</code>/<code>-V</code> stdout 示例（首行版本精确，第二行空行）：

  ~~~text
  winwebdav-cli 0.2.0

  许可与第三方声明：
  WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。
  WinFsp 是独立的第三方组件（GPLv3 + FLOSS 例外）；本程序运行时延迟加载已安装的官方 WinFsp 2.2。发行二进制还静态链接了上述 LGPL-3.0-only 组件，不能将整个二进制描述为仅 MIT；完整许可证、第三方声明与源码获取信息见随发行物提供的 THIRD-PARTY-NOTICES.txt、LICENSE 与安装目录。
  WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos
  WinFsp 仓库：https://github.com/winfsp/winfsp
  ~~~

  <code>--help</code>/<code>-h</code>/<code>mount --help</code> 保留全部旧帮助并在末尾空行后追加同一公告块；<code>status</code>/<code>list</code>/<code>mount</code> 的成功/错误机器输出不加公告，不污染脚本合同。<code>--version extra</code> 等非法混用行为不变。
- Windows 路径与大小写：CLI 为 MSVC 原生 x64 release，静态 CRT，无 VCRUNTIME 依赖；<code>winfsp-x64.dll</code> 仅延迟加载。从无 WinFsp 的普通环境运行 <code>--version</code>/<code>--help</code>/<code>status</code> 仍可工作；真实“DLL 缺失环境”启动分支未被 verifier 实机重跑（仅 PE 审计与 L0 注入）。

---

## 11. 从源码构建与测试

### 11.1 工具链与项目级配置

- 固定工具链见 [rust-toolchain.toml](rust-toolchain.toml)：<code>1.101.0-x86_64-pc-windows-msvc</code>（<code>profile = "minimal"</code>，含 rustfmt/clippy）。v1 的 GNU 工具链不参与 v2 产品构建；WinFsp/Windows 绑定在 MSVC 下链接。请先确保用户级 rustup 已安装该工具链；Cargo 在 <code>%USERPROFILE%\.cargo\bin</code>（脚本不修改系统 PATH）。
- [Cargo.toml](Cargo.toml) 为 workspace（resolver 2），成员：<code>crates/winwebdav-core</code>、<code>crates/winwebdav-cli</code>、<code>crates/winwebdav-app</code>、<code>crates/winwebdav-fs</code>；workspace 版本 <strong>0.2.0</strong>、edition 2021、license MIT、<code>rust-version = "1.101"</code>。依赖方向：app/cli → core → fs → winfsp 绑定；app/cli 不直接链接 fs/winfsp。保留 [Cargo.lock](Cargo.lock)（锁定全部依赖及校验和）。
- [.cargo/config.toml](.cargo/config.toml) 仅对本项目生效：crates.io 经 rsproxy sparse 镜像；目标 <code>x86_64-pc-windows-msvc</code> 的 rustflags 包含 <code>-C target-feature=+crt-static</code>（静态链接 CRT，产物无需 VCRUNTIME140/VC++ Redistributable）、<code>/DELAYLOAD:winfsp-x64.dll</code> + <code>delayimp.lib</code>（未安装 WinFsp 的机器仍可启动并显示中文提示；未引用 WinFsp 的辅助目标以 <code>/IGNORE:4199</code> 抑制无害警告）。这些配置替代 v1 的 GNU 构建说明。
- <code>winwebdav-fs</code> 通过根 <code>Cargo.toml</code> 的 <code>[patch.crates-io]</code> 使用仓库 <code>vendor/winfsp-sys</code> 本地修改版（见第 15 节）；<code>winfsp 0.13.3+winfsp-2.1</code> 来自缓存/镜像。离线构建需预热依赖缓存；本机最终树已用 <code>--locked --offline</code> 验证。
- 安装程序构建另需真实 Inno Setup 7 的 <code>ISCC.exe</code>（本发布由环境中的 7.2.0-preview-1 生成）；构建脚本本身不联网、不下载工具。未安装 Inno Setup 的机器可以构建 exe 与跑 cargo 测试，但不能重新产出 Setup。

### 11.2 构建/质量门禁命令

~~~powershell
# 在仓库根目录；若 cargo 不在 PATH，可先把 %USERPROFILE%\.cargo\bin 加入当前会话 PATH
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline

# 构建并复制 GUI/CLI 到 dist\（脚本只负责两个 exe；不构建 Setup）
.\scripts\build.ps1

# 构建安装程序（需要 ISCC；脚本先按 installer\payload-lock.json 校验载荷，再编译到暂存并验证后复制 dist\WinWebDAV-Setup.exe）
.\scripts\build-installer.ps1 -IsccPath "<ISCC.exe 的路径>"
# 可选：不发行的非管理员沙箱测试变体，输出在 target\ 下，不进入 dist\
.\scripts\build-installer.ps1 -TestBuild -SandboxRoot "$PWD\target\t8-inno-sandbox"
~~~

- **最终源码门禁（修复后新物，246 项）**：verifier 在 t9-S3 对最终源码树独立实跑 <code>cargo fmt --all -- --check</code> exit 0、<code>cargo clippy --workspace --all-targets --locked --offline -- -D warnings</code> exit 0、<code>cargo test --workspace --locked --offline</code> **246 passed / 0 failed**（app **105**；CLI **24** = bin 8 + contract 15 + smoke 1；core **80** = 39+10+10+21；fs **37** = 34+3；doc-tests 0 failed），并完成最终 CLI 候选 <code>f064…</code>（2,791,424 B）的 release 构建。platform-dev 四页 GUI 收尾报告同样在最终源码树运行 fmt/clippy/test 246 passed、<code>cargo build -p winwebdav-app --release --locked --offline</code> exit0，产出 GUI <code>a270…</code>（3,103,232 B）；release-dev 用最终源码重出 Setup <code>baf4…</code>（两次生产构建同哈希）。工具链 cargo/rustc 1.101.0、rustfmt 1.12.0、clippy 0.1.101，活动工具链 <code>1.101.0-x86_64-pc-windows-msvc</code>。**历史**：旧冻结 f914/d33/2876 时期为 230 passed（app103/cli23/core78/fs26），更早 t7 中间集 226 passed；这些是旧记录，不是最终源码计数。
- **旧 96 项 v1 基线与旧断言**：据 t2/t7 与最终候选报告，旧 v1 96 项全部仍包含在 246 项中；后续新增测试保留。按 BLK-02 许可公告的明确要求，CLI 两项旧“--version 恰好单行”的精确断言改为“首行仍精确 <code>winwebdav-cli 0.2.0</code> + 空行 + 完整许可公告”，并新增共享常量/帮助版本漂移回归（CLI 23→24）；旧帮助所有断言保留并追加公告断言，其他旧断言未弱化。verifier 未逐项 diff 全部历史测试名，以实际 246 项日志/最终 S4/t11 复审为准。
- **PE 审计**：旧 t9 对旧 f914/d33 的审计（<code>tests/v2/evidence/pe-audit-dist-final.json</code>）确认 PE32+ x64、常规导入无 <code>winfsp-x64.dll</code>、延迟加载仅该 DLL、无动态 CRT。verifier 在 t9-S3 对最终 CLI 候选 <code>f064…</code> 独立 PE 审计通过（x64/PE32+/WINDOWS_CUI、仅系统常规导入、仅 delay-load winfsp-x64、无 VCRUNTIME/MSVCP140/ucrtbase/api-ms-win-crt 动态导入）。最终 GUI <code>a270…</code> 沿用同一静态 CRT + delay-load 构建配置；最终 dist 三件（含 Setup 载荷）的独立 PE/哈希/载荷绑定列入 t9-S4，本 README 不预判。
- **可重现性记录**：旧 f914 的 O4 观察（独立重建 c4aa… 与旧 dist 差 24 字节 PE 调试/头元数据）仅属旧快照历史。最终 GUI <code>a270…</code> 与平台构建输出 <code>target/ui4-candidate/WinWebDAV.exe</code>、<code>target/release/WinWebDAV.exe</code> 哈希一致（平台报告）；最终 Setup <code>baf4…</code> 由 release-dev 两次生产构建同哈希（<code>target/t8-evidence/build-inno-production-final-ui4*.log</code>，团队证据）。跨不同环境的逐字节可重现强声明仍未建立，最终交付哈希以 <code>dist/</code> 与 t9-S4 复核为准；不要用重新构建物覆盖冻结 dist。
- **文档维护边界**：本节数字与结论来自最终候选报告/verifier t9-S3/团队证据，t10 文档修订未重新运行门禁、真实服务或重编安装包；如需复核请按命令重跑。构建会改写 <code>target/</code>/<code>dist/</code>，普通用户不要在已冻结发布物上随意重编/覆盖。

### 11.3 测试分层与 v2 独立脚本

| 层 | 内容 | 是否依赖真实服务/管理员 |
| --- | --- | --- |
| L0 <code>cargo test --workspace</code> | core v1/v2 mock、服务分派/错误映射/脱敏、配置/DPAPI/mounts、fs 解析/容量/选盘/所有权/M1–M4 回归、CLI 合约与许可公告、app 四页布局/设置/关闭策略/许可/记录维护等；最终 **246 项** | 否；离线。大量真实 WinFsp 回调边界、507/断网/32 MiB 等部分只在此层或实现报告覆盖 |
| L1 本地回环与 GUI 探针 | <code>tests/v2/verify_winfsp_e2e.py</code>、<code>verify_webclient.py</code>、<code>verify_static_packaging.py</code>、<code>verify_hygiene.py</code>、候选审计 <code>tests/v2/verify_blk02_candidate.py</code> 等；四套 GUI 探针：<code>tests/e2e/gui_visibility_probe.py</code>（四页 93 checks）、<code>crates/winwebdav-app/tools/gui_license_probe.py</code>（关于页）、<code>gui_tray_close_probe.py</code>（8/8）、<code>gui_autostart_probe.py</code>（6/6） | 回环夹具、临时随机 APPDATA、专用空闲非 Z 盘符；不需要真实外网凭据；部分需要本机已装 WinFsp 2.2 与可交互桌面。运行前先读脚本说明，结束后核对无残留；不要在日常机器上让测试写真实 Run/APPDATA（v2 脚本已隔离，真实 Run 仅只读） |
| L2 真实授权服务 | 仅由持运行时凭据的队长/授权人执行，在唯一随机临时目录内小规模读写并清理；输出脱敏 | 需要真实凭据与网络；verifier 不持有凭据，真实服务结果为团队运行时证据 |

复现命令（旧 t9 与候选阶段实际使用的命令，详见 [verification-v2.md §12、§15](docs/verification-v2.md)；PowerShell 或 bash 先确保 cargo 在 PATH。候选阶段 E2E 脚本支持 <code>--cli</code> 指定候选；最终三件绑定待 t9-S4）：

~~~bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline
python -X utf8 tests/v2/verify_winfsp_e2e.py
python -X utf8 tests/v2/verify_webclient.py
python -X utf8 tests/v2/verify_static_packaging.py
python -X utf8 tests/v2/verify_hygiene.py
python -X utf8 tests/e2e/gui_visibility_probe.py --exe dist/WinWebDAV.exe   # 四页 93 checks；探针仅置顶其隔离被测窗口后严格 WindowFromPoint
python -X utf8 crates/winwebdav-app/tools/gui_license_probe.py --exe dist/WinWebDAV.exe
python -X utf8 crates/winwebdav-app/tools/gui_tray_close_probe.py --exe dist/WinWebDAV.exe
python -X utf8 crates/winwebdav-app/tools/gui_autostart_probe.py --exe dist/WinWebDAV.exe
~~~

运行 GUI 探针会实际启动最终 dist exe 的多个实例并使用隔离 APPDATA；若桌面被其他窗口遮挡可能影响命中测试，按报告方式处理或如实记录。真实服务验证绝不把真实账号/口令/临时目录名写入文件、截图、报告或团队消息。仓库 <code>tests/v2/evidence/**</code> 为 verifier 的脱敏证据/日志；<code>target/*-evidence</code> 为实现阶段报告，不属安装载荷。

---

## 12. 本地状态文件与安全边界

### 12.1 文件归属

| 路径（默认 <code>%APPDATA%\WinWebDAV</code> 下） | 内容 | 所有者与 v2 变化 |
| --- | --- | --- |
| <code>config.json</code> | v1 schema_version=1：配置 id（<code>p_</code>+16 位小写十六进制）、名称、规范化 URL、盘符偏好（<code>auto</code> 或 <code>W:</code>）、去首尾空白的用户名；**无密码/无模式字段** | 仅 core；v2 不改 schema、不迁移/重写旧配置 |
| <code>secrets\&lt;profile_id&gt;.dpapi</code> | 仅显式勾选“记住密码”时的当前用户 DPAPI 原始密文（无明文、非 Base64） | 仅 core；v2 继续由当前用户 DPAPI 保护/解密；取消记住、身份变化、删除配置时清除 |
| <code>mounts.json</code> | v1 schema_version=1：仅 WebClient 托管映射 <code>{drive, remote_name=规范化 URL}</code> | 仅 core；**只由 WebClient 路径读写**。WinFsp 模式不写、不修改旧记录；旧文件与 v1 互操作 |
| <code>ui.json</code> | GUI 偏好 + <code>auto_remount</code> 标记（schema 见第 9.3 节） | **仅 GUI**；v2 新增；不含密码/密文/令牌/URL/用户名；core/CLI 不读写 |
| <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV</code> | 仅用户显式启用的自启命令行（当前 exe + <code>--minimized-to-tray</code>） | 仅 GUI 写入/删除；卸载器按第 4.4 节清理；默认不存在 |
| <code>%APPDATA%\Microsoft\Windows\Network Shortcuts\WinWebDAV (W).lnk</code> | WebClient 模式挂载时的网络位置入口，指向该盘符根，描述不含凭据 | v1 规则；仅 WebClient 模式创建/清理；WinFsp 模式不创建 |

- <code>config.json</code>/<code>secrets</code>/<code>mounts.json</code> 继续由核心原子写（临时文件+刷新+替换），缺失视为空/无；损坏、缺字段、非法值或不支持版本返回 <code>CONFIG_CORRUPT</code> 且不静默覆盖；文件系统错误返回 <code>CONFIG_IO</code>；未知字段读取时忽略。<code>ui.json</code> 的容错见 9.3。测试使用隔离临时 APPDATA/数据目录；未使用用户真实配置/密文做破坏性测试。
- 应用默认不创建运行日志文件：错误只在界面/内存/stderr 呈现（安装器日志在 <code>%TEMP%</code>，见第 4 节）。密码、DPAPI 明文、Authorization、Cookie、令牌绝不写入任何状态文件、ui.json、Run、日志、错误、窗口标题或证据。

### 12.2 安全与权限边界

- 凭据只来自 GUI 掩码输入、CLI stdin/环境变量或核心 DPAPI 已保存密文；绝不进入 argv、URL userinfo、配置、ui.json、Run、日志、错误正文或最终报告。WinFsp 模式由应用内引擎在内存中构造认证头并直接连接；WebClient 模式由核心交给 WNet 临时映射，凭据不落盘（除用户显式记住的 DPAPI 密文）。
- HTTPS 为默认并校验系统信任链/主机名，不忽略证书错误；<code>http://</code> 必须用户显式确认/允许并警告；不绕过系统策略。应用内引擎对同源重定向附加认证，跨主机重定向剥离 Authorization；遵循 TLS/重定向/超时边界（实现细节与安全测试见 t3/t4 报告/源码）。
- 应用运行时全程普通用户：不写 HKLM、不安装/启停服务或驱动、不提权；不调用 <code>net.exe</code>/PowerShell/WScript 完成挂载/卸载；只对用户指定的 WebDAV 服务发网络请求，无遥测。官方 WinFsp 的安装与共享组件管理只由安装器/用户自行处理。
- 只读保护外部映射/本地卷：<code>unmount</code> 对不在本管理器表内的盘符绝不调用 WinFsp 停止/卸载；对 WNet 外部映射绝不调用 disconnect；既有 Z: 等从未被本产品测试或运行时操作。

---

## 13. 已知限制与未验证项

**总原则**：只有实际运行并有证据的项目才写“已验证/通过”；夹具、mock、消息探针与沙箱变体的结果不等同于真实服务/真实管理员安装/物理输入。以下如实区分实现限制、已验证范围与未验证项；最终逐条判定以 [verification-v2.md](docs/verification-v2.md) 为准（对最终新物的 t9-S4 尚未落盘；下文 §13.3 为旧物历史结论，不套用于最终发行物）。

### 13.1 功能与实现限制

- **默认模式依赖官方 WinFsp 2.2.x**：未安装/版本不符/驱动不可用时默认 WinFsp 模式不可挂载（明确 <code>WINFS_UNAVAILABLE</code>，不静默回退）；用户可显式改用 WebClient 兼容模式，但受下述 v1 限制。安装/修复 WinFsp 需管理员 UAC。应用不捆绑/不复制 <code>winfsp-x64.dll</code> 到自身目录；不要手动把 <code>vendor/winfsp-sys</code> 的 2.1 DLL 放到 exe 旁规避——版本探测拒绝 2.1，且可能破坏延迟加载/安全。
- **WinFsp 引擎写路径（应用内实现，非 WebClient）**：
  - 单个打开写入句柄的整文件本地镜像上限为 **32 MiB（33,554,432 字节）**；超过上限的写入/截断在修改或网络调用前返回错误（如资源不足/拒绝），不保证可写入更大文件。
  - 每次 write/overwrite/truncate 走**同步整文件 PUT**，成功后才提交内存状态；不是增量/分块/断点续传，也不是离线缓存。网络失败/服务端拒绝（如 507）不应提交，但真实服务上的 507/断网/权限失败回滚主要仅有本地合成夹具/单测覆盖。
  - 无跨句柄缓存一致性保证；并发多句柄编辑同一文件可能互相覆盖/看到旧内容，请一次由单个写入句柄修改并在完成后关闭/刷新。文件/目录时间是会话内/基于元数据的有限支持（不通过 PROPPATCH 持久化修改时间等扩展属性）；锁、ACL、版本、冲突合并、离线同步、断点续传、UNC/文件夹挂载、多用户共享均不提供。
  - **真实服务异步删除可见延迟**：t4 团队在授权 123pan 上观察到经盘符本地删除后，短时间内（15 秒内）对已删目录的 PROPFIND 仍可能返回 207、目录稍后才可见/消失；不能宣称与远端即时强一致。t4 还观察到新建子目录经挂载视图稍后可见（需轮询等待）。真实服务随机写/截断/507 回滚未实机验证（仅本地合成服务）。
  - 应用内引擎认证/传输能力以实测为限：已测官方 123pan HTTPS + Basic 与本地合成服务；不承诺 NTLM/Negotiate/Digest/客户端证书/智能卡/MFA 交互流程；不支持匿名或空用户名（允许空密码但用户名必填）；仅 ASCII 规范化 http/https URL（无 userinfo/query/fragment，中文路径用百分号编码/中文域名用 punycode）。不绕过 TLS 信任；自签证书需用户自行在受信任存储信任。
- **2A 容量**：真实 123pan 不提供 RFC 4331 配额，因此实际只显示未知；Known 仅合成受控夹具/单测验证，尚无真实服务非零配额实例。Explorer 在 Unknown 时可能无容量条/显示 0 字节；<code>Get-Volume</code> 不列出该 WinFsp 卷；不要以这些 OS 显示推断真实容量或挂载失败。WebClient 模式的应用文案为兼容模式未知；其系统工具显示的本地盘风格数字是伪值，不采集为真实容量。旧快照 D2/M1 已在最终源码修复（见 §7.1）；最终对外文案/卷信息保持不变。
- **CLI 前台常驻**：默认 <code>mount --mode winfsp</code> 不后台化、不守护；退出终端/结束进程会使其虚拟盘消失（可能未清理输出）；另一进程不能通过 <code>unmount</code> 停止它。脚本要一键后台挂载可使用 <code>--mode webclient</code> 兼容一次性（受 WebClient 限制）。v2 不提供守护服务、命名管道/跨进程控制或单实例协调。
- **WebClient 兼容回退继承 v1 限制**：依赖系统 WebClient；<code>BasicAuthLevel=1</code> 可能阻止 HTTP Basic、<code>FileSizeLimitInBytes</code> 默认约 50 MB、认证/方法/属性受重定向器与服务器约束；不修改服务/策略；自签证书/HTTP 回环兼容性差。只读展示外部映射，不接管不强制卸载。网络位置快捷方式为指向盘符根的链接，是 v1 机制，不是独立 UNC 挂载。
- **单 GUI 实例**：v2 未实现多 GUI 实例的单实例互斥/协调；同时运行多个 GUI 可能共享 ui.json、出现多个托盘图标或竞争自动重挂/盘符，不受支持。开机自启只应由一个实例/一次 Run 触发；测试与日常请勿并发启动多个 GUI。
- **GUI 自动化范围（最终四页 a270…；platform-dev 报告，独立 t9-S4 绑定待完成）**：使用真实启动最终 exe 的 Win32 消息/UIA 探针与 PrintWindow 截图，不是物理鼠标/键盘全局输入；四套探针 visibility 93 checks、license PASS、tray 8/8、autostart 6/6（旧 f914 的 visibility75/三行旧文案/首轮 O3 暂态仅历史）。未用真实选中驱动器数据验证“切换到此盘”在 Explorer 实际打开成功（仅验证按钮/双击/Enter 绑定、无选中禁用、结构/命中/键盘路由）；未实际点击关于页外部链接或真实自启复选框；未人工逐像素审美评审，未做暗色/整窗自绘；NIM_ADD 失败回退仅代码/单测；5C 真实成功 WinFsp 自动重挂/真实登录网络重挂未端到端验证。

### 13.2 最终发行物的验证状态与未验证项（a270… / f064… / baf4…；t9-S4 之前）

**当前状态**：verifier 对最终三件新哈希与本版 README 的最终只读复核 **t9-S4 尚未落盘**，t11 最终评审/复审待完成。以下为撰写时已有的候选/实现/团队证据与未关闭项，**不是最终全部通过**。

**已有证据（最终源码 / 最终哈希产物）**

- **最终源码门禁**：verifier t9-S3 在最终源码树独立实跑 fmt/clippy exit0、cargo test **246 passed / 0 failed**（app105、CLI24、core80、fs37），并构建最终 CLI 候选 <code>f064…</code>（与最终 dist CLI 同哈希）。platform-dev 四页 GUI 收尾报告同样在最终源码树实跑 fmt/clippy/test 246 passed 与 app release build；GUI <code>a270…</code> 与 <code>target/ui4-candidate/WinWebDAV.exe</code>、<code>target/release/WinWebDAV.exe</code> 同哈希并已落盘最终 dist。
- **CLI <code>f064eea7…</code>（2,791,424 B）独立候选证据**（verifier §15.1）：许可/PE/status 审计 **49/49 PASS**；<code>--version</code>/<code>-V</code> stdout 651 B/7 行、首行精确 <code>winwebdav-cli 0.2.0</code>、完整 WinFsp 版权句/URL、准确 MIT/LGPL 层级；<code>--help</code>/<code>-h</code>/<code>mount --help</code> 8593 B 且旧帮助保留；<code>status</code>/<code>list</code>/<code>mount</code> 机器输出不混入公告；隔离 APPDATA 零写入。独立回环 WinFsp E2E **73/73 PASS**；WebClient 回退 **17 PASS / 0 失败 / 1 BLOCKED**（匿名明文回环经盘符读内容仍被 Windows 报找不到）；PE x64 CUI、仅 delay-load winfsp-x64、无动态 CRT。最终哈希绑定待 t9-S4。
- **GUI <code>a2704bd7…</code>（3,103,232 B，四页主题界面）实现方证据**（target/ui4-evidence/report.md；verifier t9-S3 已记录四页候选独立 105 项/更新探针/最终源码门禁，正式绑定归 S4）：四套探针实际运行 exit0——<code>gui_visibility_probe.py</code> **93 checks PASS / 0 failures / blocked_hits=[]**（真实 BM_CLICK 导航首页/挂载/设置/关于/回首页、跨页状态保留、设置保存与阻断写回滚、隐藏页不参与命中、非首页 Enter 不误触隐藏连接；仅对本探针隔离窗口置顶后严格 WindowFromPoint）；<code>gui_license_probe.py</code> **PASS**（真实点关于导航，1117–1120 可见/精确文本/不截断/状态条上方/UIA只读/仅URL SS_NOTIFY，不点击链接，退出 APPDATA 零残留）；<code>gui_tray_close_probe.py</code> **8/8 PASS**；<code>gui_autostart_probe.py</code> **6/6 PASS**（首页隐藏自启复选框→设置页可见/样式，隔离 APPDATA、fake core/假 DPAPI、真实 Run 只读 absent）。四页 PrintWindow 截图见 §5/§16。
- **Setup <code>baf4d56a…</code>（4,605,077 B）发布团队证据**：release-dev 以 Inno Setup 7.2.0-preview-1 两次生产构建同哈希（<code>target/t8-evidence/build-inno-production-final-ui4*.log</code>）；最终 <code>payload-lock.json</code> 载荷与磁盘一致；最终新非管理员沙箱回归（<code>target/t8-evidence/final-ui4-sandbox-regression.json</code>，团队证据非正式管理员安装）：install exit0、WinFsp 2026 2.2.26323 检测→skip、<code>INSTALL FILES VERIFIED</code>；安装出的 GUI <code>a270…</code>/CLI <code>f064…</code>/官方 MSI <code>36ce…</code>/项目 LICENSE/WinFsp LICENSE/新 NOTICES <code>da2273…</code>/INSTALL 等哈希匹配；默认卸载保留用户数据、只清指向本应用 exe 的当前用户 Run 值、保留指向别处的同名值、WINFSP KEEP；显式 <code>/CLEANUSERDATA=1</code> 只删白名单/临时文件/密文、保留未知文件、不跟随重解析点；模拟 MSI 非零失败时中止且无应用残留。正式管理员安装/升级/卸载/真实 msiexec 未执行，最终静态/沙箱回归的 verifier 独立复核归 S4。
- **证据索引与时点**：verifier 报告 §1–§12 为旧 t9 原快照、§13–§14 为旧物补充复查 S1/S2、§15 为 S3 阶段记录（明确不构成最终绑定）；最终绑定由 verifier 在本 README 稳定后追加 §t9-S4。docs/review-v2.md 为 t11 整改前评审，M1–M4/BLK-01/02/03 的复审需基于最终源码/产物重做；团队证据目录 <code>target/ui4-evidence/</code>、<code>target/blk02-cli-evidence-final/</code>、<code>target/t8-evidence/</code>、<code>target/source-offer/</code> 不属发布载荷。

**未验证 / 未关闭风险（不得写成实机全部通过）**

| 项 | 状态与说明 |
| --- | --- |
| 真实授权 123pan（最终产物） | **最终 <code>a270…/f064…</code> 未重跑真实服务**。此前真实 123pan 挂载/读 3750 B 种子/写 2048 B 远端一致/Ctrl+Break 清理根恢复 75 的团队运行时证据仅用旧冻结 CLI <code>d33…</code>；verifier 不持凭据、未独立复跑，也未取得真实 123pan Explorer/WMI/PSDrive 原始快照。最终 CLI 候选的独立 73/73 E2E 是本地受控回环夹具；真实服务兼容性/真实 Known 配额仍待持凭据方在最终产物复测或如实标未验证。 |
| 真实 HKCU Run 写入/删除/重启重读 | **仍未由 verifier 独立实测**。最终 GUI autostart 探针 6/6 为隔离 APPDATA/fake core/假 DPAPI，真实 Run 仅 KEY_READ 且 WinWebDAV 保持 absent；格式/引号/失败回滚/取消删除由 L0 与实现报告覆盖。真实登录自启与真实成功 WinFsp 5C 自动重挂未端到端验证。 |
| WebClient 经盘符读写内容 | **未验证/部分**：最终 CLI 候选 <code>f064…</code> 的 WebClient 回退挂载/列目录/WNet/快捷方式/mounts/卸载清理 17 项通过，但匿名明文 HTTP 回环经盘符读文件内容仍被 Windows WebClient 报找不到（夹具 PROPFIND207+GET200）；未证实产品 CLI 缺陷，真实授权服务 WebClient 读写未测。 |
| 正式管理员安装/升级/卸载 | **未验证**：最终 dist Setup 未以管理员运行、未真实执行 msiexec 安装/升级 WinFsp、未实测真实 UAC/Program Files/HKLM 卸载项/公共开始菜单可启动/真实 HKCU Run 清理；仅最终两次生产同哈希 + 沙箱变体团队回归 + 静态载荷锁。手动验收命令见 [INSTALL.md §9](installer/assets/INSTALL.md)。 |
| GUI 快捷切换真实成功路径/真实输入/链接 | **未完全验证**：挂载页“切换到此盘”已接按钮、双击列表、Enter 并复用归属校验；探针验证无选中禁用、结构/命中/键盘路由，**未用真实选中驱动器数据验证在 Explorer 实际打开成功**；未真实物理鼠标/键盘、未真实 Explorer 重启、未对 Explorer 图形容量条截图；关于页链接只验证可读/命中/SS_NOTIFY，未实际点击打开外部 URL；未人工逐像素审美评审，未做暗色/整窗自绘。 |
| M1–M4/D2 修复的最终复审 | **待 t11/verifier S4 最终确认**。源码与 L0/平台/候选阶段证据显示：M1/D2 配额严格解析已重写并表驱动回归；M2 allocation-only 放大/缩小只更新会话分配提示，不加载/截断/改写数据、不 PUT；M3 Range 206 校验 Content-Range/长度、200 忽略 Range 时改为有界读取不整包收集；M4 卸载失败保留所有权项、带超时并在确认盘符释放前持续非 clean、可重试。真实服务边界与新增回归部分仍以 L0/受控夹具为主，最终独立复审未完成前不标全部 AC 通过。 |
| BLK-01 LGPL 对应源码/重链接材料 | **未解除**。最终 NOTICES/INSTALL 已如实说明：安装包只带二进制/官方 MSI/许可与声明，不附完整对应源码归档；项目源码仓库公开匿名可访问性、提交/标签未核实；在发布负责人实际提供与二进制对应的源码归档/可核验发布标签及可重链接材料（或经法务确认的替代合规方案）前，不能视为已履行 LGPLv3 义务。 |
| BLK-02 许可可见措辞 | 最终 GUI 关于页四行+项目/作者/上游链接+内嵌完整声明、CLI <code>--version</code>/<code>--help</code> 公告、NOTICES/INSTALL 新措辞均已落地，修复了旧 f914 三行/CLI 无声明问题；是否正式关闭由 t9-S4/t11 复核，本 README 不自行宣告。 |
| BLK-03 签名/管理员验收 | **未解除**。应用 exe 与安装器未做 Authenticode 签名（官方 WinFsp MSI 保留原签名）；正式管理员安装未验收；需发布负责人取得可信签名或书面接受未签名风险，并在管理员测试机按 INSTALL §9 验收。 |
| fs/core 边界、并发、真实服务异步行为 | 507/断网/权限失败、32 MiB 上限、并发跨句柄、写后刷新、DPAPI失败、真实服务随机写/截断等部分仅 L0/受控夹具/实现报告；M2/M3/M4 新增回归未在真实服务逐项注入；真实 123pan 删除后 15 秒内 PROPFIND 仍可能 207 的异步可见延迟沿用 t4 旧证据；Known 仅合成夹具/单测（真实 123pan 无 Known）。 |
| 卫生/凭据扫描 | 旧 S1/S2 已实测残留清理与结构扫描；最终 t9-S4 需重新扫描最终产物/新 README/归档证据；真实凭据从未暴露给 verifier，无法做真实值精确匹配 0 命中声明，需持凭据方/t11 最终确认。 |

### 13.3 历史记录：旧冻结物的 t9 验证清单（仅绑定 f914…/d33…/2876… 与 README 811f…）

**已在最终冻结产物上独立验证（verifier 实际运行；带“受限”者范围有限）**

- 构建质量门禁：fmt/clippy <code>-D warnings</code>/cargo test 230 passed/0 failed/离线锁定 release build exit0；最终三产物与 MSI 哈希独立复算；PE 审计延迟加载、无动态 CRT、无随附 DLL。旧 96 基线保留由团队报告佐证，未逐项 diff。
- WinFsp 默认模式独立本地回环 E2E（最终 CLI <code>d33…</code>，省略 <code>--mode</code>，空闲非 Z 的 Y:）：73/73 检查通过。Shell 此电脑显示 <code>WinWebDAV (Y:)</code> Local Disk、DriveType=3、WMI 本地固定盘、PSDrive 可见；读取种子、写入/覆盖截短/中文/子目录/嵌套 5000 B 随机字节/文件与目录改名/删除，经挂载盘读回、夹具后端存储、远端 HTTP GET 三方 SHA-256 一致；实际发出 MKCOL/MOVE/DELETE/PUT/PROPFIND/GET/Range 请求（非本地复制）。外部进程 unmount → NOT_MANAGED 宿主存活；Ctrl+Break → exit0、追加 UNMOUNTED、盘符/进程/夹具/隔离 APPDATA 全清、根恢复原条目。
- 2A 受控夹具：Known 数值从 CLI 到 WinFsp 卷信息/GetDiskFreeSpaceExW/PSDrive/WMI 一致；7 种 Unknown 全部固定未知文案与 0/0；WebClient 伪容量不当作真实。Known 仅夹具/单测。verifier 补充复查发现内部 Unknown 原因细分与冻结契约有低影响偏差 D2（对外文案/卷信息完全一致，见 §7.1），据此 AC-V2-14 由纯 PASS 调整为 **PASS（受限）**。
- WebClient 显式回退部分：<code>--mode webclient</code> 独立挂载 X: exit0 单行、DriveType=4、WNet 远端、可列出种子；隔离 APPDATA 生成 v1 schema mounts.json 与网络位置快捷方式 <code>WinWebDAV (X).lnk</code> 目标 X:\；CLI unmount exit0 清理映射/盘符/快捷方式/记录（17 项检查通过）。**经该映射读文件内容被阻塞/未验证**（见下）。
- GUI 最终 <code>f914…</code>：可见性/命中/许可文本探针 75/75 PASS（主窗口实际读回完整 WinFsp 版权句、官方 URL 与 MIT 独立组件说明；标题/窗口控件/关闭对话框直接关闭 exit0）；托盘/关闭/记住/恢复探针全量重跑 8/8 PASS（首轮一次暂态失败已披露）；自启/最小化/5C 隔离探针 6/6 PASS（隔离 APPDATA、fake core/假 DPAPI；真实 Run 只读 absent）。
- 安装包静态：最终 Setup 哈希/大小复算；<code>payload-lock</code> 12/12 载荷与磁盘一致；官方 MSI 2,220,032 B/<code>36ce…</code> 与 vendor 一致；MIT、WinFsp LICENSE、LGPL/GPL/Apache/Unicode、第三方声明/INSTALL 哈希吻合；正式分支需管理员、不修改 MSI、无 msiexec /x、WINFSP KEEP、Run 条件清理的静态/脚本审阅。release-dev 沙箱测试变体（非正式包、非管理员）团队回归：安装/跳过 2.2/提取原始 MSI/载荷复核/快捷方式；默认卸载保留用户数据、清理 Run/Run 其他值保留；显式 <code>/CLEANUSERDATA=1</code> 仅删白名单且保留未知文件/不跟随 junction；模拟 MSI 非零失败中止无应用残留。
- 卫生：最终逻辑盘恢复基线 C/D/E；WNet 非默认连接 0；无 WinWebDAV 进程/测试前缀临时目录；Run 值数不变且 WinWebDAV 不存在；Z:/其他卷未触碰；真实 APPDATA 未用；原 t9 快照对 135 个文本文件结构/形态扫描未分类可疑 0；verifier 补充复查 t9-S1 计入新只读审计脚本与报告 §13 后重扫 **137** 个文本文件，未分类可疑仍 **0**（合成哨兵/example.com 反例人工复核）；真实凭据精确值未暴露给 verifier，无法做真实值字面匹配，需持凭据方/t11 确认。

**未验证 / 仅团队证据 / 受限（不得写成实机全部通过）**

| 编号/项 | 状态与说明 |
| --- | --- |
| AC-V2-16 真实 123pan 独立复现 | **未验证（verifier 未独立）**。真实服务挂载/读/写/清理为队长运行时团队证据（同一最终 CLI <code>d33…</code>，V:，读 3750 B 种子、写 2048 B 远端一致、清理根恢复 75）；verifier 无凭据未复跑，也未取得真实 123pan Explorer/WMI/PSDrive 原始快照。t3/t4 更早团队记录见团队报告。真实服务 Known 配额不可得。 |
| AC-V2-20 真实 HKCU Run 写入 | **未验证**。只读确认真实 Run 无 WinWebDAV、默认复选框未勾选；写入/删除/重启重读的真实端到端脚本被工具自动审查拒绝而**未执行**（未绕过）。格式/引号/失败回滚/取消删除由 L0 单测、实现报告与隔离探针覆盖，不是 verifier 实机注册表写入结果。 |
| AC-V2-27 WebClient 读写内容 | **未验证（部分 PASS）**。挂载/列出/快捷方式/卸载/清理 17 项通过；但经匿名明文 HTTP 回环映射打开文件被 Windows WebClient 报找不到（夹具日志 PROPFIND 207+GET 200）。未证实为产品 CLI 缺陷，也未绕过系统策略；经 WebClient 盘符读写内容、真实授权服务 WebClient 读写未验证。 |
| AC-V2-29 管理员真实安装 | **未验证（部分沙箱通过）**。正式 dist Setup 未以管理员运行、未真实执行 msiexec 安装/升级 WinFsp、未验证真实 UAC/Program Files ACL/HKLM 卸载项/公共开始菜单可启动/真实 HKCU Run 清理；沙箱变体仅证明脚本控制流/提取哈希等。手动验收命令见 [INSTALL.md §9](installer/assets/INSTALL.md)。 |
| 真实 DLL 缺失/2.1 运行态 | PE 审计证明仅延迟加载、L0 注入覆盖不可用分支；verifier 未在真正无 WinFsp 的隔离机器/重命名官方 DLL 环境启动最终 GUI/CLI，也未修改安装。 |
| fs/core 边界与并发 | 507/断网/权限失败、32 MiB、并发/跨句柄、写后刷新、DPAPI 失败、真实服务随机写/截断等大量边界仅 L0/实现报告，verifier 未逐项注入复测；真实 123pan 写后异步删除可见延迟沿用 t4 披露。 |
| GUI 自动化范围 | 无 CUA/真实物理鼠标键盘/真实 Explorer 重启；托盘首轮一次暂态失败已复跑通过；最小化后自有真实挂载盘仍可访问未与真实挂载组合实测；5C 真实 WinFsp 成功自动重挂及真实 HTTP(S) 登录自动重挂未验证；假 DPAPI 探针仅合成测试口令。 |
| 安装包管理员/许可证义务 | 真实管理员安装/卸载未验证；GPL/LGPL 合规为工程材料与声明，非法律结论，最终由独立评审确认（见下）。 |
| AC-V2-14 2A 内部原因枚举（D2） | **PASS（受限）**：对外 Known/Unknown 文案、卷信息与 0/0 哨兵正确无误；内部 <code>CapacityUnknownReason</code> 对“两项均空/仅一项合法另一项为空或非数字”等细分偏离 ADR-0003 §6.1 / AC-V2-14 冻结枚举，属已知低影响契约偏差 D2（见 §7.1）；不改变对外行为，不改冻结二进制。 |
| AC-V2-30 / AC-V2-33 文档项 | **原 t9 快照 FAIL → verifier 补充复查 t9-S1 改判 PASS（受限）**：原 FAIL 因旧 README 为 v1 与 t11 未出；t10 重写后 verifier 在报告 §13.2/§13.3 独立复核：最终 GUI <code>f914…</code> 实际显示完整版权句/链接，README 含完整句/链接、准确许可结构与源码风险披露（AC-V2-30，受限仅指 LGPL 源码可得性/FLOSS 法务结论非 verifier 可证）；README 17 章覆盖完整、风险披露忠实、报告已交付（AC-V2-33，受限因最终独立评审 t11 未出，且当时 D2 文字待本版微调）。**不是纯 PASS，最终由 t11 裁决**；补充结论绑定初版 README <code>829c…</code>，本版修订后待 verifier 以新哈希复核。 |

**补充复查计数（verifier t9-S1 §13.4，最终由 t11 裁决）**：原快照纯 PASS 14 + PASS（受限）13 + 未验证 4 + FAIL 2；补充后 **纯 PASS 13（AC-V2-01..07、10、11、12、18、19、25）、PASS（受限）16（原 13 条 + AC-V2-14、30、33）、未验证 4（AC-V2-16、20、27、29）、FAIL 0**。FAIL 0 不等于全部通过：4 条未验证与 16 条受限（证据范围、D2、法务/最终评审待定）须由 t11 权衡。

---

## 14. 故障排查

> 排障时请保留**脱敏后**的错误码/中文说明、模式、盘符、复现步骤与时间；不要粘贴真实密码、Authorization、Cookie、令牌、完整凭据 URL 或账号下其他个人文件名。应用错误消息不含密码；CLI stderr 单行 <code>ERROR&lt;TAB&gt;错误码&lt;TAB&gt;说明</code>。

### 14.1 模式、WinFsp 与挂载

| 现象 / 错误码 | 可能原因 | 处理 |
| --- | --- | --- |
| <code>WINFS_UNAVAILABLE</code> / GUI 提示 WinFsp 不可用 | 未安装官方 WinFsp 2.2；版本为 2.1/其它；DLL 加载或驱动/服务未就绪；安装异常 | 运行 <code>winwebdav-cli status</code> 看 <code>WINFS</code> 行；只读检查 <code>Get-Service WinFsp.Launcher</code> 与官方安装（控制面板/已安装应用应显示官方 WinFsp；本机实测显示 WinFsp 2026、版本 2.2.26323，以实际安装的 2.2.x 为准）。运行随附 <code>WinWebDAV-Setup.exe</code> 修复/安装官方 MSI（需 UAC），或重新运行安装包并重启后重试。确需临时兼容时**由用户显式**选择 WebClient 兼容模式/加 <code>--mode webclient</code>；应用不会自动切换。不要复制 2.1 DLL 到 exe 同目录，不要绕过 UAC/签名 |
| WinFsp 安装失败/安装器退出非零或 7 | WinFsp MSI 被取消/失败/要求重启/另一安装进行中；安装器载荷哈希不符 | 查看 <code>%TEMP%\WinWebDAV-Setup.log</code> 的 <code>WINFSP …</code>/<code>MSI FAILED</code> 与 <code>%TEMP%\winfsp-msi.log</code>；按提示重启或解决 Windows Installer 问题后重试。失败时应用文件未复制、不显示成功。不要在未确认前手动删共享 WinFsp |
| <code>WEBCLIENT_UNAVAILABLE</code> 或 WebClient 模式挂载失败 | 显式选了 WebClient，但 WebClient 服务未运行/被禁用/提供程序不可用；策略/认证/网络/证书问题 | 查看 <code>Get-Service WebClient</code>；由管理员按 Windows 官方方式处理服务/策略（应用不修改）。推荐显式切回默认 WinFsp（若可用）。不会自动切换模式 |
| <code>AUTHENTICATION_FAILED</code> | 用户名/密码错误、权限不足、认证方式不被应用内引擎或 WebClient 支持；同一服务器冲突凭据 | 核对账号与认证方式（引擎已测 Basic/123pan；不承诺 NTLM/Digest 等）；不要反复尝试真实账号以免锁定。应用内引擎与 WebClient 的认证行为不同，可显式切换对照 |
| <code>NETWORK_ERROR</code> / <code>MOUNT_FAILED</code> | 主机不可达、DNS/TLS/超时、证书不受信任/主机名不匹配、代理、服务器错误、WebDAV 响应异常 | 检查 URL/网络/代理/服务器/系统时间与证书信任。应用不忽略证书错误；自签证书须由用户/管理员在受信任存储另行信任（测试不绕过）。WinFsp 模式下错误来自应用内引擎，不等同于 WebClient 失败 |
| <code>INSECURE_HTTP_NOT_ALLOWED</code> / HTTP 失败 | 明文 http 未显式允许；或 WebClient <code>BasicAuthLevel=1</code> 等策略阻止 | 优先改用 HTTPS。确需 http：GUI 风险确认；CLI 加 <code>--allow-http</code> 并注意警告；WebClient 模式仍受系统策略约束（不改注册表）。5C 不会自动挂明文 HTTP，需手动连接 |
| <code>INVALID_URL</code> / <code>UNSUPPORTED_SCHEME</code> / <code>INVALID_CREDENTIALS</code> / <code>INVALID_PROFILE</code> / <code>PROFILE_NOT_FOUND</code> | URL 非 ASCII/含 userinfo/query/fragment/点段/反斜杠/坏端口等；非 http/https；用户名为空或含控制字符、密码含 NUL；配置名空/超 128 标量；profile id 不存在 | 使用 ASCII 规范化 http/https URL（中文路径百分号编码、域名 punycode）；用户名必填非空；检查配置 id。详见 ADR-0001 §8.4/§9 与 CLI 帮助 |
| <code>DRIVE_IN_USE</code> / <code>NO_FREE_DRIVE_LETTER</code> / <code>INVALID_DRIVE_LETTER</code> | 显式盘符被本地卷/光驱/外部映射/其他虚拟盘占用；D–Z 无空闲；A/B/C 或非法输入 | 选择 D:–Z: 中空闲盘符；自动按 Z→D；应用不覆盖/不驱逐外部映射或其他进程虚拟盘（包括另一个前台 CLI 的盘）。用 GUI/资源管理器确认占用来源 |
| <code>SAVED_PASSWORD_UNAVAILABLE</code> / <code>CREDENTIAL_PROTECTION_FAILED</code> | 配置无保存密码或 URL/用户名与配置不一致；DPAPI 密文损坏/换用户/复制自其他机器 | 重新输入密码并显式勾选记住；在 GUI 取消记住/删除配置以清旧密文；CLI 用 <code>--password-stdin/--password-env</code> 覆写。Saved 仅当前 Windows 用户可解密 |
| <code>CONFIG_CORRUPT</code> / <code>CONFIG_IO</code> | config/mounts/ui JSON 损坏、缺字段、非法值或版本不支持；<code>%APPDATA%</code> 不可用/不可写 | 先备份再修复或删除损坏文件；确认 APPDATA 权限/空间。核心不静默覆盖 config/mounts；ui.json 损坏回退每次询问且不自动重挂、不自动覆盖，可在“设置”页/托盘菜单恢复或显式修改，或退出后修复。不要用真实凭据做测试 |

### 14.2 容量与系统显示

| 现象 | 解释与处理 |
| --- | --- |
| GUI/CLI 显示 <code>容量未知（服务端未提供配额）</code>；Explorer 无容量条或显示 0 字节 | 服务端未同时提供合法 RFC 4331 两项（123pan 实测如此）。这是 2A 的诚实结果，不是挂载失败或应用故障。卷信息 total/free=0 是“无容量”哨兵，绝不代表网盘真实容量；请以应用文字为准，不要尝试通过修改本地盘/注册表“修数字” |
| <code>Get-Volume</code> 查不到 Y:/X: | 实测该 cmdlet 不列出 WinFsp 卷（Known/Unknown 均如此），不据此判定挂载失败；用 Shell“此电脑”、<code>GetDriveTypeW</code>、<code>Get-CimInstance Win32_LogicalDisk</code>、<code>Get-PSDrive</code>、直接访问盘符或 CLI/GUI 状态核对 |
| WebClient 模式 WMI/PSDrive 显示约 214 GB/本地 C: 风格数字 | Windows WebClient 在服务端无配额时回退本地系统盘数字（v1 ADR-0002 实测）。应用不读取/不显示为真实，固定显示兼容模式未知文案 |
| 想看到非零真实容量 | 需要服务端同时返回合法 used/available；当前授权 123pan 不提供，尚无真实非零配额服务实例。可用仓库受控夹具/单测验证 Known 路径；不要伪造服务响应或填占位值 |

### 14.3 WinFsp 读写、所有权、CLI

| 现象 | 解释与处理 |
| --- | --- |
| 大文件写入失败/超过限制/写入很慢 | 应用内写路径是同步整文件镜像 PUT，单打开写入句柄上限 32 MiB，每次写/截断可能重传整文件，不是增量/断点续传；请减小文件/分批或显式使用其他合适客户端，不要认为超过 32 MiB 可写。不要与本机 C: 空间/Explorer 容量条混淆 |
| 新建目录/删除后短时间枚举不一致 | 真实服务异步可见延迟（t4 在 123pan 观察到删除后 15 s 内 PROPFIND 仍 207、目录稍后可见）；等待/刷新后重试。不要同时多句柄写同一文件；关闭/刷新后再读 |
| 写入后立即读回旧内容或另一程序看到不一致 | 无跨句柄缓存一致性；由同一句柄完成写入/关闭/刷新后再用其他句柄读取；失败/断网时不要假定远端已提交（本地合成测试覆盖失败不提交，真实服务边界有限） |
| CLI 默认 <code>mount</code> 打印三行后“卡住”不返回 | 这是 WinFsp 前台常驻设计：进程保持托管虚拟盘。按 Ctrl+C/Ctrl+Break 安全卸载后打印 UNMOUNTED 并退出 0；需要脚本一次性挂载请显式 <code>--mode webclient</code>（受 WebClient 限制）。关闭终端/强杀可能导致虚拟盘随进程消失且无 UNMOUNTED 输出 |
| <code>winwebdav-cli unmount Y:</code> 返回 <code>NOT_MANAGED</code> / 退出 1 | 若 Y: 是另一个前台 CLI/GUI 进程托管的 WinFsp 虚拟盘，本进程不拥有它，绝不跨进程停止；到托管窗口按 Ctrl+C 或在该 GUI 中断开/安全退出。若为外部 WebClient 映射/本地卷也返回 NOT_MANAGED；若盘符本不存在返回 NOT_CONNECTED。CLI 选择“直接关闭/托盘退出”清理自己的盘才成功 |
| <code>--version</code>/<code>--help</code> 输出比预期多行 | 最终 CLI <code>f064…</code> 按 BLK-02 在首行版本后追加完整许可公告：<code>--version</code>/<code>-V</code> 共 7 行 651 B（首行仍精确 <code>winwebdav-cli 0.2.0</code>，第二行空行），<code>--help</code>/<code>-h</code>/<code>mount --help</code> 末尾空行后同一 630 B 公告块（共 8593 B）。这是预期声明不是错误；脚本读取首行版本，<code>status</code>/<code>list</code>/<code>mount</code> 机器输出未加公告。仅接受旧单行/固定总字节的脚本需调整 |
| 新进程 <code>list</code>/<code>status</code> 看不到前台 CLI 的 WinFsp 盘 | 正常：WinFsp 虚拟盘是托管进程内本地卷，非 WNet 连接，无法由另一个短命 CLI 进程枚举；看盘符/Shell/DriveType 或托管程序显示。独立 <code>status</code> 仍报告 WINFS 可用性；<code>list</code> 仅 WNet 映射 |
| 卸载工具显示占用/失败 | GUI 显式退出失败会保留进程并列出失败盘符；关闭占用文件/程序后重试。WebClient <code>UNMOUNT_FAILED</code> 保留托管记录可重试；<code>NOT_MANAGED</code> 是保护拒绝，不是强制卸载入口；无 <code>--force</code> |

### 14.4 托盘、关闭、自启、5C 与安装

| 现象 | 解释与处理 |
| --- | --- |
| 点关闭按钮弹三选一；想恢复每次都问 | 在“设置”页关闭行为三单选选回“每次询问”，或点托盘右键菜单 <code>关闭时每次询问</code>（两者同步保存为 ask）；也可退出后把 ui.json <code>close_action</code> 改 <code>ask</code>。若 ui.json 损坏/只读会回退询问并提示；修复 APPDATA 权限/文件。取消从不记忆；直接关闭/最小化可勾选“记住我的选择” |
| 直接关闭后下次登录没有自动重挂 | 设计如此：成功显式退出会清空 <code>auto_remount</code>（直接关闭与托盘退出同）。要下次自动恢复，请最小化到托盘保持运行直到 Windows 注销/关机/重启（会话结束保留记录），并在应用勾选自启；或在崩溃/强杀后由下次 <code>--minimized-to-tray</code> 启动恢复。显式断开、取消记住密码、删除配置也会移除记录 |
| 已勾选自启但登录没有启动/没有自动挂载 | 检查 <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV</code> 是否存在且数据等于当前安装 exe 的带引号绝对路径 + <code> --minimized-to-tray</code>；路径/参数不符时复选框显示未勾选且不自动改写，重新勾选即可。只有带该参数启动才执行 5C；仅记录中的 HTTPS 配置、配置仍存在且有 DPAPI 保存密码才会尝试；失败只托盘气泡/状态提示并保留记录，不弹模态框、不自动切模式、不自动重试循环。检查托盘图标/恢复主窗口看状态。真实 Run 写入未独立实测，按第 9 节手动在测试账户验证 |
| 明文 HTTP 配置没有自动重挂 | 设计如此：明文 HTTP 每次必须显式允许，5C 跳过并清理该记录、手动连接。没有保存密码/仅选配置未连接/配置被删同样不自动挂 |
| 托盘图标消失 | Explorer 重启后应用通过 TaskbarCreated 恢复；若应用已退出则图标应消失。若启动时托盘创建失败会回退显示主窗口；若界面被遮挡/在其它虚拟桌面请恢复窗口或用任务管理器确认进程。不要把托盘暂时未响应直接当崩溃；新版四页 <code>a270…</code> 平台报告 tray 探针 8/8 通过，旧 <code>f914…</code> 首轮一次时序暂态并复跑通过仅属历史；可重试双击/菜单 |
| Windows 提示“未知发布者” | 应用 exe 与安装器未做 Authenticode 签名（官方 WinFsp MSI 保留原签名）。核对第 3 节 SHA-256 后按正常 UAC 流程运行；不要关闭 SmartScreen/杀软或绕过安全提示。签名缺口/公开源码可访问性风险见第 13、15 节 |
| 安装失败/升级拒绝/卸载后自启残留 | 查看 <code>%TEMP%\WinWebDAV-Setup.log</code>、<code>uninstall.log</code>。升级须同目录、不允许降级，先正常退出 GUI 与前台 CLI；WinFsp 失败中止整个安装。默认卸载保留 <code>%APPDATA%\WinWebDAV</code>（数据仍在不是失败）；需删除用 <code>/CLEANUSERDATA=1</code> 或手动。共享 WinFsp 永不随本应用卸载；若用另一个管理员账户卸载，原用户 Run 值可能残留，可用原用户运行应用取消勾选或手动删除该值。正式安装未在开发会话管理员实测，见第 13 节 |

---

## 15. 许可与第三方声明

> 以下为工程许可/声明索引，**不构成法律意见**。发布包已随附许可原文与第三方声明；最终合规结论由独立评审（t11）与必要时的法务确认。本 README 由 t10 按现有交付材料如实整理，不修改根 <code>LICENSE</code>、<code>vendor</code> 原件、产品源码或 verifier 报告。

### 15.1 本项目 WinWebDAV 自有源码（MIT）

- WinWebDAV **自身源码**采用 **MIT License**，Copyright (c) 2026 qfmc7040；全文见仓库根 [LICENSE](LICENSE)（1,086 字节，SHA-256 <code>a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436</code>，既有文件原样保留）。各 workspace 包 <code>license = "MIT"</code>。**MIT 只描述项目自有源码，不表示发行二进制整体仅受 MIT 约束。**
- **发行二进制不是“全部 MIT/仅 MIT”**：<code>WinWebDAV.exe</code> 与 <code>winwebdav-cli.exe</code> 静态链接 LGPL-3.0-only 组件 <code>winfsp</code> 与 <code>winfsp-sys</code>，并随附独立第三方 WinFsp 官方安装器（GPLv3 + FLOSS 例外，运行时延迟加载其 DLL）。安装目录随附 <code>LICENSE</code> 与 <code>licenses\</code>（WinFsp-LICENSE、LGPL-3.0、GPL-3.0、MIT、Apache-2.0、Unicode-3.0）及更新后的 [installer/assets/THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt)（25,510 B / <code>da2273c9…</code>）。

### 15.2 WinFsp（GPLv3 + FLOSS 例外，官方独立组件）

- **WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos**
- WinFsp 项目仓库：<https://github.com/winfsp/winfsp> 。WinFsp 是 Bill Zissimopoulos 的独立项目；本项目不拥有 WinFsp，也不对其提供担保。
- WinFsp 以 GPLv3 发布并附带 FLOSS 例外：允许符合 FLOSS/OSD 条件的软件链接平台 WinFsp DLL，并允许分发**未经修改**的官方 WinFsp 安装器。例外还要求保留上述版权声明与仓库链接于用户界面和面向用户的文档、且不与专有（非 FLOSS）软件链接/混合分发。
- WinFsp 是独立第三方项目，不归本项目所有；本项目自有源码为 MIT（属 FLOSS/OSD 许可），发行二进制还包含 LGPL-3.0-only 组件（见 §15.3），但不含专有组件；随附 [vendor/winfsp/winfsp-2.2.26323.msi](vendor/winfsp/winfsp-2.2.26323.msi) 为官方原件未修改字节（2,220,032 B，SHA-256 <code>36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19</code>），保留官方签名/内嵌许可。许可原文 [vendor/winfsp/LICENSE.txt](vendor/winfsp/LICENSE.txt)（36,658 B，<code>68ae2fa9…</code>）含 GPLv3 全文与例外，安装后为 <code>licenses\WinFsp-LICENSE.txt</code>。
- **可见声明（最终四页 GUI <code>a270…</code>；旧 f914 三行文案已归档为历史）**：最终 GUI 在“关于 WinWebDAV”页显示四行精确文本（platform-dev license 探针与 verifier S3 已观察；最终 S4 复核待落盘）：
  1. <code>WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos</code>
  2. <code>https://github.com/winfsp/winfsp</code>（只读文本/可点击固定官方 HTTPS；SS_NOTIFY）
  3. <code>WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。</code>
  4. <code>WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。</code>

  关于页另列项目仓库 <code>https://github.com/qfmc7040/Win-webdav</code>、作者 GitHub 主页 <code>https://github.com/qfmc7040</code>、winfsp-rs 上游 <code>https://github.com/SnowflakePowered/winfsp-rs</code> 三个固定编译期 HTTPS 链接，并内嵌完整 <code>THIRD-PARTY-NOTICES.txt</code> 与结构化摘要于只读滚动详情框（离线可读）。CLI <code>--version</code>/<code>-V</code> 与 <code>--help</code>/<code>-h</code>/<code>mount --help</code> 也以逐字节相同的 630 B 许可公告输出完整 WinFsp 句、仓库链接、MIT/LGPL 准确层级与静态链接警示（见 §10.5）。本文档、更新后的 [INSTALL.md](installer/assets/INSTALL.md)（29,726 B / <code>11d8235a…</code>）与 <code>THIRD-PARTY-NOTICES.txt</code>（25,510 B / <code>da2273c9…</code>）均含完整版权句/链接；安装器许可页显示第三方声明。旧 <code>f914…</code> 的三行旧文案（“本项目 WinWebDAV 以 MIT 许可证发布…”）及 CLI <code>d33…</code> 无许可公告仅属旧冻结历史，不再出现在最终产物。
- 产品运行时通过 Rust 绑定调用用户机器上由官方安装器安装的 WinFsp DLL；不把 WinFsp DLL/驱动静态并入应用 exe，也不在 dist/安装包中随附任何 2.1 运行 DLL。卸载 WinWebDAV 不卸载共享 WinFsp。

### 15.3 winfsp / winfsp-sys Rust crates（LGPL-3.0-only，静态链接，单独声明）

- 两个应用 exe（GUI 与 CLI）**静态链接**下列两个 Rust crate 的代码，二者上游均为 **GNU Lesser General Public License version 3 only（LGPL-3.0-only）**，上游项目：<https://github.com/SnowflakePowered/winfsp-rs> 。必须单独声明，不能只写项目 MIT：

| crate | 版本 | 来源/校验和 | 是否修改 |
| --- | --- | --- | --- |
| <code>winfsp</code> | <code>0.13.3+winfsp-2.1</code> | crates.io 归档 SHA-256 <code>ab763d812d25be5ff6538bb8fa54339b5a210f5f2c26dfb589760563ee77d1d6</code>（与 Cargo.lock 一致） | 未修改源码 |
| <code>winfsp-sys</code> | <code>0.12.2+winfsp-2.1</code> | 上游 crates.io 归档 SHA-256 <code>ccbd5e0f3ca3a2e672a38993120c825247360be56d5592e122f02dbe17595f3a</code>；本项目使用**修改版** | <code>vendor/winfsp-sys</code> 本地补丁 |

- <code>winfsp-sys</code> 修改仅两文件：<code>Cargo.toml</code> 移除 <code>bindgen</code>/<code>windows-registry</code> 构建依赖并把 <code>system</code> 特性置空；<code>build.rs</code> 改为复制随包预生成 bindings、定位 vendor 内导入库并保留可选 <code>WINFSP_DLL_OUTPUT_PATH</code> 复制行为（本项目发布构建不设置它到 dist）。修改后的完整源码在仓库 <code>vendor/winfsp-sys</code>，<code>src/lib.rs</code>/<code>src/bindings.rs</code> 与上游一致；详细逐文件校验和见 <code>THIRD-PARTY-NOTICES.txt</code>。该目录携带的上游 2.1 链接辅助文件（<code>.lib/.dll/.pc/.gitrev</code>）只用于编译链接，不进入 dist/安装包；运行时仅加载官方安装的 WinFsp 2.2 <code>winfsp-x64.dll</code>。
- 随附 <code>licenses\LGPL-3.0.txt</code>（LGPLv3 全文）与 <code>licenses\GPL-3.0.txt</code>（LGPLv3 援引的 GPLv3 全文；亦含于 WinFsp 许可原文）。<code>THIRD-PARTY-NOTICES.txt</code> 列出上游仓库、版本、归档校验和、修改说明与对应源码提供说明。
- **对应源码/重链接材料状态与未关闭风险 BLK-01（必须披露）**：LGPL 静态链接要求向收件人提供对应源码/可重建、可重链接材料并允许为调试修改重新链接等。未修改的 <code>winfsp</code> 对应上游仓库/crates.io 归档（校验和见上）；修改后的完整 <code>vendor/winfsp-sys</code>、<code>Cargo.lock</code>、构建与安装脚本位于本项目源码树，项目声明的源码仓库 URL 为 <code>https://github.com/qfmc7040/Win-webdav</code>。但**截至最终版本打包，安装包只携带二进制、官方 MSI 原件与许可/声明文本，不含完整对应源码归档；v2 源码是否已提交、打标签并公开可匿名访问须由发布负责人实际发布后核实（目前未核实、未实际发布）**。在发布负责人实际提供与所持二进制对应的完整源码归档/可核验发布标签及 LGPLv3 要求的可重链接材料（或经法务确认的替代合规方案）前，不能仅凭说明、仓库地址或开发机路径视为已履行 LGPLv3 义务；**BLK-01 尚未解除**，与 BLK-03（未签名、管理员验收未完成）一并交 t11/发布负责人决定。本 README 不宣称许可已完全合规。

### 15.4 其他第三方组件与合规状态

- **合规状态**：最终界面/文档已按 BLK-02 整改（四页关于页、CLI 公告、重写 NOTICES/INSTALL）；是否关闭由 t11/S4 复核。**BLK-01（LGPL 对应源码/重链接材料未实际公开交付）与 BLK-03（未签名、正式管理员安装未验收）仍未解除**；本节的声明/许可原文是工程合规材料，不是法律结论。
- **Rust crates**：Windows x64 release 实际依赖图共 114 个 crates（含 <code>winfsp</code>；<code>winfsp-sys</code> 单列），名称、版本、声明的许可、校验和、上游链接见 <code>THIRD-PARTY-NOTICES.txt</code>（由 [installer/tools/generate_notices.py](installer/tools/generate_notices.py) 与 [installer/deps-license-snapshot.json](installer/deps-license-snapshot.json) 生成/审计）；适用 MIT、Apache-2.0、Unicode-3.0 等全文在 <code>licenses\</code>；其他平台条件条目未进入 Windows 构建图、未分发，未猜测其许可。主要直接依赖包括 <code>windows-sys</code>、<code>serde</code>/<code>serde_json</code>、<code>reqwest</code>/<code>native-tls</code>、<code>roxmltree</code>、<code>url</code>、<code>base64</code>、<code>winfsp</code>/<code>winfsp-sys</code> 等。
- **Inno Setup**：安装器由 Inno Setup 7（本发布 7.2.0-preview-1）编译；Inno Setup 版权归 Jordan Russell、Martijn Laan 等作者，<https://jrsoftware.org/isinfo.php>，适用 Inno Setup License；生成的安装器运行库随 <code>WinWebDAV-Setup.exe</code> 分发，不包含 Inno Setup 自身源代码。安装器源码 [installer/WinWebDAV.iss](installer/WinWebDAV.iss)、载荷锁 [installer/payload-lock.json](installer/payload-lock.json)、声明模板/许可原文在 <code>installer/assets</code>。Windows 名称与组件归 Microsoft。
- 最终许可原文与完整清单随安装目录/发行物提供：[INSTALL.md](installer/assets/INSTALL.md)（29,726 B / <code>11d8235a…</code>）、[THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt)（25,510 B / <code>da2273c9…</code>）、<code>installer/assets/licenses/*.txt</code>（安装为 <code>licenses\</code>，WinFsp 原文为 <code>licenses\WinFsp-LICENSE.txt</code>）。若需分发/商用，请由发布负责人确认 WinFsp FLOSS 例外条件、LGPL 源码提供/重链接与商标/签名等全部义务；归档脚本 <code>scripts/build-source-archive.py</code> 只生成材料，未实际发布/交付前不构成义务已履行。

---

## 16. 验证证据、复现与目录结构

### 16.1 证据文档索引

| 文档 | 内容 |
| --- | --- |
| [docs/verification-v2.md](docs/verification-v2.md) | **v2 独立验证报告与补充复查**（verifier t9；2026-12-27 追加 §13 t9-S1）：§1–§12 为原 t9 报告快照（最终哈希独立复算、构建门禁/PE、WinFsp 默认 E2E、2A Known/Unknown、WebClient 回退、GUI 托盘/关闭/自启探针、安装包静态/沙箱证据复核、卫生扫描、AC-V2 原判定、O1–O4/L1–L5、复现命令）；§13 为 verifier 在 t10 初版 README 后的补充复查意见（AC-V2-30/33 原 FAIL→PASS（受限）、AC-V2-14 纯 PASS→PASS（受限）并记录 D2、补充后计数、计数口径更正、D2 映射与影响、其他精度笔记）。原快照作为历史保留不改写；补充结论绑定初版 README <code>829c…</code>，最终发布结论待 t11。报告由 verifier 持续追加/刷新证据（§13 落盘后仍补充了静态打包重跑等证据），最新字节数、哈希与证据以磁盘和 verifier 记录为准。§15 为 t9-S3 阶段性记录（CLI 候选 f064… 独立 49/49、E2E73/73、WebClient17/1BLOCKED、246 tests、旧 e5c1 候选废弃等），明确不构成最终绑定；最终三件 a270/f064/baf4 与本版 README 的 t9-S4 待 verifier 追加 |
| [docs/adr-0003-winfsp-v2.md](docs/adr-0003-winfsp-v2.md) | v2 架构/API/容量/生命周期/安装/许可冻结契约与 H1–H14 假设 |
| [docs/requirements-v2.md](docs/requirements-v2.md) | v2 可测验收项 FR-V2-01..39、NFR-V2、AC-V2-01..33、追溯矩阵、结论门槛 |
| [docs/review-v2.md](docs/review-v2.md) | t11 独立评审/整改要求（M1–M4、BLK-01/02/03、D2/测试/文档意见）；为整改前评审记录，最终复审 t11-R 需基于最终源码/新产物重做，不代表问题已关闭 |
| [docs/adr-0001-mount-architecture.md](docs/adr-0001-mount-architecture.md)、[docs/adr-0002-network-location-and-capacity.md](docs/adr-0002-network-location-and-capacity.md)、[docs/requirements.md](docs/requirements.md)、[docs/test-plan.md](docs/test-plan.md)、[docs/verification.md](docs/verification.md)、[docs/review.md](docs/review.md) | v1 冻结历史记录（0.1.0）；不被 t10 修改，不再描述当前 v2 行为 |
| [installer/assets/INSTALL.md](installer/assets/INSTALL.md) | 最终更新版（29,726 B / <code>11d8235a…</code>）：安装/升级/卸载、WinFsp 检测、静默命令、日志、数据策略、沙箱变体说明、管理员手动验收命令 §9、四页 GUI/CLI 公告摘要、许可/源码状态 §10 |
| [installer/assets/THIRD-PARTY-NOTICES.txt](installer/assets/THIRD-PARTY-NOTICES.txt) | 最终更新版（25,510 B / <code>da2273c9…</code>）：许可结构三条（自有源码 MIT / 二进制含 LGPL-3.0-only / WinFsp 独立第三方）；WinFsp 版权句/链接/MSI 哈希/例外；winfsp 与 winfsp-sys 单行完整校验和/修改说明/源码状态；114 crates 清单 |
| [installer/payload-lock.json](installer/payload-lock.json) | 最终安装器载荷锁（SHA-256 <code>6c2d2ace…</code>）：12 项载荷源路径/大小/SHA-256（GUI a270…、CLI f064…、新 NOTICES da2273…、新 INSTALL 11d8235a… 等）与官方 MSI 冻结值；构建前/静态复核依据 |
| <code>tests/v2/evidence/**</code>、<code>tests/v2/lib/**</code>、<code>tests/v2/verify_*.py</code> | verifier 实际运行脚本与脱敏证据/日志（非发布载荷，不进入安装包） |
| <code>target/ui4-evidence/**</code>、<code>target/blk02-cli-evidence-final/**</code>、<code>target/t8-evidence/**</code>、<code>target/*-evidence/**</code> | 实现/发布阶段团队证据：四页 GUI 报告与截图（report.md/final-hashes.txt）、CLI 候选报告、最终 Setup 生产构建日志与 final-ui4-sandbox-regression.json、旧 t7/t8 报告等；不属于 Git 跟踪交付/安装载荷，路径为工作区构建产物；<code>target/source-offer/**</code> 为未发布候选/过时中间归档，不属交付物 |

### 16.2 目录结构（v2，精简）

~~~text
.
├─ Cargo.toml / Cargo.lock              # workspace 四成员，版本 0.2.0，依赖锁定
├─ rust-toolchain.toml                  # 1.101.0-x86_64-pc-windows-msvc（rustfmt/clippy）
├─ .cargo/config.toml                   # rsproxy 镜像 + 静态 CRT + /DELAYLOAD:winfsp-x64.dll
├─ LICENSE                              # MIT 原文（未改）
├─ README.md                            # 本 v2 用户/运维/许可/验证说明
├─ crates/
│  ├─ winwebdav-core/                   # 核心库：v1 冻结 API + v2 mount_v2/unmount_v2/list_drives/shutdown、DPAPI、配置/状态、WebClient 后端
│  ├─ winwebdav-fs/                     # 应用内 WebDAV 引擎 + WinFsp FileSystemContext/manager（含 M1–M4/D2 修复）+ winwebdav-vdisk 自测入口（不进安装包）
│  ├─ winwebdav-cli/                    # 控制台 CLI 0.2.0（list/status/mount/unmount）
│  └─ winwebdav-app/                    # 四页主题原生 Win32 GUI 0.2.0：首页/挂载/设置/关于（about.rs 内嵌声明、theme.rs owner-draw 导航）、托盘/关闭/ui.json/自启/5C；build.rs 嵌清单
├─ vendor/
│  ├─ winfsp/winfsp-2.2.26323.msi       # 官方未修改 MSI（随安装包）
│  ├─ winfsp/LICENSE.txt                # GPLv3 + FLOSS 例外原文
│  └─ winfsp-sys/                       # winfsp-sys 本地修改版源码（LGPL-3.0-only；链接辅助 DLL 不随 dist）
├─ dist/                                # 被 gitignore；本地最终三产物（见第 3 节）
├─ installer/
│  ├─ WinWebDAV.iss                     # Inno Setup 7 脚本（正式 admin / SANDBOX_TEST）
│  ├─ payload-lock.json                 # 载荷大小/SHA-256 锁
│  ├─ assets/{INSTALL.md, THIRD-PARTY-NOTICES.txt, licenses/*.txt}
│  └─ tools/generate_notices.py、deps-license-snapshot.json
├─ scripts/
│  ├─ build.ps1                         # release 构建并复制 GUI/CLI 到 dist
│  ├─ build-installer.ps1               # 校验载荷锁后调用 ISCC 构建 Setup
│  └─ build-source-archive.py           # 对应源码归档脚本（正式归档须待发布负责人实际发布；候选不属交付）
├─ tests/
│  ├─ e2e/                              # v1 本地夹具/探针 + GUI 探针（gui_visibility_probe.py 等）
│  └─ v2/                               # verifier 独立验证/候选审计脚本、lib、脱敏证据
├─ docs/                                # v2 ADR/requirements/verification/review-v2；images/ui-four-pages 四页截图；v1 冻结历史文档
└─ target/                              # 构建缓存/团队证据（gitignore，不属发布载荷）
~~~

### 16.3 最终发布结论由谁给出

- **旧物与最终物分开**：旧 f914/d33/2876 + 旧 README 811f 的 t9 原报告/S1/S2（改判后纯 PASS 13、PASS受限16、未验证4、FAIL0）仅属历史结论，**不得把本 README 当作“全部 AC 通过”的证明**，FAIL 0 也不等于全部通过。对最终 a270/f064/baf4 与本版 README，verifier 将只读审计并追加 **t9-S4**；最终独立评审/整改复审由 **t11（review-v2 后续复审）** 依据全部证据、最终源码 M1–M4/D2 修复、许可/发布风险与最终交付物给出。在 S4/t11 落盘前，本 README 不预判最终 AC 计数或宣称全部通过、全部 BLK 关闭。
- 若最终发布评审要求关闭未验证项，建议优先：真实管理员测试机按 INSTALL.md §9 执行正式安装/升级/卸载与真实 WinFsp 缺失安装；在受控测试账户真实写入 HKCU Run 并恢复；解决 WebClient 内容读取环境或仅明确降级为兼容性限制；完成 LGPL 对应源码公开可访问/归档提供并取得法务/评审确认；按需要补 Authenticode 签名或明确未签名分发风险。
- 不要为追求“全绿”修改旧测试断言、伪造配额、把沙箱变体当正式安装、把团队运行时证据当 verifier 独立复跑，或删除/弱化许可声明；这些均违反 ADR-0003/requirements-v2 的诚信与合规要求。

---

## 17. 历史 v1 文档与契约索引

- v1 的架构决策 [ADR-0001](docs/adr-0001-mount-architecture.md)（WebClient/WNet、公共 API 冻结、配置/DPAPI/mounts schema、CLI v1 合约）、[ADR-0002](docs/adr-0002-network-location-and-capacity.md)（网络位置入口与容量回退披露）、[requirements.md](docs/requirements.md)（REQ-WINWEBDAV-V1，AC-01..26）、[test-plan.md](docs/test-plan.md)、[verification.md](docs/verification.md)（v0.1.0 验证）、[review.md](docs/review.md) 保留为历史冻结记录，t1/t10 均未修改其内容。
- v2 对 v1 的增量/取代仅在 [ADR-0003 §2.2](docs/adr-0003-winfsp-v2.md) 与 [requirements-v2](docs/requirements-v2.md) 声明：默认 WinFsp、官方 MSI 随附安装、真实容量 2A、托盘/关闭/自启/5C、安装/升级/卸载与许可；v1 的公共 API（旧方法/旧错误码/旧 config/mounts）继续兼容并由旧回归测试保护。原 v1 README 已被本 v2 README 取代；v1 历史行为/数字请以冻结的 v1 文档与 [verification.md](docs/verification.md) 为准，不用于描述 0.2.0。
- 最终 v2 交付版本 **0.2.0**，最终哈希与当前验证状态见文首及第 3、13、16 节。旧 f914/d33/2876/README811f 的 t9 原报告与 S1/S2 已完成历史归档；最终 a270/f064/baf4 与新 README 的 verifier 只读复核 t9-S4 待追加，t11 整改后复审待完成。若文档与最终实现/验证报告有出入，以冻结产物、最终验证报告/补充和 t11 独立评审结论为准，并请报告维护者修订文档。







