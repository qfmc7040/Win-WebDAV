//! 虚拟盘生命周期管理：所有权表、系统盘符占用检测、WinFsp 2.2 预检与后台主机线程。
//! 只停止本管理器创建且仍在表内的主机；密码仅交给 reqwest basic_auth，不进入选项、日志或错误文本。
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use url::Url;
use winfsp::FspError;

use crate::dav::{CapacityReport, DavClient, DavError};
use crate::vfs::create_host;

pub type FsResult<T> = Result<T, FsError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsErrorKind {
    InvalidUrl,
    UnsupportedScheme,
    InsecureHttpNotAllowed,
    InvalidCredentials,
    InvalidDriveLetter,
    DriveInUse,
    NoFreeDriveLetter,
    WinFspUnavailable,
    AuthenticationFailed,
    NetworkError,
    MountFailed,
    NotManaged,
    NotConnected,
    UnmountFailed,
    Internal,
}
impl FsErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidUrl => "InvalidUrl",
            Self::UnsupportedScheme => "UnsupportedScheme",
            Self::InsecureHttpNotAllowed => "InsecureHttpNotAllowed",
            Self::InvalidCredentials => "InvalidCredentials",
            Self::InvalidDriveLetter => "InvalidDriveLetter",
            Self::DriveInUse => "DriveInUse",
            Self::NoFreeDriveLetter => "NoFreeDriveLetter",
            Self::WinFspUnavailable => "WinFspUnavailable",
            Self::AuthenticationFailed => "AuthenticationFailed",
            Self::NetworkError => "NetworkError",
            Self::MountFailed => "MountFailed",
            Self::NotManaged => "NotManaged",
            Self::NotConnected => "NotConnected",
            Self::UnmountFailed => "UnmountFailed",
            Self::Internal => "Internal",
        }
    }
}

/// 脱敏的结构化错误；message 为单行中文，不包含密码、认证头、原始服务端响应或完整 URL。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub kind: FsErrorKind,
    pub message: String,
    pub win32_code: Option<u32>,
}
impl FsError {
    pub fn new(kind: FsErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: one_line(message.into()),
            win32_code: None,
        }
    }
    pub fn with_code(kind: FsErrorKind, message: impl Into<String>, code: u32) -> Self {
        Self {
            kind,
            message: one_line(message.into()),
            win32_code: Some(code),
        }
    }
}
impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}
impl std::error::Error for FsError {}
fn one_line(s: String) -> String {
    s.chars()
        .map(|c| {
            if c == '\r' || c == '\n' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// 逻辑盘符，合法范围 D..=Z；Display 固定为 "W:"。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiskDrive(u8);
impl DiskDrive {
    pub fn parse(input: &str) -> FsResult<Self> {
        let letters = input.strip_suffix(':').unwrap_or(input);
        let mut chars = letters.chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            return Err(FsError::new(
                FsErrorKind::InvalidDriveLetter,
                "盘符必须是 D 到 Z 的单个字母",
            ));
        };
        if !ch.is_ascii_alphabetic() {
            return Err(FsError::new(
                FsErrorKind::InvalidDriveLetter,
                "盘符必须是 D 到 Z 的单个字母",
            ));
        }
        let upper = ch.to_ascii_uppercase() as u8;
        if !(b'D'..=b'Z').contains(&upper) {
            return Err(FsError::new(
                FsErrorKind::InvalidDriveLetter,
                "盘符必须是 D 到 Z 的单个字母",
            ));
        }
        Ok(Self(upper))
    }
    pub fn letter(self) -> char {
        char::from(self.0)
    }
    pub fn bit(self) -> u32 {
        1u32 << (self.0 - b'A')
    }
}
impl fmt::Display for DiskDrive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.letter())
    }
}
impl std::str::FromStr for DiskDrive {
    type Err = FsError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// 可安全 Debug 的挂载选项：不含密码。url 建议已由核心规范化，fs 再校验协议与内嵌凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDiskOptions {
    pub url: String,
    pub username: String,
    pub drive: Option<DiskDrive>,
    pub allow_http: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualDiskState {
    Mounted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDiskInfo {
    pub drive: DiskDrive,
    pub url: String,
    pub state: VirtualDiskState,
    pub capacity: CapacityReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualUnmountOutcome {
    pub drive: DiskDrive,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinFspUnavailableReason {
    NotInstalled,
    UnsupportedVersion { found: String },
    LoadFailed { win32_code: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinFspAvailability {
    Available { version: String },
    Unavailable { reason: WinFspUnavailableReason },
}
impl WinFspAvailability {
    /// ADR-0003 §5.2：仅 Available 返回 true（t7 集成补充的冻结方法）。
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available { .. })
    }
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetLogicalDrives() -> u32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            out_type: *mut u32,
            data: *mut c_void,
            data_len: *mut u32,
        ) -> i32;
    }
    pub fn install_dir() -> Option<String> {
        const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
        const RRF_RT_REG_SZ: u32 = 0x2;
        let value: Vec<u16> = "InstallDir"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        for subkey in ["SOFTWARE\\WOW6432Node\\WinFsp", "SOFTWARE\\WinFsp"] {
            let subkey: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
            let mut buffer = vec![0u16; 1024];
            let mut bytes = (buffer.len() * 2) as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    subkey.as_ptr(),
                    value.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast::<c_void>(),
                    &mut bytes,
                )
            };
            if status >= 0 && bytes >= 2 {
                let units = ((bytes as usize) / 2).min(buffer.len());
                while buffer.get(units.saturating_sub(1)) == Some(&0) {
                    buffer.pop();
                }
                if !buffer.is_empty() {
                    if let Ok(text) = String::from_utf16(&buffer) {
                        let trimmed = text.trim().trim_end_matches(['\\', '/']).to_owned();
                        if !trimmed.is_empty() {
                            return Some(trimmed);
                        }
                    }
                }
            }
        }
        None
    }
}

