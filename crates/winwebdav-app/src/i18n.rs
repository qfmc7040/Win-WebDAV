//! 可扩展的多语言资源层：内嵌 JSON 翻译、语言注册表与线程内当前语言。
//!
//! 翻译由 `resources/locales/<BCP 47>.json` 提供，`build.rs` 自动发现并生成内嵌索引；
//! 新增语言只需贡献一份 JSON，不需要改界面代码。缺失的键回退到简体中文（默认语言）。
//! 应用全部在 UI 线程运行；当前语言保存在线程局部，后台任务只传递结构化结果，
//! 状态、气泡、菜单等文案都在 UI 线程按当前语言生成。

use std::cell::Cell;
use std::collections::BTreeMap;

use serde::Deserialize;
use winwebdav_core::{CapacityReport, CapacityUnknownReason, CoreError, MountMode};

include!(concat!(env!("OUT_DIR"), "/embedded_locales.rs"));

/// 默认语言标签；旧版 ui.json 没有 language 字段时使用它。
pub const DEFAULT_LOCALE: &str = "zh-CN";
/// 简体中文键找不到时最终回退的语言标签。
const FALLBACK_LOCALE: &str = "zh-CN";

#[derive(Debug, Deserialize)]
struct RawLocale {
    locale: String,
    native_name: String,
    #[serde(default)]
    direction: Option<String>,
    messages: BTreeMap<String, String>,
}

/// 一份已加载的翻译资源。
pub struct Locale {
    code: String,
    native_name: String,
    /// 仅接受 ltr；预留给未来贡献者声明文本方向，当前 Win32 控件不启用 RTL 镜像。
    #[allow(dead_code)]
    direction: String,
    messages: BTreeMap<String, String>,
}

impl Locale {
    fn code(&self) -> &str {
        &self.code
    }

    fn native_name(&self) -> &str {
        &self.native_name
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.messages.get(key).map(String::as_str)
    }
}

struct Catalog {
    locales: Vec<Locale>,
    default_index: usize,
    fallback_index: usize,
}

fn catalog() -> &'static Catalog {
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut locales = Vec::with_capacity(EMBEDDED_LOCALES.len());
        for (expected_code, raw) in EMBEDDED_LOCALES {
            let parsed: RawLocale = serde_json::from_str(raw).unwrap_or_else(|error| {
                panic!("内嵌语言资源 {expected_code}.json 不是合法 JSON：{error}")
            });
            assert_eq!(
                parsed.locale, *expected_code,
                "语言资源内的 locale 字段必须与文件名（不含 .json）一致"
            );
            assert!(
                !parsed.native_name.trim().is_empty(),
                "语言资源 {expected_code}.json 缺少 native_name"
            );
            let direction = parsed.direction.unwrap_or_else(|| "ltr".to_owned());
            assert!(
                direction == "ltr",
                "语言资源 {expected_code}.json 的 direction 仅支持 ltr；RTL 镜像尚未实现"
            );
            locales.push(Locale {
                code: parsed.locale,
                native_name: parsed.native_name,
                direction,
                messages: parsed.messages,
            });
        }
        let find = |code: &str| locales.iter().position(|locale| locale.code() == code);
        let default_index = find(DEFAULT_LOCALE)
            .or_else(|| find(FALLBACK_LOCALE))
            .unwrap_or(0);
        let fallback_index = find(FALLBACK_LOCALE).unwrap_or(default_index);
        assert!(
            !locales.is_empty(),
            "至少需要一份内嵌语言资源（resources/locales/*.json）"
        );
        Catalog {
            locales,
            default_index,
            fallback_index,
        }
    })
}

thread_local! {
    /// 当前线程选择的语言索引；usize::MAX 表示使用默认语言。
    static CURRENT: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// 已注册语言数量。
pub fn locale_count() -> usize {
    catalog().locales.len()
}

/// 默认语言（简体中文）的索引。
pub fn default_index() -> usize {
    catalog().default_index
}

/// 按 BCP 47 标签查找已注册语言（精确匹配，大小写敏感）。
pub fn index_of(code: &str) -> Option<usize> {
    catalog()
        .locales
        .iter()
        .position(|locale| locale.code() == code)
}

/// 该语言标签是否有内嵌翻译。
pub fn is_supported(code: &str) -> bool {
    index_of(code).is_some()
}

/// 第 `index` 份语言的稳定标签（例如 `zh-CN` / `en-US`）。
pub fn code_at(index: usize) -> Option<&'static str> {
    catalog().locales.get(index).map(|locale| locale.code())
}

