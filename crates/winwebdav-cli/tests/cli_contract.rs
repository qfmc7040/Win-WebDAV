//! CLI 黑盒契约测试：仅覆盖不会调用真实 WNet 挂载/断开的路径（帮助、版本、用法错误、
//! 核心前置校验错误、HTTP 警告、stdin/env 输入编码错误、隔离 APPDATA 下缺失配置）。
//! 每个用例使用独立临时 APPDATA，测试结束自动清理；不读写真实用户配置、不触碰真实映射。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "winwebdav-cli-contract-{tag}-{}-{nanos}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).expect("create isolated APPDATA root");
        Self { root }
    }

    fn appdata(&self) -> &Path {
        &self.root
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_winwebdav-cli"));
        command.env("APPDATA", self.appdata());
        // 新版本默认数据目录为安装目录 data\；测试将同一隔离目录显式指向旧契约使用的
        // APPDATA\WinWebDAV，避免共享构建目录 target\debug\data 导致用例互相污染。
        command.env("WINWEBDAV_DATA_DIR", self.appdata().join("WinWebDAV"));
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command()
            .args(args)
            .output()
            .expect("spawn winwebdav-cli")
    }

    fn run_bytes_stdin(&self, args: &[&str], input: &[u8]) -> Output {
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn winwebdav-cli with piped stdin");
        {
            let mut stdin = child.stdin.take().expect("piped stdin handle");
            stdin.write_all(input).expect("write synthetic stdin bytes");
            // stdin 在作用域结束时关闭，向子进程发送 EOF。
        }
        child.wait_with_output().expect("wait for winwebdav-cli")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout must be UTF-8")
}

fn stderr_text(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr must be UTF-8")
}

fn assert_no_ansi(text: &str) {
    assert!(
        !text.contains('\u{001b}'),
        "output must not contain ANSI escapes: {text:?}"
    );
}

// 独立于被测源码的字面量：黑盒逐字符核对实际 stdout 的 WinFsp 完整版权句与官方仓库链接。
const WINFSP_COPYRIGHT_SENTENCE: &str =
    "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos";
const WINFSP_REPOSITORY_URL: &str = "https://github.com/winfsp/winfsp";
const LICENSE_BRIEF: &str =
    "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。";

fn assert_license_notice(text: &str, context: &str) {
    let lines: Vec<&str> = text.lines().collect();
    let url_line = format!("WinFsp 仓库：{WINFSP_REPOSITORY_URL}");
    assert_eq!(
        lines
            .iter()
            .filter(|line| **line == WINFSP_COPYRIGHT_SENTENCE)
            .count(),
        1,
        "{context}: full WinFsp copyright sentence must appear once as its own exact line"
    );
    assert_eq!(
        lines.iter().filter(|line| **line == url_line).count(),
        1,
        "{context}: WinFsp repository URL must appear once on its own labelled line"
    );
    assert_eq!(
        text.matches(WINFSP_COPYRIGHT_SENTENCE).count(),
        1,
        "{context}: copyright sentence exactly once in total"
    );
    assert_eq!(
        text.matches(WINFSP_REPOSITORY_URL).count(),
        1,
        "{context}: repository URL exactly once in total"
    );
    for needle in [
        "许可与第三方声明：",
        LICENSE_BRIEF,
        "WinFsp 是独立的第三方组件（GPLv3 + FLOSS 例外）",
        "官方 WinFsp 2.2",
        "静态链接",
        "不能将整个二进制描述为仅 MIT",
        "THIRD-PARTY-NOTICES.txt",
        "LICENSE",
    ] {
        assert!(
            text.contains(needle),
            "{context}: missing {needle:?} in {text:?}"
        );
    }
    assert!(
        !text.contains("全部 MIT"),
        "{context}: must not claim everything is MIT"
    );
}

