//! “关于”页的固定公开信息与许可说明（仅常量/编译期内嵌文本，不触网、不执行外部程序）。

use crate::i18n;
#[cfg(test)]
use crate::license::{WINFSP_COPYRIGHT_NOTICE, WINFSP_PROJECT_URL};

/// 项目仓库（固定 HTTPS，编译期常量）。
pub const PROJECT_REPO_URL: &str = "https://github.com/qfmc7040/Win-webdav";
/// 作者 GitHub 主页（固定 HTTPS，编译期常量）。
pub const AUTHOR_GITHUB_URL: &str = "https://github.com/qfmc7040";
/// winfsp / winfsp-sys Rust 绑定上游仓库。
#[allow(dead_code)]
pub const WINFSP_RS_URL: &str = "https://github.com/SnowflakePowered/winfsp-rs";
/// 安装器致谢（可选链接展示在说明正文）。
#[allow(dead_code)]
pub const INNO_SETUP_URL: &str = "https://jrsoftware.org/isinfo.php";

/// 项目仓库链接的简体中文兼容常量；运行时文案来自语言资源。
#[allow(dead_code)]
pub const PROJECT_REPO_LINK_TEXT: &str = "项目仓库：https://github.com/qfmc7040/Win-webdav";
/// 作者链接的简体中文兼容常量；运行时文案来自语言资源。
#[allow(dead_code)]
pub const AUTHOR_GITHUB_LINK_TEXT: &str = "作者 GitHub 主页：https://github.com/qfmc7040";
/// winfsp-rs 上游链接的简体中文兼容常量；运行时文案来自语言资源。
#[allow(dead_code)]
pub const WINFSP_RS_LINK_TEXT: &str =
    "winfsp-rs 上游：https://github.com/SnowflakePowered/winfsp-rs";

/// “关于”页结构化说明的简体中文兼容常量；运行时按当前语言从资源读取同文。
#[allow(dead_code)]
pub const ABOUT_STRUCTURED_TEXT: &str = r#"WinWebDAV v0.2.1 — 原生 Windows WebDAV 虚拟磁盘与连接工具
原生 Win32 桌面应用：默认使用应用内 WinFsp 虚拟盘，也可由用户显式选择 WebClient 兼容模式回退；不自动切换模式。

项目与作者
著作权：Copyright (C) 2026 qfmc7040。WinWebDAV 自身源码采用 MIT 许可证（完整 MIT 原文见随发行物的 LICENSE）。
项目仓库：https://github.com/qfmc7040/Win-webdav
作者 GitHub 主页：https://github.com/qfmc7040

WinFsp（独立第三方组件）
WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos
官方仓库：https://github.com/winfsp/winfsp
WinFsp 项目按 GPLv3 发布，并附 FLOSS 特别例外；它是独立第三方组件，不由 WinWebDAV 所有，也不对其作出担保。
本应用运行时通过延迟加载调用已安装的官方 WinFsp 2.2；安装程序可随附未经修改的官方安装器，完整 GPLv3 与 FLOSS 例外原文随发行物提供。

winfsp / winfsp-sys Rust crates（LGPL-3.0-only）
产品发行二进制静态链接以下 LGPL-3.0-only 组件，不能将整个发行二进制描述为仅 MIT：
- winfsp 0.13.3+winfsp-2.1（上游绑定仓库：https://github.com/SnowflakePowered/winfsp-rs）
- winfsp-sys 0.12.2+winfsp-2.1 的本地修改版（仓库 vendor/winfsp-sys 对应源码；上游同为 SnowflakePowered/winfsp-rs）
随发行物提供 LGPL-3.0-only 许可原文、第三方声明、对应源码与获取方式；详见 THIRD-PARTY-NOTICES.txt 与安装目录。
WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。两类许可并存，各自的权利义务继续适用。

