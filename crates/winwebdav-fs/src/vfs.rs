//! WinFsp 虚拟磁盘：把 WebDAV 元数据/内容经 FileSystemContext 暴露为盘符。
//! 原型写策略：未修改的只读句柄按 Range 访问远端；首次写入/截断时把整个文件加载到句柄私有内存镜像，
//! 每次 write/overwrite/truncate 同步整文件 PUT，仅成功后提交内存状态。单文件镜像上限见 MAX_BUFFER_BYTES。
//! 容量仅来自同一成功 PROPFIND 的真实配额。
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use url::Url;
use winfsp::filesystem::{
    DirInfo, DirMarker, FileInfo, FileSecurity, FileSystemContext, OpenFileInfo, VolumeInfo,
    WideNameInfo,
};
use winfsp::host::{FileSystemHost, VolumeParams};
use winfsp::{FspError, U16CStr};

use crate::dav::{CapacityReport, DavClient, DavError};
use crate::tree::{DavTree, VirtualNode};

/// WinFsp/NTSTATUS 错误码（与 Windows SDK ntstatus.h 一致）。
#[allow(dead_code)]
pub mod ntstatus {
    pub const STATUS_UNSUCCESSFUL: i32 = 0xC0000001u32 as i32;
    pub const STATUS_INVALID_PARAMETER: i32 = 0xC000000Du32 as i32;
    pub const STATUS_END_OF_FILE: i32 = 0xC0000011u32 as i32;
    pub const STATUS_ACCESS_DENIED: i32 = 0xC0000022u32 as i32;
    pub const STATUS_OBJECT_NAME_INVALID: i32 = 0xC0000033u32 as i32;
    pub const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC0000034u32 as i32;
    pub const STATUS_OBJECT_NAME_COLLISION: i32 = 0xC0000035u32 as i32;
    pub const STATUS_OBJECT_PATH_NOT_FOUND: i32 = 0xC000003Au32 as i32;
    pub const STATUS_DATA_ERROR: i32 = 0xC000003Eu32 as i32;
    pub const STATUS_FILE_LOCK_CONFLICT: i32 = 0xC0000054u32 as i32;
    pub const STATUS_DISK_FULL: i32 = 0xC000007Fu32 as i32;
    pub const STATUS_INSUFFICIENT_RESOURCES: i32 = 0xC000009Au32 as i32;
    pub const STATUS_MEDIA_WRITE_PROTECTED: i32 = 0xC00000A2u32 as i32;
    pub const STATUS_IO_TIMEOUT: i32 = 0xC00000B5u32 as i32;
    pub const STATUS_FILE_IS_A_DIRECTORY: i32 = 0xC00000BAu32 as i32;
    pub const STATUS_NOT_SUPPORTED: i32 = 0xC00000BBu32 as i32;
    pub const STATUS_UNEXPECTED_IO_ERROR: i32 = 0xC00000E9u32 as i32;
    pub const STATUS_DIRECTORY_NOT_EMPTY: i32 = 0xC0000101u32 as i32;
    pub const STATUS_NOT_A_DIRECTORY: i32 = 0xC0000103u32 as i32;
    pub const STATUS_INTERNAL_ERROR: i32 = 0xC00000E5u32 as i32;
}

/// 虚拟盘内部错误；Display 只输出脱敏类别，不回显 URL、路径或服务端响应。
#[derive(Debug)]
pub enum VfsError {
    Dav(DavError),
    InvalidPath,
    NotFound,
    NotADirectory,
    IsDirectory,
    TooLarge,
    InvalidResponse,
}
impl std::fmt::Display for VfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tag = match self {
            Self::Dav(_) => "webdav_error",
            Self::InvalidPath => "invalid_path",
            Self::NotFound => "not_found",
            Self::NotADirectory => "not_a_directory",
            Self::IsDirectory => "is_a_directory",
            Self::TooLarge => "resource_exceeds_local_buffer_limit",
            Self::InvalidResponse => "invalid_server_response",
        };
        f.write_str(tag)
    }
}
impl std::error::Error for VfsError {}
impl From<DavError> for VfsError {
    fn from(value: DavError) -> Self {
        Self::Dav(value)
    }
}

/// HTTP/WebDAV 状态码到 NTSTATUS 的稳定映射；不把 401/403 伪装成网络断开。
pub fn http_status_to_ntstatus(code: u16) -> i32 {
    use ntstatus::*;
    match code {
        400 => STATUS_INVALID_PARAMETER,
        401 | 403 => STATUS_ACCESS_DENIED,
        404 | 410 => STATUS_OBJECT_NAME_NOT_FOUND,
        405 | 501 => STATUS_NOT_SUPPORTED,
        408 => STATUS_IO_TIMEOUT,
        409 => STATUS_OBJECT_PATH_NOT_FOUND,
        412 => STATUS_OBJECT_NAME_COLLISION,
        416 => STATUS_END_OF_FILE,
        423 => STATUS_FILE_LOCK_CONFLICT,
        429 => STATUS_INSUFFICIENT_RESOURCES,
        507 => STATUS_DISK_FULL,
        500..=599 => STATUS_UNEXPECTED_IO_ERROR,
        _ => STATUS_UNSUCCESSFUL,
    }
}

pub fn dav_error_to_ntstatus(error: &DavError) -> i32 {
    use ntstatus::*;
    match error {
        DavError::Status(code) => http_status_to_ntstatus(*code),
        DavError::Io(_) | DavError::Http(_) => STATUS_UNEXPECTED_IO_ERROR,
        DavError::TooLarge => STATUS_INSUFFICIENT_RESOURCES,
        DavError::Protocol(_) => STATUS_UNEXPECTED_IO_ERROR,
        DavError::Xml(_) => STATUS_DATA_ERROR,
        DavError::Url(_) => STATUS_OBJECT_NAME_INVALID,
    }
}

impl VfsError {
    pub fn ntstatus(&self) -> i32 {
        use ntstatus::*;
        match self {
            Self::Dav(e) => dav_error_to_ntstatus(e),
            Self::InvalidPath => STATUS_OBJECT_NAME_INVALID,
            Self::NotFound => STATUS_OBJECT_NAME_NOT_FOUND,
            Self::NotADirectory => STATUS_NOT_A_DIRECTORY,
            Self::IsDirectory => STATUS_FILE_IS_A_DIRECTORY,
            Self::TooLarge => STATUS_INSUFFICIENT_RESOURCES,
            Self::InvalidResponse => STATUS_DATA_ERROR,
        }
    }
}
impl From<VfsError> for FspError {
    fn from(value: VfsError) -> Self {
        FspError::NTSTATUS(value.ntstatus())
    }
}

/// 把 WinFsp 回传的 UTF-16 路径（反斜杠分隔，根为 "\"）严格归一为内部 "/" 路径。
/// 拒绝相对路径、空段、"."/".."、内嵌 "/"、NUL 与非法 UTF-16；不进行任何回退猜测。
pub fn virtual_path_from_wide(raw: &[u16]) -> Result<String, VfsError> {
    let s = String::from_utf16(raw).map_err(|_| VfsError::InvalidPath)?;
    if s.is_empty() || s == "\\" || s == "/" {
        return Ok("/".to_owned());
    }
    let rest = s.strip_prefix('\\').ok_or(VfsError::InvalidPath)?;
    if rest.is_empty() {
        return Ok("/".to_owned());
    }
    let mut out = String::from("/");
    for (index, segment) in rest.split('\\').enumerate() {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.contains('/')
            || segment.contains('\0')
        {
            return Err(VfsError::InvalidPath);
        }
        if index > 0 {
            out.push('/');
        }
        out.push_str(segment);
    }
    Ok(out)
}

