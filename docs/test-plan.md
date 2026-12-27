# WinWebDAV v1 测试计划与验收矩阵

| 项目 | 内容 |
| --- | --- |
| 文档编号 | TESTPLAN-WINWEBDAV-V1 |
| 版本 / 状态 | 1.0 / t2 交付基线（测试设计与夹具自检已执行；产品验收待实现后运行） |
| 日期 | 2026-12-26 |
| 编制 | verifier（测试与验证工程师） |
| 上游基线 | [requirements.md](requirements.md)（REQ-WINWEBDAV-V1，已冻结）、[adr-0001-mount-architecture.md](adr-0001-mount-architecture.md)（ADR-0001，已冻结） |
| 实际结果归属 | 本文件只定义计划、映射与夹具自检记录；产品 AC 的实际 PASS/FAIL/未验证/阻塞结论写入 `docs/verification.md`，二者不互相替代 |

> 结论先行：截至本文件定稿（t2），**AC-01 至 AC-26 的产品验收均未验证**；产品实现与构建由后续任务进行，t2 未构建、未运行产品代码，不得把本文件的用例设计或夹具自检写成产品通过。本次实际执行的是本地 HTTPS WebDAV 夹具自检：功能检查全部 PASS（默认回归 48 项 PASS），当前用户根证书临时信任被确认弹窗阻塞并已记录为环境阻塞，夹具进程、临时目录、证书均已清理。

## 1. 目标、范围与判定原则

### 1.1 目标

1. 把已冻结需求中的 18 条 FR、8 条 NFR、M01–M10 与 26 条验收（AC-01..AC-25、AC-26）逐条映射为可执行的验证方法、证据与通过条件。
2. 交付可重复、可清理、不侵入系统的本地 HTTPS WebDAV 测试资产（`tests/e2e/`），作为协议/TLS 回归与后续 L1 负例/辅助验证的公共夹具。
3. 明确当前环境阻塞、替代路径与未验证边界，保证最终验证报告诚实。

### 1.2 判定原则

- 只有实际运行、有可复核输出、满足该 AC 全部条件的项目才可写 PASS；未运行写“未验证”，环境/权限阻止写“阻塞”，部分满足写“部分通过”并列出未满足子项。
- L0 单元/mock 结果不能冒充真实 WebClient 挂载结果；夹具协议层 PASS 不能冒充产品 AC 通过；本地结果不能替代 AC-26。
- 测试失败时只允许修复实现或按变更流程修订需求/ADR；不得改低断言、跳过失败项或把阻塞改为通过。
- 真实服务凭据仅在验证进程运行时经环境变量/stdin 提供，绝不进入 argv、仓库文件、脚本、文档、证据、截图、日志或团队消息；证据只保留服务 URL、盘符、随机临时目录/文件名、字节数、SHA-256、退出码、中文错误码/消息、Z: 快照。

### 1.3 不在本计划内

不修改产品源码；不写 HKLM/系统注册表、不安装/启停驱动或服务、不改 WebClient 策略（尤其 `BasicAuthLevel`、`FileSizeLimitInBytes`）；不操作、覆盖、重连或卸载现有 Z: 映射；不对真实账号测试错误密码；不读取或改动真实账号已有文件。

## 2. 测试环境与已确认事实

| 项 | 实测/基线事实 | 用途与限制 |
| --- | --- | --- |
| 目标系统 | Windows 11 x64，当前用户为非管理员（需求 §5.1 冻结事实） | 真实挂载、GUI、证书存储均在此用户上下文；其他 Windows 版本未验证不宣称支持 |
| 磁盘/映射 | 机器已有外部 Z:（123pan），只读保护；W:/X:/Y: 在本次自检时为候选空闲字母（仅查询逻辑驱动器位掩码，不创建映射） | 所有挂载测试只用 W:/X:/Y: 中的空闲盘符，绝不使用 Z: |
| Python | 3.15.3（win32），仅标准库 | 夹具服务、自检客户端、生命周期编排 |
| OpenSSL CLI | `E:\GIT\Git\usr\bin\openssl.exe`，OpenSSL 3.5.5 | 生成临时 localhost 自签 RSA-2048/SHA-256 证书；Python ssl 链接 OpenSSL 3.5.10 |
| curl | Windows 自带 `C:\WINDOWS\system32\curl.exe`，curl 8.22.0，Schannel | 独立于 Python 的 TLS/HTTP 客户端证据；--cacert 层已验证，系统信任层被阻塞 |
| 证书存储工具 | Windows certutil（仅 `-user` 当前用户操作）；只读枚举另用 crypt32 | 不写 HKLM；仅测试证书、反读确认已清理 |
| 产品构建/运行 | Rust 工具链、产品实现、构建与 dist 产物由后续任务交付；t2 未构建、未运行任何产品代码或测试 | AC-01..AC-25 产品项未运行；本计划不虚构构建或测试结果；后续实测结论只写入 verification |

## 3. 测试分层与本次环境裁定

| 层 | 运行方式与对象 | 负责的验收重点 | 证据形式 |
| --- | --- | --- | --- |
| L0 离线自动化 | `cargo test --workspace`，mock 后端、临时数据目录、真实 DPAPI（仅临时目录） | 校验/规范化、错误映射、服务编排与归属、配置/密文容错、Debug 脱敏、CLI 用法/退出码；AC-01、04、12–15、17、19–22、25 | cargo 输出、测试名、断言摘要、退出码 |
| 本地夹具层（原 L1 的本地部分，现定位为 TLS/协议回归） | `tests/e2e/run_fixture_selftest.py` 启动本地 HTTPS WebDAV，Python ssl（显式 cafile）与 curl.exe（--cacert）访问；证书仅临时生成 | 夹具自检、协议方法/认证正反例、后续作为本地负例或 L0.5 集成目标；不直接产出产品 AC PASS | 自检逐项 PASS/FAIL、SHA-256、脱敏请求日志、清理报告 |
| L1 真实 WebClient 挂载 | 产品 CLI/GUI 通过 Windows WebClient 挂载到 W:/X:/Y: 空闲盘符，经真实 HTTPS | AC-05..AC-11、15–18、22、24、25 中依赖真实挂载/系统映射的运行时部分 | 产品 stdout/stderr/退出码、WNet/Get-PSDrive 查询、Explorer 观察、文件两侧哈希、前后 Z: 快照、清理输出 |
| L2 最终真实兼容性 | 队长授权的真实 123pan WebDAV，仅在随机专属临时目录做小规模操作，脱敏留证 | AC-26（并承载队长裁定的真实挂载 L1 实测路径） | 脱敏步骤记录、字节数/SHA-256、退出码、实际方法支持、Z: 清理前后对比 |
| 构建与静态门禁 | cargo fmt/clippy/build --release、可执行文件独立复制、源码审查 | AC-01、02、17、23 等 | 命令日志、产物列表/哈希、导入表、代码审查记录 |