Rust 第三方依赖与安装器致谢
Rust 依赖的许可清单、版本、上游链接与本地修改说明见随发行物提供的 THIRD-PARTY-NOTICES.txt（亦位于安装目录）；第三方源码获取信息见同一声明与项目仓库。
安装器使用 Inno Setup 7 构建：https://jrsoftware.org/isinfo.php ，谨致谢意。
本页为只读说明；下方内嵌完整 THIRD-PARTY-NOTICES.txt 与许可文本摘要，供离线阅读。"#;

/// 编译期内嵌的完整第三方声明（文件不存在时构建失败，避免发布缺声明）。
pub const THIRD_PARTY_NOTICES: &str =
    include_str!("../../../installer/assets/THIRD-PARTY-NOTICES.txt");

/// 关于页链接控件的当前语言文本。
pub fn project_repo_link_text() -> &'static str {
    i18n::t("about.link.repo")
}

pub fn author_github_link_text() -> &'static str {
    i18n::t("about.link.author")
}

#[allow(dead_code)]
pub fn winfsp_rs_link_text() -> &'static str {
    i18n::t("about.link.rs")
}

/// “关于”页只读滚动区的全文：当前语言的结构化摘要 + 编译期内嵌通知全文。
pub fn about_detail_text() -> String {
    format!(
        "{}\n\n{}\n\n{THIRD_PARTY_NOTICES}",
        i18n::t("about.structured"),
        i18n::t("about.notices_header")
    )
}

/// 供测试断言的事实清单（精确版权句/链接/许可结构）。
#[cfg(test)]
pub fn all_displayed_text() -> String {
    format!(
        "{}\n{}\n{}\n{WINFSP_COPYRIGHT_NOTICE}\n{WINFSP_PROJECT_URL}\n{}\n{}",
        project_repo_link_text(),
        author_github_link_text(),
        winfsp_rs_link_text(),
        i18n::t("license.brief_note"),
        about_detail_text()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_text_contains_all_required_license_facts_and_links() {
        let text = all_displayed_text();
        for needle in [
            "WinWebDAV v0.2.1",
            "Copyright (C) 2026 qfmc7040",
            "WinWebDAV 自身源码采用 MIT 许可证",
            "发行二进制还包含 LGPL-3.0-only 组件",
            "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos",
            "https://github.com/winfsp/winfsp",
            "GPLv3",
            "FLOSS 特别例外",
            "独立第三方组件",
            "winfsp 0.13.3+winfsp-2.1",
            "winfsp-sys 0.12.2+winfsp-2.1",
            "本地修改版",
            "LGPL-3.0-only",
            "https://github.com/SnowflakePowered/winfsp-rs",
            "vendor/winfsp-sys",
            "对应源码",
            "THIRD-PARTY-NOTICES.txt",
            "安装目录",
            "Inno Setup 7",
            "https://jrsoftware.org/isinfo.php",
            "https://github.com/qfmc7040/Win-webdav",
            "https://github.com/qfmc7040",
            "不能将整个发行二进制描述为仅 MIT",
        ] {
            assert!(text.contains(needle), "missing About fact: {needle}");
        }
    }

    #[test]
    fn about_links_are_fixed_https_whitelist_and_notices_are_embedded_unmodified() {
        for url in [
            PROJECT_REPO_URL,
            AUTHOR_GITHUB_URL,
            WINFSP_RS_URL,
            INNO_SETUP_URL,
            WINFSP_PROJECT_URL,
        ] {
            assert!(url.starts_with("https://"), "{url}");
            assert_eq!(url, url.trim());
            assert!(!url.contains('\n') && !url.contains('\r'));
        }
        assert!(
            THIRD_PARTY_NOTICES.len() > 20_000,
            "full notices must be embedded at compile time"
        );
        assert!(about_detail_text().ends_with(THIRD_PARTY_NOTICES));
        assert!(THIRD_PARTY_NOTICES.contains("WinFsp"));
        assert!(THIRD_PARTY_NOTICES.contains("LGPL-3.0-only"));
    }
}
