# WinWebDAV v2 独立评审报告（t11 / reviewer）

> **t11-R 复审最终结论（2026-12-27 14:58，对重打包最终产物，当前有效）**：对最终三件 GUI a2704bd7…（3,103,232 B）/ CLI f064eea7…（2,791,424 B）/ Setup baf4d56a…（4,605,077 B）、最终源码（246 tests）与 README 8f725a62… 的技术整改复审：**M1–M4 关闭，BLK-02 关闭**；**整体发布 verdict 仍为 needs_revision（不放行对外发布）**，剩余阻断仅为外部合规/治理项 **BLK-01（LGPL 对应源码/重链接材料在评审时尚未实际交付）**、**BLK-03（发布物未签名、正式管理员安装未验收）** 及列明的最终产物未验证项。详见 **§10**。§1–§9 是 13:25–14:17 的初始评审/阶段跟踪，仅为历史记录；其中对旧 f914…/d33…/2876…、旧 README 811f… 及中间候选 e5c1… 的结论不适用于新最终产物。

- 评审对象：最终交付树 E:\Git Fork\Win-webdav，产品版本 0.2.0；证据快照为 2026-12-27 13:25–13:45（Asia/Shanghai，Windows 11 x64，非管理员会话）。
- 评审身份与边界：reviewer 独立审查 ADR-0003、requirements-v2、最终源码、verifier 报告与交付物；只新增本文件，不修改产品、测试、README、LICENSE、vendor、安装器或 verifier 报告；不批准自己写的实现。
- 凭据边界：评审不接触真实 123pan 凭据，不访问真实服务；实际运行的 CLI 检查只使用临时隔离 APPDATA，不写真实 HKCU Run、不触碰既有网络映射。
- 工具限制说明：本会话的 run_code 未提供 agent_teams_claim_task/update_task/send_message 绑定，无法写入团队任务状态；评审结论以最终答复和本文件交付给队长记录。

## 1. 结论

**结论：需修改（needs_revision），不能给 PASS。**

这不是因为构建或既有测试失败：评审独立复跑 fmt、clippy -D warnings、workspace 全部 230 项测试、离线锁定 release 构建均为 exit 0，最终 dist 三件哈希与独立复算一致，PE 延迟加载/无动态 CRT 与载荷锁定 12/12 也成立。主路径（默认 WinFsp、WebClient 回退、2A 外部文案、托盘/关闭、安装器脚本）的工程实现总体扎实，t9 证据质量较高。

不能 PASS 的原因有三类：
1. **发布合规阻断**：winfsp / winfsp-sys 为 LGPL-3.0-only 且被静态链入 exe，但交付时安装包不含对应源码/可重链接材料，NOTICES 指向的 GitHub 仓库在评审时仅有 Initial commit，全部 v2 源码仍未跟踪未提交；AC-V2-30 的“发布物源/对象可满足 LGPL 对应源码提供”未满足。另 CLI 的帮助/版本与二进制均无 WinFsp 完整版权句/链接，可能不满足 FLOSS 例外“user-interface”条件；GUI 第三行“本项目 WinWebDAV 以 MIT 许可证发布”在静态链接 LGPL crates 时至少需要更精确表述。三个发布物均未 Authenticode 签名，正式管理员安装/真实 msiexec 未被任何人实跑。
2. **主要代码缺陷（不因二进制冻结而消失）**：2A 配额解析除已知 D2 外还存在命名空间不校验、子响应配额可被当成卷容量、只取首个 200 propstat、Rust parse 接受加号等与 ADR §6.1 的偏差；set_file_size 在仅设置 allocation size 且缩小值时实际截断远端文件；Range 读取遇 200 无界读入整包且 206 不校验 Content-Range/长度；卸载失败路径先删所有权表项，导致重试退出可能被误报为 clean。
3. **验收证据缺口**：真实 HKCU Run 写入、WebClient 经盘符读写内容、正式管理员安装/真实 msiexec、真实 5C WinFsp 成功重挂等仍属未验证或仅团队/夹具证据；不得宣称全部 AC 通过。D2 本身可作为已披露的低影响已知偏差接受，但不能覆盖上面更宽的 M1。

若只做不对外分发的内部技术预览，可由发布负责人书面接受未签名、未验证项与法务风险后限定范围使用；作为对外发布/交付结论，本评审给 needs_revision。

## 2. 评审实际复跑的关键检查

| 检查 | 实际命令/方法 | 结果 |
| --- | --- | --- |
| 工具链 | export PATH=$HOME/.cargo/bin:$PATH；cargo/rustc --version；rustup show active-toolchain；cargo fmt/clippy --version | cargo 1.101.0 (6b5fa4792 2026-12-16)；rustc 1.101.0 (4fe83d837 2026-12-22)；active 1.101.0-x86_64-pc-windows-msvc（rust-toolchain.toml 覆盖）；rustfmt 1.12.0-stable；clippy 0.1.101 |
| 格式 | cargo fmt --all -- --check | exit 0，无输出 |
| Lint | cargo clippy --workspace --all-targets --locked --offline -- -D warnings | exit 0（Fingerprint 缓存，Finished dev 0.64s） |
| 测试 | cargo test --workspace --locked --offline | exit 0；230 passed / 0 failed / 0 ignored：app 103；cli 7+15+1=23；core 37+10+10+21=78；fs 23+3=26 |
| Release 构建 | cargo build --workspace --release --locked --offline | exit 0（0.31s 缓存）。target/release/WinWebDAV.exe=c4aa3f3823317fe86da0d24a97f2be33b32181519a3174d593ddeb903532b35b ≠ dist f914…（同 3,049,472 B）；target/release CLI=d33… 与 dist 相同。支持 verifier O4；最终发布身份只能绑定 dist f914… |
| PE 审计 | python -X utf8 tests/v2/lib/pe_audit.py dist/WinWebDAV.exe dist/winwebdav-cli.exe（verifier 自写只读解析器） | GUI：WINDOWS_GUI，常规导入 winfsp=false，delay=[winfsp-x64.dll]，动态 CRT=[]，常规导入条目 18；CLI：WINDOWS_CUI，常规 winfsp=false，delay=[winfsp-x64.dll]，动态 CRT=[]，原始条目 12（KERNEL32.dll 大小写重复，去重 11） |
| CLI 基本运行 | 临时 APPDATA=$(mktemp -d) 运行 dist/winwebdav-cli.exe --version 与 status；结束删除临时目录 | --version 输出 winwebdav-cli 0.2.0 exit0；status 首行 WINFS available 2.2 exit0；临时 APPDATA 为空无残留 |
| 载荷锁 | 自写只读 Python 按 installer/payload-lock.json 的 payloads 逐项重算源路径大小/SHA-256 | 12/12 OK：GUI/CLI/MSI/LICENSE/WinFsp LICENSE/LGPL/GPL/MIT/Apache/Unicode/NOTICES/INSTALL |
| 代码签名 | PowerShell Get-AuthenticodeSignature -FilePath dist/…（4 文件） | dist WinWebDAV.exe、winwebdav-cli.exe、WinWebDAV-Setup.exe 均 NotSigned；vendor/winfsp/winfsp-2.2.26323.msi Valid |
| Rust 整数解析事实 | rustc 编译并运行临时程序（%TEMP% 下，用后删除）打印 "+100".parse::<u64>() | Ok(100)，证明 dav.rs 使用 str::parse::<u64> 不等于 ADR 的“全部字符为 ASCII 数字” |
| 交付物/文档哈希 | sha256sum、stat；多次复查 | 评审结束时 dist GUI f914478f…9355e、CLI d33a1743…f29c、Setup 2876a993…e86f1、MSI 36ce01f9…7e19 未变；README 最终 811fb71c…3570（123,742 B/822 行）；docs/verification-v2.md 最终 f6c69757…3aa7（82,167 B/408 行） |

评审**没有**重跑 scripts/build.ps1、scripts/build-installer.ps1/ISCC（避免覆盖冻结 dist/Setup）、正式安装器、真实 WinFsp E2E 探针、真实服务或 GUI 探针；这些依赖 verifier/t8 证据与本次静态/代码审查。target/release 重建物与 dist 的差异已由 O4 披露，评审不将其视为功能缺陷，但也不以重建物替代 dist 做验证。