### 3.1 环境裁定（2026-12-26，队长决策，必须如实写入最终报告）

1. 原计划在“当前用户受信任根存储”临时信任夹具自签证书，以便 WebClient 真实挂载本地夹具。实测 `certutil -user -addstore Root <临时证书>` 两次均未返回（25 秒、15 秒超时，脚本回收子进程），判断为触发确认/UAC 类交互对话框；只读枚举确认证书未写入。按纪律未尝试 HKLM、未切换 API 绕过确认。
2. 队长决定：**停止重试根证书安装**；本地夹具保持为 TLS/协议回归层（Python ssl + curl --cacert）；真实 WebClient L1/L2 改走用户明确授权的真实 123pan WebDAV。真实服务账号/密码仅运行时经环境/stdin 注入，绝不写入任何文件或以任何形式回显。
3. 因此：TRUST-01、SCHANNEL-01 记为环境阻塞；默认自检不触碰系统证书存储（`--windows-trust skip`），仅保留显式 `--windows-trust attempt` 供有人值守确认时手工使用。若最终环境仍无法让系统信任本地证书，依赖“本地夹具经 WebClient 挂载”的负例（如错误密码返回 401）应在 verification 中记为环境受限/未验证，不能用服务端 401 或 mock 结果替代真实产品结论。
4. 队长提到可另试无认证 HTTP `allow_http` 作为补充 L1，但不得替代 HTTPS 记录；t2 夹具只提供 HTTPS，无明文 HTTP 模式，此项如执行需另行设计且只标为补充。

## 4. 测试资产清单（`tests/e2e/`）

| 文件 | 职责 | 关键安全/清理约束 |
| --- | --- | --- |
| `dav_fixture.py` | 独立 HTTPS WebDAV 服务子进程（Python 标准库）；Basic 认证、多方法处理、内存锁表、脱敏访问日志 | 只绑定 127.0.0.1 与同端口 [::1]；只服务 --root 临时目录；合成密码只读自 --password-env；日志不含 Authorization/密码/请求体 |
| `fixture_env.py` | 生命周期与 Windows 环境助手：openssl 生成临时证书、certutil 当前用户 Root 安装/删除、crypt32 只读枚举、LocaleFixture 进程启停/就绪等待/幂等 close、只读盘符守卫 | 只允许 W:/X:/Y: 候选且绝不返回 Z:；只写 CurrentUser\Root；先终止进程/关端口再删证书、删临时目录；close 永不抛出并返回逐项报告 |
| `run_fixture_selftest.py` | 夹具自检编排：生成证书→可选临时信任→启动→Python 客户端矩阵→curl.exe Schannel 客户端→finally 清理与复核→PASS/FAIL/BLOCKED/SKIPPED 汇总 | 随机合成密码仅存内存/子进程环境/临时 netrc（随临时目录删除）；输出仅端口、路径、状态、哈希、脱敏日志结论；不打印密码/Authorization |
| `README.md` | 快速运行说明、参数、范围与限制入口 | 仅含合成测试说明，不含真实凭据 |
| `.gitignore` | 忽略本目录 Python 缓存 | 防止 __pycache__ 等生成物混入源码 |

常用命令（在仓库根执行；`-B` 与 `PYTHONDONTWRITEBYTECODE=1` 避免生成缓存）：

~~~text
:: 默认回归：不触碰系统证书存储，期望 PASS=48 FAIL=0 BLOCKED=0 SKIPPED=3 cleanup_ok=True，退出码 0
python -B tests/e2e/run_fixture_selftest.py

:: 仅有人值守可确认弹窗时显式尝试系统信任（本环境已知阻塞，不再重试）；期望退出码 0 但带 BLOCKED
python -B tests/e2e/run_fixture_selftest.py --windows-trust attempt

:: 要求 Windows 系统信任必须可用：若被阻塞/跳过则退出码 2
python -B tests/e2e/run_fixture_selftest.py --require-windows-trust

:: 可选把同一输出写入证据文件（位于暂存目录，脱敏后再摘录至 verification）
python -B tests/e2e/run_fixture_selftest.py --evidence-file <临时证据路径>
~~~

退出码：0 = 无 FAIL 且清理 ok（可含 BLOCKED/SKIPPED 环境项，结论行标明）；1 = 有 FAIL 或清理未通过；2 = 指定要求 Windows 系统信任但未获得。

## 5. 本地夹具实际范围（如实声明）

### 5.1 监听、TLS、证书

- 默认监听 `127.0.0.1:0` 由系统分配空闲高端口，并尝试在 `[::1]:同端口` 绑定 IPv6 回环（`IPV6_V6ONLY`，失败则仅 IPv4）；不监听外部网卡；自检就绪信息显示 ipv4=127.0.0.1、ipv6=::1。
- TLS：Python `ssl.SSLContext(PROTOCOL_TLS_SERVER)`，最低 TLS 1.2，加载临时 PEM 证书/私钥。
- 证书：Git OpenSSL 生成 RSA-2048、SHA-256、自签、有效期 2 天、`CN=WinWebDAV Local Fixture`、SAN 为 `DNS:localhost, IP:127.0.0.1, IP:::1`，含 CA:TRUE、keyUsage、EKU serverAuth，供本机测试直接作为受信叶证书。私钥只存在于临时目录并随清理删除。
- URL 约定：规范 URL（ADR §8.4 非根无尾斜杠）为 `https://localhost:<port>/dav`；集合列目录用带尾斜杠 `https://localhost:<port>/dav/`。主机名 localhost 由 SAN 匹配，不使用忽略证书校验。