fn assert_usage_failure(output: &Output, context: &str) {
    assert_eq!(output.status.code(), Some(2), "{context}: status");
    assert!(
        output.stdout.is_empty(),
        "{context}: stdout must be empty on failure"
    );
    let stderr = stderr_text(output);
    assert!(
        stderr.starts_with("ERROR\tUSAGE\t"),
        "{context}: stderr must be ERROR<TAB>USAGE<TAB>..., got {stderr:?}"
    );
    assert!(stderr.ends_with('\n'), "{context}: stderr must end with LF");
    assert_eq!(
        stderr.matches('\n').count(),
        1,
        "{context}: exactly one stderr line, got {stderr:?}"
    );
    assert_eq!(
        stderr.matches('\t').count(),
        2,
        "{context}: only the two field separators may be tabs"
    );
    assert_no_ansi(&stderr);
}

fn assert_core_failure(output: &Output, expected_code: &str, context: &str) -> String {
    assert_eq!(output.status.code(), Some(1), "{context}: status");
    assert!(
        output.stdout.is_empty(),
        "{context}: stdout must be empty on failure"
    );
    let stderr = stderr_text(output);
    let prefix = format!("ERROR\t{expected_code}\t");
    assert!(
        stderr.starts_with(&prefix),
        "{context}: expected {prefix:?}, got {stderr:?}"
    );
    assert!(stderr.ends_with('\n'), "{context}: stderr must end with LF");
    assert_eq!(
        stderr.matches('\n').count(),
        1,
        "{context}: exactly one stderr line, got {stderr:?}"
    );
    assert_eq!(
        stderr.matches('\t').count(),
        2,
        "{context}: only the two field separators may be tabs"
    );
    assert_no_ansi(&stderr);
    let message = stderr[prefix.len()..].trim_end_matches('\n');
    assert!(!message.is_empty(), "{context}: message must be non-empty");
    stderr
}

#[test]
fn top_level_help_lists_complete_contract_and_has_no_stderr() {
    let sandbox = Sandbox::new("help");
    let long_help = sandbox.run(&["--help"]);
    assert_eq!(long_help.status.code(), Some(0));
    assert!(long_help.stderr.is_empty());
    let text = stdout_text(&long_help);
    assert!(text.ends_with('\n'));
    assert_no_ansi(&text);
    // 评审 BLK-02：四个帮助入口实际 stdout 均须含完整 WinFsp 版权句、仓库链接与准确 MIT/LGPL 说明。
    assert_license_notice(&text, "top-level help");
    for needle in [
        "list",
        "mount",
        "unmount",
        "--username",
        "--profile",
        "--drive",
        "--password-stdin",
        "--password-env",
        "--allow-http",
        "--help",
        "--version",
        "WARNING",
        "INSECURE_HTTP",
        "stdin",
        "环境变量",
        "DPAPI",
        "退出码",
        "ERROR",
        "USAGE",
        "INVALID_URL",
        "AUTHENTICATION_FAILED",
        "SAVED_PASSWORD_UNAVAILABLE",
        "dav.example.com",
        "p_0123456789abcdef",
        "managed",
        "external",
        "--password",
        "-p",
    ] {
        assert!(text.contains(needle), "help must document {needle:?}");
    }
    for exit_code in ["0", "1", "2"] {
        assert!(
            text.contains(exit_code),
            "help must mention exit code {exit_code}"
        );
    }
    assert!(
        !text.contains("123pan"),
        "help must not mention real service or credentials"
    );

    let short_help = sandbox.run(&["-h"]);
    assert_eq!(short_help.status.code(), Some(0));
    assert!(short_help.stderr.is_empty());
    assert_eq!(short_help.stdout, long_help.stdout, "-h must match --help");

    let mount_help = sandbox.run(&["mount", "--help"]);
    assert_eq!(mount_help.status.code(), Some(0));
    assert!(mount_help.stderr.is_empty());
    assert_eq!(
        stdout_text(&mount_help),
        text,
        "mount --help must show mount usage (full help)"
    );

    let mount_short_help = sandbox.run(&["mount", "-h"]);
    assert_eq!(mount_short_help.status.code(), Some(0));
    assert_eq!(mount_short_help.stdout, long_help.stdout);
}