fn logical_drive_mask() -> FsResult<u32> {
    let mask = unsafe { native::GetLogicalDrives() };
    if mask == 0 {
        // 没有盘符或 API 失败都会得到 0；视为无法确认空闲，避免误挂载/误卸载。
        let code = std::io::Error::last_os_error()
            .raw_os_error()
            .map(|v| v as u32);
        return Err(FsError {
            kind: FsErrorKind::Internal,
            message: "无法枚举系统盘符".to_owned(),
            win32_code: code,
        });
    }
    Ok(mask)
}
fn drive_occupied(drive: DiskDrive, mask: u32) -> bool {
    mask & drive.bit() != 0
}

/// 校验并加载 WinFsp 运行时；只有实际加载 DLL 的 FspVersion 主次版本均为 2 才可用。
/// 本函数不检查/复制 exe 同目录 DLL；若错误地存在本地 2.1，会被判为 UnsupportedVersion 而非回退使用。
pub fn winfsp_availability() -> WinFspAvailability {
    static CACHE: OnceLock<WinFspAvailability> = OnceLock::new();
    CACHE.get_or_init(probe_winfsp).clone()
}

fn probe_winfsp() -> WinFspAvailability {
    match winfsp::winfsp_init() {
        Ok(_) => {
            let mut version = 0u32;
            let status = unsafe { winfsp_sys::FspVersion(&mut version) };
            if status != 0 {
                return WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::LoadFailed {
                        win32_code: status as u32,
                    },
                };
            }
            // WinFsp 2.2 官方 FspVersion 返回 0x00020002：高 16 位主版本，低 16 位次版本。
            let major = ((version >> 16) & 0xffff) as u16;
            let minor = (version & 0xffff) as u16;
            if major == 2 && minor == 2 {
                WinFspAvailability::Available {
                    version: format!("{major}.{minor}"),
                }
            } else {
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::UnsupportedVersion {
                        found: format!("{major}.{minor}"),
                    },
                }
            }
        }
        Err(error) => {
            let code = fsp_error_code(&error).unwrap_or(0x80);
            if native::install_dir().is_some() {
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::LoadFailed { win32_code: code },
                }
            } else {
                WinFspAvailability::Unavailable {
                    reason: WinFspUnavailableReason::NotInstalled,
                }
            }
        }
    }
}

fn fsp_error_code(error: &FspError) -> Option<u32> {
    match error {
        FspError::WIN32(code) => Some(*code),
        FspError::HRESULT(code) => Some(*code as u32),
        FspError::NTSTATUS(code) => Some(*code as u32),
        _ => None,
    }
}
fn mount_error(message: &str, code: u32) -> FsError {
    FsError::with_code(
        FsErrorKind::MountFailed,
        format!("{message}（系统错误 0x{code:08X}）"),
        code,
    )
}