### 5.2 认证

- 所有方法（含 OPTIONS）都要求 HTTP Basic over TLS；缺 Authorization、非 Basic 方案、非法 Base64/格式、未知用户、错误密码、空密码均返回 401 + `WWW-Authenticate: Basic realm="WinWebDAV Local Fixture", charset="UTF-8"`；比较使用常量时间；响应后关闭连接避免未读请求体污染。
- 夹具要求非空用户名与非空合成密码；密码每轮由 `secrets.token_urlsafe(24)` 生成，仅经环境变量传给夹具子进程并在测试客户端内存中使用；curl 通过临时 netrc 文件取凭据（AUTH-07 验证密码不在 argv）。真实产品密码绝不用于此夹具。
- 日志（启用时）字段：ts、method、target（截断清洗）、status、auth 标签（ok/missing/unsupported/malformed/bad）、bytes_out；不记录请求头、Authorization、密码、请求体或响应体。

### 5.3 方法矩阵（实际实现）

| 方法 | 实际行为 | 状态码要点 | 限制/说明 |
| --- | --- | --- | --- |
| OPTIONS | 认证后声明 DAV 1,2、MS-Author-Via: DAV、Allow/Public 全部已实现方法、Accept-Ranges | 200 / 未认证 401 | 不解析外部路径语义；不支持未认证 OPTIONS 探测 |
| PROPFIND | Depth 0/1/infinity；返回标准 DAV 属性 displayname、resourcetype、getlastmodified、creationdate、getcontenttype、getcontentlength（文件）、getetag、supportedlock、lockdiscovery | 207 / 不存在 404 / 非法 Depth 400 | 始终返回全部标准属性，不按请求体做属性筛选，不返回 Win32* 扩展属性；隐藏夹具内部 PUT 临时文件 |
| PROPPATCH | 解析 DAV:prop 子元素并回显 207 各属性 200 OK | 207 / XML 坏 400 / 不存在 404 | **兼容占位：不持久化任何属性修改** |
| GET / HEAD | 文件读取；HEAD 正确 Content-Length 无响应体；目录 GET 返回纯文本名称预览（非 PROPFIND 替代） | 200 / 404 / 416（Range 不可满足） | 支持单段 bytes Range → 206；多段或非 bytes 忽略按完整 200；非 WebDAV 文件锁/条件请求 |
| PUT | 新建或覆盖文件；先写隐藏临时文件 + fsync + 原子替换；支持 Content-Length 与 chunked | 新建 201 / 覆盖 204 / 父缺失 409 / 目标是目录或根 405 / 超限 413 | 请求体上限 128 MiB（仅夹具保护，不代表产品/WebClient 限制）；不支持 partial PUT、If-Match 条件写 |
| MKCOL | 创建集合；请求体必须为空 | 新建 201 / 已存在 405 / 父缺失 409 / 有请求体 415 | 不支持 MKCOL 扩展请求体 |
| DELETE | 删除文件；集合递归删除 | 204 / 不存在 404 / 根 403 | 测试只在夹具临时存储内；真实挂载测试仅删自己创建的随机临时目录 |
| MOVE | 移动文件或目录树；Destination 支持绝对 URL 或绝对路径；Overwrite 默认 T | 新位置 201 / 覆盖 204 / 目标存在且 Overwrite:F 412 / 源不存在 404 / 目标父缺失 409 / 自嵌套或同源 403 | 目录整体移动，不做跨存储；不强制锁令牌 |
| COPY | 复制文件；集合递归复制（总是 infinity，不实现 Depth:0 浅复制） | 同上；源仍存在 | 不复制扩展属性/备用流；不强制锁令牌 |
| LOCK / UNLOCK | 进程内咨询锁：非空 lockinfo 生成 urn:uuid 令牌，响应头 Lock-Token、Timeout: Second-3600 与 lockdiscovery XML；空体 + If 令牌刷新同一令牌；UNLOCK 有效令牌删除锁 | LOCK 200 / 刷新无效 412；UNLOCK 204 / 未知 409 / 缺头 400 | 仅兼容 Windows WebClient 写前 LOCK 的辅助行为；锁只存内存、重启丢失、不做真实超时强制、不校验写请求的 If 锁令牌、不为不存在的资源创建锁空文件；不宣称 RFC 4918 完整锁实现 |
| 其他 | POST、ACL、REPORT、SEARCH、BIND 等未实现，由基类返回 501；夹具不提供明文 HTTP、摘要认证、Kerberos/NTLM、代理、配额 | — | 非通用 WebDAV 服务器；仅覆盖本仓库测试所需子集 |

路径安全：只服务配置前缀（默认 /dav）；拒绝 `.`/`..` 段、反斜杠、冒号（ADS/盘符）、NUL；URL 百分号解码为 UTF-8；解析后必须仍在临时根内。自检 SAFE-01 显示编码穿越/反斜杠/ADS 探测均被拒绝且未泄露夹具根外文件。UTF-8 文件名在 PROPFIND href 中百分号编码、displayname 保留 Unicode。

## 6. 验收矩阵（AC-01..AC-26）

说明：状态列为 **产品验收状态**；t2 仅完成夹具与自检。“计划方法”中的 L0 用例由实现任务在 cargo 测试落地，L1 真实挂载按第 3.1 节裁定执行。任何一项只有在 `docs/verification.md` 留有实际运行证据才能改判。

