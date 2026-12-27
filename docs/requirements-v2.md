# WinWebDAV v2 需求与验收标准（增量）

| 项目 | 内容 |
| --- | --- |
| 文档编号 | REQ-WINWEBDAV-V2 |
| 版本 / 状态 | 1.0 / 已冻结（v2 实现、独立验证与评审的增量验收基线） |
| 冻结日期 | 2026-12-27 |
| 关联决策 | [ADR-0003：WinWebDAV v2 契约](adr-0003-winfsp-v2.md)（本文的“必须”项与 ADR 配套；冲突处以 ADR 最新修订为准并同步本文） |
| 历史基线 | [requirements.md](requirements.md)（REQ-WINWEBDAV-V1，冻结不改）、[ADR-0001](adr-0001-mount-architecture.md)、[ADR-0002](adr-0002-network-location-and-capacity.md)、[test-plan.md](test-plan.md)、[verification.md](verification.md)、[review.md](review.md) |
| 适用交付 | WinWebDAV v2：应用内 WinFsp 默认虚拟盘 + WebClient 兼容回退、2A 容量、原生 Win32 托盘/关闭弹窗/自启与 5C、随附官方 WinFsp MSI 的安装程序、MSVC 构建、文档与独立验证 |
| 变更规则 | 本文为增量需求，**不修改旧文档的冻结结论**；v1 的 M/FR/NFR/AC 编号不复用、不改写。v2 新增项确需变更时按 ADR-0003 修订流程同步本文、ADR 与测试。实现者不得把未实际验证的项写成通过 |

> 本文只定义“必须满足什么、如何判定”。实际 PASS/FAIL/未验证/阻塞状态与证据由 verifier 写入 <code>docs/verification-v2.md</code>，最终发布结论由独立评审（t11）给出；本文件不宣称任何项已通过。

## 1. 目的、解释规则与 v1 关系

1. **增量适用**：v1 的 FR-01–FR-18、NFR-01–NFR-08、AC-01–AC-26 在其适用范围内（尤其 WebClient 回退模式、URL/凭据/HTTP/DPAPI/配置/日志脱敏/旧错误码/外部映射保护/旧测试）继续有效；本文只新增/收紧 v2 特有行为。两者冲突时按 ADR-0003 §2.2：仅在列出的决策点由 v2 覆盖 v1 历史结论。
2. **旧文档只读**：<code>docs/adr-0001-*.md</code>、<code>docs/adr-0002-*.md</code>、<code>docs/requirements.md</code>、<code>docs/test-plan.md</code>、<code>docs/verification.md</code>、<code>docs/review.md</code>、<code>README.md</code> 的 v1 结论不经本任务改写；v2 README 更新由 t10 负责并保留历史指引。
3. **验证层次记号**：
   - **L0**：离线自动化（<code>cargo test --workspace</code> 内单测/集成/mock；不依赖外网、不改真实映射/真实用户 APPDATA/HKCU Run；临时目录隔离）。
   - **L1**：本地受控环境（本地 HTTPS WebDAV 夹具、受控配额响应、Win32 消息/UI 探针、隔离 APPDATA 与临时注册表值还原、真实 WinFsp 挂载到专用非 Z 空闲盘符并清理）。
   - **L2**：授权真实 123pan 服务脱敏验证（仅运行时注入凭据、唯一随机临时目录、小规模操作、结束清理；禁止泄露账号/密码/其他文件名）。
   - **STATIC**：源码/产物/哈希/清单/文档审查；**MANUAL**：需要人工或管理员、自动化探针不可用时的可复现手动步骤。
4. **状态诚实规则**：每条 AC 只能记 PASS（实际运行且证据满足）、FAIL（实际运行未满足）、未验证（无法执行且未观察到失败）、阻塞（外部条件使必要步骤无法进行，记录最高已完成步骤）。PASS 不得由其他层替代（例如不能用 mock 结果替代真实 123pan 的 L2；不能用解析单测替代默认 WinFsp 真实挂载）。

## 2. 目标与范围

### 2.1 v2 用户可观察目标

| 编号 | 目标 |
| --- | --- |
| G-V2-01 | 用户安装后无需管理员运行应用；默认即可在应用进程内把 WebDAV 挂载为 Windows 本地卷盘符，在资源管理器与普通 Win32 程序读写文件；不依赖 WebClient 数据面或其中约 50MB 限制（以引擎实测能力为限） |
| G-V2-02 | WinFsp 不可用/版本不符时不静默退化：给出明确中文错误与安装/显式回退指引；用户可显式选择 WebClient 兼容模式继续用 v1 行为 |
| G-V2-03 | 容量如实：服务端 RFC 4331 同时提供有效 used/available 时显示真实总计/已用/可用；123pan 空配额显示“容量未知（服务端未提供配额）”，绝不显示 C: 回退数或伪造值；清楚告知 Explorer 可能无容量条/0 字节的限制 |
| G-V2-04 | 原生 Win32 托盘常驻；主窗口关闭可最小化到托盘、直接关闭或取消，可记住并恢复每次询问；不崩溃/不丢图标/不阻塞 |
| G-V2-05 | 用户可在界面开启/关闭登录自启（仅 HKCU Run，默认关）；以 <code>--minimized-to-tray</code> 登录启动时仅对上次仍挂载且保存了 DPAPI 密码的配置按记录模式自动重挂，失败非阻塞提示；绝不自动挂未保存密码/未选择/明文 HTTP 配置 |
| G-V2-06 | 应用安全退出时卸载本实例子盘符，失败如实报告不假成功；旧数据/旧映射/旧测试不受破坏 |
| G-V2-07 | 安装程序随附未修改官方 WinFsp 2.2 MSI、GPLv3+FLOSS 许可原文与完整第三方声明；安装/升级/卸载/快捷方式行为明确；卸载默认保留用户数据、不自动卸载共享 WinFsp |
| G-V2-08 | 验证与文档结论诚实、脱敏、可复核；未验证/部分通过不写成支持 |

### 2.2 术语

| 术语 | 含义 |
| --- | --- |
| WinFsp 模式 / 应用内虚拟盘 | 本应用进程内 <code>winwebdav-fs</code> 经已安装官方 WinFsp 2.2 创建并托管本地卷盘符；随进程存活 |
| WebClient 模式 / 兼容回退 | v1 的 Windows WebClient/WNet 网络驱动器映射；v2 仅显式选择 |
| 自有虚拟盘 | 由当前 <code>VirtualDiskManager</code> 表内创建且状态 Mounted（或 Failed 待回收）的盘符；其他进程/软件的盘不是自有 |
| 本实例 ledger | core 服务实例内存中记录由该实例成功挂载且尚未卸载的盘符（WinFsp 与 WebClient） |
| 2A / 容量三态 | 第 6 节策略：Known(total/free/used) / Unknown；WebClientMode 为展示性未知 |
| ui.json / auto_remount | GUI 独占设置文件与其中“上次仍挂载、期望登录恢复”的 {profile_id, mode} 意图列表 |
| 显式退出 | 用户通过“直接关闭”或托盘“退出”完成的安全退出；成功后卸载本实例盘符并清空 auto_remount |
| 5C | 仅以 <code>--minimized-to-tray</code> 启动 GUI 时按 ui.json auto_remount 自动重挂合格配置 |
| 6B/7B/8A | 团队分工中的安装包方案（7B）等代号；以 ADR-0003 具体条款为准 |

## 3. 功能需求（FR-V2）

### 3.1 挂载模式与双栈

