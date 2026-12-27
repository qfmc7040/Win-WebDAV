//! 挂载后端抽象（MountBackend）与 Windows WNet/WebClient 实现入口。
//!
//! 只有 WindowsBackend 调用 mpr.dll 的 WNet API 与 Shell Link COM；其余编排由服务层完成。
//! 通过 WNetAddConnection2W 建立的是当前登录会话的临时映射（CONNECT_TEMPORARY），
//! 不写持久网络驱动器列表、不自动重连；WindowsBackend 额外在当前用户的资源管理器“网络位置”
//! 发布/移除指向该映射盘符的快捷方式（%APPDATA%\Microsoft\Windows\Network Shortcuts）。
//! 网络位置快捷方式不含凭据、不修改注册表/服务；本模块绝不调用外部 net.exe/PowerShell。

use crate::drive::DriveLetter;
use crate::error::CoreResult;
use crate::secret::SecretString;
use crate::windows::{netloc, wnet};

/// 后端返回的原始已连接网络驱动器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendConnection {
    /// 系统分配的盘符。
    pub drive: DriveLetter,
    /// 系统报告的原始远程名，不做规范化。
    pub remote_name: String,
}

/// 操作系统挂载原语抽象；生产仅 WindowsBackend，测试用内存 mock。
///
/// Send + Sync：GUI 可在工作线程经 Arc<WinWebDavService> 调用。
pub trait MountBackend: Send + Sync {
    /// 当前已分配的逻辑盘符中属于候选 D..=Z 的全部盘符（本地盘、光驱、网络盘等，去重）。
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>>;

    /// 当前已连接的网络驱动器（原始信息，不计算 managed），按盘符升序返回更佳但服务会再排序。
    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>>;

    /// 查询某盘符当前连接到的远程名；不是已连接的网络驱动器时返回 Ok(None)。
    /// 其他查询失败返回 Err(CoreError)。
    fn query_connection(&self, drive: DriveLetter) -> CoreResult<Option<String>>;

    /// 使用 WebClient 将规范化 url 映射到 drive；用户名已去首尾 ASCII 空白且非空。
    /// 成功必须保证系统映射已建立；失败按 ADR §6.4 映射错误且不留下映射。
    /// 实现不得把密码写入任何持久介质或日志。
    fn connect(
        &self,
        drive: DriveLetter,
        url: &str,
        username: &str,
        password: &SecretString,
    ) -> CoreResult<()>;

    /// 取消 drive 的网络连接。只由服务在归属校验通过后调用。
    fn disconnect(&self, drive: DriveLetter) -> CoreResult<()>;

    /// 判断托管记录中的规范化 URL 与系统当前报告的远程名是否表示同一连接。
    ///
    /// 纯比较：不联网、不改状态。本后端以规范化 URL U 成功 connect 且该连接仍存在时，
    /// 对记录 U 必须返回 true（即使 Windows 报告的是与 U 等价的 WebDAV UNC 或其他形式）。
    /// 无法确认等价时必须返回 false（宁可不卸载）。mock 可按 normalize_url 后相等实现。
    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool;

    /// 在映射成功后发布资源管理器“网络位置”入口。
    /// 默认空实现（仅内存 mock 使用）；WindowsBackend 在当前用户 Network Shortcuts 中创建指向盘符根的快捷方式。
    fn publish_network_location(&self, _drive: DriveLetter) -> CoreResult<()> {
        Ok(())
    }

    /// 移除本应用为该盘符发布的资源管理器“网络位置”入口；重复调用/入口不存在必须成功。
    /// 默认空实现；仅可移除本应用命名规则生成的快捷方式，不得触碰用户其它网络位置。
    fn remove_network_location(&self, _drive: DriveLetter) -> CoreResult<()> {
        Ok(())
    }
}

/// 基于 Windows 自带 WebClient（mpr.dll WNet API）的生产后端。
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsBackend;

impl WindowsBackend {
    /// 创建 Windows 后端句柄；不执行任何系统调用。
    pub fn new() -> Self {
        Self
    }
}

impl MountBackend for WindowsBackend {
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>> {
        wnet::occupied_drives()
    }

    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>> {
        wnet::list_connections()
    }

    fn query_connection(&self, drive: DriveLetter) -> CoreResult<Option<String>> {
        wnet::query_connection(drive)
    }

    fn connect(
        &self,
        drive: DriveLetter,
        url: &str,
        username: &str,
        password: &SecretString,
    ) -> CoreResult<()> {
        wnet::connect(drive, url, username, password)
    }

    fn disconnect(&self, drive: DriveLetter) -> CoreResult<()> {
        wnet::disconnect(drive)
    }

    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool {
        wnet::remote_matches(recorded_url, current_remote_name)
    }

    fn publish_network_location(&self, drive: DriveLetter) -> CoreResult<()> {
        netloc::publish(drive).map(|_path| ())
    }

    fn remove_network_location(&self, drive: DriveLetter) -> CoreResult<()> {
        netloc::remove(drive)
    }
}
