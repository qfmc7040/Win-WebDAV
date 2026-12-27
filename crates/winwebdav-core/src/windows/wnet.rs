//! Windows WNet/WebClient 后端实现与纯函数（错误映射、WebDAV UNC 等价比较、逻辑驱动器解析）。
//!
//! 所有会改变系统映射的调用只发生在 connect/disconnect；本模块不调用 net.exe/PowerShell，
//! 不修改注册表或服务，不写持久连接（CONNECT_TEMPORARY，不设置 CONNECT_UPDATE_PROFILE）。

use std::collections::BTreeSet;
use std::net::Ipv6Addr;
use std::ptr;

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_ASSIGNED, ERROR_BAD_NETPATH,
    ERROR_BAD_NET_NAME, ERROR_BAD_PROVIDER, ERROR_BAD_USERNAME, ERROR_CONNECTION_UNAVAIL,
    ERROR_EXTENDED_ERROR, ERROR_INVALID_PASSWORD, ERROR_LOGON_FAILURE, ERROR_MORE_DATA,
    ERROR_NOT_CONNECTED, ERROR_NO_NETWORK, ERROR_NO_NET_OR_BAD_PATH, ERROR_SERVICE_DISABLED,
    ERROR_SERVICE_NOT_ACTIVE, ERROR_SESSION_CREDENTIAL_CONFLICT, ERROR_SUCCESS,
};
use windows_sys::Win32::NetworkManagement::WNet::{
    WNetAddConnection2W, WNetCancelConnection2W, WNetGetConnectionW, WNetGetLastErrorW,
    CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK,
};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDriveStringsW};

use super::{from_wide_nul, wide_null, SecretWide};
use crate::drive::DriveLetter;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::secret::SecretString;
use crate::url::normalize_url;

/// GetDriveTypeW 的 DRIVE_REMOTE 返回值；该常量在 windows-sys 0.59 位于未启用的
/// Win32_System_WindowsProgramming 命名空间，值稳定为 4，这里显式声明并注释来源。
const DRIVE_REMOTE: u32 = 4;

fn raw_error(code: ErrorCode, message: impl Into<String>, raw: u32) -> CoreError {
    if raw == 0 {
        CoreError::new(code, message)
    } else {
        CoreError::with_win32(code, message, raw)
    }
}

