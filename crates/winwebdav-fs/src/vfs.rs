//! WinFsp 虚拟磁盘：把 WebDAV 元数据/内容经 FileSystemContext 暴露为盘符。
//! 写策略：未修改的只读句柄按 Range 访问远端；小文件（不超过 STAGING_THRESHOLD_BYTES）沿用句柄私有内存镜像，
//! 每次 write/truncate 同步整文件 PUT，仅成功后提交内存状态。超过阈值的写入改用磁盘暂存：写入只落本地临时文件，
//! 定长文件在最后一块覆盖写入时（或显式 Flush）流式 PUT 一次，Cleanup 兜底提交尚未上传的暂存内容；
//! 这样大文件上传的远端流量与服务端存储次数不再随分块次数平方放大，也不受单文件内存上限约束。
//! 容量仅来自同一成功 PROPFIND 的真实配额。
//! 目录元数据在进程内短期缓存：一次成功的 Depth:1 PROPFIND 同时服务 open/stat/read_directory/get_volume_info，
//! 避免资源管理器打开盘符或读取子项属性时对同一目录反复发起网络请求；本地写入/删除/重命名后立即失效相关缓存。
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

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
/// 纯内存候选写 helper 与旧单次 PUT 快速路径的单镜像上限；句柄写入超过 `STAGING_THRESHOLD_BYTES` 后改用磁盘暂存，
/// 不再受该值约束。超过该上限的纯内存候选仍返回 STATUS_INSUFFICIENT_RESOURCES。
pub const MAX_BUFFER_BYTES: u64 = 32 * 1024 * 1024;
/// 句柄写缓冲超过该值时从内存镜像切换为本地临时文件暂存（1 MiB）。
/// 小文件保留逐次同步 PUT 的原有错误语义；较大的普通文件只写本地暂存并在完成时流式上传一次。
const STAGING_THRESHOLD_BYTES: u64 = 1024 * 1024;
/// 单个句柄暂存文件的逻辑大小上限（1 TiB），超过时返回 STATUS_INSUFFICIENT_RESOURCES，防止异常长度拖垮本地磁盘。
pub const MAX_STAGED_FILE_BYTES: u64 = 1 << 40;
/// 服务端未提供有效配额时，仅向 WinFsp/Windows 卷信息报告的兼容空间（1 PiB）。
/// 资源管理器在复制/上传前用卷可用空间做预检，0 会被误判为磁盘已满而拒绝写入；
/// 该值只是让系统复制流程放行的客户端兼容上限，不是网盘容量。
/// `CapacityReport` 保持 `Unknown`，GUI、CLI 与托盘不会展示这个数字。
pub const UNKNOWN_QUOTA_COMPAT_SPACE_BYTES: u64 = 1 << 50;
const FILETIME_UNIX_EPOCH: i128 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i128 = 10_000_000;
/// 目录元数据缓存的有效期。新打开的目录句柄在首次枚举时仍会按句柄打开时间重新校验，
/// 因此资源管理器刷新目录不依赖这段有效期；它只用于合并短时间内的属性/卷信息查询。
const METADATA_CACHE_TTL: Duration = Duration::from_secs(30);
/// 目录句柄首次枚举时接受“同一轮打开流程刚刷新过”的缓存宽限，避免卷信息与目录枚举之间重复请求。
const DIRECTORY_REVALIDATE_GRACE: Duration = Duration::from_millis(1_000);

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

/// 本地临时暂存文件：承载超过内存阈值的上传内容。Drop 时先关闭句柄再删除文件，句柄关闭即回收，不跨会话保留。
struct StagedFile {
    file: Option<File>,
    path: PathBuf,
}
impl StagedFile {
    fn create() -> io::Result<Self> {
        static NEXT_STAGED_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir();
        for _ in 0..128 {
            let id = NEXT_STAGED_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = dir.join(format!(
                "winwebdav-upload-{}-{nanos:x}-{id}.part",
                std::process::id()
            ));
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => {
                    return Ok(Self {
                        file: Some(file),
                        path,
                    })
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "无法创建唯一的上传暂存文件",
        ))
    }

    fn handle(&mut self) -> io::Result<&mut File> {
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("上传暂存文件已关闭"))
    }

    fn write_at(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        let file = self.handle()?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        let file = self.handle()?;
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(buffer)
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        self.handle()?.set_len(len)
    }

    /// 打开独立的只读句柄供流式 PUT 读取，不复用可能带写偏移的句柄。
    fn new_reader(&self) -> io::Result<File> {
        File::open(&self.path)
    }
}
impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            drop(file);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 暂存文件 I/O 错误转为 NTSTATUS：本地临时盘满报告真实空间不足，其余为 I/O 错误。
fn stage_error_status(error: &io::Error) -> i32 {
    match error.raw_os_error() {
        Some(39 | 112) => ntstatus::STATUS_DISK_FULL,
        Some(1450) => ntstatus::STATUS_INSUFFICIENT_RESOURCES,
        _ => ntstatus::STATUS_UNEXPECTED_IO_ERROR,
    }
}

fn stage_fsp_error(error: io::Error) -> FspError {
    FspError::NTSTATUS(stage_error_status(&error))
}

/// 句柄私有缓冲状态。小文件使用内存镜像并逐次同步 PUT；大文件改用 `stage` 指向的本地临时文件，
/// 写完/Flush/Cleanup 时流式上传。`data` 与 `stage` 互斥，只读未修改句柄两者都为空并按 Range 访问远端。
pub struct HandleState {
    pub path: String,
    pub node: VirtualNode,
    pub url: Url,
    pub file_info: FileInfo,
    /// Some 表示该句柄在内存中拥有完整逻辑内容；与 `stage` 互斥。只读句柄为 None。
    pub data: Option<Vec<u8>>,
    pub delete_pending: bool,
    pub deleted: bool,
    /// 句柄打开（或新建）开始时刻；目录首次枚举据此判断缓存是否早于本次打开、需要重新校验。
    pub opened_at: Instant,
    /// 大文件本地暂存；Some 时权威内容在临时文件而非内存，close 时随句柄释放并删除临时文件。
    stage: Option<StagedFile>,
    /// 暂存内容是否有尚未成功 PUT 到远端的修改。
    stage_dirty: bool,
    /// set_file_size 已明确固定目标长度时为 true：写入覆盖到目标末尾后立即上传并在该写回调返回错误。
    stage_len_fixed: bool,
    /// 从偏移 0 起连续已写入的前缀长度；用于判定定长文件是否已全部写入（乱序/稀疏时由 Cleanup 兜底上传）。
    stage_covered_prefix: u64,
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

/// 某个虚拟目录一次成功 Depth:1 PROPFIND 解析后的快照（自身 + 直接子项 + 根配额）。
struct CachedDirectory {
    tree: DavTree,
    capacity: CapacityReport,
    fetched_at: Instant,
}

/// 目录元数据缓存状态。generation 在每次本地变更/失效时递增，用于丢弃跨越变更的在途响应。
struct MetadataCache {
    dirs: HashMap<String, Arc<CachedDirectory>>,
    loading: HashSet<String>,
    generation: u64,
    ttl: Duration,
}

/// 在途探测的清理守卫：即使等待网络的线程 panic，也要移除 loading 标记并唤醒同目录等待者，
/// 不能让该目录永久停在“加载中”。
struct LoadingGuard<'a> {
    fs: &'a WebDavFs,
    dir: &'a str,
}

impl Drop for LoadingGuard<'_> {
    fn drop(&mut self) {
        let mut cache = self
            .fs
            .metadata
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.loading.remove(self.dir);
        self.fs.metadata_changed.notify_all();
    }
}

/// WebDAV -> WinFsp 文件系统上下文。DavClient 线程安全；各句柄用独立互斥锁串行化自身写操作。
/// 目录元数据由 metadata 缓存合并同一目录的并发查询（同目录 single-flight，不同目录可并行）。
pub struct WebDavFs {
    client: Arc<DavClient>,
    last_cleanup_error: Mutex<Option<i32>>,
    metadata: Mutex<MetadataCache>,
    metadata_changed: Condvar,
}

