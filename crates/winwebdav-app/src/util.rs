//! 与 Win32 无关的小工具：宽字符串、ASCII 空白裁剪、显示文本净化。

/// 转为以 NUL 结尾的 UTF-16 缓冲区，用于 Win32 的 PCWSTR 参数。
///
/// 输入中的内嵌 NUL 会让 Win32 在此处截断；这些字符串只用于显示或控件文本，
/// 不用于文件路径或安全判定。
pub fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 只去掉首尾 ASCII 空白：空格、TAB、CR、LF、VT、FF（与 ADR §8.4 一致）。
pub fn trim_ascii_ws(text: &str) -> &str {
    text.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0b' | '\x0c'))
}

/// 把任意文本压成可安全嵌入单行中文提示的形式：
/// 控制字符（含 CR/LF/TAB 与其他 Unicode 控制符）替换为空格，避免伪造新行或隐藏内容。
pub fn sanitize_inline(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// 把内部用 LF 分行的状态文本转换为多行 EDIT 控件显示需要的 CRLF。
pub fn to_edit_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '\r' => {}
            '\n' => out.push_str("\r\n"),
            '\t' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// 尽力清零一段 UTF-16 缓冲（读取密码后使用）。
pub fn wipe_u16(buf: &mut [u16]) {
    for unit in buf.iter_mut() {
        // SAFETY: unit 是有效且对齐的可写 u16；volatile 写避免被优化删除。
        unsafe { std::ptr::write_volatile(unit, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_wide_appends_nul_and_encodes_chinese() {
        let w = to_wide("W:");
        assert_eq!(w, vec![b'W' as u16, b':' as u16, 0]);
        let w = to_wide("连接");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(w.len(), 3);
        assert!(w[0] > 0x7f);
    }

    #[test]
    fn trim_ascii_ws_matches_adr_set() {
        assert_eq!(trim_ascii_ws(" \t\r\n\x0b\x0cabc \t"), "abc");
        assert_eq!(trim_ascii_ws("\u{3000}abc\u{3000}"), "\u{3000}abc\u{3000}");
        assert_eq!(trim_ascii_ws("   "), "");
    }

    #[test]
    fn sanitize_inline_removes_control_characters() {
        assert_eq!(sanitize_inline("a\r\nb\tc\u{0007}d"), "a  b c d");
        assert_eq!(sanitize_inline("正常名称"), "正常名称");
    }

    #[test]
    fn edit_text_uses_crlf_and_strips_bare_cr() {
        assert_eq!(
            to_edit_text("第一行\n第二行\r\n第三行"),
            "第一行\r\n第二行\r\n第三行"
        );
        assert_eq!(to_edit_text("a\tb\u{0008}c"), "a b c");
    }

    #[test]
    fn wipe_u16_zeroes_all_units() {
        let mut buf = [0x0041u16, 0x4e2d, 0xd83d, 0xde00];
        wipe_u16(&mut buf);
        assert_eq!(buf, [0, 0, 0, 0]);
    }
}