## 3. 需求与 AC-V2 对照（评审独立判定）

说明：下表是 reviewer 基于源码、verifier 证据与自身复跑的判定，不等同于 verifier 自述。PASS（受限）表示主路径成立但证据仅夹具/L0/团队证据或有列明的边界缺陷；未验证不折算为 PASS。

| AC-V2 | reviewer 判定 | 依据/差异 |
| --- | --- | --- |
| AC-V2-01 | PASS（工具链/测试门禁）；打包脚本未由 reviewer 重跑 | fmt/clippy/test/release build 独立 exit0；dist 哈希独立复算；target GUI 与 dist 仅元数据差（O4）；旧 96 项未逐名 diff |
| AC-V2-02 | PASS | MountMode 默认 WinFsp、精确小写 parse、ui.json/CLI 默认/5C 按记录由源码与 230 测试覆盖；CLI 实测 status/version |
| AC-V2-03 | PASS（受限） | 源码无静默 fallback，fs/core 映射一致；但 verifier 明言未在真实缺 DLL 环境启动 GUI/CLI 验证该错误分支，仅 PE+L0；不应当作完全实机通过 |
| AC-V2-04 | PASS | 独立 PE 审计两 exe delay-load winfsp-x64.dll，无动态 CRT；status 实测 WINFS available 2.2；FspVersion 2.2 检查源码；2.1/缺失分支仅 L0 |
| AC-V2-05 | PASS | fs 26 + core 78 等 API/错误/脱敏/选盘/所有权 L0 通过；reviewer 阅读公开导出与错误映射 |
| AC-V2-06 | PASS（受限） | 选盘 Z→D、D..=Z、占用检测源码与测试；verifier L1 选 Y: 实测；reviewer 未实机重跑 |
| AC-V2-07 | PASS（受限，见 M4） | 自有盘 Ctrl+Break 卸载与外部 NOT_MANAGED 有 L1；但 Failed/UnmountFailed 在 remove 后失败的重试语义有缺口 |
| AC-V2-08 | PASS（受限） | 默认 WinFsp 实挂 Y:、Shell 此电脑 Local Disk/WMI 本地固定盘等团队/verifier L1；Get-Volume 不列出，真实 123pan 仅团队证据 |
| AC-V2-09 | PASS（受限） | L1 写/覆盖截短/子目录/改名/删除三方哈希；真实 123pan 写仅团队证据；507/断网/并发仅 L0；M2/M3 为代码边界缺陷 |
| AC-V2-10 | PASS | core v2 公共类型/方法/账本与 mock 测试通过，源码核对 v1 仅追加 |
| AC-V2-11 | PASS（受限） | 校验顺序/警告/Saved 脱敏 L0；实际 --allow-http 警告与隔离 APPDATA；真实 DPAPI Saved 5C 未实机 |
| AC-V2-12 | PASS（受限，见 M4） | unmount 矩阵与 L1 成功路径；M4 的失败后表项丢失使“保留供重试”不成立 |
| AC-V2-13 | PASS（受限） | list_drives 源码：自有 WinFsp Mounted + WNet 外部合并、refresh 失败保留旧快照；verifier 未实机混合驱动 GUI/list |
| AC-V2-14 | **未完全满足（需修复 M1/D2）** | 对外固定文案与 Known/Unknown 外部行为在夹具通过；但 dav.rs parse_multistatus 的命名空间、根优先、多 propstat、严格数字分类与 ADR §6.1 不符，D2 只是其中一部分；原“纯 PASS”不成立 |
| AC-V2-15 | PASS（受限） | 受控 Known 夹具 CLI/PowerShell/WMI 值正确；Unknown 0/0 哨兵；真实服务 Known 不可得；写后刷新仅 L0/实现 |
| AC-V2-16 | 未验证（真实服务未独立） | 真实 123pan Unknown 文案/卷信息/写入为队长运行时团队证据；本地夹具 Unknown 与 CLI 文案成立 |
| AC-V2-17 | PASS（受限） | 托盘/关闭/恢复/TaskbarCreated/退出 UIA/消息探针（首轮一次 tray 暂态失败后单项及全量通过）；非物理输入，未真实 Explorer 重启 |
| AC-V2-18 | PASS | 8/8 探针场景重跑；取消/最小化/直接关闭/默认取消/记住/恢复/损坏或只读 APPDATA；消息层而非物理鼠标 |
| AC-V2-19 | PASS（受限） | corrupt/unavailable/readonly ui.json 探针与 L0；失败不谎报；真实磁盘满/权限拒绝注入未做 |
| AC-V2-20 | 未验证 | 真实 HKCU Run 写/删/重启重读未执行（verifier 脚本被工具策略拒绝）；reviewer 审阅 FFI 实现认为逻辑合理但只读默认值 absent，未实机写入 |
| AC-V2-21 | PASS（受限） | --minimized-to-tray 实际隐藏+托盘存活+恢复后关闭仍询问；NIM_ADD 失败回退仅代码/单测；未与真实挂载组合 |
| AC-V2-22 | PASS（受限） | 资格/顺序/失败保留/三清理一保留有 fake core 探针与 L0；真实 WinFsp 成功 5C 与真实 DPAPI Saved 未端到端 |
| AC-V2-23 | PASS（受限） | fake core WinFsp 失败非阻塞、状态可见、不回退、记录保留、无 mounts；真实网络/DPAPI 失败仅 L0 |
| AC-V2-24 | PASS（受限） | 普通启动不触发、clean 退出清记录、会话结束保留有探针/L0；真实自动挂载成功后 upsert/显式卸载移除仅 L0/fake |
| AC-V2-25 | PASS | CLI 23 项合约测试与 reviewer --version/status 实测；主要输出/退出码/脱敏符合 |
| AC-V2-26 | PASS（受限） | WinFsp 三行输出、单一 HTTP 警告、前台常驻、Ctrl+Break UNMOUNTED exit0 与 NOT_MANAGED 实测；Ctrl+C/UNMOUNT_FAILED/真实不可用 status 非 0 未独立实测 |
| AC-V2-27 | 未验证（部分） | --mode webclient 挂载/列出/WNet/快捷方式/mounts/卸载 17 项通过；经盘符读内容被 Windows 报找不到（PROPFIND207+GET200），读写未验证；真实服务 WebClient 未测 |
| AC-V2-28 | PASS（受限） | Setup 2876… 哈希/大小、payload 12/12、原始 MSI 哈希、.iss 固定哈希与未修改 MSI；正式 Setup 内嵌 MSI 字节未由 reviewer/verifier 独立解包，依赖 t8 沙箱变体回归（沙箱 Setup 哈希 9dc1…≠正式包） |
| AC-V2-29 | 未验证（仅沙箱/团队证据） | 正式管理员安装/升级/卸载/真实 msiexec/WinFsp缺失安装未执行；sandbox lowest 变体不等同正式包；需按 INSTALL §9 人工验收 |
| AC-V2-30 | **不满足（发布阻断 BLK-01/02）** | GUI f914/README 811fb/INSTALL/NOTICES 文本与许可文件齐全、GUI 真实读回句+链接；但 LGPL 静态链接对应源码/可重链接材料在评审时不可得（仓库未发布），AC 明文要求未满足；CLI UI 无 WinFsp 句/链接；WINFS 版权声明与 MIT 表述需法务确认 |
| AC-V2-31 | PASS（受限） | v1 旧回归在 230 内、WinFsp 不写 mounts、WebClient schema 可读；真实旧 APPDATA 复制升级/旧映射未由 verifier 实机 |
| AC-V2-32 | PASS（受限） | verifier 最终卫生重扫 138 文本未分类可疑 0、残留清理；reviewer 未获真实凭据故不能做真实值字面扫描，仅审阅结构/日志可见无凭据；错误脱敏源码成立 |
| AC-V2-33 | 文档部分 PASS（受限）；最终结论 needs_revision | README 最终 811fb… 17 章、70 链接、D2/O3/O4/未验证/许可风险如实；报告最终 f6c697… §13/§14 分层保留并更正计数；最终 t11 结论不是 PASS，故不得表述为发布通过 |

