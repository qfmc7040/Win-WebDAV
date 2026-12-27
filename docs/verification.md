# WinWebDAV v1 端到端验证报告

| 项目 | 内容 |
| --- | --- |
| 文档编号 | VER-WINWEBDAV-V1 |
| 验证日期 | 2026-12-27（Asia/Shanghai） |
| 被测产物 | **最终修订版** `dist/WinWebDAV.exe`、`dist/winwebdav-cli.exe`（GUI 可见性修复 + 网络位置入口；见第 8 节） |
| 需求基线 | [requirements.md](requirements.md)（AC-01..AC-26） |
| 架构契约 | [adr-0001-mount-architecture.md](adr-0001-mount-architecture.md)、[adr-0002-network-location-and-capacity.md](adr-0002-network-location-and-capacity.md) |
| 测试计划 | [test-plan.md](test-plan.md) |
| 执行者 | verifier（真实授权服务 L1/L2 主路径实测）与队长（质量门禁、本地夹具回归、负例、独立外部映射对照、清理与汇总） |
| 总体结论 | **产品核心目标与新增“网络位置”入口已实测达成**：Rust 应用可构建为单文件 `WinWebDAV.exe`，经 Windows WebClient 把授权 HTTPS WebDAV 挂载为网络驱动器，可读写并安全卸载；修订版在挂载后创建资源管理器“网络位置”快捷入口，卸载时移除。26 条原始验收项中 **16 通过、9 部分通过、1 未验证**（详见矩阵）。**发布后 GUI 复查发现的 F-07 阻断缺陷已修复复验（第 7 节）；新增网络位置入口已实测（第 8 节）。新增“资源管理器显示真实网盘已用空间/总容量”未达成：123pan WebDAV 不提供配额属性，Windows 回退显示本地 C: 容量，不能冒充真实云盘容量（第 8.3 节）。** |

> 本报告只写实际运行或成员实际报告过的结果。**单元测试、构建成功、GUI 冒烟不等同于真实挂载**；真实挂载与清理证据独立列在第 3 节。验证过程中 verifier 在提交独立报告前遭遇上游模型 429 限流，第 3.1 节来自其 t6 attempt 3 向队长提交的脱敏进展报告，队长已核对产物哈希、当前系统无残留并完成其余可重跑项目。

## 1. 环境与边界

- Windows 11 x64（build 26300），当前用户 **非管理员**；WebClient 服务 Running，NetworkProvider 顺序含 webclient；当前 `BasicAuthLevel=1`、`FileSizeLimitInBytes=50000000`（未修改）。
- 验证期间系统只有 C:、D:、E: 本地盘；会话开始时的旧 `Z:`（123pan）在其他工作开始前已不存在，**团队未对 Z: 执行断开、删除或重建**。因此原计划中“对已有 Z: 卸载被拒”的实测由**独立原生建立的 X: 外部映射**等价替代，Z: 本身未做操作。
- 用户级 Rust `1.101.0-x86_64-pc-windows-gnu`（项目级 rsproxy 镜像，未改系统 PATH/注册表）。测试没有安装服务、驱动或写 HKLM。
- 本地 HTTPS WebDAV 夹具仅回环、仅用于 TLS/协议回归；其自签证书加入当前用户信任根会触发 Windows 确认弹窗而被阻塞，未绕过，WebClient 的真实 HTTPS 挂载改用用户明确授权的 123pan 服务。
- 真实凭据仅由验证进程运行时经环境变量/stdin 提供，不落入仓库文件、脚本、文档、日志或截图。服务 URL 与脱敏结果如下。
- 自动化工具限制：CUA 截图不可用；部分含真实凭据的二次原生挂载命令被工具自动审查拒绝，未绕过；真实服务只执行了一次成功主路径，未对真实账号尝试错误密码，避免锁定。

## 2. 构建、质量门禁与测试资产

以下命令由队长在最终产物上实际复跑（全部 exit 0）：

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0，无告警 |
| `cargo test --workspace` | 修订版复跑 exit 0，**96 passed / 0 failed**：app 21、cli 17（5 unit + 11 contract + 1 smoke）、core 58（17 unit 含新增 3 项 netloc、10 public_api、10 profile_state、21 service_mock）。上一轮 GUI 修复后为 93 passed，历史记录见第 7 节。 |
| `cargo build --release --workspace` | exit 0；修订版两产物已复制到 dist，与 target/release 哈希一致（旧 GUI 进程占用时采用先改名再替换，未终止用户进程） |
| `sha256sum dist/WinWebDAV.exe` | **最终修订版**：`69d148514f130c4cccca0a06d4afe4cbec3b9697a50c5133f8f7615b90507a4e`，**1,862,572 字节**（历史：首版 `3fa6ca5b…` → GUI 修复版 `e55452d9…` → 本修订版） |
| `sha256sum dist/winwebdav-cli.exe` | **最终修订版**：`aa7a58a5deda3b3808d3ec42c98f7eeea93e99ab02bdbd2500fb48816d42ab29`，**1,698,297 字节**（历史 `84f64e92…`） |
| `./dist/winwebdav-cli.exe --version` | stdout `winwebdav-cli 0.1.0`，exit 0 |
| `python -B tests/e2e/run_fixture_selftest.py` | exit 0，**PASS=48 FAIL=0 BLOCKED=0 SKIPPED=3 cleanup_ok=True**（默认 `--windows-trust skip`，不触碰系统证书存储） |

