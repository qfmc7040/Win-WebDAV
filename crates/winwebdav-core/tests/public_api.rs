//! t3 公共 API 契约测试：只通过 crate 根导入，覆盖已稳定的错误模型、脱敏、盘符与 URL 纯逻辑。

use std::collections::HashSet;
use std::str::FromStr;

use winwebdav_core::{
    normalize_url, BackendConnection, ConnectionProfile, CoreError, CoreResult, DriveLetter,
    DrivePreference, ErrorCode, MountBackend, MountOutcome, MountRequest, MountWarning,
    NetworkDrive, PasswordSource, ProfileInput, SecretString, UnmountOutcome, WebDavService,
    WinWebDavService, WindowsBackend, APP_NAME, APP_VERSION,
};

fn assert_send_sync<T: Send + Sync>() {}

fn accepted(input: &str) -> String {
    match normalize_url(input) {
        Ok(value) => value,
        Err(error) => panic!("expected Ok for {input:?}, got {error:?}"),
    }
}

fn rejected(input: &str) -> ErrorCode {
    match normalize_url(input) {
        Ok(value) => panic!("expected Err for {input:?}, got {value:?}"),
        Err(error) => {
            assert!(!error.message.is_empty(), "error message must not be empty");
            assert!(
                !error.message.contains(['\r', '\n', '\t']),
                "error message must be a single line: {error:?}"
            );
            assert_eq!(error.win32_code, None);
            assert_eq!(error.code.to_string(), error.code.as_str());
            error.code
        }
    }
}

#[test]
fn constants_come_from_package_metadata() {
    assert_eq!(APP_NAME, "WinWebDAV");
    assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
    assert!(!APP_VERSION.is_empty());
}

#[test]
fn all_21_error_codes_have_frozen_stable_strings() {
    let expected = [
        (ErrorCode::InvalidUrl, "INVALID_URL"),
        (ErrorCode::UnsupportedScheme, "UNSUPPORTED_SCHEME"),
        (
            ErrorCode::InsecureHttpNotAllowed,
            "INSECURE_HTTP_NOT_ALLOWED",
        ),
        (ErrorCode::InvalidDriveLetter, "INVALID_DRIVE_LETTER"),
        (ErrorCode::InvalidCredentials, "INVALID_CREDENTIALS"),
        (ErrorCode::InvalidProfile, "INVALID_PROFILE"),
        (ErrorCode::ProfileNotFound, "PROFILE_NOT_FOUND"),
        (
            ErrorCode::SavedPasswordUnavailable,
            "SAVED_PASSWORD_UNAVAILABLE",
        ),
        (
            ErrorCode::CredentialProtectionFailed,
            "CREDENTIAL_PROTECTION_FAILED",
        ),
        (ErrorCode::DriveInUse, "DRIVE_IN_USE"),
        (ErrorCode::NoFreeDriveLetter, "NO_FREE_DRIVE_LETTER"),
        (ErrorCode::WebClientUnavailable, "WEBCLIENT_UNAVAILABLE"),
        (ErrorCode::AuthenticationFailed, "AUTHENTICATION_FAILED"),
        (ErrorCode::NetworkError, "NETWORK_ERROR"),
        (ErrorCode::MountFailed, "MOUNT_FAILED"),
        (ErrorCode::NotManaged, "NOT_MANAGED"),
        (ErrorCode::NotConnected, "NOT_CONNECTED"),
        (ErrorCode::UnmountFailed, "UNMOUNT_FAILED"),
        (ErrorCode::ConfigCorrupt, "CONFIG_CORRUPT"),
        (ErrorCode::ConfigIo, "CONFIG_IO"),
        (ErrorCode::Internal, "INTERNAL"),
    ];
    assert_eq!(expected.len(), 21);
    let mut seen = HashSet::new();
    for (code, text) in expected {
        assert_eq!(code.as_str(), text);
        assert_eq!(code.to_string(), text);
        assert!(seen.insert(text), "duplicated stable code {text}");
    }
    assert_eq!(seen.len(), 21);
}

