//! 应用内 WebDAV 引擎（只读基础：PROPFIND 枚举、配额探测、GET 下载）。
//! 凭据只在内存中交给 reqwest basic_auth，不写日志/状态；重定向禁用避免向其它主机泄露 Authorization。
use reqwest::blocking::Client;
use reqwest::header::{HeaderName, AUTHORIZATION, CONTENT_RANGE, RANGE};
use reqwest::Method;
use std::io::{Read, Write};
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quota {
    pub used: u64,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DavEntry {
    pub href: String,
    pub name: String,
    pub is_dir: bool,
    pub len: u64,
    pub modified: String,
}
#[derive(Debug, Clone, Default)]
pub struct DavListing {
    pub entries: Vec<DavEntry>,
    pub quota: Option<Quota>,
    pub quota_reason: Option<CapacityUnknownReason>,
}

#[derive(Debug)]
pub enum DavError {
    Url(String),
    Http(String),
    Status(u16),
    Xml(String),
    Io(String),
    TooLarge,
    /// 206 Content-Range 缺失/畸形/越界/错位，或响应体与声明长度不符。
    Protocol(String),
}
impl std::fmt::Display for DavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DavError {}
pub type Result<T> = std::result::Result<T, DavError>;

/// 流式上传的总超时：保留原 45 秒基础时间，并按至少 64 KiB/s 的有效进度放宽；额外等待最多 6 小时。
fn upload_timeout(len: u64) -> Duration {
    const BASE_SECS: u64 = 45;
    const MIN_RATE_BYTES_PER_SEC: u64 = 64 * 1024;
    const MAX_EXTRA_SECS: u64 = 6 * 60 * 60;
    let extra = (len / MIN_RATE_BYTES_PER_SEC).min(MAX_EXTRA_SECS);
    Duration::from_secs(BASE_SECS + extra)
}

pub struct DavClient {
    base: Url,
    client: Client,
    auth: String,
}

impl DavClient {
    pub fn new(base: &str, username: &str, password: &str) -> Result<Self> {
        let mut base = Url::parse(base).map_err(|e| DavError::Url(e.to_string()))?;
        if base.scheme() != "https" && base.scheme() != "http" {
            return Err(DavError::Url("仅支持 http/https".into()));
        }
        if !base.path().ends_with('/') {
            let p = format!("{}/", base.path());
            base.set_path(&p);
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(45))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 8 {
                    return attempt.stop();
                }
                let next = attempt.url();
                match attempt.previous().last() {
                    Some(prev)
                        if prev.host_str() == next.host_str()
                            && prev.port_or_known_default() == next.port_or_known_default()
                            && prev.scheme() == next.scheme() =>
                    {
                        attempt.follow()
                    }
                    _ => attempt.stop(),
                }
            }))
            .build()
            .map_err(|e| DavError::Http(e.to_string()))?;
        use base64::Engine as _;
        let auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"))
        );
        Ok(Self { base, client, auth })
    }
    pub fn resolve(&self, href: &str) -> Result<Url> {
        self.base
            .join(href)
            .map_err(|e| DavError::Url(e.to_string()))
    }
    /// 已归一为尾斜杠的只读基地址（不含凭据；DavClient 不暴露认证头）。
    pub fn base_url(&self) -> &Url {
        &self.base
    }
    fn request(&self, method: Method, url: &Url) -> reqwest::blocking::RequestBuilder {
        self.client
            .request(method, url.clone())
            .header(AUTHORIZATION, &self.auth)
    }
    /// 发送 PROPFIND（Depth 0/1）并解析条目与 RFC 4331 配额。服务端空配额返回 None。
    pub fn propfind(&self, url: &Url, depth: u32) -> Result<DavListing> {
        let body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:resourcetype/><d:getcontentlength/><d:getlastmodified/><d:quota-used-bytes/><d:quota-available-bytes/></d:prop></d:propfind>"#;
        let method = Method::from_bytes(b"PROPFIND").map_err(|e| DavError::Http(e.to_string()))?;
        let resp = self
            .request(method, url)
            .header(HeaderName::from_static("depth"), depth.to_string())
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body)
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if status != 207 {
            return Err(DavError::Status(status));
        }
        let text = resp.text().map_err(|e| DavError::Io(e.to_string()))?;
        parse_multistatus_for(&text, Some(url))
    }
    pub fn list_root(&self) -> Result<DavListing> {
        let u = self.base.clone();
        self.propfind(&u, 1)
    }
    pub fn quota(&self) -> Result<Option<Quota>> {
        Ok(self.list_root()?.quota)
    }
    /// 上传或覆盖文件（PUT）。仅 2xx 成功；HTTP 错误保留状态码供上层映射，不记录响应正文或凭据。
    pub fn put(&self, url: &Url, bytes: &[u8]) -> Result<()> {
        let resp = self
            .request(Method::PUT, url)
            .body(bytes.to_vec())
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(DavError::Status(status))
        }
    }
    /// 流式上传已知长度的内容（PUT + Content-Length），不在客户端聚合整个请求体。
    /// 供大文件从本地暂存文件直接读取发送；超时按长度放宽，避免慢速链路在整包上传中途被固定 45 秒截断。
    pub fn put_reader<R: Read + Send + 'static>(
        &self,
        url: &Url,
        reader: R,
        len: u64,
    ) -> Result<()> {
        let timeout = upload_timeout(len);
        let resp = self
            .request(Method::PUT, url)
            .timeout(timeout)
            .body(reqwest::blocking::Body::sized(reader, len))
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(DavError::Status(status))
        }
    }
    /// 创建集合（MKCOL）。仅 2xx 成功。
    pub fn mkcol(&self, url: &Url) -> Result<()> {
        let method = Method::from_bytes(b"MKCOL").map_err(|e| DavError::Http(e.to_string()))?;
        let resp = self
            .request(method, url)
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(DavError::Status(status))
        }
    }
    /// 删除资源（DELETE）。
    pub fn delete(&self, url: &Url) -> Result<()> {
        let resp = self
            .request(Method::DELETE, url)
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(DavError::Status(status))
        }
    }
    /// 重命名/移动（MOVE，目标必须同源，Overwrite: F）。
    pub fn move_to(&self, url: &Url, destination: &Url) -> Result<()> {
        self.move_to_ex(url, destination, false)
    }
    /// 重命名/移动；replace=true 时发送 Overwrite: T，否则 F。仅 2xx 成功。
    pub fn move_to_ex(&self, url: &Url, destination: &Url, replace: bool) -> Result<()> {
        if destination.scheme() != url.scheme()
            || destination.host_str() != url.host_str()
            || destination.port_or_known_default() != url.port_or_known_default()
        {
            return Err(DavError::Url("MOVE 目标必须同源".into()));
        }
        let method = Method::from_bytes(b"MOVE").map_err(|e| DavError::Http(e.to_string()))?;
        let overwrite = if replace { "T" } else { "F" };
        let resp = self
            .request(method, url)
            .header(HeaderName::from_static("destination"), destination.as_str())
            .header(HeaderName::from_static("overwrite"), overwrite)
            .send()
            .map_err(|e| DavError::Io(e.to_string()))?;
        let status = resp.status().as_u16();
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(DavError::Status(status))
        }
    }
    /// 读取完整资源（只读基础）。后续 WinFsp 层将改用 Range 分块。
    /// GET 跟随最多 8 次重定向；仅对原始同源请求附加 Authorization，跨主机 CDN 跳转自动剥离凭据。
    fn get_follow(&self, url: &Url, range: Option<String>) -> Result<reqwest::blocking::Response> {
        let origin = (
            url.scheme().to_string(),
            url.host_str().map(str::to_owned),
            url.port_or_known_default(),
        );
        let mut current = url.clone();
        for _ in 0..=8 {
            let same = current.scheme() == origin.0
                && current.host_str().map(str::to_owned) == origin.1
                && current.port_or_known_default() == origin.2;
            let mut rb = self.client.get(current.clone());
            if same {
                rb = rb.header(AUTHORIZATION, &self.auth);
            }
            if let Some(r) = range.as_deref() {
                rb = rb.header(RANGE, r);
            }
            let resp = rb.send().map_err(|e| DavError::Io(e.to_string()))?;
            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) {
                    current = current
                        .join(loc)
                        .map_err(|e| DavError::Url(e.to_string()))?;
                    continue;
                }
            }
            return Ok(resp);
        }
        Err(DavError::Http("GET 重定向次数过多".into()))
    }
    pub fn get(&self, url: &Url) -> Result<Vec<u8>> {
        let resp = self.get_follow(url, None)?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            return Err(DavError::Status(status));
        }
        let bytes = resp.bytes().map_err(|e| DavError::Io(e.to_string()))?;
        Ok(bytes.to_vec())
    }
    /// 有界完整读取：用于写路径加载旧内容/整体 PUT 前镜像。超过 max 立即拒绝，避免无界内存。
    pub fn get_bounded(&self, url: &Url, max: usize) -> Result<Vec<u8>> {
        use std::io::Read as _;
        let resp = self.get_follow(url, None)?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            return Err(DavError::Status(status));
        }
        if resp.content_length().is_some_and(|len| len > max as u64) {
            return Err(DavError::TooLarge);
        }
        let mut buf = Vec::new();
        resp.take(max as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| DavError::Io(e.to_string()))?;
        if buf.len() > max {
            return Err(DavError::TooLarge);
        }
        Ok(buf)
    }
    /// 将完整资源流式写入调用方提供的 writer，不把文件内容聚合到内存。
    /// 超过 max 字节即停止并返回 TooLarge；仅用于需要读取旧内容再改写的大文件暂存。
    pub fn get_to_writer<W: Write>(&self, url: &Url, writer: &mut W, max: u64) -> Result<u64> {
        let resp = self.get_follow(url, None)?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            return Err(DavError::Status(status));
        }
        if resp.content_length().is_some_and(|len| len > max) {
            return Err(DavError::TooLarge);
        }
        let copied = std::io::copy(&mut resp.take(max.saturating_add(1)), writer)
            .map_err(|e| DavError::Io(e.to_string()))?;
        if copied > max {
            return Err(DavError::TooLarge);
        }
        Ok(copied)
    }
    /// 有界范围读取。
    /// - 206：严格校验 Content-Range 的 bytes 单位、数字、起点==offset、end 不超请求上界、total>end；
    ///   以 expected+1 为硬上限流式读取，响应体短于/长于声明均为协议错误。服务器可返回合法的更短范围（短读）。
    /// - 200（服务端忽略 Range）：流式丢弃前 offset 字节，最多读取 length 字节；永不整包 resp.bytes()。
    pub fn get_range(&self, url: &Url, offset: u64, length: usize) -> Result<Vec<u8>> {
        if length == 0 {
            return Ok(Vec::new());
        }
        let end = offset.saturating_add(length as u64 - 1);
        let resp = self.get_follow(url, Some(format!("bytes={offset}-{end}")))?;
        let status = resp.status().as_u16();
        if status == 206 {
            let header = resp
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let mut reader = resp;
            return read_partial_206(&mut reader, offset, length, header.as_deref());
        }
        if status == 200 {
            let mut reader = resp;
            return stream_range_from_full(&mut reader, offset, length)
                .map_err(|error| DavError::Io(error.to_string()));
        }
        if status == 416 {
            return Ok(Vec::new());
        }
        Err(DavError::Status(status))
    }
}

