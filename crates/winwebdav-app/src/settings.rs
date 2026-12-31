//! 界面设置 ui.json：精确 schema、严格容错与原子写入（仅 GUI 读写，不含任何凭据）。
//!
//! 路径由核心解析的数据目录决定（默认安装目录 data\\ui.json）；旧版位于 %APPDATA%\\WinWebDAV\\ui.json。
//! 文件缺失时使用全部默认值且不提示；
//! 已识别字段只要有一项非法就整份无效并回退全部默认值（尤其不部分读取 auto_remount）；
//! 在用户显式修改设置前不会重写损坏文件。写入走同目录临时文件 + 刷新 + MoveFileExW 原子替换，
//! 失败时清理临时文件并保留旧文件。

use std::fmt::{self, Write as FmtWrite};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as IoWrite};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};

use crate::i18n;

/// 唯一受支持的 schema_version。
pub const UI_SCHEMA_VERSION: u64 = 1;
/// 数据目录名（位于 %APPDATA% 之下）。
pub const APP_DATA_DIR_NAME: &str = "WinWebDAV";
/// 界面设置文件名。
pub const UI_FILE_NAME: &str = "ui.json";

/// 主窗口关闭按钮（WM_CLOSE）的持久化策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseAction {
    /// 每次询问（默认；损坏/不可写时的回退值）。
    #[default]
    Ask,
    /// 直接隐藏到托盘，不询问。
    MinimizeToTray,
    /// 直接进入统一安全退出，不询问。
    Exit,
}

impl CloseAction {
    /// ui.json 中的精确字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::MinimizeToTray => "minimize_to_tray",
            Self::Exit => "exit",
        }
    }

    /// 仅接受三个精确小写枚举值。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ask" => Some(Self::Ask),
            "minimize_to_tray" => Some(Self::MinimizeToTray),
            "exit" => Some(Self::Exit),
            _ => None,
        }
    }
}

/// 挂载模式偏好的纯字符串枚举（与后续 core MountMode 解耦，避免跨 crate 版本耦合）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MountModeSetting {
    /// 应用内 WinFsp 虚拟盘（默认）。
    #[default]
    WinFsp,
    /// 系统 WebClient/WNet 回退。
    WebClient,
}

impl MountModeSetting {
    /// ui.json 中的精确字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WinFsp => "winfsp",
            Self::WebClient => "webclient",
        }
    }

    /// 界面状态/托盘/自动重挂提示使用的显示名。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::WinFsp => "WinFsp",
            Self::WebClient => "WebClient",
        }
    }

    /// 仅接受两个精确小写枚举值。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "winfsp" => Some(Self::WinFsp),
            "webclient" => Some(Self::WebClient),
            _ => None,
        }
    }
}

/// 5C 自动重挂意图条目：只含配置 id 与模式，绝不含密码/令牌。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRemountEntry {
    pub profile_id: String,
    pub mode: MountModeSetting,
}

/// ui.json 的完整内存表示（schema_version 固定为 1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSettings {
    pub close_action: CloseAction,
    pub default_mount_mode: MountModeSetting,
    /// 界面语言标签（BCP 47，例如 zh-CN / en-US）；旧文件缺失时默认简体中文。
    pub language: String,
    /// 启动（含开机自启与手动打开）后是否自动重连上次成功的配置；默认关闭。
    pub auto_connect: bool,
    /// 静默启动：开机自启或手动启动时直接常驻托盘，不显示主窗口；默认关闭，旧文件缺失该字段时按关闭处理。
    pub silent_start: bool,
    pub auto_remount: Vec<AutoRemountEntry>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            close_action: CloseAction::Ask,
            default_mount_mode: MountModeSetting::WinFsp,
            language: i18n::DEFAULT_LOCALE.to_owned(),
            auto_connect: false,
            silent_start: false,
            auto_remount: Vec::new(),
        }
    }
}

/// 结构/读取错误的脱敏分类；不携带文件内容或路径。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    NotJson,
    NotObject,
    UnsupportedSchema,
    InvalidCloseAction,
    InvalidMountMode,
    InvalidAutoRemount,
    InvalidAutoConnect,
    InvalidSilentStart,
    InvalidLanguage,
    ReadFailed,
    NotUtf8,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = match self {
            Self::NotJson => "settings.error.not_json",
            Self::NotObject => "settings.error.not_object",
            Self::UnsupportedSchema => "settings.error.unsupported_schema",
            Self::InvalidCloseAction => "settings.error.invalid_close_action",
            Self::InvalidMountMode => "settings.error.invalid_mount_mode",
            Self::InvalidAutoRemount => "settings.error.invalid_auto_remount",
            Self::InvalidAutoConnect => "settings.error.invalid_auto_connect",
            Self::InvalidSilentStart => "settings.error.invalid_silent_start",
            Self::InvalidLanguage => "settings.error.invalid_language",
            Self::ReadFailed => "settings.error.read_failed",
            Self::NotUtf8 => "settings.error.not_utf8",
        };
        f.write_str(i18n::t(key))
    }
}

impl std::error::Error for SettingsError {}

/// 原子写入失败的脱敏分类（仅含 Win32 错误码，不含路径/文件内容）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveError {
    /// APPDATA 缺失/不可用：只能保留在本次内存中。
    Unavailable,
    CreateDirectory(u32),
    CreateTemp(u32),
    Write(u32),
    Replace(u32),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (key, code) = match self {
            Self::Unavailable => ("settings.save.unavailable", None),
            Self::CreateDirectory(code) => ("settings.save.create_dir", Some(*code)),
            Self::CreateTemp(code) => ("settings.save.create_temp", Some(*code)),
            Self::Write(code) => ("settings.save.write", Some(*code)),
            Self::Replace(code) => ("settings.save.replace", Some(*code)),
        };
        match code {
            Some(code) => f.write_str(&i18n::tf(key, &[("code", &code.to_string())])),
            None => f.write_str(i18n::t(key)),
        }
    }
}

impl std::error::Error for SaveError {}

/// 严格的 profile_id 规则：ASCII 小写 p_ 加 16 位小写十六进制。
pub fn is_valid_profile_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 18
        && bytes[0] == b'p'
        && bytes[1] == b'_'
        && bytes[2..]
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