#[test]
fn version_flags_keep_exact_first_line_append_license_notice_and_reject_extra_arguments() {
    let sandbox = Sandbox::new("version");
    let expected_first = format!("winwebdav-cli {}", env!("CARGO_PKG_VERSION"));
    let mut outputs: Vec<String> = Vec::new();
    for flag in ["--version", "-V"] {
        let output = sandbox.run(&[flag]);
        assert_eq!(output.status.code(), Some(0));
        assert!(
            output.stderr.is_empty(),
            "{flag}: version notice belongs to stdout only"
        );
        let stdout = stdout_text(&output);
        assert_no_ansi(&stdout);
        assert!(stdout.ends_with('\n'), "{flag}: stdout must end with LF");
        let mut lines = stdout.lines();
        // 保守兼容：首行仍是且仅是旧脚本解析的 winwebdav-cli <版本>；BLK-02 通知另起行。
        assert_eq!(
            lines.next(),
            Some(expected_first.as_str()),
            "{flag}: version first line changed"
        );
        assert_eq!(
            lines.next(),
            Some(""),
            "{flag}: a blank separator line must follow version"
        );
        assert_license_notice(&stdout, flag);
        // 版权句/链接不得混入版本首行。
        assert!(!expected_first.contains("WinFsp"));
        assert!(!stdout
            .replacen(&expected_first, "", 1)
            .contains(&expected_first));
        outputs.push(stdout);
        // --version 不接受任何额外参数或与其他开关混用；失败 stdout 必须为空。
        for extra in [
            vec![flag, "extra"],
            vec![flag, "--help"],
            vec![flag, "-h"],
            vec![flag, "--mode", "winfsp"],
        ] {
            let output = sandbox.run(&extra);
            assert_usage_failure(&output, &format!("args {extra:?}"));
        }
    }
    assert_eq!(
        outputs[0], outputs[1],
        "--version and -V must print identical version + notice"
    );
}

#[test]
fn usage_errors_exit_2_with_empty_stdout_and_single_stderr_line() {
    let sandbox = Sandbox::new("usage");
    let cases: &[&[&str]] = &[
        &[],
        &["bogus"],
        &["--unknown"],
        &["-x"],
        &["--help", "extra"],
        &["-h", "list"],
        &["list", "extra"],
        &["list", "--help"],
        &["list", "--allow-http"],
        &["unmount"],
        &["unmount", "W:", "extra"],
        &["unmount", "--help"],
        &["unmount", "-h"],
        &["mount"],
        &["mount", "--username", "alice"],
        &["mount", "https://example.com/dav"],
        &[
            "mount",
            "https://example.com/dav",
            "extra",
            "--username",
            "alice",
        ],
        &["mount", "--profile"],
        &[
            "mount",
            "--profile",
            "p_0123456789abcdef",
            "https://example.com/dav",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--profile",
            "p_0123456789abcdef",
        ],
        &[
            "mount",
            "--profile",
            "p_0123456789abcdef",
            "--username",
            "alice",
        ],
        &[
            "mount",
            "--profile",
            "p_0123456789abcdef",
            "--profile",
            "p_fedcba9876543210",
        ],
        &["mount", "https://example.com/dav", "--username"],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "--allow-http",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--username",
            "bob",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--drive",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--drive",
            "W:",
            "--drive",
            "X:",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-env",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-stdin",
            "--password-env",
            "WINWEBDAV_TEST_PASSWORD",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-env",
            "WINWEBDAV_TEST_PASSWORD",
            "--password-stdin",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-stdin",
            "--password-stdin",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-env",
            "A",
            "--password-env",
            "B",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--allow-http",
            "--allow-http",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--allow-http=yes",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-stdin=1",
        ],
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--unknown",
            "--allow-http",
        ],
        &["mount", "--help", "extra"],
        &["mount", "--profile", "p_0123456789abcdef", "-h"],
    ];
    for args in cases {
        let output = sandbox.run(args);
        assert_usage_failure(&output, &format!("args {args:?}"));
    }
    assert!(
        fs::read_dir(sandbox.appdata())
            .expect("appdata readable")
            .next()
            .is_none(),
        "usage errors must not create state"
    );
}