产物为纯 Rust + `windows-sys`：`WinWebDAV.exe` 是 PE32+ x64、subsystem=2（Windows GUI，无控制台），导入仅 Windows 自带系统 DLL（无 `libgcc/libwinpthread` 等额外运行时）；`winwebdav-cli.exe` 为控制台子系统。GUI 在独立临时目录和隔离 `APPDATA` 下实际启动，窗口标题 `WinWebDAV v0.1.0 — WebDAV 网络驱动器`，主窗口/控件创建成功、密码框 `ES_PASSWORD`、Per-Monitor V2 DPI 感知、Tab 循环、关闭退出码 0、无残留进程。**注意：ui-dev 与 core-dev 的早期冒烟只证明句柄/样式/矩形/消息行为，未检查真实命中测试与像素渲染，因而漏掉了分组框遮挡全部交互控件的缺陷（见第 7 节）；修复后的最终 exe 已通过 `gui_visibility_probe.py` 的 Z 序、真实命中测试与截图像素复查，`fmt`/`clippy`/`test`（93 passed）/release 构建再次全部通过。**

新增测试资产：`tests/e2e/native_mapping.py`（独立原生 WNet 对照/清理，拒绝 Z:）、`plain_http_fixture.py`（仅回环无认证最小 WebDAV 端点）、`gui_probe.ps1` 与 `gui_list_probe.py`（隔离 APPDATA 的 GUI 只读探针）、`gui_visibility_probe.py`（发布后复查新增：真实 Z 序/命中测试/控件可见性回归探针）。均不含真实凭据。修复后界面截图见 [images/gui-after-fix.png](images/gui-after-fix.png)。

## 3. 真实挂载与端到端证据

### 3.1 授权 HTTPS WebDAV 主路径（verifier t6 attempt 3 实测）

- 服务：`https://webdav.123pan.cn/webdav`；凭据运行时经环境变量提供（`--password-env`），未进入 argv、文件或输出。
- 状态隔离：使用临时 `APPDATA`；挂载盘符为专用非 Z 空闲盘符 **W:**。
- 挂载：`winwebdav-cli.exe mount ... --drive W:` 成功；`list`、PowerShell `Get-PSDrive`、`net use`、CIM 均显示 W: 为指向该服务的远程网络驱动器，`list` 标为 **managed**。
- 文件操作（**仅在本次随机临时目录 `WinWebDAV-E2E-20261227-031854-db9ba66f` 内**，未列出或触碰账号下其他文件）：创建目录、上传 163 字节文件并读回、嵌套子目录写入 4096 字节、覆盖写、重命名、复制、删除文件、删除空目录。逐项读回/上传结果 **SHA-256 一致**，服务端为实际 WebDAV 存储（非本地回环伪装）。
- GUI 真实联调（只读探针）：CLI 挂载成功后，在隔离 APPDATA 下启动最终 `dist/WinWebDAV.exe`，标题/状态正常，只读 Win32 ListView 探针枚举到行 `W: | \\webdav.123pan.cn@SSL\DavWWWRoot\webdav | 本应用托管`。即真实已挂载网络盘在 GUI 中显示为托管驱动器。
- 卸载：`winwebdav-cli.exe unmount W:` → exit 0，stdout 为 `UNMOUNTED<TAB>W:`；`Get-PSDrive`/`net use` 确认映射消失，`mounts.json` 为空；再次卸载返回 exit 1、`NOT_CONNECTED`。
- 环境小插曲：卸载后一次 shell 包装器返回 rc 126（`Device or resource busy`），随后 3 次重跑均 rc 0/空输出；为执行环境异常，非产品错误。
- 凭据审计（verifier 报告）：未写入任何仓库文件或输出；测试后临时目录、临时状态与映射已清理。

### 3.2 独立原生外部映射保护（队长实测，无真实凭据）