计数（reviewer）：相对 verifier 最终纯 PASS13/受限16/未验证4/FAIL0，本评审把 AC-V2-14 从通过类移入“未完全满足”，把 AC-V2-30 从受限 PASS 改判为不满足/阻断（AC 明文含源码/对象可得性），AC-V2-03 降为受限。其余同意 verifier 的证据范围。FAIL0≠全部通过，受限/未验证仍不足以给发布 PASS。

## 4. 问题分级

### 4.1 阻断（发布前必须关闭）

**BLK-01 LGPL-3.0-only 对应源码/可重链接材料未随交付可得（法律/发布阻断；AC-V2-30）。**
- 事实：Cargo.lock 中 winfsp 0.13.3+winfsp-2.1 checksum ab763d…；vendor/winfsp-sys/Cargo.toml license=LGPL-3.0-only、version 0.12.2+winfsp-2.1，项目使用本地修改版（NOTICES 自述移除 build-dependencies、改 build.rs）。README §15.3 与 THIRD-PARTY-NOTICES 自认 exe 静态链接两 crates、安装包本身只带二进制/声明不含完整源码归档。
- 交付状态：git log 只有 c4d6bd5 Initial commit，main 跟踪 origin/main；git status 显示全部 v2 源码、README、vendor/winfsp-sys、安装器脚本与资产为未跟踪/未提交。NOTICES 指向 https://github.com/qfmc7040/Win-webdav 与本地路径 E:\Git Fork\Win-webdav；前者在评审时不可能含最终 v2 对应源码，后者只是开发机路径，不是给收件人的源码提供。
- 影响：LGPLv3 静态链接的 Combined Work 要求向收件人提供 Minimal Corresponding Source 与可重新链接的 Corresponding Application Code/安装信息（或采用合规共享库机制）；仅列上游 URL、通知与“可联系索取”的意图，在未实际发布仓库/未附源码归档或有效书面要约时不足以满足。GUI 第三行与 NOTICES 宣称“本项目以 MIT 发布”也不能消除 LGPL 对整份二进制分发的要求。
- 必须修复：把最终源码（含 vendor/winfsp-sys 修改、Cargo.lock、.cargo/config.toml、rust-toolchain.toml、构建与安装脚本、许可/声明源）提交并公开到稳定带版本/标签的仓库，确认匿名可访问且与 f914/d33/2876 对应；同时提供符合 LGPLv3 §4 的源码/对象或重链接材料（或由法务确认并改采合规共享库/商业许可）；更新 README/NOTICES 的对应关系并保留可核验哈希/归档。若改变安装器内容，必须重出 Setup 并重验哈希；仅推送源码也需新的 release 记录。若只内部使用不分发，应由发布负责人书面记录该限定。

**BLK-02 WinFsp FLOSS 例外的 UI 声明在 CLI 上缺失，且 GUI 的 MIT 表述需与 LGPL 一致（合规阻断，待法务或修复）。**
- vendor/winfsp/LICENSE.txt 例外条件 2 要求软件“Includes the copyright notice ‘WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos’ and a link to the WinFsp repository in its user-interface and any user-facing documentation”。GUI 主窗口 f914 实读三行合规，README/INSTALL/NOTICES 含完整句+链接。但 dist/winwebdav-cli.exe 与源码 winwebdav-cli/src/main.rs 的 HELP/输出无版权句、无仓库链接（verifier license-strings 扫描 CLI 两项均 False；reviewer grep 0 命中），CLI --help/--version 是随产品分发的独立用户界面。
- GUI 第三行与 NOTICES 用“本项目 WinWebDAV 以 MIT 许可证发布”；项目自有源码为 MIT 且不否认第三方许可，但静态链入 LGPL crates 的二进制整体不能描述为仅 MIT。
- 必须修复/关闭：保守做法是在 CLI --help 与 --version（或启动/关于输出）加入完整 WinFsp 句+https://github.com/winfsp/winfsp，并将 GUI/NOTICES 表述改为“WinWebDAV 自身源码采用 MIT；发行二进制还包含 LGPL-3.0-only 组件”。这需要重出 CLI/Setup/可能 GUI 并更新所有哈希与回归；若发布负责人选择先取得法务意见，应在发布记录中留下明确结论并承担风险。

**BLK-03 公开发布治理条件未满足：三个发布物未签名、正式管理员安装未验收（发布验收阻断）。**
- PowerShell 实测 dist GUI/CLI/Setup 均 NotSigned，仅官方 MSI 签名 Valid。未签名会导致 SmartScreen/UAC“未知发布者”与供应链完整性无法验证；README 已披露，但披露不消除风险。
- 正式 dist Setup 从未以管理员运行，真实 msiexec 安装/升级/默认卸载/CLEANUSERDATA/公共快捷方式/HKLM 卸载项未实机；t8 最终回归是 SANDBOX_TEST 非管理员变体（哈希 9dc1…与正式 2876…不同），模拟 msiexec，不等同正式包。verifier 与 reviewer 均未执行。
- 关闭条件：对公开发布优先使用可信 Authenticode 证书签名 exe 与 Setup（并重算哈希/更新 payload-lock/回归）；或在发布记录中由负责人明确接受未签名分发风险。另需在干净管理员测试机按 INSTALL.md §9 完成正式安装/升级/卸载与真实 WinFsp 缺失/旧版分支验收并归档日志；在完成前 AC-V2-29 只能记未验证。

### 4.2 主要代码缺陷（需修复并回归；不影响已实跑本地夹具结论的存在，但阻断 PASS）

**M1 [2A 真实性] parse_multistatus 未按 ADR §6.1 的 DAV 命名空间/根资源/成功 propstat/严格数字规则解析。**
- 位置：crates/winwebdav-fs/src/dav.rs:315-397（parse_multistatus），测试 dav.rs:589-603 固化了部分偏差。
- 事实：① tag_name().name() 只比较 local-name，不检查 DAV: 命名空间（ADR 明示按 DAV 命名空间）；任意其它命名空间的 quota-used-bytes/quota-available-bytes 可被当成 RFC 4331 配额。② 对每个 response 只取第一个 status 文本含 " 200 " 的 propstat；两个属性若分处多个 200 propstat 会被漏判 Unknown。③ 循环所有 response，只要 out.quota 为空，任意子集合响应提供两合法值就会成为卷容量；未优先根资源，冲突时取“首个任意响应有效值”，可能把子目录配额显示为整卷容量。④ 使用 str::parse::<u64>，已实跑确认 "+100" 解析为 Ok(100)，违反“全部字符为 ASCII 数字”；⑤ 两节点均存在但任一为空/非数字/一空一值→Invalid，两均空→Invalid 而非 NotProvided；仅一个节点存在→Incomplete，与 ADR §6.1/AC-V2-14 不符（其中 D2 是已披露子集）。
- 影响：对 123pan（不提供配额）当前均显示 Unknown 无影响；但对提供配额或多子项配额/非 DAV 扩展元素的通用 WebDAV 服务，可能把不可信/子目录数字上报到 CLI CAPACITY、WinFsp 卷信息、Explorer/WMI，直接违背 2A“只报真实服务端配额快照”。
- 必须修复：订阅/限定 DAV: 命名空间；只解析根资源（首个/Document root 目标）对应且同时包含两属性的成功 200 propstat；严格 ASCII 数字校验（拒+/-/空白外字符）；按 ADR 重写 Unknown 原因映射并补表驱动测试：非DAV命名空间、child-only quota、root absent child valid、root invalid child valid、属性拆多 propstat、+100、两者空、一空一值、一非数字一值、溢出/0；重出 CLI/GUI/Setup 并复跑夹具 Known/Unknown/真实授权冒烟。