| 验收 | 关联需求 | 计划验证方法与关键断言 | 证据 | t2 状态 |
| --- | --- | --- | --- | --- |
| AC-01 构建与质量门禁 | FR-17、NFR-06、NFR-08、M09、M10 | 在仓库根实际运行 cargo fmt --check、clippy --workspace --all-targets -- -D warnings、cargo test --workspace、cargo build --release、构建脚本复制；断言退出码、target/release 与 dist 两 exe 存在且与 release 产物一致 | 完整命令日志、退出码、产物列表与 SHA-256 | 未验证（Rust 实现未交付） |
| AC-02 独立 GUI 启动与版本 | FR-01、FR-17、NFR-01、NFR-05、NFR-08、M01、M09 | 把 dist/WinWebDAV.exe 单独复制到空临时目录无参数启动；窗口枚举/截图标题含 WinWebDAV 与版本；无控制台窗口；关闭后进程退出；winwebdav-cli --version 退出 0 且版本一致；导入表仅系统组件 | 窗口标题/截图、进程与导入表、版本输出 | 未验证 |
| AC-03 GUI 控件/键盘/DPI | FR-03、FR-05、FR-12、FR-13、NFR-05、M01 | GUI 实测 + UIAutomation/截图：控件齐全；ES_PASSWORD 掩码；Tab/Shift+Tab 可达主要控件并触发按钮；声明 DPI 感知；测试机缩放下中文不截断不重叠 | 截图、UIA 树/样式、操作记录 | 未验证 |
| AC-04 CLI 帮助/版本文法/用法错误 | FR-14、FR-15、NFR-04、NFR-08、M07、M08 | L0/黑盒：--help 列全命令选项/来源/退出码；--version 版本；未知命令/选项、缺值、互斥来源退出 2，stdout 空，stderr 为单行 ERROR\tUSAGE；未知 --password <哨兵> 不回显 | 捕获 stdout/stderr/退出码、脱敏哨兵断言 | 未验证 |
| AC-05 CLI stdin 挂载与 OS 可见 | FR-02、FR-10、FR-15、NFR-01、M02、M08 | L0 mock 验证编排；L1 真实授权服务：CLI mount HTTPS + --username + --password-stdin（合成或真实凭据仅运行时注入）到 W:/X:/Y: 空闲盘；退出 0，stdout 恰 MOUNTED\t<大写盘符>:\t<规范URL>；WNetGetConnection/Get-PSDrive 显示网络连接；新进程 list 显示 managed；关闭 CLI 后映射仍在；Z: 不变 | 脱敏命令、stdout/stderr、退出码、OS 查询、前后 Z: 快照 | 未验证；本地自签经 WebClient 挂载受 TRUST-01 阻塞（见 3.1） |
| AC-06 密码来源语义 | FR-08、FR-15、NFR-02、M05、M08 | L0 核心/CLI 边界：尾部单个 CRLF/LF/CR 去除、其余字符保留、env 不裁剪、缺 env/stdin 非 UTF-8 退出 2、省略来源为空密码；L1 真实服务用 --password-env 与 stdin 两条正路径（真实密码不记录），错误输入仅用合成/空密码 | 测试名、CLI 退出码/输出、脱敏证据 | 未验证 |
| AC-07 挂载盘文件操作矩阵 | FR-10、NFR-01、M02、M10 | 真实授权服务挂载后在专属随机临时目录内用标准 Win32 文件接口/资源管理器：列目录见预置或刚上传文件；读预置/刚写文件 SHA-256 一致；新建写、覆盖写后服务端哈希一致；建子目录两侧可见；删除文件/子目录两侧消失；MOVE/COPY 按服务实际支持记录，不支持注明未验证 | 两侧文件列表、字节数/SHA-256、操作返回、支持矩阵 | 未验证真实挂载；夹具协议层 MOVE/COPY 等已在自检 PASS（不代替产品） |
| AC-08 GUI 正常连接 | FR-01、FR-02、FR-03、FR-05、FR-10、NFR-05、M01、M02 | L1 真实授权服务 + GUI：填 URL/专用空闲盘/用户名/密码点连接；界面成功、列表标 managed；OS 存在映射；密码框全程不明文；外部 Z: 只读显示 external；截图脱敏 | GUI 截图/UIA、OS 查询、脱敏输出 | 未验证 |
| AC-09 GUI 刷新与只读外部保护 | FR-02、FR-09、FR-11、NFR-05、M01、M03 | GUI 外部改变测试映射（增/移）后刷新一致；选外部 Z: 时断开不可用或被拒；Z: 保持不变；关闭不崩溃 | 操作步骤、前后 WNet 查询、截图 | 未验证 |
| AC-10 GUI 断开与打开资源管理器 | FR-11、FR-12、NFR-05、M01、M02 | GUI 断开自己建立的托管映射后 OS 与列表消失；对已连接托管/存在盘符打开资源管理器枚举到该盘根窗口；不存在盘符给可读提示不崩溃 | 操作记录、前后 OS 查询、窗口枚举/截图 | 未验证 |
| AC-11 GUI 防重复与响应性 | FR-13、NFR-05、M01 | GUI 实测 + 服务调用计数/代码审查：提交后相关控件禁用/忽略重复直到结束，快速连点不产生第二调用/映射；不可达地址挂载期间消息循环可重绘/最小化/关闭，最终中文错误并可重试 | 操作记录、截图、调用计数、源码定位 | 未验证 |
| AC-12 配置与凭据语义 | FR-03、FR-04、FR-05、FR-16、NFR-04、M04、M05 | L0 mock 后端 + 临时数据目录：保存返回规范化 URL/trim 用户名/盘符偏好/has_saved_password；新实例可读；更新名称/盘符保留密文；更新 URL 或用户名清密文；删除清密文；未知 id PROFILE_NOT_FOUND；空/超长名 INVALID_PROFILE；排序稳定；无密文用 Saved 返回 SAVED_PASSWORD_UNAVAILABLE 且不调后端 | cargo 测试名与断言、临时文件检查（不含真实密码） | 未验证 |
| AC-13 URL 规范化与校验 | FR-06、FR-04 | L0 表驱动覆盖 ADR §8.4 全部标准样例（大小写协议/主机、默认端口省略、尾斜杠、userinfo/查询/片段/反斜杠/点段/非 ASCII 等拒绝）与错误码 | 测试名、表驱动样例结果 | 未验证（夹具规范 URL 约定仅作协议自检） |
| AC-14 HTTP 门禁 | FR-07、FR-15、NFR-02、M06、M07 | L0 mock：未 allow_http 返回 INSECURE_HTTP_NOT_ALLOWED 且不调后端；allow_http 成功时 warnings 含 InsecureHttp。CLI 黑盒：未允许退出 1；允许时 stderr WARNING\tINSECURE_HTTP\t...，实际成功或被策略阻止均如实记录；GUI 风险确认取消不挂载；不改注册表 | 测试输出、CLI 捕获、GUI 截图；补充 HTTP 仅标注 | 未验证（夹具默认仅 HTTPS，无明文模式） |
| AC-15 凭据负例与脱敏 | FR-08、FR-14、NFR-02、NFR-04、M05、M07 | L0 mock：空/全空白/控制字符用户名 INVALID_CREDENTIALS 不调后端；哨兵不泄露；空密码按空处理。L1 真实服务禁止错密码，因此产品“错密码→认证失败”只能依赖本地夹具挂载或如实记未验证；夹具侧已实测错/空/未知用户 401（服务行为，不等于产品映射）。失败后 GUI 可重试成功需真实正路径 | L0 断言、夹具请求日志 auth 标签、CLI 脱敏输出；真实服务不做错密码 | 未验证产品项；环境受限说明见 3.1 |
| AC-16 盘符负例与自动选择 | FR-09、NFR-04、M03 | L0 mock 覆盖非法输入 INVALID_DRIVE_LETTER、占用 DRIVE_IN_USE、D–Z 全占用 NO_FREE_DRIVE_LETTER、自动严格 Z→D 首空闲；CLI/OS：显式占用盘符（对 Z: 只做不会调用后端的负例，先审代码/先有 mock 证据）不改变原映射；真实自动挂载返回盘符操作前空闲、D–Z 且非 Z；本计划测试挂载只用 W:/X:/Y: | L0 测试、CLI 输出、GetLogicalDrives/WNet 前后快照 | 未验证；t2 只用只读位掩码确认 W/X/Y 候选，无映射操作 |
| AC-17 不可达与 WebClient 不可用 | FR-10、FR-14、NFR-04、M07 | L1：本地未监听端口 HTTPS 挂载失败退出 1，NETWORK_ERROR 或 MOUNT_FAILED 且 win32_code 非空，中文可读，不崩溃无残留记录/映射；服务/夹具恢复后重试成功（真实服务正路径或本地可达时）；L0 mock 1204/1062/服务诊断→WEBCLIENT_UNAVAILABLE；不停启服务 | CLI 捕获、mock 断言、WNet 快照 | 未验证（夹具端口关闭行为已自检，非产品） |
| AC-18 归属保护与卸载 | FR-02、FR-11、FR-14、NFR-03、NFR-04、M02、M03、M07、M08 | L0 mock：未托管/远程不匹配/remote_matches=false → NOT_MANAGED 且后端 disconnect 零调用；等价表示 true 可卸载；取消失败 UNMOUNT_FAILED 保留记录；NOT_CONNECTED 分支。L1：对托管真实测试盘 unmount 退出 0、stdout 恰 UNMOUNTED\t<盘符>、OS 消失记录移除、再次 NOT_CONNECTED；新进程 list/unmount 仍识别 managed。针对 Z: 的 unmount 负例须先有 mock 不调用证据并只读快照，若任何风险立即上报，绝不造成 Z: 变化 | mock 调用记录、CLI 输出、前后 WNet、托管状态文件、Z: 快照 | 未验证 |
| AC-19 配置容错 | FR-04、FR-16、NFR-04、M04 | L0 临时目录：损坏 JSON、缺必填字段、不支持 schema_version → CONFIG_CORRUPT 且原字节不变；不可写/不可读目录或只读文件 → CONFIG_IO；无 panic、无截断残留 | cargo 测试、原文件哈希、临时目录状态 | 未验证 |
| AC-20 错误模型稳定与 Debug 脱敏 | FR-08、FR-14、NFR-02、NFR-04、M05、M07 | L0 单测：21 个 ErrorCode::as_str 与 ADR 一致；CoreError Display 中文单行；Win32 映射表逐项；SecretString/PasswordSource/MountRequest/ProfileInput Debug 不含哨兵；所有结构化错误消息不含哨兵 | 测试名/断言、哨兵不出现证据 | 未验证 |
| AC-21 静态密码保护（真实 DPAPI） | FR-05、FR-16、NFR-02、NFR-04、M05 | L0 临时数据目录真实 DPAPI：不记住无 password 字段/无哨兵/无密文，has_saved_password=false；保存后密文二进制不含哨兵 UTF-8/UTF-16LE，config.json 无哨兵；新实例 Saved 解密传给 mock 后端与原密码一致；篡改密文 CREDENTIAL_PROTECTION_FAILED 提示重输不崩溃；取消/删除后密文移除；URL/用户名变化自动清除 | 测试输出、文件字节/存在性断言（只用合成哨兵）、DPAPI 实际往返 | 未验证 |
| AC-22 运行期脱敏 | FR-05、FR-08、FR-14、FR-15、NFR-02、M05、M07 | L1 CLI 用含哨兵合成密码经 stdin/env/--profile；argv/stdout/stderr/list 无哨兵；未知 --password <哨兵> 不回显；GUI 密码框不可读明文、标题/状态/错误/配置/托管记录无哨兵；源码/文档/证据扫描无真实凭据（排除测试内合成哨兵常量）。真实服务运行仅用环境/stdin，证据脱敏 | CLI 捕获与扫描、GUI UIA/截图检查、文件扫描；夹具层 AUTH-06/07 仅证明夹具自身日志与 curl argv 卫生 | 未验证产品项；夹具自检卫生项 PASS |
| AC-23 权限与系统无侵入 | FR-17、NFR-03、M01、M09 | 非管理员完整运行；源码审查无 HKLM/系统注册表写入、无服务/驱动安装或启停、无 WebClient 策略修改、无 net.exe/PowerShell 外部挂载；进程清单无提权要求；核对测试资产仅当前用户 Root 临时证书且无残留 | 代码审查记录、进程/注册表访问证据、清理输出 | 未验证产品项；t2 夹具仅尝试 CurrentUser Root（已阻塞且无残留），未改 HKLM/服务/注册表 |
| AC-24 测试清理与 Z: 不变量 | FR-11、NFR-03、NFR-07、M10 | L1 实测结束：本次临时盘映射均卸载、托管记录无残留、夹具进程退出、当前用户 Root 临时测试证书不存在（若原本无）、Z: 远程名前后逐字符一致且始终可查询；无测试生成物混入源码。t2 已实际验证夹具侧子集：进程退出、端口关闭、临时目录/私钥/netrc 删除、证书指纹不在 CurrentUser Root | 清理报告逐项、前后 Z: 快照、进程/临时目录/证书复核、git status | 产品映射/托管记录/Z: 前后对比未验证；夹具自身清理子集 PASS（见第 8 节） |
| AC-25 CLI 已保存配置路径 | FR-04、FR-05、FR-15、NFR-02、NFR-07、M04、M05、M08 | 隔离临时数据目录/APPDATA：保存密文后 mount --profile <ID> 无密码来源能由 core 解密并挂载，argv/stdout/stderr 无哨兵；无保存密码且无 stdin/env 覆写返回 SAVED_PASSWORD_UNAVAILABLE；覆写来源优先于已保存。成功真实网络挂载若本地证书仍阻塞则以真实授权服务或记为受限 | CLI 捕获、临时配置/密文断言、退出码、脱敏挂载证据 | 未验证 |
| AC-26 真实服务最终兼容性（L2） | FR-18、S8、NFR-01、NFR-02、M02、M10 | 仅在 L1/构建完成后按 requirements §8.3 对 `https://webdav.123pan.cn/webdav` 做一次最终验证：运行时经 stdin/env/已保存配置提供凭据；专用空闲盘符（W:/X:/Y:，非 Z:）；只在挂载根新建专属随机临时目录；目录内上传小文件→读回 SHA-256 一致→列表可见→重命名/MOVE/COPY 按实际支持记录→删除→确认消失→仅删本应用创建的临时目录→卸载测试盘符；Z: 与临时目录外数据不受影响；任何网络/权限/方法不支持如实记录最高步骤与阻塞。队长补充：真实服务同时承载 L1 真实 WebClient 挂载验证（成功挂载、资源管理器/Windows 可见、临时目录内列/传/读/重命名/删、新进程 list=managed、unmount 后映射消失、清理脱敏） | 仅脱敏证据：URL、盘符、临时目录/文件名、字节数/SHA-256、退出码、中文错误码/消息、方法支持表、清理前后 Z: 查询；严禁账号/密码/令牌/Cookie/Authorization/其他文件名 | 未验证（t6 执行；未连接真实服务、未探测或操作 Z:） |