为验证“外部映射只读、绝不被应用卸载”，用测试资产 `plain_http_fixture.py` 启动仅 `127.0.0.1` 的匿名 HTTP WebDAV 端点，在**产品之外**直接用 `mpr.WNetAddConnection2W`（无凭据）建立独立映射：

```text
fixture_url=http://127.0.0.1:5305/dav/
pre_query_X_rc=2250
WNetAddConnection2W(X:, fixture, no credentials) rc=0
post_query_X_rc=0 remote=\\127.0.0.1@5305\DavWWWRoot\dav
winwebdav-cli list  -> rc=0, stdout: X:	external	\\127.0.0.1@5305\DavWWWRoot\dav
winwebdav-cli unmount X: -> rc=1, stdout 空, stderr: ERROR	NOT_MANAGED	拒绝卸载盘符 X:：它不是 WinWebDAV 建立且仍与托管记录匹配的映射；外部映射只读，本应用不会断开或重连它。
after_refused_unmount_query_X_rc=0 remote=\\127.0.0.1@5305\DavWWWRoot\dav same_remote=True
main_state_files_after_refusal=[]      （主状态未被写入或改动）
WNetCancelConnection2W(X:) rc=0        （由测试脚本原生清理）
final_query_X_rc=2250                  （X: 已无残留）
fixture_shutdown=true temp_removed=True
```

该证据来自完全独立的 Windows 原生映射，不依赖产品后端创建外部对照；应用正确将其标为 `external`、拒绝卸载且映射逐字符不变，也未留下托管记录。

### 3.3 负例、边界与脱敏（队长实测，合成哨兵）

所有命令使用隔离临时 `APPDATA`，不访问真实账号；使用合成哨兵 `CapNeg_9451_Dummy` / `Dummy_8271` 检查回显与落盘。结果：

| 场景 | 实际观察 |
| --- | --- |
| `--version` | rc 0，`winwebdav-cli 0.1.0`，stdout 一行，stderr 空 |
| `mount ftp://example.com/dav --username alice --password-stdin` | rc 1；stdout 空；stderr `ERROR	UNSUPPORTED_SCHEME	不支持的地址协议…` |
| `mount https://user:pass@example.com/dav ... --drive Y:` | rc 1；`ERROR	INVALID_URL	…不允许在地址中包含用户名或密码（@）…` |
| `mount http://127.0.0.1:9/dav --username alice --drive Y: --password-stdin`（未允许 HTTP） | rc 1；`ERROR	INSECURE_HTTP_NOT_ALLOWED	明文 HTTP 未获允许…`；无映射/无状态文件 |
| 同上但加 `--allow-http` | rc 1；stderr 先 `WARNING	INSECURE_HTTP	警告：明文 HTTP 可能泄露…`，随后 `ERROR	NETWORK_ERROR	无法连接 WebDAV 服务器…`（端口未监听）；退出码与结构化错误符合门禁 |
| `mount https://example.invalid/dav ... --drive C:` | rc 1；`ERROR	INVALID_DRIVE_LETTER	盘符无效：请输入 D: 到 Z:…` |
| `mount https://example.invalid/dav ... --drive 1:` | rc 1；`ERROR	INVALID_DRIVE_LETTER` |
| `mount https://example.invalid/dav ... --drive D:`（本地占用） | rc 1；`ERROR	DRIVE_IN_USE	盘符 D: 已被占用…`；D: 本地卷不受影响 |
| `unmount D:`、`unmount Y:`（非已连接网络盘） | 均 rc 1；`ERROR	NOT_CONNECTED	盘符 … 当前不是已连接的网络驱动器，无需卸载。` |
| `mount https://127.0.0.1:9/dav --username alice --drive Y: --password-stdin` | rc 1；`ERROR	NETWORK_ERROR	无法连接 WebDAV 服务器…`；无托管记录、无残留 Y: |
| 传入未知 `--password <哨兵>` | rc 2；stdout 空；stderr `ERROR	USAGE	存在未知或不受支持的选项…`；未回显哨兵 |
| 哨兵泄漏扫描 | 上述每次命令的 stdout/stderr 均不含合成哨兵；失败命令结束后隔离 APPDATA 无任何状态文件；Y: 无映射残留 |
| 工作区真实凭据扫描 | 对交付源码、测试脚本、文档与配置扫描真实账号/密码：0 命中（`.agent-teams` 运行时团队状态已排除出交付，并在交付前清除凭据副本） |

补充：本机 `BasicAuthLevel=1` 限制 HTTP Basic 认证；未修改注册表，也未把明文 HTTP 当作 HTTPS 的替代路径。未对真实服务尝试错误密码。

## 4. 验收标准逐条对照

状态：**通过** = 该条所需行为有直接实测或已通过的可信自动化证据；**部分通过** = 核心行为已实测，但该条指定的某个组合/路径/自动化项未实际执行；**未验证** = 没有执行该条动作。状态不夸大。

