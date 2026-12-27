# WinWebDAV v2 独立验证报告（t9 / verifier）

- 报告快照时间：2026-12-27 13:07–13:14（Asia/Shanghai，本机 Windows 11 x64，非管理员会话）。
- 验证对象：根 dist 的最终发布物（新 GUI/安装器 + 与旧版字节相同的 CLI），以及旧发布物已完成的取证；两者边界见下表。
- 验证范围：本报告只记录 verifier 实际运行的命令、读到的产物与日志，以及明确标注来源的团队证据。verifier 不修改产品代码、安装器、README 或 LICENSE；本次仅新增 tests/v2/** 与 docs/verification-v2.md。
- 凭据边界：真实授权 123pan 的测试账号/口令只存在于队长会话运行时，从未注入 verifier 子进程。本报告不包含真实账号、口令或真实临时目录名；测试只使用运行时随机生成的合成口令（经环境变量传给子进程，不写盘）或进程内合成 Basic 凭据。

## 1. 结论摘要

1. 最终产物哈希已独立复算并与 release-dev 通告一致：WinWebDAV.exe = 3,049,472 B / SHA-256 f914478f…（修复版，主窗口常显 WinFsp 完整版权句与链接）；winwebdav-cli.exe = 2,782,720 B / d33a1743…（未变）；WinWebDAV-Setup.exe = 4,590,296 B / 2876a993…。
2. 最终源码树上实际运行并通过：cargo fmt --all -- --check（exit 0）、cargo clippy --workspace --all-targets --locked --offline -- -D warnings（exit 0）、cargo test --workspace --locked --offline（230 passed / 0 failed）、cargo build --workspace --release --locked --offline（exit 0）。工具链为 cargo/rustc 1.101.0、rustfmt 1.12.0、clippy 0.1.101，活动工具链 1.101.0-x86_64-pc-windows-msvc。
3. 独立回环 WebDAV 夹具经最终 CLI（d33…）默认省略 --mode 实际挂载到空闲非 Z 盘符 Y:：MOUNTED / MODE winfsp / CAPACITY 容量未知（服务端未提供配额）；Shell「此电脑」出现 WinWebDAV (Y:) 类型 Local Disk，GetDriveTypeW=3（固定本地盘），Win32_LogicalDisk 显示 Local Fixed Disk；在挂载卷上完成读种子、新建中文/二进制内容、覆盖截短、建子目录、嵌套写、文件与目录重命名、逐项删除、卸载后盘符消失，本地读回 / 夹具存储 / 远端 HTTP GET 三方 SHA-256 一致。独立脚本 73 项检查全部 PASS。
4. 2A 容量：受控夹具 Known（used=268,435,456，available=805,306,368）时 CLI 精确显示「容量：总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB」，GetDiskFreeSpaceExW total/free/available = 1,073,741,824 / 805,306,368 / 805,306,368，Win32_LogicalDisk Size/FreeSpace = 1,073,741,824 / 805,306,368。缺省/空/缺一项/非法/零总量/溢出等 7 种 Unknown 情况 CLI 均为固定未知文案且 Win32 卷信息 total=free=available=0。WMI/Get-PSDrive 对 Unknown 显示的 0 或对 WebClient 显示的本地 C: 数字都不能当作真实容量；verifier 没有把真实 123pan 的容量标为真实。
5. WebClient 显式回退：--mode webclient 独立挂载到 X: 成功（一次性进程 exit 0，映射保留），WNet 返回远端、GetDriveTypeW=4、可列出远端种子、隔离 APPDATA 生成 mounts.json 与「网络位置」快捷方式（目标 X:\）；随后 CLI unmount X: exit 0，映射/盘符/快捷方式/托管记录全部清理，隔离临时目录删除。17 项 PASS。经该匿名明文 HTTP 回环映射打开文件内容被阻塞（夹具日志显示 PROPFIND 207 + GET 200，但三种 Windows 读法均报找不到文件），未证实产品 CLI 缺陷，也不把「WebClient 经盘符读写内容/真实服务读写」记为通过。
6. 新 GUI f914 独立运行探针：可见性/命中 75 项 PASS（含主窗口实际文本三行许可声明）；托盘/关闭/记住选择/恢复询问探针首次全量 7/8（tray_menu_show_from_hidden 一次暂态失败），单项重跑 PASS、全量重跑 8/8 PASS；自启/最小化到托盘/5C 隔离探针 6/6 PASS。真实 HKCU Run 写测脚本未获工具自动审查放行、未执行、未写注册表；真实 GUI 点击写 Run 仍属未独立验证（详见 §7.4）。
7. 安装包最终哈希与载荷锁定已独立静态复核（payload-lock 12/12 与磁盘文件一致，官方 MSI 2,220,032 B / 36ce01f9…与仓库 vendor 一致，项目 LICENSE、WinFsp LICENSE、THIRD-PARTY-NOTICES、INSTALL 与各许可文本哈希在 payload-lock 中吻合）。实际安装/升级/默认卸载/显式 CLEANUSERDATA 的非管理员行为来自 release-dev 沙箱变体最终回归证据（非 verifier 独立执行）；正式管理员安装、真实 msiexec 安装/升级未验证，按 AC-V2-29 记为未验证/部分通过而非 PASS。
8. 尚不能宣告全部 AC 通过：AC-V2-30 为 FAIL（新 GUI f914 与安装器资产已满足可见许可要求，但截至本报告快照根 README.md 仍是旧 v1，未含完整版权句/链接/v2 许可章节——属已知待办 t10）；AC-V2-33 为 FAIL（README 未更新、最终独立评审 t11 未出结论）。另有 AC-V2-16 真实 123pan 未由 verifier 独立复跑、AC-V2-20 真实 HKCU 写入未独立实测、AC-V2-27 WebClient 读写内容未验证、AC-V2-29 管理员安装未验证。最终发布结论由 t11 独立评审依据全部证据给出。

## 2. 产物与哈希（独立复算）

| 产物 | 状态 | 字节数 | SHA-256 | 说明 |
| --- | --- | ---: | --- | --- |
| dist/WinWebDAV.exe | 最终交付 | 3,049,472 | f914478fd1f9d964435f2817df29cf4c29652650dcd006bf1ae6e1d0e899355e | 修复版 GUI；主窗口实际显示完整 WinFsp 版权句+链接 |
| dist/winwebdav-cli.exe | 最终交付 | 2,782,720 | d33a174317ab9f5c42fbeeb45eb91475dc2df4148e8fa805ddf9f4e3ac63f29c | 与旧版 CLI 字节相同；本次 WinFsp/容量/WebClient 实测均用此哈希 |
| dist/WinWebDAV-Setup.exe | 最终交付 | 4,590,296 | 2876a9939412e93a716b193f1cd60a3576c086b13288430cdf4d1cb68a2e86f1 | release-dev 通告与磁盘实测一致；Inno 7.2.0-preview-1 |
| target/t8-evidence/old-release-e845-cd3e/WinWebDAV.exe | 旧发布物（已被替换） | 3,046,912 | e845652c14e26aec8a7e1becb42cd986346ee58123ea1f43b44188bc02f94fbd | 旧 GUI：二进制无版权句/链接；新 f914 已修复该缺口 |
| target/t8-evidence/old-release-e845-cd3e/winwebdav-cli.exe | 旧发布物 | 2,782,720 | d33a174317ab9f5c42fbeeb45eb91475dc2df4148e8fa805ddf9f4e3ac63f29c | 与最终 CLI 相同 |
| target/t8-evidence/old-release-e845-cd3e/WinWebDAV-Setup.exe | 旧发布物 | 4,579,536 | cd3e7a9eda320c19d9920862607dc974ea7087a2d1abe191cc58f305e58dda8a | 旧 Setup；不再作为最终交付 |
| vendor/winfsp/winfsp-2.2.26323.msi | 随附官方 MSI | 2,220,032 | 36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19 | payload-lock 与 release-dev 最终回归均为此值 |
| vendor/winfsp/LICENSE.txt | WinFsp 原始许可证 | 36,658 | 68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879 | 安装器复制为 licenses/WinFsp-LICENSE.txt |
| LICENSE | 项目 MIT 原文 | 1,086 | a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436 | 开头 MIT License；verifier 未修改；仓库中已有先前未提交差异不属 t9 |
| installer/assets/INSTALL.md | 安装说明 | 25,884 | 30faca5b5230376cefd7a83fec5ca10792ebd7f05a8d8cfd59c916c4f900ad12 | 含完整版权句/链接、管理员手动验收与限制 |
| installer/assets/THIRD-PARTY-NOTICES.txt | 第三方声明 | 25,056 | f522a79881023f387f2f48d48607dc94f6261608faa71d50971433ee2b1238ce | 含 WinFsp 句/链接/MSI 哈希、winfsp 与 winfsp-sys LGPL-3.0-only 单列、上游/版本/校验和/修改源码说明、Rust 依赖清单 |
| installer/assets/licenses/LGPL-3.0.txt | 随附许可 | 7,652 | 97628afebc60f026f5c2b25d7491c46a5c4ee61f693e7cfa07fbd2c03605979b | payload-lock 核对一致 |
| installer/assets/licenses/GPL-3.0.txt | 随附许可 | 34,795 | 05315fce6c35f79b8a35454828995fa26336f235895ac64557abc028f4ffcea2 | payload-lock 核对一致 |
| installer/assets/licenses/MIT.txt | 随附许可 | 1,078 | b85dcd3e453d05982552c52b5fc9e0bdd6d23c6f8e844b984a88af32570b0cc0 | payload-lock 核对一致 |
| installer/assets/licenses/Apache-2.0.txt | 随附许可 | 10,280 | 074e6e32c86a4c0ef8b3ed25b721ca23aca83df277cd88106ef7177c354615ff | payload-lock 核对一致 |
| installer/assets/licenses/Unicode-3.0.txt | 随附许可 | 1,995 | f5062c9a188d81dfe66b56db4182dcf9e4b17c0d9b0d311a8e20b3a1b075c443 | payload-lock 核对一致 |
| README.md（报告时点） | 旧 v1，未更新 | 58,101 | 514d99730c49492cbdae2eb62c5f8d9d2683f84335f92587e9ed012b8e72646b | 全文 0 次 WinFsp / LGPL-3.0-only / winfsp-sys / 版权句 / 仓库链接；mtime 2026-12-26；属 t10 待办，verifier 未修改 |

证据：tests/v2/evidence/artifact-hashes.txt、static-packaging.json、winfsp-runtime.txt。旧 GUI e845 与新 GUI f914 的许可字符串扫描：旧 exe 中完整句与仓库链接的 UTF-8/UTF-16LE 均不存在；新 exe 两者 UTF-8 均存在（tests/v2/evidence/license-strings-old-vs-new.txt）。

运行环境事实：WinFsp.Launcher 服务 Running；官方安装的 winfsp-x64.dll 文件版本 2.2.26323.ada6de1（200,816 B）；dist 仅含三个发布文件，无 winfsp-x64.dll 随附或 2.1 DLL。CLI 基线：winwebdav-cli 0.2.0；status 首行 WINFS available 2.2；list 无输出、退出 0（tests/v2/evidence/cli-status-baseline.out/.err）。

## 3. 构建门禁与 PE 审计（实际运行）

统一前置：export PATH="$HOME/.cargo/bin:$PATH"（非登录 shell 默认 PATH 找不到 cargo）；所有 cargo 命令在仓库根执行，离线且锁定。

| 命令 | 退出码 | 实际结果 / 证据 |
| --- | ---: | --- |
| cargo --version；rustc --version；rustup show active-toolchain | 0 | cargo 1.101.0 (6b5fa4792 2026-12-16)；rustc 1.101.0 (4fe83d837 2026-12-22)；1.101.0-x86_64-pc-windows-msvc (overridden by rust-toolchain.toml)；rustfmt 1.12.0-stable；clippy 0.1.101 |
| cargo fmt --all -- --check | 0 | 0 字节输出（tests/v2/evidence/fmt-check-final.log） |
| cargo clippy --workspace --all-targets --locked --offline -- -D warnings | 0 | Finished dev profile；无 warning/error（tests/v2/evidence/clippy-final.log） |
| cargo test --workspace --locked --offline | 0 | 合计 230 passed / 0 failed / 0 ignored：winwebdav-app 103；winwebdav-cli 7 + 15 + 1 = 23；winwebdav-core 37 + 10 + 10 + 21 = 78；winwebdav-fs 23 + 3 = 26（三个无测试探针 bin 各 0；winwebdav-vdisk bin 3 已计入 fs 26；doc-tests 0）。日志 tests/v2/evidence/test-workspace-final.log |
| cargo build --workspace --release --locked --offline | 0 | 重新编译 winwebdav-app 后 Finished release；target/release/winwebdav-cli.exe 与 dist 同哈希；target/release/WinWebDAV.exe 与冻结 dist 的差异见下方 O4 |

说明：在 ui-dev 许可修复前（旧 e845 时期）verifier 另跑过一次同样的 fmt/clippy/test，结果为 226 passed / 0 failed（app 99、cli 23、core 78、fs 26；tests/v2/evidence/test-workspace.log、clippy.log），与 t7 报告一致；最终源码树重跑为 230（新增 4 项 app 许可相关测试）。旧 96 项基线保留由 t2 报告（96 项）与 t7 报告（226 含旧 96）佐证，verifier 未逐项 diff 历史测试名。scripts/build.ps1 未由 verifier 重跑，避免覆盖已冻结 dist；最终打包/复制由 release-dev 在最终哈希通告中负责。

PE 审计（自写 tests/v2/lib/pe_audit.py 解析 PE32+ 导入表、延迟加载导入表、子系统；结果 tests/v2/evidence/pe-audit-dist-final.json）：

| 文件 | 格式/子系统 | 常规导入 winfsp-x64.dll | 延迟加载 | 动态 CRT 导入 | 常规导入数量 |
| --- | --- | --- | --- | --- | ---: |
| dist/WinWebDAV.exe f914… | PE32+ x64 / WINDOWS_GUI | 否 | 仅 winfsp-x64.dll | 无（无 VCRUNTIME/MSVCP/ucrtbase/api-ms-win-crt） | 18 个系统 DLL |
| dist/winwebdav-cli.exe d33… | PE32+ x64 / WINDOWS_CUI | 否 | 仅 winfsp-x64.dll | 无 | 11 个系统 DLL |

O4（可重现性观察，低严重性、如实披露）：verifier 用当前源码离线锁定重建的 target/release/WinWebDAV.exe 两次均为 c4aa3f3823317fe86da0d24a97f2be33b32181519a3174d593ddeb903532b35b（3,049,472 B），与冻结交付 dist/WinWebDAV.exe f914… 不同；两文件仅 24 / 3,049,472 字节不同，差异位于 PE 头/调试目录 GUID 类构建元数据范围（偏移 0x110、0x262b64、0x262b80、0x262b9c、0x263048），代码与字符串部分逐字节相同，两文件均含新许可句/链接。可能源于构建输出目录/构建标识等元数据，未进一步定位。因此：最终交付哈希以 dist f914… 为准（已由 ui-dev 冻结、release-dev 落盘、verifier GUI 探针实测）；不要用 target/release 本轮重建物替换 dist；verifier 不宣称 GUI 二进制跨构建环境逐字节可重现。release-dev 报告 Inno Setup 两次编译最终 Setup 得同哈希 2876…（团队证据）。证据：release-build-final.log、release-rebuild-repeat.log、rebuild-hash-diff.txt。

## 4. WinFsp 默认模式独立端到端（最终 CLI d33…）

脚本 tests/v2/verify_winfsp_e2e.py + 自写可配置 WebDAV 回环夹具 tests/v2/lib/dav_verifier_server.py + winenv.py；证据 tests/v2/evidence/winfsp-e2e.json（完整 73 项检查、OS 快照、哈希）与 winfsp-e2e.log。夹具仅绑定 127.0.0.1 临时端口，Basic 认证口令为进程内随机合成值；存储根与隔离 APPDATA 均为 %TEMP% 下唯一随机目录，创建前不存在，结束删除；未访问真实服务或用户真实 APPDATA。基线逻辑盘仅 C:/D:/E:，无 WNet 映射、无 WinWebDAV 进程、HKCU Run 无 WinWebDAV；脚本拒绝在 Run 值已存在时继续。选择空闲非 Z 盘符 Y:（不在基线、WNet 无连接、QueryDosDevice 无设备、路径不存在）。

主场景（省略 --mode，证明默认 WinFsp；夹具对根 PROPFIND 不返回配额元素）实际 stdout 前三行：

~~~
MOUNTED	Y:\	http://127.0.0.1:<临时端口>/dav/
MODE	winfsp
CAPACITY	容量未知（服务端未提供配额）
~~~

stderr 恰一行 WARNING INSECURE_HTTP（--allow-http 显式允许明文回环夹具）；进程保持前台常驻。未提权即可见盘符，基线未被占用。挂载时 OS 观察：

| 观察面 | Unknown（absent）实测 | Known 夹具实测 |
| --- | --- | --- |
| GetDriveTypeW(Y:\) | 3 = DRIVE_FIXED（本地固定盘语义） | 3 |
| QueryDosDeviceW(Y:) | \Device\Volume{…}（系统卷 GUID 设备，不是网络重定向） | 未重复记录 |
| WNetGetConnection(WNet) | rc 2250，不是 WNet 连接 | 同左（未单独记录，WinFsp 模式不写 WNet） |
| Shell.Application Namespace(17)「此电脑」 | Name = WinWebDAV (Y:)，Path = Y:\，Type = Local Disk | 同左 |
| Get-CimInstance Win32_LogicalDisk | DeviceID Y:，DriveType 3，VolumeName/FileSystem = WinWebDAV，Description = Local Fixed Disk，Size = 0，FreeSpace = 0 | Size = 1,073,741,824；FreeSpace = 805,306,368；其余同左 |
| Get-PSDrive -PSProvider FileSystem | Name Y，Root Y:\，DisplayRoot 空，Used = 0，Free = 0 | Used = 268,435,456；Free = 805,306,368 |
| Get-Volume | 不返回 Y:（Y: 无条目；此 cmdlet 未列出该 WinFsp 卷） | 同样不返回 Y: |

上表由 tests/v2/lib/winenv.py 的 PowerShell/CIM/Shell COM/Win32 探针采集，原始条目在 winfsp-e2e.json 的 scenarios.*.os_snapshot_mounted。Shell「此电脑」实际出现为本地磁盘，WMI 也识别为本地固定盘；Get-Volume 不列出本卷是实测限制，本报告不把 Get-Volume 计入通过项。

挂载卷上的读/写/重命名/删除（全部在 Y:\verifier-work-<随机> 临时目录；哈希三方核对 = 经挂载盘本地读回 / 夹具后端存储文件 / 对夹具发起带 Basic 的远端 HTTP GET）：

| 操作 | 实测结果 |
| --- | --- |
| 预置远端种子 | 根列出来自夹具的 seed-<随机>.txt 与中文子目录「已有目录-<随机>」；读取两文件与预置字节完全一致（中文 UTF-8 嵌套种子同样一致） |
| MKCOL 工作目录 | os.mkdir(Y:\verifier-work-<随机>) 后挂载视图与夹具存储均出现目录 |
| 新建文本文件（含中文） | 写入 4,187 B（UTF-8 中文+ASCII+4096 模式字节）；挂载读回、夹具文件、远端 HTTP GET 的 SHA-256 均为 63d20dde52f361fd0767d87c5701350b4b60d9550b6ce7af5bf880a3408ae504 |
| 覆盖并截短 | 改为 34 B 短内容；三方 SHA-256 均为 4834f9f43333adf13283ad34928563cd7b3a7210a55252538168d36029f8926d，大小确为 34 B（截断生效） |
| 子目录/嵌套二进制写 | 在「子目录-<随机>」写 nested-<随机>.bin 5,000 B 伪随机字节；三方 SHA-256 均为 7bf00be54567bce9fdd2c65127ca748777e078ab9c12ae382dedf78910cb5dbd |
| 文件重命名 | os.rename 后旧名挂载视图/夹具存储消失，新名读回与远端存储 SHA-256 均为 4834f9f4…（内容保持） |
| 目录重命名 | 「子目录-…」→「已重命名-…」；旧目录挂载/夹具消失，新路径嵌套文件读回与存储 SHA-256 均为 7bf00be5…，新路径远端 HTTP GET（中文路径百分号编码）字节一致 |
| 删除 | 依次删除嵌套文件、其空目录、重命名文件、工作目录；每一步挂载视图与夹具存储均消失；工作目录最终为空后移除成功；夹具根回到初始两个种子条目 |
| 夹具侧请求统计（操作后） | MKCOL 2（201×2）；MOVE 2（201×2）；DELETE 4（204×4）；PUT 6 次、入站总字节 9,221 = 4,187+34+5,000（201×2、204×4）；PROPFIND 311 次均 207；GET 4×200 + 12×206（Range）；证明实际走 WebDAV 协议而非本地拷贝或 WMI 假象 |

所有权与卸载：

- 独立新进程执行 dist/winwebdav-cli.exe unmount Y:（同隔离 APPDATA）：退出 1、stdout 为空、stderr 单行 ERROR / NOT_MANAGED / 中文提示提及 Ctrl+C 安全退出；宿主 CLI 仍存活且经 Y:\ 读取种子仍匹配，证明只卸自有虚拟盘、不触及其他进程卷。
- 向托管进程组发送 CTRL_BREAK_EVENT：退出码 0；stdout 追加唯一一行 UNMOUNTED Y:；stderr 仍仅那一条 INSECURE_HTTP 警告；逻辑盘恢复 C:/D:/E:，Y:\ 不可访问；托管进程退出；隔离 APPDATA 递归条目为 []（WinFsp 模式未写 mounts.json/ui.json/其他状态）；夹具种子未改；夹具服务关闭；脚本唯一临时根目录已删除。
- 最终环境复查：逻辑盘 C:/D:/E: 与基线一致；DOS 设备映射与基线一致；WNet 非默认连接 0；WinWebDAV 系列进程 []；HKCU Run 值数 16 且 WinWebDAV 仍不存在；配置/临时目录残留无。独立脚本判定 RESULT=PASS checks=73 failed=0。

关键证据路径：tests/v2/evidence/winfsp-e2e.json、winfsp-e2e.log。记录中的临时文件名带本轮随机标签，均是合成测试数据；无任何真实凭据或真实目录名。

## 5. 2A 真实容量策略（独立夹具 Known/Unknown + 团队真实服务证据）

### 5.1 verifier 独立运行结果

同一最终 CLI d33… 对自写夹具分别设置根集合 PROPFIND 的 RFC 4331 属性；每次挂载到空闲 Y:、观察 CLI 的 CAPACITY 行与 Win32 GetDiskFreeSpaceExW，再 CTRL_BREAK 优雅卸载确认盘符消失（60+ 项检查包含在 winfsp-e2e.json 的 73 项中）：

| 夹具配额模式 | 根 PROPFIND 配额属性 | CLI CAPACITY 第三行 | GetDiskFreeSpaceExW total / free / available | 其他 |
| --- | --- | --- | --- | --- |
| known | used=268,435,456；available=805,306,368 | 容量：总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB | 1,073,741,824 / 805,306,368 / 805,306,368（ok=True） | WMI Size 1,073,741,824、FreeSpace 805,306,368；PSDrive Used 268,435,456、Free 805,306,368；Shell Local Disk |
| absent（未提供属性；主场景） | 无两项 | 容量未知（服务端未提供配额） | 0 / 0 / 0（ok=True） | WMI Size 0、FreeSpace 0；PSDrive Used 0、Free 0 |
| empty | 两项元素均为空 | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |
| partial_used | 仅 quota-used-bytes | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |
| partial_available | 仅 quota-available-bytes | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |
| invalid_text | used 非数字 + available 数字 | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |
| zero_total | used=0，available=0 | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |
| overflow | used=u64::MAX，available=1（和溢出） | 容量未知（服务端未提供配额） | 0 / 0 / 0 | — |

结论：Known 路径的真实数值（非本地盘派生）可从服务端配额一路到 CLI 文案、WinFsp 卷信息、GetDiskFreeSpaceExW、Get-PSDrive 与 WMI；Unknown 路径按 2A 固定未知文案且卷信息使用 0/0 哨兵，不读取 C:/D:/E: 容量填充。夹具是合成受控服务，故 Known 仅“夹具/单元验证”，不代表真实 123pan 提供配额；cargo test 中 fs/core 对解析原因（NotProvided/Incomplete/Invalid/WebClientMode）与显示文本的细粒度断言为 L0 测试（230 项全过），verifier 未逐个改写/审阅每个断言，只独立实测了上表外部行为与最终文案。

WMI/Explorer 容量不可标为真实：Unknown 时 Windows 的 Win32_LogicalDisk/Get-PSDrive 给出 0 字节/0 可用——这是哨兵或不可用显示，不是网盘真实容量；Explorer 可能无容量条或显示 0，本会话未对 Explorer 图形容量条截图（无 CUA 截图），但以上 Shell/PSDrive/WMI 原始值已说明不能把该数字当真实。WebClient 对照更明显：挂载时 Get-PSDrive X: Used=181,966,323,712、Free=32,785,182,720，WMI Size=214,751,506,432、FreeSpace=32,783,708,160、FileSystem=FAT、Description=Network Connection（见 webclient-fallback.json）——这些是 Windows 重定向器/本地 C: 风格数字，并非测试夹具服务器的真实配额（夹具未提供任何配额）。因此 Explorer/WMI/PSDrive 数值均只作 OS 显示观察，真实容量唯一可信来源是服务端 RFC 4331 两项同时合法时的应用报告。

### 5.2 真实授权 123pan 证据（团队证据，非 verifier 独立复跑）

verifier 运行时没有真实凭据，按队长指示未绕过、未因缺凭据阻塞本地验证。以下由队长在自身运行时提供，是团队证据而非本报告独立实测：

- 最终集成 CLI d33…（与最终交付 CLI 同一哈希）在隔离 APPDATA 对授权 123pan 完成默认 WinFsp 挂载到 V:（非 Z）；容量显示容量未知（服务端未提供配额）/零卷信息；读取经 HTTP 预置的 3750 B 种子；写入 2048 B 新文件且远端字节一致；CTRL_BREAK 后 exit 0、UNMOUNTED、V: 消失；清理后根条目恢复 75。证据由队长追加至 t7 并绑定最终哈希交 t11。
- 更早 t3/t4 团队记录包括只读种子/中文目录/SHA-256/Range、真实写覆盖短内容/子目录/改名/删除/远端异步删除可见延迟等（详见团队任务输出及 t7 报告）。这些证明真实服务主路径曾被团队端到端走过，但不是 verifier 独立复跑；verifier 未获得真实 123pan 的 Explorer/WMI/Get-PSDrive/Get-Volume 原始快照，故 AC-V2-16 记为未独立验证，真实服务的 Known 配额不可得，真实异步删除强一致限制沿用 t4 披露。

## 6. WebClient 显式回退独立验证（最终 CLI d33…）

脚本 tests/v2/verify_webclient.py；使用既有测试资产 tests/e2e/plain_http_fixture.py（只回环、匿名、明文 HTTP、仅测试目录）与自写 winenv 探针；证据 tests/v2/evidence/webclient-fallback.json/.log。运行环境 WebClient 服务 Running（Automatic）、MRxDAV Running、HKLM WebClient BasicAuthLevel=1（只读查询）；基线无任何 WNet 映射、逻辑盘仅 C:/D:/E:。未使用真实凭据或真实服务，匿名回环合成用户名/随机口令仅进程内传给 CLI；未触碰真实用户 APPDATA（CLI 的 APPDATA 指向唯一临时目录）；未触碰 Z:。

实际命令形态（合成占位）：dist/winwebdav-cli.exe mount http://127.0.0.1:<临时端口>/dav --username <合成用户> --mode webclient --drive X: --password-env <合成运行时变量> --allow-http；随后 dist/winwebdav-cli.exe unmount X:（同隔离 APPDATA）。

| 检查 | 实测 |
| --- | --- |
| 显式回退挂载 | exit 0，0.23–0.25 s；stdout 恰一行 MOUNTED<TAB>X:<TAB>http://127.0.0.1:<临时端口>/dav；stderr 恰一行 INSECURE_HTTP 警告；进程为一次性退出，映射保留（v1 语义） |
| 作为网络驱动器可见 | GetDriveTypeW(X:\)=4 DRIVE_REMOTE；WNetGetConnectionW rc=0，远端 \\127.0.0.1@<临时端口>\DavWWWRoot\dav；Get-PSDrive X: Root X:\、DisplayRoot 为该 WNet 远端；WMI DriveType 4、ProviderName 同远端、Description Network Connection |
| 列举远端内容 | os.listdir(X:\) 返回夹具种子 wc-seed-<随机>.txt（经 WebDAV 重定向器 PROPFIND） |
| 经 WebClient 读取文件内容 | 阻塞/未验证：夹具脱敏访问日志显示对种子反复 PROPFIND→207、GET→200 且认证 ok；但 Python open/Path.read_bytes 报 FileNotFoundError，PowerShell [IO.File]::ReadAllBytes 报找不到路径，cmd type exit 1 无输出。未证实是产品 CLI 缺陷（CLI 只建立 WNet 映射并退出）；可能是 Windows WebClient 对匿名明文 HTTP 回环夹具的兼容限制，未绕过系统策略。实际经盘符内容读写/真实授权服务 WebClient 读写不记为通过 |
| 网络位置入口 | 隔离 APPDATA 下创建 Microsoft/Windows/Network Shortcuts/WinWebDAV (X).lnk（279 B），WScript.Shell 读取 TargetPath = X:\；同时 WinWebDAV/mounts.json（127 B）为 {"schema_version":1,"mounts":[{"drive":"X:","remote_name":"http://127.0.0.1:<临时端口>/dav"}]}。未接触真实用户“网络位置”目录；真实 Explorer 网络位置 GUI 中的可见性未独立目视（隔离 APPDATA 使真实资源管理器不会加载它），仅验证了生产同路径规则的快捷方式文件内容/目标 |
| 卸载 | dist/winwebdav-cli.exe unmount X: exit 0，stdout 恰一行 UNMOUNTED X:，stderr 空；逻辑盘恢复 C:/D:/E:；WNetGetConnectionW rc=2250；X:\ 不存在；快捷方式 .lnk 已删除；mounts.json 更新为 {"schema_version":1,"mounts":[]}（42 B）；夹具种子未改；临时 APPDATA 与夹具目录删除 |
| 最终残留 | 逻辑盘与 DOS 设备同基线；WNet 非默认连接 0；WinWebDAV 进程 []；HKCU Run 无 WinWebDAV；隔离 APPDATA 已随临时根移除 |

判定：挂载/一次性退出保留映射/列出/网络位置快捷方式/卸载/清理均 PASS（17 项检查 0 失败）；经 WebClient 读写内容 1 项 BLOCKED、未验证。脚本整体 RESULT=PASS（其语义为无失败检查，blocked 单列，不等同于 AC-V2-27 全通过）。未启用/修改 WebClient 注册表策略，未使用 HTTPS 自签证书安装（本会话 t2 已记录信任安装被确认框阻塞）。附带发现：WebClient 下 WMI/PSDrive 给出的 Size/Free 是本地盘风格伪值，见 §5.1；CLI --mode webclient 不打印容量行，符合契约。

## 7. GUI 原生托盘 / 关闭弹窗 / 记住与恢复 / 自启与 5C

本会话无 CUA；使用现有 Win32 消息/UIA 只读探针（tests/e2e/gui_visibility_probe.py、crates/winwebdav-app/tools/gui_tray_close_probe.py、gui_autostart_probe.py）实际启动最终 dist/WinWebDAV.exe（f914…），每个场景唯一临时 APPDATA，不读真实凭据/不写真实 Run（自启探针对真实 Run 仅 KEY_READ 观察）。探针由实现者维护，verifier 独立执行并审阅其输出；未做真实鼠标点击、真实键盘全局输入或 Explorer 重启。

### 7.1 主窗口可见性与许可文本（新 f914）

- 首次在旧 e845 上直接运行可见性探针时，桌面被无关 QQ 窗口遮挡，WindowFromPoint 命中 Chrome_WidgetWin_1 'QQ' 导致 17 个命中项失败；该日志保留为 gui-visibility-old-e845-occluded-FAIL.log，是桌面争用/旧产物环境记录，不作为新产物缺陷。仅针对该探针，verifier 写了不改产品/不发送输入的辅助 keep_winwebdav_topmost.py，把标题前缀匹配的被测窗口以 SWP_NOACTIVATE 提到最上层隔离命中测试。
- 新 f914 实际运行：result PASS、checks 75、failures []、title WinWebDAV v0.2.0 — WebDAV 网络驱动器、37 个直接子窗口、38 个后代控件、23 个控件命中检查、z_order_ok true、groupbox 无遮挡、隔离 APPDATA 只读启动零残留、经真实关闭对话框直接关闭退出 0。日志 tests/v2/evidence/gui-visibility-new-f914.log、topmost-visibility-new.log。
- 探针从实际窗口读回的 license_text：id 1117「WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos」；id 1118「https://github.com/winfsp/winfsp」且命中测试通过；id 1119「本项目 WinWebDAV 以 MIT 许可证发布；WinFsp 是独立的第三方组件，其许可证与第三方声明见安装目录。」主窗口常显三行，满足旧 e845 缺失的 GUI 可见声明。

### 7.2 托盘/关闭弹窗探针（新 f914）

实际命令：python -X utf8 crates/winwebdav-app/tools/gui_tray_close_probe.py --exe dist/WinWebDAV.exe。证据三份日志：gui-tray-close-new-f914.log（首轮全量）、gui-tray-menu-new-f914-rerun.log（单项重跑）、gui-tray-close-new-f914-run2.log（次轮全量）。

- 首轮全量：7 passed / 1 failed / result FAIL；唯一失败 scenario tray_menu_show_from_hidden，error「tray menu 显示主窗口 did not restore hidden window」（4.64 s）。其余 7 场景通过。
- 随后以 --only tray_menu_show_from_hidden --debug 单独重跑：1 passed / 0 failed / result PASS；证据 hidden_before_menu true、restored_by_menu_show true、process_alive true、exit_code 0、ui_json_written false。
- 再跑全量：8 passed / 0 failed / result PASS。场景：default_ask_cancel_minimize_direct_taskbar_created、keyboard_cancel_paths、tray_menu_show_from_hidden、remember_minimize_restore_ask_and_tray_exit、remember_exit_across_restart、corrupt_settings_fallback_and_repair、unavailable_appdata_fallback、readonly_settings_file_fallback。
- 覆盖事实（来自探针实际观察）：原生对话框三按钮「最小化到托盘 / 直接关闭 / 取消」、默认按钮为取消、UIA 读「记住我的选择」默认 Off；取消（含勾选记住）不退出不写；最小化后窗口隐藏、进程/托盘存活；勾选记住最小化保存 close_action=minimize_to_tray，下次关闭不再弹直接隐藏；勾选记住直接关闭保存 exit 且重启后直接退出；托盘菜单恢复每次询问保存 ask 后下次再弹并出现对话框；损坏 ui.json 回退询问不覆盖；APPDATA 缺失/只读设置文件时非阻塞提示、本次动作执行、失败不谎报；退出后 NIM_DELETE、进程 exit 0、隔离 APPDATA 无残留。证据中 status 文本显示「WinFsp 运行时：可用（版本 2.2）」等实际界面文本。
- 限制与观察：首轮一次暂态失败在立即单项重跑与全量重跑均未复现，不能断定根因（可能为消息探针时序/桌面负载）；这是自动化稳定性观察，不据此判产品 FAIL，但独立评审可要求进一步压测。探针只在消息/UIA 层操作，不是物理鼠标点击；「最小化后自有真实挂载盘仍可访问」未与真实挂载组合实测。

### 7.3 自启/最小化启动/5C 探针（新 f914）

实际命令：python -X utf8 crates/winwebdav-app/tools/gui_autostart_probe.py --exe dist/WinWebDAV.exe → exit 0、6 passed / 0 failed、result PASS（tests/v2/evidence/gui-autostart-new-f914.log）。探针自述隔离：unique temp APPDATA per scenario；fake DPAPI fixture uses dummy credential only；no real services/network mappings/registry writes；临时目录删除；real_hkcu_run observed_state absent、only_read_with_KEY_READ true、checkbox_not_clicked_by_probe true、unchanged_before_after true。

- normal_startup_checkbox_readonly：正常启动复选框 id1017 可见/可用/默认未勾选；真实 HKCU Run 仍 absent；隔离 APPDATA exit 前后均空；WinFsp 可用 2.2。
- minimized_hidden_tray_restore_exit：--minimized-to-tray 启动隐藏（WS_VISIBLE false）、托盘图标存在、响应正常；托盘恢复显示后关闭仍弹三分支对话框；托盘退出 exit 0。
- normal_startup_no_5c_but_clean_exit_clears：普通启动即使有记录也不自动重挂、不写 mounts.json；显式 clean 退出清空 auto_remount 且保留其他 ui 字段、无临时文件。
- minimized_5c_qualification_winfsp_retained：fake core/假 DPAPI 夹具下启动到托盘执行 5C：状态「自动重挂结束：成功 0 个，跳过并清理 3 个，失败 1 个（失败项已保留记录，本次不再重试）。」；WinFsp 记录失败原因「挂载失败：网络不可用或服务器无法连接（NETWORK_ERROR）；记录已保留」，未回退 WebClient；无密码/明文 HTTP/配置已失记录跳过清理；remaining_auto_remount 仅留 p_…0001 WinFsp；hidden_alive true、tray_icon_present true、no_blocking_dialog true、mounts_json_created false、config_unchanged true；托盘退出后 auto_remount 清空 exit 0。
- minimized_invalid_settings_no_auto：损坏 ui.json 不自动重挂、不改写原坏文件、启动非阻塞提示、隐藏常驻托盘活。
- session_end_preserves_records：WM_QUERYENDSESSION 返回真、WM_ENDSESSION 退出 0、无对话框/不改记录、auto_remount 保留两项（webclient/winfsp），托盘尽力移除。
- 限制：5C 未对真实授权网络/真实 WinFsp 成功自动重挂端到端验证；上述成功 0、失败 1 是隔离 fake core 场景；真实网络失败/盘符占用/DPAPI 失败等分支主要靠 L0 单测；托盘 NIM_ADD 失败回退窗口仅代码/单测，未注入真实失败。

### 7.4 真实 HKCU Run 生产写入未独立验证（未绕过工具拒绝）

verifier 为“勾选生产复选框→真实 HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV→再次点击删除”编写过临时隔离脚本（隔离 APPDATA、仅目标值、写前不存在才继续、finally 精确删回、并对其他 Run 值做不落盘指纹）。执行该脚本的 ops_bash 调用被工具 Auto review 以策略原因拒绝，命令体未执行（不产生任何注册表写入）。按规则未重试、未改用其他 shell/方式绕过，并已删除未执行的临时脚本。随后只读复查：HKCU Run 值数仍 16、has_winwebdav false、无残留进程/临时目录/逻辑盘变化。因此：生产代码真实写/删 HKCU Run 与重启重读的运行时行为在本报告中记未验证；默认未勾选且真实值不存在（只读）、数据格式/引号/失败回滚由 L0 单元测试与实现报告覆盖，不是 verifier 独立实机结果。真实鼠标点击也未执行。

## 8. 安装程序与许可（最终 2876…；旧 cd3e…）

### 8.1 verifier 实际做的静态复核

脚本 tests/v2/verify_static_packaging.py（只读哈希/文本），证据 tests/v2/evidence/static-packaging.json、artifact-hashes.txt。结果：

- 根 dist 最终 WinWebDAV.exe f914…（3,049,472 B）、winwebdav-cli.exe d33…（2,782,720 B）、WinWebDAV-Setup.exe 2876…（4,590,296 B）均存在且哈希独立复算与 release-dev 最终通告一致；最终 Setup 与旧备份 cd3e…（4,579,536 B）不同，旧备份仍保留供对照。
- installer/payload-lock.json 中 12 项载荷（GUI/CLI、vendor/winfsp/winfsp-2.2.26323.msi、项目 LICENSE、WinFsp LICENSE、LGPL/GPL/MIT/Apache/Unicode 文本、THIRD-PARTY-NOTICES、INSTALL.md）逐项按源路径重新计算大小/SHA-256，12/12 与 lock 完全一致；锁内官方 WinFsp MSI 2,220,032 B / 36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19 与仓库 vendor 文件一致。
- installer/WinWebDAV.iss 静态读：正式分支 PrivilegesRequired=admin，DefaultDirName={autopf}\WinWebDAV；SANDBOX_TEST 分支才 lowest/沙箱根；[Files] 从同一未修改 vendor MSI、dist 两 exe、项目 LICENSE、vendor WinFsp LICENSE、assets 下各许可/声明/INSTALL 打包；WinFsp MSI 嵌入两次（dontcopy 临时校验/安装 + 保留至 {app}\vendor\winfsp）；msiexec 调用仅在 PrepareToInstall 的 WinFsp 需安装分支；卸载脚本无 msiexec /x、声明 WINFSP KEEP。verifier 未逐行形式化验证 Inno Pascal 全部逻辑。
- 文档/声明文本信号：INSTALL.md 与 THIRD-PARTY-NOTICES.txt 均含完整 WinFsp 版权句、仓库链接、LGPL-3.0-only、winfsp-sys、官方 MSI SHA-256；THIRD-PARTY-NOTICES 含上游 SnowflakePowered/winfsp-rs、winfsp 0.12.2+winfsp-2.1 与 winfsp-sys 修改版说明、114 crates 清单；vendor WinFsp LICENSE 36,658 B 原文与项目 MIT LICENSE 开头/哈希已记录；各随附许可文本哈希与 payload-lock 一致。更细的 LGPL 对应源码义务/法律充分性由 t8/t11 复核，不在 verifier 法律结论范围。
- README.md 为旧 v1：不含完整句/链接/v2 许可章节；这是 AC-V2-30 FAIL 的直接原因，verifier 按分工未改 README。

### 8.2 实际安装/升级/卸载：release-dev 最终回归证据复核（非 verifier 执行）

verifier 没有管理员会话，未运行正式 dist/WinWebDAV-Setup.exe（正式包 admin 清单将触发 UAC；不绕过弹窗），因此正式安装器的真实安装/升级/卸载、真实 msiexec 安装/跳过 WinFsp、Program Files/HKLM 公共卸载项/开始菜单公共快捷方式/真实 HKCU Run 清理均未由 verifier 实测。以下为 team 证据：release-dev 用同一 .iss 的 SANDBOX_TEST 非管理员变体 target/t8-inno-final-release-check/build/WinWebDAV-Setup-sandbox.exe（4,590,322 B / 9dc111090e66703d8f3d39778dfc9e1a09902b16516d783bfb2232324795555b，不等于正式 dist 包）跑最终回归；verifier 已读取 target/t8-evidence/final-release-sandbox-regression.json 与最终构建日志的存在/内容并复核如下（JSON 中少量快捷方式中文显示在 PowerShell 捕获为乱码，属编码显示问题，不影响字段真值判断）：

- install1_exit 0；日志检测 WinFsp 2026 2.2.26323 → WINFSP DECISION action=skip；INSTALL FILES VERIFIED；RESULT SUCCESS action=INSTALL code=0。
- 安装副本：WinWebDAV.exe 3,049,472 / f914…；winwebdav-cli.exe 2,782,720 / d33…；vendor/winfsp/winfsp-2.2.26323.msi 2,220,032 / 36ce…；LICENSE 1,086 / a48be…；licenses/WinFsp-LICENSE.txt 36,658 / 68ae…；THIRD-PARTY-NOTICES.txt 25,056 / f522…；INSTALL.md 25,884 / 30faca…。msi_byte_identical_vendor true；installed_gui_license_strings sentence true、url true；创建开始菜单/桌面快捷方式记录（GUI 与命令行工具），GUI 快捷方式目标为安装副本 WinWebDAV.exe。
- uninstall_default_exit 0；default_removed_appdir true、default_removed_shortcut_dir true、default_userdata_preserved_exact true、default_run_file_removed true；default_log preserved true、winfsp_keep true、run_removed true。
- 再次安装 install2_exit 0；显式 /CLEANUSERDATA=1 卸载 uninstall_clean_exit 0；clean_removed_appdir true；clean_owned_removed 恰好 config.json、mounts.json、ui.json、secrets/dummy.dpapi、.config.json.777.1.tmp 五项；clean_unknown_retained true（不认识 notes.txt 保留）、clean_secrets_dir_removed true、clean_run_other_preserved true；clean_log clean_ok true、run_preserved true、winfsp_keep true。
- 沙箱使用模拟 msiexec 分支（SANDBOX-TEST 不真实执行 msiexec，仅验证控制流/提取原始 MSI 校验/回滚）；真实 WinFsp 安装/升级与真实 HKLM 卸载项未执行。t8 报告已披露旧 cd3e… 报告归档；正式包最终 2876… 由 release-dev tracked 脚本两次构建同哈希。verifier 未独立重编 Setup、未解包正式 Setup 验证内嵌字节；内嵌 MSI/安装副本一致性依据上面的 release-dev 回归与 payload-lock/iss 静态交叉核对，属于团队证据而非独立管理员安装结果。AC-V2-29 因此为未验证/部分通过。

## 9. 卫生、残留与凭据扫描

证据 tests/v2/evidence/cleanup-hygiene.json、cleanup-hygiene.log（最终报告写入后会再跑一次确认报告本身纳入扫描）；各测试日志另含 temp_base_removed / 隔离 APPDATA 条目实测。

- 最终环境快照：逻辑盘仅 C:/D:/E: 且类型均 fixed；无新增 DOS 设备；WNet 非默认连接 {}；WinWebDAV 系列进程 []；HKCU Run 值数 16、has_winwebdav false（未改任何既有值，临时的真实写测未执行）；%TEMP% 下 winwebdav-v2-* / winwebdav-gui-visibility-* / winwebdav-tray-close-probe-* / winwebdav-t6-probe-* / winwebdav-gui-autostart-* 前缀目录 []。Z: 与其他用户既有卷/映射全程未被操作（基线本就无 WNet 映射，脚本也只选自动基线与实测后消失的 Y:/X:）。
- verifier 测试都只写唯一临时目录或合成夹具根；WinFsp E2E 与 WebClient 脚本均在 finally 删除并回读不存在；各 GUI 探针输出清理说明；未安装证书、未写服务/驱动/HKLM/WebClient 策略；真实 APPDATA 未用（CLI/探针 APPDATA 均隔离临时目录；真实 HKCU Run 只读）。
- 凭据结构扫描：对交付源码/文档/测试/脚本/安装器文本（排除 .git、.agent-teams、target、dist、__pycache__ 等；135 个文本文件，含 tests/v2/** 证据 JSON/日志）扫描授权头 Basic 字面量、URL 内嵌用户名口令、私钥块、GitHub/AWS 令牌、字面量 password 赋值、CLI 明文口令参数等：未分类可疑命中 0；合成/占位字面量命中 3 处（crates/winwebdav-core/tests/service_mock.rs 1、docs/test-plan.md 2，均合成测试哨兵/占位）；URL userinfo 命中 9 处均逐个人工复核为 example.com 的测试/文档反例（user:pw、alice:SENTINEL、TopSecret、user:pass 等，不是真实服务值）；真实授权服务域名出现 14 处仅在既有 README/fs 诊断工具/既有 docs（ADR、requirements、test-plan、旧 verification）文档示例，不含账号/口令；tests/v2 与 docs/verification-v2.md 没有真实服务账号、口令、Authorization 头或含凭据 URL，合成随机口令只存在进程内存/子进程运行时环境，未进入任何日志、证据 JSON、argv 输出或报告。
- 扫描边界：verifier 自始至终未接触真实账号/口令明文，因此无法用真实值做字面匹配来声称“真实凭据精确 0 命中”；上述为结构/形态扫描零未分类命中 + 人工复核。真实值排除请由持凭据的队长或 t11 复核最终交付树与证据；本报告自身也不含真实值。

## 10. AC-V2 逐条判定（verifier 视角）

状态约定：PASS = 本次 verifier 实际运行/独立复算或从独立执行的 cargo 测试结果得到，且范围与 AC 相符；PASS（受限）= 本条主要部分有独立实测但存在列明未独立/仅团队证据/仅 L0 的部分，不夸大为完整真实通过；FAIL = 观察到未满足的明确缺口；未验证 = 本条关键要求在本次独立会话无法实测或仅部分通过，不计入 PASS。最终发布结论仍由 t11 独立评审给出。

| AC | 状态 | verifier 证据摘要 / 限制与未验证项 |
| --- | --- | --- |
| AC-V2-01 | PASS | §3：最终树 fmt exit0、clippy -D warnings exit0、workspace 230 passed/0 failed、离线锁定 release build exit0；工具链版本已记；dist 三产物大小/哈希已复算；旧 e845 时期 226 passed 日志保留。目标 release 重建物与 dist GUI 哈希不同的 24 字节元数据差异见 O4（不替换 dist）；旧 96 项名单未逐项 diff、scripts/build.ps1 未由 verifier 重跑、LICENSE/旧文档未改由 t1/t2/静态哈希佐证。 |
| AC-V2-02 | PASS | CLI 省略 --mode 独立输出 MODE winfsp；ui.json 缺省/严格 schema/旧 config 无 mode/5C 记录模式由 230 项中 app/core L0 与 autostart 探针证据覆盖；verifier 未读取真实用户旧 config。 |
| AC-V2-03 | PASS | L0 core/fs mock 测试覆盖 WINFS_UNAVAILABLE、不触 WNet/mounts、消息指引、反向不回退（230 项全过）；verifier 未在真实缺 DLL 隔离环境重跑 GUI/CLI 启动分支，也未修改安装 DLL。 |
| AC-V2-04 | PASS | PE 审计：两最终 exe 常规导入无 winfsp，仅延迟加载 winfsp-x64.dll；动态 CRT 无；CLI status WINFS available 2.2；本机官方 WinFsp.Launcher Running、DLL 2.2.26323.ada6de1；dist 无 DLL。2.1/缺失/LoadFailed 映射由 L0 测试，未实际卸载/替换 DLL。 |
| AC-V2-05 | PASS | cargo test 中 fs 26、core public_api 等 API/错误/脱敏/DiskDrive 规则测试全过（L0 独立执行，未逐个人工审阅断言）。 |
| AC-V2-06 | PASS | L0 fs 选盘/占用/并发测试全过；独立实测选空闲 Y: 挂载前后 C:/D:/E: 与 Z: 不变、无自动占用现有盘；未逐一实机重测 A/B/C 拒绝等分支。 |
| AC-V2-07 | PASS | L0 manager 所有权测试全过；L1 独立实测自有盘 Ctrl+Break 成功卸载 OS 盘符/进程消失、独立进程 unmount 返回 NOT_MANAGED 不杀宿主且数据可读、APPDATA 无残留；Failed/重复/Drop 等由 L0 覆盖。 |
| AC-V2-08 | PASS（受限） | 独立 L1 本地夹具：非管理员默认 WinFsp 挂载 Y:（非 Z），MOUNTED/MODE/CAPACITY，GetDriveTypeW=3、Shell 此电脑 Local Disk、WMI 本地固定盘、PSDrive 可见；列目录/中文子目录/读取 hash 一致；卸载清理完整。Get-Volume 实测不列出 Y:，本报告不把该面算通过；Explorer 图形容量条未截图。真实授权 123pan 由队长运行时证据（默认 CLI d33… 挂 V: 读3750B 等）补充，非 verifier 独立复跑。 |
| AC-V2-09 | PASS（受限） | 独立 L1 写明中文文本/覆盖截短/子目录/嵌套 5000B 随机字节/文件与目录改名/逐项删除，挂载读回/夹具存储/HTTP GET hash 一致，卸载清理；真实服务写入由队长运行时证据（2048B 远端一致等）补充非独立。只读/不存在/断网/权限类 NTSTATUS、507 失败回滚、32MiB 限制等未由 verifier 注入复测，仅 L0/实现报告覆盖。 |
| AC-V2-10 | PASS | cargo test core 78 项（含 v2 mock/分派/根导出）全过；未独立编写新 Rust API 编译测试，仅执行现有 L0。 |
| AC-V2-11 | PASS | L0 core v2 校验顺序/错误/警告/Saved 脱敏测试全过；运行态 --allow-http 警告恰一次、隔离 APPDATA 无状态写入已独立观察；未用真实 DPAPI Saved 凭据实机。 |
| AC-V2-12 | PASS | L0 unmount 矩阵测试全过；L1 独立实测自有 WinFsp 成功卸载与外部/他进程 NOT_MANAGED；WebClient 托管自有 unmount 独立成功，外部/损坏/失败恢复等为 L0。 |
| AC-V2-13 | PASS（受限） | L0 core list_drives mock 混合视图/刷新失败保留旧值测试全过；verifier 未在真实挂载同时驱动 GUI/list_drives 混合快照；status 基线 WINFS available、无 DRIVE 行（无自有挂载时）。 |
| AC-V2-14 | PASS | L0 fs 解析/格式/各原因/边界文本测试全过；独立运行实测 Known 精确 1.00 GiB/256.00 MiB/768.00 MiB 文案与 absent/empty/partial/invalid/zero/overflow 全部固定未知文案。 |
| AC-V2-15 | PASS（受限） | 独立 L1 受控配额夹具：Known 卷信息 total/free/available 与 WMI/PSDrive 等于服务端 used+available/available，非本地盘派生；CLI 文案/卷信息/刷新初值已实证。写后刷新、refresh_capacity、list_drives 更新与网络失败保留旧快照仅 L0 测试；真实 123pan Known 不可得，Known 仅夹具/单测验证。 |
| AC-V2-16 | 未验证（真实服务未独立） | 真实 123pan 的 Unknown 文案/零卷信息/写入清理见队长运行时团队证据（非 verifier 复跑）；verifier 未获真实服务 Explorer/WMI/Shell/Get-Volume 原始快照或 GUI 托盘真实 Unknown 文案截图，不能把真实服务该部分标独立 PASS。独立本地 Unknown 夹具实证 CLI 未知文案、GetDiskFreeSpaceExW/PSDrive/WMI 均 0/0（哨兵非真实），WebClient WMI/PSDrive 为本地 C: 风格伪值；应用无 C: 回退填充证据见 §5。 |
| AC-V2-17 | PASS（受限） | 8/8 消息/UIA 探针重跑通过：托盘图标存在/恢复/TaskbarCreated/退出 NIM_DELETE；关闭对话框三按钮与 UIA 读取真实；无凭据。首轮一次 tray 恢复暂态失败已披露 O3；不是物理鼠标点击，未做 Explorer 进程重启；最小化期间自有真实挂载盘读取未与真实挂载组合自动化。 |
| AC-V2-18 | PASS | 托盘关闭探针实际覆盖取消/最小化/直接关闭、默认取消、Esc/键盘路径、记住最小化/直接关闭、跨重启、恢复 ask 后再次弹窗、只读/缺失 APPDATA 回落；新 GUI 全量重跑 8/8、隔离 APPDATA 清理。使用 Win32 定向消息/UIA 非物理鼠标；无并发退出压力测试独立证据（L0/实现）。 |
| AC-V2-19 | PASS | 托盘探针 corrupt_settings_fallback_and_repair、unavailable_appdata_fallback、readonly_settings_file_fallback 通过；autostart 探针损坏 ui.json 不清除不自动挂载、保持隐藏托盘；L0 settings 测试全过。探针实际读到的状态提示非阻塞。 |
| AC-V2-20 | 未验证 | 只读确认真实 HKCU Run 无 WinWebDAV、默认复选框未勾选、探针不点击真实 Run；格式/引号/失败回滚/取消删除由 L0 与实现报告覆盖。唯一真实写入端到端脚本被工具 Auto review 拒绝未执行，按规则未绕过；因此真实勾选写/删/重启重读无 verifier 实机证据，不标 PASS。 |
| AC-V2-21 | PASS（受限） | 实际启动新 GUI --minimized-to-tray：隐藏无可见主窗口、托盘存在、响应、恢复后关闭策略仍询问、托盘退出 0、隔离 APPDATA 行为符合；普通启动有合格记录也不自动重挂不写 mounts；参数不改 close_action/default_mount_mode（L0/探针）。真实 NIM_ADD 失败回退窗口仅代码/单测；真实挂载盘最小化下访问未组合测试。 |
| AC-V2-22 | PASS（受限） | L0 remount 资格/顺序/清理测试全过；隔离 autostart 探针用 fake core/假 DPAPI 验证仅合格 WinFsp 尝试失败保留、无密码/明文/配置丢失 3 项跳过清理、无记录/坏 ui 不挂载、无 Inline/空密码尝试/不崩；成功自动重挂仅 L0 fake core，未真实授权网络服务端到端。 |
| AC-V2-23 | PASS（受限） | 隔离 fake core 探针：WinFsp 自动重挂 NETWORK_ERROR 失败非阻塞（无模态框）、状态可见中文原因、托盘/隐藏进程存活、记录保留、未回退 WebClient、无 mounts；默认模式改动不影响记录模式由 L0。真实网络/盘符占用/DPAPI 失败与真实多后端调用仅 L0。 |
| AC-V2-24 | PASS（受限） | L0 记录维护表驱动测试 + 隔离探针：普通启动不触发不改写、clean 直接/托盘退出清空 auto_remount 且 exit0/托盘删除、保留其他 ui 字段；WM_QUERYENDSESSION/WM_ENDSESSION 不弹不改、auto_remount 保留；损坏 ui 不改；成功自动挂载后 upsert、显式卸载移除、保存/遗忘失败等为 L0，未真实挂载 5C。 |
| AC-V2-25 | PASS | cargo test CLI 23 项合约/旧离线错误/用法/哨兵全过；独立实际运行 --version 0.2.0 exit0、status exit0 首行格式、list 无输出 exit0、缺省 mount 成功三行、WebClient 成功单行 exit0、unmount 成功单行/失败 NOT_MANAGED exit1；未逐条手测所有非法参数组合，依赖独立执行的 L0。 |
| AC-V2-26 | PASS（受限） | 独立 L1 主路径：三行严格 MOUNTED/MODE winfsp/CAPACITY、stderr 单一 INSECURE_HTTP、前台常驻、盘符可读可写、Ctrl+Break 后追加唯一 UNMOUNTED 且 exit0、盘符/根路径消失、无进程/APPDATA/临时残留；独立进程 unmount NOT_MANAGED exit1 且宿主存活；CLI 未写 ui.json/未触发 5C（APPDATA 空）。Ctrl+C/关闭控制台其他信号、UNMOUNT_FAILED exit1、第二次信号/超时、真实 WinFsp 不可用 status 非 0 未独立实测，由 L0/实现覆盖。 |
| AC-V2-27 | 未验证（部分 PASS） | 显式 --mode webclient 独立实测挂载 X: exit0 单行、映射保留、GetDriveTypeW=4/WNet 远端、列种子、隔离 APPDATA mounts.json + 网络位置快捷方式目标 X:\、CLI unmount exit0 清映射/快捷方式/记录、无残留：17 项 PASS。经 WebClient 盘符读取内容 BLOCKED（夹具 PROPFIND207/GET200 但 Windows 三种读取失败），写/覆盖未验证；真实授权服务 WebClient 读写与 GUI list_drives 标 WebClientMode/未知文案未独立实测。故不标完整 PASS。 |
| AC-V2-28 | PASS（受限） | 最终 dist Setup 2876…大小/哈希独立复算，release-dev 报告 Inno 7.2.0-preview-1 tracked 脚本两次同哈希；payload-lock 12/12 与磁盘一致、vendor MSI 2,220,032/36ce…一致、inst/项目许可/声明/许可证文本齐全并哈希吻合；WinWebDAV.iss 静态显示同一原始 MSI 嵌入两次不改包。正式 Setup 的内嵌字节由 release-dev 沙箱变体回归证据复核，verifier 未独立重编/解包正式包；完整 Rust 依赖许可法律审阅归 t8/t11。 |
| AC-V2-29 | 未验证（部分沙箱通过） | verifier 无管理员，未运行正式 dist Setup/真实 msiexec/真实 Program Files/HKLM：管理员安装→升级→卸载、真实 WinFsp 缺失/旧版安装分支、公共开始菜单可启动、真实 Run 清理均未独立实测。release-dev 沙箱变体最终回归（f914/d33/36ce…安装副本一致、skip 已装 WinFsp、默认卸载保留假 APPDATA、/CLEANUSERDATA=1 仅删5项保留未知/外部 Run、WINFSP KEEP）已复核但为团队证据，按本 AC 要求不标 PASS。 |
| AC-V2-30 | FAIL | 最终 GUI f914 独立运行实际常显完整 WinFsp 版权句与链接（visibility 75 PASS、license_text 读回；二进制含句/链接）；INSTALL.md/THIRD-PARTY-NOTICES 含句/链接/LGPL-3.0-only/winfsp-sys/上游版本校验和/修改源码说明；payload-lock 含 WinFsp 原始 LICENSE、项目 MIT 与 Rust 依赖许可文本。但报告时点根 README.md 仍是旧 v1（SHA-256 514d…，无版权句/链接/v2 许可章节，0 次 WinFsp/LGPL/winfsp-sys），违反 README/文档部分 → 本条整体 FAIL，不可标完整 PASS。旧 e845 GUI 也缺可见句已由 f914 修复；待 t10 更新 README 后需复查再出补充结论。 |
| AC-V2-31 | PASS（受限） | cargo test 230 含 v1 旧回归（团队报告旧96基线全保留）与 v2 兼容/隔离/损坏 mounts 不重写/外部不接管等 L0；WinFsp 模式 APPDATA 空/不改 mounts 独立观察；WebClient 隔离新 APPDATA mounts.json schema_version1/drive/remote_name 可被 v1 schema 读取且卸载清记录独立观察。旧 v1 APPDATA（真实旧 config/secrets/mounts）升级迁移、真实旧映射不接管未由 verifier 隔离复制实机；旧文档未改由 t1/t2 报告。 |
| AC-V2-32 | PASS（受限） | 独立清理：最终逻辑盘=基线 C/D/E，WNet 0，WinWebDAV 进程 []，无测试前缀临时目录，Run 值数 16 且 WinWebDAV absent，Z:/既有卷未触碰；各脚本隔离 APPDATA/夹具根清理；无证书安装/提升/写 HKLM；测试口令仅运行时合成不落盘。结构扫描 135 文本文件未分类可疑 0，合成/占位命中均在既有测试/文档，URL userinfo 9 处均为 example.com 反例，真实服务域名仅既有文档/诊断示例；tests/v2 与报告无真实值。真实凭据精确值未暴露给 verifier，不能做真实值字面匹配 0 命中声明，需持凭据方/t11 最终确认；真实服务 TLS/错误脱敏由实现报告/测试覆盖，非 verifier 注入实测。 |
| AC-V2-33 | FAIL | docs/verification-v2.md（本文件）已逐条列状态、实际命令、证据路径与未验证/限制；但 README t10 尚未更新，无法满足文档覆盖条款；最终独立评审结论 t11 未产生。因此本条整体 FAIL，待 t10 更新 README 后 verifier 复查并补充、由 t11 给出最终结论。 |

## 11. 缺陷、观察与未验证项汇总

- D1（文档/规格缺口，AC-V2-30、AC-V2-33 FAIL）：根 README.md 仍为旧 v1，缺少 WinFsp 完整版权句/仓库链接/v2 许可章节/v2 功能/安装/CLI/容量/托盘/自启/5C/排障/已验证未验证说明。影响发布验收完整性，不影响新 GUI/CLI/安装器的已实测功能。处理：t10 更新 README 后复查；verifier 按分工未改 README。
- O1（OS 接口观察，非确认产品缺陷）：Get-Volume 不列出挂载的 WinFsp 卷 Y:（Known/Unknown 均如此）；Shell 此电脑、Win32_LogicalDisk、Get-PSDrive、GetDriveTypeW 均将其识别为本地固定盘。不要用 Get-Volume 空结果推断挂载失败。
- O2（本地 WebClient 内容读取阻塞）：匿名明文 HTTP 回环映射可挂载/列目录/卸载/快捷方式，但经盘符打开文件被 Windows WebClient 拒绝/报找不到，尽管夹具返回 GET 200。未定性为产品缺陷；真实授权服务 WebClient 读写未由 verifier 验证。
- O3（自动化暂态）：tray_menu_show_from_hidden 首轮全量一次失败，单项及全量重跑通过；疑时序/桌面负载，需 t11 权衡是否要求复测/压测。
- O4（构建字节重现性观察）：verifier 从当前源码离线重建的 target/release GUI c4aa… 与冻结 dist f914… 同大小/同代码字符串部分，仅 24 字节 PE 头/调试元数据不同；最终交付仍以 f914… 为准。不要用 target/release 本轮重建物覆盖 dist；如需逐字节可重现声明需 release-dev 进一步固定构建环境。
- L1：真实授权 123pan 全部运行时行为为队长运行时团队证据，非 verifier 独立复跑；verifier 未接触真实账号/口令/真实临时目录，无法对真实凭据做精确值扫描。
- L2：真实 HKCU Run 生产复选框写/删/重启重读未独立实测（工具自动审查拒绝，未绕过）。
- L3：正式管理员安装/真实 msiexec/WinFsp 缺失或旧版真实安装/真实 UAC/HKLM 卸载项未验证；仅 release-dev 沙箱变体团队证据。
- L4：真实物理鼠标/键盘、Explorer 重启/网络位置 GUI 目视、Explorer 容量条截图均未做；托盘/关闭/自启结论来自 Win32 消息/UIA 探针。
- L5：fs/核心大量边界（507/断网/权限/32MiB/并发/refresh 写后/DPAPI 失败等）仅 L0 单元/实现报告，verifier 未注入逐项复测；Known 路径仅合成夹具/单测，真实服务不提供配额。

## 12. 复现命令与改动清单（凭据占位）

以下为 verifier 实际使用/可复跑命令（PowerShell 或先 export PATH="$HOME/.cargo/bin:$PATH" 的 bash；输出/证据重定向可自定）：

~~~
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --locked --offline
cargo build --workspace --release --locked --offline
python -X utf8 tests/v2/verify_winfsp_e2e.py
python -X utf8 tests/v2/verify_webclient.py
python -X utf8 tests/v2/verify_static_packaging.py
python -X utf8 tests/v2/verify_hygiene.py
python -X utf8 tests/e2e/gui_visibility_probe.py --exe dist/WinWebDAV.exe   # 桌面有遮挡时先用 tests/v2/lib/keep_winwebdav_topmost.py 仅把被测窗口提到最上层
python -X utf8 crates/winwebdav-app/tools/gui_tray_close_probe.py --exe dist/WinWebDAV.exe
python -X utf8 crates/winwebdav-app/tools/gui_autostart_probe.py --exe dist/WinWebDAV.exe
~~~

真实授权服务只由持运行时凭据的队长执行，verifier 未运行；命令占位（不写任何真实值）：dist/winwebdav-cli.exe mount https://<授权服务地址>/<路径> --username <REDACTED> --mode winfsp --drive V: --password-env <运行时变量>；写入/清理在唯一随机临时目录内完成后 HTTP DELETE 临时文件/目录；真实服务输出/日志需脱敏账号、口令、临时目录名（团队证据见 t7 追加与队长最终哈希绑定证据）。

verifier 本次新增/修改的交付文件仅：docs/verification-v2.md；tests/v2/verify_winfsp_e2e.py、verify_webclient.py、verify_static_packaging.py、verify_hygiene.py；tests/v2/lib/dav_verifier_server.py、winenv.py、pe_audit.py、keep_winwebdav_topmost.py；tests/v2/evidence/**（日志/JSON/哈希证据，非产品发布载荷）。未改产品源码、Cargo 配置/锁、安装器、README、LICENSE。报告写入后如 README 由 t10 更新，verifier 将只就变更文档/受影响最终哈希做复查并追加补充结论，不改变本报告已记录的实际执行事实。

---

## 13. 补充复查 t9-S1（2026-12-27 13:25–13:35）：t10 README v2 文档验收、AC 改判与计数更正

本节为 t9 完成后的**追加补充**，不改写上文已记录的执行事实与原报告快照判定；下方“补充后判定”是 verifier 在阅读最终 README 后的修订意见，最终发布结论仍归 t11 reviewer。队长已阅预通报并裁决（2026-12-27）：D2 仅内部诊断枚举偏差、不改产品/不重打包，AC-V2-14 调整 PASS（受限）；按最长冻结哈希 f914…/d33…/2876… 记录。

### 13.1 对象、只读边界与证据

- 被复查文件：根 README.md，复查时 SHA-256 829c4b2ad2eb9e47d1f2e7177cb3497135cedd1ff88195bcbccd77bd18e3ae6b、116,468 B、801 行（Python splitlines），mtime 2026-12-27 13:24:52 +08:00；内容与队长 t10 通告一致。复查只读，**verifier 未修改 README**。
- 只读重跑 tests/v2/verify_static_packaging.py：payload-lock 仍 12/12 与磁盘一致；新 README 内容信号 has_winfsp_sentence / has_winfsp_url / has_LGPL_3_0_only / has_winfsp_sys / has_msi_sha256 全部由原快照 False 变为 **True**，README SHA-256 829c4b2a…；原 t9 快照 JSON 保留为 tests/v2/evidence/static-packaging-t9-original.json，刷新证据为 static-packaging.json 与 static-packaging-rerun.log。
- 同刻复核：dist/WinWebDAV.exe 仍 f914478f…、dist/winwebdav-cli.exe 仍 d33a1743…、dist/WinWebDAV-Setup.exe 仍 2876a993…；LICENSE 仍 a48be30e…；vendor/winfsp/LICENSE.txt、installer/assets/INSTALL.md（30faca5b…）、THIRD-PARTY-NOTICES.txt（f522a798…）哈希与本报告 §2/§8/§9 相同。本轮没有重跑 cargo、真实服务、管理员安装或 GUI 探针；只做只读文件/哈希与文档核对。
- 新增只读审计：tests/v2/verify_readme_v2.py，证据 tests/v2/evidence/readme-v2-audit.json、readme-v2-audit.log。审计 89 项全部通过：文件身份、17 个一级/二级章节与主题、许可关键词与校验和、三最终产物与 MSI/许可证/项目 LICENSE 的磁盘哈希一致、报告原表计数、68 个相对 Markdown 链接全部可解析存在、波浪围栏成对、风险/未验证关键词。首次运行唯一失败是审计脚本自己的关键词过严（README 实际写“经 WebClient 盘符读写内容、真实授权服务 WebClient 读写未验证”），改正关键词后 89/89 PASS，不是 README 缺陷。
- 复查后重新运行 tests/v2/verify_hygiene.py（只读）：计入本新审计脚本与本节后扫描 **137** 个文本文件（原报告快照为 135），未分类可疑仍 **0**；合成/占位命中原 3 项在既有 tests/docs，人工复核的 URL userinfo 9 处仍全是 example.com/测试哨兵反例；tests/v2、验证报告、README v2 未命中真实账号/口令/Authorization。最终逻辑盘仍 C:/D:/E:、无 WNet 非默认映射、无 WinWebDAV 进程、无测试前缀临时目录、HKCU Run 值数 16 且 WinWebDAV absent。真实凭据精确值仍从未暴露给 verifier（L1 不变）。

### 13.2 AC-V2-30（许可与可见声明）：原 FAIL → 补充后 PASS（受限）

| 要求 | 独立复核结果 |
| --- | --- |
| GUI 实际显示完整 WinFsp 版权句与仓库链接 | 最终 f914… 已由报告 §7.1 的可见性探针实际运行读回 id1117 完整句、id1118 https://github.com/winfsp/winfsp 、id1119 MIT/第三方说明，命中测试通过；README 第 708 行如实引用。旧 e845… 二进制经字节搜索无版权句/链接，仅作历史备份，README 第 93 行正确标为旧包。 |
| README 含完整句与链接、许可结构准确 | README 第 704 行逐字含 **WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos**，第 705 行含 https://github.com/winfsp/winfsp ；第 11、699–700 行明确“不是全部 MIT”：项目自身 MIT，随附 WinFsp 为 GPLv3+FLOSS 例外，Rust 绑定 winfsp / winfsp-sys 为 LGPL-3.0-only，第 713–722 行列版本、上游仓库、归档校验和、本地修改与对应源码说明。 |
| 安装器/安装目录许可原文与声明 | 本报告 §8 的 payload-lock 12/12、vendor MSI 36ce…、MIT/WinFsp LICENSE/LGPL/GPL/Apache/Unicode、THIRD-PARTY-NOTICES、INSTALL 哈希与本轮复算不变；README 第 717 行的 winfsp 归档校验和 ab763d81… 经只读核对与 Cargo.lock 第 1345 行一致；vendor/winfsp/LICENSE.txt 含 GPLv3 全文与 FLOSS 例外。 |
| 不称全部 MIT、无专有组件、源码义务披露 | README 第 11、699–700 行及 §15 准确声明；第 722 行主动披露 LGPL 静态链接对应源码可得性/持续可访问性尚未经评审或法务确认，若无可访问仓库/归档/书面要约存在发布风险，不宣称已完全合规。 |

**改判理由**：原 FAIL 的唯一原因是根 README 仍是旧 v1、缺少上述声明；t10 重写后该文档缺口消失，GUI/安装资产部分此前已通过，故 verifier 撤回 AC-V2-30 的 FAIL，建议改为 **PASS（受限）**。

**仍受限项（不得写成纯 PASS/法律意见）**：LGPL/GPL 对应源码是否实际公开可访问、持续可取得，以及 FLOSS 例外的最终合规判断，不是 verifier 可技术验证或出具法律结论的事项；README 已如实将其列为发布风险，保留给 t11/法务/发布负责人（与本报告 L3、§8.2 管理员安装未实测是不同事项）。若严格把该法律义务履行也纳入 AC-V2-30，则它是“文档与可见声明已通过，法律合规未证实”，不是产品可见许可缺口。

### 13.3 AC-V2-33（文档与结论）：原 FAIL → 补充后 PASS（受限，最终结论待 t11）

- README 已从旧 v1 重写为完整 v2 文档；只读核对实际章节：§1 v2 功能、§2 系统要求、§3 冻结产物哈希与 O4 提醒、§4 安装/升级/卸载与 UAC 边界、§5 GUI、§6 默认 WinFsp/显式 WebClient 与不静默切换、§7 2A 真实容量/未知/Explorer 限制/真实服务边界、§8 托盘/关闭三分支/记住恢复/安全退出/会话结束、§9 自启注册表契约/最小化启动/5C 资格与维护、§10 CLI 用法/常驻与一次性差异、§11 构建与测试及旧 230/226 计数、§12 本地状态与安全边界、§13 已知限制与逐项已验证/未验证清单、§14 故障排查、§15 许可与第三方声明、§16 证据索引/目录/结论归属、§17 v1 历史索引。
- README 的数字与本报告/证据一致：最终哈希与字节数、230 passed/0 failed（app103/cli23/core78/fs26）、226 为 t7 中间集并说明最终新增 4 项、旧 96 仅由团队报告佐证且明确“未逐项 diff”、O4 24 字节元数据差异、visibility75/托盘首轮 O3 暂态后 8/8 重跑/自启 6/6、Known/7 种 Unknown 数值、WebClient 17 项通过但内容读取 blocked、135 文件初始扫描。历史标记 e845/cd3e/226/0.1.0/GNU 的出现上下文均为“旧物/中间集/历史/不参与 v2 构建”，未当成最终交付；没有发现把未验证写成全部通过之处（“全部通过”“全绿”出现处均为否定或警示）。
- 未验证/风险披露与 t9 报告对齐：AC-V2-16/20/27/29 四项仍未验证；真实 HKCU 写测被自动审查拒绝未执行；管理员正式安装/真实 msiexec 未执行；Known 仅夹具/单测；真实授权 123pan 仅队长运行时团队证据；无 Authenticode 签名；LGPL 源码风险；不把 README 当“全部 AC 通过”的证明；最终结论明确交由 t11。原报告 §12/README §16.1 所述“报告写入后由 verifier 就文档更新追加补充”即本节。
- **仍受限项**：① 最终发布结论必须由 t11 独立评审给出，verifier 不能代替；② 下文 D2 指出 README 第 253 行对内部 Unknown 原因的分类描述与实际实现不符，属于 §7 的一句话精确性问题（不影响对外文案/卷信息），建议 t10 修正或加注；③ 本节计数口径与 README 第 10 行引用原快照不同，若 t10 要改为“当前口径”需同步。故建议改判为 **PASS（受限，待 t11 最终结论与上述文字微调）**，不再是因缺文档而 FAIL。

### 13.4 计数口径更正与改判汇总

- 原报告 §10 表格逐行计数：纯 PASS **14**、PASS（受限）**13**、未验证 **4**、FAIL **2**，合计 33；README 第 10 行引用这组“原判定”数字是**正确一致**的。
- **verifier 自我更正**：我在 t9 完成回报与 update_task.output 摘要里写的“PASS 24 条”是错误的混算口径；正确应为原始纯 PASS 14 + 受限 PASS 13 = 27 条通过类（其中 13 条受限），外加未验证 4、FAIL 2。报告原文与 README 未受该口误影响；已通过 update_task.evidence_note 追加此更正，请 reviewer 以本表及原报告为准。
- 补充后 verifier 判定调整（仅 3 条，其余 30 条不变；最终由 t11 裁决）：

| 条目 | 原报告快照 | 补充后 | 依据 |
| --- | --- | --- | --- |
| AC-V2-14 2A 解析与文案 | 纯 PASS | **PASS（受限）** | 对外 Unknown 文案/卷信息正确；但内部 CapacityUnknownReason 对“两项均空/一空一非法”的分类偏离 ADR/AC 精确枚举，见 D2。严格按 AC 文本，该 L0 原因断言子项未完全满足。 |
| AC-V2-30 许可与可见声明 | FAIL | **PASS（受限）** | 新 README + 新 GUI f914 + 同哈希安装资产满足可见/文档声明；LGPL 源码可得性与法律结论仍为未证实风险，交 t11/法务。 |
| AC-V2-33 文档与结论 | FAIL | **PASS（受限）** | README v2 覆盖完整、风险披露忠实、报告已交付；最终独立评审 t11 未出、D2 一句话待微调、计数口径见上。 |

- 补充后计数：纯 PASS **13**（AC-V2-01..07、10、11、12、18、19、25），PASS（受限）**16**（原 13 条 + AC-V2-14、30、33），未验证 **4**（AC-V2-16、20、27、29），FAIL **0**。**FAIL 0 不等于全部通过**：仍有 4 条未验证、16 条受限（含 D2 低影响偏差、LGPL/最终评审待定及各自证据范围限制）。AC-V2-14 的限制是内部诊断枚举偏差，不改变最终 CLI/卷外部行为结论，也不把 Known 仅夹具变成真实服务已知。

### 13.5 D2（新发现，低影响规格偏差）：RFC 4331 内部 Unknown 原因与 ADR/README 描述不符

- **文档/契约描述**：ADR-0003 第 400 行明确“两者都缺失或均为空 → NotProvided；仅一个有效（另一个缺失/空/非法）→ Incomplete；有值但非法/溢出/二者均 0 → Invalid”；AC-V2-14/FR-V2-20 同样区分空/缺失/仅一有效/非法；README 第 253 行照此写。三者对外文案都是同一句“容量未知（服务端未提供配额）”，原因仅用于诊断/测试（ADR 第 418 行）。
- **实际实现（只读静态审查）**：crates/winwebdav-fs/src/dav.rs 第 350–378 行 parse_value 把空文本/非数字都变为 None；第 370–377 行仅当 (used_node.is_some(), avail_node.is_some(), Some(u), Some(a)) 且可加且 total>0 时 Known，**两个节点都存在但任一解析失败（含两项都为空、一项数字另一项空或非数字）一律记 Invalid**；第 388–395 行仅当一个节点存在时才是 Incomplete，两个节点都不存在才是 NotProvided。归纳实际映射：

| 服务端 PROPFIND 配额形态 | ADR/README 预期原因 | 实际 CapacityUnknownReason | 对外显示/卷信息 |
| --- | --- | --- | --- |
| 两项节点都缺失 | NotProvided | NotProvided（一致） | 未知文案 / 0,0 |
| 两项节点都存在且为空元素 | NotProvided | **Invalid（不符）** | 同上，无差异 |
| 仅一个节点存在（无论其文本是否有效） | Incomplete（仅一有效另一缺失） | Incomplete | 同上，无差异 |
| 两项都存在：仅一项有效另一项为空或非数字 | Incomplete | **Invalid（不符）** | 同上，无差异 |
| 两项都存在且为合法 u64、和未溢出且 total>0 | Known | Known（一致） | 真实容量文字与 total/free |
| 两项都存在且非法/溢出/total=0 | Invalid | Invalid（一致） | 未知文案 / 0,0 |

- **测试现状**：dav.rs 第 589–603 行现有单测直接把“available 空元素/非数字”断言为 Invalid，编码了与 ADR 不同的行为；第 506–510 行 empty_quota_is_unknown_not_zero 对两项均空只断言 quota == None，未断言原因为 NotProvided。cargo test 全过说明测试与当前实现一致，但不能证明与 ADR 精确枚举一致；原报告 §5.1 已声明“未逐个审阅每个断言”，现静态复核发现此处，故把 AC-V2-14 从纯 PASS 调为受限。
- **影响与裁决**：无用户可见显示/容量真值/写入风险——所有非 Known 外部均固定未知文案与 0/0；仅内部诊断枚举与单测预期偏差，可能与 ADR/README“精确原因”不符。verifier 不修产品代码。队长已裁决：为不使已冻结、独立验证并打包的 f914…/d33…/2876… 失效，不在发布前改产品代码或重打包；D2 作为已知契约偏差如实记录，AC-V2-14 调整 PASS（受限），供 t11 评审。建议 t10 在 README 第 253 行如实标注当前实现与 ADR 差异（由 architect/t11 决定是否修订；修订会改变 README 哈希，verifier 需对新哈希复查）。不应仅为文档好看弱化 AC 或改动已冻结产物。

### 13.6 其他阅读笔记（非新 FAIL，供 t10/t11 精度参考）

- README 第 278 行“used 溢出（u64::MAX + 1）”是简写：实际夹具是 used=u64::MAX、available=1 导致 used+available 溢出，外部观察仍是 Unknown 固定文案/0,0；本报告 §5.1 表格值更精确。不影响结论。
- README 第 267 行称 Known 经“默认 WinFsp 模式挂载到 Y:”；t9 的 Known 场景命令显式带 --mode winfsp，省略 --mode 的默认场景是 absent Unknown（两者同一 WinFsp 模式；本报告 §4/§5.1 已区分），措辞可更精确但不构成事实错误。
- README 第 534 行“verifier…核对旧回归存在”宜理解为执行了完整 230 项并核对各 crate 测试计数/旧模块输出；verifier 未做历史测试名清单 diff，README 同句已写明该限制，与报告一致。
- README 第 621 行“135 个文本文件”是原 t9 快照；本次追加只读审计脚本与补充后重扫为 137 个，仍未分类 0，见 §13.1，无真实凭据风险。
- 本节只新增/刷新 docs/verification-v2.md（追加）、tests/v2/verify_readme_v2.py、tests/v2/evidence/readme-v2-audit.json、readme-v2-audit.log、重新运行刷新的 cleanup-hygiene.json/.log、static-packaging.json/.log（原快照另存 static-packaging-t9-original.json）；未修改 README、产品源码、安装器、LICENSE 或任何最终二进制。若 t10 据 D2/计数修订 README，其字节/哈希将变化，本节结论仅对 SHA-256 829c4b2a… 的该版本有效，verifier 需对新哈希再做一次只读复查后追加。

---

## 14. 补充复查 t9-S2：t10 最终修订版 README（811fb71c…）只读验收

### 14.1 最终对象与稳定性

- t10/architect 根据 §13 的 D2 与计数意见修订 README，并明确通知已冻结停止编辑。**最终被验收版本**：根 README.md，SHA-256 **811fb71cb950ae793e170d4f5f4a98956adb802f47106a984d8221073a5b3570**，**123,742 B**，**822 行**（Python splitlines），mtime 2026-12-27 13:36:18 +08:00。verifier 轮询确认字节/哈希稳定后仅做只读审计；未编辑 README。
- 修订过程中曾观察到中间态（如 9c9d6faf…/117,189 B、cd232b23…/122,642 B、4e15c8ed…/123,661 B、acf9bf62…/123,714 B、811fb71c…/123,742 B）；这些中间态未被当作最终对象，最终审计只绑定 811fb71c…/123,742 B。§13 的结论继续作为对 t10 初版 829c4b2a… 的历史复查记录保留，不被改写。
- 最终同刻复核：dist/WinWebDAV.exe 仍 f914478f…（3,049,472 B）、dist/winwebdav-cli.exe 仍 d33a1743…（2,782,720 B）、dist/WinWebDAV-Setup.exe 仍 2876a993…（4,590,296 B）；LICENSE 仍 a48be30e…；vendor 与 installer/assets 哈希不变。t10 只改 README，未改产品/安装器/测试报告事实；本轮未重跑 cargo/真实服务/GUI/管理员安装。

### 14.2 只读审计结果（最终 811fb71c…；89/89 PASS）

- 将 tests/v2/verify_readme_v2.py 的固定身份更新为最终 811fb71c…/123742 B/822 行并保留风险句检查后，实际运行结果 RESULT PASS、89 项 0 失败；证据 tests/v2/evidence/readme-v2-audit.json、readme-v2-audit.log。最终 README 相对初版：
  - 文首第 10 行保留“原 t9 报告快照”计数原文（纯 PASS 14、PASS（受限）13、未验证 4、FAIL 2，历史不改写），并新增分层说明：t9-S1 后 AC-V2-30/33 原 FAIL→PASS（受限）、AC-V2-14 纯 PASS→PASS（受限，D2），**补充后计数纯 PASS 13、PASS（受限）16、未验证 4、FAIL 0**；明确 FAIL 0 不等于全部通过、未验证四项列名、最终 t11 裁决、本版为新哈希待 verifier 复核。
  - §7 重构为 §7.1“内部 Unknown 原因的实际分类与已知契约偏差（D2）”、§7.2 精确文字、§7.3 卷信息实测；§7.1 的契约基准（ADR-0003 §6.1 第400行、FR-V2-20/AC-V2-14）与实际映射表经 verifier 对照 dav.rs 350–395/单测589–603 后确认**如实描述 D2**：两节点缺失→NotProvided；仅一个节点存在→Incomplete；两节点同时存在但任一为空/非数字/溢出/总和不正→Invalid；两合法且和未溢出 total>0→Known；并明确两项均空应 NotProvided、仅一项合法另一空/非数字应 Incomplete 而实际 Invalid，仅内部诊断原因偏差、对外统一未知文案/0,0/Known 判定不变、冻结二进制不动、由 t11 裁决是否接受。README 不再把内部原因写成错误理想值，§13 的“D2 一句话待修正”已关闭。
  - §7.3 精确化：Known 等受控场景显式 --mode winfsp，absent 主场景省略 --mode；溢出项准确为 used=u64::MAX、available=1 导致 used+available 溢出；与报告 §4/§5.1 完全一致。
  - §13.2 标题改为据 t9 报告与补充复查；2A bullet 指明 D2/AC-V2-14 受限；卫生明确原快照 135、补充后重扫 137；新增 AC-V2-14 行 PASS（受限），AC-V2-30/33 行写明原 FAIL→补充后 PASS（受限，非纯 PASS、最终t11），表后列补充计数 13/16/4/0。§16.1/16.3/17 更新两阶段报告索引与结论归属，文末恢复并保留“不得把本 README 当作‘全部 AC 通过’的证明”，FAIL 0 不等同全绿。
- 必需许可与风险信号：最终 README 仍逐字含完整 WinFsp 版权句与仓库链接、GPLv3+FLOSS、winfsp/winfsp-sys LGPL-3.0-only、归档校验和、项目 MIT 与源码义务风险、无签名、AC16/20/27/29 未验证、Known 仅夹具、O3/O4 等（审计 89 项覆盖）。相对 Markdown 链接 **70** 个（新增 D2 引用的 ADR/需求链接）全部可解析存在；波浪围栏 24 行成对；历史标记 e845/cd3e/226/0.1.0/GNU 仅历史/反例上下文；“全部通过/全绿”出现处均为否定或警示。
- 只读重跑 tests/v2/verify_static_packaging.py：payload-lock 仍 12/12 与磁盘一致；最终 README 的许可/哈希内容信号 has_winfsp_sentence、has_winfsp_url、has_LGPL_3_0_only、has_winfsp_sys、has_msi_sha256、has_winwebdav_f914_sha256 全部 True；原 t9 旧 README 快照保留 static-packaging-t9-original.json，最终刷新 static-packaging.json 与 static-packaging-rerun.log。
- 最终再次运行 tests/v2/verify_hygiene.py：扫描 **138** 个文本文件（含本报告两节补充、新审计脚本、最终 README 与另存的 static-packaging-t9-original.json；较 S1 的 137 多 1 个原快照文件），未分类可疑 0；合成/占位命中仍仅既有 tests/docs；最终 C:/D:/E:、无 WNet 非默认、无 WinWebDAV 进程、无测试前缀临时目录、HKCU Run 无 WinWebDAV、无真实值进入 evidence。真实凭据精确值仍由持凭据方/t11 确认。

### 14.3 对最终 README 的判定（t9 最终补充意见）

| AC | 原 t9 快照 | t9-S1 | t9-S2 最终意见 | 说明 |
| --- | --- | --- | --- | --- |
| AC-V2-30 许可与可见声明 | FAIL | PASS（受限） | **PASS（受限），维持** | 最终 README 811f… 及同哈希安装资产、最终 GUI f914… 满足 GUI/README/INSTALL/NOTICES 可见与文档声明；受限仅指 LGPL 源码可得性/FLOSS 法务结论非 verifier 可证，交 t11。 |
| AC-V2-33 文档与结论 | FAIL | PASS（受限） | **PASS（受限），维持；文档侧限制已消除** | 最终 README 覆盖完整、风险披露忠实、D2/计数已按复查修订、报告已交付并分两层；仍受限仅因最终发布结论/AC 是否接受 D2 须由 t11 独立评审给出，非文档缺口。 |
| AC-V2-14 2A 解析与文案 | 纯 PASS | PASS（受限） | **PASS（受限），维持** | D2 为已冻结产品内部诊断枚举偏差（对外 Unknown 文案/卷信息/Known 判定正确）；队长裁决不在发布前改 f914…/d33…/2876…；最终 README §7.1 已如实披露，是否接受由 t11 裁决。 |

- **最终补充后计数不变**：纯 PASS **13**（AC-V2-01..07、10、11、12、18、19、25）；PASS（受限）**16**（原 13 条 + AC-V2-14、AC-V2-30、AC-V2-33）；未验证 **4**（AC-V2-16 真实服务独立复跑、AC-V2-20 真实 HKCU Run 写入、AC-V2-27 WebClient 经盘符读写内容、AC-V2-29 管理员真实安装/真实 msiexec）；FAIL **0**。FAIL 0 不等于全部通过；未验证 4 与受限 16 的证据范围/风险见原报告 §10–§11 与本节，最终发布结论由 t11 给出。
- t9-S2 仅刷新/新增 docs/verification-v2.md 本节追加、tests/v2/evidence/readme-v2-audit.json/.log、static-packaging.json/.log、cleanup-hygiene.json/.log；tests/v2/verify_readme_v2.py 更新最终 README 身份常量；未修改 README、产品源码、安装器、LICENSE、vendor 或 dist。

---

## 15. t9-S3（阶段性记录，不构成最终发布绑定）：BLK-02 候选独立复核、发布暂停与三页/四页 GUI 新需求

> 状态：**阶段记录，最终结论待新最终产物落盘后另追加 t9-S4**。本节只记录 2026-12-27 14:05–14:16 的候选复核与范围变化，不把任何中间候选当作交付物，不改写 §1–§14 的历史快照事实。

### 15.1 BLK-02 CLI 候选 f064… 独立复核（可保留为最终 CLI 候选证据，以最终重打包哈希绑定为准）

- 接收自 platform-dev：target/blk02-cli-evidence-final/winwebdav-cli.exe，2,791,424 B，SHA-256 f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716；与当时 target/release/winwebdav-cli.exe 字节相同。它不是 dist 交付物：复核时 dist/winwebdav-cli.exe 仍为旧 d33a1743…（2,782,720 B、无新公告）；旧 GUI f914…、旧 Setup 2876… 未动。
- 独立只读脚本 tests/v2/verify_blk02_candidate.py，证据 tests/v2/evidence/blk02-candidate/audit.json/.log：**49/49 PASS**。--version 与 -V 各 exit0、stderr 空、stdout 651 B SHA-256 201bc4a0…；首行精确 winwebdav-cli 0.2.0，第二行空行，其后 630 B 许可块；完整版权句与“WinFsp 仓库：https://github.com/winfsp/winfsp”各独占精确整行且各仅 1 次。--help/-h/mount --help 三者逐字节相同、8593 B SHA-256 f3289489…、末尾同一 630 B 块、旧 help needles 保留。--version extra exit2、stdout 空、stderr 47 B 单行 ERROR<TAB>USAGE。隔离 APPDATA status exit0、stdout 恰 WINFS<TAB>available<TAB>2.2、stderr 空、隔离目录零写入；无残留进程、HKCU Run 仍无 WinWebDAV。
- 二进制/文案准确区分：WinWebDAV 自身源码 MIT；发行二进制还包含 LGPL-3.0-only 组件 winfsp 与 winfsp-sys、静态链接上述 LGPL 组件、不能将整个二进制描述为仅 MIT；WinFsp 为独立第三方 GPLv3+FLOSS 例外、运行时延迟加载官方 WinFsp 2.2。实际二进制中“WinFsp 仓库：”与 URL 为两个相邻但分离的 UTF-8 字面量，运行时 stdout 拼成精确整行；审计脚本已按实际拆分校验（初版误判连续字节为脚本预期错误，非产品缺陷）。
- PE（tests/v2/lib/pe_audit.py，证据 blk02-candidate/pe-audit.json）：x64/PE32+/WINDOWS_CUI；常规导入无 winfsp-x64.dll，延迟加载仅 winfsp-x64.dll；无 VCRUNTIME/MSVCP140/ucrtbase/api-ms-win-crt 动态 CRT。
- 最终源码树独立门禁（tests/v2/evidence/blk02-candidate/fmt.log、clippy.log、test-workspace.log）：cargo fmt --all -- --check exit0；cargo clippy --workspace --all-targets --locked --offline -- -D warnings exit0；cargo test --workspace --locked --offline **246 passed / 0 failed**（app105；CLI bin8+contract15+smoke1=24；core39+10+10+21=80；fs34+3=37）。CLI 由旧 23→24 是许可 UI 合同测试调整，相关事实以源码/测试报告为准。
- 功能回归（verifier 独立运行，tests/v2/verify_winfsp_e2e.py 与 verify_webclient.py 增加向后兼容 --cli 选项，默认仍 dist）：用候选 f064… 跑独立回环 WinFsp E2E **73/73 PASS**（默认省略 --mode→winfsp、挂空闲非 Z 的 Y:、Known+7 种 Unknown、读写/截短/中文/嵌套/改名/删、三方 SHA-256、NOT_MANAGED、CTRL_BREAK exit0、清理；证据 blk02-candidate/winfsp-e2e.json/.log）。WebClient 显式回退 **17 PASS/0失败/1 BLOCKED**（匿名明文回环经 WebClient 读文件内容仍被阻塞，与旧 CLI d33… 同现象；证据 blk02-candidate/webclient-fallback.json/.log）。分组门禁与候选行为支持接受 f064… 为最终 CLI 候选；最终交付须以 release-dev 重打包后 dist/CLI 实际 SHA-256 等于 f064… 才能绑定。

### 15.2 BLK-02 GUI 旧布局许可候选 e5c1… 的独立复核（仅候选阶段证据，已被新 GUI 需求取代）

- 接收自 ui-dev：target/ui-license-fix-final/release/WinWebDAV.exe，3,056,128 B，SHA-256 e5c1f6b2116e42db51b01616c75b7c6018f8eff3ffa7dc2726fe59f0dc1d9834；同目录/根 target release 与 dist 未同步。独立 PE：x64 GUI、常规导入无 winfsp、延迟仅 winfsp-x64.dll、无动态 CRT（blk02-candidate/pe-audit.json）。
- 独立运行更新后的 tests/e2e/gui_visibility_probe.py：PASS，checks=78、failures=[]、z_order_ok=true、窗口标题 WinWebDAV v0.2.0 — WebDAV 网络驱动器（blk02-candidate/gui-visibility.log）。
- verifier 自写 tests/v2/verify_blk02_gui_candidate.py：**18/18 PASS**（blk02-candidate/gui-raw-text.json/.log）。实际启动候选并用原生 WM_GETTEXT 读取可见子控件：id1117 精确完整版权句；id1118 https://github.com/winfsp/winfsp ；id1119 “WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。”；id1120 “WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。”。四行均 IsWindowVisible；旧 f914… 的三行旧文案不在窗口/二进制；隔离 APPDATA 只读启动零文件、HKCU Run 值前後不变且无 WinWebDAV、终止测试进程后盘符 C/D/E 与进程无残留。
- 候选隔离探针：gui_tray_close_probe **8/8 PASS**（本次首轮全过）；gui_autostart_probe **6/6 PASS**（真实 Run 仅 KEY_READ absent、不点击真实复选框；fake core/假 DPAPI；3 跳过清理+1 WinFsp 失败保留、无阻塞、隐藏托盘存活、clean 退出清记录、会话结束保留）；证据 blk02-candidate/gui-tray-close.log、gui-autostart.log。未做真实鼠标/真实成功 5C 挂载，范围同 §7。
- **范围变化**：队长 14:14 左右转达用户新需求——原生 GUI 改为多页（先三页：首页/设置/关于，后补充首页→挂载→设置→关于四页）。e5c1… 只是旧布局三行/四行许可修订候选，已被新多页 GUI 需求取代，**不是最终 GUI，不得进入交付哈希/最终结论**；release-dev 已暂停重打包并撤回临时 e5c1/f064 安装器绑定。上述 e5c1… 数据仅冻结为候选阶段证据。

### 15.3 新最终发布状态与后续 t9-S4 范围

- 至 2026-12-27 14:15 检查：根 dist 三件仍为旧冻结 f914…/d33…/2876…（mtime 仍 12:56），README 仍 811fb71c…/123,742 B。release-dev 通报 tracked installer/payload-lock.json 已回到 f81498d5…、WinWebDAV.iss 1c55849d…、scripts/build-installer.ps1 与旧 dist 自洽基线（仅 notices da2273c9…/25,510 B、INSTALL dbe714ac…/27,426 B 的许可措辞修订保留）；verifier 独立哈希核对到这些当前文件身份，但新三/四页最终产物未落盘，未做新安装器回归/最终静态绑定。
- 因此：§13/§14 的 t9-S1/S2 结论（AC-V2-30/33 PASS受限、d33/f914/2876 与 README 811f 的绑定）只对旧冻结快照成立，不得当作新最终发行物的结论；README 811f 第 9/10 等行及§15 三行旧文案亦只对应旧 f914，新最终 GUI 换版后必须同步更新由 architect 完成，verifier 不修改 README。
- 已向 ui-dev 请求最终候选路径/哈希及新控件契约；其初版告知三页导航为原生 BUTTON BS_OWNERDRAW，ID1121/1122/1123，页面以 ShowWindow 整页切换，设置关闭行为新单选框1138/1139/1140，About新增链接/上游声明与只读多行 EDIT 1163；随后队长追加“挂载”页成为四页，最终控件 ID/布局以 ui-dev 最终契约与冻结 exe 实测为准，本报告不预先假定。
- **t9-S4（待新最终产物冻结后）计划**：①新 GUI 候选/最终哈希、PE、原始窗口文本；②独立四页探针：默认仅首页可见、点击导航到挂载/设置/关于并回首页，各页真实可见性与命中；③挂载页驱动器列表/容量/刷新/断开/打开所选/双击或快捷切换的探针证据；④关于页实际可见文本含项目仓库 https://github.com/qfmc7040/Win-webdav 、作者 GitHub 主页 https://github.com/qfmc7040 、全部参考与 WinFsp/LGPL/Rust 声明（静态链接/非全部 MIT），链接命中且不实际打开外部浏览器；⑤设置页默认挂载方式/自启/关闭三行为写 ui.json、与托盘菜单勾选同步、失败回滚；⑥更新后的 visibility/tray/autostart 探针回归与我的独立探针；⑦最终 CLI f064…（若 dist 哈希一致）重跑/引用独立 WinFsp E2E、许可输出与 WebClient；⑧最终 Setup/payload-lock/许可资产哈希与 release-dev 安装器回归证据复核；⑨最终 README 只读审计（哈希、四页/许可文案、计数以实际测试数为准）、追加最终 AC 绑定与残留卫生。在此之前**不发布最终 AC 重新绑定结论**。

---

## 16. t9-S4 最终绑定：四页主题 GUI、最终三件发行物、README 与 AC 最终判定（2026-12-27 14:45–15:05）

### 16.1 最终对象与只读边界

- **最终 README**：根 README.md，SHA-256 8f725a62f69af432b9c647130725d3b1a2a257d79f5dd763b1117b78e9c9f1a7，150,548 B，892 行，mtime 2026-12-27 14:57:00 +08:00；由 architect 宣布冻结，verifier 只读未改。
- **最终发行物（dist，release-dev 2026-12-27 14:46–14:48 重打包）**：
  - dist/WinWebDAV.exe：3,103,232 B，a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039（四页主题原生 Win32 GUI）。
  - dist/winwebdav-cli.exe：2,791,424 B，f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716（最终 CLI；与 BLK-02 候选副本及 dist 相同）。
  - dist/WinWebDAV-Setup.exe：4,605,077 B，baf4d56ac6280caabadb4c32607f8d16bed0b73b54b6f57c4b88e3d8b0e39fa6（Inno Setup 7.2.0-preview-1 重编）。
  - 取证备份：旧 f914…/d33…/2876… 在 target/t8-evidence/previous-release-f914-d33a-2876；更早 e845…/cd3e… 在 old-release-e845-cd3e；均非交付物。最终清单见 tests/v2/evidence/final-ui4/artifact-hashes.txt。
- **安装器/许可基线**：payload-lock.json 6c2d2ace…；WinWebDAV.iss 7a499ad8…；scripts/build-installer.ps1 80432072…；NOTICES 25,510 B da2273c9…（与最终 GUI 内嵌一致）；INSTALL.md 29,726 B 11d8235a…；官方 MSI 2,220,032 B 36ce01f9…、vendor WinFsp LICENSE 36,658 B 68ae2fa9…、项目 LICENSE 1,086 B a48be30e… 均未改。
- 本轮 verifier 实际修改/新增仅 docs/verification-v2.md 本节追加、tests/v2/verify_four_page_gui.py、tests/v2/verify_final_readme.py、tests/v2/evidence/final-ui4/**、刷新 tests/v2/evidence/static-packaging.json/.log 与 cleanup-hygiene.json/.log，以及 tests/v2 既往脚本的可选参数/证据。**未修改 README、产品源码、dist、LICENSE、vendor、安装器资产或旧证据原件。** 注意：verifier 独立运行最终 release 构建使 target/release/winwebdav-cli.exe 变为重建物（O5），dist 与候选副本 f064… 未被触碰。

### 16.2 最终源码质量门禁、release 构建与 PE

- 独立实跑（tests/v2/evidence/final-ui4/fmt.log、clippy.log、test-workspace.log、release-build.log）：
  - cargo fmt --all -- --check exit 0（0 B 输出）。
  - cargo clippy --workspace --all-targets --locked --offline -- -D warnings exit 0。
  - cargo test --workspace --locked --offline exit 0：**246 passed / 0 failed**（15 个测试二进制/套件；app 105、CLI bin8+contract15+smoke1=24、core 39+10+10+21=80、fs lib34+bin3=37；doc-tests 0 failed）。app 数由旧 103 增至 105，CLI 由 23→24（BLK-02 许可公告合同更新），fs 由 26→37（M1/D2 严格解析与 Range 等回归）。
  - cargo build --workspace --release --locked --offline exit 0。但见 O5：重建后 target/release CLI 哈希 d13343df… 与冻结 dist f064… 不同（同大小，仅 23 字节构建元数据差异）；最终交付以冻结 dist 为准。
- 最终 PE（tests/v2/evidence/final-ui4/pe-audit.json，自写解析器）：dist GUI = x64 PE32+ WINDOWS_GUI，常规导入 18 个系统 DLL 无 winfsp-x64.dll，延迟导入仅 winfsp-x64.dll，无 VCRUNTIME/MSVCP/ucrtbase/api-ms-win-crt 动态 CRT；dist CLI = x64 PE32+ WINDOWS_CUI，常规导入 12 个系统 DLL 无 winfsp-x64.dll，延迟导入仅 winfsp-x64.dll，无动态 CRT。官方已安装 WinFsp DLL 2.2.26323.ada6de1、WinFsp.Launcher Running（§3）。

### 16.3 最终 CLI f064…：许可公告、PE、status 与功能回归

- tests/v2/verify_blk02_candidate.py 对 target/blk02-cli-evidence-final/winwebdav-cli.exe（与最终 dist CLI 同字节 f064…）实际运行 **49/49 PASS**（tests/v2/evidence/blk02-candidate/audit.json/.log）。--version/-V exit0、stderr 空、stdout 651 B/7 行 SHA-256 201bc4a0…：首行精确 winwebdav-cli 0.2.0，第二行空行，其后 630 B 许可块；完整 WinFsp 版权句与“WinFsp 仓库：https://github.com/winfsp/winfsp”各独占精确整行且各仅 1 次。--help/-h/mount --help 均 exit0、stderr 空、8593 B SHA-256 f3289489…、三者逐字节相同、旧帮助保留并各含同一公告块。--version extra exit2、stdout 空、stderr 47 B 单行 ERROR USAGE。隔离 APPDATA status exit0、stdout 恰 WINFS TAB available TAB 2.2、stderr 空、隔离目录零写入；无残留进程、Run 无 WinWebDAV。
- 公告准确区分自身源码 MIT 与发行二进制还包含 LGPL-3.0-only 组件 winfsp 与 winfsp-sys、不能将整个二进制描述为仅 MIT、WinFsp 独立第三方 GPLv3+FLOSS、运行时延迟加载官方 WinFsp 2.2；二进制 UTF-8 实含相应字面量（URL 前缀与 URL 为两个相邻字面量，运行时精确拼行）。
- **最终 dist CLI 独立 WinFsp E2E**：tests/v2/verify_winfsp_e2e.py 默认 dist 路径直接运行 **73/73 PASS**（tests/v2/evidence/final-ui4/winfsp-e2e.json/.log）：省略 --mode 默认 winfsp 挂空闲非 Z 的 Y:；Known 夹具显示“总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB”，GetDiskFreeSpaceExW/WMI/PSDrive 贯通；absent+6 种异常 Unknown 共 7 种固定未知文案与 0/0/0 哨兵；mkdir/写入 4187 B/覆盖截短 34 B/中文子目录嵌套 5000 B 随机/文件与目录改名/删除，挂载读回、夹具存储、远端 HTTP GET SHA-256 一致；夹具实收 MKCOL2/MOVE2/DELETE4/PUT 6 次合计 9221 B；外部进程 unmount NOT_MANAGED 宿主存活；CTRL_BREAK exit0、UNMOUNTED、盘符/进程/夹具/隔离 APPDATA/临时目录清、最终 C/D/E。
- WebClient 显式回退（同字节 f064… 候选副本实跑）**17 PASS / 0 失败 / 1 BLOCKED**：挂载空闲 X: exit0 单行、DriveType4、WNet 远端、列种子；隔离 APPDATA 生成 mounts.json 与网络位置快捷方式 WinWebDAV (X).lnk 目标 X:\；unmount exit0 映射/快捷方式/记录清理，无残留。匿名明文回环经 WebClient 读文件内容仍被 Windows 报找不到（夹具 PROPFIND207/GET200），原范围限制未变；未证实产品 CLI 缺陷，真实授权服务 WebClient 读写未测。
- **真实 123pan 最终产物未重跑**：既有团队运行时证据（挂载 V:、读 3750 B、写 2048 B 远端一致、CTRL_BREAK 清理根恢复 75 等）仅用旧 CLI d33…，verifier 无凭据未独立复跑最终 f064…/a270…；AC-V2-16 仍为未验证，不把本地夹具或旧二进制证据冒充最终真实服务通过。

### 16.4 最终 GUI a270… 独立四页复核（verifier 自写探针 + 更新后的实现方探针）

- **verifier 独立探针 tests/v2/verify_four_page_gui.py 直接对 dist/WinWebDAV.exe 实跑：105/105 PASS**（tests/v2/evidence/final-ui4/four-page-gui.json/.log；target/ui4-candidate 与 dist 同哈希）。隔离随机 APPDATA、真实进程、原生 BM_CLICK 导航/单选、WM_GETTEXT/Z 序可见性/WindowFromPoint；仅把被测进程窗口置顶做命中，不发全局键鼠、不点链接/自启。
  - 身份/PE/二进制：SHA a270…、3,103,232 B；x64 GUI、仅 delay-load winfsp、无动态 CRT；二进制含 1117–1120 四段精确 UTF-8 文案。
  - **默认首页**：初始无 ui.json；仅 Home 连接控件（1005–1015、1103、1105–1114 等）、导航1201–1204、品牌/标题/副标题/状态1115/1016可见；挂载1001–1004/1102/1104/1212、设置1017/1018/1116/1213–1217/1224、关于1117–1120/1220–1223全部 IsWindowVisible=false 且中心 WindowFromPoint 不命中；首页核心控件1005/1009/1014/1015可见可用且命中；导航文字去选中标记后精确保留 首页/挂载/设置/关于，当前页有唯一●高亮；标题“首页 · 连接 WebDAV”。
  - **真实点击导航“挂载”(1202)**：挂载页控件全部可见、首页/设置/关于隐藏；标题“挂载管理”。列表1001为 SysListView32、可见、LVM_GETITEMCOUNT=0；分组1102文本“已挂载驱动器”，摘要1212含“当前共…托管”；按钮文本精确“刷新”/“断开所选”/“切换到此盘（资源管理器）”；刷新启用、断开/切换在无选中时禁用。命中：列表、刷新、临时 EnableWindow 的断开/切换中心均命中自身（测后恢复禁用）；刷新 BM_CLICK 为只读、进程存活、列表仍空、快捷切换仍禁用；未点击断开/切换/未启动资源管理器。
  - **真实点击导航“设置”(1203)**：仅设置页控件可见，标题“设置”。默认挂载方式 ComboBox1018 原生两项，初值 CB_GETCURSEL=0（WinFsp）；自启复选框1017文本“登录 Windows 后自动启动（最小化到托盘）”，初值 BM_GETCHECK=0，**未被点击**；三原生单选1214/1215/1216初值(1,0,0)仅每次询问选中，文本分别为“每次询问（默认）”“最小化到托盘（保持挂载与后台运行）”“直接关闭（安全卸载本实例挂载后退出）”；关键控件可见可用且命中。
  - **设置保存**：BM_CLICK 1215→ui.json 精确 {schema_version:1, close_action:minimize_to_tray, default_mount_mode:winfsp, auto_remount:[]}，仅1215选中，状态“关闭按钮行为已保存为‘最小化到托盘’，并同步到托盘菜单与关闭策略。”；再点1216→close_action exit 且仅1216；点1214→ask 且仅1214。CB_SETCURSEL(1018,1)+CBN_SELCHANGE→ui.json default_mount_mode webclient、状态含“已保存”。
  - **保存失败回滚（隔离 APPDATA）**：将隔离状态目录替换为阻塞文件后点1215，三单选回滚为仅1214 ask，状态含“无法保存关闭按钮行为…已回滚为原设置‘每次询问’，本次未更改”；改默认模式回 WinFsp 保存失败，下拉回滚仍为原 WebClient（索引1），状态含“无法保存默认挂载方式偏好…已回滚为原设置‘WebClient 兼容模式’”；隔离目录磁盘 ui.json 保持原值未变；恢复目录后可再次保存 default_mount_mode winfsp，close_action 仍 ask，ui.json 仅四个 schema 字段，无密码/密文/令牌。
  - **设置关闭行为实际生效**：在设置页选“最小化到托盘”保存后对主窗口真实 PostMessage WM_CLOSE：主窗口同步隐藏、进程仍存活、无任何 #32770 模态/任务对话框弹出；ui.json 保持 minimize_to_tray。证明设置单选已驱动真实关闭策略，而不只是写文件。
  - **真实点击导航“关于”(1204)**：仅关于页可见，标题“关于 WinWebDAV”；1117精确完整版权句、1118精确 https://github.com/winfsp/winfsp 、1119精确“WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。”、1120精确“WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。”均可见。1120/1119等为 Static；链接控件 1118/1220/1221/1222 均为可见 Static、带 SS_NOTIFY 可点击样式、文本精确且中心 WindowFromPoint 命中自身：1220“项目仓库：https://github.com/qfmc7040/Win-webdav”、1221“作者 GitHub 主页：https://github.com/qfmc7040”、1222“winfsp-rs 上游：https://github.com/SnowflakePowered/winfsp-rs”。**探针未点击任何链接、未启动外部浏览器。**
  - **关于页只读声明全文**：1223为可见可用的原生只读多行 Edit（样式含 ES_MULTILINE、ES_READONLY、WS_VSCROLL），WM_GETTEXT 实读 23,556 字符（LF 归一化 SHA-256 05d7363c42be470eadcf966c4c112092b83114eb960b786e371e4deac56bb7c4）；其末尾与编译期内嵌的完整 installer/assets/THIRD-PARTY-NOTICES.txt（25,510 B，SHA-256 da2273c9…）逐字符一致（ends_with_full_notices_exact=true）。实读文本包含所有要求：WinWebDAV v0.2.0、Copyright (C) 2026 qfmc7040、自身源码 MIT、发行二进制含 LGPL-3.0-only 组件、不能将整个发行二进制描述为仅 MIT、WinFsp GPLv3/FLOSS 独立第三方、winfsp 0.13.3+winfsp-2.1、winfsp-sys 0.12.2+winfsp-2.1 本地修改、对应源码、Rust 依赖、Apache-2.0、Unicode-3.0、Inno Setup 7 与 jrsoftware.org、WinFsp 版权句/官方 URL、项目仓库/作者/上游 URL；缺失键 0。1223中心命中自身。
  - **返回首页**：再次 BM_CLICK 1201，首页控件恢复可见、其他三页全部隐藏；从关于切回首页后全局状态文本保持非空且与切换前完全相同，切页不清状态消息。
  - **清理与边界**：进程终止后测试临时 APPDATA 删除；仅其内曾生成 WinWebDAV/ui.json；逻辑盘仍 C/D/E、无 WinWebDAV 进程、真实 HKCU Run 值集合前後一致且无 WinWebDAV（自启从未点击）；探针未挂载真实网络、未访问真实凭据。
- **最终 GUI a270… 同时独立运行实现方更新的探针**（同一字节 candidate 路径；日志 tests/v2/evidence/ui4-candidate/）：gui_visibility_probe.py **PASS，93 checks、0 failures、blocked_hits=[]**；gui_license_probe.py **exit0 PASS**（关于页四行精确文本/可见/不截断/只读/UIA，链接不点，APPDATA零残留）；gui_tray_close_probe.py **8/8 PASS**（ask/取消/最小化/直接关闭/记住/恢复询问/托盘退出/损坏与只读设置/APPDATA缺失回退，一次全过）；gui_autostart_probe.py **6/6 PASS**（首页隐藏自启→点设置1203后可见；--minimized-to-tray隐藏托盘恢复；普通启动无5C；5C fake core/假DPAPI 3跳过清理+1 WinFsp失败保留、无阻塞、不回退；损坏ui不自动挂；WM_ENDSESSION保留；真实Run仅只读absent未点击）。四页截图位于 docs/images/ui-four-pages 与 target/ui4-screenshots（PrintWindow 非空PNG），未做人工逐像素审美评审。
- 未独立/未完全验证的 GUI 范围：快捷切换按钮/双击/Enter 的真实选中挂载盘→Explorer 实际打开成功路径未用真实选中数据验证（仅无选中禁用、结构、命中、代码/实现探针）；关于页外链实际点击打开浏览器未测（按安全边界不点）；真实物理鼠标/键盘、真实 Explorer 重启未测；关闭设置与托盘菜单勾选的直接双向外观同步未由 verifier 独立驱动，仅以设置保存→真实 WM_CLOSE 行为、托盘8/8原回归与实现报告 sync 说明为证；真实 HKCU 写入、真实5C成功重挂仍未验证。以上如实保留，不写成全部实机通过。

### 16.5 D2/M1 在最终源码的修复范围与限制

- 最终源码 crates/winwebdav-fs/src/dav.rs 已重写（只读静态审查）：第 404–413 行 is_dav/dav_child 严格 DAV: 命名空间与直接子元素；第 504–507 行成功状态校验；第 509–537 行 QuotaValue {Absent,Empty,Valid,Invalid} 严格 ASCII 数字、拒符号/小数/非数字/嵌套/溢出；第 538–547 行仅取同一 propstat 的直接 DAV:prop 直接子元素；第 549–611 行 evaluate_root_quota：同一成功 propstat 两项 Valid 且 checked_add 成功 total>0 才 Known；两边都有合法数字但无有效配对（拆散/溢出/0）→Invalid；仅一边有效（另一边缺失/空/非法）→Incomplete；两边都无有效数字但有非空非法内容→Invalid；两属性均缺失或均空（含一缺失一空）→NotProvided；第 614–683 行 parse_multistatus_for 拒绝非 DAV:multistatus，按 target 根 href 匹配根 response（无 target 才取首个），生产调用第 122 行传 Some(url)。与 ADR-0003 §6.1、FR-V2-20/AC-V2-14 及最终 README §7.1 描述一致。
- 回归测试：dav.rs 现有 quota_value_table_strict_ascii_and_reason_classification、foreign_namespace_quota_and_wrong_status_are_never_authoritative、root_target_only_ignores_child_collection_quotas、successful_propstat_grouping_requires_same_propstat_for_pair 等表驱动/定向用例；全部 246 项测试通过。verifier 此轮做的是最终源码静态审查 + 完整测试执行 + 最终 CLI 外部行为实测，未另写 Rust 注入测试逐枚举私有函数；t11 整改复审已关闭 M1–M4 工程项。M2–M4（allocation-only 不加载数据、Range 206严格校验/200回退有界、卸载失败所有权保留重试）由 t11 代码复审与实现回归负责，verifier 未逐行复述其实现，也未在真实服务逐项注入；不夸大覆盖。
- **判定效果**：D2/M1 只存在于旧冻结物；最终 a270…/f064… 已修复。AC-V2-14 对最终发行物由 S1/S2 的旧快照 PASS（受限）恢复为 **纯 PASS**；旧 S1/S2 关于 D2 的记录仍作为旧物历史事实保留。AC-V2-16 真实服务仍受最终二进制未重跑限制，不因 D2 修复变成通过。

### 16.6 最终安装器、许可与发布阻断

- verifier 只读静态审计 tests/v2/verify_static_packaging.py 刷新证据 tests/v2/evidence/static-packaging.json/.log（final-ui4/static-packaging.log）：最终 dist 三件哈希/字节与 README §3 一致；payload-lock **12/12** 项源大小/SHA-256 与磁盘一致；MSI 原件仍 2,220,032 B/36ce…；NOTICES/INSTALL/License 等信号与磁盘一致；README v2 对四项许可/哈希信号均 True。
- 复核 release-dev 发布团队证据 target/t8-evidence/final-ui4-sandbox-regression.json（**非 verifier 执行正式安装**）：install exit0、检测 WinFsp 2026 2.2.26323→skip、INSTALL FILES VERIFIED、RESULT SUCCESS；安装副本 GUI a270…/3,103,232 B、CLI f064…/2,791,424 B、MSI36ce…、LICENSE a48…、WinFsp LICENSE68ae…、LGPL-3.0 9762…、NOTICES da2273…、INSTALL 11d8235a… 哈希均匹配；msi_byte_identical_vendor=true；安装副本 GUI 许可/四页/源码结构标记 10 项全 true；安装副本 CLI --version exit0 stderr0、7行首行 winwebdav-cli 0.2.0 含版权句/URL/LGPL说明，help exit0 含声明；默认卸载 exit0 删除应用与快捷方式、保留假 APPDATA 原样、仅清指向本应用 Run 值、WINFSP KEEP；重装 exit0；显式 /CLEANUSERDATA=1 exit0 仅删白名单 config.json/mounts.json/ui.json/secrets dummy dpapi/临时文件、保留未知 notes、移除空 secrets、保留其它 Run 值、WINFSP KEEP。两次生产构建同哈希 baf4… 见 release-dev 日志；verifier 未自行重编正式 Setup。
- **仍未验证/阻断**：正式 dist Setup 未由管理员运行、未真实 msiexec 安装/升级 WinFsp、未实测真实 UAC/Program Files ACL/HKLM 卸载项/公共开始菜单实际启动/真实 HKCU Run 清理；AC-V2-29 仍为未验证（部分沙箱通过）。BLK-01（LGPL 对应源码/重链接材料尚未实际公开交付，源码归档可得性/合规义务）与 BLK-03（未签名、正式管理员验收）未由工程整改消除；t11 最终评审整体 needs_revision 主要源于这些外部发布阻断及未验证项，不是 verifier 可将它们标 PASS。
- **BLK-02 工程整改独立确认**：最终 GUI 关于页四行+项目/作者/上游链接+完整内嵌声明、CLI --version/-V/三个帮助入口公告、最终 README、更新后的 NOTICES/INSTALL 已实际核对；旧 f914 三行旧措辞、CLI 无声明问题已由新产物解决，t11 已关闭 BLK-02 工程项；BLK-02 是否正式发布关闭仍归 t11，本报告只提供独立证据。

### 16.7 最终 README（8f725a62…）只读审计

- tests/v2/verify_final_readme.py 实际运行 **112/112 PASS**（tests/v2/evidence/final-ui4/readme-final-audit.json/.log）：身份 150,548 B/892 行/SHA 8f725a62…；最终三件完整哈希与字节、MSI、WinFsp LICENSE、项目 LICENSE、新 NOTICES/INSTALL/payload-lock 哈希与磁盘一致；17 个主题章节（含 §5 四页 GUI、§7.1 严格解析修复、§3 最终哈希、§13.2 最终验证状态/未验证、§15 许可）齐全；完整版权句/官方 URL/项目仓库/作者/上游 URL/GPLv3+FLOSS/LGPL-3.0-only/winfsp-sys/0.12.2+winfsp-2.1/非全部MIT/重链接/源码风险等关键词均在；测试计数246/105/24/80/37、探针93/8/6、49/49、73/73、17/1 BLOCKED 与证据一致；81 个相对 Markdown 链接全部存在、5 张四页截图均存在、26 行波浪围栏成对；风险披露含最终真实123pan未重跑、真实HKCU未独立、WebClient内容BLOCKED、管理员安装未测、GUI快捷切换真实成功/链接点击/审美未测、BLK-01/02/03、未签名、LGPL源码义务、凭据真实值无法匹配等，声明最终结论由 t11 给出且不得把 README 当全部 AC 通过证明。无旧物哈希被当作最终交付；旧 f914/d33/2876/811f 与旧计数明确标历史。
- **阅读注记（非产品 FAIL）**：
  - D3（归属措辞小误）：README §13.2 第667/669行把“verifier 在最终源码树实跑246/四页候选独立105/更新探针”记作 t9-S3；实际 S3 §15 追加于14:16，早于 a270… 冻结（14:43），并未含四页105结果；这些独立运行是 verifier 在 t9-S4 完成并记录于本节，事实本身已由本节证实；f064… 由 platform-dev 构建，verifier 独立复核并重建时见 O5。建议 t11/后续文档修订时把归属改为 t9-S4（仅文字归属，不影响实际验证结论）。
  - D4（冻结时点陈述）：README 冻结于 S4 落盘前，故文首/§13.2 写“t9-S4 尚未落盘/待完成”。本节落盘后 verifier 侧最终绑定已完成；README 该句应读作其冻结时点的历史陈述，不表示 S4 未执行。t11 最终评审仍进行/已出独立结论以 docs/review-v2.md 为准。
- 结论：README 事实与最终产物/独立证据一致，AC-V2-33 的文档覆盖/如实披露要求满足；由于最终独立评审结论不由 verifier 出具且上述归属/时点注记宜由 t11 阅读时知悉，AC-V2-33 保持 **PASS（受限）**。

### 16.8 最终 AC 判定（a270…/f064…/baf4… + README 8f725a62…）与结论

- 与旧快照/S2 相比的最终调整：**AC-V2-14** 旧受限→最终 **纯 PASS**（D2/M1 已修复，外部+源码+测试+静态审查支持）；**AC-V2-30** 保持 **PASS（受限）**（最终 GUI/CLI/README/INSTALL/NOTICES 可见与文档声明全部满足；仅 LGPL 对应源码实际交付/法务结论及外部发布阻断 BLK-01 非 verifier 可关闭，t11 needs_revision）；**AC-V2-33** 保持 **PASS（受限）**（README 审计通过，最终独立评审/发布结论属 t11；D3/D4 为注记）。其余30条与 S2 同范围：无新增产品 FAIL，无把未验证改写成通过。
- **最终计数（仅 verifier 技术验证矩阵）**：
  - 纯 PASS **14**：AC-V2-01、02、03、04、05、06、07、10、11、12、14、18、19、25。
  - PASS（受限）**15**：AC-V2-08、09、13、15、17、21、22、23、24、26、28、30、31、32、33。
  - 未验证 **4**：AC-V2-16（最终二进制真实123pan未重跑）、AC-V2-20（真实HKCU写未独立）、AC-V2-27（WebClient内容读BLOCKED/实写未测）、AC-V2-29（正式管理员安装/真实msiexec未测）。
  - FAIL **0**（对最终产物与最终 README 的原始33条技术矩阵）。旧快照/S2 的计数13/16/4/0仅绑定旧物，不再用于最终发行物。
- **新用户需求——四页主题 GUI 专项（不在原 AC-V2-01..33 编号内）**：四导航默认首页/真实BM_CLICK挂载、设置、关于/返回首页，页面可见性与命中，挂载页列表与操作结构/无选中禁用/刷新只读，关于四行+三链接+完整声明，设置默认模式/自启只读/关闭三单选初值保存与失败回滚、设置关闭行为驱动真实 WM_CLOSE，最终四探针/截图/清理——verifier 独立105/105 + 探针回归通过；**结论：功能/文本/交互验证 PASS**。残余限制：真实选中驱动器在 Explorer 快捷打开成功路径、实际点击外链、真实物理输入/Explorer重启、人工逐像素审美、真实设置↔托盘勾选双向外观同步未独立实测（§16.4末）；不作为 33 条之外新增纯通过宣传。
- **最终结论**：最终三件 a270…/f064…/baf4… 与最终 README 8f725a62… 已完成 verifier 独立复核并绑定；主路径/许可公告/四页 GUI/静态载荷锁通过，D2/M1 最终修复确认，BLK-02 工程整改可确认关闭；但这不是发布批准——BLK-01、BLK-03 仍未解除，t11 整体 needs_revision，4 条 AC 未验证、15 条受限，真实 final 服务/管理员/物理输入等边界未测，最终发布决定权归 t11/发布负责人。verifier 不代 t11 改判。

### 16.9 最终卫生、可重现性 O5 与尾注

- 最终只读卫生（tests/v2/verify_hygiene.py 在本节落盘后实际刷新，tests/v2/evidence/cleanup-hygiene.json/.log）：最终逻辑盘仅 C:/D:/E:、WNet 非默认连接 0、WinWebDAV 进程 0、测试前缀临时目录 0、HKCU Run 值数16且 WinWebDAV absent；结构扫描含最终 README、新增脚本、证据与本节共 **159** 个文本文件，未分类可疑 **0**；人工复核 review 9 处均为既有 tests/docs 的 example.com/测试哨兵 userinfo 反例，合成命中 3 处均在既有 tests/docs，无真实服务域名/凭据进入 tests/v2 或本报告；真实凭据精确值从未暴露给 verifier，无法做真实值字面匹配，需持凭据方/t11 确认。未触碰真实用户映射/真实 APPDATA/真实自启值；测试仅在唯一临时目录或隔离 APPDATA。
- **O5（最终物构建元数据非确定性再观察，非运行缺陷）**：verifier 为独立确认 release 构建在最终树运行 cargo build --workspace --release --locked --offline exit0，重新编译 fs/cli 后 target/release/winwebdav-cli.exe 变为 d13343df…（2,791,424 B）；与冻结 dist f064… 同大小、23 字节不同（偏移 0xf8/0xf9 及 0x231934 起 PE 头/调试元数据类区域；代码/许可字符串部分相同，两文件均含公告）；dist CLI 与 target/blk02-cli-evidence-final 副本仍 f064… 未变，目标 GUI target/release 未重编仍 a270…。故不能宣称任意时刻重建均逐字节等于冻结物；README §3 关于 O4 仅旧 f914 的说明应结合本 O5 阅读，最终交付只以 dist 冻结哈希为准，不得以重建物替换 dist/锁定载荷。已告知 release-dev/队长。
- 本节落盘后 docs/verification-v2.md 为最终追加版；release-dev 将据此重生成对应源码归档，verifier 未修改归档本身，也不将归档可得性视为 BLK-01 已关闭。最终报告文件哈希/字节由交付消息给出，以磁盘复算为准。