fn validate_options(options: &VirtualDiskOptions, password: &str) -> FsResult<Url> {
    let url = Url::parse(&options.url)
        .map_err(|_| FsError::new(FsErrorKind::InvalidUrl, "WebDAV 地址格式无效"))?;
    if url.host_str().is_none() || url.host_str() == Some("") {
        return Err(FsError::new(
            FsErrorKind::InvalidUrl,
            "WebDAV 地址缺少主机名",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(FsError::new(
            FsErrorKind::InvalidUrl,
            "WebDAV 地址不得内嵌账号或密码",
        ));
    }
    match url.scheme() {
        "https" => {}
        "http" => {
            if !options.allow_http {
                return Err(FsError::new(
                    FsErrorKind::InsecureHttpNotAllowed,
                    "未允许使用明文 HTTP WebDAV 地址",
                ));
            }
        }
        _ => {
            return Err(FsError::new(
                FsErrorKind::UnsupportedScheme,
                "仅支持 https 或显式允许的 http WebDAV 地址",
            ))
        }
    }
    if options.username.is_empty() || password.is_empty() {
        return Err(FsError::new(
            FsErrorKind::InvalidCredentials,
            "缺少 WebDAV 账号或密码",
        ));
    }
    Ok(url)
}

fn probe_error(error: &DavError) -> FsError {
    match error {
        DavError::Status(401) | DavError::Status(403) => FsError::new(
            FsErrorKind::AuthenticationFailed,
            "WebDAV 认证失败或无权访问根目录",
        ),
        DavError::Io(_) | DavError::Http(_) => FsError::new(
            FsErrorKind::NetworkError,
            "连接 WebDAV 服务失败（网络或 TLS 错误）",
        ),
        DavError::Status(code) => FsError::new(
            FsErrorKind::MountFailed,
            format!("WebDAV 根目录预检返回异常状态 HTTP {code}"),
        ),
        DavError::Xml(_) => FsError::new(
            FsErrorKind::MountFailed,
            "WebDAV 根目录响应不是有效的多状态 XML",
        ),
        DavError::Url(_) => FsError::new(FsErrorKind::InvalidUrl, "WebDAV 地址无效"),
        DavError::TooLarge => FsError::new(FsErrorKind::MountFailed, "WebDAV 响应超过本地安全上限"),
        DavError::Protocol(_) => FsError::new(
            FsErrorKind::NetworkError,
            "WebDAV 分段响应不符合 HTTP 范围协议",
        ),
    }
}

enum WorkerCommand {
    Stop,
}

/// 生产环境等待后台主机停止/退出的上界；超时返回可展示的 UnmountFailed 并保留所有权项供重试。
pub const STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
/// 主机线程已结束后，等待 OS 逻辑驱动器枚举确认盘符释放的上界。
pub const RELEASE_CONFIRM_TIMEOUT: Duration = Duration::from_secs(5);
const RELEASE_POLL_INTERVAL: Duration = Duration::from_millis(25);

struct ManagedDisk {
    url: String,
    capacity: CapacityReport,
    client: Arc<DavClient>,
    command: mpsc::Sender<WorkerCommand>,
    /// 主机线程完成 stop/unmount/drop 后发送一次；Receiver 可跨多次 unmount 重试反复等待。
    completion: mpsc::Receiver<()>,
    stop_requested: bool,
    worker_finished: bool,
    /// 一旦本次清理曾失败，重试必须确认盘符已释放，不能按“外部已退出 Failed 条目”静默回收。
    cleanup_failed: bool,
    alive: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct AliveGuard(Arc<AtomicBool>);
impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn worker_main(
    client: Arc<DavClient>,
    drive: DiskDrive,
    alive: Arc<AtomicBool>,
    ready: SyncSender<FsResult<()>>,
    commands: mpsc::Receiver<WorkerCommand>,
    completion: mpsc::Sender<()>,
) {
    let _guard = AliveGuard(alive);
    let mut host = match create_host(client) {
        Ok(host) => host,
        Err(code) => {
            let _ = ready.send(Err(mount_error("无法创建 WinFsp 虚拟卷", code)));
            return;
        }
    };
    let mount_text = drive.to_string();
    if let Err(error) = host.mount(mount_text.as_str()) {
        let _ = ready.send(Err(mount_error(
            "WinFsp 无法占用目标盘符",
            error.code().0 as u32,
        )));
        return;
    }
    if let Err(error) = host.start() {
        host.unmount();
        let _ = ready.send(Err(mount_error(
            "WinFsp 文件系统分派线程启动失败",
            error.code().0 as u32,
        )));
        return;
    }
    if ready.send(Ok(())).is_err() {
        host.stop();
        host.unmount();
        return;
    }
    // 接收 Stop 或发送端被丢弃；无论哪种情况都尽力停止并释放 host。完成信号在 host 释放后发送。
    let _ = commands.recv();
    host.stop();
    host.unmount();
    drop(host);
    let _ = completion.send(());
}

/// 进程内虚拟盘管理器。new() 无副作用；Drop/unmount_all 只清理自己表中的主机。
pub struct VirtualDiskManager {
    disks: Mutex<BTreeMap<DiskDrive, ManagedDisk>>,
}

impl Default for VirtualDiskManager {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualDiskManager {
    pub fn new() -> Self {
        Self {
            disks: Mutex::new(BTreeMap::new()),
        }
    }

    fn select_drive(&self, requested: Option<DiskDrive>) -> FsResult<DiskDrive> {
        let mask = logical_drive_mask()?;
        let disks = self
            .disks
            .lock()
            .map_err(|_| FsError::new(FsErrorKind::Internal, "虚拟盘所有权表不可用"))?;
        match requested {
            Some(drive) => {
                if disks.contains_key(&drive) || drive_occupied(drive, mask) {
                    Err(FsError::new(
                        FsErrorKind::DriveInUse,
                        format!("盘符 {drive} 已被占用"),
                    ))
                } else {
                    Ok(drive)
                }
            }
            None => (b'D'..=b'Z')
                .rev()
                .map(DiskDrive)
                .find(|drive| !disks.contains_key(drive) && !drive_occupied(*drive, mask))
                .ok_or_else(|| {
                    FsError::new(
                        FsErrorKind::NoFreeDriveLetter,
                        "没有可用的空闲盘符（已检查 Z 到 D）",
                    )
                }),
        }
    }

    /// 认证/根 PROPFIND 预检成功后才创建 WinFsp 主机；任何一步失败均不写入所有权表。
    pub fn mount(&self, options: &VirtualDiskOptions, password: &str) -> FsResult<VirtualDiskInfo> {
        let _ = validate_options(options, password)?;
        match winfsp_availability() {
            WinFspAvailability::Available { .. } => {}
            WinFspAvailability::Unavailable { reason } => {
                let message = match reason {
                    WinFspUnavailableReason::NotInstalled => {
                        "未安装官方 WinFsp 2.2 运行时".to_owned()
                    }
                    WinFspUnavailableReason::UnsupportedVersion { found } => {
                        format!("检测到不兼容的 WinFsp 版本 {found}，需要官方 2.2")
                    }
                    WinFspUnavailableReason::LoadFailed { win32_code } => {
                        format!("WinFsp 运行时加载失败（系统错误 {win32_code}）")
                    }
                };
                return Err(FsError::new(FsErrorKind::WinFspUnavailable, message));
            }
        }
        // 先确认至少有一个候选盘符，避免在无空闲时做网络预检。
        let _ = self.select_drive(options.drive)?;
        let client =
            DavClient::new(&options.url, &options.username, password).map_err(|e| match e {
                DavError::Url(_) => FsError::new(FsErrorKind::InvalidUrl, "WebDAV 地址无效"),
                _ => FsError::new(FsErrorKind::Internal, "无法初始化 WebDAV 网络客户端"),
            })?;
        let listing = client.list_root().map_err(|e| probe_error(&e))?;
        let capacity = CapacityReport::from_listing(&listing);
        let client = Arc::new(client);
        let url = client.base_url().to_string();

        let (ready_tx, ready_rx) = mpsc::sync_channel::<FsResult<()>>(1);
        let (command_tx, command_rx) = mpsc::channel::<WorkerCommand>();
        let (completion_tx, completion_rx) = mpsc::channel::<()>();
        let alive = Arc::new(AtomicBool::new(true));
        let worker_alive = alive.clone();
        let worker_client = client.clone();
        // 在持有所有权表锁时重查空闲并启动，避免同一管理器内两个并发 mount 抢同一盘符。
        let mut disks = self
            .disks
            .lock()
            .map_err(|_| FsError::new(FsErrorKind::Internal, "虚拟盘所有权表不可用"))?;
        let drive = {
            let mask = logical_drive_mask()?;
            match options.drive {
                Some(drive) if disks.contains_key(&drive) || drive_occupied(drive, mask) => {
                    return Err(FsError::new(
                        FsErrorKind::DriveInUse,
                        format!("盘符 {drive} 已被占用"),
                    ));
                }
                Some(drive) => drive,
                None => (b'D'..=b'Z')
                    .rev()
                    .map(DiskDrive)
                    .find(|drive| !disks.contains_key(drive) && !drive_occupied(*drive, mask))
                    .ok_or_else(|| {
                        FsError::new(
                            FsErrorKind::NoFreeDriveLetter,
                            "没有可用的空闲盘符（已检查 Z 到 D）",
                        )
                    })?,
            }
        };
        let thread_name = format!("winwebdav-vdisk-{}", drive.letter());
        let handle = thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                worker_main(
                    worker_client,
                    drive,
                    worker_alive,
                    ready_tx,
                    command_rx,
                    completion_tx,
                );
            })
            .map_err(|_| FsError::new(FsErrorKind::MountFailed, "无法创建虚拟盘后台线程"))?;
        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                let _ = handle.join();
                return Err(error);
            }
            Err(_) => {
                let _ = handle.join();
                return Err(FsError::new(
                    FsErrorKind::MountFailed,
                    "虚拟盘后台线程在报告就绪前退出",
                ));
            }
        }
        let info = VirtualDiskInfo {
            drive,
            url: url.clone(),
            state: VirtualDiskState::Mounted,
            capacity,
        };
        disks.insert(
            drive,
            ManagedDisk {
                url,
                capacity,
                client,
                command: command_tx,
                completion: completion_rx,
                stop_requested: false,
                worker_finished: false,
                cleanup_failed: false,
                alive,
                thread: Some(handle),
            },
        );
        Ok(info)
    }

    pub fn list(&self) -> Vec<VirtualDiskInfo> {
        let Ok(disks) = self.disks.lock() else {
            return Vec::new();
        };
        disks
            .iter()
            .map(|(drive, disk)| disk.info(*drive))
            .collect()
    }

    pub fn status(&self, drive: DiskDrive) -> Option<VirtualDiskInfo> {
        let disks = self.disks.lock().ok()?;
        disks.get(&drive).map(|disk| disk.info(drive))
    }

    /// 重新读取根 PROPFIND 的真实配额并更新快照；未知不会被写成真实值。
    pub fn refresh_capacity(&self, drive: DiskDrive) -> FsResult<CapacityReport> {
        let client = {
            let disks = self
                .disks
                .lock()
                .map_err(|_| FsError::new(FsErrorKind::Internal, "虚拟盘所有权表不可用"))?;
            let disk = disks.get(&drive).ok_or_else(|| {
                FsError::new(
                    FsErrorKind::NotManaged,
                    format!("盘符 {drive} 不属于当前管理器"),
                )
            })?;
            if !disk.alive.load(Ordering::SeqCst) {
                return Err(FsError::new(FsErrorKind::NotConnected, "虚拟盘已不在运行"));
            }
            disk.client()
        };
        let listing = client.list_root().map_err(|e| probe_error(&e))?;
        let report = CapacityReport::from_listing(&listing);
        let mut disks = self
            .disks
            .lock()
            .map_err(|_| FsError::new(FsErrorKind::Internal, "虚拟盘所有权表不可用"))?;
        let disk = disks.get_mut(&drive).ok_or_else(|| {
            FsError::new(
                FsErrorKind::NotManaged,
                format!("盘符 {drive} 已不在当前管理器"),
            )
        })?;
        if !disk.alive.load(Ordering::SeqCst) {
            return Err(FsError::new(FsErrorKind::NotConnected, "虚拟盘已不在运行"));
        }
        disk.capacity = report;
        Ok(report)
    }

    /// 仅卸载表内由本管理器创建的盘；表外盘符只检查占用情况后返回 NotManaged/NotConnected，不触碰它。
    /// M4：所有权项直到“主机完成信号 + 线程 join 成功 + OS 确认盘符已释放”全部满足后才移除。
    /// 停止等待/释放确认都有上界；失败留在表内（Mounted 或 Failed 待重试），可反复重试且不静默当 clean。
    pub fn unmount(&self, drive: DiskDrive) -> FsResult<VirtualUnmountOutcome> {
        self.unmount_with_probe(
            drive,
            STOP_WAIT_TIMEOUT,
            RELEASE_CONFIRM_TIMEOUT,
            |candidate| {
                let mask = logical_drive_mask()?;
                Ok(!drive_occupied(candidate, mask))
            },
        )
    }

    /// 可注入超时与释放判定的内部实现（单测用假主机线程/假盘符状态；生产入口使用上方固定上界）。
    fn unmount_with_probe<F>(
        &self,
        drive: DiskDrive,
        stop_timeout: Duration,
        release_timeout: Duration,
        release_probe: F,
    ) -> FsResult<VirtualUnmountOutcome>
    where
        F: Fn(DiskDrive) -> FsResult<bool>,
    {
        // 持有所有权表锁直到得出确定结果：失败路径直接返回即保留原项，成功路径在最后才 remove。
        // 同一管理器的其它操作最多等待有界的 stop_timeout + release_timeout，不会永久挂起。
        let mut disks = self
            .disks
            .lock()
            .map_err(|_| FsError::new(FsErrorKind::Internal, "虚拟盘所有权表不可用"))?;
        if !disks.contains_key(&drive) {
            drop(disks);
            return if drive_occupied(drive, logical_drive_mask()?) {
                Err(FsError::new(
                    FsErrorKind::NotManaged,
                    format!("盘符 {drive} 上存在非本管理器创建的卷，拒绝卸载"),
                ))
            } else {
                Err(FsError::new(
                    FsErrorKind::NotConnected,
                    format!("盘符 {drive} 当前没有已连接的虚拟盘"),
                ))
            };
        }
        let entry = disks.get_mut(&drive).expect("just checked ownership entry");
        // ADR 所有权矩阵：此前已自然退出/崩溃且本次从未发起清理的 Failed 项，只回收表项并 join 线程，不调用 WinFsp 停止。
        let url = if !entry.alive.load(Ordering::SeqCst)
            && !entry.cleanup_failed
            && !entry.stop_requested
        {
            if let Some(handle) = entry.thread.take() {
                let _ = handle.join();
            }
            entry.url.clone()
        } else {
            if !entry.stop_requested {
                // 即使发送失败也继续查看完成通道/join：工作线程可能已在退出或已异常结束。
                let _ = entry.command.send(WorkerCommand::Stop);
                entry.stop_requested = true;
            }
            if !entry.worker_finished {
                let deadline = Instant::now() + stop_timeout;
                // recv_timeout 本身完成有界等待；零超时时改用非阻塞 try_recv，仍先查看已到达的完成信号。
                let remaining = deadline.saturating_duration_since(Instant::now());
                let finished = if remaining.is_zero() {
                    matches!(
                        entry.completion.try_recv(),
                        Ok(()) | Err(mpsc::TryRecvError::Disconnected)
                    )
                } else {
                    matches!(
                        entry.completion.recv_timeout(remaining),
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected)
                    )
                };
                if !finished {
                    entry.cleanup_failed = true;
                    return Err(FsError::new(
                        FsErrorKind::UnmountFailed,
                        format!(
                            "等待盘符 {drive} 的 WinFsp 主机停止超时（{:.3} 秒）；已保留所有权记录以供重试",
                            stop_timeout.as_secs_f64()
                        ),
                    ));
                }
                entry.worker_finished = true;
            }
            if let Some(handle) = entry.thread.take() {
                // 仅在收到完成信号（或完成通道断开）后才 join，因此不会在 host.stop 挂起时无限阻塞。
                if handle.join().is_err() {
                    entry.alive.store(false, Ordering::SeqCst);
                    entry.cleanup_failed = true;
                    return Err(FsError::new(
                        FsErrorKind::UnmountFailed,
                        format!("盘符 {drive} 的虚拟盘后台线程异常退出；已保留所有权记录以供重试"),
                    ));
                }
            }
            entry.alive.store(false, Ordering::SeqCst);
            // 主机线程已经释放，但必须由 OS 枚举确认盘符消失；外部复用/释放延迟期间保留表项。
            let deadline = Instant::now() + release_timeout;
            let release_result = loop {
                match release_probe(drive) {
                    Ok(true) => break Ok(()),
                    Ok(false) => {}
                    Err(error) => {
                        break Err(FsError::new(
                            FsErrorKind::UnmountFailed,
                            format!(
                                "确认盘符 {drive} 是否释放时失败：{}；已保留所有权记录",
                                error.message
                            ),
                        ))
                    }
                }
                let now = Instant::now();
                if now >= deadline {
                    break Err(FsError::new(
                        FsErrorKind::UnmountFailed,
                        format!(
                            "盘符 {drive} 的主机已停止，但等待释放确认超时（{:.3} 秒）且系统仍报告占用；已保留所有权记录以供重试",
                            release_timeout.as_secs_f64()
                        ),
                    ));
                }
                thread::sleep(RELEASE_POLL_INTERVAL.min(deadline.saturating_duration_since(now)));
            };
            if let Err(error) = release_result {
                entry.cleanup_failed = true;
                return Err(error);
            }
            entry.url.clone()
        };
        let removed = disks.remove(&drive);
        debug_assert!(
            removed.is_some(),
            "ownership entry must still exist before confirmed removal"
        );
        Ok(VirtualUnmountOutcome { drive, url })
    }

    /// 逐个安全卸载当前表内盘符，保留每项结果；不触碰外部映射。
    pub fn unmount_all(&self) -> Vec<FsResult<VirtualUnmountOutcome>> {
        let drives: Vec<DiskDrive> = match self.disks.lock() {
            Ok(disks) => disks.keys().copied().collect(),
            Err(_) => {
                return vec![Err(FsError::new(
                    FsErrorKind::Internal,
                    "虚拟盘所有权表不可用",
                ))]
            }
        };
        drives
            .into_iter()
            .map(|drive| self.unmount(drive))
            .collect()
    }
}

