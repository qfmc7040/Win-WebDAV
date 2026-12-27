//! 盘符与驱动器相关基础类型。

use std::fmt;
use std::str::FromStr;

use crate::error::{CoreError, CoreResult, ErrorCode};

/// 合法盘符候选 D..=Z；内部表示保证为大写 ASCII 字母。私有字段防止构造非法值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DriveLetter(u8);

impl DriveLetter {
    /// 接受单个 ASCII 字母，可选一个尾随 ':'，忽略首尾 ASCII 空白，大小写均可；
    /// 规范化必须落在 D..=Z，否则返回 CoreError，错误码为 InvalidDriveLetter。
    pub fn parse(input: &str) -> CoreResult<Self> {
        // 显式采用 ASCII 空白集合（含 VT/FF），与 ADR §8.4 对 ASCII 空白的定义一致。
        let trimmed =
            input.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c'));
        let body = trimmed.strip_suffix(':').unwrap_or(trimmed);
        let mut chars = body.chars();
        let letter = match (chars.next(), chars.next()) {
            (Some(letter), None) if letter.is_ascii_alphabetic() => letter.to_ascii_uppercase(),
            _ => return Err(invalid_drive_letter()),
        };
        if !('D'..='Z').contains(&letter) {
            return Err(invalid_drive_letter());
        }
        Ok(Self(letter as u8))
    }

    /// 返回大写字母 'D'..='Z'。
    pub fn as_char(self) -> char {
        self.0 as char
    }

    /// 内部：按 Z 到 D 降序枚举全部合法候选盘符（供自动选盘使用）。
    pub(crate) fn candidates_descending() -> impl Iterator<Item = DriveLetter> {
        (b'D'..=b'Z').rev().map(DriveLetter)
    }
}

impl fmt::Display for DriveLetter {
    /// 固定输出「字母+冒号」形式，例如 W:。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.as_char())
    }
}

impl FromStr for DriveLetter {
    type Err = CoreError;

    /// 委托 DriveLetter::parse。
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

fn invalid_drive_letter() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidDriveLetter,
        "盘符无效：请输入 D: 到 Z: 之间的单个字母，可带一个尾随冒号（例如 W:）。",
    )
}

/// 配置里的盘符偏好；挂载时的目标由 MountRequest.drive 直接表达。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrivePreference {
    /// 由核心从 Z 到 D 自动选择第一个空闲候选盘符。
    Auto,
    /// 固定挂载到指定盘符。
    Fixed(DriveLetter),
}

/// 当前已连接的网络驱动器（列表项）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkDrive {
    /// 系统当前分配的盘符。
    pub drive: DriveLetter,
    /// 当前 Windows 报告的远程名（非空），用于显示；可能无法规范化，不得 panic。
    pub remote_name: String,
    /// true 当且仅当托管记录存在且与当前远程名匹配；否则为外部映射。
    pub managed: bool,
}
