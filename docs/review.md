# WinWebDAV v1 最终评审报告

| 项目 | 内容 |
| --- | --- |
| 评审编号 | REV-WINWEBDAV-V1 |
| 评审日期 | 2026-12-27（Asia/Shanghai） |
| 评审执行 | 队长（captain）代为完成最终复核 |
| 评审对象 | 最终源码 `crates/winwebdav-{core,cli,app}`、`dist/WinWebDAV.exe`、`dist/winwebdav-cli.exe`、README 与验证报告 |
| 基线文档 | [requirements.md](requirements.md)、[adr-0001-mount-architecture.md](adr-0001-mount-architecture.md)、[adr-0002-network-location-and-capacity.md](adr-0002-network-location-and-capacity.md)、[verification.md](verification.md)、[README.md](../README.md) |
| 结论 | **最终修订版（网络位置入口 + GUI 修复）PASS（实现范围内）；真实云盘容量显示未达成。** 最终产物 `dist/WinWebDAV.exe` = `69d14851…`、`dist/winwebdav-cli.exe` = `aa7a58a5…`；F-07 已关闭；已新增并实测资源管理器“网络位置”入口；123pan WebDAV 不提供配额导致 Explorer 回退本地 C: 容量，不能声称显示真实网盘容量（F-08）。详见第 8 节。

## 1. 评审独立性与范围说明

- 初始产品实现由 core-dev（core/cli）与 ui-dev（原生 Win32 app）完成。**发布后 GUI 复查发现分组框遮挡控件的阻断缺陷，由队长对 `crates/winwebdav-app/src/win.rs` 做了最小 Z 序修复（见第 7 节）；因此本修订版包含对队长本人修复的验证，不再是完全独立于修复者的审计，此限制必须披露。**
- 计划中的独立 reviewer 成员连续两次在评审启动时遭遇上游模型 429 限流（attempt 1/2 均失败），未产出任何评审意见；为完成用户目标，队长按用户“继续”的明确要求接管 t8 并执行最终复核。因此本报告是**最终审计**，不是完全独立于交付流程的第三方评审；这一限制已如实披露。
- 本报告只认可实际运行或成员脱敏报告且有产物支撑的结论；未把构建成功、单元测试或 GUI 冒烟冒充真实挂载证据。

## 2. 复跑的质量门禁与产物核对

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0，无告警 |
| `cargo test --workspace` | **最终修订版 exit 0，96 passed / 0 failed**（app 21、cli 17、core 58；含新增 3 项真实 COM Shell Link 入口测试）。此前 GUI 修复版为 93 passed，见第 7 节历史记录 |
| `cargo build --release --workspace`（最终修订版） | exit 0；新旧 dist 产物已替换并与 target/release 哈希一致（运行时旧进程未终止） |
| `dist/WinWebDAV.exe`（最终产物） | **1,862,572 B；SHA-256 `69d148514f130c4cccca0a06d4afe4cbec3b9697a50c5133f8f7615b90507a4e`**；与 target/release 一致。历史：首版 `3fa6ca5b…` → GUI 修复版 `e55452d9…` → 本修订版 |
| `dist/winwebdav-cli.exe`（最终产物） | **1,698,297 B；SHA-256 `aa7a58a5deda3b3808d3ec42c98f7eeea93e99ab02bdbd2500fb48816d42ab29`**；与 target/release 一致（历史 `84f64e92…`） |
| 本地 HTTPS 夹具默认回归（队长复跑） | `PASS=48 FAIL=0 BLOCKED=0 SKIPPED=3 cleanup_ok=True`，exit 0 |
| PE 与导入表（core-dev 复核报告） | WinWebDAV 为 PE32+ x64、subsystem=2（GUI）、仅导入 Windows 系统 DLL；CLI 为控制台子系统 |

真实环境主路径证据（verifier t6 attempt 3 脱敏报告，队长核对并纳入验证报告）：授权 123pan HTTPS 服务经 `--password-env` 挂载为 `W:` managed；系统/CLI 枚举为网络盘；在专属临时目录完成列目录、上传、读回、嵌套目录、覆盖、重命名、复制、删除且 SHA-256 一致；GUI 只读探针显示 `W:` 为本应用托管；CLI `unmount W:` 后映射消失、托管记录清空、再次卸载 `NOT_CONNECTED`。验证结束时系统仅 C/D/E，`net use` 为空，无夹具/WinWebDAV 进程、无临时目录或真实 APPDATA 状态。