impl Drop for VirtualDiskManager {
    fn drop(&mut self) {
        let _ = self.unmount_all();
    }
}

impl ManagedDisk {
    fn info(&self, drive: DiskDrive) -> VirtualDiskInfo {
        let state = if self.alive.load(Ordering::SeqCst) {
            VirtualDiskState::Mounted
        } else {
            VirtualDiskState::Failed
        };
        VirtualDiskInfo {
            drive,
            url: self.url.clone(),
            state,
            capacity: self.capacity,
        }
    }
    fn client(&self) -> Arc<DavClient> {
        self.client.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dav::CapacityUnknownReason;

    #[test]
    fn disk_drive_accepts_only_d_through_z() {
        assert_eq!(DiskDrive::parse("V:").unwrap().to_string(), "V:");
        assert_eq!(DiskDrive::parse("w").unwrap().to_string(), "W:");
        assert_eq!(DiskDrive::parse("D").unwrap().letter(), 'D');
        assert_eq!(DiskDrive::parse("z:").unwrap().bit(), 1 << 25);
        for bad in ["", "C:", "A:", "1:", "VW:", "V::", "V:\\", "中", " V:"] {
            let error = DiskDrive::parse(bad).unwrap_err();
            assert_eq!(error.kind, FsErrorKind::InvalidDriveLetter, "输入 {bad:?}");
        }
    }

    #[test]
    fn options_validation_is_ordered_and_sanitized() {
        let base = |url: &str, allow_http: bool| VirtualDiskOptions {
            url: url.into(),
            username: "user".into(),
            drive: None,
            allow_http,
        };
        assert_eq!(
            validate_options(&base("not a url", false), "pw")
                .unwrap_err()
                .kind,
            FsErrorKind::InvalidUrl
        );
        assert_eq!(
            validate_options(&base("https://user:pw@dav.example/x/", false), "pw")
                .unwrap_err()
                .kind,
            FsErrorKind::InvalidUrl
        );
        assert_eq!(
            validate_options(&base("ftp://dav.example/x/", false), "pw")
                .unwrap_err()
                .kind,
            FsErrorKind::UnsupportedScheme
        );
        assert_eq!(
            validate_options(&base("http://dav.example/x/", false), "pw")
                .unwrap_err()
                .kind,
            FsErrorKind::InsecureHttpNotAllowed
        );
        assert!(validate_options(&base("http://dav.example/x/", true), "pw").is_ok());
        assert!(validate_options(&base("https://dav.example/x/", false), "pw").is_ok());
        assert_eq!(
            validate_options(&base("https://dav.example/x/", false), "")
                .unwrap_err()
                .kind,
            FsErrorKind::InvalidCredentials
        );
        let mut no_user = base("https://dav.example/x/", false);
        no_user.username.clear();
        assert_eq!(
            validate_options(&no_user, "pw").unwrap_err().kind,
            FsErrorKind::InvalidCredentials
        );
        let mut with_pw = base("https://dav.example/x/", false);
        with_pw.url = "https://dav.example/x/?token=pw".to_owned();
        let debug = format!("{with_pw:?}");
        assert!(!debug.contains("password") && !debug.contains("pw@") && debug.contains("user"));
        let error = probe_error(&DavError::Io("secret-path".into()));
        assert_eq!(error.kind, FsErrorKind::NetworkError);
        assert!(!format!("{error:?}").contains("secret-path"));
        assert_eq!(
            probe_error(&DavError::Status(401)).kind,
            FsErrorKind::AuthenticationFailed
        );
        assert_eq!(
            probe_error(&DavError::Status(403)).kind,
            FsErrorKind::AuthenticationFailed
        );
        assert_eq!(
            probe_error(&DavError::Status(500)).kind,
            FsErrorKind::MountFailed
        );
        assert_eq!(
            probe_error(&DavError::Xml("bad".into())).kind,
            FsErrorKind::MountFailed
        );
    }

    #[test]
    fn error_display_is_single_line_and_uses_stable_kind() {
        let error = FsError::with_code(FsErrorKind::MountFailed, "挂载失败\n第二行", 0x80070005);
        assert_eq!(error.to_string(), "MountFailed: 挂载失败 第二行");
        assert_eq!(error.win32_code, Some(0x80070005));
        assert_eq!(error.kind.as_str(), "MountFailed");
    }

    #[test]
    fn manager_operations_are_pure_for_untracked_drives() {
        // new() 无副作用；对不在所有权表的盘符刷新只返回 NotManaged，不调用 WinFsp 或网络。
        let manager = VirtualDiskManager::new();
        assert!(manager.list().is_empty());
        assert!(manager.status(DiskDrive::parse("V").unwrap()).is_none());
        let error = manager
            .refresh_capacity(DiskDrive::parse("V").unwrap())
            .unwrap_err();
        assert_eq!(error.kind, FsErrorKind::NotManaged);
        let drive = DiskDrive::parse("V").unwrap();
        assert!(drive_occupied(drive, 1 << (b'V' - b'A')));
        assert!(!drive_occupied(drive, 1 << (b'W' - b'A')));
    }

    #[test]
    fn real_quota_report_is_preserved_not_rounded() {
        let report = CapacityReport::Known {
            total_bytes: 10_000,
            free_bytes: 9_000,
            used_bytes: 1_000,
        };
        let info = VirtualDiskInfo {
            drive: DiskDrive::parse("V").unwrap(),
            url: "https://dav.example/x/".into(),
            state: VirtualDiskState::Mounted,
            capacity: report,
        };
        assert_eq!(info.capacity, report);
        assert_eq!(
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }
            .display_text(),
            "容量未知（服务端未提供配额）"
        );
    }

