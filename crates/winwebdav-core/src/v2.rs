//! WinWebDAV v2 公共类型、挂载模式与 fs 错误映射（ADR-0003 §4、§7）。
//!
//! 本模块只定义数据与纯映射；服务编排（mount_v2/unmount_v2/list_drives/shutdown）在 service.rs。
//! v1 类型与错误码保持冻结，v2 只做加法。

use std::fmt;
use std::sync::Arc;

use winwebdav_fs::{
    CapacityReport, CapacityUnknownReason, DiskDrive, FsError, FsErrorKind, FsResult,
    VirtualDiskInfo, VirtualDiskManager, VirtualDiskOptions, VirtualUnmountOutcome,
};

pub use winwebdav_fs::{winfsp_availability, WinFspAvailability, WinFspUnavailableReason};

use crate::drive::DriveLetter;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::secret::PasswordSource;

/// 挂载方式。v2 默认 WinFsp（应用内虚拟盘）；WebClient 为显式兼容回退。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MountMode {
    /// 应用内 WinFsp 虚拟盘（默认）：数据面由 winwebdav-fs 直连服务器，不经过 WNet。
    #[default]
    WinFsp,
    /// Windows WebClient/WNet 兼容回退模式：沿用 v1 映射、快捷方式与 mounts.json 语义。
    WebClient,
}

impl MountMode {
    /// 全部合法模式（固定顺序：WinFsp、WebClient）。
    pub const ALL: [MountMode; 2] = [MountMode::WinFsp, MountMode::WebClient];

    /// 稳定小写串："winfsp" | "webclient"（用于 ui.json/CLI）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WinFsp => "winfsp",
            Self::WebClient => "webclient",
        }
    }

    /// 仅接受精确小写 "winfsp" / "webclient"；其它（含大小写变体、空白）返回 None。
    pub fn parse(input: &str) -> Option<Self> {
        match input {
            "winfsp" => Some(Self::WinFsp),
            "webclient" => Some(Self::WebClient),
            _ => None,
        }
    }

    /// 界面名称。
    pub fn display_name(self) -> &'static str {
        match self {
            Self::WinFsp => "应用内虚拟盘（WinFsp）",
            Self::WebClient => "WebClient 兼容模式",
        }
    }
}

impl fmt::Display for MountMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// v2 挂载请求。Debug 自动脱敏（PasswordSource/SecretString 已脱敏），字段均公开。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountRequestV2 {
    /// 原始或规范化 URL；核心内部规范化。
    pub url: String,
    /// 目标盘符；None 表示从 Z 到 D 自动选空闲候选。
    pub drive: Option<DriveLetter>,
    /// 用户名；核心去首尾 ASCII 空白并校验。
    pub username: String,
    /// 密码来源：内存明文或已保存 DPAPI 密文。
    pub password: PasswordSource,
    /// 仅 http:// 需要为 true；https 下无效果。
    pub allow_http: bool,
    /// 必须显式指定的挂载模式；不存在 auto。
    pub mode: MountMode,
}

/// v2 挂载成功结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOutcomeV2 {
    /// 实际使用的盘符。
    pub drive: DriveLetter,
    /// 实际使用的规范化 URL。
    pub url: String,
    /// 实际使用的模式（恒等于请求模式，永不静默切换）。
    pub mode: MountMode,
    /// 允许的明文 HTTP 成功时含 InsecureHttp；https 为空。
    pub warnings: Vec<crate::service::MountWarning>,
    /// v2 容量初值/快照；WebClient 模式恒为 Unknown{WebClientMode}。
    pub capacity: CapacityReport,
}

/// v2 卸载成功结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountOutcomeV2 {
    /// 被卸载的盘符。
    pub drive: DriveLetter,
    /// 实际被卸载的归属模式。
    pub mode: MountMode,
}

/// 统一只读视图的一项（按盘符升序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    /// 盘符。
    pub drive: DriveLetter,
    /// WinFsp：规范化 URL；WebClient：Windows 报告的原始远程名。
    pub remote_name: String,
    /// WinFsp 自有存活盘恒 true；WebClient 沿用 v1 归属判定（外部 false）。
    pub managed: bool,
    /// WinFsp 虚拟盘 = WinFsp；WNet 驱动器（含外部）= WebClient。
    pub mode: MountMode,
    /// WinFsp 快照；WebClient 条目恒 Unknown{WebClientMode}。
    pub capacity: CapacityReport,
}

/// 安全退出时仍未卸载成功的一项（保留进程/记录供重试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownFailure {
    /// 未能卸载的盘符。
    pub drive: DriveLetter,
    /// 该项的归属模式。
    pub mode: MountMode,
    /// 失败原因（脱敏、可直接展示）。
    pub error: CoreError,
}

/// 安全退出的逐项结果；可重复调用，已无挂载时为空且 clean。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShutdownOutcome {
    /// 本次实际卸载成功的本实例挂载。
    pub unmounted: Vec<UnmountOutcomeV2>,
    /// 仍可能存活的失败项（含错误）。
    pub failed: Vec<ShutdownFailure>,
}

impl ShutdownOutcome {
    /// 仅当没有任何失败项时为 true（无自有挂载也为 true）。
    pub fn is_clean(&self) -> bool {
        self.failed.is_empty()
    }
}

