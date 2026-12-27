//! 冻结的错误模型：ErrorCode（21 个变体）、CoreError 与 CoreResult。

use std::fmt;

/// 公共错误码。v1 的 21 个变体冻结不变；v2 只追加 [`ErrorCode::WinFspUnavailable`]（ADR-0003 §7.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// URL 语法、字符、端口、路径或点段不符合 ADR §8.4。
    InvalidUrl,
    /// 带协议但协议不是 http/https。
    UnsupportedScheme,
    /// 规范化协议为 http 且请求未显式允许明文 HTTP。
    InsecureHttpNotAllowed,
    /// 显式盘符解析失败或不在 D..=Z。
    InvalidDriveLetter,
    /// 用户名为空/含控制字符，或密码含 NUL。
    InvalidCredentials,
    /// 配置名称无效（去空白后为空或超过 128 个 Unicode 标量）。
    InvalidProfile,
    /// 指定的配置 id 不存在。
    ProfileNotFound,
    /// 使用 Saved 密码但无密文，或请求的 URL/用户名与配置不一致。
    SavedPasswordUnavailable,
    /// DPAPI 加密失败、密文解密失败或密文格式无效。
    CredentialProtectionFailed,
    /// 显式或竞态下盘符已被占用（含被系统卷占用）。
    DriveInUse,
    /// 自动模式下 D..=Z 没有空闲盘符。
    NoFreeDriveLetter,
    /// 后端返回或诊断确认 WebClient 服务/WebDAV 重定向器不可用。
    WebClientUnavailable,
    /// 系统报告凭据、权限或凭据会话冲突类失败。
    AuthenticationFailed,
    /// 系统报告网络路径不可用、连接断开或无网络。
    NetworkError,
    /// 其他 WNet 建连失败（含未细分的扩展错误）。
    MountFailed,
    /// 卸载目标是外部映射、没有托管记录或记录远程名与当前不匹配。
    NotManaged,
    /// 卸载目标当前不是已连接的网络驱动器。
    NotConnected,
    /// WNet 取消连接失败（如被占用、拒绝访问）。
    UnmountFailed,
    /// 配置文件/托管记录 JSON 损坏、字段非法或版本不支持。
    ConfigCorrupt,
    /// 数据目录、配置、密文或托管记录读写/替换失败，或 APPDATA 不可用。
    ConfigIo,
    /// 未归类的内部故障（锁中毒、不变量破坏或尚未实现）；仍需中文可读且不泄露敏感信息。
    Internal,
    /// v2 新增：WinFsp 2.2 未安装、版本不符或 DLL/驱动加载失败；不静默回退 WebClient。
    WinFspUnavailable,
}

impl ErrorCode {
    /// 稳定脚本/日志码：变体名的大写 SNAKE_CASE（见 ADR §8.5 表）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidUrl => "INVALID_URL",
            Self::UnsupportedScheme => "UNSUPPORTED_SCHEME",
            Self::InsecureHttpNotAllowed => "INSECURE_HTTP_NOT_ALLOWED",
            Self::InvalidDriveLetter => "INVALID_DRIVE_LETTER",
            Self::InvalidCredentials => "INVALID_CREDENTIALS",
            Self::InvalidProfile => "INVALID_PROFILE",
            Self::ProfileNotFound => "PROFILE_NOT_FOUND",
            Self::SavedPasswordUnavailable => "SAVED_PASSWORD_UNAVAILABLE",
            Self::CredentialProtectionFailed => "CREDENTIAL_PROTECTION_FAILED",
            Self::DriveInUse => "DRIVE_IN_USE",
            Self::NoFreeDriveLetter => "NO_FREE_DRIVE_LETTER",
            Self::WebClientUnavailable => "WEBCLIENT_UNAVAILABLE",
            Self::AuthenticationFailed => "AUTHENTICATION_FAILED",
            Self::NetworkError => "NETWORK_ERROR",
            Self::MountFailed => "MOUNT_FAILED",
            Self::NotManaged => "NOT_MANAGED",
            Self::NotConnected => "NOT_CONNECTED",
            Self::UnmountFailed => "UNMOUNT_FAILED",
            Self::ConfigCorrupt => "CONFIG_CORRUPT",
            Self::ConfigIo => "CONFIG_IO",
            Self::Internal => "INTERNAL",
            Self::WinFspUnavailable => "WINFS_UNAVAILABLE",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 所有公共失败统一使用的错误类型。
///
/// 字段公开可读；外部也可用构造器或结构体字面量创建（供 mock 后端与测试使用）。
/// message 应为可直接展示的简体中文单行说明，不含密码、令牌或完整 userinfo。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreError {
    /// 冻结的错误类别。
    pub code: ErrorCode,
    /// 可直接展示的简体中文单行说明；不得包含 CR/LF/Tab，也不得包含凭据。
    pub message: String,
    /// 若根因来自 Win32/WNet，保留原始无符号错误码；否则为 None。
    pub win32_code: Option<u32>,
}

impl CoreError {
    /// 创建不带 Win32 原始码的错误。
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            win32_code: None,
        }
    }

    /// 创建保留 Win32/WNet 原始错误码的错误。
    pub fn with_win32(code: ErrorCode, message: impl Into<String>, win32_code: u32) -> Self {
        Self {
            code,
            message: message.into(),
            win32_code: Some(win32_code),
        }
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CoreError {}

/// 核心库统一的 Result 别名；错误类型固定为 CoreError。
pub type CoreResult<T> = Result<T, CoreError>;