/// 拆分规范内部路径；根没有父/名。返回值的第一项为父目录（根为 "/"）。
pub fn parent_and_name(path: &str) -> Option<(&str, &str)> {
    if path == "/" || !path.starts_with('/') {
        return None;
    }
    let (parent, name) = path.rsplit_once('/')?;
    if name.is_empty() {
        return None;
    }
    Some((if parent.is_empty() { "/" } else { parent }, name))
}

fn valid_virtual_path(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    rest.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && !segment.contains('\\')
            && !segment.contains('\0')
    })
}

/// 规范虚拟路径 -> 同源 WebDAV URL。每个段由 url crate 按 RFC 3986 百分号编码；目录保留尾斜杠。
pub fn remote_url(base: &Url, virtual_path: &str, is_dir: bool) -> Result<Url, String> {
    if base.scheme() != "https" && base.scheme() != "http" {
        return Err("仅支持 http/https WebDAV 端点".to_owned());
    }
    if !base.path().ends_with('/') {
        return Err("WebDAV 基地址路径必须以 / 结尾".to_owned());
    }
    if !valid_virtual_path(virtual_path) {
        return Err("非法虚拟路径".to_owned());
    }
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    let rest = virtual_path.strip_prefix('/').unwrap_or("");
    if rest.is_empty() {
        return Ok(url);
    }
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| "基地址不能作为路径基".to_owned())?;
        // 基地址已保证以 / 结尾；去掉 path_segments 看到的尾空段，避免追加成 //。
        segments.pop_if_empty();
        for segment in rest.split('/') {
            segments.push(segment);
        }
        if is_dir {
            segments.push("");
        }
    }
    if url.scheme() != base.scheme()
        || url.host_str() != base.host_str()
        || url.port_or_known_default() != base.port_or_known_default()
    {
        return Err("规范化后 URL 脱离原站点".to_owned());
    }
    Ok(url)
}

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
const INVALID_FILE_ATTRIBUTES: u32 = 0xFFFF_FFFF;
const ALLOCATION_UNIT: u64 = 4096;
const FILE_DIRECTORY_FILE: u32 = 0x1;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FSP_CLEANUP_DELETE: u32 = 0x1;
/// 单个打开写入句柄的本地整文件镜像上限；超过时在任何修改/网络调用前返回 STATUS_INSUFFICIENT_RESOURCES。
pub const MAX_BUFFER_BYTES: u64 = 32 * 1024 * 1024;
const FILETIME_UNIX_EPOCH: i128 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i128 = 10_000_000;

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// 解析 WebDAV getlastmodified 常用的 IMF-fixdate（RFC 1123/9110），返回 Unix 秒。
/// 仅接受严格的 GMT 形式；缺失或畸形返回 None，由调用方保留未知时间（0）。
pub fn parse_http_date(input: &str) -> Option<i64> {
    let mut parts = input.split_ascii_whitespace();
    let _weekday = parts.next()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let time = parts.next()?;
    let zone = parts.next()?;
    if parts.next().is_some() || !zone.eq_ignore_ascii_case("GMT") || !(1601..=9999).contains(&year)
    {
        return None;
    }
    let mut clock = time.split(':');
    let hour_str = clock.next()?;
    let minute_str = clock.next()?;
    let second_str = clock.next()?;
    if clock.next().is_some()
        || hour_str.len() != 2
        || minute_str.len() != 2
        || second_str.len() != 2
    {
        return None;
    }
    let hour: i64 = hour_str.parse().ok()?;
    let minute: i64 = minute_str.parse().ok()?;
    let second: i64 = second_str.parse().ok()?;
    if day == 0 || day > days_in_month(year, month) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Howard Hinnant 的 civil-from-days 逆算法；得到 1970-01-01 起的天数。
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 {
        month as i64 - 3
    } else {
        month as i64 + 9
    };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Unix 秒 -> Windows FILETIME（自 1601-01-01 UTC 起的 100ns 数）。
pub fn unix_seconds_to_filetime(seconds: i64) -> Option<u64> {
    let ticks = i128::from(seconds) * TICKS_PER_SECOND + FILETIME_UNIX_EPOCH;
    if ticks < 0 || ticks > i128::from(u64::MAX) {
        None
    } else {
        Some(ticks as u64)
    }
}

pub fn filetime_from_http_date(input: &str) -> u64 {
    parse_http_date(input)
        .and_then(unix_seconds_to_filetime)
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// 本卷声明 4KiB 分配单元；分配大小只是 WinFsp 语义字段，不代表服务端真实占用。
pub fn align_up_size(size: u64) -> u64 {
    if size == 0 {
        0
    } else {
        size.checked_add(ALLOCATION_UNIT - 1)
            .map(|v| v & !(ALLOCATION_UNIT - 1))
            .unwrap_or(size)
    }
}

/// 由 PROPFIND 元数据生成 WinFsp 文件信息；不把分配大小伪装为真实上游占用，只做本卷 4KiB 对齐。
pub fn meta_to_file_info(node: &VirtualNode, virtual_path: &str) -> FileInfo {
    let timestamp = filetime_from_http_date(&node.modified);
    let size = if node.is_dir { 0 } else { node.len };
    let allocation = if node.is_dir {
        0
    } else {
        align_up_size(node.len)
    };
    let mut index = fnv1a64(virtual_path.as_bytes());
    if index == 0 {
        index = 1;
    }
    FileInfo {
        file_attributes: if node.is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        },
        reparse_tag: 0,
        allocation_size: allocation,
        file_size: size,
        creation_time: timestamp,
        last_access_time: timestamp,
        last_write_time: timestamp,
        change_time: timestamp,
        index_number: index,
        hard_links: 0,
        ea_size: 0,
    }
}

/// 当前 UTC 时间 -> Windows FILETIME；用于本次会话中新建/刚修改句柄的元数据反馈。
pub fn now_filetime() -> u64 {
    let ticks = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i128::from(d.as_secs()) * TICKS_PER_SECOND + i128::from(d.subsec_nanos() / 100))
        .unwrap_or(0)
        + FILETIME_UNIX_EPOCH;
    u64::try_from(ticks).unwrap_or(0)
}