- **FR-V2-01 模式枚举与默认**：核心公共枚举为 <code>MountMode::{WinFsp, WebClient}</code>，默认/缺省 <code>WinFsp</code>；稳定字符串仅 <code>"winfsp"</code>/<code>"webclient"</code>（小写精确）。不存在 auto/混合模式。GUI 默认取自 <code>ui.json.default_mount_mode</code>（缺失默认 winfsp）；CLI <code>mount</code> 缺省 winfsp；5C 每项按自身记录的 mode。config.json 不新增 mode 字段。
- **FR-V2-02 不静默切换**：WinFsp 模式失败/不可用只返回 WinFsp 错误，绝不调用 WNet/mounts.json；WebClient 模式失败只返回 WebClient 错误，绝不调用 fs。新增 <code>ErrorCode::WinFspUnavailable</code>（<code>WINFS_UNAVAILABLE</code>）；消息须包含原因以及“安装 WinFsp 2.2 后重试 / 显式选择 WebClient 兼容模式”的指引。GUI 不自动改选择或重试另一模式；CLI 不换模式。
- **FR-V2-03 WinFsp 2.2 加载约束**：产品 EXE 必须延迟/动态加载 <code>winfsp-x64.dll</code>（MSVC 下 winfsp-rs <code>winfsp_link_delayload()</code> 或等价），未安装 WinFsp 时仍可启动到 GUI/CLI；运行时只用官方安装的 2.2.x DLL/驱动，拒绝 2.1.x；不得发布 vendor/winfsp-sys 内的 2.1 DLL。探测 <code>winfsp_availability()</code> 返回 Available{version 以 2.2 开头} 或 Unavailable{NotInstalled|UnsupportedVersion|LoadFailed}；只读无挂载副作用。
- **FR-V2-04 两种数据面**：WinFsp 模式由应用内引擎走 HTTPS（默认）/显式允许的 HTTP，不依赖 WebClient 服务或 mounts.json/网络位置快捷方式；WebClient 模式完整复用 v1 行为（WNet、mounts.json、网络位置快捷方式、失败回滚）。v2 不强制 WebClient 模式下读配额。
- **FR-V2-05 GUI 模式选择与可用性展示**：主窗口提供“挂载方式”选择，显示 <code>应用内虚拟盘（WinFsp）</code>/<code>WebClient 兼容模式</code>；切换默认模式尽力保存到 ui.json；启动/刷新可显示 WinFsp 可用版本或不可用原因；选择 WinFsp 且不可用时连接给出 FR-V2-02 指引；HTTP 仍须用户明确确认风险（两种模式一致）。

### 3.2 winwebdav-fs 虚拟盘与归属

- **FR-V2-06 fs 公共 API**：<code>winwebdav-fs</code> 根导出并实现 ADR-0003 §5 的 <code>VirtualDiskManager::{new,mount,unmount,list,status,refresh_capacity,unmount_all}</code>、<code>DiskDrive</code>、<code>VirtualDiskOptions</code>、<code>VirtualDiskInfo</code>、<code>VirtualDiskState::{Mounted,Failed}</code>、<code>VirtualUnmountOutcome</code>、<code>FsError/FsErrorKind/FsResult</code>、<code>WinFspAvailability/WinFspUnavailableReason/winfsp_availability</code>、<code>CapacityReport/CapacityUnknownReason</code>；<code>VirtualDiskManager</code> 为 Send+Sync，可跨线程；<code>Drop</code> 尽力清理不 panic。
- **FR-V2-07 盘符选择与占用**：只接受 D:–Z:（去首尾 ASCII 空白、可选一个冒号、大小写规范化大写）；A/B/C 永不挂载。自动模式 Z→D 取第一个未被任何 OS 逻辑驱动器/卷/网络映射/其他 WinFsp 卷及自身表项占用的候选；显式占用返回 <code>DriveInUse</code>；自动无空闲返回 <code>NoFreeDriveLetter</code>；并发抢同一盘符只能一个成功；绝不覆盖/接管/断开外部映射或外部卷。
- **FR-V2-08 只卸自有且存活**：<code>unmount</code> 仅在表内条目的归属模式为 Mounted（停止本主机并等待线程退出）或 Failed（只回收表项，不调用 WinFsp 停止）时成功；表外/外部卷返回 <code>NotManaged</code> 且不调用停止/卸载；盘符不存在返回 <code>NotConnected</code>；停止失败 <code>UnmountFailed</code> 且保留表项可重试。绝不对表外盘符“清理性”停止。
- **FR-V2-09 mount 预检与失败清理**：mount 先校验可用性/输入/HTTP 门禁，再对目标根 PROPFIND 预检认证与容量；401/403→AuthenticationFailed，网络/TLS/超时→NetworkError，其它协议/解析失败→MountFailed，明文未允许→InsecureHttpNotAllowed（不联网）；任何失败不留盘符/线程/表项/状态文件。凭据只在内存，不进 Debug/日志/错误/持久化。
- **FR-V2-10 读写文件系统能力**：最终 v2 虚拟盘至少支持 t4 范围：目录枚举/文件读（按需 GET/Range）、新建/覆盖写（PUT）、flush/close、回读、set_file_size/truncate、mkdir(MKCOL)、删除文件/空目录、rename/move(MOVE)、必要的属性/时间/安全描述符最小实现；未支持操作返回合适 NTSTATUS，写失败不报成功；回调不 panic 越过 FFI、线程安全、有关闭释放；大文件/缓冲限制如实记录。
- **FR-V2-11 主机故障可观察**：自有虚拟盘主机异常退出后列表/状态反映 <code>Failed</code>，不再报 Mounted；后续 unmount 只回收表项；GUI/CLI 安全退出/操作不得卡死。
- **FR-V2-12 开发入口 <code>winwebdav-vdisk</code>**：按 ADR-0003 §5.5 实现帮助/版本/前台常驻 mount（URL、--username、可选 --drive、--password-env 或 --password-stdin 二选一、--allow-http）；成功输出 MOUNTED/CAPACITY 行并常驻；Ctrl+C/Ctrl+Break/关闭控制台优雅卸载输出 UNMOUNTED 退出 0；失败按 ERROR<TAB>KIND<TAB>中文退出 1/用法 2；argv/stdout/stderr 不含密码；不要求跨进程 list/status/unmount；不进入安装包。

### 3.3 核心 v2 服务、CLI 与生命周期

- **FR-V2-13 core v2 公共 API**：根导出 ADR-0003 §7 的 <code>MountMode</code>、<code>MountRequestV2</code>、<code>MountOutcomeV2</code>、<code>UnmountOutcomeV2</code>、<code>DriveInfo</code>、<code>ShutdownFailure</code>、<code>ShutdownOutcome{is_clean}</code>，并在 <code>WinWebDavService</code> 增加 <code>mount_v2/unmount_v2/list_drives/shutdown</code>；重导出 <code>winfsp_availability/CapacityReport/CapacityUnknownReason/WinFspAvailability/WinFspUnavailableReason</code>。<code>ErrorCode</code> 仅追加 <code>WinFspUnavailable="WINFS_UNAVAILABLE"</code>；v1 类型/方法/21 个错误码/输出逐字保持。
- **FR-V2-14 mount_v2 语义**：校验顺序 URL 规范化→HTTP 门禁→用户名/密码（Saved 经 DPAPI 与身份校验）→模式分派；WinFsp 模式不调用 WNet/mounts.json/网络位置；WebClient 复用 v1；成功才入本实例 ledger；<code>MountOutcomeV2.mode==request.mode</code>；WebClient 容量 <code>Unknown{WebClientMode}</code>；http 成功 warnings 含 InsecureHttp 且 CLI stderr 警告一次。
- **FR-V2-15 unmount_v2 语义**：先查 fs 表内自有条目（Mounted/Failed，mode=WinFsp）→否则按 v1 WNet 归属判定处理托管映射（mode=WebClient，不匹配/外部→NOT_MANAGED 不调用 disconnect/移除快捷方式）；无 WNet 连接但盘符被任何本地卷（含其他进程 WinFsp）占用→NOT_MANAGED 不触碰；盘符不存在→NOT_CONNECTED 并按 v1 清理失效记录/孤儿快捷方式。不得停止/断开非本应用/表外对象。
- **FR-V2-16 list_drives 统一只读视图**：返回本实例存活自有 WinFsp 盘（managed=true, mode=WinFsp, remote_name=规范化 URL, capacity=刷新或保留旧快照）与当前所有 WNet 网络驱动器（mode=WebClient, managed 按 v1 记录+remote_matches, capacity=Unknown{WebClientMode}，外部映射照 v1 出现），按盘符升序；不把任意本地/外接盘列为自有；只读不修改 mounts.json；对自有盘尽力刷新容量失败不使列表失败；mounts.json 损坏等错误语义同 v1。
- **FR-V2-17 shutdown 安全退出**：只处理本实例自有虚拟盘（Mounted+Failed）与 ledger 内本实例 WebClient 托管映射；逐项尝试、单项失败不短路；成功进 unmounted，失败进 failed；已消失/不再属于本应用的 WebClient 记录安静移出 ledger 不计成功/失败；非本实例旧/CLI/其他进程映射不处理；不读写 ui.json/auto_remount、不删密码/配置；可重复调用；<code>is_clean()==failed.is_empty()</code>。
- **FR-V2-18 CLI mount --mode 与兼容**：语法见 ADR-0003 §10；<code>--mode</code> 仅 mount 接受、缺省 winfsp、非法/缺值/重复冲突为用法错误退出 2；<code>--mode webclient</code> 完整保持 v1 一次性/输出/退出后映射保留；<code>--mode winfsp</code> 校验顺序同 core（旧输入/配置错误保持旧码），成功 stdout 输出 <code>MOUNTED…</code>、<code>MODE\twinfsp</code>、<code>CAPACITY\t&lt;display_text&gt;</code> 后前台常驻；Ctrl+C/Ctrl+Break/关闭控制台第一次事件触发 shutdown，clean 时 stdout 追加 <code>UNMOUNTED…</code> 退出 0，失败 stderr <code>ERROR\tUNMOUNT_FAILED\t…</code> 退出 1；第二次/超时可立即终止；不读写 ui.json、不触发 5C。
- **FR-V2-19 CLI status/list/unmount**：<code>status</code> 只读退出 0，至少 <code>WINFS\t&lt;available|unavailable&gt;\t&lt;version|原因&gt;</code> 行及每个 list_drives 项 <code>DRIVE\t盘符\t模式\tmanaged|external\t&lt;display_text&gt;\t远程名</code> 行；不因 WinFsp 不可用而失败；错误退出 1 时 stdout 空；<code>list</code> 保持 v1 精确输出（仅 WNet，不跨进程显示虚拟盘）；<code>unmount</code> 对前台 CLI WinFsp 自有盘在另一进程返回 <code>NOT_MANAGED</code> 退出 1 且不停止它；无 --force；帮助文本覆盖新契约并保留旧示例/退出码说明。