#[test]
fn unknown_password_options_never_echo_the_following_sentinel() {
    let sandbox = Sandbox::new("sentinel");
    let sentinel = "CLI-CONTRACT-SENTINEL-pw-9f3a-!@#";
    let inline_password_option = format!("--password={sentinel}");
    let cases: Vec<Vec<&str>> = vec![
        vec![
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password",
            sentinel,
        ],
        vec![
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "-p",
            sentinel,
        ],
        vec![
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            inline_password_option.as_str(),
        ],
        vec!["--password", sentinel],
        vec!["list", "--password", sentinel],
        vec!["unmount", "--password", sentinel, "W:"],
    ];
    for args in &cases {
        let output = sandbox.run(args);
        assert_usage_failure(&output, "unknown password option");
        assert!(!stdout_text(&output).contains(sentinel));
        assert!(
            !stderr_text(&output).contains(sentinel),
            "stderr must not echo sentinel for {args:?}"
        );
    }
}

#[test]
fn core_preflight_errors_exit_1_with_stable_codes_and_do_not_touch_state() {
    let sandbox = Sandbox::new("core-errors");
    let cases: &[(&[&str], &str)] = &[
        (
            &["mount", "ftp://example.com/dav", "--username", "alice"],
            "UNSUPPORTED_SCHEME",
        ),
        (
            &["mount", "file:///C:/dav", "--username", "alice"],
            "UNSUPPORTED_SCHEME",
        ),
        (&["mount", "", "--username", "alice"], "INVALID_URL"),
        (
            &["mount", "https://example.com/a/../b", "--username", "alice"],
            "INVALID_URL",
        ),
        (
            &["mount", "http://example.com/dav", "--username", "alice"],
            "INSECURE_HTTP_NOT_ALLOWED",
        ),
        (
            &["mount", "HTTP://Example.COM:80/dav", "--username", "alice"],
            "INSECURE_HTTP_NOT_ALLOWED",
        ),
        (
            &["mount", "https://example.com/dav", "--username", "   "],
            "INVALID_CREDENTIALS",
        ),
        (
            &["mount", "https://example.com/dav", "--username", "\t\r\n"],
            "INVALID_CREDENTIALS",
        ),
        (
            &[
                "mount",
                "https://example.com/dav",
                "--username",
                "alice",
                "--drive",
                "C:",
            ],
            "INVALID_DRIVE_LETTER",
        ),
        (
            &[
                "mount",
                "https://example.com/dav",
                "--username",
                "alice",
                "--drive",
                "WW",
            ],
            "INVALID_DRIVE_LETTER",
        ),
        (
            &[
                "mount",
                "https://example.com/dav",
                "--username",
                "alice",
                "--drive",
                "",
            ],
            "INVALID_DRIVE_LETTER",
        ),
        (&["unmount", "C:"], "INVALID_DRIVE_LETTER"),
        (&["unmount", "not-a-drive"], "INVALID_DRIVE_LETTER"),
        (&["unmount", ""], "INVALID_DRIVE_LETTER"),
    ];
    for (args, expected_code) in cases {
        let output = sandbox.run(args);
        let stderr = assert_core_failure(&output, expected_code, &format!("args {args:?}"));
        if *expected_code == "INSECURE_HTTP_NOT_ALLOWED"
            || *expected_code == "INVALID_URL"
            || *expected_code == "UNSUPPORTED_SCHEME"
        {
            assert!(
                !stderr.contains("WARNING"),
                "must not warn about insecure HTTP before explicit allow: {stderr:?}"
            );
        }
    }
    // userinfo 中的合成哨兵不得出现在错误中。
    let secret_url = "https://alice:CLI-URL-SENTINEL-pw@example.com/dav";
    let output = sandbox.run(&["mount", secret_url, "--username", "alice"]);
    let stderr = assert_core_failure(&output, "INVALID_URL", "userinfo URL");
    assert!(!stderr.contains("CLI-URL-SENTINEL-pw"));
    assert!(!stderr.contains("alice:"));
    assert!(
        fs::read_dir(sandbox.appdata())
            .expect("appdata readable")
            .next()
            .is_none(),
        "preflight core errors must not create state"
    );
}

