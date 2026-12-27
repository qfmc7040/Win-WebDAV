//! 非敏感连接配置的公共模型与内部校验辅助。

use crate::drive::{DriveLetter, DrivePreference};

/// 已保存的配置（返回值，不含密码）。
///
/// has_saved_password 仅表示对应密文文件是否存在，明文永不经公共 API 返回。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProfile {
    /// 不透明配置 id，格式固定为 p_ 加 16 个小写十六进制字符。
    pub id: String,
    /// 去除首尾 ASCII 空白后的配置名称。
    pub name: String,
    /// 规范化后的 URL。
    pub url: String,
    /// 盘符偏好（自动或固定）。
    pub drive: DrivePreference,
    /// 去除首尾 ASCII 空白后的用户名。
    pub username: String,
    /// 是否存在当前用户 DPAPI 加密的已保存密码。
    pub has_saved_password: bool,
}

/// save_profile 的输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInput {
    /// None 表示新建；Some 表示更新现有配置，未知 id 返回 ProfileNotFound。
    pub id: Option<String>,
    /// 原始配置名称；核心去除首尾 ASCII 空白后校验非空且不超过 128 个 Unicode 标量。
    pub name: String,
    /// 原始输入或规范化 URL 均可，核心内部重新规范化；允许保存 http 地址。
    pub url: String,
    /// 盘符偏好。
    pub drive: DrivePreference,
    /// 原始用户名；核心去除首尾 ASCII 空白后校验。
    pub username: String,
}

/// 去除首尾六种 ASCII 空白（空格、\t、\r、\n、\x0b、\x0c）；不裁剪非 ASCII 空白。
pub(crate) fn trim_ascii_ws(input: &str) -> &str {
    input.trim_matches(|character: char| {
        matches!(character, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c')
    })
}

/// 用户名在去除首尾 ASCII 空白后必须非空，且不含 NUL 或任何控制字符。
pub(crate) fn is_valid_username(username: &str) -> bool {
    !username.is_empty() && !username.chars().any(|character| character.is_control())
}

/// core 生成的配置 id 固定为 p_ 加 16 个小写十六进制字符；任何路径拼接前都必须通过此校验。
pub(crate) fn is_valid_profile_id(id: &str) -> bool {
    match id.strip_prefix("p_") {
        Some(rest) => {
            rest.len() == 16
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        None => false,
    }
}

/// 将盘符偏好转为 config.json 的存储字符串：auto 或大写字母加冒号。
pub(crate) fn drive_preference_to_stored(preference: DrivePreference) -> String {
    match preference {
        DrivePreference::Auto => String::from("auto"),
        DrivePreference::Fixed(drive) => drive.to_string(),
    }
}

/// 严格解析 config.json 的 drive 字段：仅接受小写字面量 auto，或规范形式的大写 D:..Z:。
pub(crate) fn stored_to_drive_preference(stored: &str) -> Option<DrivePreference> {
    if stored == "auto" {
        return Some(DrivePreference::Auto);
    }
    let parsed = DriveLetter::parse(stored).ok()?;
    if parsed.to_string() == stored {
        Some(DrivePreference::Fixed(parsed))
    } else {
        None
    }
}
