//! 主窗口常显许可声明的精确文本与官方固定链接（纯常量，不触网、不启动外部程序）。
//!
//! 许可原文、LGPL-3.0-only 声明、GPLv3+FLOSS 例外与第三方声明仍随安装目录/发行物提供；
//! 这里只负责让用户在原生主窗口无需登录或联网即可直接读到：
//!   * WinFsp 完整版权句与官方仓库 URL；
//!   * WinWebDAV 自身源码采用 MIT，而发行二进制还包含 LGPL-3.0-only 的 winfsp / winfsp-sys 组件；
//!   * WinFsp 是独立第三方组件，完整许可证与第三方声明位于安装目录。

/// WinFsp 上游要求的完整版权句（必须逐字符一致，含 ASCII 连字符与 (C)）。
pub const WINFSP_COPYRIGHT_NOTICE: &str =
    "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos";

/// WinFsp 官方项目仓库（唯一的可点击链接目标；固定 HTTPS 常量，不接受外部输入）。
pub const WINFSP_PROJECT_URL: &str = "https://github.com/winfsp/winfsp";

/// 常显许可栏第四行：明确区分“WinWebDAV 自身源码 MIT”与“发行二进制还包含 LGPL-3.0-only 组件”。
///
/// 不能简写成“本项目以 MIT 发布”而让静态链接 winfsp / winfsp-sys 的发行二进制看似仅 MIT。
#[allow(dead_code)]
pub const LICENSE_BRIEF_NOTE: &str =
    "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。";

/// 常显许可栏第五行：WinFsp 是独立第三方组件，完整许可证与第三方声明位于安装目录。
#[allow(dead_code)]
pub const LICENSE_THIRD_PARTY_NOTE: &str =
    "WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。";

/// 当前语言的常显许可说明（与中文常量表达相同法律事实）。
pub fn license_brief_note() -> &'static str {
    crate::i18n::t("license.brief_note")
}

/// 当前语言的 WinFsp 第三方组件说明。
pub fn license_third_party_note() -> &'static str {
    crate::i18n::t("license.third_party_note")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winfsp_copyright_sentence_is_exact() {
        assert_eq!(
            WINFSP_COPYRIGHT_NOTICE,
            "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
        );
        // 防止全角连字符/版权符号/多余空白等肉眼近似但并非上游原文的变体。
        assert!(!WINFSP_COPYRIGHT_NOTICE.contains('©'));
        assert_eq!(WINFSP_COPYRIGHT_NOTICE.matches("WinFsp - ").count(), 1);
        assert!(WINFSP_COPYRIGHT_NOTICE.ends_with("Bill Zissimopoulos"));
        assert!(WINFSP_COPYRIGHT_NOTICE.is_ascii());
    }

    #[test]
    fn winfsp_url_is_fixed_official_https_only() {
        assert_eq!(WINFSP_PROJECT_URL, "https://github.com/winfsp/winfsp");
        assert!(WINFSP_PROJECT_URL.starts_with("https://"));
        assert_eq!(WINFSP_PROJECT_URL.matches("https://").count(), 1);
        assert_eq!(WINFSP_PROJECT_URL, WINFSP_PROJECT_URL.trim());
        assert!(!WINFSP_PROJECT_URL.contains(char::is_whitespace));
    }

    #[test]
    fn brief_note_distinguishes_mit_source_from_lgpl_binary_components() {
        assert_eq!(
            LICENSE_BRIEF_NOTE,
            "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。"
        );
        // 明确的三层信息：自有源码 MIT；发行二进制还包含 LGPL-3.0-only；具体组件名。
        assert!(LICENSE_BRIEF_NOTE.contains("WinWebDAV 自身源码采用 MIT 许可证"));
        assert!(LICENSE_BRIEF_NOTE.contains("发行二进制还包含 LGPL-3.0-only 组件"));
        assert!(LICENSE_BRIEF_NOTE.contains("winfsp 与 winfsp-sys"));
        // 不得让发行二进制看起来“仅 MIT”或对 winfsp crates 的许可失实。
        for overclaim in [
            "本项目以 MIT",
            "全部 MIT",
            "全部MIT",
            "二进制仅 MIT",
            "仅依赖系统组件",
            "winfsp 与 winfsp-sys 采用 MIT",
        ] {
            assert!(
                !LICENSE_BRIEF_NOTE.contains(overclaim),
                "overclaim: {overclaim}"
            );
        }
        assert!(!LICENSE_BRIEF_NOTE.contains('\n') && !LICENSE_BRIEF_NOTE.contains('\r'));
        // 旧的把 WinFsp 与 LGPL crates 混为一句的文案不得残留。
        assert!(!LICENSE_BRIEF_NOTE.contains("本项目 WinWebDAV 以 MIT 许可证发布"));
    }

    #[test]
    fn third_party_note_identifies_independent_winfsp_and_install_dir_notices() {
        assert_eq!(
            LICENSE_THIRD_PARTY_NOTE,
            "WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。"
        );
        assert!(LICENSE_THIRD_PARTY_NOTE.contains("WinFsp 是独立的第三方组件"));
        assert!(LICENSE_THIRD_PARTY_NOTE.contains("完整许可证与第三方声明见安装目录"));
        // 不把 WinFsp 服务/驱动说成本项目自有，也不宣称仅是系统组件。
        for overclaim in [
            "WinFsp 也是 MIT",
            "WinFsp以MIT",
            "仅依赖系统组件",
            "本项目自带 WinFsp",
        ] {
            assert!(!LICENSE_THIRD_PARTY_NOTE.contains(overclaim));
        }
        assert!(
            !LICENSE_THIRD_PARTY_NOTE.contains('\n') && !LICENSE_THIRD_PARTY_NOTE.contains('\r')
        );
    }

    #[test]
    fn combined_always_visible_notes_cover_all_required_license_facts() {
        let combined = format!("{LICENSE_BRIEF_NOTE} {LICENSE_THIRD_PARTY_NOTE}");
        for required in [
            "WinWebDAV 自身源码采用 MIT",
            "发行二进制还包含 LGPL-3.0-only",
            "winfsp 与 winfsp-sys",
            "WinFsp 是独立的第三方组件",
            "完整许可证与第三方声明见安装目录",
        ] {
            assert!(
                combined.contains(required),
                "missing required license fact: {required}"
            );
        }
        // 两行均为单行可读文本（避免静态控件因换行/截断导致自动化读取与屏幕显示不一致）。
        assert!(!combined.contains('\n') && !combined.contains('\r'));
    }
}
