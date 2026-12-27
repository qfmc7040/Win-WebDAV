# ADR-0002：资源管理器“网络位置”入口与容量显示边界

| 项目 | 内容 |
| --- | --- |
| 状态 | 已采纳（v0.1.0 修订版，2026-12-27） |
| 关联 | [ADR-0001](adr-0001-mount-architecture.md)、[验证报告第 8 节](verification.md#8-修订版网络位置入口与容量实测) |

## 1. 背景

用户在实际使用修订后的 GUI 后提出两点：

1. WebDAV 挂载后应出现在资源管理器的“网络位置”中，便于像网盘入口一样直接打开。
2. 希望在资源管理器看到真实的网盘已用空间与总容量。

原实现只通过 `WNetAddConnection2W` 建立临时盘符映射（如 `W:`），不写 `Network Shortcuts`；因此“网络位置”分组没有本应用创建的显式入口。

## 2. 决策一：盘符映射 + 当前用户网络位置快捷方式

- 保留盘符映射作为数据访问与归属管理主体（CLI/GUI `list`、`unmount` 与 `mounts.json` 语义不变）。
- 仅当 `WindowsBackend.connect` 成功后，由后端在当前用户 `%APPDATA%\Microsoft\Windows\Network Shortcuts` 创建 Shell Link：
  - 文件名 `WinWebDAV (W).lnk`（重名时 `WinWebDAV (W) (2).lnk`…，W 为实际盘符字母）；
  - 目标为本应用刚映射的盘符根 `W:\`，点击后复用同一 WebClient 会话；
  - 描述为 `WinWebDAV 托管的 WebDAV 网络位置（盘符 W:）`，不包含账号、密码、URL 查询参数或令牌。
- 使用进程内 COM `IShellLinkW` + `IPersistFile` 生成（`ole32/shell32` 均为 Windows 自带），不启动 PowerShell/WScript/`net.exe` 等外部进程。
- 卸载顺序：先只移除本应用命名规则生成的快捷方式，再断开盘符；断开失败时尽力恢复入口并保留托管记录。无连接分支也尽力清理该盘符的孤儿入口。
- 挂载时发布入口失败：取消刚建立的盘符映射并返回结构化 `MOUNT_FAILED`，不把“网络位置入口失败”报告为成功。
- 删除 `.lnk` 时若遇 `ERROR_SHARING_VIOLATION(32)` 做 40×25ms 有界重试，以应对 Shell/索引器/安全软件短暂读取新文件。
- `MountBackend` 增加带默认空实现的两个方法（`publish_network_location` / `remove_network_location`），仅 `WindowsBackend` 覆写；mock 与冻结的公共数据类型、`mounts.json` schema 不变。

## 3. 决策二：容量显示不伪造，如实暴露上游限制

- WebDAV 标准容量属性为 RFC 4331 的 `DAV:quota-available-bytes` / `DAV:quota-used-bytes`；Windows 资源管理器对映射网络盘还依赖 WebClient 汇报的容量。
- 队长对用户授权的 123pan WebDAV 实测：
  - `PROPFIND` `propname` 仅返回 `creationdate/displayname/getlastmodified/href/resourcetype/supportedlock` 等，未提供任何 quota 属性；
  - 显式请求 `quota-available-bytes/quota-used-bytes/quota` 返回空的同名元素（状态 207）；
  - 挂载为 `W:` 后，WMI/`.NET DriveInfo`/资源管理器 Shell 属性确实显示容量，但 `W:` 的 `Size=214751506432` 与本地 `C:` 总容量完全相同、`FreeSpace` 随 `C:` 可用空间变化，说明这是 Windows/WebClient 在服务端无配额时回退到系统盘的数字，不是 123pan 云盘真实用量。
- 因此本次不把回退数字包装成“真实网盘容量”，也不在应用内猜测/伪造总量或已用量。要显示真实容量，需要服务端提供有效配额，或由网盘官方账号 API 提供可信数据；后者需额外授权/接口稳定性评估，不能通过 WebDAV 凭据擅自调用非公开接口。

## 4. 验证与后续

- 单元/集成：netloc 测试验证真实 Shell Link 二进制头、命名冲突、仅清理目标盘符的本应用快捷方式、缺失目录幂等；挂载服务测试保持通过。
- 真实挂载：隔离 APPDATA 复制用户已保存 DPAPI 配置，`--profile … --drive W:` 挂载 123pan 成功，生成的 `WinWebDAV (W).lnk`（288 B）目标 `W:\`；复制到真实 `Network Shortcuts` 后，`Shell.Application.NameSpace(17)` 的“此电脑”枚举出现 `WinWebDAV (W) | Shortcut`；卸载后隔离目录中入口消失、映射消失。
- 容量限制应在 README/验证报告/评审中显著披露；若未来接入官方配额 API，应新增 ADR 并处理凭据、刷新频率、错误回退与隐私。