/// 流式处理忽略 Range 的 200：只保留固定大小暂存块，跳过 offset 时不分配 O(offset) 内存。
fn stream_range_from_full<R: Read>(
    reader: &mut R,
    offset: u64,
    length: usize,
) -> std::io::Result<Vec<u8>> {
    let mut scratch = [0u8; 8192];
    let mut remaining_skip = offset;
    while remaining_skip > 0 {
        let want = remaining_skip.min(scratch.len() as u64) as usize;
        let read = reader.read(&mut scratch[..want])?;
        if read == 0 {
            // 实际资源在 offset 之前已 EOF：返回真正的空段，而不是错误地分配 offset 字节。
            return Ok(Vec::new());
        }
        remaining_skip -= read as u64;
    }
    let mut out = Vec::new();
    let mut remaining = length;
    while remaining > 0 {
        let want = remaining.min(scratch.len());
        let read = reader.read(&mut scratch[..want])?;
        if read == 0 {
            break;
        }
        out.extend_from_slice(&scratch[..read]);
        remaining -= read;
    }
    Ok(out)
}

fn strict_decimal_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}

/// 解析单段 206 Content-Range：`bytes <start>-<end>/<complete-length>`。
/// 要求完整长度是具体数字（不接受 `*`），start/end/total 全部为纯 ASCII 十进制。
fn parse_content_range(value: &str) -> std::result::Result<(u64, u64, u64), String> {
    let mut parts = value.split_ascii_whitespace();
    let unit = parts.next().ok_or_else(|| "缺少范围单位".to_owned())?;
    let spec = parts.next().ok_or_else(|| "缺少范围数值".to_owned())?;
    if parts.next().is_some() || !unit.eq_ignore_ascii_case("bytes") {
        return Err("范围单位不是 bytes 或含多余字段".to_owned());
    }
    let (range, total_text) = spec
        .split_once('/')
        .ok_or_else(|| "缺少完整长度".to_owned())?;
    let (start_text, end_text) = range
        .split_once('-')
        .ok_or_else(|| "缺少起止范围".to_owned())?;
    let start = strict_decimal_u64(start_text).ok_or_else(|| "起点不是合法 u64".to_owned())?;
    let end = strict_decimal_u64(end_text).ok_or_else(|| "终点不是合法 u64".to_owned())?;
    let total = strict_decimal_u64(total_text).ok_or_else(|| "完整长度不是合法 u64".to_owned())?;
    if start > end {
        return Err("起点大于终点".to_owned());
    }
    if total <= end {
        return Err("完整长度不大于终点".to_owned());
    }
    Ok((start, end, total))
}

