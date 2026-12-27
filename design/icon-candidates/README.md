# WinWebDAV 图标风格候选

> 状态更新：**已选定 02「霜蓝线稿」并应用于项目。** 其余 01、03、04、05 仅保留为设计备选，未进入构建。
> 技术接入、最终产物哈希与验证边界见 [docs/icon.md](../../docs/icon.md)。

![WinWebDAV 五种图标风格总览](WinWebDAV-icon-proposals.png)

## 设计命题

WinWebDAV 的核心动作是把远程 WebDAV 挂载成 Windows 本地盘符。因此五款都围绕 **「云 → 盘」** 展开：云代表远程存储，盘体与状态灯代表本地可用的驱动器。现有界面主色为 `#2563EB`。

## 候选一览

| 编号 | 名称 | 英文方向 | 关键词 | 当前状态 |
| --- | --- | --- | --- | --- |
| **01** | 云栖蓝 | Yunqi Blue · Fluent | 品牌蓝渐变、柔和立体、原生感 | 备选，未应用 |
| **02** ★ 已选定 | 霜蓝线稿 | Minimal Line / Frostline | 瓷白底、蓝墨线稿、暖橙点缀 | **已应用到主程序、CLI、窗口/托盘与安装器** |
| **03** | 日光积木 | Sunblock · Flat | 暖黄、粗描边、扁平贴纸 | 备选，未应用 |
| **04** | 像素云盘 | Pixel Drive | 32×32 像素、冰蓝云、琥珀盘、薄荷灯 | 备选，未应用 |
| **05** | 午夜霓虹 | Midnight Neon | 石墨暗底、青色与玫红霓虹管 | 备选，未应用 |

## 选定稿的交付位置

- 生产用矢量母版：[winwebdav.svg](../../crates/winwebdav-app/resources/winwebdav.svg)。
- 多尺寸 Windows 图标：[winwebdav.ico](../../crates/winwebdav-app/resources/winwebdav.ico)，10 帧（16–256 px）；其中 16/20 px 做了加粗光学校正。
- 选定时的原始候选源图与 512 px PNG 仍保存在 [source/](source/) 与 [preview/](preview/)，供对照，不参与构建。
- 下方总览图与各尺寸缩略图是选择阶段的记录，展示的是原始候选效果。

## 后续维护

日常重新构建使用 `scripts/build.ps1` 与 `scripts/build-installer.ps1`；新增 ICO 已随源码保存。若未来修改图标，需要同步更新 ICO、重新构建三个 exe，并更新安装器载荷锁、ISS 定义及构建脚本中对应的尺寸/哈希。