#[test]
fn core_error_exposes_fields_display_and_std_error() {
    fn assert_error_trait<T: std::error::Error + Send + Sync + 'static>() {}
    assert_error_trait::<CoreError>();

    let plain = CoreError::new(ErrorCode::InvalidUrl, "地址无效");
    assert_eq!(plain.code, ErrorCode::InvalidUrl);
    assert_eq!(plain.message, "地址无效");
    assert_eq!(plain.win32_code, None);
    assert_eq!(plain.to_string(), "地址无效");
    assert_eq!(format!("{plain}"), "地址无效");

    let with_code = CoreError::with_win32(ErrorCode::MountFailed, "挂载失败，请检查网络", 1208);
    assert_eq!(with_code.code, ErrorCode::MountFailed);
    assert_eq!(with_code.message, "挂载失败，请检查网络");
    assert_eq!(with_code.win32_code, Some(1208));
    assert_eq!(with_code.to_string(), with_code.message);

    // 外部可用结构体字面量创建（mock 后端/测试）。
    let literal = CoreError {
        code: ErrorCode::NotManaged,
        message: String::from("外部映射不可卸载"),
        win32_code: None,
    };
    assert_eq!(
        literal,
        CoreError::new(ErrorCode::NotManaged, "外部映射不可卸载")
    );

    let ok: CoreResult<u8> = Ok(7);
    assert_eq!(ok, Ok(7));
}

#[test]
fn secret_string_is_redacted_and_comparable() {
    let sentinel = "t3-Sentinel-P@ssw0rd-9f3a";
    let secret = SecretString::new(sentinel);
    assert_eq!(secret.expose_secret(), sentinel);
    let debug = format!("{secret:?}");
    assert_eq!(debug, "SecretString(\"<redacted>\")");
    assert!(!debug.contains(sentinel));
    assert!(!debug.contains("P@ssw0rd"));

    let clone = secret.clone();
    assert_eq!(secret, clone);
    assert_eq!(clone.expose_secret(), sentinel);
    assert_eq!(format!("{clone:?}"), debug);

    let from_string: SecretString = String::from("same").into();
    let from_str: SecretString = "same".into();
    assert_eq!(from_string, from_str);
    assert_ne!(from_string, SecretString::new("different"));

    let empty = SecretString::new("");
    assert_eq!(empty.expose_secret(), "");
    assert_eq!(format!("{empty:?}"), "SecretString(\"<redacted>\")");
}

#[test]
fn password_source_and_mount_request_debug_are_redacted() {
    let sentinel = "t3-Nested-Sentinel-P@ssw0rd";
    let inline = PasswordSource::Inline(SecretString::new(sentinel));
    let debug = format!("{inline:?}");
    assert_eq!(debug, "Inline(SecretString(\"<redacted>\"))");
    assert!(!debug.contains(sentinel));
    assert!(!debug.contains("P@ssw0rd"));

    let drive = DriveLetter::parse("w:").expect("W is a valid drive letter");
    let request = MountRequest {
        url: String::from("https://example.com/dav"),
        drive: Some(drive),
        username: String::from("alice"),
        password: inline.clone(),
        allow_http: false,
    };
    let debug = format!("{request:?}");
    assert!(debug.contains("MountRequest"));
    assert!(debug.contains("Inline(SecretString(\"<redacted>\"))"));
    assert!(debug.contains("https://example.com/dav"));
    assert!(!debug.contains(sentinel));
    assert!(!debug.contains("P@ssw0rd"));
    assert_eq!(request.password, inline);

    let saved = PasswordSource::Saved {
        profile_id: String::from("p_0123456789abcdef"),
    };
    assert_eq!(
        format!("{saved:?}"),
        "Saved { profile_id: \"p_0123456789abcdef\" }"
    );
}