// ---------- 自包含的严格 JSON（RFC 8259）解析与序列化 ----------
//
// ui.json 只有四个已识别字段；为避免给原生应用引入额外第三方依赖，这里实现小型递归下降解析器：
// 完整校验标准 JSON 语法（未知字段也必须是合法 JSON），字符串按 JSON 转义/代理对解码，
// 数字按 RFC 8259 语法校验；对象成员重复时与常见 JSON 库一致取最后出现的值。

#[derive(Debug, Clone, PartialEq, Eq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

const JSON_MAX_DEPTH: usize = 128;

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn parse_document(mut self) -> Option<JsonValue> {
        self.skip_ws();
        let value = self.parse_value(0)?;
        self.skip_ws();
        (self.pos == self.bytes.len()).then_some(value)
    }

    fn skip_ws(&mut self) {
        while let Some(&byte) = self.bytes.get(self.pos) {
            if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn consume_literal(&mut self, literal: &[u8]) -> bool {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            true
        } else {
            false
        }
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonValue> {
        if depth > JSON_MAX_DEPTH {
            return None;
        }
        match self.peek()? {
            b'n' => self.consume_literal(b"null").then_some(JsonValue::Null),
            b't' => self
                .consume_literal(b"true")
                .then_some(JsonValue::Bool(true)),
            b'f' => self
                .consume_literal(b"false")
                .then_some(JsonValue::Bool(false)),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth),
            b'{' => self.parse_object(depth),
            b'-' | b'0'..=b'9' => self.parse_number().map(JsonValue::Number),
            _ => None,
        }
    }

    fn parse_number(&mut self) -> Option<String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()
            .map(str::to_owned)
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let mut value = 0u16;
        for _ in 0..4 {
            let byte = *self.bytes.get(self.pos)?;
            self.pos += 1;
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return None,
            };
            value = (value << 4) | u16::from(digit);
        }
        Some(value)
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.peek() != Some(b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = *self.bytes.get(self.pos)?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let escape = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let scalar = if (0xD800..=0xDBFF).contains(&first) {
                                // 高代理必须紧跟 \u 低代理，共同组成一个 Unicode 标量。
                                if self.bytes.get(self.pos) != Some(&b'\\')
                                    || self.bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return None;
                                }
                                self.pos += 2;
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return None;
                                }
                                0x10000
                                    + (((u32::from(first) - 0xD800) << 10)
                                        | (u32::from(second) - 0xDC00))
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return None;
                            } else {
                                u32::from(first)
                            };
                            out.push(char::from_u32(scalar)?);
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1F => return None,
                _ if byte < 0x80 => {
                    out.push(byte as char);
                    self.pos += 1;
                }
                _ => {
                    // 输入已是合法 UTF-8 的 &str；逐字符推进并保持字节位置在字符边界。
                    let rest = std::str::from_utf8(&self.bytes[self.pos..]).ok()?;
                    let ch = rest.chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Option<JsonValue> {
        self.pos += 1; // [
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(JsonValue::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(JsonValue::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<JsonValue> {
        self.pos += 1; // {
        self.skip_ws();
        let mut members = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JsonValue::Object(members));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.parse_value(depth + 1)?;
            members.push((key, value));
            self.skip_ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Some(JsonValue::Object(members));
                }
                _ => return None,
            }
        }
    }
}

fn parse_json(input: &str) -> Option<JsonValue> {
    JsonParser::new(input).parse_document()
}

/// 对象成员重名时取最后出现的值（与 serde_json::Value 的 Map 语义一致）。
fn last_member<'a>(object: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    object
        .iter()
        .rev()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl UiSettings {
    /// 按 ADR-0003 §8.2 严格解析；任一已识别字段非法则整份返回 Err。
    pub fn from_json(input: &str) -> Result<Self, SettingsError> {
        let parsed = parse_json(input).ok_or(SettingsError::NotJson)?;
        let JsonValue::Object(object) = parsed else {
            return Err(SettingsError::NotObject);
        };

        match last_member(&object, "schema_version") {
            Some(JsonValue::Number(raw)) if raw == &UI_SCHEMA_VERSION.to_string() => {}
            _ => return Err(SettingsError::UnsupportedSchema),
        }

        let close_action = match last_member(&object, "close_action") {
            None => CloseAction::Ask,
            Some(JsonValue::String(text)) => {
                CloseAction::parse(text).ok_or(SettingsError::InvalidCloseAction)?
            }
            Some(_) => return Err(SettingsError::InvalidCloseAction),
        };

        let default_mount_mode = match last_member(&object, "default_mount_mode") {
            None => MountModeSetting::WinFsp,
            Some(JsonValue::String(text)) => {
                MountModeSetting::parse(text).ok_or(SettingsError::InvalidMountMode)?
            }
            Some(_) => return Err(SettingsError::InvalidMountMode),
        };

        // 语言字段缺省保持简体中文以兼容旧版 ui.json；只接受当前内嵌注册表中的语言标签。
        let language = match last_member(&object, "language") {
            None => i18n::DEFAULT_LOCALE.to_owned(),
            Some(JsonValue::String(text)) if i18n::is_supported(text) => text.clone(),
            Some(_) => return Err(SettingsError::InvalidLanguage),
        };

        let auto_connect = match last_member(&object, "auto_connect") {
            None => false,
            Some(JsonValue::Bool(value)) => *value,
            Some(_) => return Err(SettingsError::InvalidAutoConnect),
        };

        // 静默启动默认关闭：旧版 ui.json 缺失该字段时手动启动显示主窗口，仅显式 true 才静默常驻托盘。
        let silent_start = match last_member(&object, "silent_start") {
            None => false,
            Some(JsonValue::Bool(value)) => *value,
            Some(_) => return Err(SettingsError::InvalidSilentStart),
        };

        let auto_remount = match last_member(&object, "auto_remount") {
            None => Vec::new(),
            Some(JsonValue::Array(items)) => {
                let mut entries: Vec<AutoRemountEntry> = Vec::with_capacity(items.len());
                for item in items {
                    let JsonValue::Object(entry) = item else {
                        return Err(SettingsError::InvalidAutoRemount);
                    };
                    let profile_id = match last_member(entry, "profile_id") {
                        Some(JsonValue::String(text)) if is_valid_profile_id(text) => text.clone(),
                        _ => return Err(SettingsError::InvalidAutoRemount),
                    };
                    let mode = match last_member(entry, "mode") {
                        Some(JsonValue::String(text)) => MountModeSetting::parse(text)
                            .ok_or(SettingsError::InvalidAutoRemount)?,
                        _ => return Err(SettingsError::InvalidAutoRemount),
                    };
                    // 同一 profile_id 只保留一项：后出现的 mode 覆盖前者，保留首次位置。
                    if let Some(existing) = entries
                        .iter_mut()
                        .find(|existing| existing.profile_id == profile_id)
                    {
                        existing.mode = mode;
                    } else {
                        entries.push(AutoRemountEntry { profile_id, mode });
                    }
                }
                entries
            }
            Some(_) => return Err(SettingsError::InvalidAutoRemount),
        };

        Ok(Self {
            close_action,
            default_mount_mode,
            language,
            auto_connect,
            silent_start,
            auto_remount,
        })
    }

    /// 生成 schema_version=1 的合法 JSON 文本（成员顺序无关；绝不包含凭据字段）。
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        let _ = writeln!(out, "  \"schema_version\": {},", UI_SCHEMA_VERSION);
        out.push_str("  \"close_action\": ");
        push_json_string(&mut out, self.close_action.as_str());
        out.push_str(",\n  \"default_mount_mode\": ");
        push_json_string(&mut out, self.default_mount_mode.as_str());
        out.push_str(",\n  \"language\": ");
        push_json_string(&mut out, &self.language);
        out.push_str(",\n  \"auto_connect\": ");
        out.push_str(if self.auto_connect { "true" } else { "false" });
        out.push_str(",\n  \"silent_start\": ");
        out.push_str(if self.silent_start { "true" } else { "false" });
        out.push_str(",\n");
        if self.auto_remount.is_empty() {
            out.push_str("  \"auto_remount\": []\n}\n");
            return out;
        }
        out.push_str("  \"auto_remount\": [\n");
        let last = self.auto_remount.len() - 1;
        for (index, entry) in self.auto_remount.iter().enumerate() {
            out.push_str("    {\n      \"profile_id\": ");
            push_json_string(&mut out, &entry.profile_id);
            out.push_str(",\n      \"mode\": ");
            push_json_string(&mut out, entry.mode.as_str());
            out.push_str("\n    }");
            if index != last {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n}\n");
        out
    }
}