impl WebDavFs {
    pub fn new(client: Arc<DavClient>) -> Self {
        Self::with_metadata_ttl(client, METADATA_CACHE_TTL)
    }

    fn with_metadata_ttl(client: Arc<DavClient>, ttl: Duration) -> Self {
        Self {
            client,
            last_cleanup_error: Mutex::new(None),
            metadata: Mutex::new(MetadataCache {
                dirs: HashMap::new(),
                loading: HashSet::new(),
                generation: 0,
                ttl,
            }),
            metadata_changed: Condvar::new(),
        }
    }

    /// 对指定虚拟目录返回缓存快照：未过期且满足 revalidate_before（若给出）直接复用；
    /// 否则请求远端，同目录并发调用等待首个请求完成，不重复发 PROPFIND。
    fn directory_snapshot(
        &self,
        dir: &str,
        revalidate_before: Option<Instant>,
    ) -> Result<Arc<CachedDirectory>, VfsError> {
        if !valid_virtual_path(dir) {
            return Err(VfsError::InvalidPath);
        }
        loop {
            let mut cache = self
                .metadata
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = cache.dirs.get(dir) {
                let fresh = Instant::now().saturating_duration_since(entry.fetched_at) < cache.ttl;
                let recent_enough =
                    revalidate_before.is_none_or(|threshold| entry.fetched_at >= threshold);
                if fresh && recent_enough {
                    return Ok(Arc::clone(entry));
                }
            }
            if cache.loading.contains(dir) {
                // 同目录已有在途请求：等待其完成（成功或失败）后重新检查缓存/接手请求。
                let _unused = self
                    .metadata_changed
                    .wait(cache)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                continue;
            }
            let generation = cache.generation;
            cache.loading.insert(dir.to_owned());
            drop(cache);

            // 守卫最后释放（在下方 cache 之后）：正常路径重复移除/通知是无害的，panic 路径负责解锁等待者。
            let _loading = LoadingGuard { fs: self, dir };
            let result = self.fetch_directory(dir);

            let mut cache = self
                .metadata
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.loading.remove(dir);
            let outcome = match result {
                Ok(entry) => {
                    let entry = Arc::new(entry);
                    // 仅当请求期间没有本地变更使缓存失效时才写入，避免把变更前的旧响应重新缓存。
                    if cache.generation == generation {
                        cache.dirs.insert(dir.to_owned(), Arc::clone(&entry));
                    }
                    Ok(entry)
                }
                Err(error) => Err(error),
            };
            self.metadata_changed.notify_all();
            return outcome;
        }
    }

    /// 真正发起一次 Depth:1 PROPFIND 并解析为目录快照；不触碰缓存锁，失败不写入缓存。
    fn fetch_directory(&self, dir: &str) -> Result<CachedDirectory, VfsError> {
        let base = self.client.base_url();
        let url = remote_url(base, dir, true).map_err(|_| VfsError::InvalidPath)?;
        let listing = self.client.propfind(&url, 1).map_err(VfsError::Dav)?;
        let mut tree = DavTree::new(base);
        tree.load(&listing).map_err(|_| VfsError::InvalidResponse)?;
        let capacity = CapacityReport::from_listing(&listing);
        Ok(CachedDirectory {
            tree,
            capacity,
            fetched_at: Instant::now(),
        })
    }

    /// 本地变更成功后使相关目录失效并递增 generation；remove_subtree 同时清掉被删除/重建路径下的缓存。
    fn invalidate_after_change(&self, changed_path: &str, remove_subtree: bool) {
        let mut roots: Vec<String> = vec!["/".to_owned()];
        if let Some((parent, _)) = parent_and_name(changed_path) {
            roots.push(parent.to_owned());
        }
        if remove_subtree && changed_path != "/" {
            roots.push(changed_path.to_owned());
        }
        let mut cache = self
            .metadata
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.generation = cache.generation.wrapping_add(1);
        for root in &roots {
            cache.dirs.remove(root);
            if remove_subtree && root != "/" {
                let prefix = format!("{root}/");
                cache.dirs.retain(|key, _| !key.starts_with(&prefix));
            }
        }
    }

    /// 重命名可能移动整棵子树，直接清空全部目录元数据缓存。
    fn invalidate_all_metadata(&self) {
        let mut cache = self
            .metadata
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cache.generation = cache.generation.wrapping_add(1);
        cache.dirs.clear();
    }

    pub fn capacity_report(&self) -> Result<CapacityReport, VfsError> {
        let snapshot = self.directory_snapshot("/", None)?;
        Ok(snapshot.capacity)
    }

    /// 最近一次 Cleanup 删除失败的 NTSTATUS（Windows Cleanup 无法返回错误，保留供诊断/测试读取）。
    pub fn take_last_cleanup_error(&self) -> Option<i32> {
        self.last_cleanup_error
            .lock()
            .ok()
            .and_then(|mut last| last.take())
    }

    fn record_cleanup_error(&self, error: &VfsError) {
        self.record_cleanup_status(error.ntstatus());
    }