**M2 [数据完整性] set_file_size 在 set_allocation_size=true 且缩小分配时实际截断远端文件。**
- 位置：crates/winwebdav-fs/src/vfs.rs:979-1018，关键 998-1003。
- 事实：allocation-only 分支在 new_size<current 时 ensure_mutable_data→candidate.resize(new_size,0)→persist_candidate（整文件 PUT），把逻辑文件内容截短并更新远端；WinFsp set_file_size 的 set_allocation_size 仅表示设置分配大小，不应改变 EOF/内容。增加分配时仅改本地 file_info.allocation_size，也说明作者知道是分配提示。
- 影响：应用通过 FileAllocationInfo/SetFileInformation 改变分配大小（尤其缩小）时，可能无提示丢失文件尾部数据；与“仅 Known 分配为对齐提示、不改变内容”的声明不符。未在 t9 夹具覆盖，属静态审查发现。
- 必须修复：set_allocation_size=true 时绝不改变 data/远端文件；仅更新/规范化 allocation_size（若远端不能表示分配，明确只保留会话提示）；新增分配-only 放大/缩小不改变文件长度和远端字节的回归（最好真实 WinFsp+夹具）；重出产物并回归写路径。

**M3 [资源/完整性] get_range 在服务端忽略 Range 返回 200 时无界读入整个资源；206 响应不校验 Content-Range/长度。**
- 位置：crates/winwebdav-fs/src/dav.rs:260-285；调用处 vfs.rs:876-911（尤其 905）。
- 事实：status==200 时 resp.bytes() 将整个响应体收集到内存后才按 offset/length 切片，没有 max/上限，即使上层只读 4KiB；一个数 GB 文件或恶意/配置错误的服务器可导致进程内存耗尽，违反 NFR-V2-05 有界缓冲。status==206 时直接返回全部 body，不验证 Content-Range 起点/总长/返回长度；服务端若返回错位或过量数据，vfs.read 会截到 buffer.len() 并当成功返回，可能静默污染读取内容；短 206 则当短读返回。
- 影响：合法服务忽略 Range（部分 WebDAV/CDN 代理）时大文件读取可 OOM；Range 实现错误的服务器可造成静默数据损坏。现有真实 123pan 与夹具支持 Range，正常路径未触发。
- 必须修复：不做整包收集；对 200 使用 begin 流式跳过 offset 并最多取 length，超限/不支持的响应返回明确错误或真正有界流式处理；对 206 校验 Content-Range 与预期 offset/长度（至少验证起始与返回不超请求范围，长度不足按短读/错误处理）；增加忽略 Range 大响应（用虚假大 Content-Length/流式生成器，避免测试自身 OOM）、错位 206、超长 206、短 206 用例；重出产物并回归 Range 读、哈希一致与取消卸载。

**M4 [退出安全/所有权] unmount 在确认盘符释放前删除所有权表项，失败后不可重试且下一次 shutdown 可能被误判 clean。**
- 位置：crates/winwebdav-fs/src/manager.rs:677-734（683 remove、701 ack recv 无超时、709-711 join 失败、715-731 5 秒轮询仍占用返回 UnmountFailed）；core service.rs:655-686；app.rs:1328-1374、1521-1544、1859-1894。
- 事实：unmount 先从 disks 表 remove，再停止/join/等待盘符消失；若 join 失败或 5 秒后系统仍报告盘符占用，返回 UnmountFailed 但表项已丢失。core shutdown 以 virtual_disks.list() 枚举待卸载项，第一次 failed 非空会让 GUI exit.abort 保留记录并提示重试；然而第二次 shutdown 的 list() 已无该盘，也未检查 core ledger 的 WinFsp 项，因此 outcome.failed 为空→is_clean true→清空 auto_remount 并退出，即使该盘符仍被系统报告占用。ack_rx.recv 无上界，若 WinFsp 回调/停止异常挂起，UI 退出任务可无限等待（网络请求有 45s 超时，但 host.stop 无显式超时）。
- 影响：正常卸载路径（t9 实测）正确；仅异常 Stop/join/盘符释放延迟时，安全退出“失败保留可重试、不清理记录”的边界承诺被破坏。t9/实现报告未注入该失败，故低概率但属真实逻辑缺口。
- 必须修复：把失败项放回/保留在 Failed 状态的所有权表（或单独 failed-await-cleanup 表）直到确认盘符释放/线程结束；core shutdown 对 ledger 中 WinFsp 项也核验；为 ack/join 设可报告超时并避免 UI 永久等待；新增 fake/mock 注入 unmount 返回失败后第二次 shutdown 仍非 clean、不清 auto_remount、不丢失败项的测试；重出并回归 Ctrl+Break/托盘退出/注销路径。

### 4.3 次要问题与观察（非发布阻断，但建议修复/记录）

- **D2（已披露契约偏差，接受为已知偏差）**：dav.rs 的 CapacityUnknownReason 对 both-empty/一空一值/total=0 分类与 ADR §6.1 文字不同，对外文案与 0/0/Known 判定不变；README §7.1 已准确披露，现有测试固化实际行为。队长决定不为 D2 重开冻结产物，reviewer 同意该单项按已披露低影响偏差接受；但它是 M1 的一部分，修复 M1 时应一并使测试与 ADR 对齐。
- **m-并发创建**：vfs.rs:726-737 create 用 stat 判不存在后无条件 PUT 空内容，没有 If-None-Match/锁；两个并发 Create 同路径可能都成功或后者覆盖前者，与注释“并发创建胜出返回冲突、不覆盖”不符；建议串行化或远端条件创建。
- **WM_ENDSESSION 同步 shutdown**：app.rs:2166-2181 在窗口过程里同步调用 service.shutdown()，断网/服务端挂起时可能让注销等待至请求超时（Windows 可能强杀）；不写记录方向正确，建议异步/更短超时或明确文档化。
- **退出被后台任务拒绝**：request_safe_exit 在任意 pending job（含 5C 自动重挂进行中）时拒绝关闭并提示稍后重试；这是非阻塞 UI 的保守设计，但用户不能在重挂网络等待期间退出，建议后续允许取消/退出。
- **O4 构建重现性**：独立重建 GUI 与 dist 同大小、仅 24 字节 PE 调试/头元数据不同；NOTICES 称“可用固定工具链重建同一版本”，语义上可重现但非 bit-for-bit。最终 provenance 只认 dist f914…/d33…/2876…，不得用 target/release 替换；建议披露或固定 /Brepro 等构建标识。
- **O3 自动化稳定性**：t9 首轮 tray_menu_show_from_hidden 一次暂态失败、单项与全量重跑通过；reviewer 未复跑，不能定性产品缺陷，但建议发布前对托盘菜单显示/恢复做多轮压测或记录已知不稳定。
- **文档小差异**：verifier 表称 CLI 常规导入 11 个系统 DLL，PE 原始条目为 12（KERNEL32.dll 大小写重复，去重 11）；无功能影响，可在报告中注明计数口径。
- **t8 沙箱证据边界**：release-dev 最终回归使用 SANDBOX_TEST 非管理员变体与模拟 msiexec；它能证明脚本控制流/载荷/卸载白名单，但不能证明正式管理员包的真实提权、真实 HKLM/Program Files、真实 WinFsp 安装。README/verifier 已如实降级，评审再次强调不得作为 AC-29 PASS。

## 5. 已验证 / 未验证与需人工验收清单