/// 一次加载的结果状态，用于区分无文件（无提示）与需要非阻塞提示的情况。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// 文件不存在：全部默认，无警告。
    Missing,
    /// 合法文件已加载。
    Loaded,
    /// 文件存在但不可读/非法：已回退全部默认值，需要提示且不得自动覆盖。
    Invalid(SettingsError),
    /// APPDATA 缺失/不可用：仅内存默认值，需要提示不可持久化。
    Unavailable,
}

/// 加载结果：任何失败都已安全回退为 UiSettings::default()。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedUiSettings {
    pub settings: UiSettings,
    pub status: LoadStatus,
}

/// 读取并解析给定路径；None 表示 APPDATA 不可用。
pub fn load_ui_settings(path: Option<&Path>) -> LoadedUiSettings {
    let Some(path) = path else {
        return LoadedUiSettings {
            settings: UiSettings::default(),
            status: LoadStatus::Unavailable,
        };
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return LoadedUiSettings {
                settings: UiSettings::default(),
                status: LoadStatus::Missing,
            };
        }
        Err(_) => {
            return LoadedUiSettings {
                settings: UiSettings::default(),
                status: LoadStatus::Invalid(SettingsError::ReadFailed),
            };
        }
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => {
            return LoadedUiSettings {
                settings: UiSettings::default(),
                status: LoadStatus::Invalid(SettingsError::NotUtf8),
            };
        }
    };
    match UiSettings::from_json(text) {
        Ok(settings) => LoadedUiSettings {
            settings,
            status: LoadStatus::Loaded,
        },
        Err(error) => LoadedUiSettings {
            settings: UiSettings::default(),
            status: LoadStatus::Invalid(error),
        },
    }
}

/// 从 APPDATA 推导 ui.json 的绝对路径；缺失、空值或相对路径都视为不可持久化。
pub fn default_ui_path() -> Option<PathBuf> {
    default_ui_path_from(std::env::var_os("APPDATA"))
}

/// 可注入环境值的纯路径推导（便于离线单测，不修改进程环境）。
pub fn default_ui_path_from(appdata: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let appdata = appdata?;
    if appdata.is_empty() {
        return None;
    }
    let root = PathBuf::from(appdata);
    if !root.is_absolute() {
        return None;
    }
    Some(root.join(APP_DATA_DIR_NAME).join(UI_FILE_NAME))
}

/// GUI 对 ui.json 的唯一读写入口。
#[derive(Debug, Clone)]
pub struct UiStore {
    path: Option<PathBuf>,
}

impl UiStore {
    /// 从进程环境读取 APPDATA 并加载；不会创建目录或文件。
    pub fn from_env() -> (Self, LoadedUiSettings) {
        let path = default_ui_path();
        let loaded = load_ui_settings(path.as_deref());
        (Self { path }, loaded)
    }

    /// 从核心解析后的软件数据目录加载 ui.json。
    pub fn with_data_dir(data_dir: &Path) -> (Self, LoadedUiSettings) {
        let path = Some(data_dir.join(UI_FILE_NAME));
        let loaded = load_ui_settings(path.as_deref());
        (Self { path }, loaded)
    }

    /// 使用显式路径（None 表示不可持久化）；供单测隔离 APPDATA。
    #[cfg(test)]
    pub fn with_path(path: Option<PathBuf>) -> (Self, LoadedUiSettings) {
        let loaded = load_ui_settings(path.as_deref());
        (Self { path }, loaded)
    }

    /// 是否具备可持久化路径（单测诊断用）。
    #[cfg(test)]
    pub fn is_persistent(&self) -> bool {
        self.path.is_some()
    }

