#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Generate installer/assets/THIRD-PARTY-NOTICES.txt from the pinned license snapshot.

The snapshot (installer/deps-license-snapshot.json) is a frozen view of the
Windows x64 release dependency graph collected from `cargo tree --locked
--offline --target x86_64-pc-windows-msvc` joined with the locally cached
Cargo manifests. Regenerating the notices needs only this script and the
snapshot; it never touches the network.
"""
import json
import os
import sys
from collections import Counter

HERE = os.path.dirname(os.path.abspath(__file__))
ASSETS = os.path.normpath(os.path.join(HERE, '..', 'assets'))
SNAPSHOT = os.path.join(HERE, '..', 'deps-license-snapshot.json')
OUT = os.path.join(ASSETS, 'THIRD-PARTY-NOTICES.txt')

MSI_NAME = 'winfsp-2.2.26323.msi'
MSI_SIZE = 2220032
MSI_SHA = '36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19'
WINFS_SHA = '68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879'
WINFS_SENTENCE = 'WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos'
WINFS_URL = 'https://github.com/winfsp/winfsp'
WINFSP_RS_URL = 'https://github.com/SnowflakePowered/winfsp-rs'
PROJECT_URL = 'https://github.com/qfmc7040/Win-webdav'

def text_license_hint(expr):
    e = expr.upper()
    names = []
    if 'LGPL-3.0' in e:
        names.append('licenses/LGPL-3.0.txt（并见 licenses/GPL-3.0.txt）')
    if 'UNICODE-3.0' in e:
        names.append('licenses/Unicode-3.0.txt')
    if 'MIT' in e:
        names.append('licenses/MIT.txt')
    if 'APACHE-2.0' in e:
        names.append('licenses/Apache-2.0.txt')
    return ' / '.join(names)

def build():
    snap = json.load(open(SNAPSHOT, encoding='utf-8'))
    pkgs = snap['packages']
    assert len(pkgs) == 114, len(pkgs)
    counts = Counter(p['license'] for p in pkgs)
    L = []
    A = L.append
    A('WinWebDAV 0.2.0 — THIRD-PARTY NOTICES / 第三方软件与许可声明')
    A('=' * 78)
    A('本文件随 WinWebDAV 安装包及安装目录分发，适用于 WinWebDAV 0.2.0 的 Windows x64 发行物。')
    A('本文件是声明与许可索引，不是法律意见；完整许可原文位于安装目录 licenses\\ 子目录。')
    A('')
    A('一、本项目 WinWebDAV')
    A('-' * 78)
    A('WinWebDAV Copyright (c) 2026 qfmc7040')
    A('许可结构（准确表述）：')
    A('  * WinWebDAV 自身源码采用 MIT License；原始全文见安装目录 LICENSE（与仓库根 LICENSE 逐字节相同）。')
    A('  * 但发行的二进制不只包含 MIT 代码：WinWebDAV.exe 与 winwebdav-cli.exe 还静态链接了 LGPL-3.0-only')
    A('    组件 winfsp 0.13.3+winfsp-2.1 与 winfsp-sys 0.12.2+winfsp-2.1（见第三节）。MIT 只描述项目自有源码，')
    A('    不表示发行二进制整体仅受 MIT 约束，也不应把整个二进制或发行物称为“仅 MIT”或“全部 MIT”。')
    A('  * WinFsp 是独立第三方项目（GPLv3 + FLOSS 例外，见第二节），不是本项目 MIT 代码的一部分。')
    A('')
    A('二、WinFsp - Windows File System Proxy（官方安装器与系统组件）')
    A('-' * 78)
    A(WINFS_SENTENCE)
    A('WinFsp 项目仓库：' + WINFS_URL)
    A('WinFsp 是 Bill Zissimopoulos 的独立项目，本项目不拥有 WinFsp，也不对其提供担保。')
    A('')
    A('随安装包内嵌、并在安装目录 vendor\\winfsp\\ 下保留的官方安装器原件：')
    A('  文件名    : ' + MSI_NAME)
    A('  大小      : 2,220,032 字节')
    A('  SHA-256   : ' + MSI_SHA)
    A('  许可/签名 : 保留官方原件全部字节、内嵌许可与数字签名；未重打包、未改名内容、未打补丁、未重新签名。')
    A('  许可原文  : licenses\\WinFsp-LICENSE.txt（GPLv3 全文及 WinFsp FLOSS 例外；与仓库 vendor\\winfsp\\LICENSE.txt 逐字节相同）')
    A('              SHA-256 ' + WINFS_SHA)
    A('')
    A('WinFsp 以 GPLv3 为主许可，并附带允许 FLOSS 软件链接平台 WinFsp DLL、分发未修改官方安装器的例外。')
    A('WinFsp 是独立第三方组件，不归本项目所有；本项目自有源码采用 MIT（属 FLOSS），但发行二进制还包含')
    A('LGPL-3.0-only 组件 winfsp 与 winfsp-sys。产品运行时通过 winfsp 绑定调用用户机器上由官方安装器安装的')
    A('WinFsp DLL，不把 WinFsp 的 DLL/驱动静态并入本项目 exe，也不随本项目分发任何专有组件。')
    A('WinFsp 的安装/卸载由官方 MSI 与 Windows Installer 管理；卸载 WinWebDAV 不会卸载共享的 WinFsp。')
    A('')
    A('三、winfsp / winfsp-sys Rust crates（LGPL-3.0-only）— 单独声明')
    A('-' * 78)
    A('产品 exe 静态链接以下 Rust crates 的代码，因此必须单列。二者上游均采用 GNU Lesser General Public')
    A('License version 3 only（LGPL-3.0-only），上游项目：' + WINFSP_RS_URL)
    A('')
    A('  winfsp     | 0.13.3+winfsp-2.1 | 未修改上游源码；crates.io 归档 SHA-256 ab763d812d25be5ff6538bb8fa54339b5a210f5f2c26dfb589760563ee77d1d6（与 Cargo.lock checksum 相同）')
    A('  winfsp-sys | 0.12.2+winfsp-2.1 | 本项目使用本地修改版（见下）；上游 crates.io 归档 SHA-256 ccbd5e0f3ca3a2e672a38993120c825247360be56d5592e122f02dbe17595f3a')
    A('')
    A('winfsp（未修改）：上游 crates.io / rsproxy 镜像缓存归档 SHA-256 与 Cargo.lock checksum 一致。')
    A('winfsp-sys 本地修改版位于项目源码树 vendor/winfsp-sys（Cargo.toml [patch.crates-io] 指向它）；')
    A('与上游 0.12.2+winfsp-2.1 归档缓存逐文件比较，仅以下两个文件不同，src/lib.rs、src/bindings.rs 及其余文件未改：')
    A('  1. Cargo.toml：移除 bindgen 0.72.0、windows-registry 0.6.0 两个 build-dependencies，system 特性置空；')
    A('  2. build.rs：不再运行 bindgen/libclang，改为复制随包预生成的 src/bindings.rs，定位 vendor 内 winfsp/lib')
    A('     导入库（winfsp-x64.lib 等），并保留可选的 WINFSP_DLL_OUTPUT_PATH 复制行为。')
    A('  本地文件 SHA-256：build.rs 06d6a521d966ee6e53c7697e9adf401b6334ebec08156bc3d880b4e643a7cb66；')
    A('  src/bindings.rs fb488ffc3171d920ef3dbbbde9880e35c4b56e90ab738b96b9d3bb70254465bb；')
    A('  src/lib.rs 51f12dd97d719f3676b3612a6f07c95e08c830701a012f7293dcd8dc5248840c。')
    A('  vendor/winfsp-sys/winfsp 携带上游 2.1 的链接辅助文件（.lib/.dll/.pc/.gitrev）；本项目只用于链接，')
    A('  这些 DLL 不复制进 dist/ 或安装包，运行时只加载官方 WinFsp 2.2 安装的 winfsp-x64.dll。')
    A('')
    A('LGPL-3.0 许可全文：licenses\\LGPL-3.0.txt；其援引的 GPLv3 全文：licenses\\GPL-3.0.txt（亦包含于 WinFsp 许可原文）。')
    A('')
    A('对应源码/重链接材料说明（LGPL-3.0-only 义务提示）：')
    A('  * 未修改的 winfsp 0.13.3+winfsp-2.1：上游源码为 ' + WINFSP_RS_URL + ' 的该版本归档，crates.io 下载地址')
    A('    https://crates.io/api/v1/crates/winfsp/0.13.3%2Bwinfsp-2.1/download ，SHA-256 见上表。')
    A('  * 修改版 winfsp-sys：完整修改后源码位于本项目源码树 vendor/winfsp-sys（对应上游 crates.io 版本')
    A('    0.12.2+winfsp-2.1）；相对上游仅 Cargo.toml 与 build.rs 两个文件改动，src/bindings.rs、src/lib.rs 等未改。')
    A('  * 项目声明的源码仓库地址（git origin）：' + PROJECT_URL + ' 。')
    A('  * 重要状态说明：安装包本身只携带二进制、官方 MSI 原件与许可/声明文本，不附完整对应源码归档；')
    A('    本项目 v2 源码是否已提交/打标签并公开可匿名访问，须由发布负责人实际发布后核实，不能仅凭本声明')
    A('    或开发机路径视为已履行 LGPLv3 对应源码义务。符合条件的交付应随发行物提供与所持二进制对应的')
    A('    完整源码归档/可核验发布标签，以及 LGPLv3 要求的可重新链接材料或经法务确认的替代合规方案。')
    A('')
    A('四、Rust 第三方 crates 许可清单（Windows x64 发行构建图）')
    A('-' * 78)
    A('数据来源：cargo tree --locked --offline --target x86_64-pc-windows-msvc 的实际依赖集合（含构建/过程宏工具），')
    A('与构建准备时本机 Cargo 注册表缓存的各 crate 清单 license 字段合并；快照见仓库')
    A('installer/deps-license-snapshot.json。许可证表达式按上游 Cargo.toml 原文记录；校验和为 Cargo.lock 的')
    A('checksum（即 crates.io .crate 归档 SHA-256）。共 %d 个 crates（含上面的 winfsp；winfsp-sys 为本地补丁单列）。' % len(pkgs))
    A('')
    A('许可表达式分布：')
    for expr, n in sorted(counts.items(), key=lambda kv: (-kv[1], kv[0])):
        A('  %3d  %s' % (n, expr))
    A('')
    A('每个包一行：名称 | 版本 | 声明许可 | Cargo.lock SHA-256 | 上游仓库（缺省为 crates.io 页面）')
    A('')
    for p in pkgs:
        url = p.get('repository') or ('https://crates.io/crates/' + p['name'])
        A('%s %s | %s | %s | %s' % (p['name'], p['version'], p['license'], p['checksum'], url))
    A('')
    A('适用许可全文（安装目录 licenses\\）：')
    A('  * MIT：适用于纯 MIT 包、MIT OR Apache-2.0 / Apache-2.0 OR MIT / MIT/Apache-2.0 双许可包，')
    A('    以及 Unlicense OR MIT（memchr）与 Zlib OR Apache-2.0 OR MIT（bytemuck）中本项目选用的 MIT 选项。')
    A('  * Apache-2.0：适用于纯 Apache-2.0（sync_wrapper）、Apache-2.0 OR BSL-1.0（ryu，选 Apache-2.0）、')
    A('    Apache-2.0 OR MIT 及双许可包中本项目选用的 Apache-2.0 选项。')
    A('  * Unicode-3.0：适用于 18 个 ICU4X/IDNA 相关 Unicode 许可包，以及 unicode-ident 的')
    A('    (MIT OR Apache-2.0) AND Unicode-3.0 组合（同时提供 Unicode-3.0、MIT 与 Apache-2.0 全文）。')
    A('  * LGPL-3.0-only：winfsp（见第三节）；GPLv3 全文用于理解 LGPLv3 援引的条款。')
    A('  各 crate 的版权归其各自作者所有；上游归档内附有其版权与许可文件。Windows 名称与组件归 Microsoft。')
    A('')
    A('五、关于 Cargo.lock 中未进入 Windows x64 构建图的条目')
    A('-' * 78)
    A('Cargo.lock 为跨平台可复现构建还记录了 41 个仅用于其他目标/未启用可选特性的注册表条目（例如 wasm、')
    A('macOS、Linux、其他 Windows 架构导入库）。它们不在上述 Windows x64 release 依赖图中，未编译进本发行物，')
    A('本安装包也未分发其源码或目标代码，因此不是本发行物的第三方组件。为避免在离线环境凭猜测填写许可，')
    A('本声明不对这 41 项作许可断言；如需全部平台的许可元数据，请在具备对应平台缓存的环境重新生成快照。')
    A('')
    A('六、安装器构建工具说明')
    A('-' * 78)
    A('WinWebDAV-Setup.exe 由仓库脚本 scripts/build-installer.ps1 调用 Inno Setup 7 的 ISCC.exe 编译（本发布')
    A('使用 7.2.0-preview-1；https://jrsoftware.org/isinfo.php ；Inno Setup License）。Inno Setup 版权归 Jordan Russell、')
    A('Martijn Laan 等作者所有；编译生成的安装器运行库随此 Setup.exe 分发，不包含 Inno Setup 源代码。')
    A('Setup.exe 内嵌的 WinFsp MSI 为上述官方原件；内嵌的两个应用 exe 为最终 Rust release 产物。')
    A('')
    return '\n'.join(L) + '\n'

def main():
    data = build()
    os.makedirs(ASSETS, exist_ok=True)
    with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
        f.write(data)
    print('wrote %s (%d bytes, %d lines)' % (OUT, len(data.encode('utf-8')), data.count(chr(10))))

if __name__ == '__main__':
    main()