### 5.1 本次评审可直接确认
- 最终源码树 cargo fmt/clippy/test(230)/release build 均成功；工具链为 MSVC 1.101.0。
- dist 三件、MSI、LICENSE、vendor 许可、NOTICES/INSTALL/各许可文本哈希与 payload-lock 12/12；README 最终 811fb…/verification 最终 f6c697… 与本报告一致快照。
- PE 审计：两 exe 仅延迟加载 winfsp-x64.dll，无常规 winfsp 导入/无动态 CRT；CLI --version/status 基本输出正确且隔离 APPDATA 无残留。
- Authenticode：dist 三件未签名，官方 MSI 签名有效。
- 源码静态审查：模式显式分派与无静默回退、凭据内存/脱敏/重定向隔离、托盘/关闭/自启/5C 记录维护、安装器哈希校验/卸载白名单等主设计合理；同时发现 M1-M4。
### 5.2 仅团队/verifier 证据，reviewer 未独立复跑
- 真实授权 123pan 的默认 WinFsp 挂载 V:、读取 3750B、写入 2048B 远端一致、清理后根恢复 75（队长运行时团队证据，非 verifier/ reviewer 独立）。
- t9 独立脚本：WinFsp 回环夹具默认 Y: 73/73、Known/Unknown 配额外部行为、WebClient 显式 X: 17 项、GUI f914 可见性 75、托盘 8/8（含首轮暂态）、自启/最小化/5C 6/6。
- t8：Inno 7.2.0-preview-1 两次同哈希、SANDBOX_TEST 安装/卸载/CLEANUSERDATA/模拟 msiexec 最终回归；正式包内嵌 MSI 字节未由 reviewer 独立解包。
### 5.3 仍未验证 / 需管理员人工验收
- **AC-V2-16**：真实 123pan 的容量文案/卷信息与 GUI 真实 Unknown 展示未见 verifier 原始快照；真实服务不提供 Known，Known 仅夹具/单测。
- **AC-V2-20**：在受控测试账户真实勾选生产复选框→HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinWebDAV 写入→重启登录（或重新读取）→取消勾选删除；建议同时核对其它 Run 值不变。verifier 脚本因工具策略拒绝未执行，reviewer 也未执行。
- **AC-V2-27**：WebClient 模式经盘符读取/写入文件内容（本地匿名明文回环被 Windows 报找不到；真实 HTTPS WebClient 读写未测）；当前仅挂载/列表/映射/快捷方式/卸载可证。
- **AC-V2-29**：正式管理员安装/升级/默认卸载/显式 CLEANUSERDATA=1、真实 msiexec 安装/跳过/旧版升级、真实 Program Files/HKLM/公共快捷方式/真实 Run 清理；按 INSTALL.md §9 手工验收。
- 真实 WinFsp 成功 5C 自动重挂（夹具只验证失败保留与跳过清理）、真实 DPAPI Saved 凭据 5C、真实 NIM_ADD 失败回退、真实物理鼠标/键盘、Explorer 重启/网络位置 GUI/容量条截图、真实 Explorer 在最小化期间访问已挂载盘。
- TLS 对真实 HTTPS 服务/证书错误/主机名不匹配的错误脱敏注入仅靠实现报告/单元；reviewer 未用真实凭据。

## 6. 对 D2、verifier 补充与文档的意见

- 接受 D2 作为已披露的低影响内部诊断枚举偏差，不接受将其描述为“2A 解析完全符合 ADR”：M1 是独立评审发现的更宽解析偏差，必须进入修复清单；修复时一并统一 D2 的 reason 映射与测试。
- README 最终 811fb… 的分层计数、D2、未验证项、LGPL 风险、未签名、管理员验收建议、最终结论归属均诚实准确，文档侧 t10 工作可认可；docs/verification-v2.md 最终 f6c697… 保留原快照并追加 §13/§14 的做法可追溯。
- verifier 将 AC-V2-30/33 改判为 PASS（受限）是其视角；reviewer 基于 AC-V2-30 原文“发布物源/对象可满足 LGPL 对应源码提供”和评审时仓库未发布事实，改判不满足/阻断；最终发布结论由本 t11 评审负责，不能以文档存在替代源码义务履行。
- 不要求为 D2 或文档修改重新打开冻结二进制；但 M1-M4/BLK-01/BLK-02 的修复必然需要新源码提交、重新构建/打包并产生新哈希与新验证记录，届时本报告需复审。

## 7. 必须修复项与复审入口（按优先级）

1. **BLK-01**：公开/交付对应源码与 LGPL 重链接材料，或取得法务确认的替代合规方案；更新 NOTICES/README 对应版本；发布仓库须实际可匿名访问并包含最终 commit/tag。
2. **BLK-02**：为 CLI 用户界面补 WinFsp 完整版权句+链接，修正 MIT/第三方组件表述；重出相关产物并更新哈希。
3. **M1/M2/M3/M4**：按 §4.2 修复并新增针对性回归；尤其 M1 的命名空间/根优先/多 propstat/严格数字夹具、M2 的 allocation-only 不截断、M3 的 200/错位 206 有界读取、M4 的失败重试仍非 clean 且记录保留。修复后重跑 fmt/clippy/test、真实 WinFsp 回环夹具、真实授权服务冒烟（由持凭据方）、GUI 探针与安装器静态检查。
4. **BLK-03/验收**：可信签名或书面接受未签名风险；管理员测试机按 INSTALL §9 完成正式安装/升级/卸载与真实 WinFsp 缺失/旧版安装；真实 HKCU Run 写删重读、WebClient 内容读写、真实 5C WinFsp 成功路径由有权限人员在隔离/受控环境补验并归档脱敏日志。
5. 重新发布时提交新的 dist 哈希、README/verification 最终身份、源码 commit/tag 与上述每项关闭证据，供 t11 复审；未关闭前对外结论保持 needs_revision。

## 8. 评审时点交付物身份（只读复核）

| 文件 | 大小/身份 |
| --- | --- |
| dist/WinWebDAV.exe | 3,049,472 B；SHA-256 f914478fd1f9d964435f2817df29cf4c29652650dcd006bf1ae6e1d0e899355e；NotSigned |
| dist/winwebdav-cli.exe | 2,782,720 B；SHA-256 d33a174317ab9f5c42fbeeb45eb91475dc2df4148e8fa805ddf9f4e3ac63f29c；NotSigned |
| dist/WinWebDAV-Setup.exe | 4,590,296 B；SHA-256 2876a9939412e93a716b193f1cd60a3576c086b13288430cdf4d1cb68a2e86f1；NotSigned |
| vendor/winfsp/winfsp-2.2.26323.msi | 2,220,032 B；SHA-256 36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19；Authenticode Valid |
| README.md | 123,742 B / 822 行；SHA-256 811fb71cb950ae793e170d4f5f4a98956adb802f47106a984d8221073a5b3570（t10/architect 最终版；verifier t9-S2 已只读审计） |
| docs/verification-v2.md | 82,167 B / 408 行；SHA-256 f6c6975755927f0e9e6ac3ba9916526f1f45079b3bd112f17de32da628953aa7（verifier 最终版，含 §13/§14） |
| docs/adr-0003-winfsp-v2.md | 113,172 B；SHA-256 f75cce2782b24af4494e16dc07cb93b3916e2f3878a2b160a3c958a7864f9ad9（未变） |
| docs/requirements-v2.md | 57,613 B；SHA-256 33e5992ac5250e7cfc9ab5d2e080f5c9dfe0d3dad4e0078e655e120a8597eb77（未变） |
| LICENSE | 1,086 B；SHA-256 a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436（工作树仅 CRLF 与 HEAD 差异，未由评审修改） |
| installer/assets/THIRD-PARTY-NOTICES.txt | 25,056 B；SHA-256 f522a79881023f387f2f48d48607dc94f6261608faa71d50971433ee2b1238ce |
| installer/assets/INSTALL.md | 25,884 B；SHA-256 30faca5b5230376cefd7a83fec5ca10792ebd7f05a8d8cfd59c916c4f900ad12 |
| installer/WinWebDAV.iss | SHA-256 57bfb6ae842e147b4e354b19d94f455bb02d641a53595f1f041a909be380c3bb |
| installer/payload-lock.json | SHA-256 9d09e0c95ca9b211cbba741208e6041ae8a62020081e5ad0993241e0c98ea3d3；12 载荷独立重算全匹配 |
| docs/review-v2.md | 本文件（reviewer 新增，唯一写入） |

评审声明：以上结论基于本评审实际运行与所读最终源码/证据；对未能独立运行的部分已明确标注来源或列为未验证。未发现或写入任何真实凭据；未修改任何实现/测试/README/verifier 报告/许可证。

## 9. 复审跟踪（2026-12-27 14:13，候选修复阶段，不改变对旧冻结快照的 needs_revision 结论）