#[test]
fn drive_letter_parses_normalizes_and_formats() {
    let valid = [
        ("D", 'D'),
        ("d", 'D'),
        ("W:", 'W'),
        ("w:", 'W'),
        (" z: ", 'Z'),
        ("\t\r\n q \x0b\x0c", 'Q'),
        ("Y:\n", 'Y'),
    ];
    for (input, expected) in valid {
        let parsed = DriveLetter::parse(input).expect("valid drive letter");
        assert_eq!(parsed.as_char(), expected);
        assert_eq!(parsed.to_string(), format!("{expected}:"));
        assert_eq!(format!("{parsed}"), format!("{expected}:"));
        assert_eq!(
            DriveLetter::from_str(input).expect("FromStr delegates"),
            parsed
        );
    }

    let invalid = [
        "",
        "   ",
        "A",
        "B",
        "B:",
        "C",
        "C:",
        "DD",
        "WW",
        "D::",
        ":D",
        "D :",
        "0",
        "4",
        "z:\u{00A0}",
        "z：",
        "D,W",
    ];
    for input in invalid {
        let error = DriveLetter::parse(input).expect_err("must reject invalid drive letter");
        assert_eq!(error.code, ErrorCode::InvalidDriveLetter, "input {input:?}");
        assert!(!error.message.contains(['\r', '\n', '\t']));
        let from_str_error = DriveLetter::from_str(input).expect_err("FromStr must reject too");
        assert_eq!(from_str_error.code, ErrorCode::InvalidDriveLetter);
    }

    let d = DriveLetter::parse("D").expect("D");
    let w = DriveLetter::parse("w").expect("W");
    let z = DriveLetter::parse("Z").expect("Z");
    assert!(d < w && w < z);
}

#[test]
fn normalize_url_accepts_and_normalizes_standard_and_edge_samples() {
    let valid = [
        (" example.com/dav/ ", "https://example.com/dav"),
        ("HTTPS://Example.COM:443/dav/", "https://example.com/dav"),
        ("https://example.com", "https://example.com/"),
        ("https://example.com/", "https://example.com/"),
        ("http://Example.com:80/", "http://example.com/"),
        ("http://127.0.0.1:8080/dav", "http://127.0.0.1:8080/dav"),
        ("https://[::1]:8443/dav/", "https://[::1]:8443/dav"),
        (
            "https://example.com/dav/%7euser",
            "https://example.com/dav/%7Euser",
        ),
        ("example.com:8443/dav/", "https://example.com:8443/dav"),
        ("localhost:8443/dav", "https://localhost:8443/dav"),
        ("example.com:443/dav", "https://example.com/dav"),
        (
            "HTTPS://Example.COM:8443/dav/",
            "https://example.com:8443/dav",
        ),
        ("HTTP://Example.com:443/dav/", "http://example.com:443/dav"),
        (
            "http://example.com:08080/dav",
            "http://example.com:8080/dav",
        ),
        ("https://example.com:00443/dav", "https://example.com/dav"),
        ("https://example.com:1", "https://example.com:1/"),
        (
            "https://example.com:65535/dav",
            "https://example.com:65535/dav",
        ),
        (
            "  \t HTTPS://Example.com:443/dav///  \r\n",
            "https://example.com/dav",
        ),
        ("https://example.com/dav//", "https://example.com/dav"),
        ("https://example.com/a//b/", "https://example.com/a//b"),
        (
            "https://EXAMPLE.com/Path/%7eUser",
            "https://example.com/Path/%7EUser",
        ),
        (
            "https://example.com/dav/%2f%41",
            "https://example.com/dav/%2F%41",
        ),
        (
            "https://example.com/a/%2e.x/b",
            "https://example.com/a/%2E.x/b",
        ),
        (
            "https://example.com/a/%2e%2ex/b",
            "https://example.com/a/%2E%2Ex/b",
        ),
        (
            "https://example.com/a/%252e%252e/b",
            "https://example.com/a/%252e%252e/b",
        ),
        ("https://[2001:DB8::A]/dav", "https://[2001:db8::a]/dav"),
        (
            "https://[0:0:0:0:0:0:0:1]:8443/dav/",
            "https://[::1]:8443/dav",
        ),
        ("https://[::1]:443/", "https://[::1]/"),
        (
            "https://example.com/dav/%E4%B8%AD%E6%96%87",
            "https://example.com/dav/%E4%B8%AD%E6%96%87",
        ),
        (
            "https://example.com/a:b@c;d,e=f!g$h&i'j(k)l*m+n~o_p-q.r",
            "https://example.com/a:b@c;d,e=f!g$h&i'j(k)l*m+n~o_p-q.r",
        ),
        ("http://example.com", "http://example.com/"),
        ("https://127.0.0.1:8443/dav", "https://127.0.0.1:8443/dav"),
    ];
    for (input, expected) in valid {
        assert_eq!(accepted(input), expected, "input {input:?}");
    }

    // 标签长度边界：63 合法，64 非法。
    let label63 = "a".repeat(63);
    let accepted_63 = format!("https://{label63}.com/dav");
    assert_eq!(accepted(&accepted_63), accepted_63);
    let label64 = "a".repeat(64);
    assert_eq!(
        rejected(&format!("https://{label64}.com/dav")),
        ErrorCode::InvalidUrl
    );
    // 主机总长边界：253 合法，254 非法。
    let tail61 = "a".repeat(61);
    let host253 = [
        label63.as_str(),
        label63.as_str(),
        label63.as_str(),
        tail61.as_str(),
    ]
    .join(".");
    assert_eq!(host253.len(), 253);
    let input253 = format!("https://{host253}/dav");
    assert_eq!(accepted(&input253), input253);
    let host254 = format!("{host253}a");
    assert_eq!(host254.len(), 254);
    assert_eq!(
        rejected(&format!("https://{host254}/dav")),
        ErrorCode::InvalidUrl
    );
}

