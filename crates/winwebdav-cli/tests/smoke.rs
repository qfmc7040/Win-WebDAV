//! CLI exe 黑盒冒烟：验证版本首行兼容、stdout 许可与第三方声明、退出码与 stdout/stderr 分流。

use std::process::Command;

const WINFSP_COPYRIGHT_SENTENCE: &str =
    "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos";
const WINFSP_REPOSITORY_URL: &str = "https://github.com/winfsp/winfsp";
const LICENSE_BRIEF: &str =
    "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。";

#[test]
fn version_keeps_first_line_exact_appends_license_notice_and_exits_zero() {
    let expected_first = format!("winwebdav-cli {}", env!("CARGO_PKG_VERSION"));
    let url_line = format!("WinFsp 仓库：{WINFSP_REPOSITORY_URL}");
    let mut outputs: Vec<String> = Vec::new();
    for flag in ["--version", "-V"] {
        let output = Command::new(env!("CARGO_BIN_EXE_winwebdav-cli"))
            .arg(flag)
            .output()
            .expect("winwebdav-cli binary must be runnable");
        assert_eq!(output.status.code(), Some(0), "flag {flag}");
        let stdout = String::from_utf8(output.stdout).expect("stdout must be UTF-8");
        assert!(
            stdout.ends_with('\n'),
            "flag {flag}: stdout must end with LF"
        );
        let mut lines = stdout.lines();
        // 首行保持旧脚本可解析的精确格式；许可通知另起行，不混入版本首行。
        assert_eq!(lines.next(), Some(expected_first.as_str()), "flag {flag}");
        assert_eq!(
            lines.next(),
            Some(""),
            "flag {flag}: blank separator after version"
        );
        let remaining: Vec<&str> = lines.collect();
        assert!(
            remaining.contains(&WINFSP_COPYRIGHT_SENTENCE),
            "flag {flag}: exact WinFsp copyright line"
        );
        assert!(
            remaining.contains(&url_line.as_str()),
            "flag {flag}: exact WinFsp repository link line"
        );
        assert_eq!(
            stdout.matches(WINFSP_COPYRIGHT_SENTENCE).count(),
            1,
            "flag {flag}"
        );
        assert_eq!(
            stdout.matches(WINFSP_REPOSITORY_URL).count(),
            1,
            "flag {flag}"
        );
        for needle in [
            LICENSE_BRIEF,
            "WinWebDAV 自身源码采用 MIT 许可证",
            "LGPL-3.0-only",
            "winfsp 与 winfsp-sys",
            "GPLv3 + FLOSS 例外",
            "不能将整个二进制描述为仅 MIT",
        ] {
            assert!(stdout.contains(needle), "flag {flag}: missing {needle:?}");
        }
        assert!(
            !stdout.contains("全部 MIT"),
            "flag {flag}: binary must not be described as all-MIT"
        );
        assert!(
            output.stderr.is_empty(),
            "flag {flag}: stderr must be empty, got {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        outputs.push(stdout);
    }
    assert_eq!(
        outputs[0], outputs[1],
        "--version and -V must print identical output"
    );
}
