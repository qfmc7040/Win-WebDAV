//! URL 规范化与校验（纯函数，不联网、不解析 DNS、不读取系统代理）。

use std::net::Ipv6Addr;

use crate::error::{CoreError, CoreResult, ErrorCode};

/// 规范化 WebDAV 地址。纯函数：不解析 DNS、不联网、不读取系统代理；成功返回规范化 URL。
///
/// 规则严格按 ADR-0001 §8.4：
/// 1. 仅接受 ASCII 可见字符，先去首尾六种 ASCII 空白；非 ASCII、内部空白、控制字符或空串为 InvalidUrl。
/// 2. http/https 大小写不敏感；其他带 :// 的合法协议 scheme 为 UnsupportedScheme；无 :// 时默认补 https://。
/// 3. authority 非空且不含 @（禁止 userinfo）。
/// 4. 主机支持小写 ASCII DNS 名、点分十进制 IPv4、方括号 IPv6；DNS 标签合规；IPv6 用标准压缩形式。
/// 5. 端口必须为 1..=65535 的纯十进制数字；省略与协议默认端口均不输出，其他去前导零后保留。
/// 6. 路径只允许 RFC 3986 pchar 与 /，百分号转义规范化十六进制为大写，其他字符（含 ? #）为 InvalidUrl。
/// 7. 任一段解码后为 . 或 .. 时拒绝（不做路径穿越消解）。
/// 8. 根路径保持 /；非根路径删除末尾一个或多个 /；连续内部斜杠保持原样。
pub fn normalize_url(input: &str) -> CoreResult<String> {
    let trimmed = input.trim_matches(is_trimmed_ascii_whitespace);
    if trimmed.is_empty() {
        return Err(invalid_url("地址不能为空。"));
    }
    if !trimmed.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err(invalid_url(
            "仅接受 ASCII 可见字符；请去掉空白、控制字符或非 ASCII 字符（中文域名或路径请使用 punycode/百分号编码）。",
        ));
    }

    let (scheme, rest): (&str, &str) = if trimmed.len() >= 8
        && trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        ("https", &trimmed[8..])
    } else if trimmed.len() >= 7
        && trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        ("http", &trimmed[7..])
    } else if let Some(position) = trimmed.find("://") {
        if looks_like_scheme(&trimmed[..position]) {
            return Err(CoreError::new(
                ErrorCode::UnsupportedScheme,
                "不支持的地址协议：仅支持 http:// 或 https://，请检查地址前缀。",
            ));
        }
        return Err(invalid_url("协议写法无法识别。"));
    } else {
        ("https", trimmed)
    };

    if rest.contains('?') || rest.contains('#') {
        return Err(invalid_url("不允许包含查询串（?）或片段（#）。"));
    }

    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let raw_path = &rest[authority_end..];
    if authority.is_empty() {
        return Err(invalid_url("缺少主机名。"));
    }
    if authority.contains('@') {
        return Err(invalid_url(
            "不允许在地址中包含用户名或密码（@）；凭据只能通过独立的用户名与密码字段提供。",
        ));
    }

    let (host, port) = parse_authority(authority)?;
    let path = normalize_path(raw_path)?;

    let default_port = if scheme == "http" { 80 } else { 443 };
    let port_suffix = match port {
        Some(value) if value != default_port => format!(":{value}"),
        _ => String::new(),
    };
    Ok(format!("{scheme}://{host}{port_suffix}{path}"))
}

fn invalid_url(reason: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidUrl, format!("WebDAV 地址无效：{reason}"))
}

fn is_trimmed_ascii_whitespace(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c')
}

fn looks_like_scheme(candidate: &str) -> bool {
    let bytes = candidate.as_bytes();
    match bytes.split_first() {
        Some((first, rest)) => {
            first.is_ascii_alphabetic()
                && rest
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        }
        None => false,
    }
}

fn parse_authority(authority: &str) -> CoreResult<(String, Option<u16>)> {
    if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open
            .find(']')
            .ok_or_else(|| invalid_url("IPv6 主机地址缺少右方括号。"))?;
        let inside = &after_open[..close];
        let after = &after_open[close + 1..];
        if inside.is_empty() || inside.contains('%') {
            return Err(invalid_url("IPv6 主机地址不合法或包含不支持的 zone id。"));
        }
        let address: Ipv6Addr = inside
            .parse()
            .map_err(|_| invalid_url("IPv6 主机地址不合法。"))?;
        let port = parse_port_suffix(after)?;
        return Ok((format!("[{address}]"), port));
    }

    if authority.contains('[') || authority.contains(']') {
        return Err(invalid_url("主机名中的方括号只能用于合法的 IPv6 字面量。"));
    }

    let (host, port_text) = match authority.split_once(':') {
        Some((host, port)) => {
            if port.contains(':') {
                return Err(invalid_url(
                    "主机名或端口格式不合法（IPv6 地址必须使用方括号）。",
                ));
            }
            (host, Some(port))
        }
        None => (authority, None),
    };
    validate_host(host)?;
    let port = match port_text {
        Some(text) => Some(parse_port(text)?),
        None => None,
    };
    Ok((host.to_ascii_lowercase(), port))
}