### 3.4 2A 容量

- **FR-V2-20 RFC 4331 判定**：仅同一成功 propstat 同一 prop 下两项配额属性都存在、文本为合法非空 ASCII 十进制 u64、used+available 不溢出且 total&gt;0 时 Known{total_bytes,free_bytes=available,used_bytes=used}。空/缺失=NotProvided；仅一有效=Incomplete；非法/溢出/total==0=Invalid；全部 Unknown。不得用 0/占位大数/本机容量/旧值冒充。
- **FR-V2-21 容量文案**：<code>CapacityReport::display_text</code> 按 ADR-0003 §6.3 精确输出：Known <code>容量：总计 {total}，已用 {used}，可用 {free}</code>（IEC 二进制单位 B/KiB/MiB/GiB/TiB，非字节保留两位小数，顺序固定）；Unknown(非 WebClientMode) 恰为 <code>容量未知（服务端未提供配额）</code>；Unknown(WebClientMode) 恰为 <code>容量未知（WebClient 兼容模式不读取服务端配额）</code>。GUI 未知时同时说明 Explorer 可能无容量条/0 字节、不代表真实容量；不得展示 C: 回退数或 0 作为真实容量。
- **FR-V2-22 卷信息映射与刷新**：WinFsp <code>get_volume_info</code> Known→total=total_bytes/free=free_bytes；Unknown→total=0/free=0（不取本地盘/不伪造）；卷信息读取用内存快照不阻塞网络；mount 预检取初值，成功写/删/目录变更后尽力刷新，refresh_capacity 显式刷新，list_drives 对自有 Mounted 盘尽力刷新失败保留旧值；WebClient 条目不读取其 Explorer 容量统一 Unknown(WebClientMode)。

### 3.5 GUI 托盘、关闭弹窗、ui.json

- **FR-V2-23 托盘图标**：GUI 常驻任务栏通知区图标（Shell_NotifyIconW NIM_ADD/MODIFY/DELETE），处理 TaskbarCreated 恢复；提示含 WinWebDAV 不含凭据；双击/“显示主窗口”恢复并前置；右键原生菜单至少含显示主窗口、只读挂载状态（盘符/模式/容量真实文字，无挂载显示“未挂载任何盘符”）、恢复“关闭时每次询问”的设置入口、退出；退出/安全退出完成后 NIM_DELETE；NIM_ADD 失败不崩溃，隐藏启动无法显示图标时回退显示主窗口提示。
- **FR-V2-24 关闭弹窗与记忆**：WM_CLOSE 按 close_action：ask 显示原生任务对话框含 最小化到托盘/直接关闭/取消 + “记住我的选择”（默认未勾选，默认/ Esc=取消）；选最小化仅隐藏到托盘，进程/消息循环/托盘/挂载继续；选直接关闭进入安全退出；取消保持窗口不保存任何设置；仅选择最小化或直接关闭且勾选记住时保存对应值；不勾选不改变设置；操作进行中不并发弹窗/不重复退出。
- **FR-V2-25 ui.json**：路径 <code>%APPDATA%\WinWebDAV\ui.json</code>，schema_version=1，字段 <code>close_action</code>(ask默认/minimize_to_tray/exit)、<code>default_mount_mode</code>(winfsp默认/webclient)、<code>auto_remount</code>[{profile_id ^p_[0-9a-f]{16}$, mode winfsp|webclient}] 按 ADR-0003 §8.2；仅 GUI 读写、原子写、不含任何密码/密文/令牌；缺失默认；损坏/非法整份回退默认（auto_remount=[]）非阻塞提示、不自动改坏文件直至用户显式修改；写入失败内存 close_action 回退 ask、本次动作仍执行并提示、模式偏好仅本次有效并提示、auto_remount 失败须提示；提供可发现的“恢复为每次询问”入口且保存后下次再弹窗。
- **FR-V2-26 主窗口与容量/许可增量**：保持既有主窗口功能与可见性/键盘/DPI 回归；增加挂载方式选择、容量真实文字（未知含 Explorer 限制说明）、登录自启复选框、许可/关于声明（WinFsp 版权句与链接）；连接/断开/刷新经 core v2 方法且后台线程不冻结 UI；状态与托盘刷新一致。

### 3.6 开机自启与 5C

- **FR-V2-27 HKCU Run 精确值**：仅 <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run</code> 值名 <code>WinWebDAV</code>（REG_SZ）；数据为带双引号的当前 WinWebDAV.exe 绝对路径 + 一个空格 + <code>--minimized-to-tray</code>；不写 HKLM/计划任务/服务/启动文件夹，不改其他 Run 值。UI 复选框“登录 Windows 后自动启动（最小化到托盘）”默认未勾选；按本机当前 exe+参数精确匹配回显状态；勾选写/更新，取消勾选删除（不存在也成功）；失败如实恢复控件并提示。安装程序默认不写；升级保留/修正。
- **FR-V2-28 <code>--minimized-to-tray</code>**：GUI 以此参数启动时不显示主窗口/不显任务栏按钮，仅托盘+消息循环；托盘不可用回退窗口；普通无参启动显示窗口且不执行 5C；参数可独立手动使用，效果相同；不修改关闭策略/默认模式；恢复窗口后点 X 照常按 close_action。
- **FR-V2-29 5C 资格与重挂**：仅在 --minimized-to-tray 启动的后台阶段执行；加载 ui.json 无效→不自动挂任何内容；按数组顺序对每项：profile 不存在/无保存密码/规范化为 http→从不挂载并移出记录（可非阻塞提示）；仅 HTTPS+has_saved_password=true→以 PasswordSource::Saved{profile_id}、profile.url/username、drive 偏好（Auto→None/Fixed→Some）、allow_http=false、记录 mode 调 mount_v2；不改变/回退模式；失败仅托盘气泡 NIF_INFO/状态非阻塞提示并继续，不弹 MessageBox、不重试循环、不自动接管已有映射；成功纳入本实例生命周期；普通手动启动不触发/不清空。
- **FR-V2-30 5C 记录维护**：v2 mount_v2 成功且对应已保存配置且确认 has_saved_password=true（含本次 Remember 成功后）才 upsert {profile_id, mode=实际成功模式} 并保存；无保存密码/直接输入无配置/密码保存失败→不记录并移除旧项；显式 unmount_v2 成功、成功 forget/取消记住、删除配置→移除对应项并保存；保存失败非阻塞提示不谎报；记录不含密码/密文/URL/用户名/盘符/令牌；不从未实际成功挂载的选中配置生成记录；v1 旧 mounts.json 不驱动 5C。
- **FR-V2-31 显式退出与记录清理/安全退出**：直接关闭（含记住 exit 下次点 X）与托盘退出统一调用 <code>service.shutdown()</code> 后台执行；clean 时清空全部 auto_remount 并保存、NIM_DELETE、销毁窗口正常退出 0；failed 非空或全局错误时不退出、不清理记录、保留托盘、恢复主窗口并显示每项错误与重试建议；不静默强杀/不把失败报成功。Windows WM_QUERYENDSESSION/WM_ENDSESSION 不走弹窗、不阻止会话结束、不清 auto_remount、不改 close_action，尽力停止自有盘/NIM_DELETE 后退出；崩溃/强杀亦保留记录供下次 5C。

