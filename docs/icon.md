# WinWebDAV 应用图标：霜蓝线稿（Frostline）

项目已选用候选 **02「霜蓝线稿」** 作为 WinWebDAV 的应用图标，并完成主程序、CLI、运行时窗口/托盘与安装器的接入。视觉方向是瓷白底上的蓝色线稿：云代表远程 WebDAV，磁盘代表本地盘符，两枚暖橙圆点分别像状态灯与晨光。

## 母版与 Windows 图标

- 矢量母版：[winwebdav.svg](../crates/winwebdav-app/resources/winwebdav.svg)，512 × 512 viewBox，纯矢量，无外部位图或字体依赖。
- 生产图标：[winwebdav.ico](../crates/winwebdav-app/resources/winwebdav.ico)，含 **16 / 20 / 24 / 32 / 40 / 48 / 64 / 96 / 128 / 256 px** 共 10 帧，全部 32 位色。16 与 20 px 使用同设计的加粗描边、状态灯与浅蓝瓷边的光学校正，避免极小尺寸线条过细；24 px 及以上使用原稿。128 px 及以下为经典 DIB 帧，256 px 为 PNG 压缩帧。
- ICO 校验值：`066491cf45783477f2654e97c1c3b33d7cd700134744f1a5df29f2ad1c56f077`。
- README 展示图：[winwebdav.png](../crates/winwebdav-app/resources/winwebdav.png)，256 × 256 RGBA PNG（由选定原稿缩小并保留透明边角）；README 中居中按 **128 × 128** 显示，在 1× 与 2× 屏幕上保持清晰，也不会压过标题或正文。

## 已接入的位置

| 位置 | 接入方式 |
| --- | --- |
| `WinWebDAV.exe` 资源 | [主程序 app.rc](../crates/winwebdav-app/resources/app.rc) 用 `1 ICON "winwebdav.ico"` 嵌入，数值 ID 1、类型 `RT_GROUP_ICON`。保留原 Common Controls v6 清单。 |
| 主窗口 / 任务栏 | [icon.rs](../crates/winwebdav-app/src/icon.rs) 按 `SM_CXICON/SM_CYICON` 从当前模块资源加载大图标；[ui.rs](../crates/winwebdav-app/src/ui.rs) 将其设为窗口类的 `hIcon`。 |
| 标题栏小图标 / 托盘 | 同一加载器按 `SM_CXSMICON/SM_CYSMICON` 加载小图标，窗口类 `hIconSm` 与 [tray.rs](../crates/winwebdav-app/src/tray.rs) 的 `NOTIFYICONDATAW.hIcon` 共用。资源缺失时退回系统 `IDI_APPLICATION`；成功时不再使用系统默认图标。句柄以 `LR_SHARED` 加载，由系统管理，不调用 `DestroyIcon`。 |
| `winwebdav-cli.exe` 资源 | [CLI app.rc](../crates/winwebdav-cli/resources/app.rc) 通过 [CLI build.rs](../crates/winwebdav-cli/build.rs) 嵌入同一份图标，ID 同为 1；不复制第二份 ICO 素材。 |
| `WinWebDAV-Setup.exe` | [WinWebDAV.iss](../installer/WinWebDAV.iss) 设置 `SetupIconFile=..\crates\winwebdav-app\resources\winwebdav.ico`；安装后的应用与快捷方式继承 exe 图标，`UninstallDisplayIcon` 指向 `{app}\WinWebDAV.exe`。 |

资源编译只依赖 Windows SDK 自带 `rc.exe`，运行时无额外图标文件、DLL 或注册表项。

## 本次重建产物

| 文件 | 大小 | SHA-256 |
| --- | ---: | --- |
| [dist/WinWebDAV.exe](../dist/WinWebDAV.exe) | 3,283,456 | `7926107e74ae455cc187f7df46d9dad966ebc9781416b1ea3e4363790dbab758` |
| [dist/winwebdav-cli.exe](../dist/winwebdav-cli.exe) | 2,971,136 | `fa4789b210430c6bd9b49a157af1e995ca9428778f6772f18da08d3127fe59c3` |
| [dist/WinWebDAV-Setup.exe](../dist/WinWebDAV-Setup.exe) | 4,838,086 | `9d286cebbcc6584220625d979130f84436841823a29c2f120c29ad05ca307fc9` |