## 7. 需求 → 验收反向覆盖索引

### 7.1 功能需求（FR-01..FR-18）

| 需求 | 覆盖验收 | 需求 | 覆盖验收 |
| --- | --- | --- | --- |
| FR-01 启动与主窗口 | AC-02、03、08、11 | FR-10 挂载 | AC-05、06、07、08、17、26 |
| FR-02 网络驱动器列表 | AC-05、08、09、18、26 | FR-11 卸载与归属保护 | AC-09、10、18、24、26 |
| FR-03 输入与配置选择 | AC-03、08、12 | FR-12 打开资源管理器 | AC-03、10、26（可见性） |
| FR-04 非敏感配置管理 | AC-12、13、19、25 | FR-13 状态与响应性 | AC-03、11 |
| FR-05 记住密码 | AC-03、08、12、21、22、25 | FR-14 错误呈现与恢复 | AC-04、15、17、18、20、22 |
| FR-06 URL 规范化 | AC-13 | FR-15 CLI | AC-04、05、06、14、15、22、25 |
| FR-07 HTTP 策略 | AC-14 | FR-16 数据完整性容错 | AC-12、19、21 |
| FR-08 凭据输入 | AC-06、15、20、22 | FR-17 单文件与依赖边界 | AC-01、02、23 |
| FR-09 盘符选择 | AC-09、16、18 | FR-18 真实服务兼容 | AC-26 |