| AC | 状态 | 依据与缺口 |
| --- | --- | --- |
| AC-01 构建与质量门禁 | 通过 | 第 2 节：fmt、clippy -D warnings、93 项测试、release 构建脚本与两产物哈希均由队长复跑。 |
| AC-02 独立启动/标题/依赖 | 通过 | 最终 exe（修复后哈希 `e55452d9…`）在隔离 APPDATA 启动；标题含 WinWebDAV v0.1.0；GUI 子系统无控制台；仅系统 DLL；关闭退出；CLI 版本一致。修复后截图见第 7 节。 |
| AC-03 GUI 控件/掩码/键盘/DPI | 部分通过 | 早期冒烟的控件句柄/样式/矩形/键盘/DPI 项保留，但未发现真实渲染被分组框遮挡；**发布后复查已修复该阻断缺陷，最终 exe 经修复后截图、像素内容检查与 16 个交互控件真实命中测试（`gui_visibility_probe.py` PASS，59 checks）确认全部可见可命中**。仍缺 Shift+Tab 实测、运行期多显示器 DPI 切换与逐像素文本截断检查，故保持部分通过。 |
| AC-04 CLI 帮助/版本/用法错误 | 通过 | 帮助完整（命令、全部选项、密码来源、退出码）；未知选项/值缺失/互斥来源等由 CLI 17 项测试与队长负例覆盖；哨兵不回显。 |
| AC-05 L1 夹具 stdin 挂载 | 部分通过 | 真实 HTTPS 服务通过环境变量成功挂载 W:，Windows/资源管理器枚举与 list managed、应用退出后仍连接直至显式卸载均实测；但本地自签夹具无法被 WebClient 信任，**未在真实 WebClient 上复用本地夹具，也未用 stdin 来源做真实挂载**（stdin 语义仅在 L0/CLI 契约测试通过）。 |
| AC-06 密码来源语义 | 部分通过 | 环境变量来源经真实服务挂载成功；stdin CRLF/LF/CR 去除、环境变量不裁剪、缺少变量/非法 UTF-8 退出 2、空密码语义均由 core/CLI 测试覆盖；两者未都在 L1 真实挂载上执行。 |
| AC-07 挂载盘文件操作矩阵 | 通过 | 授权真实服务 W: 上实测列目录、上传 163B、读回哈希、嵌套目录 4096B、覆盖、重命名、复制、删除、空目录删除；SHA-256 全部一致（verifier 报告）。 |
| AC-08 GUI 正常连接与外部只读显示 | 部分通过 | 真实 W: 由 CLI 建立后启动 GUI，ListView 探针确认真实显示为“本应用托管”；**未自动点击 GUI 表单完成连接**；当时无 Z:，未在 GUI 同时显示真实外部 Z:。 |
| AC-09 GUI 刷新/只读保护 | 部分通过 | GUI 只读刷新只读枚举成功并发现既有网络驱动器（core-dev 冒烟）；外部映射不可卸载由 native X: 的 CLI 实测与 GUI 代码/单测证明，但未在 GUI 中实际选中外部驱动器点击刷新/断开；Z: 不存在。 |
| AC-10 GUI 断开/打开资源管理器/不存在盘符 | 未验证 | 未在真实托管映射上点击 GUI“断开所选”或“在资源管理器中打开”，也未验证打开的资源管理器窗口；相关仅有单元测试/代码审阅。CLI 卸载真实 W: 已验证。 |
| AC-11 GUI 防重复与响应性 | 通过 | ui-dev 功能冒烟：挂载不可达地址期间控件禁用、重复投递点击不改变在途状态、窗口保持响应、在途关闭约 526ms 退出、状态中文提示；防重由禁用控件+pending 守卫实现。注：未用内核计数直接统计后端调用次数；该功能序列在修复 Z 序前的同逻辑二进制上执行，修复仅调整分组框 Z 序后 93 项测试与可见性探针复跑通过。 |
| AC-12 配置与凭据语义 | 通过 | core 的 profile_state/service_mock 测试覆盖保存/读取、更新保留或清除密文、删除、PROFILE_NOT_FOUND、INVALID_PROFILE、稳定排序、Saved 缺失返回 SAVED_PASSWORD_UNAVAILABLE 且不调用后端。 |
| AC-13 URL 规范化与校验 | 通过 | public_api 测试覆盖协议补全、大小写/默认端口/尾斜杠、userinfo/query/fragment、编码点段拒绝等；队长 CLI 实测 ftp 与 userinfo 返回结构化错误且无映射。 |
| AC-14 HTTP 门禁 | 通过 | 未传 --allow-http：rc1 INSECURE_HTTP_NOT_ALLOWED、无映射；传入时先 WARNING INSECURE_HTTP 再结构化错误，不修改注册表；mock 覆盖允许后成功；GUI 取消明文 HTTP 确认不挂载、不写状态，确认“是”路径未实际点击。 |
| AC-15 凭据负例 | 部分通过 | 用户名校验/错误码/哨兵脱敏/DPAPI 等由 core+CLI 测试覆盖，队长哨兵回显扫描无泄漏；**错误密码与空密码对真实 WebClient/夹具未实测**（本地夹具证书不受信任；真实账号禁错密码防锁定），GUI 失败后重试成功未端到端实测。 |
| AC-16 盘符负例与自动选择 | 部分通过 | 实测 C:/1: → INVALID_DRIVE_LETTER，本地占用 D: → DRIVE_IN_USE 且卷不变；W1/AB/空串与自动选择 Z→D、NO_FREE_DRIVE_LETTER 由 mock 测试覆盖；**真实自动挂载未执行**（当时 Z: 空闲，为遵守不占用 Z: 均显式指定盘符）。 |
| AC-17 不可达与 WebClient 不可用 | 部分通过 | 队长实测 https://127.0.0.1:9/dav → rc1 NETWORK_ERROR 中文提示、无崩溃、无托管记录/映射；1204/1062 等映射由单测覆盖；未真实停启 WebClient，也未在同一脚本内做“恢复后重试成功”的序列（真实服务另证后端可用）。 |
| AC-18 归属与卸载保护 | 通过（X: 替代 Z:） | 原生独立 X: 映射：list external、unmount rc1 NOT_MANAGED、远程名逐字符不变、主状态无写入、原生清理后 rc2250；托管真实 W:：UNMOUNTED	W:、映射与记录消失、再次 NOT_CONNECTED；空闲 D:/Y: → NOT_CONNECTED；mock 覆盖记录不符/remote_matches false/后端取消失败。Z: 原本已不存在，未操作。 |
| AC-19 配置容错 | 通过 | profile_state 等单测覆盖损坏 JSON/缺字段/不支持 schema → CONFIG_CORRUPT 且原字节不变，不可读/不可写 → CONFIG_IO，无截断残留。 |
| AC-20 错误模型稳定 | 通过 | public_api/service/cli 测试覆盖 21 个 ErrorCode、中文单行消息、Win32 映射表与 SecretString 等 Debug 脱敏；93 项全通过。 |
| AC-21 DPAPI 静态密码保护 | 通过 | core 真实当前用户 DPAPI 往返单测（合成哨兵、空串、Unicode；密文不含明文；篡改/垃圾密文被拒）；配置/密文生命周期单测；ui-dev GUI 冒烟确认 246 字节二进制密文不含哨兵 UTF-8/UTF-16LE、config.json 无密码、取消/删除清除密文。 |
| AC-22 运行期脱敏 | 通过 | CLI 黑盒与队长负例：argv 不接受明文密码、stdout/stderr 不含合成哨兵、隔离状态无明文；GUI 密码框 ES_PASSWORD、标题/状态/配置/密文不含哨兵；真实服务凭据仅运行时 env；最终工作区扫描 0 命中。 |
| AC-23 权限与系统无侵入 | 通过（代码审查） | 非管理员完整运行；源码审查及导入表显示仅 Win32/WNet/DPAPI/BCrypt/Shell 等系统 API，无写 HKLM、无服务/驱动安装、无静默运行 net.exe/PowerShell；未做 ETW 全程系统调用跟踪。 |
| AC-24 测试清理与 Z: 不变量 | 通过（Z: 原本不存在） | 最终快照：仅 C:/D:/E:，net use 无条目，W:/X:/Y: 均无映射，无 WinWebDAV/夹具进程、无临时测试目录、%APPDATA%\WinWebDAV 未创建、未安装测试证书；Z: 测试前后均不存在，未重建。未验证项是“原本存在 Z: 的不变量”，已在 AC-18 用独立 X: 替代。 |
| AC-25 CLI 已保存配置挂载 | 部分通过 | L0 core/CLI 测试覆盖 --profile、DPAPI Saved 解密给后端、无保存密码时 SAVED_PASSWORD_UNAVAILABLE、覆写来源优先；**未在真实 WebClient 上用 --profile 做端到端挂载**（真实挂载用 --password-env）。 |
| AC-26 真实 123pan 最终兼容验证 | 通过 | 第 3.1 节：授权 HTTPS 服务真实挂载 W:、Windows 识别网络盘、list managed、GUI 显示托管、临时目录内上传/读回哈希一致/列表/重命名/复制/删除/清目录、卸载清理；未触碰临时目录外数据；证据已脱敏，账号密码未记录。 |