### 3.7 安装、升级、卸载与许可（7B）

- **FR-V2-32 安装交付物**：可复现构建 <code>dist/WinWebDAV-Setup.exe</code>；同时保留 <code>dist/WinWebDAV.exe</code>、<code>dist/winwebdav-cli.exe</code>；安装包内嵌/携带官方原始 <code>winfsp-2.2.26323.msi</code>（2,220,032 字节，SHA-256 <code>36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19</code>）逐字节未修改；默认安装到 <code>%ProgramFiles%\WinWebDAV</code>；安装目录含两个 exe、项目 LICENSE（原文）、原始 MSI、WinFsp LICENSE 原文、THIRD-PARTY-NOTICES 与用户文档；请求提权走正常 UAC/MSI，不绕过签名/安全提示。
- **FR-V2-33 WinFsp 检测与安装**：安装前只读检测；已装 2.2.x→跳过不重装/不降级；未装或 &lt;2.2→通过正常 Windows Installer 提权安装随附原始 MSI，失败/取消→中止本应用安装并非零退出；未知更新版本→不降级、可继续但警告未验证；不替换用户自定义 WinFsp 安装目录；校验内嵌 MSI 哈希不符即中止。不得静默修改 WebClient 策略/代理/证书/自启。
- **FR-V2-34 开始菜单与升级**：公共开始菜单 WinWebDAV 文件夹含 WinWebDAV 快捷方式（无参数正常 GUI；可含 CLI 快捷方式）；不把 --minimized-to-tray 放开始菜单；升级替换应用文件/快捷方式/卸载项、保留 APPDATA 数据与已有 HKCU 自启（路径变更则更新或明确提示）、不重复安装合适 WinFsp、不自动转换旧映射/新增自启。
- **FR-V2-35 卸载与数据策略**：卸载入口/静默开关文档化；先请退出运行中的 GUI（正常退出卸载自有盘），文件占用时不强杀；删除安装目录内自装文件/快捷方式/卸载项及当前用户指向本应用的 Run 值；**不自动卸载 WinFsp**；**默认保留 <code>%APPDATA%\WinWebDAV</code> 全部用户数据**；提供默认未勾选的可选显式清理（交互/文档化参数如 /CLEANUSERDATA=1）仅删除本应用数据目录、不跟重解析点、不删服务器文件/外部映射/他人快捷方式；重装可复用保留数据；完成页/文档说明手动删除位置。
- **FR-V2-36 许可与第三方声明**：安装器/安装目录/文档/GUI 可见 WinFsp 完整版权句 <code>WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos</code> 与链接 <code>https://github.com/winfsp/winfsp</code>；随附 GPLv3+FLOSS 例外原文不改；THIRD-PARTY-NOTICES 单列 winfsp 与 winfsp-sys（LGPL-3.0-only，上游 SnowflakePowered/winfsp-rs、版本/校验和、修改源码可得性/源码提供义务）及 Rust 依赖许可；本项目 MIT 原文不改；README v2 清楚写许可结构与 v1 旧表述区别；不得只声称 MIT/只依赖系统组件。

### 3.8 兼容、安全与文档

- **FR-V2-37 v1 兼容**：旧 96 项测试基线全部保持通过（不为通过而删/跳过/弱化旧断言）；v1 公共 API/错误码/CLI 旧模式输出/DPAPI/配置/归属规则不变；v1 config/secrets/mounts.json 可直接读取且不被 WinFsp 挂载修改；v1 旧 WebClient 映射不被自动接管/断开；<code>docs/</code> 旧冻结文档不修改。
- **FR-V2-38 安全隐私清理**：继承 v1 凭据/脱敏/HTTPS/明文确认/外部映射保护；新增 WinFsp/fs 回调与 ui.json/Run 不引入密码泄露面；测试使用隔离/临时并还原注册表/APPDATA，清理自建盘符/进程/临时目录；真实凭据绝不入文件/日志/报告/截图/团队消息。
- **FR-V2-39 文档诚实完整（t10）**：README/用户文档覆盖 v2 功能、WinFsp 2.2 要求/随附 MSI、默认/回退、CLI 新参数与 WinFsp 前台常驻行为差异、2A 真实/未知与 123pan/Explorer 实际表现、托盘/关闭/记住/恢复、自启/5C 前提与显式退出清记录语义、安装/升级/卸载与用户数据、许可与第三方、故障排查、已验证/未验证清单；不得把未验证写成支持。

## 4. 非功能需求（NFR-V2）

| 编号 | 类别 | 要求 |
| --- | --- | --- |
| NFR-V2-01 | 工具链/可复现 | 产品在 Rust 1.101.0-x86_64-pc-windows-msvc 下构建；fmt/clippy（-D warnings）/test/release/打包可复现；workspace 并入 fs 后离线锁可还原；不要求运行产物环境装 Rust |
| NFR-V2-02 | 安全边界 | 应用运行时非管理员、不写 HKLM/服务/驱动；仅安装器提权安装官方 WinFsp；fs TLS 校验/凭据仅内存/错误脱敏；不自动 HTTP；不自动挂未保存密码/明文 HTTP 配置；ui.json/Run 无密码；外部映射/卷只读保护 |
| NFR-V2-03 | 稳定性 | WinFsp 缺失/版本错/驱动错不崩溃；回调不 panic 越 FFI；无死锁/无无限等待；ui.json 损坏/不可写安全回退；托盘/弹窗/退出不阻塞 UI；失败不留下脏盘符/线程/截断状态 |
| NFR-V2-04 | 可用性/可访问性 | 中文界面/提示；托盘菜单键盘可操作；关闭弹窗三选项可达、默认安全（取消）；错误可操作；现有 GUI 键盘/DPI/可见性回归通过；容量未知文字原样可见 |
| NFR-V2-05 | 性能/资源 | 空闲托盘/常驻不忙等占满 CPU；WinFsp 主机线程在 unmount 后退出无线程泄漏；UI 操作在后台线程；list/status 不因容量刷新挂死（刷新失败保留旧值）；文件读写内存/缓冲有界可说明 |
| NFR-V2-06 | 可测试性 | fs 核心纯逻辑（盘符/占用/树/配额解析/文案/所有权）可离线单测；core v2 模式不串线/ledger/shutdown 可 mock 测试；GUI 关闭决策/ui.json/5C 选择逻辑可单测；安装包可静态/哈希验证；真实 WinFsp/123pan 可清理重跑 |
| NFR-V2-07 | 兼容性 | Windows 10/11 x64 为设计目标，v2 实测仅当前 Windows 11 x64 build 26300 + 已装 WinFsp 2.2 环境；其他版本/ARM64/32 位未验证不得宣称；旧数据/旧测试/v1 CLI WebClient 兼容 |
| NFR-V2-08 | 许可合规 | 随附原件不改；声明完整准确可查；许可义务未满足时如实列风险/阻塞，不隐瞒不夸大 |

## 5. 验收标准（AC-V2）

### 5.1 验收条目与证据