    fn dummy_client() -> Arc<DavClient> {
        Arc::new(
            DavClient::new("https://127.0.0.1:1/dav/", "synthetic-user", "synthetic-pw").unwrap(),
        )
    }

    fn insert_fake(
        manager: &VirtualDiskManager,
        drive: DiskDrive,
        sender: mpsc::Sender<WorkerCommand>,
        completion: mpsc::Receiver<()>,
        alive: Arc<AtomicBool>,
        thread: JoinHandle<()>,
    ) {
        let mut disks = manager.disks.lock().unwrap();
        assert!(disks
            .insert(
                drive,
                ManagedDisk {
                    url: "https://dav.example.test/dav/".to_owned(),
                    capacity: CapacityReport::Unknown {
                        reason: CapacityUnknownReason::NotProvided,
                    },
                    client: dummy_client(),
                    command: sender,
                    completion,
                    stop_requested: false,
                    worker_finished: false,
                    cleanup_failed: false,
                    alive,
                    thread: Some(thread),
                },
            )
            .is_none());
    }

    #[test]
    fn stop_timeout_keeps_ownership_repeat_unmount_still_fails_then_retry_succeeds() {
        let manager = VirtualDiskManager::new();
        let drive = DiskDrive::parse("V").unwrap();
        let (command_tx, command_rx) = mpsc::channel::<WorkerCommand>();
        let (completion_tx, completion_rx) = mpsc::channel::<()>();
        // 模拟 host.stop 卡在外部条件：收到 Stop 后必须等测试显式放行，才能发完成信号并退出。
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let alive = Arc::new(AtomicBool::new(true));
        let worker_alive = alive.clone();
        let fake_host = thread::spawn(move || {
            let _guard = AliveGuard(worker_alive);
            let _ = command_rx.recv();
            let _ = release_rx.recv();
            let _ = completion_tx.send(());
        });
        insert_fake(
            &manager,
            drive,
            command_tx,
            completion_rx,
            alive.clone(),
            fake_host,
        );

        // 第一次停止等待超时：必须返回 UnmountFailed、保留原所有权项且仍报告 Mounted（线程仍活着）。
        let first = manager
            .unmount_with_probe(
                drive,
                Duration::from_millis(40),
                Duration::from_millis(200),
                |_| Ok(true),
            )
            .unwrap_err();
        assert_eq!(first.kind, FsErrorKind::UnmountFailed);
        assert!(first.message.contains("超时"), "message={}", first.message);
        assert_eq!(manager.list().len(), 1, "失败项不得先移除");
        assert_eq!(
            manager.status(drive).unwrap().state,
            VirtualDiskState::Mounted
        );

        // 同一卡住状态再次卸载：仍必须报告失败、仍保留项；调用方不会得到误导性的 clean。
        let second = manager
            .unmount_with_probe(
                drive,
                Duration::from_millis(30),
                Duration::from_millis(200),
                |_| Ok(true),
            )
            .unwrap_err();
        assert_eq!(second.kind, FsErrorKind::UnmountFailed);
        assert_eq!(manager.list().len(), 1);
        assert_eq!(
            manager.status(drive).unwrap().state,
            VirtualDiskState::Mounted
        );

        // 放行后工作线程完成 host.stop/unmount/drop 并发送完成信号；重试在有限时间内成功且才移除表项。
        release_tx.send(()).unwrap();
        let outcome = manager
            .unmount_with_probe(
                drive,
                Duration::from_secs(2),
                Duration::from_millis(200),
                |_| Ok(true),
            )
            .unwrap();
        assert_eq!(outcome.drive, drive);
        assert!(manager.list().is_empty());
        assert!(manager.status(drive).is_none());
        assert!(!alive.load(Ordering::SeqCst));
    }