## 5. 未验证项与剩余风险

1. **GUI 成功路径的完整点击自动化**：未通过 CUA/键盘自动填写表单并点击“连接”；未在 GUI 中执行“断开所选”“打开资源管理器”“确认明文 HTTP 的是”“外部驱动器只读禁用断开”。这些路径由单元测试与代码审阅支撑，真实 W: 的 GUI 只读列表显示已实测。建议发布后由用户在资源管理器中手动体验一次连接/断开/打开。
2. **真实账号的错误密码/空密码**：为防账号锁定仅用合成哨兵和 mock 覆盖；不会影响成功路径，但实际错误文案取决于 WebClient 返回码。
3. **自动盘符选择的真实挂载**：仅 mock 验证 Z→D 顺序；真实验证均显式指定非 Z 盘符。
4. **本地自签夹具与 WebClient 的 TLS 信任**：未安装根证书，本地夹具只作协议回归；真实挂载由授权 HTTPS 服务证明。用户使用其他自签 WebDAV 时需系统已信任其证书，本应用不改系统证书/WebClient 策略。
5. **HTTP 明文挂载成功路径**：仅验证了门禁、警告、失败结构化错误与 GUI 取消；受 `BasicAuthLevel=1` 影响，HTTP+Basic 不保证可用，应优先 HTTPS。
6. **大文件/服务端特性**：123pan 实测小文件与常规操作；Windows WebClient 默认约 50 MB 单文件上限与其他服务器实现差异由用户环境决定。应用不绕过系统限制。
7. **审批/限流带来的执行偏差**：独立原生外部映射改以无凭据回环端点完成；真实账号仅执行一次成功主路径，未重复压力测试；验证由队长汇总成员报告，verifier 未能亲自落盘最终报告（上游限流）。这些不影响成功路径证据，但应如实知悉。

