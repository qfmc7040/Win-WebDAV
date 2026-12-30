# ADR-0005：大文件写入改用磁盘暂存与单次流式 PUT

| 项目 | 内容 |
| --- | --- |
| 状态 | 已采纳（2026-12-30） |
| 关联 | [ADR-0003](adr-0003-winfsp-v2.md)、[ADR-0004](adr-0004-capacity-unknown-write-compat.md)、[README](../README.md) |

## 1. 背景

原写路径把每个可写句柄的完整内容放在 `Vec<u8>`，每次 `write`/`overwrite`/`set_file_size` 都复制整份候选并同步整文件 PUT，单文件上限 `MAX_BUFFER_BYTES = 32 MiB`。资源管理器粘贴 38.5 MB 的 ZIP 时在写入阶段报 `0x800705AA`（`ERROR_NO_SYSTEM_RESOURCES`）；即使只把上限调大到 512 MiB 做对照实验，文件虽能上传，但 38.5 MB 被资源管理器按约 1 MiB 分成 37 次写，加上创建空占位与定长各一次，服务端共收到 39 次 PUT、约 1.463 GB 上传流量，真实网络下会被平方级重传拖慢甚至反复超时。

用临时跟踪观察到的资源管理器粘贴顺序为：`create(alloc=0)` → `set_file_size(最终长度, allocation-only=false)` → 按约 1 MiB 顺序 `write` 到最终长度 → `cleanup(flags=0x32)` → `close`，期间没有 `Flush`。

## 2. 决策

- 保留 `MAX_BUFFER_BYTES = 32 MiB` 作为纯内存候选 helper 的既有上限与兼容常量；句柄实际内存快速路径阈值改为 `STAGING_THRESHOLD_BYTES = 1 MiB`。不超过阈值的文件维持原有逐次同步整包 PUT 与失败不提交语义。
- 超过阈值的写入切换到**句柄私有磁盘暂存文件**（`%TEMP%\winwebdav-upload-<pid>-<nonce>-<id>.part`）；`data` 与 `stage` 互斥，两者都为空表示未修改的只读句柄仍按 Range 读远端。
  - 已有内存镜像则复制进暂存文件；未修改的远端大文件则经 `DavClient::get_to_writer` 流式下载旧内容到暂存文件后再改写。
  - 每次写只 `seek/write` 暂存文件的对应偏移，必要时用 `set_len` 扩展为零；读取、`get_file_info` 直接使用暂存文件与已更新的逻辑元数据。
  - 本地暂存 I/O 磁盘满映射为 `STATUS_DISK_FULL`，其余异常为合适的 NTSTATUS；暂存大小上限 `MAX_STAGED_FILE_BYTES = 1 TiB`，超过返回 `STATUS_INSUFFICIENT_RESOURCES`。
- **何时上传**：
  - `set_file_size` 在暂存后端固定目标长度并标记 dirty；此后顺序写入覆盖从 0 到目标末尾的全部字节时，在最后一块的 `Write` 回调内立即调用 `DavClient::put_reader`（reqwest `Body::sized`，带 `Content-Length` 的文件流，不聚合请求体）上传一次。PUT 失败保留暂存与 dirty，并由本次 `Write` 返回错误；成功清除 dirty 并可继续读本地副本。
  - 显式 `Flush` 提交任何 dirty 暂存并返回错误；成功后可继续写入并再次提交。
  - 资源管理器不调用 Flush，因此 `Cleanup` 对非删除句柄兜底提交 dirty 暂存；Cleanup 无返回值，此路径失败只能记入 `last_cleanup_error`，暂存保留到 close 前但无法再向调用方报告，这是 Windows 回调限制。
  - 乱序/稀疏/动态增长且未覆盖全长的暂存，不在每个分块盲目上传，由 Flush 或 Cleanup 提交；删除优先于上传，带 `FSP_CLEANUP_DELETE` 的句柄只 DELETE 远端占位/旧版本，不提交待删除修改。
  - 流式 PUT 超时在原 45 秒基础上按至少 64 KiB/s 放宽，额外最多 6 小时，避免较大文件在慢链路上被固定 45 秒截断；连接/协议错误沿用既有状态映射。
- 暂存文件在句柄释放（close/drop）时先关闭句柄再删除；`overwrite` 成功截空会丢弃旧暂存。进程被强制终止时可能残留临时文件，文档明确披露。
- 远端协议仍是标准整文件 PUT，不依赖服务端支持部分写入、分片上传或私有 API；服务端对大文件 PUT 的体积/时长限制、超时与错误如实返回，不谎报成功。

## 3. 验证与边界

- 单测：`staged_file_roundtrip_sparse_reads_and_drop_removes_temp_file`；`large_fixed_size_upload_puts_once_on_last_chunk_and_reads_local_stage`；`staged_dynamic_growth_uploads_on_explicit_flush_and_cleanup_fallback`；`staged_upload_failure_is_returned_to_writer_and_can_be_retried`。覆盖本地暂存读写/删除、定长最后一次写只发一次内容 PUT、Flush 提交与重试、Cleanup 兜底、507 错误回传。
- 隔离真实 WinFsp 挂载 + 回环 WebDAV 夹具（无配额，未触碰用户盘符/真实账号），以资源管理器式 `SHFileOperation(FO_COPY)` 实测：
  - 17 B、900,000 B、1,048,576 B（内存路径）与 1,048,577 B、38,500,000 B、100,000,000 B（暂存路径）全部 `rc=0`，远端文件 SHA-256 与源一致。
  - 38.5 MB：2 次 PUT（1 次创建空占位 + 1 次完整内容），内容字节合计 38,500,000，用时约 0.32 s；对照旧策略放大实验为 39 次 PUT、1.463 GB、约 3.5 s（回环）。
  - 100 MB：2 次 PUT，内容字节合计 100,000,000，用时约 0.85 s，SHA-256 一致。
- 未验证：真实 123pan 对 38.5 MB/100 MB 单次 PUT 的实际限流、时长与最终结果未在本轮实测；超过本地临时盘余量、网络中断或服务端拒绝的大文件上传按上述错误路径报告，不宣称无限支持。