/// 将网络提供程序返回的扩展说明清理为可安全展示的单行文本（去除控制字符、折叠空白、限长）。
fn sanitize_detail(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|character| {
            if character.is_control() || (character.is_whitespace() && character != ' ') {
                ' '
            } else {
                character
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 160 {
        let mut shortened: String = collapsed.chars().take(160).collect();
        shortened.push('…');
        shortened
    } else {
        collapsed
    }
}

/// 将 WNetAddConnection2W 的原始错误码映射为冻结 ErrorCode 与中文可操作说明（纯函数）。
///
/// extended 仅在系统返回 ERROR_EXTENDED_ERROR 时由 WNetGetLastErrorW 提供，可为 None。
pub(crate) fn map_connect_error(raw: u32, extended: Option<&str>) -> CoreError {
    let detail = extended
        .map(sanitize_detail)
        .filter(|text| !text.is_empty());
    let (code, base): (ErrorCode, String) = match raw {
        ERROR_ALREADY_ASSIGNED => (
            ErrorCode::DriveInUse,
            String::from("盘符已被占用：请选择未被本地磁盘、光驱或其他映射占用的盘符后重试。"),
        ),
        ERROR_ACCESS_DENIED => (
            ErrorCode::AuthenticationFailed,
            String::from("认证或访问被拒绝：请检查用户名、密码（部分服务需使用应用专用密码）及账号对该 WebDAV 地址的访问权限。"),
        ),
        ERROR_INVALID_PASSWORD | ERROR_LOGON_FAILURE => (
            ErrorCode::AuthenticationFailed,
            String::from("用户名或密码不正确，或服务器拒绝了凭据：请核对用户名与密码（部分服务需使用应用专用密码）后重试。"),
        ),
        ERROR_BAD_USERNAME => (
            ErrorCode::AuthenticationFailed,
            String::from("用户名无效：请核对用户名（部分服务要求使用完整邮箱或应用专用密码作为密码）。"),
        ),
        ERROR_SESSION_CREDENTIAL_CONFLICT => (
            ErrorCode::AuthenticationFailed,
            String::from("已有使用其他凭据的连接占用该服务器：请先断开冲突的映射，或改用与该连接相同的账号后重试。"),
        ),
        ERROR_BAD_NETPATH | ERROR_BAD_NET_NAME | ERROR_CONNECTION_UNAVAIL | ERROR_NO_NET_OR_BAD_PATH
        | ERROR_NO_NETWORK => (
            ErrorCode::NetworkError,
            String::from("无法连接 WebDAV 服务器：请检查地址、主机名、端口与网络连接是否可达后重试。"),
        ),
        ERROR_BAD_PROVIDER | ERROR_SERVICE_NOT_ACTIVE | ERROR_SERVICE_DISABLED => (
            ErrorCode::WebClientUnavailable,
            String::from("Windows WebDAV 重定向器（WebClient 服务）不可用：请确认 WebClient 服务正在运行且网络提供程序包含 WebClient；本应用不会修改系统服务或注册表。"),
        ),
        _ => (
            ErrorCode::MountFailed,
            format!("挂载失败（系统错误码 {raw}）：请检查地址、端口、HTTPS 证书是否受当前用户信任、WebClient 策略以及服务器是否兼容；稍后可重试。"),
        ),
    };
    let message = match detail {
        Some(extra) => format!("{base}网络提供程序说明：{extra}。"),
        None => base,
    };
    raw_error(code, message, raw)
}

/// 将 WNetCancelConnection2W 的原始错误码映射为冻结 ErrorCode（纯函数）。
pub(crate) fn map_disconnect_error(raw: u32) -> CoreError {
    match raw {
        ERROR_NOT_CONNECTED => raw_error(
            ErrorCode::NotConnected,
            "该盘符当前不是已连接的网络驱动器，无需卸载。",
            raw,
        ),
        _ => raw_error(
            ErrorCode::UnmountFailed,
            format!("卸载失败（系统错误码 {raw}）：映射可能仍被打开的文件或程序占用，或系统拒绝取消连接；请关闭占用该盘符的程序后重试。"),
            raw,
        ),
    }
}

fn map_query_error(raw: u32) -> CoreError {
    raw_error(
        ErrorCode::NetworkError,
        format!("查询盘符连接状态失败（系统错误码 {raw}）：请确认网络提供程序与 WebClient 服务可用后重试。"),
        raw,
    )
}

fn map_enumeration_error(action: &str, raw: u32) -> CoreError {
    raw_error(
        ErrorCode::Internal,
        format!("{action}失败（系统错误码 {raw}）：请稍后重试；若持续失败请检查系统网络组件。"),
        raw,
    )
}

/// 调用 WNetGetLastErrorW 取得网络提供程序的扩展错误文本；不可用时返回 None。
fn last_error_text() -> Option<String> {
    let mut code: u32 = 0;
    let mut error_buffer = [0u16; 512];
    let mut provider_buffer = [0u16; 128];
    let status = unsafe {
        WNetGetLastErrorW(
            &mut code,
            error_buffer.as_mut_ptr(),
            error_buffer.len() as u32,
            provider_buffer.as_mut_ptr(),
            provider_buffer.len() as u32,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let error_text = sanitize_detail(&from_wide_nul(&error_buffer));
    let provider_text = sanitize_detail(&from_wide_nul(&provider_buffer));
    match (provider_text.is_empty(), error_text.is_empty()) {
        (false, false) => Some(format!("{provider_text}：{error_text}")),
        (false, true) => Some(provider_text),
        (true, false) => Some(error_text),
        (true, true) => None,
    }
}

/// 读取 GetLogicalDriveStringsW 的原始 UTF-16 多字符串缓冲区。
fn logical_drive_strings_buffer() -> CoreResult<Vec<u16>> {
    let needed = unsafe { GetLogicalDriveStringsW(0, ptr::null_mut()) };
    if needed == 0 {
        let raw = unsafe { GetLastError() };
        if raw == 0 {
            return Ok(Vec::new());
        }
        return Err(map_enumeration_error("枚举系统逻辑驱动器", raw));
    }
    let capacity = (needed as usize).saturating_add(1);
    let mut buffer = vec![0u16; capacity];
    let copied = unsafe { GetLogicalDriveStringsW(capacity as u32, buffer.as_mut_ptr()) };
    if copied == 0 {
        let raw = unsafe { GetLastError() };
        return Err(map_enumeration_error("枚举系统逻辑驱动器", raw));
    }
    let copied = copied as usize;
    if copied > buffer.len() {
        return Err(CoreError::new(
            ErrorCode::Internal,
            "枚举系统逻辑驱动器失败：系统返回的长度超出预期，请稍后重试。",
        ));
    }
    buffer.truncate(copied);
    Ok(buffer)
}

/// 纯函数：从 GetLogicalDriveStringsW 的多字符串缓冲区解析 D..=Z 盘符（去重升序）。
fn parse_logical_drives(buffer: &[u16]) -> Vec<DriveLetter> {
    let mut letters = BTreeSet::new();
    for chunk in buffer.split(|unit| *unit == 0) {
        if chunk.len() < 2 || chunk[1] != u16::from(b':') {
            continue;
        }
        let first = chunk[0];
        if first > 0x7f {
            continue;
        }
        let letter = (first as u8 as char).to_ascii_uppercase();
        if !letter.is_ascii_alphabetic() {
            continue;
        }
        if let Ok(drive) = DriveLetter::parse(&format!("{letter}:")) {
            letters.insert(drive);
        }
    }
    letters.into_iter().collect()
}

/// 当前已分配的逻辑盘符中属于候选 D..=Z 的全部盘符（去重升序）。
pub(crate) fn occupied_drives() -> CoreResult<Vec<DriveLetter>> {
    let buffer = logical_drive_strings_buffer()?;
    Ok(parse_logical_drives(&buffer))
}

/// 查询某盘符当前是否连接为网络驱动器；未连接返回 Ok(None)。
pub(crate) fn query_connection(drive: DriveLetter) -> CoreResult<Option<String>> {
    let local = wide_null(&drive.to_string());
    let mut capacity: u32 = 512;
    for _ in 0..4 {
        let mut buffer = vec![0u16; capacity as usize + 1];
        let mut length = buffer.len() as u32;
        let result =
            unsafe { WNetGetConnectionW(local.as_ptr(), buffer.as_mut_ptr(), &mut length) };
        if result == ERROR_SUCCESS {
            let remote = from_wide_nul(&buffer);
            return Ok(if remote.is_empty() {
                None
            } else {
                Some(remote)
            });
        }
        if result == ERROR_MORE_DATA {
            let required = length.max(512);
            if required > 1_048_576 {
                return Err(map_query_error(result));
            }
            capacity = required.saturating_add(1);
            continue;
        }
        if result == ERROR_NOT_CONNECTED {
            return Ok(None);
        }
        return Err(map_query_error(result));
    }
    Err(map_query_error(ERROR_MORE_DATA))
}

/// 当前已连接的网络驱动器（原始远程名），按盘符升序。
pub(crate) fn list_connections() -> CoreResult<Vec<crate::BackendConnection>> {
    let drives = occupied_drives()?;
    let mut connections = Vec::new();
    for drive in drives {
        let root = wide_null(&format!("{drive}\\"));
        let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
        if drive_type != DRIVE_REMOTE {
            continue;
        }
        if let Some(remote_name) = query_connection(drive)? {
            if !remote_name.is_empty() {
                connections.push(crate::BackendConnection { drive, remote_name });
            }
        }
    }
    connections.sort_by_key(|connection| connection.drive);
    Ok(connections)
}

/// 使用 WNetAddConnection2W 建立当前登录会话的临时映射；凭据只经内存参数传递。
pub(crate) fn connect(
    drive: DriveLetter,
    url: &str,
    username: &str,
    password: &SecretString,
) -> CoreResult<()> {
    if password.expose_secret().contains('\0') {
        return Err(CoreError::new(
            ErrorCode::InvalidCredentials,
            "密码格式无效：密码不能包含 NUL 字符。",
        ));
    }
    if username
        .trim_matches(|c: char| c.is_ascii_whitespace())
        .is_empty()
    {
        return Err(CoreError::new(
            ErrorCode::InvalidCredentials,
            "用户名无效：用户名不能为空。",
        ));
    }
    let mut local_name = wide_null(&drive.to_string());
    let mut remote_name = wide_null(url);
    let user = wide_null(username);
    let secret = SecretWide::new(password.expose_secret());

    let mut resource: NETRESOURCEW = unsafe { std::mem::zeroed() };
    resource.dwType = RESOURCETYPE_DISK;
    resource.lpLocalName = local_name.as_mut_ptr();
    resource.lpRemoteName = remote_name.as_mut_ptr();
    resource.lpProvider = ptr::null_mut();

    let result = unsafe {
        WNetAddConnection2W(&resource, secret.as_ptr(), user.as_ptr(), CONNECT_TEMPORARY)
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        let extended = if result == ERROR_EXTENDED_ERROR {
            last_error_text()
        } else {
            None
        };
        Err(map_connect_error(result, extended.as_deref()))
    }
}

/// 取消由本应用服务层确认归属后的盘符映射；不写持久配置、不强制断开占用。
pub(crate) fn disconnect(drive: DriveLetter) -> CoreResult<()> {
    let local_name = wide_null(&drive.to_string());
    let result = unsafe { WNetCancelConnection2W(local_name.as_ptr(), 0, 0) };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(map_disconnect_error(result))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Endpoint {
    scheme: &'static str,
    host: String,
    port: u16,
    path: String,
}

fn parse_port_token(token: &str) -> Option<u16> {
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = token.trim_start_matches('0');
    if significant.is_empty() || significant.len() > 5 {
        return None;
    }
    let value = significant.parse::<u32>().ok()?;
    if (1..=65535).contains(&value) {
        Some(value as u16)
    } else {
        None
    }
}

/// 将已规范化的 URL 拆分为协议、主机、数值端口与路径；调用前必须已通过 normalize_url。
fn split_canonical_url(canonical: &str) -> Option<Endpoint> {
    let (scheme, rest) = match canonical.strip_prefix("https://") {
        Some(rest) => ("https", rest),
        None => ("http", canonical.strip_prefix("http://")?),
    };
    let slash = rest.find('/')?;
    let authority = &rest[..slash];
    let path = &rest[slash..];
    let default_port = if scheme == "http" { 80 } else { 443 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let inside = &after_open[..close];
        let tail = &after_open[close + 1..];
        let address: Ipv6Addr = inside.parse().ok()?;
        let port = if tail.is_empty() {
            default_port
        } else {
            parse_port_token(tail.strip_prefix(':')?)?
        };
        (format!("[{address}]"), port)
    } else if let Some((raw_host, raw_port)) = authority.rsplit_once(':') {
        (raw_host.to_ascii_lowercase(), parse_port_token(raw_port)?)
    } else {
        (authority.to_ascii_lowercase(), default_port)
    };
    Some(Endpoint {
        scheme,
        host,
        port,
        path: path.to_owned(),
    })
}

fn canonical_unc_host(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        let address: Ipv6Addr = inner.parse().ok()?;
        return Some(format!("[{address}]"));
    }
    if lower.contains(':') {
        // UNC 中若报告未加方括号的 IPv6 字面量，也按地址等价比对；解析失败一律拒绝。
        let address: Ipv6Addr = lower.parse().ok()?;
        return Some(format!("[{address}]"));
    }
    if lower.contains('/') || lower.contains('\\') {
        return None;
    }
    Some(lower)
}

/// 解析 WebClient 风格的 WebDAV UNC 远程名，例如：
/// \\host@SSL\DavWWWRoot\path、\\host@SSL@8443\DavWWWRoot\path、\\host@8080\DavWWWRoot\path、
/// 以及不带 DavWWWRoot 虚拟根标记的 \\host@SSL\path。无法确认的形式一律返回 None。
fn parse_webdav_unc(remote: &str) -> Option<Endpoint> {
    let body = remote.strip_prefix("\\\\")?;
    let (server_part, path_part) = body.split_once('\\')?;
    if server_part.is_empty() {
        return None;
    }
    let mut pieces = server_part.split('@');
    let raw_host = pieces.next()?;
    let host = canonical_unc_host(raw_host)?;
    let markers: Vec<&str> = pieces.collect();
    let (scheme, port): (&'static str, u16) = match markers.as_slice() {
        [] => ("http", 80),
        [one] if one.eq_ignore_ascii_case("SSL") => ("https", 443),
        [one] => ("http", parse_port_token(one)?),
        [first, second] if first.eq_ignore_ascii_case("SSL") => {
            ("https", parse_port_token(second)?)
        }
        _ => return None,
    };
    let trimmed = path_part.trim_end_matches('\\');
    if trimmed.is_empty() {
        return None;
    }
    let components: Vec<&str> = trimmed.split('\\').collect();
    if components.iter().any(|component| component.is_empty()) {
        return None;
    }
    let path = if components[0].eq_ignore_ascii_case("DavWWWRoot") {
        if components.len() == 1 {
            String::from("/")
        } else {
            format!("/{}", components[1..].join("/"))
        }
    } else {
        format!("/{}", components.join("/"))
    };
    Some(Endpoint {
        scheme,
        host,
        port,
        path,
    })
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 将路径中合法的百分号转义解码为字节用于等价比较；UNC 报告可能是解码后的字符，
/// 而规范化 URL 保留转义，因此对两侧都按同一规则解码后再比较字节（保留大小写敏感性）。
fn decode_percent_bytes(path: &str) -> Vec<u8> {
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

fn has_url_scheme_prefix(text: &str) -> bool {
    text.get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
        || text
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
}

/// 判断托管记录中的规范化 URL 与系统报告的远程名是否等价（纯比较，不联网、不改状态）。
///
/// 仅当 recorded_url 本身就是规范形式且能确认等价时返回 true：
/// - Windows 直接报告等价 URL（规范化后相等）；
/// - 或报告 WebClient 的 UNC 别名：\\host@SSL[\@port]\DavWWWRoot\path（或省略 DavWWWRoot），
///   协议（@SSL 表示 https）、主机（不区分大小写）、数值端口与路径（大小写敏感、解码后字节）全部一致。
///
/// 任何无法识别的标记、格式、协议/端口/路径不一致均返回 false。
pub(crate) fn remote_matches(recorded_url: &str, current_remote_name: &str) -> bool {
    let Ok(canonical) = normalize_url(recorded_url) else {
        return false;
    };
    if canonical != recorded_url {
        return false;
    }
    let Some(recorded) = split_canonical_url(&canonical) else {
        return false;
    };
    if has_url_scheme_prefix(current_remote_name) {
        return match normalize_url(current_remote_name) {
            Ok(current_canonical) => current_canonical == canonical,
            Err(_) => false,
        };
    }
    let Some(current) = parse_webdav_unc(current_remote_name) else {
        return false;
    };
    if recorded.scheme != current.scheme
        || recorded.host != current.host
        || recorded.port != current.port
    {
        return false;
    }
    decode_percent_bytes(&recorded.path) == decode_percent_bytes(&current.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_error_mapping_matches_adr_minimum_table() {
        let cases: &[(u32, ErrorCode)] = &[
            (85, ErrorCode::DriveInUse),
            (5, ErrorCode::AuthenticationFailed),
            (86, ErrorCode::AuthenticationFailed),
            (1326, ErrorCode::AuthenticationFailed),
            (2202, ErrorCode::AuthenticationFailed),
            (1219, ErrorCode::AuthenticationFailed),
            (53, ErrorCode::NetworkError),
            (67, ErrorCode::NetworkError),
            (1201, ErrorCode::NetworkError),
            (1203, ErrorCode::NetworkError),
            (1222, ErrorCode::NetworkError),
            (1204, ErrorCode::WebClientUnavailable),
            (1062, ErrorCode::WebClientUnavailable),
            (1058, ErrorCode::WebClientUnavailable),
            (1208, ErrorCode::MountFailed),
            (87, ErrorCode::MountFailed),
            (31, ErrorCode::MountFailed),
        ];
        for (raw, expected) in cases {
            let error = map_connect_error(*raw, None);
            assert_eq!(error.code, *expected, "raw {raw}");
            assert_eq!(error.win32_code, Some(*raw), "raw {raw}");
            assert!(!error.message.is_empty());
            assert!(
                !error.message.contains(['\r', '\n', '\t']),
                "raw {raw}: message must be single-line: {}",
                error.message
            );
            assert_eq!(error.to_string(), error.message);
        }
        let authentication_raws = [5u32, 86, 1326, 2202, 1219];
        for raw in authentication_raws {
            assert_eq!(
                map_connect_error(raw, None).code,
                ErrorCode::AuthenticationFailed
            );
        }
    }

    #[test]
    fn connect_extended_error_appends_sanitized_detail_without_changing_code() {
        let error = map_connect_error(1208, Some("The server\r\nreturned\tstatus 502"));
        assert_eq!(error.code, ErrorCode::MountFailed);
        assert_eq!(error.win32_code, Some(1208));
        assert!(!error.message.contains(['\r', '\n', '\t']));
        assert!(error.message.contains("The server returned status 502"));
        let long = "x".repeat(400);
        let shortened = map_connect_error(1208, Some(&long));
        assert!(shortened.message.contains('…'));
        assert!(shortened.message.chars().count() < 300);
        let ignored = map_connect_error(1208, Some(" \r\n\t "));
        assert!(!ignored.message.contains("网络提供程序说明"));
        // 表中已有语义的原始码不因附带文本而改变类别。
        let mapped = map_connect_error(85, Some("ignored detail"));
        assert_eq!(mapped.code, ErrorCode::DriveInUse);
    }

    #[test]
    fn disconnect_error_mapping_matches_adr() {
        let not_connected = map_disconnect_error(2250);
        assert_eq!(not_connected.code, ErrorCode::NotConnected);
        assert_eq!(not_connected.win32_code, Some(2250));
        for raw in [5u32, 32, 2251, 1208] {
            let error = map_disconnect_error(raw);
            assert_eq!(error.code, ErrorCode::UnmountFailed, "raw {raw}");
            assert_eq!(error.win32_code, Some(raw));
            assert!(!error.message.contains(['\r', '\n', '\t']));
            assert!(error.message.contains("系统错误码"));
        }
    }

    fn logical_drive_buffer(entries: &[&str]) -> Vec<u16> {
        let mut buffer: Vec<u16> = Vec::new();
        for entry in entries {
            buffer.extend(entry.encode_utf16());
            buffer.push(0);
        }
        buffer.push(0);
        buffer
    }

    #[test]
    fn parse_logical_drive_strings_filters_and_deduplicates() {
        let buffer = logical_drive_buffer(&["A:", "C:", "d:", "W:", "Z:", "W:", "X:", "E:"]);
        let letters: Vec<char> = parse_logical_drives(&buffer)
            .into_iter()
            .map(|drive| drive.as_char())
            .collect();
        assert_eq!(letters, vec!['D', 'E', 'W', 'X', 'Z']);
        assert!(parse_logical_drives(&[]).is_empty());
        assert!(parse_logical_drives(&logical_drive_buffer(&["C:", "not-a-drive"])).is_empty());
        let mut without_double_nul = "Q:".encode_utf16().collect::<Vec<u16>>();
        without_double_nul.push(0);
        let parsed = parse_logical_drives(&without_double_nul);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].to_string(), "Q:");
    }

    #[test]
    fn remote_matches_accepts_equivalent_urls_and_webclient_unc_aliases() {
        let recorded_root = "https://dav.example.com/";
        let recorded_path = "https://dav.example.com/dav";
        for (recorded, current) in [
            (recorded_path, "https://dav.example.com/dav"),
            (recorded_path, "HTTPS://DAV.Example.COM:443/dav/"),
            (recorded_root, "https://dav.example.com"),
        ] {
            assert!(
                remote_matches(recorded, current),
                "{recorded} vs URL {current}"
            );
        }

        let unc_cases = [
            (recorded_path, r"\\dav.example.com@SSL\DavWWWRoot\dav"),
            (recorded_path, r"\\DAV.Example.COM@ssl@443\DavWWWRoot\dav"),
            (recorded_path, r"\\dav.example.com@SSL\dav"),
            (recorded_root, r"\\dav.example.com@SSL\DavWWWRoot"),
            (recorded_root, r"\\dav.example.com@SSL\DavWWWRoot\"),
            (
                "https://dav.example.com:8443/webdav",
                r"\\dav.example.com@SSL@8443\DavWWWRoot\webdav\",
            ),
            (
                "https://dav.example.com:8443/",
                r"\\dav.example.com@SSL@08443\DavWWWRoot",
            ),
            (
                "http://dav.example.com/share",
                r"\\dav.example.com\DavWWWRoot\share",
            ),
            (
                "http://dav.example.com/share",
                r"\\dav.example.com@80\DavWWWRoot\share",
            ),
            (
                "http://dav.example.com:8080/a/b",
                r"\\dav.example.com@8080\DavWWWRoot\a\b",
            ),
            (
                "https://dav.example.com/Dav",
                r"\\dav.example.com@SSL\DavWWWRoot\Dav",
            ),
            (
                "https://dav.example.com/DavWWWRoot/leaf",
                r"\\dav.example.com@SSL\DavWWWRoot\DavWWWRoot\leaf",
            ),
            (
                "https://dav.example.com/dav/%7Euser",
                r"\\dav.example.com@SSL\DavWWWRoot\dav\~user",
            ),
            (
                "https://dav.example.com/dav/%7Euser",
                r"\\dav.example.com@SSL\DavWWWRoot\dav\%7euser",
            ),
            (
                "https://dav.example.com/%E4%B8%AD%E6%96%87",
                r"\\dav.example.com@SSL\DavWWWRoot\中文",
            ),
            ("https://[::1]:8443/dav", r"\\[::1]@SSL@8443\DavWWWRoot\dav"),
            ("https://[::1]:8443/dav", r"\\::1@SSL@8443\DavWWWRoot\dav"),
        ];
        for (recorded, current) in unc_cases {
            assert!(
                remote_matches(recorded, current),
                "{recorded} vs UNC {current}"
            );
        }
        // 只有服务器名、没有可识别的共享或路径组件时无法确认是根映射，保守返回 false。
        assert!(!remote_matches(recorded_root, r"\\dav.example.com@SSL\"));
        assert!(!remote_matches(recorded_root, r"\\dav.example.com@SSL"));
        // 含连续斜杠的规范化路径不会与折叠/带空段的 UNC 猜测等价，避免误认外部映射。
        assert!(!remote_matches(
            "http://dav.example.com:8080/a//b",
            r"\\dav.example.com@8080\DavWWWRoot\a\b"
        ));
        assert!(!remote_matches(
            "http://dav.example.com:8080/a//b",
            r"\\dav.example.com@8080\DavWWWRoot\a\\b"
        ));
    }

    #[test]
    fn remote_matches_rejects_scheme_port_host_path_mismatches_and_unknown_forms() {
        let recorded = "https://dav.example.com:8443/webdav";
        let mismatches = [
            "https://dav.example.com:8443/other",
            "https://dav.example.com:8443/WebDav",
            "https://dav.example.com:8443/webdav/extra",
            "https://other.example.com:8443/webdav",
            "https://dav.example.com/webdav",
            "http://dav.example.com:8443/webdav",
            r"\\dav.example.com@SSL\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL@9443\DavWWWRoot\webdav",
            r"\\dav.example.com@8443\DavWWWRoot\webdav",
            r"\\dav.example.com\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL\DavWWWRoot\other",
            r"\\dav.example.com@SSL\DavWWWRoot\WebDav",
            r"\\dav.example.com@SSL\DavWWWRoot\webdav\extra",
            r"\\other.example.com@SSL@8443\DavWWWRoot\webdav",
            r"\\dav.example.com@FOO@8443\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL@8443@extra\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL@notaport\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL@0\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL@65536\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL\",
            r"\\dav.example.com@SSL",
            r"\\dav.example.com@SSL\\DavWWWRoot\webdav",
            r"\\dav.example.com@SSL\DavWWWRoot\\webdav",
            r"\\\DavWWWRoot\webdav",
            "https://dav.example.com:8443/webdav?x=1",
            "https://dav.example.com:8443/webdav#frag",
            "\\\\?\\UNC\\dav.example.com@SSL\\DavWWWRoot\\webdav",
            "not a remote name",
            "",
        ];
        for current in mismatches {
            assert!(
                !remote_matches(recorded, current),
                "must reject current {current:?}"
            );
        }
        assert!(!remote_matches("", "https://dav.example.com/"));
        assert!(!remote_matches(
            "dav.example.com/webdav",
            "https://dav.example.com/webdav"
        ));
        assert!(!remote_matches(
            "HTTPS://DAV.EXAMPLE.COM/webdav",
            "https://dav.example.com/webdav"
        ));
        assert!(!remote_matches(
            "https://dav.example.com:443/",
            "https://dav.example.com/"
        ));
        assert!(!remote_matches(
            "https://dav.example.com/dav",
            "dav.example.com/dav"
        ));
        assert!(!remote_matches(
            "https://dav.example.com/dav",
            "https://dav.example.com/dav?x=1"
        ));
        assert!(!remote_matches(
            "https://dav.example.com/dav",
            "ftp://dav.example.com/dav"
        ));
        // https 记录绝不接受明文 HTTP 形式的 UNC；http 记录也不接受 @SSL。
        assert!(!remote_matches(
            "https://dav.example.com/dav",
            r"\\dav.example.com\DavWWWRoot\dav"
        ));
        assert!(!remote_matches(
            "http://dav.example.com/dav",
            r"\\dav.example.com@SSL\DavWWWRoot\dav"
        ));
    }

    #[test]
    fn parses_ports_and_hosts_strictly() {
        assert_eq!(parse_port_token("80"), Some(80));
        assert_eq!(parse_port_token("008443"), Some(8443));
        assert_eq!(parse_port_token("65535"), Some(65535));
        for bad in ["", "0", "000", "65536", "999999", "-1", "+80", "80a", "8 0"] {
            assert_eq!(parse_port_token(bad), None, "port {bad:?}");
        }
        assert_eq!(
            canonical_unc_host("Example.COM"),
            Some(String::from("example.com"))
        );
        assert_eq!(
            canonical_unc_host("[2001:DB8::A]"),
            Some(String::from("[2001:db8::a]"))
        );
        assert_eq!(
            canonical_unc_host("2001:db8::a"),
            Some(String::from("[2001:db8::a]"))
        );
        assert_eq!(
            canonical_unc_host("bad_host"),
            Some(String::from("bad_host"))
        );
        assert_eq!(canonical_unc_host("host/path"), None);
        assert_eq!(canonical_unc_host(""), None);
        assert_eq!(canonical_unc_host("::zz"), None);
    }
}