## 3. 需求覆盖矩阵（摘要）

逐条 AC-01..AC-26 的完整证据与未验证边界见 [verification.md](verification.md) 第 4 节。汇总为 **16 通过、9 部分通过、1 未验证**：

- **通过**：构建/交付物与离线运行、真实 HTTPS 挂载与系统可见、盘文件操作矩阵、GUI 防重复与响应性、配置与凭据模型、URL 校验、HTTP 门禁、归属保护与卸载、配置容错、错误模型、日志与证据脱敏、托管归属持久化、清理与不变量等。
- **部分通过**：AC-03（无截图/像素级外观与运行期多显示器 DPI）、AC-05（未在本地自签夹具上经真实 WebClient，因根证书受确认弹窗阻塞；真实服务已用 env 来源挂载）、AC-06（stdin 真实挂载未执行，语义有契约测试）、AC-08（GUI 未自动点击完成连接；真实托管由 CLI 建立后 GUI 显示）、AC-09（未在 GUI 实际选择外部盘点击刷新/断开，CLI 原生 X: 已实测）、AC-15（错误密码仅 mock/单元，未对真实账号试错）、AC-16（真实自动选择未执行，避免占用 Z:）、AC-17（WebClient 不可用停启与恢复重试仅 mock）、AC-25（真实挂载用 `--password-env`，`--profile` DPAPI 来源仅核心/CLI 测试）。
- **未验证**：AC-10 GUI 在真实托管映射上点击“断开所选”和“在资源管理器中打开”及打开后的资源管理器窗口；CLI 断开与 Shell 代码路径已审阅且有单测支撑。

核心用户目标（Rust 应用打包为 exe、挂载 WebDAV 网络驱动器、在 Windows 文件资源管理器/系统网络驱动器枚举中显示、读写与安全卸载）有实测证据，**不因上述组合缺口而否定核心交付**；但这些缺口必须在 README 与验证报告中保持显式，不得改写为全部通过。

## 4. 代码与安全审阅

已审阅重点路径：`WindowsBackend`/`windows::wnet`、`dpapi`、`fsutil` 原子写、`state` 配置与托管记录、`service` 挂载/卸载/配置方法、CLI 参数与密码来源、GUI 后台线程与 FFI 边界、README/验证报告一致性。

### 4.1 通过的安全属性

- **最小权限与系统边界**：仅经 `mpr.dll` 的 `WNetAddConnection2W` / `WNetCancelConnection2W` / `WNetGetConnectionW`；连接标志 `CONNECT_TEMPORARY`，不写持久连接，不带交互/提示标志；取消连接 `fForce=0`，不强制断开占用。未修改注册表、服务、HKLM 或安装驱动。
- **归属保护**：只卸载 `mounts.json` 中登记且 `remote_matches` 确认仍连接的映射；无记录、非规范记录或远程不匹配返回 `NOT_MANAGED` 且不调用 disconnect；外部映射对后端只读。真实原生 X: 已实测（文档 verification）。
- **凭据处理**：`SecretString`/`SecretWide` 私有字段、Debug 脱敏、Drop volatile 清零尽力而为；密码不入 argv（`--password-stdin`/`--password-env`/DPAPI Saved）；CLI 未知选项不回显后续值；真实挂载用环境变量来源；`crates/`、README、docs、tests 未命中真实账号或密码。
- **DPAPI**：`CryptProtectData`/`CryptUnprotectData` 仅当前用户范围、`CRYPTPROTECT_UI_FORBIDDEN`、无 LOCAL_MACHINE；解密后立即复制到 SecretString 并清零原生缓冲区/临时明文；有当前用户真实 DPAPI 往返与篡改密文拒绝单测。
- **FFI 与错误处理**：`unsafe` 集中在私有 Windows 模块、GUI FFI 封装及经注释的 UI 入口；生产路径未发现 `unwrap`/`expect`/`panic!`（命中位于 `#[cfg(test)]` 模块或测试文件）；工作线程与窗口过程用 `catch_unwind` 兜底；结构化中文错误且保留 Win32 码。
- **状态文件**：JSON schema_version 校验、损坏返回 `ConfigCorrupt` 不重写；同目录独占临时文件+flush+sync+`MoveFileExW(REPLACE_EXISTING|WRITE_THROUGH)` 原子替换；凭据文件仅按已校验 profile id 定位。
- **依赖与发布**：纯 Rust + `windows-sys` 0.59、`serde`/`serde_json`；release exe 仅依赖系统 DLL；未引入额外运行时、驱动或服务。