    #[test]
    fn release_confirmation_failure_keeps_failed_entry_and_repeat_unmount_nonclean_until_released()
    {
        let manager = VirtualDiskManager::new();
        let drive = DiskDrive::parse("V").unwrap();
        let (command_tx, command_rx) = mpsc::channel::<WorkerCommand>();
        let (completion_tx, completion_rx) = mpsc::channel::<()>();
        let alive = Arc::new(AtomicBool::new(true));
        let worker_alive = alive.clone();
        let fake_host = thread::spawn(move || {
            let _guard = AliveGuard(worker_alive);
            let _ = command_rx.recv();
            let _ = completion_tx.send(());
        });
        insert_fake(
            &manager,
            drive,
            command_tx,
            completion_rx,
            alive.clone(),
            fake_host,
        );
        let released = Arc::new(AtomicBool::new(false));
        let probe_flag = released.clone();
        let probe = move |_drive: DiskDrive| Ok(probe_flag.load(Ordering::SeqCst));

        // 主机线程已完成，但 OS/模拟探针报告盘符仍占用：保留失败项，状态据实反映 Failed。
        let first = manager
            .unmount_with_probe(
                drive,
                Duration::from_secs(1),
                Duration::from_millis(40),
                &probe,
            )
            .unwrap_err();
        assert_eq!(first.kind, FsErrorKind::UnmountFailed);
        assert!(first.message.contains("超时") || first.message.contains("仍报告占用"));
        assert_eq!(manager.list().len(), 1, "释放未确认前不得移除失败项");
        assert_eq!(
            manager.status(drive).unwrap().state,
            VirtualDiskState::Failed
        );
        assert!(!alive.load(Ordering::SeqCst));

        // 第二次卸载仍无法确认释放：不得因为线程已死就静默回收/误报 clean。
        let second = manager
            .unmount_with_probe(
                drive,
                Duration::from_secs(1),
                Duration::from_millis(30),
                &probe,
            )
            .unwrap_err();
        assert_eq!(second.kind, FsErrorKind::UnmountFailed);
        assert_eq!(manager.list().len(), 1);
        assert_eq!(
            manager.status(drive).unwrap().state,
            VirtualDiskState::Failed
        );

        // 真正确认释放后重试才成功并移出所有权表。
        released.store(true, Ordering::SeqCst);
        let outcome = manager
            .unmount_with_probe(
                drive,
                Duration::from_secs(1),
                Duration::from_millis(200),
                &probe,
            )
            .unwrap();
        assert_eq!(outcome.drive, drive);
        assert!(manager.list().is_empty());
        assert!(manager.status(drive).is_none());
    }

    #[test]
    fn externally_dead_failed_entry_is_reclaimed_without_invoking_stop_or_probe() {
        let manager = VirtualDiskManager::new();
        let drive = DiskDrive::parse("V").unwrap();
        let (command_tx, command_rx) = mpsc::channel::<WorkerCommand>();
        let (completion_tx, completion_rx) = mpsc::channel::<()>();
        let alive = Arc::new(AtomicBool::new(true));
        let worker_alive = alive.clone();
        // 后台线程在从未收到 Stop 的情况下异常退出（只丢弃完成发送端），alive guard 置 false。
        let fake_host = thread::spawn(move || {
            let _guard = AliveGuard(worker_alive);
            drop(command_rx);
            drop(completion_tx);
        });
        // 等线程退出，模拟 status()==Failed 的外部死亡项。
        while alive.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        insert_fake(&manager, drive, command_tx, completion_rx, alive, fake_host);
        let outcome = manager
            .unmount_with_probe(
                drive,
                Duration::from_millis(20),
                Duration::from_millis(20),
                |_| panic!("ADR Failed 条目回收不得再等待 WinFsp/OS 释放"),
            )
            .unwrap();
        assert_eq!(outcome.drive, drive);
        assert!(manager.list().is_empty());
    }
}