## 6. 最终清理快照

- 当前系统仅有本地盘 C:/D:/E:，无 W:/X:/Y:/Z: 映射；`net use` 为空。
- 无残留 `WinWebDAV.exe`/`winwebdav-cli.exe`/夹具/测试浏览器进程；`target/tmp` 中队长临时输出已清理；无 `winwebdav-*` 临时凭据、私钥或测试目录。
- 真实 `%APPDATA%\WinWebDAV` 未被测试写入；所有验证使用隔离临时 APPDATA 并已删除。
- 未安装临时根证书（安装从未生效）；未改 HKLM、WebClient 注册表或服务。
- LICENSE 保持既有未提交差异未触碰；未创建分支、未提交、未推送。

*报告由队长根据实际运行输出与 verifier 的脱敏实测进展汇总生成。*

## 7. 发布后 GUI 复查与缺陷修复（2026-12-27）

用户提供首版运行截图后复查发现：窗口只有标题、副标题、两个分组框与状态文字，**两个分组框内部的所有列表、输入框、下拉框、复选框和按钮均不可见**。此前 t5/t6 的 GUI 冒烟只验证了句柄存在、样式含 WS_VISIBLE、矩形与单测，未验证真实命中测试与像素，因此漏检；这是阻断交互的 GUI 缺陷，首版结论已据此修订。

### 7.1 根因

- 原生 Win32 子窗口按创建顺序自上而下排列。`create_controls` 先创建 `BS_GROUPBOX`（“网络驱动器”“连接设置”），再创建内部控件；结果两个 GROUPBOX 位于同级 Z 序上方，以不透明/白色背景绘制并拦截命中，盖住全部内部控件。
- 队长用 Win32 实时枚举确认：首版 32 个后代控件（31 个直接子窗口）句柄均存在且 IsWindowVisible=True，但 Z 序中两个 GROUPBOX 排在内部控件之前；`WindowFromPoint` 在输入框、按钮、列表中心均命中分组框而非目标控件。首版窗口截图各内部控件区域暗色像素计数为 0，而 caption/status 正常。

### 7.2 修复

- 文件：`crates/winwebdav-app/src/win.rs`（实现作者 ui-dev 已不可用，由队长完成最小修复）。
- 新增私有辅助 `send_groupbox_to_bottom(hwnd)`：创建完全部控件后对两个 GROUPBOX 调用 `SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)`，仅调整 Z 序，不改尺寸、位置、文本、焦点或任何安全边界；未修改 core/CLI 逻辑或数据格式。
- 新增回归资产 `tests/e2e/gui_visibility_probe.py`：启动最终 exe（隔离临时 APPDATA），验证 31 个直接子窗口/32 个后代控件、16 个交互控件可见且位于客户区、两个 GROUPBOX 位于最底层、对每个交互控件中心真实 `WindowFromPoint` 命中自身或其子窗口、WM_CLOSE 正常退出、APPDATA 无写入。初始禁用的三个按钮仅在隔离探针进程内临时 EnableWindow 后测命中，不点击。