| 编号 | 可测试的验收条件 | 主要验证方式 / 证据 |
| --- | --- | --- |
| AC-V2-01 | 构建/工具链门禁：在 MSVC 1.101.0 下 <code>cargo fmt --check</code>、<code>cargo clippy --workspace --all-targets -- -D warnings</code>、<code>cargo test --workspace</code>、release 构建/打包实际成功；t2 记录的 96 项旧基线用例全部保留且通过，v2 新增测试亦通过；产出 <code>dist/WinWebDAV.exe</code>、<code>dist/winwebdav-cli.exe</code>、<code>dist/WinWebDAV-Setup.exe</code> 并记录大小/SHA-256；<code>LICENSE</code> 与旧文档未被修改 | 实际命令/退出码/测试总数/产物哈希日志（t2/t7/t8/t9）；静态清单 |
| AC-V2-02 | 模式枚举/默认/持久化：<code>MountMode::default()==WinFsp</code>，<code>as_str</code>/<code>parse</code>/<code>display_name</code> 精确符合 ADR §4.1；ui.json 缺省/缺字段默认 winfsp；config.json 无 mode 新增字段且旧文件字节不被 v2 读取改写；CLI 无 --mode 时模式为 winfsp（可由输出 MODE/SQL 记录证明）；5C 按记录模式非默认模式 | L0 单测/Mock；CLI 实际输出；ui.json 样例/文件断言；L2 5C 记录核对 |
| AC-V2-03 | 不静默切换：mock/注入使 WinFsp 不可用时 <code>mount_v2(WinFsp)</code> 返回 <code>WINFS_UNAVAILABLE</code>、WNet connect 调用 0 次、无 mounts.json 写入/网络位置创建；消息含安装 WinFsp 2.2 与显式选择 WebClient 的指引；反向 WebClient 失败不调用 fs。真实/隔离无 WinFsp 环境下 GUI 与 CLI 仍能启动并显示该错误（可模拟或临时移出 DLL 的隔离副本，不破坏真实安装）；GUI 不自动改选模式/不自动重试另一模式 | L0 mock/映射测试；L1 无 DLL/不可用环境启动与截图或消息探针/CLI stderr；代码审查无 fallback 分支 |
| AC-V2-04 | DLL 加载与版本探测：PE 导入/依赖列表证明 <code>winfsp-x64.dll</code> 非静态必需导入（延迟加载或动态）；<code>winfsp_availability()</code> 在本机返回 Available 且 version 以 “2.2” 开头；模拟/单元测试 2.1.x、缺失、加载失败分别返回 UnsupportedVersion/NotInstalled/LoadFailed 且不挂载；运行加载的模块来自官方安装（记录路径/版本），dist/安装包不含 2.1 DLL | L0 版本/原因映射单测；STATIC PE 导入表、文件清单/哈希；L1 隔离探针；t3/t7/t9 证据 |
| AC-V2-05 | fs 公共 API 与错误：根导出 ADR §5 全部类型/变体/方法可编译使用；<code>DiskDrive::parse</code> 与核心同规则（"w"、" w: "、"Z:" 成功；A/B/C、数字、多字符、坏冒号失败返回 InvalidDriveLetter 并正确 Display）；FsErrorKind 15 个变体/Debug 脱敏/中文单行消息（不含密码哨兵）；CapacityReport 形状/原因/文案按 AC-V2-14 | L0 编译型 API 测试/单测/脱敏哨兵断言；<code>cargo test -p winwebdav-fs</code> 或 workspace 结果 |
| AC-V2-06 | 选盘与占用：fs 选盘/所有权纯逻辑与集成测试覆盖 D..=Z、A/B/C 拒绝、显式已占用（本地卷/模拟网络映射/其他 WinFsp 卷/自身表项）→DriveInUse 且不覆盖、自动 Z→D 顺序、无空闲→NoFreeDriveLetter、并发抢同一盘符只有一成功；实际挂载不占用 Z: 或其他现有盘 | L0 注入占用集合/mock 单测；L1 真实 WinFsp 挂载到专用非 Z 空闲盘符前后 <code>Get-PSDrive</code>/WinObj 快照；无外部映射变化 |
| AC-V2-07 | fs 所有权/只卸自有：manager 表内 Mounted 自有盘 unmount 成功且 OS 盘符消失/线程退出；对表外本地盘/外部映射/其他进程卷调用 unmount 或 refresh_capacity 返回 NotManaged 且不调用 WinFsp 停止/不改变该卷；不存在盘符 NotConnected；Failed 条目仅回收表项不触碰复用该盘符的外部卷；重复 unmount 安全；Drop/unmount_all 清理无残留 | L0 mock/状态注入单测（记录是否存在停止调用）；L1 真实/隔离挂载后卸载与外部盘保护；代码审查所有权分支 |
| AC-V2-08 | WinFsp 默认模式真实可用（只读里程碑）：在非管理员会话向授权 123pan（或本地夹具先证）以 WinFsp 模式挂载到专用空闲非 Z 盘符，成功返回 MOUNTED/<code>VirtualDiskInfo.state==Mounted</code>；Explorer/Shell/<code>Get-Volume</code>/WinObj 可见为本地卷；能列根/进入子目录、读取测试文件内容且 SHA-256 与上传值一致；正常卸载后盘符消失、无残留主机线程/进程/表项、临时目录删除；若权限/环境阻塞记录准确错误与最高步骤，不以只读探针代替 | L1 本地 HTTPS 夹具真实 WinFsp 挂载 + L2 脱敏真实服务证据（URL、盘符、临时文件名/字节数/哈希、退出码、前后盘符/进程快照）；t3 报告 |
| AC-V2-09 | WinFsp 写路径：经挂载盘符在唯一临时目录内新建 txt、写入/覆盖、读回 SHA-256 一致、重命名、建子目录/文件、删除文件/空目录、卸载清理；验证截断/大小/时间等 t4 范围；只读/不存在/断网/权限类错误返回合适 NTSTATUS 不崩溃、不留挂载；写失败不报成功；大文件/缓冲限制记录 | L1 夹具真实挂载 + L2 真实服务脱敏证据（仅测试文件元数据/哈希）；t4 报告 |
| AC-V2-10 | core v2 API/分派：根导出 ADR §7 全部名称/字段/方法可编译；<code>ErrorCode::WinFspUnavailable.as_str()=="WINFS_UNAVAILABLE"</code> 且旧 21 项不变；<code>mount_v2(mode=WinFsp)</code> 不调用 mock WNet、不写 mounts.json/快捷方式；<code>mount_v2(mode=WebClient)</code> 走 v1 并写记录/快捷方式且不调用 fs；成功 outcome.mode 与请求一致、recorded url 规范化；失败不入 ledger；v1 <code>mount/unmount/list_network_drives</code> 行为与旧测试完全不变 | L0 mock 双后端调用记录/文件字节断言 + 旧测试全量回归 |
| AC-V2-11 | mount_v2 校验顺序与错误：无效 URL/非 http(s)/未允许 http/非法用户名或密码/Saved 无密文或身份不符/DPAPI 损坏/profile 不存在等按 v1 错误码返回，且在 WinFsp 探测/后端调用之前（不可用注入仍返回输入错误）；http 允许且成功时 warnings 含 InsecureHttp 且 CLI 警告恰一次；https 无警告；Saved 密码经 DPAPI 正确传给 fs 且 stdout/stderr/日志/记录无哨兵 | L0 mock/DPAPI 往返/调用顺序断言；L1 CLI 哨兵/输出测试 |
| AC-V2-12 | unmount_v2 矩阵：自有 WinFsp Mounted→关闭并返回 mode=WinFsp；Failed→回收返回 Ok 无额外停止；外部本地卷/其他进程 WinFsp→NOT_MANAGED 不触碰；托管 WebClient 匹配→v1 顺序断开（入口移除失败不改映射；disconnect 失败恢复入口保留记录返回错误；成功 remove 记录；写回失败不把断开说成失败）；无记录/记录不匹配的 WNet→NOT_MANAGED 且无 disconnect/remove_network_location 调用；不存在→NOT_CONNECTED；磁盘不存在清理失效记录/孤儿入口忽略损坏同 v1；mounts.json 损坏有连接时 CONFIG_CORRUPT 不 disconnect | L0 mock/文件字节断言；L1 真实 WinFsp 盘+托管/外部 WebClient 映射；代码审查 |
| AC-V2-13 | list_drives 统一视图：Mock 下混合自有 WinFsp Mounted、Failed、WNet 托管、WNet 外部时，只返回 Mounted 自有盘+全部 WNet，按盘符升序；自有项 managed=true/mode=WinFsp/remote=规范 URL/capacity=刷新值（刷新失败保留旧值、列表仍成功）；WNet 项 mode=WebClient/capacity=Unknown{WebClientMode}/managed 按 v1（外部 false）；不列非自有本地卷；只读不改 mounts.json；v1 list_network_drives 结果不含 WinFsp 且旧行为不变；L1 真实 WinFsp 挂载后 list_drives 含该盘及容量文案，回退模式挂载后同时可见 | L0 mock/文件字节/排序/刷新失败注入；L1 真实/回退组合核对；CLI status 输出测试 |
| AC-V2-14 | 2A 解析与文案（L0）：受控多响应 XML 测试：同成功 propstat 两项有效→Known(total=used+available, free=available, used=used)；空元素/缺失→Unknown(NotProvided)；仅一项/另一空或非法→Unknown(Incomplete)；负数/小数/非数字/溢出/used+available 溢出/两者均 0→Unknown(Invalid)；used&gt;0&amp;available=0→Known free=0；配额在 400 propstat/不同 response 不应误合并；命名空间前缀变化仍识别。display_text 精确断言：Unknown 非 WebClientMode == <code>容量未知（服务端未提供配额）</code>；WebClientMode == <code>容量未知（WebClient 兼容模式不读取服务端配额）</code>；Known 例 total=4096 used=1024 free=3072 得 <code>容量：总计 4.00 KiB，已用 1.00 KiB，可用 3.00 KiB</code>，0 bytes、1023 B、1024=1.00 KiB、10.5 GiB 等边界格式稳定。全等/属性名大小写/空值不留回退 | L0 纯函数 XML/边界单测；代码审查无 C:/占位常量 |
| AC-V2-15 | Known 卷信息/刷新路径：对受控支持配额的服务端（本地夹具/测试桩）或卷信息纯函数注入 Known，WinFsp 卷信息 total/free 等于 Known 的 total/free、不依赖本地磁盘；mount 初值/写后刷新/refresh_capacity/list_drives 更新；refresh 网络失败保留旧快照并返回错误。真实 123pan 是否提供配额未验证则如实写“Known 仅夹具/单测验证” | L0 注入/纯函数单测；L1 本地配额夹具真实挂载 Get-Volume/FSCTL 查询或等价证据；不得用 123pan 名义声称 Known 真实通过 |
| AC-V2-16 | 123pan 真实 2A 未知与 Explorer 限制：WinFsp 默认模式挂载 123pan 后配额解析为 Unknown(NotProvided 或实际原因并记录)，CLI 输出 <code>CAPACITY\t容量未知（服务端未提供配额）</code>，GUI 状态/托盘原样显示该文字并说明 Explorer 可能无容量条/0 字节非真实容量；应用任何状态/输出/卷信息映射均无 C: 回退数字/伪造总量；实测记录 Explorer/WMI/Shell 对该卷实际显示（如无容量条/0 字节/不可用），不把 0 写成真实；WebClient 回退模式 GUI/CLI 不报 C: 数字为真实（CLI 无容量行、GUI 显示 WebClientMode 未知文案） | L2 真实服务脱敏证据：盘符、CLI stdout/stderr、GUI 截图/文本探针、Explorer/WMI/Get-Volume 观察结果（只记录容量相关，不记录账号下其他文件）；对照 C: 值证明未使用；H4/H5/H6 |
| AC-V2-17 | GUI 托盘：启动后托盘图标存在（NIM_ADD 探针/截图）；右键菜单含显示主窗口、挂载状态（无挂载文案/有挂载盘符模式容量文字）、设置恢复入口、退出；双击/显示主窗口恢复且前置；最小化到托盘后任务栏无窗口/进程仍活/托盘仍在/自有挂载仍可访问；模拟 TaskbarCreated 后图标重新出现；退出后 NIM_DELETE 无残留图标；不含密码/凭据 | L1 Win32 消息/UIA/截图探针 + 纯逻辑单测；人工步骤补充可复核记录；H8 限制如实 |
| AC-V2-18 | 关闭弹窗三分支与记忆：ask 时点 X 出现原生对话框含三选项+“记住我的选择”默认未勾选、默认/Esc=取消；取消（即使勾选记住）窗口保留、无卸载、ui.json 不写入新值；最小化→窗口隐藏到托盘、进程/托盘/挂载继续；直接关闭→触发安全退出；不勾选记住时选择后 ui.json 仍为 ask、下次仍弹；勾选记住最小化→保存 minimize_to_tray，下次点 X 不再弹直接隐藏；勾选记住直接关闭→保存 exit，下次点 X 不再弹直接安全退出；恢复每次询问入口保存 ask 后下次再弹；操作进行中不并发/不重复退出；close_action 已为 exit/minimize 时不误弹 | L0 关闭决策/ui.json 状态机单测；L1 Win32 任务对话框自动点击或消息探针/截图；人工清单（H8）；隔离 APPDATA，不碰真实用户设置 |
| AC-V2-19 | ui.json 容错：缺失→默认 ask/winfsp/[] 不警告不创建；仅缺字段→相应默认；合法完整读写往返字段精确；未知字段忽略；坏 JSON/非对象/schema_version 非 1/类型错/非法枚举/profile_id 格式错/mode 非法/auto_remount 项非法→整份无效、内存默认（auto_remount=[]）、启动非阻塞提示、不崩溃、不自动覆盖坏文件；坏文件存在时即使含看似合法 auto 项也不自动挂载任何配置；显式改设置后原子写合法文件；不可写/只读 APPDATA→非阻塞提示、本次动作仍执行、close_action 内存回退 ask、下次询问、模式仅本次有效；旧文件不损坏/无截断临时残留；确认 ui.json 无 password/secret/token 字段与实际凭据哨兵 | L0 纯逻辑单测/临时 APPDATA 文件字节断言；L1 GUI 隔离 APPDATA 损坏/只读注入截图或文本；哨兵扫描 |
| AC-V2-20 | 自启注册表：默认未勾选且值不存在；勾选后 <code>HKCU\Software\Microsoft\Windows\CurrentVersion\Run</code> 仅值名 <code>WinWebDAV</code>（REG_SZ）数据精确 <code>"&lt;当前 exe 绝对路径&gt;" --minimized-to-tray</code>（含空格路径时双引号正确）；重启/重读复选框为勾选；取消勾选删除值（已不存在也成功）；人为设为其它路径/参数→显示未勾选/提示且不冒认；写入/删除失败（可用只读/权限注入或模拟）恢复复选状态并提示不崩溃；应用运行时不写 HKLM/其它 Run 值/启动文件夹/任务计划；测试结束恢复原值且无残留 | L1 隔离用户/可还原的真实 HKCU 写入-读取-删除探针并保存前后快照；L0 注册表封装错误映射/字符串构造单测；STATIC 源码审查只 HKCU；不得长期留测试值（H10） |
| AC-V2-21 | <code>--minimized-to-tray</code> 启动：启动进程存在托盘图标、无可见主窗口/无任务栏按钮；双击/显示主窗口后恢复；普通无参启动显示主窗口且不自动重挂（在存在合格 auto_remount 记录时验证无 mount 尝试/无挂载新增）；手动带 flag 效果同自启；托盘图标失败回退窗口提示（可注入/审查）；参数不改变 close_action/default_mount_mode | L1 GUI 启动/窗口枚举/截图/消息探针 + L0 决策单测/代码审查；H8/H10 |
| AC-V2-22 | 5C 资格：构造 ui.json auto_remount 与配置组合：①HTTPS+有保存 DPAPI 密码+标记→以记录 mode、Saved 密码、profile.url/username/drive 偏好调用并挂载成功（L0 mock/L1 回退或真实 WinFsp 隔离）；②无保存密码→从不挂载、无 Inline/空密码尝试，记录被清理；③仅勾选/保存但从未挂载→无记录、不挂载；④未选择配置/记录缺失→不挂载；⑤profile 不存在→不挂载、移除记录；⑥明文 http 配置即使有保存密码与记录→不自动挂载、不出确认框、移除/提示；⑦损坏 ui.json→不挂任何；⑧持续启动失败记录保留本次并继续下一项；验证按数组顺序、至多一次/profile。密码用合成哨兵且不落 ui.json | L0/Mock 服务+ui.json 纯逻辑单测；L1 隔离 APPDATA 的 WebClient 回退自动重挂或 WinFsp 真实挂载；L2 可选真实脱敏证据；不得把 mock 通过写成真实 WinFsp 5C 通过 |
| AC-V2-23 | 5C 失败非阻塞与模式保真：自动重挂失败场景（WinFsp 不可用、网络错误、盘符占用、DPAPI 失败）不弹模态 MessageBox、不崩溃、托盘气泡/状态可见中文原因（不含密码/凭据 URL），进程继续响应托盘/手动操作；entry.mode=WinFsp 失败不调用 WebClient，entry.mode=WebClient 失败不调用 WinFsp；默认模式改变不改变记录模式；成功自动重挂纳入本实例生命周期（退出时可安全卸载） | L0 mock 调用断言/决策单测；L1 注入失败托盘气泡截图/探针与消息循环存活证明；代码审查无回退调用 |
| AC-V2-24 | 5C 记录维护与显式退出清理：成功 v2 挂载且对应已保存配置+has_saved_password=true→ui.json upsert {profile_id,mode=实际}（含首次勾选记住成功保存后）；无保存密码/直接输入无配置/保存失败→不记录并移除旧项；显式 unmount_v2 成功→仅移除对应项并保存；取消记住/forget/删除配置成功→移除并保存；保存失败非阻塞提示不谎报；成功“直接关闭”/托盘退出（shutdown clean）→auto_remount 清空保存、窗口销毁、进程退出 0、托盘图标移除、盘符消失；shutdown 失败→不退出/不清记录/托盘仍在/显示错误可重试；WM_QUERYENDSESSION/WM_ENDSESSION 或进程强杀→不清 auto_remount 不改 close_action，下次 --minimized-to-tray 按记录重挂；auto_remount 无密码/密文/URL/用户名/盘符字段 | L0 Mock/GUI 状态机/文件字节断言；L1 真实退出/模拟会话结束/强杀后重启隔离 APPDATA；L2 可选真实盘验证；H8/H10 |
| AC-V2-25 | CLI 语法/兼容输出：<code>--help</code>/<code>--version</code> 退出 0 且含新契约；<code>mount --mode webclient</code> 成功输出仅 v1 MOUNTED 一行、映射保留、退出 0；旧 v1 离线错误测试（无效 URL/HTTP/凭据/配置不存在/APPDATA 缺失）全部维持原错误码/退出码/无密码回显；<code>--mode</code> 非法/缺值/重复冲突/list、unmount 带选项→USAGE 退出 2 stdout 空；默认/显式 winfsp 模式违反输入错误先于 WinFsp 可用性；Saved/--password-env/stdin 哨兵不进 argv/stdout/stderr；未知选项不回显值 | L0/L1 CLI 合约测试（旧+新）+ 哨兵扫描；真实 WebClient 回退用 L1 夹具或 L2 脱敏截图/输出 |
| AC-V2-26 | CLI WinFsp 前台常驻：在隔离/L1 真实 WinFsp 或 mock 下，默认模式成功 stdout 严格三行 MOUNTED/MODE winfsp/CAPACITY<真实文字>（http 允许时 stderr 警告恰一次）；进程保持运行且盘符可用；第一次 Ctrl+C/Ctrl+Break/关闭控制台→安全卸载、stdout 追加 UNMOUNTED、退出 0、盘符/线程消失；存在失败项时 stderr ERROR UNMOUNT_FAILED 退出 1；第二次信号/超时允许立即结束；另一进程执行 <code>winwebdav-cli unmount &lt;该盘&gt;</code> 返回 NOT_MANAGED 退出 1 且不停止该虚拟盘、消息含 Ctrl+C 提示；CLI 不改 ui.json/不触发 5C；<code>status</code> 格式精确、不因 WinFsp 不可用非 0；<code>list</code> 仍仅 WNet v1 格式 | L1 后台进程/信号/输出/OS盘符前后快照；L0 输出格式化/mock 退出码；真实 123pan 可作 L2 脱敏；H1/H8 |
| AC-V2-27 | WebClient 回退端到端：显式 <code>mode=WebClient</code>（GUI 或 CLI）对本地夹具/授权服务真实挂载成功，作为网络驱动器可见、网络位置快捷方式行为同 v1、可读写/卸载清理；<code>list_drives</code>/GUI 标 mode=WebClient、容量 Unknown(WebClientMode)；CLI WebClient 一次性退出后映射仍存，由后续 unmount 清理；WinFsp 与 WebClient 互不写入对方状态；缺 WinFsp 时显式 WebClient 仍可用（隔离环境可选）；既有 Z: 外部映射全程不被修改 | L1 夹具真实挂载 + L2 脱敏真实服务（若资源允许）；Z: 前后快照；v1 E2E 回归；H1/H5 |
| AC-V2-28 | 安装包构建与静态正确性：实际产出 <code>dist/WinWebDAV-Setup.exe</code> 并记录哈希/大小/构建工具；从安装包提取或内嵌资源核对 MSI 字节与仓库/官方哈希完全一致（2,220,032 字节、SHA-256 36ce01f9…），无重打包/补丁/改名；包含 LICENSE 原文、WinFsp LICENSE 原文、THIRD-PARTY-NOTICES（列 winfsp/winfsp-sys LGPL-3.0、上游/版本、Rust 依赖）与用户文档；PE/清单显示安装后应用运行时依赖与 WinFsp 2.2 关系；安装脚本可复现 | 实际构建命令/退出码/哈希；7z/msiextract/资源检查/解包哈希；文件清单/文本核对；t8/t9证据（H9） |
| AC-V2-29 | 安装/升级/卸载行为：在可提权环境实际运行安装→默认 <code>%ProgramFiles%\WinWebDAV</code> 文件齐全、公共开始菜单快捷方式可启动 GUI（无 --minimized-to-tray 参数）、已装 WinFsp 2.2 时跳过不重装、未装/旧版时通过正常 MSI 流程安装成功；不默认写 HKCU Run；升级保留 APPDATA 数据与已启用自启（路径变化按 ADR 更新/提示）、不重复装 WinFsp、不转换旧映射；卸载请退运行中 GUI、删自装文件/快捷方式/卸载项/当前用户指向本应用 Run 值、保留 APPDATA 默认、可选 CLEANUSERDATA 仅删本应用数据、不卸载 WinFsp、不删服务器/外部映射。若本会话无法管理员安装，至少完成隔离/非破坏可验证部分、静态/清单检查并给出精确手动验收命令，状态如实为部分通过/未验证而非 PASS | L1 管理员/隔离安装-升级-卸载实测前后文件/注册表/快捷方式/APPDATA 快照；或 STATIC+MANUAL 清单；H9；t8/t9 证据 |
| AC-V2-30 | 许可与可见声明：GUI（主窗口/关于/托盘）实际显示 WinFsp 完整版权句与仓库链接，README/安装说明含同句/链接；安装器/安装目录含原始 WinFsp LICENSE、项目 LICENSE、THIRD-PARTY-NOTICES（含 winfsp 与 winfsp-sys LGPL-3.0、上游/版本/校验和/源码说明、Rust 依赖）；README v2 许可章节准确不称全部 MIT；无专有组件混入；发布物源/对象可满足 LGPL 对应源码提供 | STATIC 文档/安装包/源码扫描；L1 GUI 文本/截图探针；t8/t10/t11 复核；H11 风险记录 |
| AC-V2-31 | 旧数据与旧 API 兼容：v1 生成的 config.json/secrets/mounts.json 在 v2 下读取/挂载（Saved 解密）/卸载/列出行为正确；WinFsp 挂载前后 mounts.json 字节/语义不变；v2 WebClient 更新后的 mounts.json 可由 v1 schema 读取；损坏仍 CONFIG_CORRUPT 不重写；外部/不匹配记录不被断开（旧测试+mock 均过）；v1 旧 WebClient 映射升级后不被自动接管/断开；v1 旧 96 项测试与 GUI 59 项可见性探针全通过；旧文档冻结未改（git diff/哈希核对） | L0 旧测试全量/文件字节断言；L1 旧 APPDATA 复制到隔离目录升级路径/旧映射；STATIC diff/哈希；t2/t7/t9 |
| AC-V2-32 | 安全/隐私/清理：完整验证结束后无本次测试残留的映射/虚拟盘/进程/线程/临时目录/隔离 APPDATA/临时注册表值/证书（若原不存在）；真实凭据与哨兵不在源码、脚本、文档、测试夹具（合成哨兵除外）、日志、stderr/stdout、截图、报告、ui.json、Run 值、安装日志；应用运行时无非管理员尝试写 HKLM/服务/驱动/WebClient 策略；fs TLS 不绕过校验、错误/回调脱敏；外部 Z:（以及测试期间其它用户既有映射/卷）前后一致未被修改 | 凭据扫描 0 命中（排除合成哨兵常量）；清理前后盘符/进程/临时目录/注册表/文件快照；源码审查/日志脱敏测试；t9 证据 |
| AC-V2-33 | 文档与结论：README（t10）覆盖 ADR §13 所列 v2 功能/安装/CLI/容量真实表现/托盘/自启/5C/许可/排障/已验证未验证；<code>docs/verification-v2.md</code> 逐条列 AC 状态、实际命令（凭据占位）、复核摘要与证据路径；FAIL 有复现/影响，未验证/阻塞不算 PASS；最终结论由独立评审依据证据给出，不把实现者自测或 mock 写成完整真实通过；已知限制（Explorer 容量显示、CLI 前台常驻、显式退出清 auto_remount、单实例限制、未验证服务器能力）如实披露 | 文档对照 ADR/实际证据审查；t9 报告/t11 评审意见；不得以文档存在代替行为验证 |