    /// 重新读取磁盘（单测核对原子写入结果）。
    #[cfg(test)]
    pub fn load(&self) -> LoadedUiSettings {
        load_ui_settings(self.path.as_deref())
    }

    /// 原子保存：同目录临时文件 → 刷新到磁盘 → MoveFileExW 替换；失败清理临时文件且不损坏旧文件。
    pub fn save(&self, settings: &UiSettings) -> Result<(), SaveError> {
        match &self.path {
            Some(path) => save_settings_atomic(path, settings),
            None => Err(SaveError::Unavailable),
        }
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn io_code(error: &io::Error) -> u32 {
    error.raw_os_error().unwrap_or(0) as u32
}

fn wide_os_path(path: &std::ffi::OsStr) -> Vec<u16> {
    path.encode_wide().chain(std::iter::once(0)).collect()
}

fn create_temp_file(parent: &Path) -> Result<(PathBuf, fs::File), SaveError> {
    let pid = std::process::id();
    for _ in 0..32 {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{UI_FILE_NAME}.tmp-{pid}-{counter}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(SaveError::CreateTemp(io_code(&error))),
        }
    }
    Err(SaveError::CreateTemp(0))
}

/// 原子写入给定路径（供 UiStore 与单测使用）；成功时新旧文件要么完整旧值要么完整新值。
pub fn save_settings_atomic(path: &Path, settings: &UiSettings) -> Result<(), SaveError> {
    let parent = path.parent().ok_or(SaveError::Unavailable)?;
    if parent.as_os_str().is_empty() {
        return Err(SaveError::Unavailable);
    }
    fs::create_dir_all(parent).map_err(|error| SaveError::CreateDirectory(io_code(&error)))?;

    let text = settings.to_json();
    let (temp_path, mut file) = create_temp_file(parent)?;
    let write_result = (|| -> io::Result<()> {
        file.write_all(text.as_bytes())?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(SaveError::Write(io_code(&error)));
    }

    let from = wide_os_path(temp_path.as_os_str());
    let to = wide_os_path(path.as_os_str());
    // SAFETY: 两个缓冲均以 NUL 结尾且在调用期间存活；同目录替换保证卷一致；不跟随外部输入。
    let replaced = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if replaced == 0 {
        // SAFETY: GetLastError 只读取当前线程错误码。
        let code = unsafe { GetLastError() };
        let _ = fs::remove_file(&temp_path);
        return Err(SaveError::Replace(code));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!(
                "winwebdav-ui-settings-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create isolated temp dir");
            Self { path }
        }

        fn ui_path(&self) -> PathBuf {
            self.path.join(APP_DATA_DIR_NAME).join(UI_FILE_NAME)
        }

        fn files_under_root(&self) -> Vec<String> {
            let mut out = Vec::new();
            fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
                let Ok(entries) = fs::read_dir(dir) else {
                    return;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        walk(&path, base, out);
                    } else if let Ok(rel) = path.strip_prefix(base) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            walk(&self.path, &self.path, &mut out);
            out.sort();
            out
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    const VALID_FULL: &str = r#"{
        "schema_version": 1,
        "close_action": "minimize_to_tray",
        "default_mount_mode": "webclient",
        "language": "en-US",
        "silent_start": false,
        "auto_remount": [
            { "profile_id": "p_0123456789abcdef", "mode": "winfsp" },
            { "profile_id": "p_fedcba9876543210", "mode": "webclient" }
        ],
        "future_field": { "ignored": true }
    }"#;

    #[test]
    fn defaults_are_ask_winfsp_and_empty_remount() {
        let settings = UiSettings::default();
        assert_eq!(settings.close_action, CloseAction::Ask);
        assert_eq!(settings.default_mount_mode, MountModeSetting::WinFsp);
        assert_eq!(settings.language, "zh-CN");
        assert!(!settings.silent_start, "silent startup is off by default");
        assert!(settings.auto_remount.is_empty());
        assert_eq!(CloseAction::default(), CloseAction::Ask);
        assert_eq!(MountModeSetting::default(), MountModeSetting::WinFsp);
    }

    #[test]
    fn missing_fields_use_documented_defaults_and_unknown_fields_are_ignored() {
        let settings = UiSettings::from_json(r#"{"schema_version":1,"unknown":[1,2,3]}"#)
            .expect("minimal valid file");
        assert_eq!(settings, UiSettings::default());

        let parsed = UiSettings::from_json(VALID_FULL).expect("full valid file");
        assert_eq!(parsed.close_action, CloseAction::MinimizeToTray);
        assert_eq!(parsed.default_mount_mode, MountModeSetting::WebClient);
        assert_eq!(parsed.language, "en-US");
        assert!(
            !parsed.silent_start,
            "explicit false keeps the default visible launch"
        );
        assert_eq!(parsed.auto_remount.len(), 2);
        assert_eq!(parsed.auto_remount[0].profile_id, "p_0123456789abcdef");
        assert_eq!(parsed.auto_remount[0].mode, MountModeSetting::WinFsp);
        assert_eq!(parsed.auto_remount[1].mode, MountModeSetting::WebClient);
    }

    #[test]
    fn every_close_action_roundtrips_and_allows_ask_restore() {
        for (text, action) in [
            ("ask", CloseAction::Ask),
            ("minimize_to_tray", CloseAction::MinimizeToTray),
            ("exit", CloseAction::Exit),
        ] {
            assert_eq!(CloseAction::parse(text), Some(action));
            assert_eq!(action.as_str(), text);
            let settings = UiSettings {
                close_action: action,
                ..UiSettings::default()
            };
            let reloaded = UiSettings::from_json(&settings.to_json()).expect("roundtrip");
            assert_eq!(reloaded, settings);
        }
        assert_eq!(CloseAction::parse("ASK"), None);
        assert_eq!(CloseAction::parse("minimize"), None);
        assert_eq!(CloseAction::parse(""), None);
    }

    #[test]
    fn serialization_writes_exact_schema_fields_only() {
        let mut settings = UiSettings::from_json(VALID_FULL).expect("valid");
        settings.close_action = CloseAction::Exit;
        let text = settings.to_json();
        let parsed = parse_json(&text).expect("valid JSON output");
        let JsonValue::Object(object) = parsed else {
            panic!("serialized ui.json must be an object");
        };
        let mut keys: Vec<&str> = object.iter().map(|(key, _)| key.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "auto_connect",
                "auto_remount",
                "close_action",
                "default_mount_mode",
                "language",
                "schema_version",
                "silent_start"
            ]
        );
        assert!(matches!(
            last_member(&object, "schema_version"),
            Some(JsonValue::Number(raw)) if raw == "1"
        ));
        assert!(matches!(
            last_member(&object, "close_action"),
            Some(JsonValue::String(value)) if value == "exit"
        ));
        assert!(matches!(
            last_member(&object, "default_mount_mode"),
            Some(JsonValue::String(value)) if value == "webclient"
        ));
        assert!(
            matches!(
                last_member(&object, "language"),
                Some(JsonValue::String(value)) if value == "en-US"
            ),
            "language must roundtrip as the selected BCP 47 tag"
        );
        assert!(matches!(
            last_member(&object, "auto_connect"),
            Some(JsonValue::Bool(false))
        ));
        assert!(matches!(
            last_member(&object, "silent_start"),
            Some(JsonValue::Bool(false))
        ));
        let Some(JsonValue::Array(items)) = last_member(&object, "auto_remount") else {
            panic!("auto_remount must be an array");
        };
        assert_eq!(items.len(), 2);
        let expected = [
            ("p_0123456789abcdef", "winfsp"),
            ("p_fedcba9876543210", "webclient"),
        ];
        for (item, (expected_id, expected_mode)) in items.iter().zip(expected) {
            let JsonValue::Object(entry) = item else {
                panic!("auto_remount entry must be an object");
            };
            assert_eq!(
                entry.len(),
                2,
                "entry must contain exactly profile_id and mode"
            );
            assert!(matches!(
                last_member(entry, "profile_id"),
                Some(JsonValue::String(value)) if value == expected_id
            ));
            assert!(matches!(
                last_member(entry, "mode"),
                Some(JsonValue::String(value)) if value == expected_mode
            ));
        }
        // 默认空列表写出紧凑但合法的结构，便于人工检查。
        let empty = UiSettings::default().to_json();
        assert_eq!(
            empty,
            "{\n  \"schema_version\": 1,\n  \"close_action\": \"ask\",\n  \"default_mount_mode\": \"winfsp\",\n  \"language\": \"zh-CN\",\n  \"auto_connect\": false,\n  \"silent_start\": false,\n  \"auto_remount\": []\n}\n"
        );
        let lowered = text.to_lowercase();
        for forbidden in [
            "password",
            "secret",
            "dpapi",
            "token",
            "authorization",
            "cookie",
        ] {
            assert!(
                !lowered.contains(forbidden),
                "ui.json must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn json_parser_accepts_standard_syntax_in_unknown_fields_and_decodes_escapes() {
        let document = r#"{
            "schema_version": 1,
            "close_action": "\u0061sk",
            "unknown_null": null,
            "unknown_bool": [true, false],
            "unknown_number": [-0, 0, 1, -12.5e+3, 6.02E-23],
            "unknown_string": "quote\" slash\/ back\\ newline\n tab\t bell\u0008 formfeed\u000C carriage\r",
            "unknown_unicode": "中文 \u4e2d \uD83D\uDE00",
            "unknown_object": {"nested": [{"deep": {}}]}
        }"#;
        let settings =
            UiSettings::from_json(document).expect("unknown fields may use any JSON syntax");
        assert_eq!(settings.close_action, CloseAction::Ask);
        let parsed = parse_json(document).expect("parser accepts document");
        let JsonValue::Object(object) = parsed else {
            panic!("object expected");
        };
        assert_eq!(
            last_member(&object, "unknown_string"),
            Some(&JsonValue::String(
                "quote\" slash/ back\\ newline\n tab\t bell\u{0008} formfeed\u{000C} carriage\r"
                    .to_owned()
            ))
        );
        assert_eq!(
            last_member(&object, "unknown_unicode"),
            Some(&JsonValue::String("中文 中 😀".to_owned()))
        );
        assert_eq!(
            last_member(&object, "unknown_number"),
            Some(&JsonValue::Array(vec![
                JsonValue::Number("-0".to_owned()),
                JsonValue::Number("0".to_owned()),
                JsonValue::Number("1".to_owned()),
                JsonValue::Number("-12.5e+3".to_owned()),
                JsonValue::Number("6.02E-23".to_owned()),
            ]))
        );
        // 允许前导/尾随 JSON 空白（空格、TAB、CR、LF），BOM 与非 JSON 空白不接受。
        assert!(UiSettings::from_json(" \t\r\n{\"schema_version\":1}\n").is_ok());
        assert_eq!(
            UiSettings::from_json("\u{feff}{\"schema_version\":1}"),
            Err(SettingsError::NotJson)
        );
        assert_eq!(
            UiSettings::from_json("\u{3000}{\"schema_version\":1}"),
            Err(SettingsError::NotJson)
        );
    }

    #[test]
    fn json_parser_rejects_malformed_syntax_and_non_integer_schema_numbers() {
        let syntax_errors = [
            "{} trailing",
            "{\"schema_version\":1,}",
            "{\"schema_version\":1 \"close_action\":\"ask\"}",
            "{'schema_version':1}",
            "{schema_version:1}",
            "{\"schema_version\":01}",
            "{\"schema_version\":+1}",
            "{\"schema_version\":.5}",
            "{\"schema_version\":1.}",
            "{\"schema_version\":1e}",
            "{\"schema_version\":1,\"x\":NaN}",
            "{\"schema_version\":1,\"x\":Infinity}",
            "{\"schema_version\":1,\"x\":undefined}",
            "{\"schema_version\":1,\"x\":tru}",
            "{\"schema_version\":1,\"x\":[1,]}",
            "{\"schema_version\":1,\"x\":[,1]}",
            "{\"schema_version\":1,\"x\":[1 2]}",
            "{\"schema_version\":1,\"x\":{}} // comment",
            "{\"schema_version\":1,/*comment*/\"x\":1}",
            "{\"schema_version\":1,\"x\":\"unterminated}",
            "{\"schema_version\":1,\"x\":\"bad\\escape\"}",
            "{\"schema_version\":1,\"x\":\"bad\\u12G4\"}",
            "{\"schema_version\":1,\"x\":\"\\uD800\"}",
            "{\"schema_version\":1,\"x\":\"\\uDC00\"}",
            "{\"schema_version\":1,\"x\":\"\\uD800\\u0041\"}",
            "{\"schema_version\":1,\"x\":\"raw\nnewline\"}",
            "{\"schema_version\":1,\"x\":\"raw\u{0001}control\"}",
            "{\"schema_version\":1,\"x\":\"tail\" \"y\":1}",
        ];
        for input in syntax_errors {
            assert_eq!(
                UiSettings::from_json(input),
                Err(SettingsError::NotJson),
                "input={input:?}"
            );
        }
        // schema_version 必须是值为 1 的 JSON 整数；1.0/1e0/字符串/布尔/null 都不是整数 1。
        for input in [
            r#"{"schema_version":1.0}"#,
            r#"{"schema_version":1e0}"#,
            r#"{"schema_version":10e-1}"#,
            r#"{"schema_version":"1"}"#,
            r#"{"schema_version":true}"#,
            r#"{"schema_version":null}"#,
            r#"{"schema_version":[1]}"#,
            r#"{"schema_version":01}"#,
        ] {
            assert!(
                matches!(
                    UiSettings::from_json(input),
                    Err(SettingsError::UnsupportedSchema | SettingsError::NotJson)
                ),
                "input={input}"
            );
        }
        // 嵌套深度超过限制时整份按非法 JSON 处理，不栈溢出、不部分采用。
        let deep_unknown = format!(
            "{{\"schema_version\":1,\"close_action\":\"exit\",\"deep\":{}{}}}",
            "[".repeat(200),
            "]".repeat(200)
        );
        assert_eq!(
            UiSettings::from_json(&deep_unknown),
            Err(SettingsError::NotJson)
        );
    }

    #[test]
    fn invalid_documents_fall_back_to_all_defaults_never_partial_remount() {
        let cases: Vec<(&str, SettingsError)> = vec![
            ("", SettingsError::NotJson),
            ("{", SettingsError::NotJson),
            ("not json", SettingsError::NotJson),
            ("[]", SettingsError::NotObject),
            ("\"ask\"", SettingsError::NotObject),
            ("null", SettingsError::NotObject),
            ("{}", SettingsError::UnsupportedSchema),
            (r#"{"schema_version":2}"#, SettingsError::UnsupportedSchema),
            (r#"{"schema_version":0}"#, SettingsError::UnsupportedSchema),
            (
                r#"{"schema_version":"1"}"#,
                SettingsError::UnsupportedSchema,
            ),
            (
                r#"{"schema_version":1.0}"#,
                SettingsError::UnsupportedSchema,
            ),
            (
                r#"{"schema_version":null}"#,
                SettingsError::UnsupportedSchema,
            ),
            (
                r#"{"schema_version":1,"close_action":"exit","close_action":"bogus"}"#,
                SettingsError::InvalidCloseAction,
            ),
            (
                r#"{"schema_version":1,"close_action":"Exit"}"#,
                SettingsError::InvalidCloseAction,
            ),
            (
                r#"{"schema_version":1,"close_action":true}"#,
                SettingsError::InvalidCloseAction,
            ),
            (
                r#"{"schema_version":1,"close_action":null}"#,
                SettingsError::InvalidCloseAction,
            ),
            (
                r#"{"schema_version":1,"close_action":"exit","default_mount_mode":"smb"}"#,
                SettingsError::InvalidMountMode,
            ),
            (
                r#"{"schema_version":1,"default_mount_mode":1}"#,
                SettingsError::InvalidMountMode,
            ),
            (
                r#"{"schema_version":1,"default_mount_mode":null}"#,
                SettingsError::InvalidMountMode,
            ),
            (
                r#"{"schema_version":1,"auto_connect":"true"}"#,
                SettingsError::InvalidAutoConnect,
            ),
            (
                r#"{"schema_version":1,"auto_connect":1}"#,
                SettingsError::InvalidAutoConnect,
            ),
            (
                r#"{"schema_version":1,"auto_connect":null}"#,
                SettingsError::InvalidAutoConnect,
            ),
            (
                r#"{"schema_version":1,"silent_start":"true"}"#,
                SettingsError::InvalidSilentStart,
            ),
            (
                r#"{"schema_version":1,"silent_start":1}"#,
                SettingsError::InvalidSilentStart,
            ),
            (
                r#"{"schema_version":1,"silent_start":null}"#,
                SettingsError::InvalidSilentStart,
            ),
            (
                r#"{"schema_version":1,"auto_remount":{}}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":"p_0123456789abcdef"}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[1]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789abcdef"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789abcdef","mode":"smb"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789abcde","mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789abcdef0","mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789ABCDEF","mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"x_0123456789abcdef","mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":123,"mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            (
                r#"{"schema_version":1,"auto_remount":[{"profile_id":"p_0123456789abcdef","mode":1}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            // 前面的合法字段/条目不能“部分生效”：一旦后面非法，整份回退默认。
            (
                r#"{"schema_version":1,"close_action":"exit","auto_remount":[{"profile_id":"p_0123456789abcdef","mode":"winfsp"},{"profile_id":"bad","mode":"winfsp"}]}"#,
                SettingsError::InvalidAutoRemount,
            ),
            ("{\"schema_version\":1} trailing", SettingsError::NotJson),
        ];
        for (input, expected) in cases {
            assert_eq!(UiSettings::from_json(input), Err(expected), "input={input}");
        }
    }

    #[test]
    fn duplicate_profile_ids_keep_one_entry_with_later_mode() {
        let settings = UiSettings::from_json(
            r#"{"schema_version":1,"auto_remount":[
                {"profile_id":"p_0123456789abcdef","mode":"winfsp","unknown":1},
                {"profile_id":"p_fedcba9876543210","mode":"webclient"},
                {"profile_id":"p_0123456789abcdef","mode":"webclient"}
            ]}"#,
        )
        .expect("valid duplicates");
        assert_eq!(settings.auto_remount.len(), 2);
        assert_eq!(settings.auto_remount[0].profile_id, "p_0123456789abcdef");
        assert_eq!(settings.auto_remount[0].mode, MountModeSetting::WebClient);
        assert_eq!(settings.auto_remount[1].profile_id, "p_fedcba9876543210");
    }

    #[test]
    fn profile_id_validation_is_exact_ascii_lowercase() {
        assert!(is_valid_profile_id("p_0123456789abcdef"));
        assert!(!is_valid_profile_id("p_0123456789abcde"));
        assert!(!is_valid_profile_id("p_0123456789abcdef0"));
        assert!(!is_valid_profile_id("P_0123456789abcdef"));
        assert!(!is_valid_profile_id("p_0123456789abcdeF"));
        assert!(!is_valid_profile_id("p_0123456789abcdeg"));
        assert!(!is_valid_profile_id("p_0123456789abcde "));
    }

    #[test]
    fn appdata_path_derivation_rejects_missing_empty_and_relative() {
        assert_eq!(default_ui_path_from(None), None);
        assert_eq!(default_ui_path_from(Some(std::ffi::OsString::new())), None);
        assert_eq!(
            default_ui_path_from(Some(std::ffi::OsString::from("relative\\appdata"))),
            None
        );
        let base = std::env::temp_dir().join("winwebdav-ui-env-probe");
        assert_eq!(
            default_ui_path_from(Some(base.clone().into_os_string())),
            Some(base.join(APP_DATA_DIR_NAME).join(UI_FILE_NAME))
        );
    }

    #[test]
    fn missing_file_uses_defaults_without_creating_anything() {
        let dir = TempDir::new("missing");
        let (store, loaded) = UiStore::with_path(Some(dir.ui_path()));
        assert_eq!(loaded.settings, UiSettings::default());
        assert_eq!(loaded.status, LoadStatus::Missing);
        assert!(dir.files_under_root().is_empty());
        assert_eq!(store.load().status, LoadStatus::Missing);
        assert!(store.is_persistent());
    }

    #[test]
    fn unavailable_appdata_uses_in_memory_defaults_and_save_fails_cleanly() {
        let (store, loaded) = UiStore::with_path(None);
        assert_eq!(loaded.settings, UiSettings::default());
        assert_eq!(loaded.status, LoadStatus::Unavailable);
        assert!(!store.is_persistent());
        assert_eq!(
            store.save(&UiSettings::default()),
            Err(SaveError::Unavailable)
        );
    }

    #[test]
    fn invalid_or_unreadable_file_is_not_rewritten_by_load() {
        let dir = TempDir::new("corrupt");
        let path = dir.ui_path();
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let corrupted =
            br#"{"schema_version":1,"close_action":"exit","auto_remount":[{"profile_id":"bad""#;
        fs::write(&path, corrupted).expect("write corrupt fixture");
        let (store, loaded) = UiStore::with_path(Some(path.clone()));
        assert_eq!(loaded.settings, UiSettings::default());
        assert_eq!(loaded.status, LoadStatus::Invalid(SettingsError::NotJson));
        let _ = store.load();
        assert_eq!(fs::read(&path).expect("still readable"), corrupted);
        assert_eq!(dir.files_under_root(), vec!["WinWebDAV/ui.json".to_owned()]);

        fs::write(&path, [0xff, 0xfe, 0x00]).expect("write non utf8");
        assert_eq!(
            load_ui_settings(Some(&path)).status,
            LoadStatus::Invalid(SettingsError::NotUtf8)
        );

        // 目录占据 ui.json 路径：读取失败同样回退默认值，不崩溃。
        let blocked = TempDir::new("dir-as-file");
        let ui_as_dir = blocked.ui_path();
        fs::create_dir_all(&ui_as_dir).expect("mkdir named ui.json");
        assert_eq!(
            load_ui_settings(Some(&ui_as_dir)).status,
            LoadStatus::Invalid(SettingsError::ReadFailed)
        );
    }

    #[test]
    fn atomic_save_creates_directory_replaces_and_roundtrips_without_temp_leftovers() {
        let dir = TempDir::new("save");
        let path = dir.ui_path();
        let (store, loaded) = UiStore::with_path(Some(path.clone()));
        assert_eq!(loaded.status, LoadStatus::Missing);

        let mut settings = UiSettings::from_json(VALID_FULL).expect("valid");
        settings.close_action = CloseAction::MinimizeToTray;
        store
            .save(&settings)
            .expect("first explicit save creates valid file");
        assert_eq!(dir.files_under_root(), vec!["WinWebDAV/ui.json".to_owned()]);
        assert_eq!(
            store.load(),
            LoadedUiSettings {
                settings: settings.clone(),
                status: LoadStatus::Loaded
            }
        );

        settings.close_action = CloseAction::Ask;
        settings.auto_remount.clear();
        store.save(&settings).expect("atomic replace");
        assert_eq!(store.load().settings, settings);
        assert_eq!(dir.files_under_root(), vec!["WinWebDAV/ui.json".to_owned()]);
        let disk = fs::read_to_string(&path).expect("read final file");
        assert!(disk.contains("\"close_action\": \"ask\""));
    }

    #[test]
    fn failed_replace_preserves_old_file_and_cleans_temp_file() {
        let dir = TempDir::new("readonly");
        let path = dir.ui_path();
        let (store, _) = UiStore::with_path(Some(path.clone()));
        let old = UiSettings {
            close_action: CloseAction::Exit,
            ..UiSettings::default()
        };
        store.save(&old).expect("seed valid file");
        let old_bytes = fs::read(&path).expect("read old bytes");

        let original_permissions = fs::metadata(&path).expect("metadata").permissions();
        let mut read_only = original_permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).expect("mark read-only");

        let replacement = UiSettings {
            close_action: CloseAction::MinimizeToTray,
            ..UiSettings::default()
        };
        let result = store.save(&replacement);
        match result {
            Err(SaveError::Replace(code)) => assert_ne!(code, 0, "Win32 error code expected"),
            other => panic!("expected replace failure on read-only destination, got {other:?}"),
        }
        assert_eq!(fs::read(&path).expect("old file still readable"), old_bytes);

        // 恢复原始权限（而非显式 set_readonly(false)，避免 clippy 的跨平台告警；本 crate 仅面向 Windows）。
        fs::set_permissions(&path, original_permissions).expect("restore original permissions");
        assert_eq!(dir.files_under_root(), vec!["WinWebDAV/ui.json".to_owned()]);
    }

    #[test]
    fn failed_directory_creation_is_reported_without_panicking_or_leaking_files() {
        let dir = TempDir::new("blocked-parent");
        let blocker = dir.path.join("not-a-directory");
        fs::write(&blocker, b"file blocks directory creation").expect("write blocker");
        let path = blocker.join("WinWebDAV").join(UI_FILE_NAME);
        let (store, loaded) = UiStore::with_path(Some(path));
        assert_eq!(loaded.status, LoadStatus::Missing);
        assert!(matches!(
            store.save(&UiSettings::default()),
            Err(SaveError::CreateDirectory(_) | SaveError::CreateTemp(_))
        ));
        assert_eq!(
            fs::read(&blocker).expect("blocker untouched"),
            b"file blocks directory creation"
        );
        assert_eq!(dir.files_under_root(), vec!["not-a-directory".to_owned()]);
    }

    #[test]
    fn explicit_save_recovers_from_corrupt_file_by_atomic_replacement() {
        let dir = TempDir::new("recover");
        let path = dir.ui_path();
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, b"{broken").expect("write corrupt");
        let (store, loaded) = UiStore::with_path(Some(path.clone()));
        assert!(matches!(loaded.status, LoadStatus::Invalid(_)));
        let mut settings = loaded.settings.clone();
        settings.close_action = CloseAction::Exit;
        store
            .save(&settings)
            .expect("explicit modification writes valid replacement");
        assert_eq!(
            store.load(),
            LoadedUiSettings {
                settings,
                status: LoadStatus::Loaded
            }
        );
        assert_eq!(dir.files_under_root(), vec!["WinWebDAV/ui.json".to_owned()]);
    }

    #[test]
    fn language_defaults_to_chinese_for_legacy_files_and_roundtrips_registered_tags() {
        // 旧版文件没有 language 字段：保持既有中文界面，不影响其他设置。
        let legacy = UiSettings::from_json(
            r#"{"schema_version":1,"close_action":"minimize_to_tray","default_mount_mode":"webclient"}"#,
        )
        .expect("legacy document stays valid");
        assert_eq!(legacy.language, "zh-CN");
        assert_eq!(legacy.close_action, CloseAction::MinimizeToTray);
        assert_eq!(legacy.default_mount_mode, MountModeSetting::WebClient);

        let mut english = legacy.clone();
        english.language = "en-US".to_owned();
        let text = english.to_json();
        assert!(text.contains("\"language\": \"en-US\""));
        let reloaded = UiSettings::from_json(&text).expect("English preference roundtrips");
        assert_eq!(reloaded, english);
    }

    #[test]
    fn unsupported_or_mistyped_language_invalidates_the_whole_document() {
        for invalid in [
            r#"{"schema_version":1,"language":"ja-JP"}"#,
            r#"{"schema_version":1,"language":"en-us"}"#,
            r#"{"schema_version":1,"language":"en"}"#,
            r#"{"schema_version":1,"language":""}"#,
            r#"{"schema_version":1,"language":123}"#,
            r#"{"schema_version":1,"language":null}"#,
            r#"{"schema_version":1,"language":["en-US"]}"#,
            r#"{"schema_version":1,"close_action":"exit","language":"xx-XX"}"#,
        ] {
            assert_eq!(
                UiSettings::from_json(invalid),
                Err(SettingsError::InvalidLanguage),
                "document must be rejected as a whole: {invalid}"
            );
        }
        // 类型非法的 language 不得被当成缺省值。
        assert_eq!(
            UiSettings::from_json(r#"{"schema_version":1,"language":true}"#),
            Err(SettingsError::InvalidLanguage)
        );
        // 同一键重复时与既有 JSON 规则一致取最后出现的值。
        let duplicate =
            UiSettings::from_json(r#"{"schema_version":1,"language":"en-US","language":"zh-CN"}"#)
                .expect("last value wins");
        assert_eq!(duplicate.language, "zh-CN");
    }

    #[test]
    fn auto_connect_defaults_off_and_roundtrips_true_false() {
        assert!(!UiSettings::default().auto_connect);
        assert!(
            !UiSettings::from_json(r#"{"schema_version":1}"#)
                .unwrap()
                .auto_connect
        );
        for expected in [true, false] {
            let settings = UiSettings {
                auto_connect: expected,
                ..UiSettings::default()
            };
            let restored = UiSettings::from_json(&settings.to_json()).unwrap();
            assert_eq!(restored.auto_connect, expected);
        }
        // 重复键以最后出现的值为准，与其它字段一致。
        let duplicate = UiSettings::from_json(
            r#"{"schema_version":1,"auto_connect":true,"auto_connect":false}"#,
        )
        .unwrap();
        assert!(!duplicate.auto_connect);
    }

    #[test]
    fn silent_start_defaults_off_for_old_files_and_roundtrips_true_false() {
        let defaults = UiSettings::default();
        assert!(!defaults.silent_start, "silent startup is off by default");
        // 旧版 ui.json 没有 silent_start 字段（甚至可能没有 auto_connect）：升级后保持手动启动显示主窗口。
        let legacy = UiSettings::from_json(r#"{"schema_version":1,"close_action":"ask"}"#).unwrap();
        assert!(!legacy.silent_start);
        let minimal = UiSettings::from_json(r#"{"schema_version":1}"#).unwrap();
        assert!(!minimal.silent_start);
        assert_eq!(minimal, defaults);
        for expected in [true, false] {
            let settings = UiSettings {
                silent_start: expected,
                ..UiSettings::default()
            };
            let restored = UiSettings::from_json(&settings.to_json()).unwrap();
            assert_eq!(restored.silent_start, expected);
            assert_eq!(restored, settings);
        }
        // 重复键以最后出现的值为准，与其它字段一致。
        let duplicate = UiSettings::from_json(
            r#"{"schema_version":1,"silent_start":false,"silent_start":true}"#,
        )
        .unwrap();
        assert!(duplicate.silent_start);
    }
}