### 7.3 修复后复验结果

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` | exit 0，无告警 |
| `cargo test --workspace`（修复后复跑） | exit 0，**93 passed / 0 failed** |
| `scripts/build.ps1`（修复后重新构建） | exit 0；`dist/WinWebDAV.exe` = **1,850,783 字节**，SHA-256 `e55452d9e31a16d63dfec36e929379582512fd43c1dedaba2232745a10a236d2`，与 target/release 一致；CLI 未变（`84f64e92…`，1,687,548 字节） |
| `python -X utf8 tests/e2e/gui_visibility_probe.py` | **PASS**，exit 0：direct_children=31、descendant_controls=32、z_order_ok=True、16/16 命中测试通过、checks=59、failures=[]、临时 APPDATA 已清理；初始禁用按钮 1003/1004/1007 仅探针内临时启用做命中测试 |
| 修复后窗口截图 `docs/images/gui-after-fix.png`（886×661） | 截图捕获后逐区域像素检查：标题、刷新/断开所选/打开资源管理器、列表、配置下拉与新建/删除、配置名/地址/盘符/用户名/密码、记住密码、连接/保存配置、状态区全部出现渲染内容（各区域暗色像素均 > 0）；修复前对应内部区域均为 0 |
| 最终进程/临时状态 | 探针 WM_CLOSE 后进程退出、无残留 WinWebDAV 进程、隔离 APPDATA 无文件、无网络映射变化 |

**修复后界面截图**：

![修复后 WinWebDAV GUI](images/gui-after-fix.png)

> 说明：CUA 仍在 auto-review 阶段报 “pending PTC call disagrees with its logged action”，无法取得 CUA 截图；修复后截图由隔离探针在启动目标进程后获取其窗口区域，仅用于本次 GUI 视觉证据，不含凭据/其他用户窗口内容。之前的 AC-10（GUI 自动点击断开/打开资源管理器）等未验证项仍保持未验证；本次修复与复验不改变其状态。

## 8. 修订版：网络位置入口与容量实测

本节记录 2026-12-27 用户提出“在网络位置挂载 WebDAV，并在资源管理器显示真实网盘已用空间与总容量”后的实现、实测与未达成项。设计决策见 [ADR-0002](adr-0002-network-location-and-capacity.md)。

### 8.1 实现范围

- 后端挂载成功后，在 `%APPDATA%\Microsoft\Windows\Network Shortcuts` 创建 COM Shell Link `WinWebDAV (盘符字母).lnk`（重名追加 ` (2)`），目标为该映射盘符根 `W:\`，描述为 WinWebDAV 托管网络位置；不含凭据。
- 卸载先移除本应用命名的入口再断开；入口移除失败不改映射；断开失败时尽力恢复入口。新挂载的入口发布失败则回滚盘符映射并返回 `MOUNT_FAILED`。
- 仅删除严格匹配 `WinWebDAV (W)` / `WinWebDAV (W) (n)` 的 `.lnk`，不触碰用户其它快捷方式或其它盘符入口。删除遇共享冲突做最多 40×25ms 重试。
- `MountBackend` 新方法带默认空实现，仅 `WindowsBackend` 覆写；mock、冻结公共数据类型与 `mounts.json` 格式保持不变。

### 8.2 实测结果（队长，脱敏）

| 检查 | 结果 |
| --- | --- |
| 质量门禁（修订版） | `cargo fmt --all -- --check` exit 0；`cargo clippy --workspace --all-targets -- -D warnings` exit 0 无告警；`cargo test --workspace` exit 0，**96 passed / 0 failed**（core 新增 `windows::netloc::tests` 3 项，真实当前用户 COM 生成 .lnk） |
| release 构建 | `cargo build --release --workspace` exit 0；dist 与 target/release 哈希一致：GUI `69d14851…` 1,862,572 B；CLI `aa7a58a5…` 1,698,297 B |
| GUI 可见性回归（新二进制） | `python -X utf8 tests/e2e/gui_visibility_probe.py --exe target/release/WinWebDAV.exe` → **PASS，checks=59，failures=[]**（dist 与 target/release 哈希一致） |
| 真实挂载 + 入口生成 | 使用用户 GUI 已保存的 DPAPI 配置副本于隔离 `APPDATA`，新 CLI `mount --profile p_… --drive W:` exit 0 → `MOUNTED W: https://webdav.123pan.cn/webdav`；`list` → `W: managed \\webdav.123pan.cn@SSL\DavWWWRoot\webdav`；生成 `Microsoft/Windows/Network Shortcuts/WinWebDAV (W).lnk` 288 B；`mounts.json` 仍为原冻结 schema（仅 drive/remote_name） |
| Shell Link 目标 | PowerShell `WScript.Shell.CreateShortcut(...).TargetPath` 读取为 `W:\`；Description 为 `WinWebDAV 托管的 WebDAV 网络位置（盘符 W:）` |
| 资源管理器“网络位置”枚举 | 将本应用生成的 .lnk 临时复制到当前用户真实 Network Shortcuts（挂载激活期间），`Shell.Application.NameSpace(17)` 的“此电脑”枚举出现名称 `WinWebDAV (W)`、Type=`Shortcut`、IsLink=`True`、Path=`…\Network Shortcuts\WinWebDAV (W).lnk` 的项，ThisPC_Count 由 5 增至 6；随后探针在 finally 中删除临时复制文件，真实目录恢复为空 |
| 卸载与清理 | `unmount W:` → exit 0 `UNMOUNTED W:`；隔离状态仅剩 config/secrets/空 mounts；隔离 Network Shortcuts 中 .lnk 消失；系统 `Get-PSDrive`/CLI list 无 W:；再次 unmount → rc1 `NOT_CONNECTED`；临时 APPDATA 与脚本全部删除，真实 Network Shortcuts 保持为空 |
| 真实容量数据源（只读 PROPFIND，脱敏） | `propname` 仅返回 `creationdate/displayname/getlastmodified/href/resourcetype/supportedlock` 等，没有 quota 属性；显式请求 RFC 4331 `quota-available-bytes/quota-used-bytes/quota` 返回 207 但三个元素均为空；`OPTIONS` 200 `Allow: OPTIONS, LOCK, DELETE, PROPPATCH, COPY, MOVE, UNLOCK, PROPFIND` |
| Explorer 实际拿到的容量（同一真实挂载） | Shell 属性 `System.Capacity=214751506432`、`System.FreeSpace=38276825088`、`System.PercentFull=82`；Win32_LogicalDisk W: `DriveType=4 ProviderName=\\webdav.123pan.cn@SSL\DavWWWRoot\webdav Size=214751506432 FreeSpace=38276825088`；.NET DriveInfo W: `Type=Network TotalSize=214751506432 AvailableFreeSpace=38276825088` |
| 对照本地 C:（识破回退） | `Win32_LogicalDisk C: Size=214751506432` 与 W: 总量**逐字节相同**；C: 可用空间在随后查询为 38276145152，与 W: 先前 38276825088 同步变动（约 664 KiB 差异来自系统盘正常活动）；W: 容量数字不来自 123pan，而是 Windows/WebClient 在无配额时的本地系统盘回退 |

### 8.3 容量结论（未达成的部分）

- **网络位置入口：已实现并实测**。资源管理器“此电脑”枚举能看到 `WinWebDAV (W)` 快捷方式，指向已挂载的 WebDAV 盘符根。
- **真实网盘已用空间/总容量：未实现，不能声称达成**。123pan WebDAV 服务不返回配额，Windows Explorer/Shell/DriveInfo 对 W: 显示的 200 GiB 总量、约 35.65 GiB 可用其实是本地 C: 的回退值；若把它称为“真实网盘容量”会误导用户。
- 可能的后续方向（本次未实施）：接入网盘官方账号配额 API（需要额外授权、接口与隐私评估，且非 WebDAV 标准）；或改用能稳定提供 RFC 4331 配额的 WebDAV 服务并实测 Explorer 是否显示真实值；或开发自定义 Shell 命名空间扩展/文件系统驱动以接管容量展示（工作量和安装要求显著高于当前免驱动方案）。
- 本次没有修改系统策略、没有用虚假/估算数字覆盖 Explorer 容量，也没有尝试登录 123pan 非 WebDAV 的私有接口。

### 8.4 修订后清理与交付状态

- 真实用户 `%APPDATA%\WinWebDAV` 保存的配置/密文未被写入或删除；集成测试仅使用其 DPAPI 密文副本到隔离 APPDATA，测试后副本已删除，没有导出明文密码。
- 真实 `%APPDATA%\Microsoft\Windows\Network Shortcuts` 保持空；系统无 W:/X:/Y:/Z: 映射；最终 `dist/` 仅含修订版 `WinWebDAV.exe` 与 `winwebdav-cli.exe`。
- 用户此前打开的旧 GUI 进程（PID 34660，运行的是旧版二进制）在替换 dist 时未被终止；其旧文件被移到 target 下，新的 dist/WinWebDAV.exe 为修订版。用户重新启动即可使用新功能。
- 交付树真实账号/密码扫描 0 命中；未创建提交、分支或推送。