#[test]
fn normalize_url_rejects_invalid_samples() {
    let invalid_inputs = [
        "",
        "   ",
        "\t\r\n\x0b\x0c",
        "https://",
        "http://",
        "https:///dav",
        "//example.com/dav",
        "https://user:pw@example.com/dav",
        "https://user@example.com/dav",
        "https://example.com/dav?x=1",
        "https://example.com/dav#f",
        "https://example.com?x=1",
        "https://example.com#f",
        "https://example.com:0/dav",
        "https://example.com:65536/dav",
        "https://example.com:/dav",
        "https://example.com:abc/dav",
        "https://example.com:-1/dav",
        "https://example.com:80:90/dav",
        "https://example.com:00000/dav",
        "https://example.com:99999999999999999999/dav",
        "https://例子.测试/dav",
        "https://example.com/中文",
        "\u{00A0}https://example.com/dav",
        "https://example.com/dav\u{00A0}",
        "https://example.com/a/../b",
        "https://example.com/a/./b",
        "https://example.com/.",
        "https://example.com/..",
        "https://example.com/a/..",
        "https://example.com/a%2e%2e/b",
        "https://example.com/a/%2E%2E/b",
        "https://example.com/a/.%2e/b",
        "https://example.com/a/%2e./b",
        "https://example.com/%2E%2e/",
        "https://example.com/a\\b",
        "https://example.com/a b",
        "https://example.com/a\tb",
        "https://example.com/a\nb",
        "https://example.com/a\u{7f}b",
        "https://example.com/a<b",
        "https://example.com/a>b",
        "https://example.com/a\"b",
        "https://example.com/a[b",
        "https://example.com/a]b",
        "https://example.com/a^b",
        "https://example.com/a\u{60}b",
        "https://example.com/a{b",
        "https://example.com/a|b",
        "https://example.com/a}b",
        "https://example.com/a%zz",
        "https://example.com/a%2",
        "https://example.com/a%",
        "https://example.com/%GG",
        "https://bad_host/dav",
        "https://-bad.example/dav",
        "https://bad-.example/dav",
        "https://a..b/dav",
        "https://.example.com/dav",
        "https://example.com./dav",
        "https://[::1/dav",
        "https://::1/dav",
        "https://[::1]x/dav",
        "https://[::1]:/dav",
        "https://[::1]:80:90/dav",
        "https://[::1%25eth0]/dav",
        "https://[1.2.3.4]/dav",
        "https://[]/dav",
        "https://[::1::2]/dav",
        "https://[12345::]/dav",
        "https://exa mple.com/dav",
        "1abc://example.com/dav",
        "://example.com/dav",
        "https://example.com:80x/dav",
        "https://example.com\\dav",
    ];
    for input in invalid_inputs {
        assert_eq!(rejected(input), ErrorCode::InvalidUrl, "input {input:?}");
    }

    let unsupported = [
        "ftp://example.com/dav",
        "file:///C:/dav",
        "dav://example.com/dav",
        "smb://example.com/dav",
        "FTP://EXAMPLE.COM/dav",
        "git+https://example.com/dav",
        "mailto://example.com/x",
    ];
    for input in unsupported {
        assert_eq!(
            rejected(input),
            ErrorCode::UnsupportedScheme,
            "input {input:?}"
        );
    }

    // 错误信息不回显可能含凭据的输入片段。
    let error = normalize_url("https://alice:TopSecret@example.com/dav").expect_err("userinfo");
    assert!(!error.message.contains("TopSecret"));
    assert!(!error.message.contains("alice"));
}