/// 第 `index` 份语言的自称（菜单与设置下拉框中显示，例如“简体中文”“English”）。
pub fn native_name_at(index: usize) -> Option<&'static str> {
    catalog()
        .locales
        .get(index)
        .map(|locale| locale.native_name())
}

/// 当前线程使用的语言索引；未设置或越界时为默认语言。
pub fn current_index() -> usize {
    let catalog = catalog();
    let selected = CURRENT.with(Cell::get);
    if selected < catalog.locales.len() {
        selected
    } else {
        catalog.default_index
    }
}

/// 切换当前线程的语言；越界索引返回 false 且保持原选择。
pub fn set_current(index: usize) -> bool {
    if index >= locale_count() {
        return false;
    }
    CURRENT.with(|slot| slot.set(index));
    true
}

/// 按语言标签切换当前线程语言；未知标签返回 None 且保持原选择。
pub fn set_locale(code: &str) -> Option<usize> {
    let index = index_of(code)?;
    set_current(index).then_some(index)
}

/// 恢复当前线程为默认语言（主要用于测试清理）。
#[cfg(test)]
pub fn reset_current() {
    CURRENT.with(|slot| slot.set(usize::MAX));
}

/// 当前线程是否使用默认语言（简体中文）。
pub fn is_default_locale() -> bool {
    current_index() == default_index()
}

/// 当前线程的语言标签（测试与诊断使用）。
#[cfg(test)]
pub fn current_code() -> &'static str {
    let catalog = catalog();
    catalog.locales[current_index()].code()
}

/// 当前线程的语言自称。
pub fn current_native_name() -> &'static str {
    let catalog = catalog();
    catalog.locales[current_index()].native_name()
}

/// 取当前语言下的翻译；缺失时依次回退到默认语言与键名本身，绝不 panic。
pub fn t(key: &str) -> &'static str {
    let catalog = catalog();
    let current = &catalog.locales[current_index()];
    if let Some(text) = current.get(key) {
        return text;
    }
    if let Some(text) = catalog.locales[catalog.fallback_index].get(key) {
        return text;
    }
    if let Some(text) = catalog.locales[catalog.default_index].get(key) {
        return text;
    }
    // 仅在内置资源漏键时走到这里：返回带键名的可读占位并保留少量泄漏以便统一 &'static str 返回。
    Box::leak(format!("[{key}]").into_boxed_str())
}

/// 取当前语言的模板并替换 `{name}` 命名占位符。未知占位符保持原样，便于测试发现拼写错误。
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    let mut out = t(key).to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// 核心错误码的通用本地化文本。默认中文保留 core 返回的详细原文；
/// 其他语言按冻结的 ErrorCode 给出对应说明，避免混入中文。
pub fn core_error_text(error: &CoreError) -> String {
    if is_default_locale() {
        return error.message.clone();
    }
    let key = format!("core.error.{}", error.code.as_str().to_ascii_lowercase());
    let base = t(&key);
    match error.win32_code {
        Some(code) if !base.contains("Win32") => format!("{base} (Win32 error {code})"),
        _ => base.to_owned(),
    }
}

/// 界面展示的完整挂载方式名称（WinFsp / WebClient）。
pub fn mount_mode_name(mode: MountMode) -> &'static str {
    match mode {
        MountMode::WinFsp => t("mode.name.winfsp"),
        MountMode::WebClient => t("mode.name.webclient"),
    }
}