### 7.2 非功能需求（NFR-01..NFR-08）

| 需求 | 覆盖验收 |
| --- | --- |
| NFR-01 兼容性 | 全部 AC 在目标环境实测；重点 AC-01、02、05、07、26；其他 Windows 版本仅设计目标 |
| NFR-02 安全与隐私 | AC-05、06、14、15、20、21、22、25、26；DPAPI/脱敏/HTTPS 均需实证 |
| NFR-03 最小权限 | AC-09、16、18、23、24；外部 Z: 只读、不写 HKLM/服务 |
| NFR-04 可靠性与数据完整性 | AC-11、12、15、16、17、18、19、20、21 |
| NFR-05 易用性与可访问性 | AC-02、03、08、09、10、11 |
| NFR-06 可维护性与质量门禁 | AC-01、20；L0 测试不依赖外网、不改真实映射；公共 API 文档审查随代码评审 |
| NFR-07 可测试性 | AC-01、12、19、25 与全部 L1 使用专用盘符/临时资产；t2 夹具自检支撑协议回归 |
| NFR-08 交付可复现性 | AC-01、02、04 |

### 7.3 必须项（M01–M10）

| 必须项 | 主要覆盖验收 |
| --- | --- |
| M01 原生 Win32 中文 GUI | AC-02、03、08、09、10、11、23 |
| M02 WebDAV 挂载与卸载 | AC-05、07、08、10、17、18、24、26 |
| M03 盘符选择与保护 | AC-09、16、18、24 |
| M04 连接配置 | AC-12、19、25 |
| M05 凭据保护 | AC-06、12、15、20、21、22、25 |
| M06 传输安全策略 | AC-05（HTTPS 默认）、AC-14、AC-26、NFR-02 相关证据 |
| M07 错误模型与中文提示 | AC-04、14、15、17、18、20、22 |
| M08 有限稳定 CLI | AC-04、05、06、14、15、18、25 |
| M09 单文件主程序与独立 CLI | AC-01、02、23 |
| M10 测试与文档 | AC-01、07、24、26 与 verification/README 完整性审查 |

## 8. t2 夹具自检实际结果与清理证据