#[test]
fn allowed_http_warns_once_on_stderr_before_core_failure_and_never_pollutes_stdout() {
    let sandbox = Sandbox::new("http-warning");
    // 空白用户名在调用后端前即失败，因此该用例不会触发真实网络或挂载。
    let output = sandbox.run(&[
        "mount",
        "HTTP://Example.COM:80/dav/",
        "--username",
        "   ",
        "--allow-http",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "failed mount must leave stdout empty"
    );
    let stderr = stderr_text(&output);
    assert_no_ansi(&stderr);
    assert!(stderr.ends_with('\n'));
    let mut lines = stderr.split_terminator('\n');
    let warning = lines.next().expect("warning line");
    let error = lines.next().expect("error line");
    assert!(
        lines.next().is_none(),
        "only warning + error expected: {stderr:?}"
    );
    assert!(
        warning.starts_with("WARNING\tINSECURE_HTTP\t"),
        "warning prefix: {warning:?}"
    );
    assert_eq!(warning.matches('\t').count(), 2);
    assert!(
        warning.contains("明文 HTTP") && warning.contains("密码") && warning.contains("可信网络")
    );
    assert!(
        error.starts_with("ERROR\tINVALID_CREDENTIALS\t"),
        "error line: {error:?}"
    );
    assert_eq!(
        stderr.matches("WARNING\tINSECURE_HTTP\t").count(),
        1,
        "warning exactly once"
    );
    assert!(fs::read_dir(sandbox.appdata())
        .expect("appdata readable")
        .next()
        .is_none());
}

#[test]
fn https_or_denied_or_invalid_url_with_allow_http_never_prints_warning() {
    let sandbox = Sandbox::new("no-warning");
    for args in [
        [
            "mount",
            "https://example.com/dav",
            "--username",
            "   ",
            "--allow-http",
        ]
        .as_slice(),
        ["mount", "HTTP://example.com/dav", "--username", "   "].as_slice(),
        [
            "mount",
            "ftp://example.com/dav",
            "--username",
            "   ",
            "--allow-http",
        ]
        .as_slice(),
        ["mount", "not a url", "--username", "   ", "--allow-http"].as_slice(),
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.status.code(), Some(1), "args {args:?}");
        assert!(output.stdout.is_empty());
        let stderr = stderr_text(&output);
        assert!(stderr.starts_with("ERROR\t"), "args {args:?}: {stderr:?}");
        assert!(
            !stderr.contains("WARNING"),
            "no insecure-http warning expected for {args:?}: {stderr:?}"
        );
        assert_eq!(stderr.matches('\n').count(), 1);
    }
}

#[test]
fn missing_password_environment_variable_is_usage_error_2_without_echo() {
    let sandbox = Sandbox::new("env-missing");
    let variable = "WINWEBDAV_CLI_CONTRACT_SURELY_MISSING_ENV_9F3A";
    let output = sandbox
        .command()
        .env_remove(variable)
        .args([
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-env",
            variable,
        ])
        .output()
        .expect("spawn");
    assert_usage_failure(&output, "missing env");
    let stderr = stderr_text(&output);
    assert!(stderr.contains("环境变量"));
    assert!(!stderr.contains(variable));
    // 空环境变量名同样只是用法错误，不进入核心。
    let empty_name = sandbox
        .command()
        .args([
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-env",
            "",
        ])
        .output()
        .expect("spawn");
    assert_usage_failure(&empty_name, "empty env name");
}

#[test]
fn invalid_utf8_stdin_is_usage_error_2_and_bytes_are_not_echoed_or_passed_to_backend() {
    let sandbox = Sandbox::new("stdin-invalid");
    let mut input = b"CLI-STDIN-INVALID-SENTINEL-".to_vec();
    input.extend_from_slice(&[0xff, 0xfe, 0x80, 0xc3, 0x28]);
    let output = sandbox.run_bytes_stdin(
        &[
            "mount",
            "https://example.com/dav",
            "--username",
            "alice",
            "--password-stdin",
        ],
        &input,
    );
    assert_usage_failure(&output, "invalid utf8 stdin");
    let stderr = stderr_text(&output);
    assert!(stderr.contains("UTF-8"));
    assert!(!stderr.contains("CLI-STDIN-INVALID-SENTINEL"));
    assert!(!stdout_text(&output).contains("CLI-STDIN-INVALID-SENTINEL"));
    assert!(
        fs::read_dir(sandbox.appdata())
            .expect("appdata readable")
            .next()
            .is_none(),
        "input encoding failure must not create state"
    );
}