#[derive(Debug)]
struct DummyBackend;

impl MountBackend for DummyBackend {
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>> {
        Ok(Vec::new())
    }

    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>> {
        Ok(Vec::new())
    }

    fn query_connection(&self, _drive: DriveLetter) -> CoreResult<Option<String>> {
        Ok(None)
    }

    fn connect(
        &self,
        _drive: DriveLetter,
        _url: &str,
        _username: &str,
        _password: &SecretString,
    ) -> CoreResult<()> {
        Ok(())
    }

    fn disconnect(&self, _drive: DriveLetter) -> CoreResult<()> {
        Ok(())
    }

    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool {
        recorded_url == current_remote_name
    }
}

#[test]
fn frozen_public_types_are_constructible_and_services_are_send_sync() {
    assert_send_sync::<WinWebDavService>();
    assert_send_sync::<WebDavService<DummyBackend>>();
    assert_send_sync::<WindowsBackend>();
    assert_send_sync::<CoreError>();

    let drive = DriveLetter::parse("W:").expect("W:");
    let profile = ConnectionProfile {
        id: String::from("p_0123456789abcdef"),
        name: String::from("团队网盘"),
        url: String::from("https://dav.example.com/dav"),
        drive: DrivePreference::Fixed(drive),
        username: String::from("alice"),
        has_saved_password: false,
    };
    assert_eq!(profile.drive, DrivePreference::Fixed(drive));
    assert_ne!(DrivePreference::Auto, profile.drive);

    let input = ProfileInput {
        id: None,
        name: String::from("实验室"),
        url: String::from("http://192.168.1.20:8080/dav"),
        drive: DrivePreference::Auto,
        username: String::from("bob"),
    };
    assert!(input.id.is_none());

    let network_drive = NetworkDrive {
        drive,
        remote_name: String::from("https://dav.example.com/dav"),
        managed: false,
    };
    assert!(!network_drive.managed);

    let connection = BackendConnection {
        drive,
        remote_name: String::from("\\\\server\\share"),
    };
    assert_eq!(connection.drive, drive);

    let outcome = MountOutcome {
        drive,
        url: String::from("http://192.168.1.20:8080/dav"),
        warnings: vec![MountWarning::InsecureHttp],
    };
    assert_eq!(outcome.warnings, vec![MountWarning::InsecureHttp]);

    let unmount = UnmountOutcome { drive };
    assert_eq!(unmount.drive.to_string(), "W:");

    let backend = WindowsBackend::new();
    assert_eq!(format!("{backend:?}"), "WindowsBackend");
    // 通过泛型约束验证 Default 实现，避免对单元结构体直接调用 default 的 clippy 提示。
    fn default_of<T: Default>() -> T {
        T::default()
    }
    let default_backend: WindowsBackend = default_of();
    assert_eq!(format!("{default_backend:?}"), "WindowsBackend");
}

#[test]
fn service_constructors_do_not_create_data_directories() {
    let base = std::env::temp_dir().join(format!(
        "winwebdav-core-t3-public-api-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos()
    ));
    let data_dir = base.join("not-created-yet");

    let win_service = WinWebDavService::with_data_dir(data_dir.clone())
        .expect("with_data_dir must construct the real backend service");
    assert!(
        !data_dir.exists(),
        "constructor must not create the data directory"
    );
    drop(win_service);

    let generic_service: WebDavService<DummyBackend> =
        WebDavService::with_backend(DummyBackend, data_dir.clone())
            .expect("with_backend must construct a generic service");
    assert!(!data_dir.exists());
    drop(generic_service);
    assert!(
        !base.exists(),
        "constructor must not create any parent directory"
    );
}