运行日期：2026-12-26（UTC 13:54–13:55）。全部命令在仓库根以当前非管理员用户执行；未运行任何产品 Rust 构建/测试、未连接真实服务、未查询或操作 Z:、未写 HKLM/服务/WebClient 策略。

### 8.1 运行记录

| 运行 | 命令（摘要） | 实际结果 |
| --- | --- | --- |
| A. 显式尝试当前用户 Root（队长决策前的一次性记录） | `python -B tests/e2e/run_fixture_selftest.py --windows-trust attempt`（当时为默认行为；输出存于进程外 TEMP，已清理） | 退出码 0；PASS=49 FAIL=0 BLOCKED=2 SKIPPED=0 cleanup_ok=True；RESULT=PASS_WITH_BLOCKED_ENV。port=6094，ipv4=127.0.0.1，ipv6=::1，TLS=OpenSSL 3.5.10；证书本地生成 SHA-256 F2ECE1C4…4B9B86（仅该临时证书，已随目录删除）。TRUST-01：certutil -user -addstore Root 15 秒超时（此前独立尝试 25 秒同样未返回）。SCHANNEL-01：不带 --cacert 的 curl 探测 rc=60、http_code=000（证书未入系统存储）；随后带 --cacert 的 CURL-01..03 全部 PASS。CLN-03 回读 present_after=False。 |
| B. 队长决策后的默认回归 | `python -B tests/e2e/run_fixture_selftest.py`（默认 --windows-trust skip，不触碰系统证书存储） | 退出码 0；PASS=48 FAIL=0 BLOCKED=0 SKIPPED=3 cleanup_ok=True；RESULT=PASS_WITH_SKIPPED_ENV。port=2681，TLS 同上；TRUST-01、SCHANNEL-01、CLN-03 因按参数未触碰系统存储而 SKIPPED；其余 48 项全部 PASS。 |

### 8.2 逐组 PASS/FAIL 证据摘要（运行 A/B 内容一致，信任相关项按模式不同）

| 组别 | 实际观察（PASS 项） |
| --- | --- |
| ENV-01..03 | openssl 生成证书，subject/issuer=CN=WinWebDAV Local Fixture，有效期 2 天，指纹可读；盘符守卫只读探查候选 W/X/Y，当时均空闲，未创建映射；夹具子进程就绪，仅监听回环 127.0.0.1/[::1]，前缀 /dav |
| TRUST-01 | A：BLOCKED（stage=add，timed_out=True，certutil -user -addstore Root 15 秒未返回）；B：SKIPPED（未尝试安装） |
| TLS-01 / OPT-01 | Python 客户端用夹具证书 cafile 验证 TLS 并带 Basic 认证 OPTIONS：200，TLS=OpenSSL 3.5.10；DAV=1, 2、MS-Author-Via=DAV、Allow 含 12 个方法 |
| AUTH-01..06 | 无凭据 401 且带 Basic 质询；错误密码 401；正确用户名空密码 401；未知用户 401；非 Basic 401；脱敏请求日志不含合成密码明文/Authorization（日志标签 ok/bad/unsupported 等） |
| PF-01..02 | PROPFIND Depth:1：根 207 含 /dav/ 与预置 seed.txt（23 B）及 getlastmodified；新建后区分集合 /dav/cases/ 与文件 /dav/cases/hello.txt，getcontentlength=414 |
| MKCOL-01..02 | 创建集合 201 且磁盘目录出现；重复 MKCOL 405 |
| PUT-01..03 | 新建 201，服务端 414 B SHA-256 a70a0196…9252fc 与上传一致；覆盖 204，第二版 253 B SHA-256 ee63b8ee…4553；Transfer-Encoding: chunked 上传 201，2073 B SHA-256 702c3b31…c7c9 服务端/下载一致 |
| GET-01..02 / HEAD-01 | 下载逐字节与 SHA-256 一致；单段 Range 返回 206、Content-Range bytes 0-15/414、16 B；HEAD 200、Content-Length=414、无响应体、带 ETag |
| MOVE-01 / COPY-01..02 / TREE-00..04 | MOVE 到绝对 URL Destination：原路径 404、新路径 200 且哈希一致；COPY 生成独立副本双方一致；Overwrite:F 原存在返回 412；集合嵌套创建→COPY 递归复制→MOVE 整树（旧目录消失新内容在）→DELETE 递归删除磁盘消失；原始目录删除成功 |
| LOCK-01..03 / UNLOCK-01..02 / PROPPATCH-01 | LOCK 200 带 Lock-Token urn:uuid:… 与 Timeout=Second-3600，XML lockdiscovery 令牌一致；PROPFIND 可见活动锁令牌；空体 If 刷新 200 同令牌；UNLOCK 有效令牌 204、未知令牌 409；PROPPATCH 对 Win32LastModifiedTime 回显 207/200 OK（仅兼容占位） |
| PUT-03 / UTF8-01 / SAFE-01 | chunked 已列；UTF-8 文件名 PUT 201、GET 200、PROPFIND href 百分号编码且 displayname=测试-文件.txt；路径探测 /dav/%2e%2e/outside-secret.txt、/dav/cases/%2e%2e/%2e%2e/outside-secret.txt、/dav/..%5coutside-secret.txt、/dav/cases/hello.txt::$DATA 全部 404 且未泄露夹具根外文件 |
| SCHANNEL-01 / CURL-01..03 / AUTH-07 | A：不带 --cacert 的 curl.exe rc=60 http_code=000 → BLOCKED（系统不信任）；B：SKIPPED。curl.exe --cacert：PUT 上传 201，2073 B（含 0x00..0xFF 全字节与 UTF-8 尾）SHA-256 与磁盘/下载一致；PROPFIND Depth:1 返回 207 并列出 /dav/curl-upload.bin（2073 B）与目录；GET 下载 200 哈希一致。AUTH-07：密码只在临时 netrc，不在 curl argv |
| DELETE-01..03 | 删除文件/curl 上传文件 204，随后 GET 404 且磁盘消失；删除不存在资源 404 |
| CLN-01..05 | 运行 A：进程已退出（started=True，exit_code=1 为 Windows terminate 结果，process_exited=True）、port=6094 关闭连接被拒绝、User Root 无夹具证书（sha1 D76466CC…C6C9 present_after=False post_close_probe=False）、夹具临时目录（私钥/合成密码 netrc/测试数据）removed=True、cleanup_report.ok=True；运行 B 同类通过，CLN-03 因未触碰为 SKIPPED，port=2681 关闭、临时目录 removed=True |