### 5.2 结论门槛与报告规则

- **本地交付最低门槛**：AC-V2-01 至 AC-V2-33 中适用项全部 PASS，或任何非 PASS 项经 t9/t11 评估为不影响本地交付的“未验证/外部阻塞”且已在 verification-v2 与 README 如实列明；无未关闭的阻断级/主要缺陷。
- **真实服务结论**：真实 123pan 默认 WinFsp 挂载/读写/清理与 2A Unknown/Explorer 观察必须单独以 L2 脱敏证据报告；不能用本地夹具或 mock 替代该结论。Known 配额路径可由受控夹具/单测证明，但必须标明真实 123pan Known 未验证（若实际未提供）。
- **安装/许可结论**：实际管理员安装/升级/卸载若因当前会话非管理员无法执行，t8/t9 必须标部分通过/未验证并给精确手动命令；许可文本静态齐全不等于法律合规结论，t11 复核风险。
- **失败处理**：任何 FAIL 不得通过修改预期/删断言/放宽文案或把未验证改写成通过；只能修复实现或按 ADR 修订流程变更需求。真实凭据/其他个人文件名绝不出现在任何证据中。

## 6. 追溯矩阵（需求 → ADR 条款 → 主要验收）

| 需求组 | ADR-0003 条款 | 验收编号 | 主要责任/验证 |
| --- | --- | --- | --- |
| FR-V2-01–05 模式/加载 | §3.1、§4、§7.4、§9.7 | AC-V2-02、03、04、10、11、17、21 | platform-dev/ui-dev/fs-dev；t9 独立 |
| FR-V2-06–12 fs API/选盘/归属/读写/vdisk | §5、§6.2、§14 H1–H7 | AC-V2-05、06、07、08、09、14、15 | fs-dev（t3/t4）；t9 真实与单测 |
| FR-V2-13–17 core v2/ledger/shutdown | §7 | AC-V2-10、11、12、13、22、23、24、31 | platform-dev（t7）；t9 |
| FR-V2-18–19 CLI | §10 | AC-V2-24、25、26、27 | platform-dev；t9 |
| FR-V2-20–22 2A 容量 | §6、§5.3 | AC-V2-14、15、16、17、26 | fs-dev/platform-dev；t9 L0/L1/L2 |
| FR-V2-23–26 托盘/关闭/ui.json/主窗口 | §8.2、§9.1、§9.2、§9.7、§11.5 | AC-V2-17、18、19、30 | ui-dev（t5）；platform 接线；t9 |
| FR-V2-27–31 自启/flag/5C/退出 | §9.3–9.6、§7.3 shutdown、§8.2 | AC-V2-20、21、22、23、24 | ui-dev（t6）+ platform-dev（t7 接线）；t9 |
| FR-V2-32–36 安装/许可 | §11、§3.1、§14 H9/H11 | AC-V2-28、29、30 | release-dev（t8）；t9 复核；t11 评审 |
| FR-V2-37–39 兼容/安全/文档 | §8.3、§12、§13 | AC-V2-31、32、33 | 全体实现+t9 独立+t10 文档 |

