# ADR-0004：容量未知时向卷信息提供兼容写预算

| 项目 | 内容 |
| --- | --- |
| 状态 | 已采纳（2026-12-30），修订 [ADR-0003](adr-0003-winfsp-v2.md) 中 WinFsp `get_volume_info` 对 Unknown 一律返回 0/0 的映射 |
| 关联 | [ADR-0003](adr-0003-winfsp-v2.md) §6.3、[README](../README.md) |

## 1. 背景

原 2A 约定把服务端未提供有效 RFC 4331 配额时的 WinFsp 卷信息固定为 `total_size=0`、`free_size=0`。实测该约定会让 Windows 资源管理器或调用方看到的卷可用空间为 0：

- `GetDiskFreeSpaceExW("<盘符>:\\")` 返回可用/总量均为 0；
- 资源管理器式的 Shell 文件复制（`SHFileOperation(FO_COPY)`）在复制前预检可用空间并以错误码 0x7C 拒绝，WebDAV 服务端收不到任何 PUT；
- 直接内核复制或直接 `CreateFile`/`WriteFile` 不经过 Shell 预检，因而仍然成功。

也就是说，0/0 不只是显示限制，还会阻断资源管理器的上传。

## 2. 决策

- `CapacityReport` 的判定与对外文案保持不变：只有同一成功 propstat 的两项合法配额才为 `Known`；其余仍为 `Unknown`，GUI、托盘和 CLI 继续显示“容量未知（服务端未提供配额）”，不展示兼容值。
- 仅把 `CapacityReport` 映射到 WinFsp `get_volume_info` 时区分两种语义：
  - `Known`：卷信息原样回报真实的 `total_bytes` / `free_bytes`；服务端明确报告可用为 0 时仍回报 0。
  - `Unknown`：卷信息回报固定的客户端兼容写预算 `UNKNOWN_QUOTA_COMPAT_SPACE_BYTES = 1 PiB (1 << 50)` 作为总量与可用空间，让 Windows Shell 的复制预检放行。
- 该值是明确文档化的占位常量，只用于 Windows 卷信息/上传兼容，不是服务端配额，也不会写回 `CapacityReport`、配置或任何真实容量字段。
- 资源管理器可能把该卷显示为约 1 PiB 的总量/可用空间；GUI 提示与 README 必须说明这不是网盘真实容量，实际可用空间以服务端为准。服务端真正返回空间不足或写入失败时，仍按原有错误处理，不谎报成功。

## 3. 影响与验证

- 已知容量路径无行为变化，`Known{free_bytes:0}` 仍向系统报告 0。
- 未知容量时：`GetDiskFreeSpaceExW` 返回 1 PiB 总量与可用空间；`SHFileOperation(FO_COPY)` 成功，远端收到 PUT 且文件内容一致；普通文件、中文文件名与目录上传仍受现有引擎边界约束。
- 单元回归覆盖 Unknown 三种原因映射到非零兼容值且 `display_text()` 仍为未知文案，以及 Known（含可用为 0）原样透传。