/// 纯内存的随机写/约束写语义：在整文件副本上应用并返回候选内容与实际写入字节数。
/// 不触碰网络或状态；调用方仅在整文件 PUT 成功后提交候选。错误值为可直接转成 FspError 的 NTSTATUS。
pub fn apply_write_to_candidate(
    current: &[u8],
    buffer: &[u8],
    offset: u64,
    write_to_eof: bool,
    constrained_io: bool,
) -> Result<(Vec<u8>, u32), i32> {
    let mut candidate = current.to_vec();
    if buffer.is_empty() {
        return Ok((candidate, 0));
    }
    let current_len = candidate.len() as u64;
    let start_u = if write_to_eof { current_len } else { offset };
    let mut take = buffer.len();
    if constrained_io {
        if start_u >= current_len {
            return Ok((candidate, 0));
        }
        take = usize::try_from((current_len - start_u).min(buffer.len() as u64))
            .unwrap_or(buffer.len());
    }
    let end_u = start_u
        .checked_add(take as u64)
        .ok_or(ntstatus::STATUS_INVALID_PARAMETER)?;
    if end_u > MAX_BUFFER_BYTES {
        return Err(ntstatus::STATUS_INSUFFICIENT_RESOURCES);
    }
    let start = usize::try_from(start_u).map_err(|_| ntstatus::STATUS_INVALID_PARAMETER)?;
    let end = start
        .checked_add(take)
        .ok_or(ntstatus::STATUS_INVALID_PARAMETER)?;
    if end > candidate.len() {
        candidate.resize(end, 0);
    }
    candidate[start..end].copy_from_slice(&buffer[..take]);
    Ok((candidate, take as u32))
}

/// 把 Win32 请求属性归一为本卷可呈现的最小属性集；不会把服务端未知属性伪装成真实。
pub fn normalize_file_attributes(requested: u32, is_dir: bool) -> u32 {
    let allowed = FILE_ATTRIBUTE_READONLY
        | FILE_ATTRIBUTE_HIDDEN
        | FILE_ATTRIBUTE_SYSTEM
        | FILE_ATTRIBUTE_ARCHIVE
        | FILE_ATTRIBUTE_TEMPORARY;
    if is_dir {
        let extra = if requested == INVALID_FILE_ATTRIBUTES {
            0
        } else {
            requested & allowed
        };
        return FILE_ATTRIBUTE_DIRECTORY | extra;
    }
    if requested == INVALID_FILE_ATTRIBUTES {
        return FILE_ATTRIBUTE_ARCHIVE;
    }
    let cleaned = requested & allowed;
    if cleaned != 0 {
        cleaned
    } else if requested & FILE_ATTRIBUTE_NORMAL != 0 {
        FILE_ATTRIBUTE_NORMAL
    } else {
        FILE_ATTRIBUTE_ARCHIVE
    }
}

fn synthetic_file_info(path: &str, attrs: u32, now: u64, allocation: u64) -> FileInfo {
    let mut index = fnv1a64(path.as_bytes());
    if index == 0 {
        index = 1;
    }
    FileInfo {
        file_attributes: attrs,
        reparse_tag: 0,
        allocation_size: allocation,
        file_size: 0,
        creation_time: now,
        last_access_time: now,
        last_write_time: now,
        change_time: now,
        index_number: index,
        hard_links: 0,
        ea_size: 0,
    }
}

/// 句柄私有缓冲状态。整文件镜像只在首次需要写/截断或新建时存在，全部修改已同步 PUT 成功后才提交到内存。
pub struct HandleState {
    pub path: String,
    pub node: VirtualNode,
    pub url: Url,
    pub file_info: FileInfo,
    /// Some 表示该句柄拥有已加载/新建的完整逻辑内容；None 的只读句柄按 Range 直接访问远端。
    pub data: Option<Vec<u8>>,
    pub delete_pending: bool,
    pub deleted: bool,
}

/// 每个打开句柄独立持有缓冲与删除标记；close 消费并释放全部内存，不写全局共享文件缓存。
pub struct VdiskHandle {
    pub state: Mutex<HandleState>,
}
impl VdiskHandle {
    fn lock(&self) -> winfsp::Result<std::sync::MutexGuard<'_, HandleState>> {
        self.state
            .lock()
            .map_err(|_| FspError::NTSTATUS(ntstatus::STATUS_INTERNAL_ERROR))
    }
}

/// WebDAV -> WinFsp 文件系统上下文。DavClient 线程安全；各句柄用独立互斥锁串行化自身写操作。
pub struct WebDavFs {
    client: Arc<DavClient>,
    last_cleanup_error: Mutex<Option<i32>>,
}

impl WebDavFs {
    pub fn new(client: Arc<DavClient>) -> Self {
        Self {
            client,
            last_cleanup_error: Mutex::new(None),
        }
    }

    pub fn capacity_report(&self) -> Result<CapacityReport, VfsError> {
        let listing = self.client.list_root()?;
        Ok(CapacityReport::from_listing(&listing))
    }

    /// 最近一次 Cleanup 删除失败的 NTSTATUS（Windows Cleanup 无法返回错误，保留供诊断/测试读取）。
    pub fn take_last_cleanup_error(&self) -> Option<i32> {
        self.last_cleanup_error
            .lock()
            .ok()
            .and_then(|mut last| last.take())
    }

    fn record_cleanup_error(&self, error: &VfsError) {
        if let Ok(mut last) = self.last_cleanup_error.lock() {
            *last = Some(error.ntstatus());
        }
    }

    /// 通过父集合 Depth:1 PROPFIND 定位任意路径（不猜测文件/目录 URL），返回元数据与同源 URL。
    fn stat(&self, path: &str) -> Result<(VirtualNode, Url), VfsError> {
        if !valid_virtual_path(path) {
            return Err(VfsError::InvalidPath);
        }
        let base = self.client.base_url();
        let parent = if path == "/" {
            "/"
        } else {
            parent_and_name(path).ok_or(VfsError::InvalidPath)?.0
        };
        let parent_url = remote_url(base, parent, true).map_err(|_| VfsError::InvalidPath)?;
        let listing = self.client.propfind(&parent_url, 1)?;
        let mut tree = DavTree::new(base);
        tree.load(&listing).map_err(|_| VfsError::InvalidResponse)?;
        let node = tree.get(path).cloned().ok_or(VfsError::NotFound)?;
        let url = remote_url(base, path, node.is_dir).map_err(|_| VfsError::InvalidPath)?;
        Ok((node, url))
    }

    fn new_handle(path: String, node: VirtualNode, url: Url) -> VdiskHandle {
        let file_info = meta_to_file_info(&node, &path);
        VdiskHandle {
            state: Mutex::new(HandleState {
                path,
                node,
                url,
                file_info,
                data: None,
                delete_pending: false,
                deleted: false,
            }),
        }
    }

    /// 写前把远端现有内容完整加载到该句柄的内存镜像（有界）；失败时保持 data=None，不产生半成品。
    fn ensure_mutable_data(&self, state: &mut HandleState) -> winfsp::Result<()> {
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        if state.data.is_some() {
            return Ok(());
        }
        if state.file_info.file_size > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        let bytes = self
            .client
            .get_bounded(&state.url, MAX_BUFFER_BYTES as usize)
            .map_err(VfsError::Dav)?;
        if bytes.len() as u64 > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        state.data = Some(bytes);
        Ok(())
    }

    /// 将候选完整内容 PUT 到当前 URL；仅当 2xx 成功才把候选内容、大小和写入时间提交到句柄状态。
    fn persist_candidate(&self, state: &mut HandleState, candidate: Vec<u8>) -> winfsp::Result<()> {
        if candidate.len() as u64 > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        self.client
            .put(&state.url, &candidate)
            .map_err(VfsError::Dav)?;
        let len = candidate.len() as u64;
        let now = now_filetime();
        state.node.len = len;
        state.node.is_dir = false;
        state.data = Some(candidate);
        state.file_info.file_size = len;
        state.file_info.allocation_size = align_up_size(len);
        if state.file_info.creation_time == 0 {
            state.file_info.creation_time = now;
        }
        state.file_info.last_write_time = now;
        state.file_info.change_time = now;
        Ok(())
    }
}