### 8.3 独立清理复核（自检进程之外）

- Windows 进程列表查询：无 certutil.exe 残留、无夹具 Python 进程残留。
- 当前用户 Root 只读 crypt32 枚举：测试证书指纹 D76466CC1A82D80501A9FCA9DBF32082C9D5C6C9（运行 A）与 A744F86D8F45065BC0743F257AE610BBC328C817（早期快速验证）均不存在；未能也不曾写入证书，因此无系统存储残留。
- %TEMP% 无 winwebdav-fixture-* 目录残留；仓库 tests/e2e 无 __pycache__ 或生成数据；自检临时输出位于进程外 TEMP，摘录后删除。
- 结论：夹具自身清理可验证通过。产品映射、托管记录、真实账号临时目录、Z: 前后不变仍需 t6 实测，当前不写成 AC-24 通过。

## 9. 真实授权服务验证流程（t6 执行；本计划不记录任何账号/密码）

1. 前置：构建/CLI 可用；队长提供运行时授权凭据（只存于验证进程环境/stdin，不写入命令回显、脚本或配置文件；如用保存密码路径仅走产品临时数据目录 DPAPI，并在清理时删除）。
2. 只读快照：查询当前网络驱动器，记录 Z: 远程名（脱敏仅保留是否一致结论或原样比对哈希）；选出 W:/X:/Y: 中空闲且非 Z: 的专用盘符。禁止使用 Z: 或其它占用盘符。
3. 正路径：用运行时密码来源执行 CLI 挂载真实 HTTPS URL；记录退出码与固定格式输出；用 WNet/Get-PSDrive/Explorer 验证网络驱动器可见；新进程 list 应为 managed 且不打印密码。
4. 临时数据边界：仅在挂载根创建本次专属随机目录 WinWebDAV-E2E-<随机串>；不列出/读取/修改/删除任何已有文件或目录；不在根或他人目录写入。
5. 目录内操作：上传小测试文件（字节数/SHA-256）；读回校验一致；列目录仅观察本临时目录内自建文件；重命名/MOVE、COPY、删除逐项记录实际服务支持与结果；不支持的项注明“服务/系统不支持，未验证”，不伪造。删除只针对本应用创建的文件/目录。
6. 卸载：新进程执行 unmount 专用盘符，记录退出码、stdout 与 OS 映射消失；再次 list 不含该测试盘；只清理本应用记录。不得对真实账号尝试错误密码、不得强删或重试到锁定；若出现兼容性问题，记录脱敏错误码/Win32 码与步骤后停止并报告队长。
7. 清理 finally：确保无自建临时目录、无测试映射、无临时配置/密文、无进程；复核 Z: 远程名与开始时逐字符一致且可查询。所有证据脱敏后写入 verification，绝不包含真实凭据、Cookie、令牌、Authorization 或其他个人文件名。

## 10. 风险、阻塞与待决事项

| 项 | 当前状态/影响 | 处置 |
| --- | --- | --- |
| 当前用户 Root 临时信任自签证书 | 阻塞：certutil 安装被确认弹窗阻塞未生效；Windows Schannel 不信任夹具证书，WebClient 无法据此挂载本地夹具 | 队长裁定不再走根信任；本地夹具保持 --cacert/Python ssl 协议回归；最终报告记环境阻塞；不绕过、不再重试安装 |
| 本地夹具承载的产品挂载类 AC | 受上项影响，AC-05/07/08/09/10/15/16/17/18/24/25 中依赖真实挂载的本地部分无法在本环境直接实测 | 真实授权服务承担 L1/L2 正路径；错密码等不能对真实账号做的负例依赖 L0 mock + 代码审查，仍无法实测的产品行为在 verification 记未验证/受限 |
| 真实服务可用性/方法支持 | 未探测、未验证；网络、账号权限、服务端 MOVE/COPY/DELETE/属性行为未知 | t6 按第 9 节一次性脱敏执行，实际结果记录，不预写通过 |
| 夹具非完整 WebDAV | 无 Win32* 属性、无属性持久化、锁为咨询式、COPY 无浅复制、无明文 HTTP | 已在第 5 节声明；若后续 E2E 发现 WebClient 需要特定扩展可在 e2e 前维护 tests/e2e 并重跑自检；不把夹具能力冒充产品能力 |
| GUI 自动化环境 | 需要可交互桌面、当前 DPI 截图与 UIA；尚未执行 | t5/t6 在用户会话中运行并脱敏截图 |
| 真实凭据卫生 | 队长通过团队消息下发真实凭据，会留存在 .agent-teams 团队状态（非本任务可改） | 已提醒队长交付前排除/清理 .agent-teams；本文档、tests/e2e 与后续证据不含任何真实账号密码；verifier 消息不回显凭据 |

## 11. 执行顺序与准出条件

1. 实现阶段（t3–t5）：跑通 L0 与构建门禁 AC-01/04/12–14/19–22/23 的静态部分；任何公共 API 变更按 ADR/需求流程处理。
2. 夹具维护：如真实 WebClient 需要额外属性/方法，仅扩展 tests/e2e 并重跑默认回归（不重试根证书安装）；保持默认不触碰系统存储。
3. t6 验证：先在真实授权服务完成挂载/临时目录业务操作/卸载/清理与 Z: 不变量，得到 AC-05..11、15–18、24–26 中可实测项的实际结论；不能实测的项写明原因。
4. 撰写 docs/verification.md：逐条 AC 状态、实际命令与脱敏证据、未验证/阻塞与最高完成步骤；任何 FAIL 列复现与影响，不由测试调整预期掩盖。
5. 准出：AC-01..AC-25 适用项全部 PASS 且无阻断/主要未关闭缺陷；AC-26 单独报告；未验证项如实列入 verification 与 README 已知限制。最终发布结论由独立评审依据证据给出，实现者/验证者不把自己的实现标为评审通过。