### 4.2 问题与建议（含已关闭阻断项）

| 编号 | 级别 | 位置 | 问题 | 要求/建议 |
| --- | --- | --- | --- | --- |
| F-01 | 低 | `crates/winwebdav-app/src/app.rs:681` | “打开资源管理器”前置校验直接调用 `GetDriveTypeW`（Win32 文件系统查询），严格按 ADR §10.1 白名单字面它可以被视为超出“仅 core API + Win32 UI/Shell”范围 | 只读查询，无安全影响；接受为实现细节并在后续 ADR 修订明确允许，或移入 core 辅助查询。不阻断发布 |
| F-02 | 流程/中（已关闭） | `.agent-teams/win-webdav-team/`（非交付物，已 gitignore） | 队长为转交真实测试凭据发送的 AgentTeams 消息曾持久化在本地团队状态/邮箱中；属于交付流程副本，不在产品源码/测试/文档 | 已结束并删除团队运行状态整个 `.agent-teams/` 目录；工作区真实凭据扫描 0 命中、不进入提交/压缩包。仍建议用户轮换曾在对话/团队消息中出现的测试密码 |
| F-03 | 低 | GUI“断开所选”“打开资源管理器”、HTTP 确认“是” | 未在真实托管/外部映射上自动点击验证，AC-10 未验证、部分 AC 为部分通过 | 保留 README/验证报告中的未验证声明；建议用户手动点一次确认，后续补 UIA/CUA 自动化。不阻断核心功能 |
| F-04 | 低（部分改善） | `crates/winwebdav-app/src/**` | 未嵌入 Common Controls v6 清单，使用系统默认经典控件主题；发布后已获得修复后真实窗口截图 `docs/images/gui-after-fix.png` 与逐区域像素内容检查，但未做逐像素文本截断/高 DPI 实际截图 | 后续可加 manifest/多 DPI 截图；不影响功能与安全 |
| F-05 | 低 | `src/secret.rs`、`windows/mod.rs`、`windows/dpapi.rs` | 密码内存清零为尽力而为（volatile 写），无法防御调试器/崩溃转储/交换页等本机高权限攻击 | 已在文档安全说明中限制承诺范围；高敏感环境应结合系统凭据保护与终端安全策略 |
| F-06 | 建议 | `crates/winwebdav-app/src/jobs.rs:157-160` | 关闭时工作线程先检查 `alive` 再 `PostMessageW(hwnd_addr)`，理论上存在窗口销毁后句柄被复用的极小竞态；最坏是向新窗口投递无数据 `WM_APP` 通知，不访问已释放内存 | 可接受；后续可改用线程安全通道或登记窗口销毁同步。非阻断 |
| F-07 | **阻断（已修复并复验关闭）** | `crates/winwebdav-app/src/win.rs` `create_controls` | **发布后用户截图与队长复查证实首版 GUI 只有分组框和状态文字可见，列表、输入框、下拉框、按钮、复选框全被先创建的 `BS_GROUPBOX` 覆盖（Z 序错误）。** 早期 UIA/句柄冒烟只查存在/样式/矩形，未做命中测试与像素检查，误判 GUI 可用。此为影响核心交互的发布阻断缺陷 | 已由队长将两个分组框 `SetWindowPos(..., HWND_BOTTOM, ..., SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE)` 移至同级 Z 序底部；新增 `tests/e2e/gui_visibility_probe.py`（16/16 真实命中、Z 序、退出、清理 PASS，checks=59），修复后截图各控件区域均有渲染内容；`fmt`/`clippy`/`test`（93 passed）/release 重建通过，新哈希 `e55452d9…`。详见 `docs/verification.md` 第 7 节 |

## 5. 文档与证据一致性