fn protocol_error(message: &str) -> DavError {
    DavError::Protocol(message.to_owned())
}

/// 校验并读取 206 响应体。返回长度 = Content-Range 声明长度；若服务器只返回合法更短范围，则为真实短读。
fn read_partial_206<R: Read>(
    reader: &mut R,
    offset: u64,
    length: usize,
    content_range: Option<&str>,
) -> Result<Vec<u8>> {
    let header = content_range.ok_or_else(|| protocol_error("206 缺少 Content-Range"))?;
    let (start, end, _total) = parse_content_range(header)
        .map_err(|reason| DavError::Protocol(format!("206 Content-Range 无效：{reason}")))?;
    if start != offset {
        return Err(protocol_error("206 Content-Range 起点与请求偏移不一致"));
    }
    if length == 0 {
        return Err(protocol_error("206 响应对应零长度请求"));
    }
    let requested_end = offset
        .checked_add(length as u64 - 1)
        .ok_or_else(|| protocol_error("请求范围上界溢出"))?;
    if end > requested_end {
        return Err(protocol_error("206 Content-Range 超出请求范围"));
    }
    let expected_len = end - start + 1;
    let cap = usize::try_from(expected_len).unwrap_or(usize::MAX);
    let mut out = Vec::with_capacity(cap.min(64 * 1024));
    // 只允许比声明多读 1 字节用于识别超长；绝不把任意大响应收集到内存。
    let limit = expected_len.saturating_add(1);
    reader
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|error| DavError::Io(error.to_string()))?;
    let actual = out.len() as u64;
    if actual > expected_len {
        return Err(protocol_error("206 响应体超过 Content-Range 声明长度"));
    }
    if actual < expected_len {
        return Err(protocol_error("206 响应体短于 Content-Range 声明长度"));
    }
    Ok(out)
}

fn is_dav(node: roxmltree::Node<'_, '_>, local: &str) -> bool {
    node.is_element()
        && node.tag_name().namespace() == Some("DAV:")
        && node.tag_name().name() == local
}
fn dav_child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    local: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children().find(|child| is_dav(*child, local))
}
/// 只接受纯文本/注释混合的 DAV 元素内容；嵌套元素不当作可拼接文本，避免把畸形 XML 误认成合法数字。
fn dav_element_text(node: roxmltree::Node<'_, '_>) -> Option<String> {
    let mut text = String::new();
    for child in node.children() {
        if child.is_text() {
            if let Some(part) = child.text() {
                text.push_str(part);
            }
        } else if child.is_element() {
            return None;
        }
    }
    Some(text)
}
fn text_of(node: roxmltree::Node<'_, '_>, tag: &str) -> Option<String> {
    dav_child(node, tag)
        .and_then(dav_element_text)
        .map(|s| s.trim_matches(|c: char| c.is_ascii_whitespace()).to_owned())
}
fn parse_u64_text(node: roxmltree::Node<'_, '_>, tag: &str) -> Option<u64> {
    text_of(node, tag).and_then(|s| parse_ascii_u64(&s))
}
fn parse_ascii_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}
fn percent_decode(input: &str) -> String {
    let b = input.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}
fn normalized_url_path(url: &Url) -> Vec<u8> {
    let mut path = percent_decode_bytes(url.path());
    while path.len() > 1 && path.last() == Some(&b'/') {
        path.pop();
    }
    path
}
/// DAV 配额根目标：href 解析后必须与本次请求同源且路径相同（仅容忍集合的尾斜杠差异）。
fn href_matches_target(href: &str, target: &Url) -> bool {
    let Ok(resolved) = target.join(href) else {
        return false;
    };
    resolved.scheme() == target.scheme()
        && resolved.host_str() == target.host_str()
        && resolved.port_or_known_default() == target.port_or_known_default()
        && normalized_url_path(&resolved) == normalized_url_path(target)
}
fn is_success_status(status: &str) -> bool {
    let mut parts = status.split_ascii_whitespace();
    let Some(version) = parts.next() else {
        return false;
    };
    let Some(code) = parts.next() else {
        return false;
    };
    if !version.starts_with("HTTP/") || code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    matches!(code.parse::<u16>(), Ok(200..=299))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuotaValue {
    /// 元素完全缺失。
    Absent,
    /// 元素存在，但去除首尾 ASCII 空白后为空。
    Empty,
    Valid(u64),
    /// 非纯 ASCII 数字、含嵌套元素或超出 u64。
    Invalid,
}
fn quota_value(node: Option<roxmltree::Node<'_, '_>>) -> QuotaValue {
    let Some(node) = node else {
        return QuotaValue::Absent;
    };
    let Some(raw) = dav_element_text(node) else {
        return QuotaValue::Invalid;
    };
    let trimmed = raw.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() {
        QuotaValue::Empty
    } else if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        match trimmed.parse::<u64>() {
            Ok(value) => QuotaValue::Valid(value),
            Err(_) => QuotaValue::Invalid,
        }
    } else {
        QuotaValue::Invalid
    }
}
fn propstat_quota_node<'a, 'input>(
    propstat: roxmltree::Node<'a, 'input>,
    local: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    // 只检查该 propstat 下直接 DAV:prop 的直接 DAV 子元素，不能从其它状态或其它响应借值。
    propstat
        .children()
        .filter(|child| is_dav(*child, "prop"))
        .find_map(|prop| dav_child(prop, local))
}