#[test]
fn config_mode_missing_profile_returns_profile_not_found_without_warning_or_fallback() {
    let sandbox = Sandbox::new("profile-missing");
    let output = sandbox.run(&["mount", "--profile", "p_0123456789abcdef", "--allow-http"]);
    assert_core_failure(&output, "PROFILE_NOT_FOUND", "missing profile");
    assert!(!stderr_text(&output).contains("WARNING"));
    assert!(fs::read_dir(sandbox.appdata())
        .expect("appdata readable")
        .next()
        .is_none());
    // 带显式密码覆写时同样要能报告缺失配置（不会调用后端）。
    let output = sandbox
        .command()
        .env("WINWEBDAV_CLI_CONTRACT_PW", "synthetic")
        .args([
            "mount",
            "--profile",
            "p_0123456789abcdef",
            "--password-env",
            "WINWEBDAV_CLI_CONTRACT_PW",
        ])
        .output()
        .expect("spawn");
    assert_core_failure(
        &output,
        "PROFILE_NOT_FOUND",
        "missing profile with env override",
    );
    assert!(!stderr_text(&output).contains("synthetic"));
}

#[test]
fn unavailable_appdata_returns_core_config_io_error_and_list_stdout_stays_empty() {
    let sandbox = Sandbox::new("appdata-missing");
    let output = sandbox
        .command()
        .env_remove("APPDATA")
        .arg("list")
        .output()
        .expect("spawn");
    let stderr = assert_core_failure(&output, "CONFIG_IO", "list without APPDATA");
    assert!(stderr.contains("APPDATA"));
    let empty_appdata = sandbox
        .command()
        .env("APPDATA", "")
        .arg("list")
        .output()
        .expect("spawn");
    assert_core_failure(&empty_appdata, "CONFIG_IO", "list with empty APPDATA");
}

#[test]
fn v2_mode_option_is_validated_as_usage_or_reaches_only_core_preflight() {
    let sandbox = Sandbox::new("v2-mode-option");
    // 用法错误：非法值、大小写不符、缺值、值被下一个选项顶替、重复且取值不同。
    for args in [
        [
            "mount",
            "https://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
            "auto",
        ]
        .as_slice(),
        [
            "mount",
            "https://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
            "WinFsp",
        ]
        .as_slice(),
        [
            "mount",
            "https://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
            "webclient ",
        ]
        .as_slice(),
        [
            "mount",
            "https://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
        ]
        .as_slice(),
        [
            "mount",
            "https://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
            "--allow-http",
        ]
        .as_slice(),
        [
            "mount",
            "--profile",
            "p_0123456789abcdef",
            "--mode",
            "winfsp",
            "--mode",
            "webclient",
        ]
        .as_slice(),
        ["status", "--mode", "winfsp"].as_slice(),
        ["status", "extra"].as_slice(),
        ["list", "--mode", "winfsp"].as_slice(),
        ["unmount", "--mode", "winfsp", "W:"].as_slice(),
    ] {
        let output = sandbox.run(args);
        assert_usage_failure(&output, &format!("args {args:?}"));
    }
    // 选项本身合法时严格先走核心输入校验：ftp 在调用任何后端前即 UNSUPPORTED_SCHEME（exit 1）。
    for mode in ["winfsp", "webclient"] {
        let output = sandbox.run(&[
            "mount",
            "ftp://dav.example.test/dav",
            "--username",
            "alice",
            "--mode",
            mode,
        ]);
        let stderr = assert_core_failure(
            &output,
            "UNSUPPORTED_SCHEME",
            &format!("ftp with mode {mode}"),
        );
        assert!(stderr.contains("ERROR\tUNSUPPORTED_SCHEME\t"));
    }
    // 重复给相同值是允许的（仅“重复给不同值”是用法错误），仍先由核心输入校验拒绝，不联网。
    let output = sandbox.run(&[
        "mount",
        "ftp://dav.example.test/dav",
        "--username",
        "alice",
        "--mode",
        "winfsp",
        "--mode",
        "winfsp",
    ]);
    assert_core_failure(&output, "UNSUPPORTED_SCHEME", "duplicate same mode");
    assert!(
        fs::read_dir(sandbox.appdata())
            .expect("appdata readable")
            .next()
            .is_none(),
        "preflight failures must not write state"
    );
}