## 7. 验证执行建议与证据存储

1. **分层编排（t9 可复用）**：先 L0 全量质量门禁与新增单测（隔离、离线、可重复）；再 L1 本地夹具/真实 WinFsp 非 Z 挂载、CLI 信号、GUI 托盘/关闭/自启探针（使用隔离 APPDATA，真实 HKCU Run 写入后立即恢复并快照）；再 L2 真实 123pan 脱敏（唯一随机临时目录，先确认不存在/为空，按授权范围读写/重命名/删除或如实记录不支持，结束清理并核对前后 Z:/盘符/进程）；安装包静态/哈希及（若可）管理员实测；最后凭据/残留扫描与文档对照。
2. **证据文件**：t9 产出 <code>docs/verification-v2.md</code>，每条 AC 至少含状态（PASS/FAIL/未验证/阻塞）、实际命令（凭据以占位/environment 变量名表示）、退出码、脱敏输出摘要/截图或探针结果路径、未验证原因/阻塞位置与最高完成步骤。辅助证据放 <code>docs/</code> 或测试目录约定位置；不得存真实凭据/其他个人文件列表。
3. **不得夸大的边界**：mock 仅证明编排/映射/纯逻辑；真实 WinFsp 只读/写以实际服务/夹具挂载证据为准；Explorer 容量显示是 OS 观察不是应用可控承诺；WinFsp 2.2 之外的版本、其他 Windows 版本、ARM64/32 位、未授权服务、未支持的大文件/协议扩展不在已验证宣称内。
4. **回归优先级**：旧 96 项（t2 口径）先全绿再验证 v2；发现旧测试与 v2 契约冲突（尤其 CLI 默认模式/帮助文本/错误顺序）立即报告 captain/architect，记录冲突与处理，不静默改旧结论。