- 本报告 §1–§8 的 verdict、复跑与哈希绑定的是 2026-12-27 13:25–13:45 的旧冻结快照：dist GUI f914…、CLI d33…、Setup 2876…，README 811fb…，verifier 报告 f6c697…。
- 截至 14:13 只读复查：dist 三件哈希/mtime 仍为 12:56 的旧 f914…/d33…/2876…；README.md 仍为 811fb…（其中最终 GUI/三行许可文案只对旧 f914 成立）；verifier 报告仍 f6c697…（其 S2 仅绑定旧快照）。因此旧组合的 needs_revision 结论仍有效。
- 同时观察到修复工作树在报告落盘后已变化：crates/winwebdav-app/src/{model,layout,app,license,win}.rs、winwebdav-cli/src/main.rs 与合约/冒烟测试、core/src/{service,v2_tests}.rs、fs/src/{dav,vfs,manager}.rs 的 mtime 为 13:44–14:00；installer/{WinWebDAV.iss,payload-lock.json,assets} 为 14:06–14:07（NOTICES 哈希已由 f522a798… 变为 da2273c9…）。这是过渡中的修复树，不再是本报告 §2 复跑 230 项时的源码快照；verifier 通报修复候选测试为 246 passed，本评审尚未对过渡树复跑或复审。
- 候选（verifier 通报、reviewer 只读确认存在及哈希）：
  - CLI 候选 target/blk02-cli-evidence-final/winwebdav-cli.exe 与 target/release/winwebdav-cli.exe：2,791,424 B，SHA-256 f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716；verifier 复核许可/PE/status 49/49、E2E 73/73、WebClient 17 PASS/1 BLOCKED（内容读仍受限）。
  - GUI 候选 target/ui-license-fix-final/release/WinWebDAV.exe：3,056,128 B，SHA-256 e5c1f6b2116e42db51b01616c75b7c6018f8eff3ffa7dc2726fe59f0dc1d9834；verifier 通报主窗口实际四行含新文案“WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。”，visibility 78、原始文本 18/18、tray 8/8、autostart 6/6 PASS。
- 过渡状态下的不一致是预期的、但绝不能作为最终发布：dist 仍是旧二进制；installer/WinWebDAV.iss 第 13–14 行仍钉旧 AppExeSha256=f914…/CliExeSha256=d33…；payload-lock 仍列 dist 旧 exe 但 NOTICES 已更新为新哈希 da2273c9…。必须等 release-dev 落盘新 dist GUI+CLI、用新锁定重编正式 Setup，并核对 .iss/payload-lock/assets/dist 完全一致。
- 后续复审入口（t11-R）：待新 dist/Setup/README/verifier 报告落盘并公布最终哈希后，reviewer 需独立重做：①对最终源码树重跑 fmt/clippy/test(预期 246 或最新实际数)/release build 与 PE/许可字符串；②审查 M1–M4 修复是否真正落地（dav 命名空间/根优先/严格数字、allocation-only 不截断、Range 有界/206 校验、unmount 失败保留可重试）及新增测试；③确认 BLK-02 的 CLI 与 GUI 新文案/链接实际可见、NOTICES/README 同步；④复核 BLK-01 LGPL 源码实际公开/重链接材料与 BLK-03 签名/管理员验收；⑤更新本报告 verdict。候选哈希不等于最终发布哈希，verifier 的 S3 与 architect 的 README 更新未完成前，本报告不对 e5c1…/f064… 给通过结论。

### 9.1 复审跟踪补充（2026-12-27 14:16，t9-S3 落盘后）

- reviewer 只读复核：docs/verification-v2.md 已更新为 90,771 B / 438 行，SHA-256 b55bc589ca3f86da549dc5df111107f207d7e45e3a946f58943b84bb69806cd0；dist 仍 f914…/d33…/2876…（mtime 12:56），README 仍 811fb71c…3570，文档与产物尚未进入最终发布态。
- verifier 的 t9-S3 为 BLK-02 阶段性记录，不构成最终绑定。CLI 候选 f064… 的独立证据（49/49、246 tests、E2E 73/73、WebClient 17 PASS/1 BLOCKED）可保留，但最终是否沿用须以新 dist/Setup 与 S4 为准。
- GUI 候选 e5c1…（target/ui-license-fix-final/release/WinWebDAV.exe）仅旧三页布局的候选证据，已被“四页（首页/挂载/设置/关于）”最新 UI 需求取代；§9 上文对 e5c1… 的记录仅作阶段历史，不再作为可预期的最终 GUI，也不对其给通过结论。
- verifier 已向 ui-dev 请求最终四页控件/候选契约，S4 将按四页重做最终复核；不预判中间候选。t11-R 应在最终四页 GUI、最终 CLI、新 Setup、更新后的 README 与 verifier S4 报告全部落盘并公布哈希后执行（复审清单同 §9）。在此之前，对旧冻结 dist f914…/d33…/2876… 的 needs_revision 结论不变。

---

## 10. t11-R 独立复审（最终重打包产物 a270… / f064… / baf4…；2026-12-27 14:50–14:59）

### 10.1 最终交付物身份（只读独立复算）

| 文件 | 最终身份 |
| --- | --- |
| dist/WinWebDAV.exe | **3,103,232 B；SHA-256 a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039**；四页（首页/挂载/设置/关于）主题原生 Win32 GUI；NotSigned |
| dist/winwebdav-cli.exe | **2,791,424 B；SHA-256 f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716**；--version/--help 许可公告；NotSigned |
| dist/WinWebDAV-Setup.exe | **4,605,077 B；SHA-256 baf4d56ac6280caabadb4c32607f8d16bed0b73b54b6f57c4b88e3d8b0e39fa6**；Inno Setup 7.2.0-preview-1；NotSigned |
| README.md | **150,548 B / 892 行；SHA-256 8f725a62f69af432b9c647130725d3b1a2a257d79f5dd763b1117b78e9c9f1a7**（architect 宣布最终冻结；仅 README 更新，含四页说明、5 张截图引用、最终源码 246 项、许可与风险披露） |
| docs/verification-v2.md（评审结束时点） | 90,771 B / 438 行；SHA-256 b55bc589ca3f86da549dc5df111107f207d7e45e3a946f58943b84bb69806cd0；含原报告与 S1/S2/S3 阶段记录；**verifier 的最终 S4 在 14:58 尚未落盘**（README 与最终产物哈希的最终 verifier 绑定仍待追加） |
| vendor/winfsp/winfsp-2.2.26323.msi | 2,220,032 B；SHA-256 36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19；Authenticode Valid |
| installer/payload-lock.json | SHA-256 6c2d2aceab7b52d9b972def4da9e17ec2438cd9341cf86050bb2a08608c0c788；12 载荷独立重算 12/12 匹配 |
| installer/WinWebDAV.iss | SHA-256 7a499ad84ab6c71c1ff0392a9367beda28ca2799499679f050d3e7583738a123；第 13–14 行已钉新 AppExeSha256=a2704bd7…、CliExeSha256=f064eea7…；MSI 哈希 36ce… 未变 |
| installer/assets/THIRD-PARTY-NOTICES.txt | 25,510 B；SHA-256 da2273c998635ebed7bd878579e606bfb72424350f70863abfde104304871fa9；已改准确许可结构与源码义务状态说明 |
| installer/assets/INSTALL.md | 29,726 B；SHA-256 11d8235a6478d806f930ff66f77b65ad84c11a4360a4fc06d3fc76b7756f267c |
| LICENSE / ADR-0003 / requirements-v2 | LICENSE a48be30e…1436（未改）；ADR f75cce27…9ad9；requirements 33e5992a…eb77（均未改） |
| 源码仓库 | 仍只有 git 提交 c4d6bd5 Initial commit；main 跟踪 origin/main；最终 v2 源码/README/资产未提交，git status 数千条未跟踪；target/source-offer 下当时只有标记 obsolete-pre-freeze / obsolete-intermediate-readme-811f 的旧归档 |

说明：旧 §8 的 f914…/d33…/2876…、README 811f…、verification f6c697… 是历史快照；三页旧结论不沿用于四页最终 GUI。

### 10.2 独立复跑与实际观察（最终源码/最终 dist）