构建时已将 `installer/payload-lock.json` 与 `scripts/build-installer.ps1` 中应用/CLI 的尺寸与哈希同步为以上数值；WinFsp MSI 与其他许可文本载荷保持原值。构建入口仍是 `scripts/build.ps1` 与 `scripts/build-installer.ps1`。（`installer/WinWebDAV.iss` 中历史遗留的哈希字面量已在后续自动化加固中移除，见下。）

后续为安装器增加可选桌面快捷方式时，只重新构建了 `dist/WinWebDAV-Setup.exe`（上表已更新其尺寸与哈希），GUI 与 CLI 未变；`installer/assets/INSTALL.md` 已同步说明，`installer/payload-lock.json` 中 install-guide 载荷的尺寸与哈希同步为 31,135 字节、`63a67d52076e19625d34011497e11dd10eb5aa577469ca4f21e8b8ba8f5fc671`。

随后完成安装器哈希校验的自动化加固，并再次只重建了 `dist/WinWebDAV-Setup.exe`（上表已更新为加固后的产物）；GUI、CLI 与 `installer/payload-lock.json` 均未改变。[installer/WinWebDAV.iss](../installer/WinWebDAV.iss) 的安装后校验不再保存任何 SHA-256 字面量或手写默认值；[scripts/build-installer.ps1](../scripts/build-installer.ps1) 在每次编译前依据锁文件与本构建实际校验的 GUI/CLI 生成 `target/t8-inno-build/payload-hashes.generated.iss` 并通过 `--include` 注入，同时拒绝包含 64 位十六进制哈希字面量的安装器脚本。

本次验证：`scripts/build-installer.ps1 -TestBuild` 编译成功，隔离沙箱静默安装退出码 0，日志含 12 项 `PAYLOAD VERIFIED`、`INSTALL FILES VERIFIED` 与 `RESULT: SUCCESS action=INSTALL code=0`；`-PrereleaseSnapshot` 与正式 `dist` 构建均成功并生成同一哈希。回归测试 `tests/v2/verify_installer_hash_injection.py` 通过。正式安装包尚未在真机上执行安装或覆盖升级。

## 验证与边界

- `cargo test -p winwebdav-app --bin WinWebDAV`：106 通过；其中 `icon::tests::embedded_brand_icons_are_not_the_system_fallback` 验证大、小图标句柄可加载且不是系统默认图标。
- `cargo test -p winwebdav-cli`：24 通过（8 单元、15 CLI 契约、1 冒烟）。
- PE 资源检查：主程序与 CLI 均含数值 ID 1 的图标组及 10 个图标帧，逐帧字节与生产 ICO 一致；主程序 `RT_MANIFEST` 的 Common Controls 内容保留。安装器内 10 帧亦逐帧一致。
- 未启动发布版 GUI 做实机桌面截图；窗口/托盘的实际视觉观感未由自动化做像素级确认。正式安装器未实际安装到系统，安装后的 UAC/快捷方式外观未实机检查。
- 本次构建使用本机 Inno Setup 7.2.0-preview-1，编译器提示预览版不适合作为生产分发；本次未签名，也未重新执行整个项目的历史验收套件。
- 可选桌面快捷方式由 Inno `[Tasks]`/`[Icons]` 定义：沙箱变体实测静默默认不创建、显式 `/TASKS=desktopicon` 时创建指向 `WinWebDAV.exe` 且无参数的快捷方式、卸载后自动移除；真实管理员交互安装中的勾选与桌面显示未实机验证。
- `release/WinWebDAV-v0.2.0/` 是历史冻结交付快照，未修改；当前 README、旧验证/评审文档及 `tests/v2/evidence/` 仍记录改图标前的 `a270…/f064…/baf4…` 哈希，不能再用来校验新的 dist 产物。