## 8. 假设、限制与未验证项（与 ADR §14 同步）

| 项 | 说明/验收影响 |
| --- | --- |
| H1–H3 WinFsp 2.2 环境/绑定/延迟加载 | 真实挂载、无 DLL 启动、MSVC/离线构建依赖实测；失败则真实模式/安装结论部分或阻塞，不能以 mock 代替 |
| H4–H6 容量 | 未知容量 Explorer 显示仅实测记录；Known 主要靠夹具/单测，真实 123pan 是否提供配额未假定；不得回退 C:/伪造 |
| H7 应用内引擎能力 | 123pan 认证/方法/大文件/写路径以实测为准；不支持项记录限制，不宣称完整兼容 |
| H8 GUI 自动化 | TaskDialog/托盘气泡/菜单点击可能受会话限制；至少纯逻辑/消息探针+人工步骤，如实未验证 |
| H9 管理员安装 | 本会话非管理员时实际安装/升级/卸载可能未验证；静态/隔离+手动命令，不写成完整通过 |
| H10 自启真实登录 | Run 值写入/读取可测；实际登录触发可能只能手动验收；测试后必须还原，无真实长期项 |
| H11 许可 | GPLv3+FLOSS 例外与 LGPL-3.0 静态链接义务由 t8/t11 复核，存在发布阻塞风险时如实报告 |
| H12–H14 | APPDATA/DPAPI 当前用户可用性；旧 96 项基线；单 GUI 实例不支持并发协调/多实例未承诺，README 限制说明 |

---

**附：v2 验收状态登记由 verifier 填写，本需求文件不预填 PASS。** 变更本文件任何“必须”项或验收编号须同步 ADR-0003 修订记录并通知 captain/architect。