- 工具链仍为 cargo/rustc 1.101.0（rustc 2026-12-22），MSVC active 1.101.0-x86_64-pc-windows-msvc。
- cargo fmt --all -- --check exit 0；cargo clippy --workspace --all-targets --locked --offline -- -D warnings exit 0（0.34s 缓存 Fingerprint）。
- cargo test --workspace --locked --offline exit 0：**246 passed / 0 failed**，app 105；cli 8+15+1=24；core 39+10+10+21=80；fs 34+3=37。新增回归实际运行通过（见 10.3）。
- cargo build --workspace --release --locked --offline exit 0。target/release/WinWebDAV.exe=a2704bd7… 与 dist GUI 相同；重建后的 target/release/winwebdav-cli.exe 变为 d13343df7c2745a598a679afced134716c2d15cf95d3a0b29ffbc2160845a168（与 dist CLI f064… 同大小，仅 23 字节差，位于 PE 时间戳/调试目录等元数据，许可串与新措辞仍在）。verifier final-ui4/rebuild-cli-diff.txt 同样记录 23 字节差异。最终发布身份只认 dist f064…；O4 的“不完全逐字节可重现”观察对 CLI 重建亦成立，非功能缺陷。
- PE 审计（verifier 自写只读解析器重跑最终 dist）：GUI WINDOWS_GUI/3,103,232 B/a270…，常规 winfsp 导入 false，delay_imports=[winfsp-x64.dll]，动态 CRT []，常规导入条目 18；CLI WINDOWS_CUI/2,791,424 B/f064…，常规 winfsp false，delay=[winfsp-x64.dll]，动态 CRT []，常规条目 12（KERNEL32.dll 大小写重复，去重 11）。
- 独立运行 dist/winwebdav-cli.exe --version → exit 0：首行 winwebdav-cli 0.2.0，其后 7 行含“许可与第三方声明”、自身源码 MIT/发行二进制还含 LGPL-3.0-only（winfsp 与 winfsp-sys）、WinFsp 为独立第三方（GPLv3+FLOSS 例外）、完整版权句与官方 URL。--help 同样含完整 WinFsp 句、https://github.com/winfsp/winfsp、准确 MIT/LGPL 层级。二进制字符串扫描 UTF-8：dist GUI 与 CLI 均含完整 WinFsp 句、URL、新 MIT/LGPL 措辞、LGPL-3.0-only。
- 独立运行 crates/winwebdav-app/tools/gui_license_probe.py --exe dist/WinWebDAV.exe → 退出 0；UIA 实际读回 id1117 完整版权句、id1118 官方 URL、id1119“WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。”、id1120“WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。”；探针报告 appdata_residual=[]、exit_code=0。reviewer 未实际点击外部链接。
- PowerShell Get-AuthenticodeSignature（按输入顺序）：dist GUI NotSigned、dist CLI NotSigned、Setup NotSigned、官方 MSI Valid。
- 载荷锁独立 Python 重算：GUI a270…/3,103,232；CLI f064…/2,791,424；MSI 36ce…/2,220,032；LICENSE a48b…/1,086；WinFsp LICENSE 68ae…/36,658；LGPL-3.0 9762…/7,652；GPL-3.0 0531…/34,795；MIT b85d…/1,078；Apache-2.0 074e…/10,280；Unicode-3.0 f506…/1,995；NOTICES da22…/25,510；INSTALL 11d8…/29,726；**12/12 OK**。
- 对冻结 README 独立检查：150,548 B/892 行/8f725a62…；13 个二级主章节及发布状态/目录；Markdown 链接 101 个，非外部/锚点本地路径去重 34 个全部存在；~~~ 围栏 26 行成对；包含三件新全哈希、完整 WinFsp 句+URL、LGPL-3.0-only、winfsp-sys、最终源码 246 项、BLK-01/02/03 状态、未验证项与发布结论归属。README §13.2 清楚写“t9-S4 尚未落盘”“真实 123pan 最终产物未重跑”“BLK-01/03 未解除”，没有把未验证写成通过。
- 评审未重跑：正式管理员安装/真实 msiexec、真实授权 123pan（无凭据）、真实 HKCU Run 写入、完整四套 GUI 探针（仅独立重跑 license 探针）、verifier 最终 S4 报告（尚未落盘）。t8 正式 Setup 两次同哈希与最终沙箱变体回归为团队证据，正式 Setup 内嵌 MSI 字节未由 reviewer 独立解包。

### 10.3 M1–M4 修复独立源码复核（结论：关闭）

| 发现 | 最终实现核查 | 最终回归/结论 |
| --- | --- | --- |
| M1 / D2 配额解析 | dav.rs 新增 is_dav(node,local) 同时验证 namespace==DAV: 与 local-name；生产 propfind 调 parse_multistatus_for(&text, Some(url))；href_matches_target 只接受解析后与本次请求同源同路径（仅容忍集合尾斜杠）；evaluate_root_quota 只看根 response 的直接 DAV:propstat，仅成功 HTTP 类 2xx（严格版本/3 位状态码）且同一 propstat 同一 prop 下两值才配对；quota_value 只接受去 ASCII 空白后全 ASCII 数字并 parse::<u64>（+/-/嵌套元素/非DAV/其它响应均不计）；原因分类：两有效同组且 checked_add 成功 total>0→Known；两边各有合法但未同组/溢出/0→Invalid；仅一边有效→Incomplete；两边都非法或仅一边非法→Invalid；两缺失或均空/一缺失一空→NotProvided，与 ADR §6.1 对齐。 | fs dav 单测新增 quota_value_table_strict_ascii_and_reason_classification、foreign_namespace_quota_and_wrong_status_are_never_authoritative、root_target_only_ignores_child_collection_quotas（含 child-first/root valid、root absent child valid、冲突取根）、successful_propstat_grouping_requires_same_propstat_for_pair（拆分/后置配对/嵌套/0/溢出/+号等），全过。D2 旧偏差已随重写消除；旧单测固化偏差不再存在。 |
| M2 allocation-only 截断 | vfs.rs set_file_size：set_allocation_size=true 分支只设 state.file_info.allocation_size = new_size.max(align_up_size(file_size)) 并返回，不加载/改写 data、不改 EOF/时间、不发 PUT/DELETE/MOVE；真正 set EOF 才 ensure_mutable_data/resize/persist。 | 单测 allocation_only_resize_never_changes_eof_bytes_or_persists 覆盖放大/合法缩小/低于下限钳制均不改变内容/远端；全过。 |
| M3 Range 无界/206 未校验 | dav.rs get_range：206 必须带 Content-Range，parse_content_range 仅 bytes 单段具体 total、严格十进制、start<=end<total；start==offset、end<=请求上界；以 expected_len+1 为硬上限 take 读入，实际>声明或<声明均 Protocol 错误，合法更短范围可短读；200 改 stream_range_from_full 用 8KiB 暂存循环跳过 offset 并最多读 length，不分配 O(offset)/不整包收集；416 空段旧语义保留。 | fs 单测 ignored_range_status_200_streams_bounded_over_virtual_large_resource、partial_content_206_strictly_validates_range_and_body、真实回环 HTTP get_range_over_real_loopback_http_supports_206_and_bounded_200_fallback 全过；vfs read 调用新实现。 |
| M4 卸载失败所有权丢失/重试误 clean | manager.rs ManagedDisk 改 completion: mpsc::Receiver<()> + stop_requested/worker_finished/cleanup_failed；worker 在 host.stop/unmount/drop 后发完成信号；unmount_with_probe 持表锁，先发 Stop，再 recv_timeout(8s)；超时/panic(join Err)/释放探针 Err/5s 仍占用均设 cleanup_failed 并保留原表项；成功仅在所有确认后 remove。自然死亡且此前未发起清理的 Failed 项按矩阵仅 join 回收不调 WinFsp/探针。core shutdown 取后端表(Mounted+Failed 待重试)与本实例 WinFsp ledger 并集；表缺失但 ledger 仍在→failed 保留并提示；后端失败→failed 留账可供重试。GUI clear_auto_remount_for_exit 仍仅在 shutdown clean 后调用。 | manager 单测 stop_timeout_keeps_ownership_repeat_unmount_still_fails_then_retry_succeeds、release_confirmation_failure_keeps_failed_entry_and_repeat_unmount_nonclean_until_released、externally_dead_failed_entry_is_reclaimed_without_invoking_stop_or_probe；core 单测 shutdown_fs_failure_keeps_entry_and_repeated_shutdown_stays_nonclean_until_retry_succeeds、shutdown_checks_winfsp_ledger_and_stays_nonclean_if_backend_ownership_is_missing、unmount_v2_fs_failure_keeps_entry_for_retry_and_maps_error；全过。 |