/// 已挂载驱动器列表中的简短挂载方式名称（列宽有限）。
pub fn mount_mode_table_name(mode: MountMode) -> &'static str {
    match mode {
        MountMode::WinFsp => t("mode.table.winfsp"),
        MountMode::WebClient => t("mode.table.webclient"),
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

/// 与 core 的容量策略一致，按当前语言输出真实容量或明确的未知说明。
pub fn capacity_text(capacity: CapacityReport) -> String {
    match capacity {
        CapacityReport::Known {
            total_bytes,
            used_bytes,
            free_bytes,
        } => {
            let total = format_bytes(total_bytes);
            let used = format_bytes(used_bytes);
            let free = format_bytes(free_bytes);
            tf(
                "capacity.known",
                &[("total", &total), ("used", &used), ("free", &free)],
            )
        }
        CapacityReport::Unknown {
            reason: CapacityUnknownReason::WebClientMode,
        } => t("capacity.unknown.webclient").to_owned(),
        CapacityReport::Unknown { .. } => t("capacity.unknown").to_owned(),
    }
}

/// 便于测试与诊断：列出 ErrorCode 在资源文件中应使用的键后缀。
#[cfg(test)]
pub fn error_code_key(code: winwebdav_core::ErrorCode) -> String {
    format!("core.error.{}", code.as_str().to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use winwebdav_core::ErrorCode;

    fn placeholders(template: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                break;
            };
            let name = &after[..end];
            if !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            {
                found.insert(name.to_owned());
            }
            rest = &after[end + 1..];
        }
        found
    }

    #[test]
    fn bundled_registry_contains_chinese_and_english_with_consistent_metadata() {
        let catalog = catalog();
        assert_eq!(catalog.locales.len(), EMBEDDED_LOCALES.len());
        assert_eq!(code_at(default_index()), Some("zh-CN"));
        assert!(is_supported("zh-CN"));
        assert!(is_supported("en-US"));
        assert_eq!(native_name_at(index_of("zh-CN").unwrap()), Some("简体中文"));
        assert_eq!(native_name_at(index_of("en-US").unwrap()), Some("English"));
        for (index, locale) in catalog.locales.iter().enumerate() {
            assert_eq!(Some(locale.code()), code_at(index));
            assert!(!locale.native_name().trim().is_empty());
            assert!(
                !locale.messages.is_empty(),
                "{} has no messages",
                locale.code()
            );
            for (key, value) in &locale.messages {
                assert!(!key.trim().is_empty());
                assert!(
                    !value.is_empty(),
                    "{} has empty value for {key}",
                    locale.code()
                );
            }
        }
    }

    #[test]
    fn every_translation_covers_base_keys_with_matching_placeholders() {
        let catalog = catalog();
        let base = &catalog.locales[catalog.fallback_index];
        for locale in &catalog.locales {
            let missing: Vec<&str> = base
                .messages
                .keys()
                .filter(|key| !locale.messages.contains_key(*key))
                .map(String::as_str)
                .collect();
            assert!(
                missing.is_empty(),
                "{} missing keys: {missing:?}",
                locale.code()
            );
            let extra: Vec<&str> = locale
                .messages
                .keys()
                .filter(|key| !base.messages.contains_key(*key))
                .map(String::as_str)
                .collect();
            assert!(
                extra.is_empty(),
                "{} has unknown keys: {extra:?}",
                locale.code()
            );
            for (key, translated) in &locale.messages {
                let expected = placeholders(base.get(key).unwrap());
                let actual = placeholders(translated);
                assert_eq!(
                    actual,
                    expected,
                    "{} placeholders mismatch for {key}",
                    locale.code()
                );
                for name in &actual {
                    assert!(
                        translated.contains(&format!("{{{name}}}")),
                        "{} {key} lost placeholder {name}",
                        locale.code()
                    );
                }
                assert!(
                    !translated.contains('\r') && !translated.contains('\t'),
                    "{} {key} contains CR/TAB",
                    locale.code()
                );
            }
        }
    }

    #[test]
    fn english_ui_strings_do_not_leak_untranslated_han_characters() {
        let catalog = catalog();
        let locale = &catalog.locales[index_of("en-US").expect("en-US bundled")];
        let allow: BTreeSet<&str> = ["locale.native_name", "language.zh-CN"]
            .into_iter()
            .collect();
        let mut leaked = Vec::new();
        for (key, value) in &locale.messages {
            if allow.contains(key.as_str())
                || key == "about.structured"
                || key == "about.notices_header"
            {
                // about.structured 是英文声明；仍检查其正文不含中文（见下方单独断言）。
                if value
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
                {
                    leaked.push(key.clone());
                }
                continue;
            }
            if value
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
            {
                leaked.push(key.clone());
            }
        }
        assert!(
            leaked.is_empty(),
            "English strings contain Han characters: {leaked:?}"
        );
    }

    #[test]
    fn interpolation_uses_named_arguments_and_unknown_placeholders_survive() {
        let value = tf(
            "tray.tooltip.connected",
            &[("app", "WinWebDAV"), ("count", "3")],
        );
        assert!(value.contains("WinWebDAV"));
        assert!(value.contains('3'));
        assert!(!value.contains("{app") && !value.contains("{count"));
        assert_eq!(tf("nav.home", &[("unused", "x")]), t("nav.home"));
    }

    #[test]
    fn switching_language_is_thread_local_and_unknown_codes_are_rejected() {
        reset_current();
        assert_eq!(current_code(), "zh-CN");
        assert!(is_default_locale());
        let english = index_of("en-US").unwrap();
        assert_eq!(set_locale("en-US"), Some(english));
        assert_eq!(current_code(), "en-US");
        assert_ne!(t("nav.home"), "首页");
        assert!(!set_current(usize::MAX));
        assert_eq!(current_code(), "en-US");
        assert_eq!(set_locale("xx-YY"), None);
        reset_current();
        assert_eq!(current_code(), "zh-CN");
        assert_eq!(t("nav.home"), "连接");
    }

    #[test]
    fn every_core_error_code_has_a_translation_without_han_characters_in_english() {
        let codes = [
            ErrorCode::InvalidUrl,
            ErrorCode::UnsupportedScheme,
            ErrorCode::InsecureHttpNotAllowed,
            ErrorCode::InvalidDriveLetter,
            ErrorCode::InvalidCredentials,
            ErrorCode::InvalidProfile,
            ErrorCode::ProfileNotFound,
            ErrorCode::SavedPasswordUnavailable,
            ErrorCode::CredentialProtectionFailed,
            ErrorCode::DriveInUse,
            ErrorCode::NoFreeDriveLetter,
            ErrorCode::WebClientUnavailable,
            ErrorCode::AuthenticationFailed,
            ErrorCode::NetworkError,
            ErrorCode::MountFailed,
            ErrorCode::NotManaged,
            ErrorCode::NotConnected,
            ErrorCode::UnmountFailed,
            ErrorCode::ConfigCorrupt,
            ErrorCode::ConfigIo,
            ErrorCode::Internal,
            ErrorCode::WinFspUnavailable,
        ];
        let catalog = catalog();
        let english = &catalog.locales[index_of("en-US").unwrap()];
        for code in codes {
            let key = error_code_key(code);
            assert!(
                catalog.locales[catalog.fallback_index].get(&key).is_some(),
                "missing {key}"
            );
            let value = english
                .get(&key)
                .unwrap_or_else(|| panic!("en-US missing {key}"));
            assert!(!value
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
        }
    }

    #[test]
    fn capacity_text_formats_real_values_and_unknown_reasons_per_locale() {
        reset_current();
        let known = CapacityReport::Known {
            total_bytes: 10 * 1024 * 1024 * 1024,
            free_bytes: 9 * 1024 * 1024 * 1024,
            used_bytes: 1024 * 1024 * 1024,
        };
        assert_eq!(
            capacity_text(known),
            "容量：总计 10.00 GiB，已用 1.00 GiB，可用 9.00 GiB"
        );
        assert_eq!(
            capacity_text(CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }),
            "容量未知（服务端未提供配额）"
        );
        set_locale("en-US").unwrap();
        assert_eq!(
            capacity_text(known),
            "Total 10.00 GiB, used 1.00 GiB, free 9.00 GiB"
        );
        assert_eq!(
            capacity_text(CapacityReport::Unknown {
                reason: CapacityUnknownReason::WebClientMode
            }),
            "Capacity unknown (WebClient mode does not read server quota)"
        );
        reset_current();
    }

    #[test]
    fn core_error_text_keeps_chinese_detail_and_localizes_other_languages() {
        reset_current();
        let error = CoreError::new(ErrorCode::InvalidUrl, "WebDAV 地址无效：端口非法");
        assert_eq!(core_error_text(&error), "WebDAV 地址无效：端口非法");
        set_locale("en-US").unwrap();
        assert_eq!(core_error_text(&error), "Invalid WebDAV URL");
        let with_code = CoreError::with_win32(ErrorCode::NetworkError, "网络不可用", 1222);
        assert_eq!(
            core_error_text(&with_code),
            "Network unavailable or server unreachable (Win32 error 1222)"
        );
        reset_current();
    }

    #[test]
    fn placeholder_parser_handles_multiple_names() {
        let set = placeholders("a {first} b {second} {first}");
        let expected: BTreeMap<String, ()> = [("first".to_owned(), ()), ("second".to_owned(), ())]
            .into_iter()
            .collect();
        assert_eq!(set, expected.keys().cloned().collect());
    }
}