fn parse_port_suffix(suffix: &str) -> CoreResult<Option<u16>> {
    if suffix.is_empty() {
        return Ok(None);
    }
    match suffix.strip_prefix(':') {
        Some(digits) => Ok(Some(parse_port(digits)?)),
        None => Err(invalid_url("IPv6 主机地址后只允许紧跟冒号与端口号。")),
    }
}

fn parse_port(digits: &str) -> CoreResult<u16> {
    if digits.is_empty() {
        return Err(invalid_url("端口号不能为空。"));
    }
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_url("端口号必须是纯十进制数字。"));
    }
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() || significant.len() > 5 {
        return Err(invalid_url("端口号必须在 1 到 65535 之间。"));
    }
    let value: u32 = significant
        .parse()
        .map_err(|_| invalid_url("端口号必须在 1 到 65535 之间。"))?;
    if (1..=65535).contains(&value) {
        Ok(value as u16)
    } else {
        Err(invalid_url("端口号必须在 1 到 65535 之间。"))
    }
}

/// 校验 ASCII DNS 名（点分标签）或点分十进制 IPv4 字面量；IPv4 字面量同时满足 DNS 标签语法。
fn validate_host(host: &str) -> CoreResult<()> {
    let bytes = host.as_bytes();
    if bytes.is_empty() || bytes.len() > 253 {
        return Err(invalid_url("主机名称为空或总长度超过 253 个字符。"));
    }
    for label in host.split('.') {
        let label_bytes = label.as_bytes();
        if label_bytes.is_empty() || label_bytes.len() > 63 {
            return Err(invalid_url("主机名标签为空或超过 63 个字符。"));
        }
        if label_bytes[0] == b'-' || label_bytes[label_bytes.len() - 1] == b'-' {
            return Err(invalid_url("主机名标签不能以连字符开头或结尾。"));
        }
        if !label_bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            return Err(invalid_url(
                "主机名只允许 ASCII 字母、数字、连字符与点分隔标签。",
            ));
        }
    }
    Ok(())
}

fn normalize_path(raw_path: &str) -> CoreResult<String> {
    if raw_path.is_empty() {
        return Ok(String::from("/"));
    }
    let bytes = raw_path.as_bytes();
    let mut normalized = String::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' {
            if index + 2 >= bytes.len() {
                return Err(invalid_url("路径中的百分号转义不完整。"));
            }
            let high = hex_value(bytes[index + 1]);
            let low = hex_value(bytes[index + 2]);
            if high.is_none() || low.is_none() {
                return Err(invalid_url("路径中的百分号转义必须为两位十六进制数字。"));
            }
            normalized.push('%');
            normalized.push(bytes[index + 1].to_ascii_uppercase() as char);
            normalized.push(bytes[index + 2].to_ascii_uppercase() as char);
            index += 3;
        } else if is_path_byte(byte) {
            normalized.push(byte as char);
            index += 1;
        } else {
            return Err(invalid_url("路径包含不允许的字符。"));
        }
    }

    for segment in normalized.split('/') {
        if decodes_to_dot_segment(segment) {
            return Err(invalid_url(
                "路径不允许包含点段（. 或 ..）及其百分号编码形式。",
            ));
        }
    }

    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        Ok(String::from("/"))
    } else {
        Ok(trimmed.to_owned())
    }
}

fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
                | b'/'
        )
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decodes_to_dot_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    let is_dot_segment = decoded.as_slice() == b"." || decoded.as_slice() == b"..";
    // ADR §8.4 标准样例明确要求 https://example.com/a%2e%2e/b 返回 INVALID_URL：
    // 含百分号转义且解码后以点结尾的段（如 a%2e%2e）同样拒绝；无转义的普通名称（如 a..b）不受影响。
    let encoded_trailing_dot = segment.contains('%') && decoded.ends_with(b".");
    is_dot_segment || encoded_trailing_dot
}
