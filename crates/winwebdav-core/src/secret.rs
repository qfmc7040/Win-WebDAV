//! 敏感字符串与密码来源。

use std::fmt;

/// 内存中的敏感字符串。
///
/// - 私有字段；Clone 产生独立副本，各自 Drop 时尽力清零自己的缓冲区。
/// - Debug 固定输出脱敏占位，绝不包含原值；不实现 Display、Serialize、Deref 等可能被无意打印的 trait。
/// - 只能通过 expose_secret 显式读取；该清零为尽力而为，不宣称能抵御同用户管理员、内存转储或恶意调试器。
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// 将任意可转换为 String 的值包装为敏感字符串。
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// 仅供 winwebdav-core 内部与 MountBackend 实现者读取后传递。
    /// 调用者不得记录、打印、持久化或放入错误/命令行。
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(\"<redacted>\")")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        // SAFETY: as_mut_vec 返回的缓冲区由本 String 独占；写入字节 0 后的内容仍是合法 UTF-8。
        // 使用 volatile 写降低清零被优化删除的可能；之后由 String 的 Drop 释放缓冲区。
        let bytes = unsafe { self.0.as_mut_vec() };
        for byte in bytes.iter_mut() {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

/// 挂载时密码从何而来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordSource {
    /// 调用者已在内存中持有明文（UI 输入、CLI 从 stdin/env 读入）；允许为空串。
    Inline(SecretString),
    /// 使用该配置保存的 DPAPI 密文，由 core 内部解密；调用者永不接触明文。
    Saved {
        /// 已保存密码所属的配置 id；仅用于精确查找，不直接拼路径。
        profile_id: String,
    },
}