fn directory_stub_info() -> FileInfo {
    FileInfo {
        file_attributes: FILE_ATTRIBUTE_DIRECTORY,
        index_number: 1,
        ..FileInfo::default()
    }
}

impl FileSystemContext for WebDavFs {
    type FileContext = VdiskHandle;

    fn get_security_by_name(
        &self,
        file_name: &U16CStr,
        _security_descriptor: Option<&mut [c_void]>,
        _reparse_point_resolver: impl FnOnce(&U16CStr) -> Option<FileSecurity>,
    ) -> winfsp::Result<FileSecurity> {
        let path = virtual_path_from_wide(file_name.as_slice())?;
        let (node, _) = self.stat(&path)?;
        let info = meta_to_file_info(&node, &path);
        // 原型不持久化 ACL：返回 0 长度描述符与正确属性；卷参数不声明 PersistentAcls。
        Ok(FileSecurity {
            reparse: false,
            sz_security_descriptor: 0,
            attributes: info.file_attributes,
        })
    }

    fn open(
        &self,
        file_name: &U16CStr,
        create_options: u32,
        _granted_access: u32,
        file_info: &mut OpenFileInfo,
    ) -> winfsp::Result<Self::FileContext> {
        let path = virtual_path_from_wide(file_name.as_slice())?;
        let (node, url) = self.stat(&path)?;
        if create_options & FILE_DIRECTORY_FILE != 0 && !node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_A_DIRECTORY));
        }
        if create_options & FILE_NON_DIRECTORY_FILE != 0 && node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        let handle = Self::new_handle(path, node, url);
        {
            let state = handle.lock()?;
            *file_info.as_mut() = state.file_info.clone();
        }
        Ok(handle)
    }

    fn close(&self, _context: VdiskHandle) {
        // 参数按值传入，离开作用域即释放该句柄的整文件镜像与删除标记；无后台写回线程。
    }

    fn create(
        &self,
        file_name: &U16CStr,
        create_options: u32,
        _granted_access: u32,
        file_attributes: u32,
        _security_descriptor: Option<&[c_void]>,
        allocation_size: u64,
        extra_buffer: Option<&[u8]>,
        extra_buffer_is_reparse_point: bool,
        file_info: &mut OpenFileInfo,
    ) -> winfsp::Result<Self::FileContext> {
        let path = virtual_path_from_wide(file_name.as_slice())?;
        if path == "/" {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_OBJECT_NAME_COLLISION));
        }
        if extra_buffer_is_reparse_point || extra_buffer.is_some_and(|buffer| !buffer.is_empty()) {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_SUPPORTED));
        }
        let is_dir = create_options & FILE_DIRECTORY_FILE != 0;
        // Create 只负责新对象；已存在（含并发创建胜出）返回命名冲突，不覆盖。
        match self.stat(&path) {
            Ok(_) => return Err(FspError::NTSTATUS(ntstatus::STATUS_OBJECT_NAME_COLLISION)),
            Err(VfsError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        let _ = parent_and_name(&path).ok_or(VfsError::InvalidPath)?;
        let name = path.rsplit('/').next().unwrap_or("").to_owned();
        let url =
            remote_url(self.client.base_url(), &path, is_dir).map_err(|_| VfsError::InvalidPath)?;
        let now = now_filetime();
        if is_dir {
            self.client.mkcol(&url).map_err(VfsError::Dav)?;
            let attrs = normalize_file_attributes(file_attributes, true);
            let node = VirtualNode {
                name,
                is_dir: true,
                len: 0,
                modified: String::new(),
                href: String::new(),
            };
            let info = synthetic_file_info(&path, attrs, now, 0);
            *file_info.as_mut() = info.clone();
            return Ok(VdiskHandle {
                state: Mutex::new(HandleState {
                    path,
                    node,
                    url,
                    file_info: info,
                    data: None,
                    delete_pending: false,
                    deleted: false,
                }),
            });
        }
        let allocation = align_up_size(allocation_size);
        if allocation_size > MAX_BUFFER_BYTES || allocation > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        // 立即 PUT 空资源，让“新建空文件”在清理阶段无需网络亦已持久化，并让创建失败在此返回。
        self.client.put(&url, &[]).map_err(VfsError::Dav)?;
        let attrs = normalize_file_attributes(file_attributes, false);
        let node = VirtualNode {
            name,
            is_dir: false,
            len: 0,
            modified: String::new(),
            href: String::new(),
        };
        let info = synthetic_file_info(&path, attrs, now, allocation);
        *file_info.as_mut() = info.clone();
        Ok(VdiskHandle {
            state: Mutex::new(HandleState {
                path,
                node,
                url,
                file_info: info,
                data: Some(Vec::new()),
                delete_pending: false,
                deleted: false,
            }),
        })
    }

    fn cleanup(&self, context: &Self::FileContext, _file_name: Option<&U16CStr>, flags: u32) {
        if flags & FSP_CLEANUP_DELETE == 0 {
            return;
        }
        let target = match context.lock() {
            Ok(mut state) if state.delete_pending && !state.deleted => {
                state.delete_pending = false;
                Some(state.url.clone())
            }
            _ => None,
        };
        // WinFsp/Windows 的 Cleanup 不返回 NTSTATUS；失败记入 last_cleanup_error 供诊断，绝不伪报成功到别处。
        if let Some(url) = target {
            match self.client.delete(&url) {
                Ok(()) => {
                    if let Ok(mut state) = context.lock() {
                        state.deleted = true;
                    }
                }
                Err(error) => self.record_cleanup_error(&VfsError::Dav(error)),
            }
        }
    }

    fn flush(
        &self,
        context: Option<&Self::FileContext>,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        match context {
            None => Ok(()), // 所有写入/截断/覆盖均已同步 PUT，卷级无待刷缓存。
            Some(handle) => {
                let state = handle.lock()?;
                *file_info = state.file_info.clone();
                Ok(())
            }
        }
    }

    fn get_file_info(
        &self,
        context: &Self::FileContext,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        let state = context.lock()?;
        *file_info = state.file_info.clone();
        Ok(())
    }

    fn read_directory(
        &self,
        context: &Self::FileContext,
        _pattern: Option<&U16CStr>,
        marker: DirMarker,
        buffer: &mut [u8],
    ) -> winfsp::Result<u32> {
        let (path, dir_url, is_dir, handle_info) = {
            let state = context.lock()?;
            (
                state.path.clone(),
                state.url.clone(),
                state.node.is_dir,
                state.file_info.clone(),
            )
        };
        if !is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_A_DIRECTORY));
        }
        let listing = self.client.propfind(&dir_url, 1).map_err(VfsError::Dav)?;
        let mut tree = DavTree::new(self.client.base_url());
        tree.load(&listing)
            .map_err(|_| FspError::NTSTATUS(ntstatus::STATUS_DATA_ERROR))?;

        let mut rows: Vec<(String, FileInfo)> = Vec::new();
        if path != "/" {
            let mut parent_info = directory_stub_info();
            if let Some((parent, _)) = parent_and_name(&path) {
                if let Ok((parent_node, _)) = self.stat(parent) {
                    parent_info = meta_to_file_info(&parent_node, parent);
                }
            }
            rows.push((".".to_owned(), handle_info));
            rows.push(("..".to_owned(), parent_info));
        }
        for (child_path, node) in tree.children(&path) {
            let Some((_, name)) = parent_and_name(child_path) else {
                continue;
            };
            rows.push((name.to_owned(), meta_to_file_info(node, child_path)));
        }

        let start = match marker.inner() {
            None => 0,
            Some(mark) => match rows
                .iter()
                .position(|(name, _)| name.encode_utf16().eq(mark.iter().copied()))
            {
                Some(index) => index + 1,
                None => return Ok(0),
            },
        };
        let mut cursor = 0u32;
        let mut entry = DirInfo::<255>::new();
        for (name, info) in rows.iter().skip(start) {
            entry.reset();
            *entry.file_info_mut() = info.clone();
            entry.set_name(name.as_str())?;
            if !entry.append_to_buffer(buffer, &mut cursor) {
                return Ok(cursor);
            }
        }
        DirInfo::<255>::finalize_buffer(buffer, &mut cursor);
        Ok(cursor)
    }

    fn read(
        &self,
        context: &Self::FileContext,
        buffer: &mut [u8],
        offset: u64,
    ) -> winfsp::Result<u32> {
        let state = context.lock()?;
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        if buffer.is_empty() {
            return Ok(0);
        }
        if let Some(data) = &state.data {
            if offset >= data.len() as u64 {
                return Err(FspError::NTSTATUS(ntstatus::STATUS_END_OF_FILE));
            }
            let start = offset as usize;
            let take = (data.len() - start).min(buffer.len());
            buffer[..take].copy_from_slice(&data[start..start + take]);
            return Ok(take as u32);
        }
        if offset >= state.file_info.file_size {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_END_OF_FILE));
        }
        let want = usize::try_from((state.file_info.file_size - offset).min(buffer.len() as u64))
            .unwrap_or(buffer.len());
        let bytes = self
            .client
            .get_range(&state.url, offset, want)
            .map_err(VfsError::Dav)?;
        let take = bytes.len().min(buffer.len());
        buffer[..take].copy_from_slice(&bytes[..take]);
        if take == 0 && want > 0 {
            // 服务端声称有长度却返回空内容：不把短读误报为成功 EOF。
            return Err(FspError::NTSTATUS(ntstatus::STATUS_UNEXPECTED_IO_ERROR));
        }
        Ok(take as u32)
    }

    fn write(
        &self,
        context: &Self::FileContext,
        buffer: &[u8],
        offset: u64,
        write_to_eof: bool,
        constrained_io: bool,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<u32> {
        let mut state = context.lock()?;
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        if buffer.is_empty() {
            *file_info = state.file_info.clone();
            return Ok(0);
        }
        self.ensure_mutable_data(&mut state)?;
        // 在副本上应用本次随机写；PUT 失败时丢弃副本，已提交的内存镜像与元数据保持上一次成功状态。
        let current = state.data.as_deref().unwrap_or(&[]);
        let (candidate, transferred) =
            apply_write_to_candidate(current, buffer, offset, write_to_eof, constrained_io)
                .map_err(FspError::NTSTATUS)?;
        if transferred > 0 {
            self.persist_candidate(&mut state, candidate)?;
        }
        *file_info = state.file_info.clone();
        Ok(transferred)
    }

    fn overwrite(
        &self,
        context: &Self::FileContext,
        file_attributes: u32,
        replace_file_attributes: bool,
        allocation_size: u64,
        extra_buffer: Option<&[u8]>,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        if extra_buffer.is_some_and(|buffer| !buffer.is_empty()) {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_SUPPORTED));
        }
        let mut state = context.lock()?;
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        let requested_alloc = align_up_size(allocation_size);
        if allocation_size > MAX_BUFFER_BYTES || requested_alloc > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        let attrs = if replace_file_attributes {
            normalize_file_attributes(file_attributes, false)
        } else {
            normalize_file_attributes(state.file_info.file_attributes | file_attributes, false)
        };
        // Overwrite 将逻辑长度置 0（分配大小只是本卷对齐提示，不预先分配/伪报服务端容量）。
        self.persist_candidate(&mut state, Vec::new())?;
        state.file_info.file_attributes = attrs;
        state.file_info.allocation_size = requested_alloc;
        *file_info = state.file_info.clone();
        Ok(())
    }

    fn set_file_size(
        &self,
        context: &Self::FileContext,
        new_size: u64,
        set_allocation_size: bool,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        let mut state = context.lock()?;
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        // M2：分配大小只是本卷会话内的对齐提示，远端 WebDAV 不持久化 allocation。
        // set_allocation_size=true 时绝不加载/改写 data、不改变 EOF/file_size/时间，也不发送任何 PUT/DELETE/MOVE。
        // WinFsp 规则要求 allocation >= align_up(file_size)；小于该下限的请求按规则钳制，放大或合法缩小仅改提示。
        if set_allocation_size {
            state.file_info.allocation_size =
                new_size.max(align_up_size(state.file_info.file_size));
            *file_info = state.file_info.clone();
            return Ok(());
        }
        if new_size > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        let current = state
            .data
            .as_ref()
            .map(|data| data.len() as u64)
            .unwrap_or(state.file_info.file_size);
        if new_size != current {
            self.ensure_mutable_data(&mut state)?;
            let mut candidate = state.data.as_ref().cloned().unwrap_or_default();
            // 仅真实设置 EOF：truncate 缩短，或向文件尾补零扩展；随后整体 PUT，保持远端与内存一致。
            candidate.resize(new_size as usize, 0);
            self.persist_candidate(&mut state, candidate)?;
        }
        *file_info = state.file_info.clone();
        Ok(())
    }

    fn set_basic_info(
        &self,
        context: &Self::FileContext,
        file_attributes: u32,
        creation_time: u64,
        last_access_time: u64,
        last_write_time: u64,
        change_time: u64,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        let mut state = context.lock()?;
        let is_dir = state.node.is_dir;
        if file_attributes != INVALID_FILE_ATTRIBUTES {
            state.file_info.file_attributes = normalize_file_attributes(file_attributes, is_dir);
        }
        if creation_time != 0 {
            state.file_info.creation_time = creation_time;
        }
        if last_access_time != 0 {
            state.file_info.last_access_time = last_access_time;
        }
        if last_write_time != 0 {
            state.file_info.last_write_time = last_write_time;
        }
        if change_time != 0 {
            state.file_info.change_time = change_time;
        }
        // 说明：这是句柄/会话内的元数据更新；WebDAV 无标准可移植的 setlastmodified，不发送 PROPPATCH，也不声称重开后可保留。
        *file_info = state.file_info.clone();
        Ok(())
    }

    fn set_delete(
        &self,
        context: &Self::FileContext,
        _file_name: &U16CStr,
        delete_file: bool,
    ) -> winfsp::Result<()> {
        let mut state = context.lock()?;
        if delete_file && state.node.is_dir {
            // 在可返回错误的阶段预先检查空目录；真正 DELETE 仍按 WinFsp 规定留到 Cleanup。
            let listing = self.client.propfind(&state.url, 1).map_err(VfsError::Dav)?;
            let mut tree = DavTree::new(self.client.base_url());
            tree.load(&listing)
                .map_err(|_| FspError::NTSTATUS(ntstatus::STATUS_DATA_ERROR))?;
            if !tree.children(&state.path).is_empty() {
                return Err(FspError::NTSTATUS(ntstatus::STATUS_DIRECTORY_NOT_EMPTY));
            }
        }
        state.delete_pending = delete_file;
        Ok(())
    }

    fn rename(
        &self,
        context: &Self::FileContext,
        file_name: &U16CStr,
        new_file_name: &U16CStr,
        replace_if_exists: bool,
    ) -> winfsp::Result<()> {
        let _ = virtual_path_from_wide(file_name.as_slice())?;
        let new_path = virtual_path_from_wide(new_file_name.as_slice())?;
        if new_path == "/" {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_OBJECT_NAME_INVALID));
        }
        let mut state = context.lock()?;
        if state.path == new_path {
            return Ok(());
        }
        let new_url = remote_url(self.client.base_url(), &new_path, state.node.is_dir)
            .map_err(|_| VfsError::InvalidPath)?;
        self.client
            .move_to_ex(&state.url, &new_url, replace_if_exists)
            .map_err(VfsError::Dav)?;
        state.path = new_path.clone();
        state.url = new_url;
        state.node.name = new_path.rsplit('/').next().unwrap_or("").to_owned();
        state.node.href.clear();
        let mut index = fnv1a64(state.path.as_bytes());
        if index == 0 {
            index = 1;
        }
        state.file_info.index_number = index;
        state.file_info.change_time = now_filetime();
        Ok(())
    }

    fn get_volume_info(&self, out_volume_info: &mut VolumeInfo) -> winfsp::Result<()> {
        let report = self.capacity_report()?;
        out_volume_info.set_volume_label("WinWebDAV");
        match report {
            CapacityReport::Known {
                total_bytes,
                free_bytes,
                ..
            } => {
                out_volume_info.total_size = total_bytes;
                out_volume_info.free_size = free_bytes;
            }
            CapacityReport::Unknown { .. } => {
                // WinFsp 的 VolumeInfo 没有“未知”布尔位。2A 约定以 0/0 作为不可用哨兵；
                // 绝不读取本地盘或填入猜测容量。真实状态由 capacity_report()/上层文案给出。
                out_volume_info.total_size = 0;
                out_volume_info.free_size = 0;
            }
        }
        Ok(())
    }
}
pub fn create_host(client: Arc<DavClient>) -> Result<FileSystemHost<WebDavFs>, u32> {
    let mut volume = VolumeParams::new();
    volume
        .filesystem_name("WinWebDAV")
        .case_sensitive_search(true)
        .case_preserved_names(true)
        .unicode_on_disk(true)
        .read_only_volume(false)
        .persistent_acls(false)
        .reparse_points(false)
        .named_streams(false)
        .extended_attributes(false)
        .sector_size(4096)
        .sectors_per_allocation_unit(1);
    FileSystemHost::new(volume, WebDavFs::new(client)).map_err(|e| e.code().0 as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dav::{CapacityUnknownReason, DavListing};
    use ntstatus::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn wide_paths_are_strict_and_unicode_safe() {
        assert_eq!(virtual_path_from_wide(&wide("\\")).unwrap(), "/");
        assert_eq!(virtual_path_from_wide(&[]).unwrap(), "/");
        assert_eq!(
            virtual_path_from_wide(&wide("\\Docs\\a b.txt")).unwrap(),
            "/Docs/a b.txt"
        );
        assert_eq!(
            virtual_path_from_wide(&wide("\\中文目录\\文件.txt")).unwrap(),
            "/中文目录/文件.txt"
        );
        for bad in [
            "Docs\\a",
            "\\\\server\\share",
            "\\Docs\\",
            "\\Docs\\\\a",
            "\\Docs\\..\\secret",
            "\\a\\.\\b",
            "\\a/b",
            "\\a\0b",
        ] {
            assert!(
                virtual_path_from_wide(&wide(bad)).is_err(),
                "应拒绝 {bad:?}"
            );
        }
        assert!(matches!(
            virtual_path_from_wide(&[0xD800]),
            Err(VfsError::InvalidPath)
        ));
        assert!(virtual_path_from_wide(&wide("\\父\\..\\escape")).is_err());
    }

    #[test]
    fn virtual_paths_encode_to_same_origin_urls() {
        let base = Url::parse("https://dav.example.com:8443/webdav/").unwrap();
        assert_eq!(
            remote_url(&base, "/", true).unwrap().as_str(),
            "https://dav.example.com:8443/webdav/"
        );
        assert_eq!(
            remote_url(&base, "/Docs/a b#c?.txt", false)
                .unwrap()
                .as_str(),
            "https://dav.example.com:8443/webdav/Docs/a%20b%23c%3F.txt"
        );
        assert_eq!(
            remote_url(&base, "/Docs", true).unwrap().as_str(),
            "https://dav.example.com:8443/webdav/Docs/"
        );
        assert_eq!(
            remote_url(&base, "/中文/100%.bin", false).unwrap().as_str(),
            "https://dav.example.com:8443/webdav/%E4%B8%AD%E6%96%87/100%25.bin"
        );
        for bad in [
            "Docs/a",
            "//etc",
            "/../secret",
            "/Docs/../secret",
            "/Docs/./a",
            "/a\\b",
            "/a\0b",
            "/a//b",
            "/a/",
        ] {
            assert!(remote_url(&base, bad, false).is_err(), "应拒绝 {bad:?}");
        }
        assert!(remote_url(&Url::parse("ftp://dav.example.com/x/").unwrap(), "/", false).is_err());
        assert!(remote_url(
            &Url::parse("https://dav.example.com/webdav").unwrap(),
            "/a",
            false
        )
        .is_err());
        // 即使基地址带查询参数，解析后的子资源 URL 也不继承，避免把令牌/查询串带到错误资源。
        let with_query = Url::parse("https://dav.example.com/webdav/?x=1").unwrap();
        assert_eq!(
            remote_url(&with_query, "/a", false).unwrap().as_str(),
            "https://dav.example.com/webdav/a"
        );
    }

    #[test]
    fn parent_and_name_handles_root_and_nested() {
        assert_eq!(parent_and_name("/"), None);
        assert_eq!(parent_and_name("/a"), Some(("/", "a")));
        assert_eq!(parent_and_name("/Docs/a b.txt"), Some(("/Docs", "a b.txt")));
        assert_eq!(parent_and_name("relative/a"), None);
        assert_eq!(parent_and_name("/trailing/"), None);
    }

    #[test]
    fn http_dates_convert_to_filetime_and_reject_bad_values() {
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            filetime_from_http_date("Thu, 01 Jan 1970 00:00:00 GMT"),
            116_444_736_000_000_000
        );
        assert_eq!(
            filetime_from_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            (784_111_777_i64 + 11_644_473_600) as u64 * 10_000_000
        );
        assert!(parse_http_date("Thu, 29 Feb 2024 23:59:59 GMT").is_some());
        assert!(parse_http_date("Wed, 29 Feb 2023 00:00:00 GMT").is_none());
        for bad in [
            "",
            "not-a-date",
            "Sun, 06 Nov 1994 08:49:37 UTC",
            "Sun, 32 Nov 1994 08:49:37 GMT",
            "Sun, 06 Foo 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 24:00:00 GMT",
            "Sun, 06 Nov 1994 8:49:37 GMT",
        ] {
            assert_eq!(parse_http_date(bad), None, "应拒绝 {bad:?}");
        }
        assert_eq!(filetime_from_http_date(""), 0);
    }

    #[test]
    fn metadata_maps_attributes_sizes_and_times_without_faking_quota() {
        let modified = "Sun, 06 Nov 1994 08:49:37 GMT".to_owned();
        let file = VirtualNode {
            name: "a.bin".into(),
            is_dir: false,
            len: 5000,
            modified: modified.clone(),
            href: "/dav/a.bin".into(),
        };
        let fi = meta_to_file_info(&file, "/a.bin");
        assert_eq!(fi.file_attributes, FILE_ATTRIBUTE_NORMAL);
        assert_eq!(fi.file_size, 5000);
        assert_eq!(fi.allocation_size, 8192);
        assert_eq!(fi.last_write_time, filetime_from_http_date(&modified));
        assert_eq!(fi.creation_time, fi.last_write_time);
        assert_eq!(fi.last_access_time, fi.last_write_time);
        assert_eq!(fi.change_time, fi.last_write_time);
        assert_ne!(fi.index_number, 0);
        assert_eq!(
            fi.index_number,
            meta_to_file_info(&file, "/a.bin").index_number
        );
        assert_ne!(
            fi.index_number,
            meta_to_file_info(&file, "/b.bin").index_number
        );
        assert_eq!(fi.hard_links, 0);
        assert_eq!(fi.ea_size, 0);

        let empty = meta_to_file_info(
            &VirtualNode {
                len: 0,
                ..file.clone()
            },
            "/empty",
        );
        assert_eq!((empty.file_size, empty.allocation_size), (0, 0));
        let dir = meta_to_file_info(
            &VirtualNode {
                name: "Docs".into(),
                is_dir: true,
                len: 0,
                modified: String::new(),
                href: "/dav/Docs/".into(),
            },
            "/Docs",
        );
        assert_eq!(dir.file_attributes, FILE_ATTRIBUTE_DIRECTORY);
        assert_eq!((dir.file_size, dir.allocation_size), (0, 0));
        assert_eq!(dir.last_write_time, 0);
        // 4097 字节上取整到 8192；未知元数据保持 0，不借用当前时间或本地盘数字。
        assert_eq!(
            meta_to_file_info(&VirtualNode { len: 4097, ..file }, "/x").allocation_size,
            8192
        );
    }

    #[test]
    fn dav_errors_map_to_stable_ntstatus_without_panicking() {
        use ntstatus::*;
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(401)),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(403)),
            STATUS_ACCESS_DENIED
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(404)),
            STATUS_OBJECT_NAME_NOT_FOUND
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(405)),
            STATUS_NOT_SUPPORTED
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(408)),
            STATUS_IO_TIMEOUT
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(409)),
            STATUS_OBJECT_PATH_NOT_FOUND
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(412)),
            STATUS_OBJECT_NAME_COLLISION
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(416)),
            STATUS_END_OF_FILE
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(423)),
            STATUS_FILE_LOCK_CONFLICT
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(429)),
            STATUS_INSUFFICIENT_RESOURCES
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(507)),
            STATUS_DISK_FULL
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(503)),
            STATUS_UNEXPECTED_IO_ERROR
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Status(418)),
            STATUS_UNSUCCESSFUL
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::TooLarge),
            STATUS_INSUFFICIENT_RESOURCES
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Protocol("bad range".into())),
            STATUS_UNEXPECTED_IO_ERROR
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Io("timeout".into())),
            STATUS_UNEXPECTED_IO_ERROR
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Xml("bad".into())),
            STATUS_DATA_ERROR
        );
        assert_eq!(
            dav_error_to_ntstatus(&DavError::Url("bad".into())),
            STATUS_OBJECT_NAME_INVALID
        );
        assert_eq!(VfsError::NotFound.ntstatus(), STATUS_OBJECT_NAME_NOT_FOUND);
        assert_eq!(VfsError::InvalidPath.ntstatus(), STATUS_OBJECT_NAME_INVALID);
        assert_eq!(VfsError::NotADirectory.ntstatus(), STATUS_NOT_A_DIRECTORY);
        assert_eq!(VfsError::IsDirectory.ntstatus(), STATUS_FILE_IS_A_DIRECTORY);
        assert_eq!(VfsError::TooLarge.ntstatus(), STATUS_INSUFFICIENT_RESOURCES);
        assert_eq!(
            format!("{}", VfsError::TooLarge),
            "resource_exceeds_local_buffer_limit"
        );
        assert_eq!(VfsError::InvalidResponse.ntstatus(), STATUS_DATA_ERROR);
        let fmt = format!("{}", VfsError::Dav(DavError::Status(404)));
        assert_eq!(fmt, "webdav_error");
        assert!(!fmt.contains("404"));
    }

    #[test]
    fn capacity_unknown_sentinel_is_never_presented_as_real() {
        let report = CapacityReport::from_listing(&DavListing::default());
        assert_eq!(
            report,
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }
        );
        assert_eq!(report.display_text(), "容量未知（服务端未提供配额）");
    }

    #[test]
    fn random_write_sparse_gap_write_to_eof_and_constrained_io() {
        // 原地覆盖
        let (candidate, n) = apply_write_to_candidate(b"abcdef", b"XYZ", 2, false, false).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"abXYZf".as_slice(), 3));
        // 越过 EOF 写入：中间间隙补零，逻辑长度到写入末尾
        let (candidate, n) = apply_write_to_candidate(b"ab", b"QQ", 4, false, false).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"ab\0\0QQ".as_slice(), 2));
        // WriteToEndOfFile 忽略传入偏移（WinFsp 用 -1 表示），只追加到当前 EOF
        let (candidate, n) =
            apply_write_to_candidate(b"head", b"tail", u64::MAX, true, false).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"headtail".as_slice(), 4));
        // 空写不改数据也不扩展
        let (candidate, n) = apply_write_to_candidate(b"same", b"", 99, false, false).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"same".as_slice(), 0));
    }

    #[test]
    fn constrained_write_never_extends_or_writes_past_eof() {
        let (candidate, n) = apply_write_to_candidate(b"abcdef", b"WXYZ", 4, false, true).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"abcdWX".as_slice(), 2));
        let (candidate, n) = apply_write_to_candidate(b"abc", b"data", 3, false, true).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"abc".as_slice(), 0));
        let (candidate, n) = apply_write_to_candidate(b"abc", b"data", 99, false, true).unwrap();
        assert_eq!((candidate.as_slice(), n), (b"abc".as_slice(), 0));
        let (candidate, n) = apply_write_to_candidate(b"", b"data", 0, false, true).unwrap();
        assert!(candidate.is_empty());
        assert_eq!(n, 0);
    }

    #[test]
    fn unbounded_or_overflowing_write_is_rejected_before_allocation() {
        let (_, n) = apply_write_to_candidate(b"a", b"b", 0, false, false).unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            apply_write_to_candidate(b"", b"x", MAX_BUFFER_BYTES, false, false).unwrap_err(),
            STATUS_INSUFFICIENT_RESOURCES
        );
        assert_eq!(
            apply_write_to_candidate(b"", b"x", u64::MAX, false, false).unwrap_err(),
            STATUS_INVALID_PARAMETER
        );
        // write_to_eof 按规范忽略传入偏移：对空文件即使偏移很大也只追加 1 字节。
        let (appended, n) =
            apply_write_to_candidate(b"", b"x", MAX_BUFFER_BYTES + 1, true, false).unwrap();
        assert_eq!((appended.as_slice(), n), (b"x".as_slice(), 1));
        // 输入切片不被修改（候选在副本上生成）
        let original = b"keep".to_vec();
        let _ = apply_write_to_candidate(&original, b"CHANGE", 0, false, false).unwrap();
        assert_eq!(original, b"keep");
    }

    #[test]
    fn attributes_and_allocation_rounding_are_explicit() {
        assert_eq!(
            normalize_file_attributes(INVALID_FILE_ATTRIBUTES, false),
            FILE_ATTRIBUTE_ARCHIVE
        );
        assert_eq!(
            normalize_file_attributes(FILE_ATTRIBUTE_NORMAL, false),
            FILE_ATTRIBUTE_NORMAL
        );
        assert_eq!(
            normalize_file_attributes(FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_HIDDEN, false),
            FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_HIDDEN
        );
        assert_eq!(
            normalize_file_attributes(FILE_ATTRIBUTE_DIRECTORY, false),
            FILE_ATTRIBUTE_ARCHIVE,
            "普通文件请求中的目录位被剥离"
        );
        assert_eq!(normalize_file_attributes(0, true), FILE_ATTRIBUTE_DIRECTORY);
        assert_eq!(
            normalize_file_attributes(FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_HIDDEN, true),
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_HIDDEN
        );
        assert_eq!(
            normalize_file_attributes(FILE_ATTRIBUTE_NORMAL, true),
            FILE_ATTRIBUTE_DIRECTORY,
            "目录永远保留 DIRECTORY 位"
        );
        assert_eq!(align_up_size(0), 0);
        assert_eq!(align_up_size(1), 4096);
        assert_eq!(align_up_size(4096), 4096);
        assert_eq!(align_up_size(4097), 8192);
        assert!(now_filetime() > 116_444_736_000_000_000);
        assert_eq!(MAX_BUFFER_BYTES, 32 * 1024 * 1024);
    }

    /// M2 回归：allocation-only（放大、合法缩小、缩到低于 EOF）绝不加载/截断/改写数据、不改变 EOF/时间/属性。
    /// 使用不可达回环地址作为“远端”：一旦错误实现尝试 PUT/GET，会立即失败而不是静默通过。
    #[test]
    fn allocation_only_resize_never_changes_eof_bytes_or_persists() {
        let client = Arc::new(
            DavClient::new("https://127.0.0.1:1/dav/", "synthetic-user", "synthetic-pw").unwrap(),
        );
        let fs = WebDavFs::new(client);
        let url = Url::parse("https://127.0.0.1:1/dav/case.bin").unwrap();
        let original: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let node = VirtualNode {
            name: "case.bin".into(),
            is_dir: false,
            len: original.len() as u64,
            modified: "Sun, 06 Nov 1994 08:49:37 GMT".into(),
            href: "/dav/case.bin".into(),
        };
        let mut info = meta_to_file_info(&node, "/case.bin");
        info.allocation_size = 16384;
        let original_time = info.last_write_time;
        let original_attrs = info.file_attributes;
        let handle = VdiskHandle {
            state: Mutex::new(HandleState {
                path: "/case.bin".into(),
                node,
                url,
                file_info: info,
                data: Some(original.clone()),
                delete_pending: false,
                deleted: false,
            }),
        };

        // 缩小分配：从 16384 请求 4096；因 EOF=5000 的 4KiB 对齐下限为 8192，提示缩到 8192，但数据完全不变。
        let mut out = FileInfo::default();
        fs.set_file_size(&handle, 4096, true, &mut out).unwrap();
        assert_eq!((out.file_size, out.allocation_size), (5000, 8192));
        assert_eq!(
            (out.last_write_time, out.change_time),
            (original_time, original_time)
        );
        assert_eq!(out.file_attributes, original_attrs);
        {
            let state = handle.state.lock().unwrap();
            assert_eq!(
                state.data.as_deref(),
                Some(original.as_slice()),
                "缩小分配提示不得截断尾部"
            );
            assert_eq!(state.node.len, 5000);
            assert_eq!(state.file_info.file_size, 5000);
            assert_eq!(state.file_info.allocation_size, 8192);
        }
        // 放大分配：仅提示变大，EOF/内容保持不变。
        fs.set_file_size(&handle, 32768, true, &mut out).unwrap();
        assert_eq!((out.file_size, out.allocation_size), (5000, 32768));
        {
            let state = handle.state.lock().unwrap();
            assert_eq!(state.data.as_deref(), Some(original.as_slice()));
            assert_eq!(state.node.len, 5000);
            assert_eq!(state.file_info.file_size, 5000);
        }
        // 再次合法缩小：32768 -> 12288，仍 >= align_up(EOF)，内容仍完整。
        fs.set_file_size(&handle, 12288, true, &mut out).unwrap();
        assert_eq!((out.file_size, out.allocation_size), (5000, 12288));
        {
            let state = handle.state.lock().unwrap();
            assert_eq!(state.data.as_deref(), Some(original.as_slice()));
            assert_eq!(state.node.len, 5000);
        }

        // 只读按需句柄（data=None）：allocation-only 连旧内容都不应加载，更不应发 GET/PUT。
        let mut lazy_info = meta_to_file_info(
            &VirtualNode {
                name: "lazy.bin".into(),
                is_dir: false,
                len: 5000,
                modified: String::new(),
                href: "/dav/lazy.bin".into(),
            },
            "/lazy.bin",
        );
        lazy_info.allocation_size = 8192;
        let lazy = VdiskHandle {
            state: Mutex::new(HandleState {
                path: "/lazy.bin".into(),
                node: VirtualNode {
                    name: "lazy.bin".into(),
                    is_dir: false,
                    len: 5000,
                    modified: String::new(),
                    href: "/dav/lazy.bin".into(),
                },
                url: Url::parse("https://127.0.0.1:1/dav/lazy.bin").unwrap(),
                file_info: lazy_info,
                data: None,
                delete_pending: false,
                deleted: false,
            }),
        };
        fs.set_file_size(&lazy, 65536, true, &mut out).unwrap();
        assert_eq!((out.file_size, out.allocation_size), (5000, 65536));
        {
            let state = lazy.state.lock().unwrap();
            assert!(
                state.data.is_none(),
                "allocation-only 不得为分配提示加载整个远端文件"
            );
            assert_eq!(state.file_info.file_size, 5000);
            assert_eq!(state.node.len, 5000);
        }
        fs.set_file_size(&lazy, 1, true, &mut out).unwrap();
        assert_eq!(
            (out.file_size, out.allocation_size),
            (5000, 8192),
            "低于 EOF 的分配请求钳制到对齐后的 EOF"
        );
        assert!(lazy.state.lock().unwrap().data.is_none());
    }
}