#[test]
fn v2_help_documents_modes_foreground_status_capacity_and_winfsp_unavailable() {
    let sandbox = Sandbox::new("v2-help");
    let output = sandbox.run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let text = stdout_text(&output);
    for needle in [
        "--mode",
        "winfsp",
        "webclient",
        "status",
        "WinFsp 2.2",
        "WINFS_UNAVAILABLE",
        "Ctrl+C",
        "Ctrl+Break",
        "前台常驻",
        "MODE<TAB>winfsp",
        "CAPACITY<TAB>",
        "WINFS<TAB>",
        "DRIVE<TAB>",
        "容量未知（服务端未提供配额）",
        "容量未知（WebClient 兼容模式不读取服务端配额）",
        "资源管理器",
        "0 字节",
        "WinFsp 虚拟盘不是 WNet 连接",
    ] {
        assert!(text.contains(needle), "v2 help must mention {needle:?}");
    }
    assert!(!text.contains("123pan"));
}

#[test]
fn v2_status_is_readonly_emits_winfs_first_and_never_writes_state() {
    let sandbox = Sandbox::new("v2-status");
    let output = sandbox.run(&["status"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        stderr_text(&output)
    );
    assert!(
        output.stderr.is_empty(),
        "status success must not write stderr"
    );
    let text = stdout_text(&output);
    assert_no_ansi(&text);
    assert!(text.ends_with('\n'));
    let mut lines = text.lines();
    let first = lines.next().expect("WINFS line");
    let col: Vec<&str> = first.split('\t').collect();
    assert_eq!(col.len(), 3, "WINFS line columns: {first:?}");
    assert_eq!(col[0], "WINFS");
    match col[1] {
        "available" => assert!(
            col[2].starts_with("2.2"),
            "available version must start 2.2: {first:?}"
        ),
        "unavailable" => assert!(!col[2].is_empty(), "unavailable reason required"),
        other => panic!("unexpected WINFS availability {other:?}"),
    }
    for line in lines {
        let columns: Vec<&str> = line.split('\t').collect();
        assert_eq!(columns.len(), 6, "DRIVE line columns: {line:?}");
        assert_eq!(columns[0], "DRIVE");
        assert!(columns[1].ends_with(':') && columns[1].len() == 2);
        assert!(matches!(columns[2], "winfsp" | "webclient"));
        assert!(matches!(columns[3], "managed" | "external"));
        assert!(!columns[4].is_empty(), "capacity display text required");
        assert!(!columns[5].is_empty(), "remote name/url required");
        assert!(!line.contains("\u{001b}"));
    }
    assert_eq!(
        fs::read_dir(sandbox.appdata())
            .expect("appdata readable")
            .count(),
        0,
        "status must not create state files"
    );
}

#[test]
fn v2_status_error_path_keeps_stdout_empty_and_does_not_repair_corrupt_mounts() {
    let sandbox = Sandbox::new("v2-status-corrupt");
    let data_dir = sandbox.appdata().join("WinWebDAV");
    fs::create_dir_all(&data_dir).expect("create isolated data dir");
    let mounts = data_dir.join("mounts.json");
    fs::write(&mounts, b"{ definitely not json").expect("write corrupt mounts fixture");
    let output = sandbox.run(&["status"]);
    assert_core_failure(&output, "CONFIG_CORRUPT", "status with corrupt mounts.json");
    assert_eq!(
        fs::read(&mounts).expect("corrupt file remains readable"),
        b"{ definitely not json"
    );
    let missing_appdata = sandbox
        .command()
        .env_remove("APPDATA")
        .arg("status")
        .output()
        .expect("spawn");
    assert_core_failure(&missing_appdata, "CONFIG_IO", "status without APPDATA");
}