说明：M4 的超时/失败分支由注入探针的 L0 回归证明；真实 WinFsp 异常挂起/释放超时未在最终产物注入，仍属概率低的残余运行风险，不构成当前发布阻断。§4.3 的非阻断观察（并发 Create stat→无条件 PUT 的 TOCTOU、WM_ENDSESSION 同步 shutdown、后台任务进行中拒绝退出）未被要求整改，继续作为后续版本建议，不改变本次 verdict。

### 10.4 BLK-01 / BLK-02 / BLK-03 复审

- **BLK-02：关闭（整改落地并独立复核）**。最终 CLI f064… 的 --version/--help 与二进制实含完整 WinFsp 版权句+官方 URL 及准确“自身源码 MIT/发行二进制含 LGPL-3.0-only 组件”说明；最终 GUI a270… 二进制含新文案且 reviewer 独立运行许可探针实际读回四行 UIA 文本；NOTICES（da22…）、INSTALL（11d8…）、README（8f725…）均改为准确分层表述并明确不称整个二进制仅 MIT。旧 CLI d33… 无公告、旧 GUI f914… 三行/旧文案的问题已由新构建修复；正式关闭不依赖中间候选 e5c1…。
- **BLK-01：仍未解除（对外发布阻断）**。最终 NOTICES 已如实改为“安装包本身只携带二进制、官方 MSI 原件与许可/声明文本，不附完整对应源码归档；v2 源码是否已提交/打标签并公开可匿名访问须由发布负责人实际发布后核实，不能仅凭声明或开发机路径视为已履行 LGPLv3 对应源码义务”，README §15.3 同样明确风险。评审时 git 仍只有 Initial commit c4d6bd5、最终源码未提交，target/source-offer 仅旧 README 的 obsolete 归档；release-dev 表示待最终 README 与本报告落盘后再生成对应最终归档。因此对应源码/可重链接材料在评审时仍不可得，AC-V2-30 的该子项与 LGPLv3 义务尚未履行。发布负责人必须在分发前：生成与最终 README/最终二进制对应的完整源码归档（含 vendor/winfsp-sys 修改版、Cargo.lock、工具链与构建脚本及依赖源码归档，若声明包含）并核验清单哈希；将归档与安装包一并实际交付或公开稳定可访问的带版本标签仓库；按 LGPLv3 提供可重新链接材料/安装信息或经法务确认的替代合规方案，并记录法务/发布负责人结论。归档生成并交付后可请 verifier/reviewer 做只读哈希与内容复核；在那之前不能把 BLK-01 记为关闭。
- **BLK-03：仍未解除（发布验收/治理阻断）**。最终 dist 三件仍全部 NotSigned（仅官方 MSI 签名有效）；正式管理员安装/升级/默认卸载/CLEANUSERDATA=1/真实 msiexec/真实 WinFsp 缺失或旧版安装/Program Files ACL/HKLM 卸载项/公共开始菜单/真实 HKCU Run 清理均未由任何人实机执行。t8 final-ui4-sandbox-regression 与两次生产同哈希是团队证据，不能替代管理员验收。关闭条件不变：对公开发布优先用可信 Authenticode 签名 exe/Setup 并重算载荷锁/回归，或由发布负责人书面接受未签名风险；并在干净管理员测试机按 INSTALL.md §9 完成正式安装/升级/卸载验收并归档脱敏日志。

### 10.5 最终产物 AC/未验证状态（相对 §3 的更新）

- AC-V2-01：最终源码 fmt/clippy/test 246/release build 独立 exit0，dist 三件新哈希独立复算；PASS（评审复跑范围；正式 Setup 重编为团队证据）。
- AC-V2-03：仍 PASS（受限）——最终 PE 延迟加载/无 fallback 成立，但真实缺 DLL 启动仍未独立注入。
- AC-V2-14：由“未完全满足”更新为 **PASS（受限）**——M1/D2 重写与表驱动回归通过，外部 Known/Unknown 文案策略不变；Known 真实值仅受控夹具/单测，真实 123pan 不提供 Known。
- AC-V2-12/07：M4 修复与新增回归后维持 PASS（受限：真实 WinFsp 故障注入未做，正常挂载/卸载由候选 E2E 与旧证据支持）。
- AC-V2-16：对最终产物仍未验证。最终 GUI a270…/CLI f064… 未重跑真实授权 123pan；旧 d33… 的队长运行时证据是历史 CLI，不是最终产物独立复跑。最终 CLI f064… 的独立本地回环 73/73 为 verifier 候选证据，reviewer 未重跑。
- AC-V2-20：仍未被 verifier 独立实测真实 HKCU Run 写/删/重启重读；最终 GUI autostart 6/6 是隔离 APPDATA/fake core/假 DPAPI、真实 Run 仅只读 absent。
- AC-V2-27：WebClient 显式回退 17 PASS/0 失败/1 BLOCKED；经盘符读写文件内容仍未验证，真实服务 WebClient 未测。
- AC-V2-29：仍为未验证（仅最终沙箱变体团队回归+静态锁）；正式管理员安装/真实 msiexec 未执行。
- AC-V2-30：**仍不满足（发布阻断 BLK-01）**——GUI/CLI 可见声明、NOTICES/INSTALL/README 与许可文本均已修复并通过独立复核；唯一未满足的是“发布物源/对象可满足 LGPL 对应源码提供”。技术整改关闭，合规交付待归档实际产生/交付与法务确认。
- AC-V2-33：最终 README 8f725… 文档完整、诚实分层、链接/哈希/许可/未验证项齐全，文档质量部分 PASS（受限）；但 verifier S4 与最终发布 verdict 仍为待定/needs_revision，不能表述为发布通过。
- AC-V2-32/卫生：旧 S1/S2 已实测；最终新产物/新 README 的 verifier S4 重扫尚未落盘；reviewer 未接触真实凭据，只能确认评审动作只读、临时探针隔离 APPDATA 无残留。

### 10.6 最终结论与剩余事项

**t11-R 最终 verdict：needs_revision（需修改/不放行对外发布）。** 准确含义：**工程整改（M1–M4、D2、BLK-02、GUI 四页、最终文档）已通过 reviewer 独立复审；没有发现新的代码/构建/安装脚本阻断缺陷，技术侧可接受为最终候选。** 不能给 PASS 仅因对外发布的外部阻断仍在：
1. **BLK-01（发布负责人/release-dev/法务）**：最终对应源码归档（含依赖源码如声明）与可重链接材料尚未生成/交付，仓库未公开提交；NOTICES 已如实说明未履行。归档应以最终 README 8f725a62… 与本报告（落盘后哈希见交付消息）为文档绑定，发布后请复核归档哈希/清单并保留法务结论。
2. **BLK-03（发布负责人）**：签名或书面接受未签名风险；管理员测试机正式安装/升级/卸载与真实 msiexec 验收。
3. **验证收尾（verifier/持凭据方/有权限人员）**：等待 verifier 将最终 S4（绑定 a270…/f064…/baf4… + README 8f725a62…）追加到 docs/verification-v2.md；以最终 a270…/f064… 重跑一次真实授权 123pan 冒烟（若授权仍有效）或明确接受仅旧 d33 团队证据；在受控测试账户实测 HKCU Run 写入/删除/重读；评估 WebClient 内容读取阻塞为已知限制或继续定位；真实 5C WinFsp 成功/DPAPI Saved/真实成功快捷切换等继续如实列为未验证。
4. 若发布负责人仅内部使用/不对外分发，可书面限定范围接受上述风险；即便如此，最终 t11 质量门禁仍应记录 verdict=needs_revision（failed with findings），不得把本报告改写为全部 AC 通过。归档/签名/管理员验收完成后如需最终放行，可在新证据上追加复审。

**评审操作声明**：本次 t11-R 只读检查源码/文档/产物/证据，运行了 cargo fmt/clippy/test/release build、PE 审计、载荷锁重算、Authenticode 查询、CLI --version/--help、GUI 许可探针及 README 链接/哈希审计；唯一写入为 docs/review-v2.md。未修改产品、README、verifier 报告、安装器、测试或许可证；未访问真实凭据/服务/真实 HKCU。