/// 核心内部的本实例挂载账本项（仅内存；不持久化）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LedgerEntry {
    pub drive: DriveLetter,
    pub url: String,
    pub mode: MountMode,
}

/// 虚拟盘后端的内部窄抽象：生产为 winwebdav_fs::VirtualDiskManager，单测可注入 fake。
/// 不进入核心公共 API（app/cli 仍只依赖 winwebdav-core）。
pub(crate) trait VirtualDiskBackend: Send + Sync {
    fn mount(&self, options: &VirtualDiskOptions, password: &str) -> FsResult<VirtualDiskInfo>;
    fn unmount(&self, drive: DiskDrive) -> FsResult<VirtualUnmountOutcome>;
    fn list(&self) -> Vec<VirtualDiskInfo>;
    fn status(&self, drive: DiskDrive) -> Option<VirtualDiskInfo>;
    fn refresh_capacity(&self, drive: DiskDrive) -> FsResult<CapacityReport>;
}

impl VirtualDiskBackend for VirtualDiskManager {
    fn mount(&self, options: &VirtualDiskOptions, password: &str) -> FsResult<VirtualDiskInfo> {
        VirtualDiskManager::mount(self, options, password)
    }
    fn unmount(&self, drive: DiskDrive) -> FsResult<VirtualUnmountOutcome> {
        VirtualDiskManager::unmount(self, drive)
    }
    fn list(&self) -> Vec<VirtualDiskInfo> {
        VirtualDiskManager::list(self)
    }
    fn status(&self, drive: DiskDrive) -> Option<VirtualDiskInfo> {
        VirtualDiskManager::status(self, drive)
    }
    fn refresh_capacity(&self, drive: DiskDrive) -> FsResult<CapacityReport> {
        VirtualDiskManager::refresh_capacity(self, drive)
    }
}

/// 创建生产用虚拟盘后端（VirtualDiskManager::new 无系统副作用）。
pub(crate) fn new_virtual_disks() -> Arc<dyn VirtualDiskBackend> {
    Arc::new(VirtualDiskManager::new())
}

/// 核心盘符 → fs 盘符（D..=Z 两者规则相同；转换失败只可能是内部不变量破坏）。
pub(crate) fn to_disk_drive(drive: DriveLetter) -> CoreResult<DiskDrive> {
    DiskDrive::parse(&drive.to_string()).map_err(|_| {
        CoreError::new(
            ErrorCode::Internal,
            format!("无法把已验证的盘符 {drive} 交给虚拟盘引擎。"),
        )
    })
}

fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// fs 层错误 → 核心冻结错误；保留 win32_code，必要处改写为含安装/显式回退建议的脱敏文案。
pub(crate) fn map_fs_error(error: FsError) -> CoreError {
    let code = match error.kind {
        FsErrorKind::InvalidUrl => ErrorCode::InvalidUrl,
        FsErrorKind::UnsupportedScheme => ErrorCode::UnsupportedScheme,
        FsErrorKind::InsecureHttpNotAllowed => ErrorCode::InsecureHttpNotAllowed,
        FsErrorKind::InvalidCredentials => ErrorCode::InvalidCredentials,
        FsErrorKind::InvalidDriveLetter => ErrorCode::InvalidDriveLetter,
        FsErrorKind::DriveInUse => ErrorCode::DriveInUse,
        FsErrorKind::NoFreeDriveLetter => ErrorCode::NoFreeDriveLetter,
        FsErrorKind::WinFspUnavailable => ErrorCode::WinFspUnavailable,
        FsErrorKind::AuthenticationFailed => ErrorCode::AuthenticationFailed,
        FsErrorKind::NetworkError => ErrorCode::NetworkError,
        FsErrorKind::MountFailed => ErrorCode::MountFailed,
        FsErrorKind::NotManaged => ErrorCode::NotManaged,
        FsErrorKind::NotConnected => ErrorCode::NotConnected,
        FsErrorKind::UnmountFailed => ErrorCode::UnmountFailed,
        FsErrorKind::Internal => ErrorCode::Internal,
    };
    let mut message = single_line(&error.message);
    if message.is_empty() {
        message = "WinFsp 虚拟盘引擎报告了未分类的失败。".to_owned();
    }
    if code == ErrorCode::WinFspUnavailable {
        // fs 的 message 是原因摘要；核心统一补全两条出路（安装 2.2 重试 / 用户显式切 WebClient）。
        let reason = message.trim_end_matches('。').to_owned();
        message = format!(
            "WinFsp 2.2 不可用（{reason}），无法创建应用内虚拟盘；请安装官方 WinFsp 2.2 后重试，或由用户显式将挂载方式切换为 WebClient 兼容模式。"
        );
    }
    CoreError {
        code,
        message,
        win32_code: error.win32_code,
    }
}

/// 供错误测试/状态展示：fs 错误种类字符串到核心映射（不改变行为）。
#[cfg(test)]
pub(crate) fn mapped_code(kind: FsErrorKind) -> ErrorCode {
    map_fs_error(FsError::new(kind, "合成错误")).code
}

/// WebClient 模式统一的容量视图。
pub(crate) const fn webclient_capacity() -> CapacityReport {
    CapacityReport::Unknown {
        reason: CapacityUnknownReason::WebClientMode,
    }
}