    fn record_cleanup_status(&self, status: i32) {
        if let Ok(mut last) = self.last_cleanup_error.lock() {
            *last = Some(status);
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
        let snapshot = self.directory_snapshot(parent, None)?;
        let node = snapshot.tree.get(path).cloned().ok_or(VfsError::NotFound)?;
        let url = remote_url(base, path, node.is_dir).map_err(|_| VfsError::InvalidPath)?;
        Ok((node, url))
    }

    fn new_handle(path: String, node: VirtualNode, url: Url, opened_at: Instant) -> VdiskHandle {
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
                opened_at,
                stage: None,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
            }),
        }
    }

    /// 小文件写前把远端现有内容完整加载到该句柄的内存镜像（有界）；失败时保持 data=None，不产生半成品。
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

    /// 准备本地暂存后端：已有内存镜像则写入临时文件；未修改的远端大文件则流式下载完整旧内容到临时文件。
    /// 任一步失败都保持原 data/元数据不变，不把半成品提交到句柄状态。
    fn stage_from_current(&self, state: &mut HandleState) -> winfsp::Result<()> {
        if state.stage.is_some() {
            return Ok(());
        }
        if state.node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        let mut stage =
            StagedFile::create().map_err(|error| FspError::NTSTATUS(stage_error_status(&error)))?;
        let previous_len = state.file_info.file_size;
        let loaded = if let Some(data) = state.data.as_deref() {
            if !data.is_empty() {
                stage
                    .write_at(0, data)
                    .map_err(|error| FspError::NTSTATUS(stage_error_status(&error)))?;
            }
            data.len() as u64
        } else if previous_len > 0 {
            if previous_len > MAX_STAGED_FILE_BYTES {
                return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
            }
            let copied = self
                .client
                .get_to_writer(
                    &state.url,
                    stage.handle().map_err(stage_fsp_error)?,
                    MAX_STAGED_FILE_BYTES,
                )
                .map_err(|error| FspError::NTSTATUS(VfsError::Dav(error).ntstatus()))?;
            stage
                .set_len(copied)
                .map_err(|error| FspError::NTSTATUS(stage_error_status(&error)))?;
            copied
        } else {
            0
        };
        state.stage = Some(stage);
        state.data = None;
        state.stage_dirty = false;
        state.stage_len_fixed = false;
        state.stage_covered_prefix = 0;
        state.node.len = loaded;
        state.file_info.file_size = loaded;
        if loaded != previous_len {
            state.file_info.allocation_size = align_up_size(loaded);
        }
        Ok(())
    }

    /// 把暂存内容流式 PUT 一次到远端；成功后仅清除 dirty 标志并更新元数据，失败保留暂存与 dirty 供重试。
    fn finalize_staged(&self, state: &mut HandleState) -> std::result::Result<(), i32> {
        if !state.stage_dirty {
            return Ok(());
        }
        let len = state.file_info.file_size;
        let reader = {
            let stage = state
                .stage
                .as_ref()
                .ok_or(ntstatus::STATUS_INTERNAL_ERROR)?;
            stage
                .new_reader()
                .map_err(|error| stage_error_status(&error))?
        };
        self.client
            .put_reader(&state.url, reader, len)
            .map_err(|error| VfsError::Dav(error).ntstatus())?;
        self.invalidate_after_change(&state.path, false);
        let now = now_filetime();
        state.node.len = len;
        state.node.is_dir = false;
        state.file_info.file_size = len;
        state.file_info.allocation_size = align_up_size(len);
        if state.file_info.creation_time == 0 {
            state.file_info.creation_time = now;
        }
        state.file_info.last_write_time = now;
        state.file_info.change_time = now;
        state.stage_dirty = false;
        Ok(())
    }

    /// 对暂存文件应用一次写：只修改本地临时文件并更新句柄元数据，不按分块重复上传整文件。
    fn write_staged(
        &self,
        state: &mut HandleState,
        buffer: &[u8],
        offset: u64,
        write_to_eof: bool,
        constrained_io: bool,
    ) -> winfsp::Result<u32> {
        let current_len = state.file_info.file_size;
        let start = if write_to_eof { current_len } else { offset };
        let mut take = buffer.len();
        if constrained_io {
            if start >= current_len {
                return Ok(0);
            }
            take = usize::try_from((current_len - start).min(buffer.len() as u64))
                .unwrap_or(buffer.len());
        }
        if take == 0 {
            return Ok(0);
        }
        let end = start
            .checked_add(take as u64)
            .ok_or(FspError::NTSTATUS(ntstatus::STATUS_INVALID_PARAMETER))?;
        if end > MAX_STAGED_FILE_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        let new_len = current_len.max(end);
        {
            let stage = state
                .stage
                .as_mut()
                .ok_or(FspError::NTSTATUS(ntstatus::STATUS_INTERNAL_ERROR))?;
            stage
                .write_at(start, &buffer[..take])
                .map_err(|error| FspError::NTSTATUS(stage_error_status(&error)))?;
            stage
                .set_len(new_len)
                .map_err(|error| FspError::NTSTATUS(stage_error_status(&error)))?;
        }
        let now = now_filetime();
        state.node.len = new_len;
        state.file_info.file_size = new_len;
        state.file_info.allocation_size = align_up_size(new_len);
        if state.file_info.creation_time == 0 {
            state.file_info.creation_time = now;
        }
        state.file_info.last_write_time = now;
        state.file_info.change_time = now;
        state.stage_dirty = true;
        if start <= state.stage_covered_prefix {
            state.stage_covered_prefix = state.stage_covered_prefix.max(end);
        }
        state.stage_covered_prefix = state.stage_covered_prefix.min(new_len);
        // 资源管理器先 set_file_size 定长再顺序写入。最后一块补齐到目标长度时立即上传一次，
        // 让 PUT 失败能由本次 Write 返回给调用方；不等待没有返回值的 Cleanup。
        if state.stage_len_fixed && state.stage_covered_prefix == new_len {
            self.finalize_staged(state).map_err(FspError::NTSTATUS)?;
        }
        Ok(take as u32)
    }

    /// 将候选完整内容 PUT 到当前 URL；仅当 2xx 成功才把候选内容、大小和写入时间提交到句柄状态。
    fn persist_candidate(&self, state: &mut HandleState, candidate: Vec<u8>) -> winfsp::Result<()> {
        if candidate.len() as u64 > MAX_BUFFER_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        self.client
            .put(&state.url, &candidate)
            .map_err(VfsError::Dav)?;
        // 远端内容/大小/修改时间已变化：父目录条目与根配额快照立即失效。
        self.invalidate_after_change(&state.path, false);
        let len = candidate.len() as u64;
        let now = now_filetime();
        state.node.len = len;
        state.node.is_dir = false;
        state.data = Some(candidate);
        state.stage = None;
        state.stage_dirty = false;
        state.stage_len_fixed = false;
        state.stage_covered_prefix = 0;
        state.file_info.file_size = len;
        state.file_info.allocation_size = align_up_size(len);
        if state.file_info.creation_time == 0 {
            state.file_info.creation_time = now;
        }
        state.file_info.last_write_time = now;
        state.file_info.change_time = now;
        Ok(())
    }

    /// open 的纯路径入口（供 trait 回调与回归测试共用）；路径须已由 virtual_path_from_wide 归一。
    fn open_handle(&self, path: &str, create_options: u32) -> winfsp::Result<VdiskHandle> {
        // 在解析路径前记录打开时刻：本次 stat 刷新的目录快照 fetched_at 不早于它，首次枚举可直接复用。
        let opened_at = Instant::now();
        let (node, url) = self.stat(path)?;
        if create_options & FILE_DIRECTORY_FILE != 0 && !node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_A_DIRECTORY));
        }
        if create_options & FILE_NON_DIRECTORY_FILE != 0 && node.is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_FILE_IS_A_DIRECTORY));
        }
        Ok(Self::new_handle(path.to_owned(), node, url, opened_at))
    }

    /// 取得目录枚举所需的元数据行（不触碰 WinFsp 序列化 API）：必要时刷新该目录快照，
    /// 列出 "."/".." 与直接子项。所有条目来自同一快照，不再为每个子项单独发网络请求。
    fn directory_rows(&self, context: &VdiskHandle) -> winfsp::Result<Vec<(String, FileInfo)>> {
        let (path, is_dir, handle_info, opened_at) = {
            let state = context.lock()?;
            (
                state.path.clone(),
                state.node.is_dir,
                state.file_info.clone(),
                state.opened_at,
            )
        };
        if !is_dir {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_NOT_A_DIRECTORY));
        }
        // 首次枚举新打开的目录句柄时，若缓存早于本次打开（例如上次枚举留下的旧快照）则重新拉取；
        // 同一句柄的分页读取以及打开流程刚完成的 stat 直接复用同一快照。
        let revalidate_before = opened_at
            .checked_sub(DIRECTORY_REVALIDATE_GRACE)
            .unwrap_or(opened_at);
        let snapshot = self.directory_snapshot(&path, Some(revalidate_before))?;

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
        for (child_path, node) in snapshot.tree.children(&path) {
            let Some((_, name)) = parent_and_name(child_path) else {
                continue;
            };
            rows.push((name.to_owned(), meta_to_file_info(node, child_path)));
        }
        Ok(rows)
    }

    /// read_directory 的实现主体；marker 为上一次枚举缓冲区最后一项的 UTF-16 名称（首页为 None）。
    fn read_directory_impl(
        &self,
        context: &VdiskHandle,
        marker: Option<&[u16]>,
        buffer: &mut [u8],
    ) -> winfsp::Result<u32> {
        let rows = self.directory_rows(context)?;

        let start = match marker {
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
        let handle = self.open_handle(&path, create_options)?;
        {
            let state = handle.lock()?;
            *file_info.as_mut() = state.file_info.clone();
        }
        Ok(handle)
    }

    fn close(&self, _context: VdiskHandle) {
        // 参数按值传入，离开作用域即释放该句柄的内存镜像、暂存文件（Drop 删除本地临时文件）与删除标记；无后台线程。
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
        let opened_at = Instant::now();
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
            self.invalidate_after_change(&path, true);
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
                    opened_at,
                    stage: None,
                    stage_dirty: false,
                    stage_len_fixed: false,
                    stage_covered_prefix: 0,
                }),
            });
        }
        let allocation = align_up_size(allocation_size);
        if allocation_size > MAX_STAGED_FILE_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        // 分配提示较大时一开始就使用磁盘暂存，避免先落入内存镜像；提示只是本卷对齐信息，不预先占用磁盘。
        let stage = if allocation_size > STAGING_THRESHOLD_BYTES {
            Some(StagedFile::create().map_err(stage_fsp_error)?)
        } else {
            None
        };
        // 立即 PUT 空资源，让“新建空文件”在清理阶段无需网络亦已持久化，并让创建失败在此返回。
        self.client.put(&url, &[]).map_err(VfsError::Dav)?;
        self.invalidate_after_change(&path, true);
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
                data: if stage.is_some() {
                    None
                } else {
                    Some(Vec::new())
                },
                delete_pending: false,
                deleted: false,
                opened_at,
                stage,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
            }),
        })
    }

    fn cleanup(&self, context: &Self::FileContext, _file_name: Option<&U16CStr>, flags: u32) {
        let mut state = match context.lock() {
            Ok(state) => state,
            Err(_) => return,
        };
        if flags & FSP_CLEANUP_DELETE == 0 {
            // 资源管理器的大文件复制不调用 Flush，而是写完直接 Cleanup。暂存内容必须在此兜底上传；
            // Cleanup 无返回值，失败只能记入 last_cleanup_error 供诊断/测试，暂存保留到 close 丢弃。
            if state.stage_dirty {
                if let Err(status) = self.finalize_staged(&mut state) {
                    self.record_cleanup_status(status);
                }
            }
            return;
        }
        // FSP_CLEANUP_DELETE 是 WinFsp 对本次 Cleanup 的最终删除裁决，不能以 set_delete 设置的
        // delete_pending 为前提：DeleteFile/RemoveDirectory 会先回调 set_delete，但以
        // FILE_DELETE_ON_CLOSE 打开的句柄（例如资源管理器执行“移到回收站”）不会回调 set_delete，
        // 只在 Cleanup 时传递该标志。若仍只看 delete_pending，就会把未执行的删除当成成功关闭，
        // 资源管理器确认后文件仍在、没有任何远端 DELETE。
        if state.deleted {
            return;
        }
        state.delete_pending = false;
        let url = state.url.clone();
        let path = state.path.clone();
        // 删除优先于上传：待删除句柄的暂存修改不再提交，远端存在空占位或旧版本时直接 DELETE。
        // WinFsp/Windows 的 Cleanup 不返回 NTSTATUS；失败记入 last_cleanup_error 供诊断，绝不伪报成功到别处。
        match self.client.delete(&url) {
            Ok(()) => {
                self.invalidate_after_change(&path, true);
                state.deleted = true;
                state.stage = None;
                state.stage_dirty = false;
            }
            Err(error) => self.record_cleanup_error(&VfsError::Dav(error)),
        }
    }

    fn flush(
        &self,
        context: Option<&Self::FileContext>,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        match context {
            None => Ok(()), // 卷级无独立缓存；逐句柄的暂存内容由各自 Flush/Cleanup 提交。
            Some(handle) => {
                let mut state = handle.lock()?;
                if state.stage_dirty {
                    self.finalize_staged(&mut state)
                        .map_err(FspError::NTSTATUS)?;
                }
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
        self.read_directory_impl(context, marker.inner(), buffer)
    }

    fn read(
        &self,
        context: &Self::FileContext,
        buffer: &mut [u8],
        offset: u64,
    ) -> winfsp::Result<u32> {
        let mut state = context.lock()?;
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
        if state.stage.is_some() {
            let len = state.file_info.file_size;
            if offset >= len {
                return Err(FspError::NTSTATUS(ntstatus::STATUS_END_OF_FILE));
            }
            let want =
                usize::try_from((len - offset).min(buffer.len() as u64)).unwrap_or(buffer.len());
            state
                .stage
                .as_mut()
                .ok_or(FspError::NTSTATUS(ntstatus::STATUS_INTERNAL_ERROR))?
                .read_at(offset, &mut buffer[..want])
                .map_err(stage_fsp_error)?;
            return Ok(want as u32);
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
        if state.stage.is_some() {
            let transferred =
                self.write_staged(&mut state, buffer, offset, write_to_eof, constrained_io)?;
            *file_info = state.file_info.clone();
            return Ok(transferred);
        }
        // 预计算本次写入实际覆盖到的末尾，用于在跨过内存阈值前切换为磁盘暂存。
        let current_len = state
            .data
            .as_ref()
            .map(|data| data.len() as u64)
            .unwrap_or(state.file_info.file_size);
        let start = if write_to_eof { current_len } else { offset };
        let mut take = buffer.len();
        if constrained_io {
            if start >= current_len {
                *file_info = state.file_info.clone();
                return Ok(0);
            }
            take = usize::try_from((current_len - start).min(buffer.len() as u64))
                .unwrap_or(buffer.len());
        }
        let end = start
            .checked_add(take as u64)
            .ok_or(FspError::NTSTATUS(ntstatus::STATUS_INVALID_PARAMETER))?;
        if current_len > STAGING_THRESHOLD_BYTES || end > STAGING_THRESHOLD_BYTES {
            self.stage_from_current(&mut state)?;
            let transferred =
                self.write_staged(&mut state, buffer, offset, write_to_eof, constrained_io)?;
            *file_info = state.file_info.clone();
            return Ok(transferred);
        }
        self.ensure_mutable_data(&mut state)?;
        // 小文件仍在副本上应用本次随机写；PUT 失败时丢弃副本，已提交的内存镜像与元数据保持上一次成功状态。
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
        // 分配大小只是本卷对齐提示，overwrite 把内容置空，不需要为该提示预留内存或磁盘。
        let requested_alloc = align_up_size(allocation_size);
        let attrs = if replace_file_attributes {
            normalize_file_attributes(file_attributes, false)
        } else {
            normalize_file_attributes(state.file_info.file_attributes | file_attributes, false)
        };
        // Overwrite 将逻辑长度置 0（分配大小只是本卷对齐提示，不预先分配/伪报服务端容量）。
        // persist_candidate 成功后会丢弃旧暂存并回到内存镜像，失败则保留旧状态不变。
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
        if new_size > MAX_STAGED_FILE_BYTES {
            return Err(FspError::NTSTATUS(ntstatus::STATUS_INSUFFICIENT_RESOURCES));
        }
        let current = if state.stage.is_some() {
            state.file_info.file_size
        } else {
            state
                .data
                .as_ref()
                .map(|data| data.len() as u64)
                .unwrap_or(state.file_info.file_size)
        };
        if new_size != current {
            // 未修改的远端大文件截为空：直接 PUT 空内容即可，无需先下载整个旧文件。
            if state.stage.is_none() && state.data.is_none() && new_size == 0 {
                self.persist_candidate(&mut state, Vec::new())?;
            } else if state.stage.is_some()
                || current > STAGING_THRESHOLD_BYTES
                || new_size > STAGING_THRESHOLD_BYTES
            {
                self.stage_from_current(&mut state)?;
                {
                    let stage = state
                        .stage
                        .as_mut()
                        .ok_or(FspError::NTSTATUS(ntstatus::STATUS_INTERNAL_ERROR))?;
                    stage.set_len(new_size).map_err(stage_fsp_error)?;
                }
                let now = now_filetime();
                state.node.len = new_size;
                state.file_info.file_size = new_size;
                state.file_info.allocation_size = align_up_size(new_size);
                if state.file_info.creation_time == 0 {
                    state.file_info.creation_time = now;
                }
                state.file_info.last_write_time = now;
                state.file_info.change_time = now;
                state.stage_dirty = true;
                state.stage_len_fixed = true;
                state.stage_covered_prefix = state.stage_covered_prefix.min(new_size);
                // 缩短时若保留下来的前缀已全部写过（例如截为 0），无需等待后续写入，立即流式 PUT。
                if state.stage_covered_prefix == new_size {
                    self.finalize_staged(&mut state)
                        .map_err(FspError::NTSTATUS)?;
                }
            } else {
                self.ensure_mutable_data(&mut state)?;
                let mut candidate = state.data.as_ref().cloned().unwrap_or_default();
                // 小文件仍整体 PUT：truncate 缩短，或向文件尾补零扩展。
                candidate.resize(new_size as usize, 0);
                self.persist_candidate(&mut state, candidate)?;
            }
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
        self.invalidate_all_metadata();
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
        let (total_size, free_size) = volume_space_for_report(report);
        out_volume_info.total_size = total_size;
        out_volume_info.free_size = free_size;
        Ok(())
    }
}

/// 把对用户如实报告的容量映射为 WinFsp 卷信息。
/// Known 原样回报服务端配额；Unknown 不伪装成配额，只在卷信息层给出非零兼容写预算，
/// 否则资源管理器会因可用空间为 0 在复制前直接拒绝上传。
fn volume_space_for_report(report: CapacityReport) -> (u64, u64) {
    match report {
        CapacityReport::Known {
            total_bytes,
            free_bytes,
            ..
        } => (total_bytes, free_bytes),
        CapacityReport::Unknown { .. } => (
            UNKNOWN_QUOTA_COMPAT_SPACE_BYTES,
            UNKNOWN_QUOTA_COMPAT_SPACE_BYTES,
        ),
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
    fn volume_info_unknown_quota_reports_nonzero_compat_space_only_to_windows() {
        // 回归：服务端不提供配额时，Win32 GetDiskFreeSpaceEx/资源管理器复制预检读取的是卷信息。
        // 卷信息必须给出非零可写预算，但面向用户的 CapacityReport 仍是真实的“未知”。
        let compat = UNKNOWN_QUOTA_COMPAT_SPACE_BYTES;
        assert_eq!(compat, 1 << 50);
        assert!(compat >= MAX_BUFFER_BYTES);
        assert!(i64::try_from(compat).is_ok());
        for reason in [
            CapacityUnknownReason::NotProvided,
            CapacityUnknownReason::Incomplete,
            CapacityUnknownReason::Invalid,
        ] {
            let report = CapacityReport::Unknown { reason };
            assert!(!report.is_known());
            assert_eq!(report.display_text(), "容量未知（服务端未提供配额）");
            let (total, free) = volume_space_for_report(report);
            assert_eq!(total, UNKNOWN_QUOTA_COMPAT_SPACE_BYTES);
            assert_eq!(free, UNKNOWN_QUOTA_COMPAT_SPACE_BYTES);
            assert!(free > 0, "Explorer 会把 0 可用空间误判为磁盘已满");
        }
    }

    #[test]
    fn volume_info_known_quota_is_reported_exactly_including_zero_free() {
        let known = CapacityReport::Known {
            total_bytes: 4096,
            free_bytes: 0,
            used_bytes: 4096,
        };
        assert_eq!(volume_space_for_report(known), (4096, 0));
        let known_with_free = CapacityReport::Known {
            total_bytes: 1000,
            free_bytes: 600,
            used_bytes: 400,
        };
        assert_eq!(volume_space_for_report(known_with_free), (1000, 600));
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
                opened_at: Instant::now(),
                stage: None,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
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
                opened_at: Instant::now(),
                stage: None,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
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

    // ---------------------------------------------------------------------
    // 资源管理器打开挂载盘回归：目录元数据缓存、single-flight、失效与重新校验。
    // ---------------------------------------------------------------------

    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Barrier;
    use winfsp::U16CString;

    fn wide_cstr(s: &str) -> U16CString {
        U16CString::from_str(s).unwrap()
    }

    /// 最小回环 WebDAV 夹具：记录每个请求的方法与路径；PROPFIND 返回固定的根/子目录列表。
    struct MockDav {
        base: Url,
        requests: Arc<Mutex<Vec<(String, String)>>>,
        stop: Arc<AtomicBool>,
        delay_ms: Arc<AtomicU64>,
        /// 接下来多少次 PUT 返回 507（验证大文件最终上传失败可回传且暂存保留）。
        put_failures: Arc<AtomicU64>,
        accept_thread: Option<std::thread::JoinHandle<()>>,
    }

    impl MockDav {
        fn start() -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let delay_ms = Arc::new(AtomicU64::new(0));
            let put_failures = Arc::new(AtomicU64::new(0));
            let worker_put_failures = Arc::clone(&put_failures);
            let worker_requests = Arc::clone(&requests);
            let worker_stop = Arc::clone(&stop);
            let worker_delay = Arc::clone(&delay_ms);
            let accept_thread = std::thread::spawn(move || {
                while !worker_stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let requests = Arc::clone(&worker_requests);
                            let stop = Arc::clone(&worker_stop);
                            let delay = Arc::clone(&worker_delay);
                            let put_failures = Arc::clone(&worker_put_failures);
                            std::thread::spawn(move || {
                                serve_mock_dav(stream, requests, stop, delay, put_failures)
                            });
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                base: Url::parse(&format!("http://{address}/dav/")).unwrap(),
                requests,
                stop,
                delay_ms,
                put_failures,
                accept_thread: Some(accept_thread),
            }
        }

        fn fail_next_put(&self) {
            self.put_failures.store(1, Ordering::SeqCst);
        }

        fn set_delay_ms(&self, ms: u64) {
            self.delay_ms.store(ms, Ordering::SeqCst);
        }

        fn count(&self, method: &str, target: &str) -> usize {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|(m, t)| m == method && t == target)
                .count()
        }

        fn propfinds(&self, target: &str) -> usize {
            self.count("PROPFIND", target)
        }

        fn total_propfind(&self) -> usize {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|(m, _)| m == "PROPFIND")
                .count()
        }
    }

    impl Drop for MockDav {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(handle) = self.accept_thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn mock_dav_response(href: &str, name: &str, is_dir: bool, len: u64, quota: bool) -> String {
        let resource = if is_dir {
            "<d:resourcetype><d:collection/></d:resourcetype>"
        } else {
            "<d:resourcetype/>"
        };
        let length = if is_dir {
            String::new()
        } else {
            format!("<d:getcontentlength>{len}</d:getcontentlength>")
        };
        let quota_xml = if quota {
            "<d:quota-used-bytes>400</d:quota-used-bytes><d:quota-available-bytes>600</d:quota-available-bytes>"
        } else {
            ""
        };
        format!(
            "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:displayname>{name}</d:displayname>{resource}{length}<d:getlastmodified>Sun, 06 Nov 1994 08:49:37 GMT</d:getlastmodified>{quota_xml}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
        )
    }

    fn mock_listing(target: &str) -> Option<String> {
        let entries: Vec<String> = match target {
            "/dav/" => vec![
                mock_dav_response("/dav/", "dav", true, 0, true),
                mock_dav_response("/dav/a.txt", "a.txt", false, 5, false),
                mock_dav_response("/dav/b.txt", "b.txt", false, 7, false),
                mock_dav_response("/dav/sub/", "sub", true, 0, false),
            ],
            "/dav/sub/" => vec![
                mock_dav_response("/dav/sub/", "sub", true, 0, true),
                mock_dav_response("/dav/sub/nested.txt", "nested.txt", false, 11, false),
            ],
            _ => return None,
        };
        Some(format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><d:multistatus xmlns:d=\"DAV:\">{}</d:multistatus>",
            entries.concat()
        ))
    }

    fn serve_mock_dav(
        mut stream: TcpStream,
        requests: Arc<Mutex<Vec<(String, String)>>>,
        stop: Arc<AtomicBool>,
        delay_ms: Arc<AtomicU64>,
        put_failures: Arc<AtomicU64>,
    ) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
        loop {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let mut buffer = Vec::new();
            let header_end = loop {
                if let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
                let mut chunk = [0u8; 4096];
                match stream.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                        ) =>
                    {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            };
            let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
            let mut lines = head.split("\r\n");
            let Some(request_line) = lines.next() else {
                return;
            };
            let mut parts = request_line.split_whitespace();
            let Some(method) = parts.next() else {
                return;
            };
            let Some(target) = parts.next() else {
                return;
            };
            let method = method.to_owned();
            let target = target.to_owned();
            let mut content_length = 0usize;
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    if name.trim().eq_ignore_ascii_case("content-length") {
                        content_length = value.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut body = buffer[header_end + 4..].to_vec();
            while body.len() < content_length {
                let mut chunk = [0u8; 4096];
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        body.extend_from_slice(&chunk[..n]);
                        if body.len() > content_length {
                            body.truncate(content_length);
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                        ) =>
                    {
                        if stop.load(Ordering::SeqCst) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
            let _ = &body;
            requests
                .lock()
                .unwrap()
                .push((method.clone(), target.clone()));
            if method == "PROPFIND" {
                let delay = delay_ms.load(Ordering::SeqCst);
                if delay > 0 {
                    std::thread::sleep(Duration::from_millis(delay));
                }
            }
            let fail_put = method == "PUT"
                && put_failures
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok();
            let (status, content_type, response_body): (&str, &str, Vec<u8>) = match method.as_str()
            {
                "PUT" if fail_put => ("507 Insufficient Storage", "text/plain", Vec::new()),
                "PROPFIND" => match mock_listing(&target) {
                    Some(xml) => (
                        "207 Multi-Status",
                        "application/xml; charset=utf-8",
                        xml.into_bytes(),
                    ),
                    None => ("404 Not Found", "text/plain", Vec::new()),
                },
                "PUT" | "MKCOL" | "MOVE" | "DELETE" => ("201 Created", "text/plain", Vec::new()),
                _ => ("405 Method Not Allowed", "text/plain", Vec::new()),
            };
            let response_head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                response_body.len()
            );
            if stream.write_all(response_head.as_bytes()).is_err() {
                return;
            }
            if !response_body.is_empty() && stream.write_all(&response_body).is_err() {
                return;
            }
            let _ = stream.flush();
        }
    }

    fn mock_fs(server: &MockDav, ttl: Duration) -> WebDavFs {
        let client = Arc::new(
            DavClient::new(server.base.as_str(), "synthetic-user", "synthetic-pw").unwrap(),
        );
        WebDavFs::with_metadata_ttl(client, ttl)
    }

    fn row_names(rows: &[(String, FileInfo)]) -> Vec<&str> {
        rows.iter().map(|(name, _)| name.as_str()).collect()
    }

    #[test]
    fn explorer_open_burst_reuses_cached_root_listing_and_child_metadata() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));

        // 1) 资源管理器先询问卷信息（get_volume_info 读取同一 capacity_report）：一次根 PROPFIND 同时填充条目与容量缓存。
        let expected_capacity = CapacityReport::Known {
            total_bytes: 1000,
            free_bytes: 600,
            used_bytes: 400,
        };
        assert_eq!(fs.capacity_report().unwrap(), expected_capacity);
        assert_eq!(server.propfinds("/dav/"), 1);
        assert_eq!(fs.capacity_report().unwrap(), expected_capacity);
        assert_eq!(server.propfinds("/dav/"), 1, "重复查询卷信息不得再次请求");

        // 2) Shell 为根、各子项以及探测用的 desktop.ini 查询属性：全部命中同一根目录快照。
        for name in ["\\", "\\a.txt", "\\b.txt", "\\sub"] {
            let wide = wide_cstr(name);
            let security = fs
                .get_security_by_name(wide.as_ucstr(), None, |_| None)
                .unwrap_or_else(|_| panic!("{name} 应命中已缓存的根列表"));
            assert_ne!(security.attributes, 0);
        }
        let probe = wide_cstr("\\desktop.ini");
        assert!(fs
            .get_security_by_name(probe.as_ucstr(), None, |_| None)
            .is_err());
        assert_eq!(
            server.propfinds("/dav/"),
            1,
            "子项属性与不存在项探测都应复用根快照"
        );

        // 3) 打开根并枚举，随后打开子项：仍只有最初那一次网络请求。
        let root = fs.open_handle("/", FILE_DIRECTORY_FILE).unwrap();
        let root_rows = fs.directory_rows(&root).unwrap();
        let root_names = row_names(&root_rows);
        assert_eq!(root_names.len(), 3, "根目录行应仅含三个直接子项");
        for expected in ["a.txt", "b.txt", "sub"] {
            assert!(
                root_names.contains(&expected),
                "缺少 {expected}: {root_names:?}"
            );
        }
        let file = fs.open_handle("/a.txt", FILE_NON_DIRECTORY_FILE).unwrap();
        assert_eq!(file.state.lock().unwrap().file_info.file_size, 5);
        assert_eq!(
            server.propfinds("/dav/"),
            1,
            "资源管理器打开盘符的连续查询只应发一次根目录 PROPFIND"
        );

        // 4) 进入子目录：只新增一次子目录 PROPFIND；子目录内条目属性与 "."/".." 行复用各自快照。
        let sub = fs.open_handle("/sub", FILE_DIRECTORY_FILE).unwrap();
        assert_eq!(server.propfinds("/dav/sub/"), 0);
        let sub_rows = fs.directory_rows(&sub).unwrap();
        let sub_names = row_names(&sub_rows);
        assert_eq!(sub_names, vec![".", "..", "nested.txt"]);
        assert_eq!(server.propfinds("/dav/sub/"), 1);
        for name in ["\\sub\\nested.txt", "\\sub\\desktop.ini"] {
            let wide = wide_cstr(name);
            let _ = fs.get_security_by_name(wide.as_ucstr(), None, |_| None);
        }
        let nested = fs
            .open_handle("/sub/nested.txt", FILE_NON_DIRECTORY_FILE)
            .unwrap();
        assert_eq!(nested.state.lock().unwrap().file_info.file_size, 11);
        assert_eq!(server.propfinds("/dav/"), 1);
        assert_eq!(server.propfinds("/dav/sub/"), 1);
        assert_eq!(server.total_propfind(), 2);
    }

    #[test]
    fn new_directory_handle_revalidates_old_snapshot_but_reuses_recent_one() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));

        let root = fs.open_handle("/", FILE_DIRECTORY_FILE).unwrap();
        let _ = fs.directory_rows(&root).unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            1,
            "冷启动打开并枚举根目录只请求一次"
        );
        // 同一句柄重复枚举首页（例如不同查找模式）以及宽限期内紧邻的新句柄，都复用刚刷新的快照。
        let _ = fs.directory_rows(&root).unwrap();
        let again = fs.open_handle("/", FILE_DIRECTORY_FILE).unwrap();
        let _ = fs.directory_rows(&again).unwrap();
        assert_eq!(server.propfinds("/dav/"), 1);

        // 超过宽限期后新开句柄（资源管理器重新进入/刷新目录）首次枚举必须拿到新列表。
        std::thread::sleep(DIRECTORY_REVALIDATE_GRACE + Duration::from_millis(150));
        let refreshed = fs.open_handle("/", FILE_DIRECTORY_FILE).unwrap();
        assert_eq!(server.propfinds("/dav/"), 1, "open 本身仍可先复用属性缓存");
        let _ = fs.directory_rows(&refreshed).unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            2,
            "新目录句柄首次枚举应重新校验目录内容"
        );
    }

    #[test]
    fn expired_metadata_ttl_refetches_directory_snapshot() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::ZERO);
        assert!(fs.capacity_report().is_ok());
        assert_eq!(server.propfinds("/dav/"), 1);
        assert!(fs.capacity_report().is_ok());
        assert_eq!(
            server.propfinds("/dav/"),
            2,
            "缓存超过有效期后应重新请求，而不是永久返回旧快照"
        );
    }

    #[test]
    fn concurrent_metadata_queries_for_same_directory_issue_one_propfind() {
        let server = MockDav::start();
        server.set_delay_ms(150);
        let fs = Arc::new(mock_fs(&server, Duration::from_secs(60)));
        let barrier = Arc::new(Barrier::new(6));
        let mut workers = Vec::new();
        for _ in 0..6 {
            let fs = Arc::clone(&fs);
            let barrier = Arc::clone(&barrier);
            workers.push(std::thread::spawn(move || {
                barrier.wait();
                let (node, _) = fs.stat("/a.txt").unwrap();
                assert_eq!(node.len, 5);
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(
            server.propfinds("/dav/"),
            1,
            "同目录并发查询应合并为一次在途 PROPFIND"
        );
    }

    #[test]
    fn successful_write_rename_and_delete_invalidate_cached_directories() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));

        // 预热根目录与子目录缓存。
        let root = fs.open_handle("/", FILE_DIRECTORY_FILE).unwrap();
        let _ = fs.directory_rows(&root).unwrap();
        let sub = fs.open_handle("/sub", FILE_DIRECTORY_FILE).unwrap();
        let _ = fs.directory_rows(&sub).unwrap();
        assert_eq!(
            (server.propfinds("/dav/"), server.propfinds("/dav/sub/")),
            (1, 1)
        );

        // 写入已加载镜像的文件：PUT 成功后父目录条目与根配额失效，其他目录缓存保留。
        let node = VirtualNode {
            name: "a.txt".into(),
            is_dir: false,
            len: 5,
            modified: "Sun, 06 Nov 1994 08:49:37 GMT".into(),
            href: "/dav/a.txt".into(),
        };
        let file_info = meta_to_file_info(&node, "/a.txt");
        let handle = VdiskHandle {
            state: Mutex::new(HandleState {
                path: "/a.txt".into(),
                node,
                url: remote_url(fs.client.base_url(), "/a.txt", false).unwrap(),
                file_info,
                data: Some(b"hello".to_vec()),
                delete_pending: false,
                deleted: false,
                opened_at: Instant::now(),
                stage: None,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
            }),
        };
        let mut after = FileInfo::default();
        let written = fs
            .write(&handle, b"hi", 0, false, false, &mut after)
            .unwrap();
        assert_eq!(written, 2);
        // 原地覆盖前两个字节不改变文件长度：仍为 5 字节。
        assert_eq!(after.file_size, 5);
        assert_eq!(server.count("PUT", "/dav/a.txt"), 1);
        assert_eq!(server.propfinds("/dav/"), 1, "失效前根目录仍为旧计数");
        let _ = fs.stat("/b.txt").unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            2,
            "成功写入后父目录与根配额快照必须失效并重新请求"
        );
        assert_eq!(
            server.propfinds("/dav/sub/"),
            1,
            "写入文件不应清空无关子目录缓存"
        );

        // 重命名：MOVE 成功后全部目录缓存失效（可能移动整棵子树）。
        let old_name = wide_cstr("\\a.txt");
        let new_name = wide_cstr("\\renamed.txt");
        fs.rename(&handle, old_name.as_ucstr(), new_name.as_ucstr(), false)
            .unwrap();
        assert_eq!(server.count("MOVE", "/dav/a.txt"), 1);
        assert_eq!(server.propfinds("/dav/"), 2);
        let _ = fs.stat("/b.txt").unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            3,
            "rename 后根目录缓存失效并重新请求"
        );
        let sub_again = fs.open_handle("/sub", FILE_DIRECTORY_FILE).unwrap();
        let _ = fs.directory_rows(&sub_again).unwrap();
        assert_eq!(
            server.propfinds("/dav/sub/"),
            2,
            "rename 后子目录缓存也失效并重新枚举"
        );

        // 删除：DELETE 成功后父目录与根配额快照失效。
        let victim = fs.open_handle("/b.txt", FILE_NON_DIRECTORY_FILE).unwrap();
        let victim_name = wide_cstr("\\b.txt");
        fs.set_delete(&victim, victim_name.as_ucstr(), true)
            .unwrap();
        fs.cleanup(&victim, None, FSP_CLEANUP_DELETE);
        assert_eq!(server.count("DELETE", "/dav/b.txt"), 1);
        assert_eq!(fs.take_last_cleanup_error(), None);
        assert_eq!(server.propfinds("/dav/"), 3);
        let _ = fs.stat("/a.txt").unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            4,
            "成功删除后根目录与父目录缓存必须失效"
        );
        assert_eq!(
            server.propfinds("/dav/sub/"),
            2,
            "删除文件不应清空无关子目录缓存"
        );
    }

    #[test]
    fn cleanup_delete_flag_deletes_without_set_delete_and_never_touches_plain_close() {
        // 回归：资源管理器“移到回收站”等 FILE_DELETE_ON_CLOSE 路径不会回调 set_delete，
        // WinFsp 只在 Cleanup 传 FSP_CLEANUP_DELETE。删除必须以 Cleanup 标志为准，
        // 否则会返回成功却没有发出远端 DELETE。
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));
        let _ = fs.stat("/a.txt").unwrap();
        assert_eq!(server.propfinds("/dav/"), 1);

        // 普通关闭只带时间类清理标志，不删除任何资源。
        let plain = fs.open_handle("/b.txt", FILE_NON_DIRECTORY_FILE).unwrap();
        fs.cleanup(&plain, None, 0x20);
        assert_eq!(server.count("DELETE", "/dav/b.txt"), 0);
        assert!(!plain.state.lock().unwrap().deleted);

        let victim = fs.open_handle("/a.txt", FILE_NON_DIRECTORY_FILE).unwrap();
        assert!(
            !victim.state.lock().unwrap().delete_pending,
            "FILE_DELETE_ON_CLOSE 不经过 set_delete，打开时不带 delete_pending"
        );
        fs.cleanup(&victim, None, FSP_CLEANUP_DELETE | 0x20);
        assert_eq!(server.count("DELETE", "/dav/a.txt"), 1);
        assert_eq!(fs.take_last_cleanup_error(), None);
        assert!(victim.state.lock().unwrap().deleted);
        let _ = fs.stat("/a.txt").unwrap();
        assert_eq!(
            server.propfinds("/dav/"),
            2,
            "按 Cleanup 标志删除后必须失效目录缓存"
        );

        // 目录同样按 Cleanup 标志删除；不因 delete_pending=false 而静默跳过。
        let folder = fs.open_handle("/sub", FILE_DIRECTORY_FILE).unwrap();
        assert!(!folder.state.lock().unwrap().delete_pending);
        fs.cleanup(&folder, None, FSP_CLEANUP_DELETE);
        assert_eq!(server.count("DELETE", "/dav/sub/"), 1);
        assert_eq!(fs.take_last_cleanup_error(), None);
        assert!(folder.state.lock().unwrap().deleted);
    }

    fn new_empty_writable_handle(fs: &WebDavFs, path: &str) -> VdiskHandle {
        let name = path.rsplit('/').next().unwrap().to_owned();
        let info = synthetic_file_info(path, FILE_ATTRIBUTE_ARCHIVE, now_filetime(), 0);
        let node = VirtualNode {
            name,
            is_dir: false,
            len: 0,
            modified: String::new(),
            href: String::new(),
        };
        let url = remote_url(fs.client.base_url(), path, false).unwrap();
        VdiskHandle {
            state: Mutex::new(HandleState {
                path: path.to_owned(),
                node,
                url,
                file_info: info,
                data: Some(Vec::new()),
                delete_pending: false,
                deleted: false,
                opened_at: Instant::now(),
                stage: None,
                stage_dirty: false,
                stage_len_fixed: false,
                stage_covered_prefix: 0,
            }),
        }
    }

    #[test]
    fn staged_file_roundtrip_sparse_reads_and_drop_removes_temp_file() {
        let mut stage = StagedFile::create().unwrap();
        let path = stage.path.clone();
        assert!(path.exists(), "暂存文件应创建在本地临时目录");
        stage.write_at(0, b"hello").unwrap();
        let total = 2 * 1024 * 1024u64;
        stage.set_len(total).unwrap();
        stage.write_at(total - 4, b"tail").unwrap();
        assert_eq!(stage.new_reader().unwrap().metadata().unwrap().len(), total);
        let mut head = [0u8; 5];
        stage.read_at(0, &mut head).unwrap();
        assert_eq!(&head, b"hello");
        let mut tail = [0u8; 4];
        stage.read_at(total - 4, &mut tail).unwrap();
        assert_eq!(&tail, b"tail");
        let mut zero = [0xFFu8; 8];
        stage.read_at(1024 * 1024, &mut zero).unwrap();
        assert_eq!(zero, [0u8; 8], "扩展区域未写入处应为零");
        drop(stage);
        assert!(!path.exists(), "句柄关闭必须删除本地暂存文件");
    }

    #[test]
    fn large_fixed_size_upload_puts_once_on_last_chunk_and_reads_local_stage() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));
        let handle = new_empty_writable_handle(&fs, "/big.bin");
        let chunk_len = STAGING_THRESHOLD_BYTES;
        let tail_len = 12_345usize;
        let total = chunk_len + 4096 + tail_len as u64; // > 1 MiB，覆盖 3 块写入
        let mut out = FileInfo::default();

        fs.set_file_size(&handle, total, false, &mut out).unwrap();
        assert_eq!(out.file_size, total);
        assert_eq!(server.count("PUT", "/dav/big.bin"), 0, "set EOF 只写暂存");
        {
            let state = handle.state.lock().unwrap();
            assert!(state.stage.is_some());
            assert!(state.data.is_none());
            assert!(state.stage_dirty && state.stage_len_fixed);
        }

        let first = vec![b'A'; chunk_len as usize];
        assert_eq!(
            fs.write(&handle, &first, 0, false, false, &mut out)
                .unwrap() as u64,
            chunk_len
        );
        assert_eq!(server.count("PUT", "/dav/big.bin"), 0);
        assert_eq!(
            fs.write(&handle, &[b'B'; 4096], chunk_len, false, false, &mut out)
                .unwrap(),
            4096
        );
        assert_eq!(server.count("PUT", "/dav/big.bin"), 0);
        let tail = vec![b'C'; tail_len];
        let tail_offset = chunk_len + 4096;
        assert_eq!(
            fs.write(&handle, &tail, tail_offset, false, false, &mut out)
                .unwrap() as usize,
            tail_len
        );
        // 最后一块补齐定长目标：立即流式 PUT 一次，而不是每个 4KiB/1MiB 分块都整包重传。
        assert_eq!(server.count("PUT", "/dav/big.bin"), 1);
        assert_eq!(out.file_size, total);
        {
            let state = handle.state.lock().unwrap();
            assert!(state.stage.is_some() && !state.stage_dirty);
            assert_eq!(state.stage_covered_prefix, total);
            assert_eq!(state.file_info.file_size, total);
        }

        // 上传成功后到 Cleanup 不再重复 PUT；未显式 Flush 的资源管理器复制也在此前已经持久化。
        fs.cleanup(&handle, None, 0x20);
        assert_eq!(server.count("PUT", "/dav/big.bin"), 1);
        assert_eq!(fs.take_last_cleanup_error(), None);

        // 打开期间读回由本地暂存提供，头部、尾部与零扩展保持一致。
        let mut head = vec![0u8; 64];
        assert_eq!(fs.read(&handle, &mut head, 0).unwrap(), 64);
        assert!(head.iter().all(|b| *b == b'A'));
        let mut got_tail = vec![0u8; tail_len];
        assert_eq!(
            fs.read(&handle, &mut got_tail, tail_offset).unwrap() as usize,
            tail_len
        );
        assert_eq!(got_tail, tail);
        let mut got_mid = vec![0u8; 4096];
        assert_eq!(fs.read(&handle, &mut got_mid, chunk_len).unwrap(), 4096);
        assert!(got_mid.iter().all(|b| *b == b'B'));
    }

    #[test]
    fn staged_dynamic_growth_uploads_on_explicit_flush_and_cleanup_fallback() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));
        let size = (STAGING_THRESHOLD_BYTES + 4096) as usize;
        let payload = vec![b'Z'; size];
        let mut out = FileInfo::default();

        // 未先定长、直接写入超过阈值：切换为暂存并继续增长，不在每个分块同步 PUT。
        let handle = new_empty_writable_handle(&fs, "/grow.bin");
        assert_eq!(
            fs.write(&handle, &payload, 0, false, false, &mut out)
                .unwrap() as usize,
            size
        );
        assert_eq!(out.file_size, size as u64);
        assert_eq!(server.count("PUT", "/dav/grow.bin"), 0);
        fs.flush(Some(&handle), &mut out).unwrap();
        assert_eq!(server.count("PUT", "/dav/grow.bin"), 1);
        assert!(!handle.state.lock().unwrap().stage_dirty);
        // Flush 后再次改写：脏标记恢复，下一次 Flush 再次流式提交成功。
        assert_eq!(
            fs.write(&handle, b"HEAD", 100, false, false, &mut out)
                .unwrap(),
            4
        );
        assert_eq!(server.count("PUT", "/dav/grow.bin"), 1);
        assert!(handle.state.lock().unwrap().stage_dirty);
        fs.flush(Some(&handle), &mut out).unwrap();
        assert_eq!(server.count("PUT", "/dav/grow.bin"), 2);
        let mut got = vec![0u8; 4];
        fs.read(&handle, &mut got, 100).unwrap();
        assert_eq!(&got, b"HEAD");

        // 未先定长、动态增长后既没有 Flush 也没有后续写入：由 Cleanup 兜底提交暂存。
        let fallback = new_empty_writable_handle(&fs, "/fallback.bin");
        fs.write(&fallback, &payload, 0, false, false, &mut out)
            .unwrap();
        assert_eq!(server.count("PUT", "/dav/fallback.bin"), 0);
        fs.cleanup(&fallback, None, 0x32);
        assert_eq!(server.count("PUT", "/dav/fallback.bin"), 1);
        assert_eq!(fs.take_last_cleanup_error(), None);
        assert!(!fallback.state.lock().unwrap().stage_dirty);
        assert_eq!(out.file_size, size as u64);
    }

    #[test]
    fn staged_upload_failure_is_returned_to_writer_and_can_be_retried() {
        let server = MockDav::start();
        let fs = mock_fs(&server, Duration::from_secs(60));
        let tail_len = 5usize;
        let total = STAGING_THRESHOLD_BYTES + tail_len as u64;
        let first = vec![b'Q'; STAGING_THRESHOLD_BYTES as usize];
        let mut out = FileInfo::default();
        let handle = new_empty_writable_handle(&fs, "/fail.bin");
        fs.set_file_size(&handle, total, false, &mut out).unwrap();
        fs.write(&handle, &first, 0, false, false, &mut out)
            .unwrap();
        assert_eq!(server.count("PUT", "/dav/fail.bin"), 0);

        // 服务端在最后一块触发 PUT 时返回 507：错误必须由本次 Write 返回，暂存与脏状态保留。
        server.fail_next_put();
        let error = fs
            .write(
                &handle,
                b"tail!",
                STAGING_THRESHOLD_BYTES,
                false,
                false,
                &mut out,
            )
            .unwrap_err();
        match error {
            FspError::NTSTATUS(status) => assert_eq!(status, ntstatus::STATUS_DISK_FULL),
            other => panic!("unexpected write error: {other:?}"),
        }
        assert_eq!(server.count("PUT", "/dav/fail.bin"), 1);
        {
            let state = handle.state.lock().unwrap();
            assert!(state.stage.is_some() && state.stage_dirty);
            assert_eq!(state.file_info.file_size, total);
        }

        // 暂存内容仍在，后续 Flush 重试成功；最终内容正确且不残留 Cleanup 错误。
        fs.flush(Some(&handle), &mut out).unwrap();
        assert_eq!(server.count("PUT", "/dav/fail.bin"), 2);
        assert!(!handle.state.lock().unwrap().stage_dirty);
        let mut got = vec![0u8; tail_len];
        fs.read(&handle, &mut got, STAGING_THRESHOLD_BYTES).unwrap();
        assert_eq!(&got, b"tail!");
        assert_eq!(fs.take_last_cleanup_error(), None);
    }
}