/// 仅评估根 DAV:response 的所有成功 DAV:propstat。
/// Known 必须由同一个成功 propstat 的同一 DAV:prop 下两项合法值组成；
/// 不同 propstat 的 used/available 绝不拼接，按原因规则给出 NotProvided / Incomplete / Invalid。
fn evaluate_root_quota(root: Option<roxmltree::Node<'_, '_>>) -> CapacityReport {
    let Some(root) = root else {
        return CapacityReport::Unknown {
            reason: CapacityUnknownReason::NotProvided,
        };
    };
    let mut valid_used = false;
    let mut valid_available = false;
    let mut any_nonempty = false;
    for propstat in root.children().filter(|node| is_dav(*node, "propstat")) {
        let Some(status) = dav_child(propstat, "status")
            .and_then(dav_element_text)
            .map(|s| s.trim_matches(|c: char| c.is_ascii_whitespace()).to_owned())
        else {
            continue;
        };
        if !is_success_status(&status) {
            continue;
        }
        let used = quota_value(propstat_quota_node(propstat, "quota-used-bytes"));
        let available = quota_value(propstat_quota_node(propstat, "quota-available-bytes"));
        if matches!(used, QuotaValue::Valid(_)) {
            valid_used = true;
        }
        if matches!(available, QuotaValue::Valid(_)) {
            valid_available = true;
        }
        if matches!(used, QuotaValue::Valid(_) | QuotaValue::Invalid) {
            any_nonempty = true;
        }
        if matches!(available, QuotaValue::Valid(_) | QuotaValue::Invalid) {
            any_nonempty = true;
        }
        if let (QuotaValue::Valid(used_bytes), QuotaValue::Valid(free_bytes)) = (used, available) {
            if let Some(total_bytes) = used_bytes.checked_add(free_bytes) {
                if total_bytes > 0 {
                    return CapacityReport::Known {
                        total_bytes,
                        free_bytes,
                        used_bytes,
                    };
                }
            }
        }
    }
    let reason = if valid_used && valid_available {
        // 两边都有合法数字但没有同一个成功 propstat 的有效配对（被拆散、溢出或总和为 0）。
        CapacityUnknownReason::Invalid
    } else if valid_used || valid_available {
        // 仅一边有效；另一边缺失、空或非法。
        CapacityUnknownReason::Incomplete
    } else if any_nonempty {
        // 有非空内容但没有任何有效数字。
        CapacityUnknownReason::Invalid
    } else {
        // 两属性都缺失，或都为空（含一缺失一空）。
        CapacityUnknownReason::NotProvided
    };
    CapacityReport::Unknown { reason }
}

/// 解析 207 Multi-Status（无请求目标时以首个直接 DAV:response 为根目标，便于纯函数调用/兼容旧单测）。
pub fn parse_multistatus(xml: &str) -> Result<DavListing> {
    parse_multistatus_for(xml, None)
}

/// 解析 207 Multi-Status；配额只取与 target 请求匹配的根资源。所有相关元素严格属于 DAV: 命名空间。
pub fn parse_multistatus_for(xml: &str, target: Option<&Url>) -> Result<DavListing> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| DavError::Xml(e.to_string()))?;
    let root_element = doc.root_element();
    if !is_dav(root_element, "multistatus") {
        return Err(DavError::Xml("根元素不是 DAV:multistatus".to_owned()));
    }
    let responses: Vec<_> = root_element
        .children()
        .filter(|node| is_dav(*node, "response"))
        .collect();
    let mut out = DavListing::default();
    for resp in &responses {
        let href = text_of(*resp, "href").unwrap_or_default();
        let propstat = resp
            .children()
            .filter(|node| is_dav(*node, "propstat"))
            .find(|node| {
                dav_child(*node, "status")
                    .and_then(dav_element_text)
                    .is_some_and(|status| {
                        is_success_status(status.trim_matches(|c: char| c.is_ascii_whitespace()))
                    })
            })
            .and_then(|node| dav_child(node, "prop"))
            .unwrap_or(*resp);
        let is_dir = propstat
            .descendants()
            .any(|node| is_dav(node, "collection"));
        let len = parse_u64_text(propstat, "getcontentlength").unwrap_or(0);
        let modified = text_of(propstat, "getlastmodified").unwrap_or_default();
        let mut name = text_of(propstat, "displayname").unwrap_or_default();
        if name.is_empty() {
            let trimmed = href.trim_end_matches('/');
            name = trimmed.rsplit('/').next().unwrap_or("").to_string();
            name = percent_decode(&name);
        }
        out.entries.push(DavEntry {
            href,
            name,
            is_dir,
            len,
            modified,
        });
    }
    let root_response = match target {
        Some(target_url) => responses.iter().copied().find(|resp| {
            text_of(*resp, "href").is_some_and(|href| href_matches_target(&href, target_url))
        }),
        None => responses.first().copied(),
    };
    match evaluate_root_quota(root_response) {
        CapacityReport::Known {
            total_bytes,
            free_bytes,
            used_bytes,
        } => {
            let _ = free_bytes;
            out.quota = Some(Quota {
                used: used_bytes,
                total: total_bytes,
            });
        }
        CapacityReport::Unknown { reason } => out.quota_reason = Some(reason),
    }
    Ok(out)
}

