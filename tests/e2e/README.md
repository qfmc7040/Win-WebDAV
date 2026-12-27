# tests/e2e — 本地 HTTPS WebDAV 夹具

本目录是 WinWebDAV 的测试资产，不属于产品代码。完整范围、验收矩阵与实测记录见
[测试计划](../../docs/test-plan.md)。

## 快速开始

在仓库根用 Windows 的 Python 3（仅标准库）运行：

~~~powershell
# 默认：不触碰系统证书存储；生成临时 localhost 自签证书并仅通过显式 cafile/--cacert 校验
python -B tests/e2e/run_fixture_selftest.py

# 可选：把同一脱敏输出另存到临时证据文件（不要把真实凭据写入任何文件）
python -B tests/e2e/run_fixture_selftest.py --evidence-file $env:TEMP\winwebdav-fixture-selftest.txt
~~~

期望摘要：PASS=48 FAIL=0 BLOCKED=0 SKIPPED=3 cleanup_ok=True，退出码 0。
（TRUST-01、SCHANNEL-01、CLN-03 在默认 skip 模式下为 SKIPPED，因为不尝试写当前用户根证书存储。）

退出码：0 无 FAIL 且清理 ok（环境项可 BLOCKED/SKIPPED）；1 有 FAIL 或清理未通过；2 指定 --require-windows-trust 但系统信任不可用。

## 为什么默认不安装根证书

t2 实测当前用户 Root 安装（certutil -user -addstore Root <临时证书>）被确认弹窗/UAC 阻塞而超时，证书未写入。
按队长决策：本地夹具保留为 TLS/协议回归层（Python ssl + curl.exe --cacert）；真实 WebClient 挂载验证改走运行时授权提供的真实服务，不在本目录保存任何真实账号或密码。不要绕过确认框，不写 HKLM，不重试安装。

仅当有人值守、可以亲自处理确认弹窗时才显式使用（本环境已知阻塞，不必重试）：

~~~powershell
python -B tests/e2e/run_fixture_selftest.py --windows-trust attempt
~~~

若被阻塞，脚本记 BLOCKED、回收子进程，并在 finally 中回读确认无证书/进程/临时目录残留。

## GUI 可见性回归（发布后复查新增）

~~~powershell
python -X utf8 tests/e2e/gui_visibility_probe.py
~~~

期望 `"result": "PASS"`，`checks=59`，`failures=[]`，退出码 0。该探针用于防止 `BS_GROUPBOX` 等装饰性子窗口在 Z 序中盖住内部交互控件的缺陷回归；它只读启动/关闭应用并使用隔离临时 APPDATA，不访问真实网络凭据或映射。

## 文件

| 文件 | 说明 |
| --- | --- |
| dav_fixture.py | HTTPS WebDAV 服务子进程：Basic 认证；OPTIONS、PROPFIND、PROPPATCH（仅回显不持久化）、GET/HEAD（单段 Range）、PUT（含 chunked）、DELETE、MKCOL、MOVE、COPY、LOCK/UNLOCK（进程内咨询锁）。只监听回环 127.0.0.1 与可选的同端口 [::1]。 |
| fixture_env.py | 生命周期助手：临时证书生成、当前用户 Root 只读/安装/删除、LocalFixture 启停与幂等 close、W:/X:/Y: 只读盘符守卫（绝不返回 Z:）。后续 E2E 可复用。 |
| run_fixture_selftest.py | 自检编排与 PASS/FAIL/BLOCKED/SKIPPED 证据输出。 |
| native_mapping.py | t6 独立原生 WNet 外部对照映射的查询/创建/清理（拒绝 Z:，凭据仅运行时环境变量）。 |
| plain_http_fixture.py | 仅回环、无认证的最小明文 HTTP WebDAV 测试端点（用于无凭据原生外部对照）。 |
| gui_probe.ps1 / gui_list_probe.py | t6 GUI 只读探针辅助。 |
| gui_visibility_probe.py | 发布后 GUI 复查新增：启动 dist/WinWebDAV.exe，检查 31 个直接子窗口/32 个后代控件、GROUPBOX Z 序、16 个交互控件的真实 WindowFromPoint 命中、正常关闭与隔离 APPDATA 无残留；PASS 退出 0。 |
| .gitignore | 忽略 __pycache__ 等本目录缓存。 |

## 安全与清理要点

- 合成测试密码每轮随机生成，只经环境变量传给夹具子进程；curl 用临时 netrc 文件（随临时目录删除）；日志不含 Authorization、密码或请求体。
- 自检默认不修改系统证书存储。证书仅在临时目录存在，随 close() 删除。
- close() 幂等：终止夹具子进程 → 校验端口关闭 → 如曾触碰当前用户 Root 则删除测试指纹并回读 → 删除临时目录（含私钥、netrc、测试数据）。
- 夹具只操作本次临时存储根；不读写真实账号、不接触 Z:、不创建任何网络映射。

## 局限

本地夹具不是通用 WebDAV 服务器：无 Win32* 扩展属性、无属性持久化、锁为咨询式且不强制、COPY 集合总是递归、无明文 HTTP/摘要/NTLM。详细方法语义、状态码与限制见 [docs/test-plan.md](../../docs/test-plan.md) 第 5 节。