- README（修订后 53,842 B）覆盖简介、系统要求、dist 产物、GUI 使用、CLI、源码构建（含用户级 GNU 工具链与 rsproxy 镜像）、安全、限制/排障、验证状态、目录与许可证；明确区分“已实现”与“已端到端验证”，没有把 AC-10 等缺口写成通过；已写入 F-07 缺陷、修复与最终哈希/截图。
- README/验证报告中的真实服务证据仅保留 URL 级别与服务/盘符/大小/哈希/退出码，不含账号、密码、其他文件列表或授权头。
- 验证报告由 verifier 成果与队长补测组成，已注明 verifier 429 中断与队长接管；数据与本报告复跑结果一致。
- `LICENSE` 的既存换行差异（21/21）未被任何团队成员修改；未创建提交、分支或推送。

## 6. 发布结论

**修订后 PASS**：初版评审错误地将 GUI 判为无阻断缺陷，原因是未做真实命中与像素检查；发布后 GUI 复查发现的 F-07 阻断缺陷已经修复、重新构建并通过真实命中测试、截图检查、93 项测试与质量门禁，F-02 凭据副本已清理。当前不存在已知未关闭的阻断/主要产品缺陷。仍保留的未验证/部分验证项（AC-10、AC-03 的 Shift+Tab/运行期多显示器 DPI/逐像素截断等）与 F-01、F-03..F-06 低级别/建议项已记录，不阻断核心交付；建议轮换测试账号密码并由用户手动体验一次 GUI 断开/打开资源管理器。

撤销条件：若交付前发现产品源码/脚本/文档/测试包含真实凭据、`.agent-teams` 被打包或提交、或最终 dist 哈希与上表当前值（`69d14851…` / `aa7a58a5…`）不符，则本结论失效并需重新复核。

> 上述第 6 节结论针对 GUI 修复阶段产物 `e55452d9…`；随后用户新增功能要求，评审以第 8 节为最终状态。

## 7. 发布后 GUI 复查与评审修订记录

- 触发：用户提供首版运行截图，显示界面只有分组框与状态文字。
- 复核：队长实时枚举首版进程 32 个后代控件均存在且 IsWindowVisible=True，但 Z 序中两个 GROUPBOX 排在内部控件之前，WindowFromPoint 命中分组框；截图各内部区域暗色像素为 0，确认这是发布阻断缺陷（F-07）。
- 修复：队长只修改 `crates/winwebdav-app/src/win.rs`（新增 `send_groupbox_to_bottom` 并在控件创建完成后调用），未改业务逻辑/数据/安全边界。
- 复验：`gui_visibility_probe.py` PASS（31 直接子窗口、32 后代控件、z_order_ok=True、16/16 命中、checks=59、failures=[]、临时 APPDATA 无写入）；修复后截图 886×661 各控件区域均有渲染内容；`cargo fmt`、`clippy -D warnings`、`cargo test --workspace`（93 passed）与 `scripts/build.ps1` 全部 exit 0。
- 新产物：`dist/WinWebDAV.exe` 1,850,783 B，SHA-256 `e55452d9e31a16d63dfec36e929379582512fd43c1dedaba2232745a10a236d2`；CLI 未变。
- 限制：仍无 CUA 自动点击完成 GUI 连接/断开/打开资源管理器的端到端证据；未进行逐像素文本截断、高 DPI 实际截图、Shift+Tab。对修复后的功能冒烟只重跑了可见性探针与自动化测试，未重跑 ui-dev 的完整交互序列。

## 8. 网络位置入口与容量要求修订评审（最终状态）

### 8.1 变更范围