/// 2A 容量未知原因。WebClientMode 仅供回退模式使用，WinFsp 引擎不会产生该原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityUnknownReason {
    NotProvided,
    Incomplete,
    Invalid,
    WebClientMode,
}
/// 2A 容量策略：只有同一成功 propstat 同时给出合法 used 与 available、checked_add 成功且 total>0 才报告真实容量；
/// 其余情况明确未知，绝不回退到本地盘或伪造占位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityReport {
    Known {
        total_bytes: u64,
        free_bytes: u64,
        used_bytes: u64,
    },
    Unknown {
        reason: CapacityUnknownReason,
    },
}
impl CapacityReport {
    pub fn from_quota(quota: Option<Quota>) -> Self {
        match quota {
            Some(q) if q.total > 0 => Self::Known {
                total_bytes: q.total,
                free_bytes: q.total.saturating_sub(q.used),
                used_bytes: q.used,
            },
            Some(_) => Self::Unknown {
                reason: CapacityUnknownReason::Invalid,
            },
            None => Self::Unknown {
                reason: CapacityUnknownReason::NotProvided,
            },
        }
    }
    pub fn from_listing(listing: &DavListing) -> Self {
        if listing.quota.is_some() {
            Self::from_quota(listing.quota.clone())
        } else {
            Self::Unknown {
                reason: listing
                    .quota_reason
                    .unwrap_or(CapacityUnknownReason::NotProvided),
            }
        }
    }
    /// 面向用户的真实容量文案；未知时按 2A 固定文案，不显示任何本地盘或猜测数字。
    pub fn display_text(self) -> String {
        match self {
            Self::Known {
                total_bytes,
                free_bytes,
                used_bytes,
            } => format!(
                "容量：总计 {}，已用 {}，可用 {}",
                fmt_bytes(total_bytes),
                fmt_bytes(used_bytes),
                fmt_bytes(free_bytes)
            ),
            Self::Unknown {
                reason: CapacityUnknownReason::WebClientMode,
            } => "容量未知（WebClient 兼容模式不读取服务端配额）".to_owned(),
            Self::Unknown { .. } => "容量未知（服务端未提供配额）".to_owned(),
        }
    }
    /// 兼容旧名称；内容与 display_text 一致。
    pub fn explorer_text(self) -> String {
        self.display_text()
    }
    /// ADR-0003 §5.3：仅 Known 返回 true；Unknown 一律 false（t7 集成补充的冻结方法）。
    pub fn is_known(self) -> bool {
        matches!(self, Self::Known { .. })
    }
}
fn fmt_bytes(bytes: u64) -> String {
    const U: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.2} {}", U[i])
}
#[cfg(test)]
mod tests {
    use super::*;
    const XML: &str = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:displayname>root</D:displayname><D:resourcetype><D:collection/></D:resourcetype><D:quota-used-bytes>1000</D:quota-used-bytes><D:quota-available-bytes>9000</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/dav/hello%20world.txt</D:href><D:propstat><D:prop><D:displayname/><D:resourcetype/><D:getcontentlength>5</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
    #[test]
    fn parses_entries_and_real_quota() {
        let l = parse_multistatus(XML).unwrap();
        assert_eq!(
            l.quota,
            Some(Quota {
                used: 1000,
                total: 10000
            })
        );
        assert_eq!(l.entries.len(), 2);
        assert!(l.entries[0].is_dir);
        assert_eq!(l.entries[1].name, "hello world.txt");
        assert_eq!(l.entries[1].len, 5);
    }
    #[test]
    fn empty_quota_is_unknown_not_zero() {
        let xml = XML.replace(">1000<", "><").replace(">9000<", "><");
        let l = parse_multistatus(&xml).unwrap();
        assert_eq!(l.quota, None);
    }
    #[test]
    fn capacity_policy_never_fakes_unknown() {
        assert_eq!(
            CapacityReport::from_quota(None),
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }
        );
        assert_eq!(
            CapacityReport::from_quota(Some(Quota { used: 1, total: 0 })),
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::Invalid
            }
        );
        let r = CapacityReport::from_quota(Some(Quota {
            used: 1024,
            total: 4096,
        }));
        assert_eq!(
            r,
            CapacityReport::Known {
                total_bytes: 4096,
                free_bytes: 3072,
                used_bytes: 1024
            }
        );
        let t = r.display_text();
        assert_eq!(t, "容量：总计 4.00 KiB，已用 1.00 KiB，可用 3.00 KiB");
        assert_eq!(r.explorer_text(), t);
        assert_eq!(
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }
            .display_text(),
            "容量未知（服务端未提供配额）"
        );
        assert_eq!(
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::Incomplete
            }
            .display_text(),
            "容量未知（服务端未提供配额）"
        );
        assert_eq!(
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::Invalid
            }
            .display_text(),
            "容量未知（服务端未提供配额）"
        );
        assert_eq!(
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::WebClientMode
            }
            .display_text(),
            "容量未知（WebClient 兼容模式不读取服务端配额）"
        );
    }
    #[test]
    fn quota_reason_distinguishes_missing_only_one_invalid_and_zero() {
        let l = parse_multistatus(XML).unwrap();
        assert_eq!(
            CapacityReport::from_listing(&l),
            CapacityReport::Known {
                total_bytes: 10000,
                free_bytes: 9000,
                used_bytes: 1000
            }
        );
        let no = xml_without_quota();
        let l = parse_multistatus(&no).unwrap();
        assert_eq!(l.quota_reason, Some(CapacityUnknownReason::NotProvided));
        assert_eq!(
            CapacityReport::from_listing(&l),
            CapacityReport::Unknown {
                reason: CapacityUnknownReason::NotProvided
            }
        );
        let only_one = XML.replace(
            "<D:quota-available-bytes>9000</D:quota-available-bytes>",
            "",
        );
        let l = parse_multistatus(&only_one).unwrap();
        assert_eq!(l.quota_reason, Some(CapacityUnknownReason::Incomplete));
        // ADR-0003 §6.1：一值有效、另一值为空或非法 -> 仅一个有效 -> Incomplete。
        let empty = XML.replace(">9000<", "><");
        let l = parse_multistatus(&empty).unwrap();
        assert_eq!(l.quota, None);
        assert_eq!(l.quota_reason, Some(CapacityUnknownReason::Incomplete));
        let bad = XML.replace(">9000<", ">nine-thousand<");
        assert_eq!(
            parse_multistatus(&bad).unwrap().quota_reason,
            Some(CapacityUnknownReason::Incomplete)
        );
        let zero = XML.replace(">1000<", ">0<").replace(">9000<", ">0<");
        let l = parse_multistatus(&zero).unwrap();
        assert_eq!(l.quota, None);
        assert_eq!(l.quota_reason, Some(CapacityUnknownReason::Invalid));
        let overflow = XML
            .replace(">1000<", ">18446744073709551615<")
            .replace(">9000<", ">1<");
        let l = parse_multistatus(&overflow).unwrap();
        assert_eq!(l.quota, None);
        assert_eq!(l.quota_reason, Some(CapacityUnknownReason::Invalid));
    }
    fn xml_without_quota() -> String {
        XML.replace("<D:quota-used-bytes>1000</D:quota-used-bytes>", "")
            .replace(
                "<D:quota-available-bytes>9000</D:quota-available-bytes>",
                "",
            )
    }
    #[test]
    fn quota_requires_both_values() {
        let xml = XML.replace(
            "<D:quota-available-bytes>9000</D:quota-available-bytes>",
            "<D:quota-available-bytes></D:quota-available-bytes>",
        );
        assert_eq!(parse_multistatus(&xml).unwrap().quota, None);
    }

    fn root_dav(props: &str) -> String {
        format!(
            r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#
        )
    }
    fn quota_props(used: Option<&str>, available: Option<&str>) -> String {
        let mut props = String::new();
        if let Some(value) = used {
            props.push_str(&format!("<D:quota-used-bytes>{value}</D:quota-used-bytes>"));
        }
        if let Some(value) = available {
            props.push_str(&format!(
                "<D:quota-available-bytes>{value}</D:quota-available-bytes>"
            ));
        }
        props
    }
    fn report_for(xml: &str) -> CapacityReport {
        CapacityReport::from_listing(&parse_multistatus(xml).unwrap())
    }
    fn unknown(reason: CapacityUnknownReason) -> CapacityReport {
        CapacityReport::Unknown { reason }
    }

    #[test]
    fn quota_value_table_strict_ascii_and_reason_classification() {
        use CapacityUnknownReason::{Incomplete, Invalid, NotProvided};
        struct Case {
            used: Option<&'static str>,
            avail: Option<&'static str>,
            expected: CapacityReport,
        }
        let known = |total_bytes, used_bytes, free_bytes| CapacityReport::Known {
            total_bytes,
            used_bytes,
            free_bytes,
        };
        let cases = [
            Case {
                used: Some("100"),
                avail: Some("20"),
                expected: known(120, 100, 20),
            },
            Case {
                used: Some("0"),
                avail: Some("20"),
                expected: known(20, 0, 20),
            },
            Case {
                used: Some("100"),
                avail: Some("0"),
                expected: known(100, 100, 0),
            },
            Case {
                used: Some(" 100 \t"),
                avail: Some("\n20\r"),
                expected: known(120, 100, 20),
            },
            Case {
                used: Some("00"),
                avail: Some("020"),
                expected: known(20, 0, 20),
            },
            Case {
                used: Some("18446744073709551615"),
                avail: Some("0"),
                expected: known(u64::MAX, u64::MAX, 0),
            },
            Case {
                used: Some("0"),
                avail: Some("0"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("18446744073709551615"),
                avail: Some("1"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("+100"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("-1"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("100"),
                avail: Some("1.5"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("1e2"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("10 0"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("１００"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("18446744073709551616"),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("100"),
                avail: Some(""),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some(""),
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("100"),
                avail: None,
                expected: unknown(Incomplete),
            },
            Case {
                used: None,
                avail: Some("9000"),
                expected: unknown(Incomplete),
            },
            Case {
                used: Some("abc"),
                avail: None,
                expected: unknown(Invalid),
            },
            Case {
                used: None,
                avail: Some("abc"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("abc"),
                avail: Some(""),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("+100"),
                avail: Some("-1"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("18446744073709551616"),
                avail: Some("18446744073709551616"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some("1.5"),
                avail: Some("2.5"),
                expected: unknown(Invalid),
            },
            Case {
                used: Some(""),
                avail: Some(""),
                expected: unknown(NotProvided),
            },
            Case {
                used: Some(" \t\n"),
                avail: Some(" \r"),
                expected: unknown(NotProvided),
            },
            Case {
                used: Some(""),
                avail: None,
                expected: unknown(NotProvided),
            },
            Case {
                used: None,
                avail: Some(""),
                expected: unknown(NotProvided),
            },
            Case {
                used: None,
                avail: None,
                expected: unknown(NotProvided),
            },
        ];
        for case in cases {
            let xml = root_dav(&quota_props(case.used, case.avail));
            let listing = parse_multistatus(&xml).unwrap();
            let got = CapacityReport::from_listing(&listing);
            assert_eq!(
                got, case.expected,
                "used={:?} available={:?}",
                case.used, case.avail
            );
            if let CapacityReport::Unknown { reason } = got {
                assert_eq!(listing.quota_reason, Some(reason));
                assert_eq!(listing.quota, None);
            } else {
                assert_eq!(listing.quota_reason, None);
            }
            // 相同文本改用其它前缀/默认命名空间也必须识别（按命名空间 URI，不按字面前缀）。
            let default_ns = xml
                .replace("D:multistatus", "multistatus")
                .replace("xmlns:D=", "xmlns=")
                .replace("<D:", "<")
                .replace("</D:", "</");
            assert_eq!(
                report_for(&default_ns),
                case.expected,
                "default namespace used={:?} available={:?}",
                case.used,
                case.avail
            );
        }
    }

    #[test]
    fn foreign_namespace_quota_and_wrong_status_are_never_authoritative() {
        let foreign = r#"<D:multistatus xmlns:D="DAV:" xmlns:X="urn:not-dav"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><X:quota-used-bytes>100</X:quota-used-bytes><X:quota-available-bytes>9000</X:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(foreign),
            unknown(CapacityUnknownReason::NotProvided)
        );
        let no_ns = r#"<multistatus><response><href>/dav/</href><propstat><prop><quota-used-bytes>100</quota-used-bytes><quota-available-bytes>9000</quota-available-bytes></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"#;
        assert!(matches!(parse_multistatus(no_ns), Err(DavError::Xml(_))));
        let one_dav_one_foreign = r#"<D:multistatus xmlns:D="DAV:" xmlns:X="urn:not-dav"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:quota-used-bytes>100</D:quota-used-bytes><X:quota-available-bytes>9000</X:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(one_dav_one_foreign),
            unknown(CapacityUnknownReason::Incomplete)
        );
        // 只有失败的 propstat 携带配额：不得采用，按根资源成功属性缺失处理。
        let failed = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:quota-used-bytes>100</D:quota-used-bytes><D:quota-available-bytes>9000</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 400 Bad Request</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(failed),
            unknown(CapacityUnknownReason::NotProvided)
        );
        // 一项在 400、一项在 200：只采用同一成功 propstat，绝不跨状态拼接。
        let mixed_status = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:quota-used-bytes>100</D:quota-used-bytes></D:prop><D:status>HTTP/1.1 400 Bad Request</D:status></D:propstat><D:propstat><D:prop><D:quota-available-bytes>9000</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(mixed_status),
            unknown(CapacityUnknownReason::NotProvided)
        );
        let mixed_200 = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:quota-used-bytes>100</D:quota-used-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:quota-available-bytes>9000</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(mixed_200),
            unknown(CapacityUnknownReason::Incomplete)
        );
    }

    #[test]
    fn root_target_only_ignores_child_collection_quotas() {
        let target = Url::parse("https://dav.example.test/webdav/").unwrap();
        let root_absent_child_valid = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/webdav/child/</D:href><D:propstat><D:prop><D:quota-used-bytes>111</D:quota-used-bytes><D:quota-available-bytes>222</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        let listing = parse_multistatus_for(root_absent_child_valid, Some(&target)).unwrap();
        assert_eq!(listing.quota, None);
        assert_eq!(
            listing.quota_reason,
            Some(CapacityUnknownReason::NotProvided)
        );
        assert_eq!(
            listing.entries.len(),
            1,
            "子项元数据仍可用于目录枚举，但配额不属于根"
        );

        let root_valid_child_conflict = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>https://dav.example.test/webdav/</D:href><D:propstat><D:prop><D:quota-used-bytes>1000</D:quota-used-bytes><D:quota-available-bytes>9000</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/webdav/child/</D:href><D:propstat><D:prop><D:quota-used-bytes>99999</D:quota-used-bytes><D:quota-available-bytes>1</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for_target(root_valid_child_conflict, &target),
            CapacityReport::Known {
                total_bytes: 10000,
                free_bytes: 9000,
                used_bytes: 1000
            }
        );

        let root_invalid_child_valid = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/webdav/</D:href><D:propstat><D:prop><D:quota-used-bytes>bad</D:quota-used-bytes><D:quota-available-bytes>also-bad</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/webdav/child/</D:href><D:propstat><D:prop><D:quota-used-bytes>111</D:quota-used-bytes><D:quota-available-bytes>222</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for_target(root_invalid_child_valid, &target),
            unknown(CapacityUnknownReason::Invalid)
        );

        let child_first_root_valid = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/webdav/child/</D:href><D:propstat><D:prop><D:quota-used-bytes>111</D:quota-used-bytes><D:quota-available-bytes>222</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response><D:response><D:href>/webdav/</D:href><D:propstat><D:prop><D:quota-used-bytes>10</D:quota-used-bytes><D:quota-available-bytes>20</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for_target(child_first_root_valid, &target),
            CapacityReport::Known {
                total_bytes: 30,
                free_bytes: 20,
                used_bytes: 10
            },
            "目标 href 定位根，而非盲取首个响应"
        );
        // 根 href 可无尾斜杠、可带等价百分号编码；其它源/其它路径不匹配。
        let variants = [
            "/webdav",
            "https://dav.example.test/webdav",
            "https://dav.example.test/%77ebdav/",
        ];
        for href in variants {
            let xml = root_valid_child_conflict.replace("https://dav.example.test/webdav/", href);
            assert_eq!(
                report_for_target(&xml, &target),
                CapacityReport::Known {
                    total_bytes: 10000,
                    free_bytes: 9000,
                    used_bytes: 1000
                },
                "href={href}"
            );
        }
    }
    fn report_for_target(xml: &str, target: &Url) -> CapacityReport {
        CapacityReport::from_listing(&parse_multistatus_for(xml, Some(target)).unwrap())
    }

    #[test]
    fn successful_propstat_grouping_requires_same_propstat_for_pair() {
        // 第一个 200 propstat 只有普通属性，第二个 200 才同时含两项配额：必须扫描所有成功 propstat。
        let later_pair = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:displayname>root</D:displayname></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:quota-used-bytes>40</D:quota-used-bytes><D:quota-available-bytes>60</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(
            report_for(later_pair),
            CapacityReport::Known {
                total_bytes: 100,
                free_bytes: 60,
                used_bytes: 40
            }
        );
        // 两项有效值分处两个 200 propstat：不得拼接成 Known；两边都有合法数字却无同组有效配对 -> Invalid。
        let split = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/dav/</D:href><D:propstat><D:prop><D:quota-used-bytes>40</D:quota-used-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:quota-available-bytes>60</D:quota-available-bytes></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        assert_eq!(report_for(split), unknown(CapacityUnknownReason::Invalid));
        // 两项同处一个 200 propstat，但各自被包在嵌套的非属性元素中：不得从后代借用。
        let nested = root_dav("<D:other><D:quota-used-bytes>40</D:quota-used-bytes><D:quota-available-bytes>60</D:quota-available-bytes></D:other>");
        assert_eq!(
            report_for(&nested),
            unknown(CapacityUnknownReason::NotProvided)
        );
    }

    struct SyntheticReader {
        pos: u64,
        total: u64,
        max_chunk: usize,
    }
    impl Read for SyntheticReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.total || buf.is_empty() {
                return Ok(0);
            }
            let count = usize::try_from((self.total - self.pos).min(buf.len() as u64))
                .unwrap_or(buf.len())
                .min(self.max_chunk);
            for (i, byte) in buf[..count].iter_mut().enumerate() {
                *byte = ((self.pos + i as u64) % 251) as u8;
            }
            self.pos += count as u64;
            Ok(count)
        }
    }

    #[test]
    fn ignored_range_status_200_streams_bounded_over_virtual_large_resource() {
        // 8 GiB 虚拟资源、512 MiB 跳过区，底层每次只产出小分块，不实际分配大缓冲区。
        let total = 8u64 * 1024 * 1024 * 1024;
        let offset = 512u64 * 1024 * 1024 + 137;
        let length = 4097usize;
        let mut reader = SyntheticReader {
            pos: 0,
            total,
            max_chunk: 4096,
        };
        let got = stream_range_from_full(&mut reader, offset, length).unwrap();
        assert_eq!(got.len(), length, "只返回请求长度，不收集完整 8 GiB 响应");
        for (i, byte) in got.iter().enumerate() {
            assert_eq!(*byte, ((offset + i as u64) % 251) as u8, "第 {i} 字节错位");
        }
        assert_eq!(
            reader.pos,
            offset + length as u64,
            "读到 length 即停止，不继续消费资源尾部"
        );

        // 声称的虚拟资源极大但实际很快 EOF：必须在 offset 之前识别短响应并返回空，不分配 O(offset) 内存。
        let mut tiny = SyntheticReader {
            pos: 0,
            total: 100,
            max_chunk: 7,
        };
        let got = stream_range_from_full(&mut tiny, u64::MAX - 5, 4096).unwrap();
        assert!(got.is_empty());
        assert_eq!(tiny.pos, 100);

        // 超过 offset 后实际不足 length：合法短读，仅返回真实可用字节。
        let mut short = SyntheticReader {
            pos: 0,
            total: 200_003,
            max_chunk: 8192,
        };
        let got = stream_range_from_full(&mut short, 200_000, 4097).unwrap();
        assert_eq!(got.len(), 3);
        for (i, byte) in got.iter().enumerate() {
            assert_eq!(*byte, ((200_000 + i as u64) % 251) as u8);
        }
    }

    struct Chunked<'a> {
        inner: &'a [u8],
        pos: usize,
        chunk: usize,
    }
    impl Read for Chunked<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.inner.len() {
                return Ok(0);
            }
            let count = buf.len().min(self.chunk).min(self.inner.len() - self.pos);
            buf[..count].copy_from_slice(&self.inner[self.pos..self.pos + count]);
            self.pos += count;
            Ok(count)
        }
    }
    fn partial(header: Option<&str>, body: &[u8], offset: u64, length: usize) -> Result<Vec<u8>> {
        read_partial_206(
            &mut Chunked {
                inner: body,
                pos: 0,
                chunk: 3,
            },
            offset,
            length,
            header,
        )
    }
    fn is_protocol<T: std::fmt::Debug>(result: Result<T>) -> bool {
        matches!(result, Err(DavError::Protocol(_)))
    }

    #[test]
    fn partial_content_206_strictly_validates_range_and_body() {
        // 正常 Range（分块到达）：声明与响应体精确相等。
        assert_eq!(
            partial(Some("bytes 10-14/100"), b"HELLO", 10, 5).unwrap(),
            b"HELLO"
        );
        // 合法更短范围：服务器只返回请求范围内可用的一部分，且声明/响应体一致 -> 真实短读。
        assert_eq!(
            partial(Some("bytes 10-12/100"), b"abc", 10, 20).unwrap(),
            b"abc"
        );
        // 错位起点
        assert!(is_protocol(partial(
            Some("bytes 11-14/100"),
            b"HELLO",
            10,
            5
        )));
        // 超长：声明 end 超出请求上界
        assert!(is_protocol(partial(
            Some("bytes 10-15/100"),
            b"HELLO!",
            10,
            5
        )));
        // 超长：声明在请求范围内，但实际响应体多出字节
        assert!(is_protocol(partial(
            Some("bytes 10-14/100"),
            b"HELLO!",
            10,
            5
        )));
        // 短 206：响应体少于 Content-Range 声明长度（截断/不完整）必须明确报错
        let err = partial(Some("bytes 10-14/100"), b"HEL", 10, 5).unwrap_err();
        assert!(matches!(err, DavError::Protocol(_)));
        // 缺失/畸形 Content-Range、单位、完整长度、符号/小数/空白数字、total<=end
        for header in [
            None,
            Some("bytes 10-14/*"),
            Some("items 10-14/100"),
            Some("bytes +10-14/100"),
            Some("bytes 10-+14/100"),
            Some("bytes 10-14/+100"),
            Some("bytes 10-14/100 extra"),
            Some("bytes 10.0-14/100"),
            Some("bytes 10-14/14"),
            Some("bytes 14-10/100"),
            Some("bytes10-14/100"),
        ] {
            assert!(
                is_protocol(partial(header, b"HELLO", 10, 5)),
                "header={header:?}"
            );
        }
        // 单位大小写按 HTTP token 规则接受，数字仍严格。
        assert_eq!(
            partial(Some("Bytes 10-14/100"), b"HELLO", 10, 5).unwrap(),
            b"HELLO"
        );
    }

    /// 一个只服务单次 GET 的最小回环 HTTP 服务器；返回实际收到的请求文本供断言 Range/Authorization 头。
    fn one_shot_http(
        response_head: String,
        body: Vec<u8>,
    ) -> (Url, std::thread::JoinHandle<String>) {
        use std::io::Write;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let request_text = String::from_utf8_lossy(&request).into_owned();
            stream.write_all(response_head.as_bytes()).unwrap();
            // 分块写出响应体；客户端提前停止（200 只取所需 length）导致的 BrokenPipe 是预期行为。
            for chunk in body.chunks(1024) {
                if stream.write_all(chunk).is_err() {
                    break;
                }
            }
            let _ = stream.flush();
            request_text
        });
        (
            Url::parse(&format!("http://{address}/dav/")).unwrap(),
            handle,
        )
    }

    #[test]
    fn get_range_over_real_loopback_http_supports_206_and_bounded_200_fallback() {
        let base_url = |url: &Url, name: &str| url.join(name).unwrap();
        // 1) 正常 206 Range 路径（经实际 reqwest 响应读取与头解析）。
        let (base, server) = one_shot_http(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 6-11/17\r\nContent-Length: 6\r\nConnection: close\r\n\r\n".into(),
            b"webdav".to_vec(),
        );
        let client = DavClient::new(base.as_str(), "synthetic-user", "synthetic-pw").unwrap();
        let got = client
            .get_range(&base_url(&base, "file.txt"), 6, 6)
            .unwrap();
        assert_eq!(got, b"webdav");
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /dav/file.txt "));
        assert!(request.contains("range: bytes=6-11"));
        assert!(request.contains("authorization: basic "));

        // 2) 服务端忽略 Range 返回 200：流式跳过 100000 字节后仅取 1024 字节，绝不整包读取 200000 字节体。
        let mut body = vec![0u8; 200_000];
        for (i, byte) in body.iter_mut().enumerate() {
            *byte = ((i * 7 + 3) % 251) as u8;
        }
        let expected: Vec<u8> = body[100_000..101_024].to_vec();
        let (base, server) = one_shot_http(
            "HTTP/1.1 200 OK\r\nContent-Length: 200000\r\nConnection: close\r\n\r\n".into(),
            body,
        );
        let client = DavClient::new(base.as_str(), "synthetic-user", "synthetic-pw").unwrap();
        let got = client
            .get_range(&base_url(&base, "large.bin"), 100_000, 1024)
            .unwrap();
        assert_eq!(got.len(), 1024);
        assert_eq!(got, expected);
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(
            request.contains("range: bytes=100000-101023"),
            "客户端仍应发出精确 Range 请求"
        );

        // 3) 206 错位经真实 HTTP 路径返回 Protocol 错误，而非把错位字节交给上层。
        let (base, server) = one_shot_http(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 7-9/17\r\nContent-Length: 3\r\nConnection: close\r\n\r\n".into(),
            b"bad".to_vec(),
        );
        let client = DavClient::new(base.as_str(), "synthetic-user", "synthetic-pw").unwrap();
        assert!(matches!(
            client.get_range(&base_url(&base, "shift.bin"), 6, 3),
            Err(DavError::Protocol(_))
        ));
        let _ = server.join();
    }
}