- 新增 `crates/winwebdav-core/src/windows/netloc.rs`：以当前用户 `%APPDATA%\Microsoft\Windows\Network Shortcuts` 为根，用进程内 COM `IShellLinkW` + `IPersistFile` 创建/移除 Shell Link；目标为映射盘符根 `<盘符>:\`，描述含盘符但不含 URL/账号/密码/令牌；对共享冲突做 40×25ms 有界重试。
- `backend.rs`：`MountBackend` 增加带默认空实现的 `publish_network_location` / `remove_network_location`，仅 `WindowsBackend` 覆写；mock 和公共数据类型不变。
- `service.rs`：mount 成功连接后发布入口，入口失败则断开回滚；写 mounts 记录失败时同时移除入口并断开。unmount 先移除入口再断开，断开失败时恢复入口并保留记录；无连接分支清理孤儿入口。
- `crates/winwebdav-app/src/messages.rs`：连接成功状态追加“已在资源管理器‘网络位置’中创建入口：WinWebDAV (盘符)”提示；其他业务逻辑未改。
- `Cargo.toml`：为已有 `windows-sys 0.59.0` 增加 `Win32_System_Com` 特性；未引入新 crate 或第三方运行时。新增/更新文档 `docs/adr-0002-network-location-and-capacity.md`、README、验证报告。

### 8.2 质量门禁与运行时证据

- 队长复跑：`cargo fmt --all -- --check` exit 0；`cargo clippy --workspace --all-targets -- -D warnings` exit 0；`cargo test --workspace` exit 0，**96 passed / 0 failed**（core 新增 3 项真实 COM 测试覆盖 .lnk 文件头、重名递增、仅清理目标盘符、保留用户其它快捷方式、缺失目录幂等）；`cargo build --release --workspace` exit 0；`gui_visibility_probe.py --exe target/release/WinWebDAV.exe` PASS（checks=59）。
- 真实挂载集成（队长）：复制用户已保存 DPAPI 配置到隔离 `APPDATA`，用最终 CLI `mount --profile <id> --drive W:` 成功挂载授权 123pan，生成 288 B 的 `WinWebDAV (W).lnk`，目标 `W:\`；将该文件临时复制到真实 Network Shortcuts 后，`Shell.Application.NameSpace(17)` 枚举到 `WinWebDAV (W)`（Type=Shortcut, IsLink=True）；`unmount W:` 后 .lnk 与映射均消失、mounts.json 为空、二次卸载 `NOT_CONNECTED`；真实 Network Shortcuts 恢复为空、临时 APPDATA 删除，未读取/导出明文密码。
- 最终 dist 哈希：GUI `69d148514f130c4cccca0a06d4afe4cbec3b9697a50c5133f8f7615b90507a4e`（1,862,572 B）；CLI `aa7a58a5deda3b3808d3ec42c98f7eeea93e99ab02bdbd2500fb48816d42ab29`（1,698,297 B）；与 target/release 一致。

### 8.3 新增问题与结论

| 编号 | 级别/状态 | 说明与处置 |
| --- | --- | --- |
| F-08 | 高（需求未满足，外部服务限制） | **资源管理器无法显示 123pan 真实网盘已用/总容量。** 实测服务 PROPFIND propname 无配额属性，显式 RFC4331 请求返回空元素；挂载 W: 后 Explorer/Shell/WMI/DriveInfo 虽显示 200 GiB 总量、约 35.65 GiB 可用、约 82% 占用，但总量与本地 C: 逐字节相同且可用空间随 C: 变动，实为 WebClient 无配额时回退本地系统盘。WinWebDAV 未伪造或把回退值标为真实云容量。需服务端配额或官方账号 API/自定义 Shell 扩展才能进一步实现；不阻断已交付的挂载与网络位置入口，但不能宣称容量要求已满足。 |
| F-09 | 说明（低） | 新增的“网络位置”入口是指向已映射盘符根的快捷方式，不是脱离盘符的独立 UNC/驱动挂载；实际数据访问仍由 WNet 盘符提供。若用户要求完全不占用盘符，需要改用 deviceless WebClient/自定义命名空间，工作量与风险更高，本次未做。 |
| F-10 | 低（已缓解） | 应用崩溃或用户手工删除映射后可能残留 `WinWebDAV (盘符).lnk`；正常卸载、再次挂载同盘符或对空闲盘符卸载会清理/替换；真实测试已确认正常生命周期无残留。 |
| F-11 | 低（已关闭） | COM 原始 vtable 调用为 unsafe，已核对 IShellLinkW/IPersistFile 方法序号、成对 Release、RAII CoUninitialize；3 项真实 COM 测试与真实挂载集成均通过。长期维护建议改用官方 windows crate 的接口封装并保持回归测试。 |

**修订后最终结论**：对“WebDAV 盘符挂载、GUI 完整可见、资源管理器网络位置入口、安全卸载”范围评为 **PASS**；对“在资源管理器显示真实网盘已用空间与总容量”评为 **未达成（F-08，受 123pan WebDAV 配额缺失与 Windows 回退本地盘限制）**。任何把本地 C: 容量数字宣传为 123pan 真实容量的表述都不被本评审认可。
