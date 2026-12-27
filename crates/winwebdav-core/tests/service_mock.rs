//! 服务编排测试：全部使用内存 mock 后端与临时数据目录，不调用真实 WNet、不依赖外网。
//! 保存密码路径使用当前用户真实 DPAPI，但只写入临时目录并在结束时清理。

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::TempDir;
use winwebdav_core::{
    BackendConnection, CoreError, CoreResult, DriveLetter, DrivePreference, ErrorCode,
    MountBackend, MountRequest, MountWarning, PasswordSource, ProfileInput, SecretString,
    WebDavService,
};

fn drive(text: &str) -> DriveLetter {
    DriveLetter::parse(text).expect("test drive letter must be valid")
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Occupied,
    List,
    Query(DriveLetter),
    Connect {
        drive: DriveLetter,
        url: String,
        username: String,
        password: String,
    },
    Disconnect(DriveLetter),
    RemoteMatches {
        recorded: String,
        current: String,
    },
}

#[derive(Default)]
struct MockState {
    occupied: BTreeSet<DriveLetter>,
    connections: BTreeMap<DriveLetter, String>,
    connect_errors: VecDeque<CoreError>,
    disconnect_errors: HashMap<DriveLetter, CoreError>,
    query_errors: HashMap<DriveLetter, CoreError>,
    occupied_error: Option<CoreError>,
    list_error: Option<CoreError>,
    calls: Vec<Call>,
}

#[derive(Clone, Default)]
struct MockBackend {
    inner: Arc<Mutex<MockState>>,
}

impl MockBackend {
    fn state(&self) -> Arc<Mutex<MockState>> {
        Arc::clone(&self.inner)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.inner.lock().expect("mock state lock")
    }
}

impl MountBackend for MockBackend {
    fn occupied_drives(&self) -> CoreResult<Vec<DriveLetter>> {
        let mut state = self.lock();
        state.calls.push(Call::Occupied);
        if let Some(error) = &state.occupied_error {
            return Err(error.clone());
        }
        Ok(state.occupied.iter().copied().collect())
    }

    fn list_connections(&self) -> CoreResult<Vec<BackendConnection>> {
        let mut state = self.lock();
        state.calls.push(Call::List);
        if let Some(error) = &state.list_error {
            return Err(error.clone());
        }
        Ok(state
            .connections
            .iter()
            .map(|(drive, remote_name)| BackendConnection {
                drive: *drive,
                remote_name: remote_name.clone(),
            })
            .collect())
    }

    fn query_connection(&self, drive: DriveLetter) -> CoreResult<Option<String>> {
        let mut state = self.lock();
        state.calls.push(Call::Query(drive));
        if let Some(error) = state.query_errors.get(&drive) {
            return Err(error.clone());
        }
        Ok(state.connections.get(&drive).cloned())
    }

    fn connect(
        &self,
        drive: DriveLetter,
        url: &str,
        username: &str,
        password: &SecretString,
    ) -> CoreResult<()> {
        let mut state = self.lock();
        state.calls.push(Call::Connect {
            drive,
            url: url.to_owned(),
            username: username.to_owned(),
            password: password.expose_secret().to_owned(),
        });
        if let Some(error) = state.connect_errors.pop_front() {
            return Err(error);
        }
        state.occupied.insert(drive);
        state.connections.insert(drive, url.to_owned());
        Ok(())
    }

    fn disconnect(&self, drive: DriveLetter) -> CoreResult<()> {
        let mut state = self.lock();
        state.calls.push(Call::Disconnect(drive));
        if let Some(error) = state.disconnect_errors.get(&drive) {
            return Err(error.clone());
        }
        state.connections.remove(&drive);
        state.occupied.remove(&drive);
        Ok(())
    }

    fn remote_matches(&self, recorded_url: &str, current_remote_name: &str) -> bool {
        let mut state = self.lock();
        state.calls.push(Call::RemoteMatches {
            recorded: recorded_url.to_owned(),
            current: current_remote_name.to_owned(),
        });
        match (
            winwebdav_core::normalize_url(recorded_url),
            winwebdav_core::normalize_url(current_remote_name),
        ) {
            (Ok(recorded), Ok(current)) => recorded == current,
            _ => false,
        }
    }
}

type TestService = WebDavService<MockBackend>;

fn new_service(backend: &MockBackend, data_dir: &Path) -> TestService {
    WebDavService::with_backend(backend.clone(), data_dir.to_path_buf())
        .expect("mock service constructor must succeed")
}

fn take_calls(backend: &MockBackend) -> Vec<Call> {
    let mut state = backend.lock();
    std::mem::take(&mut state.calls)
}

fn https_request(url: &str, drive: Option<DriveLetter>, password: &str) -> MountRequest {
    MountRequest {
        url: url.to_owned(),
        drive,
        username: String::from(" alice "),
        password: PasswordSource::Inline(SecretString::new(password)),
        allow_http: false,
    }
}

fn write_mounts(data_dir: &Path, json: &str) {
    fs::create_dir_all(data_dir).expect("create data dir");
    fs::write(data_dir.join("mounts.json"), json.as_bytes()).expect("seed mounts.json");
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

const MANAGED_RECORDS: &str = r#"{
  "schema_version": 1,
  "mounts": [
    { "drive": "W:", "remote_name": "https://managed.example/dav" },
    { "drive": "Q:", "remote_name": "not-a-valid-url" },
    { "drive": "Z:", "remote_name": "https://recorded.example/dav" },
    { "drive": "X:", "remote_name": "HTTPS://Non.example/dav" }
  ]
}"#;

#[test]
fn mount_auto_selects_highest_free_drive_records_mapping_and_receives_plaintext() {
    let temp = TempDir::new("auto");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    let state = backend.state();
    {
        let mut mock = state.lock().expect("mock state");
        for byte in b'D'..=b'Z' {
            if byte != b'X' {
                mock.occupied.insert(drive(&format!("{}:", byte as char)));
            }
        }
    }
    let service = new_service(&backend, &data_dir);
    let password = "synthetic-auto-pass-A";
    let outcome = service
        .mount(&https_request(
            "HTTPS://Example.COM:443/dav/",
            None,
            password,
        ))
        .expect("auto mount to free X should succeed");

    assert_eq!(outcome.drive, drive("X:"));
    assert_eq!(outcome.url, "https://example.com/dav");
    assert!(outcome.warnings.is_empty());
    let calls = take_calls(&backend);
    assert_eq!(
        calls,
        vec![
            Call::Occupied,
            Call::Connect {
                drive: drive("X:"),
                url: String::from("https://example.com/dav"),
                username: String::from("alice"),
                password: String::from(password),
            },
        ]
    );
    assert_eq!(
        state.lock().expect("state").connections.get(&drive("X:")),
        Some(&String::from("https://example.com/dav"))
    );

    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(data_dir.join("mounts.json")).expect("mounts file"))
            .expect("valid records JSON");
    assert_eq!(
        records,
        serde_json::json!({
            "schema_version": 1,
            "mounts": [ { "drive": "X:", "remote_name": "https://example.com/dav" } ]
        })
    );
    assert!(
        !data_dir.join("config.json").exists(),
        "mount must not save non-secret config"
    );
    assert!(
        !data_dir.join("secrets").exists(),
        "inline password must never be persisted"
    );
    let raw = fs::read(data_dir.join("mounts.json")).expect("read raw records");
    assert!(!contains_bytes(&raw, password.as_bytes()));
}

#[test]
fn auto_mount_without_free_candidate_returns_no_free_and_calls_only_occupied() {
    let temp = TempDir::new("nofree");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    {
        let mut mock = backend.lock();
        for byte in b'D'..=b'Z' {
            mock.occupied.insert(drive(&format!("{}:", byte as char)));
        }
    }
    let service = new_service(&backend, &data_dir);
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            None,
            "synthetic-pass",
        ))
        .expect_err("no free drive");
    assert_eq!(error.code, ErrorCode::NoFreeDriveLetter);
    assert_eq!(take_calls(&backend), vec![Call::Occupied]);
    assert!(!data_dir.join("mounts.json").exists());
    assert!(
        !data_dir.exists(),
        "failed mount must not create state directory"
    );
}

#[test]
fn explicit_occupied_drive_returns_drive_in_use_and_never_calls_connect() {
    let temp = TempDir::new("occupied");
    let backend = MockBackend::default();
    backend.lock().occupied.insert(drive("W:"));
    let service = new_service(&backend, &temp.data_dir());
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("w:")),
            "synthetic-pass",
        ))
        .expect_err("explicit occupied drive");
    assert_eq!(error.code, ErrorCode::DriveInUse);
    assert_eq!(take_calls(&backend), vec![Call::Occupied]);
    assert!(!temp.data_dir().exists());
}

#[test]
fn explicit_free_drive_is_used_even_when_higher_candidates_are_free() {
    let temp = TempDir::new("explicit");
    let backend = MockBackend::default();
    let service = new_service(&backend, &temp.data_dir());
    let outcome = service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("Q:")),
            "synthetic-pass",
        ))
        .expect("explicit free drive");
    assert_eq!(outcome.drive, drive("Q:"));
    let calls = take_calls(&backend);
    assert!(matches!(&calls[0], Call::Occupied));
    assert!(matches!(&calls[1], Call::Connect { drive: d, .. } if *d == drive("Q:")));
    assert_eq!(calls.len(), 2);
}

#[test]
fn occupied_query_error_is_propagated_unchanged_without_connect() {
    let temp = TempDir::new("occupied-err");
    let backend = MockBackend::default();
    let expected = CoreError::with_win32(
        ErrorCode::NetworkError,
        "枚举逻辑驱动器失败（测试预设）",
        1222,
    );
    backend.lock().occupied_error = Some(expected.clone());
    let service = new_service(&backend, &temp.data_dir());
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            None,
            "synthetic-pass",
        ))
        .expect_err("occupied error");
    assert_eq!(error, expected);
    assert_eq!(take_calls(&backend), vec![Call::Occupied]);
}

#[test]
fn connect_failure_is_returned_without_record_or_password_leak() {
    let temp = TempDir::new("connect-fail");
    let backend = MockBackend::default();
    let sentinel = "synthetic-connect-fail-sentinel";
    let backend_error = CoreError::with_win32(
        ErrorCode::AuthenticationFailed,
        "用户名或密码不正确，或服务器拒绝了凭据：请核对后重试。",
        86,
    );
    backend
        .lock()
        .connect_errors
        .push_back(backend_error.clone());
    let service = new_service(&backend, &temp.data_dir());
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("W:")),
            sentinel,
        ))
        .expect_err("backend failure");
    assert_eq!(error, backend_error);
    assert!(!error.message.contains(sentinel));
    assert!(!error.to_string().contains(sentinel));
    let calls = take_calls(&backend);
    assert_eq!(calls.len(), 2);
    assert!(matches!(&calls[0], Call::Occupied));
    assert!(matches!(&calls[1], Call::Connect { drive: d, .. } if *d == drive("W:")));
    assert!(backend.lock().connections.is_empty());
    assert!(
        !temp.data_dir().exists(),
        "failed connect must not write any record"
    );
}

#[test]
fn http_requires_explicit_allow_and_success_warns_only_for_allowed_http() {
    // 未允许 http：在调用任何后端方法之前就拒绝（预设 occupied 错误也不应被触发）。
    let temp = TempDir::new("http-denied");
    let backend = MockBackend::default();
    backend.lock().occupied_error = Some(CoreError::new(ErrorCode::Internal, "不应被调用"));
    let service = new_service(&backend, &temp.data_dir());
    let error = service
        .mount(&https_request(
            "http://Example.com:80/dav/",
            None,
            "synthetic-pass",
        ))
        .expect_err("http without allow");
    assert_eq!(error.code, ErrorCode::InsecureHttpNotAllowed);
    assert!(take_calls(&backend).is_empty());
    assert!(!temp.data_dir().exists());

    // 显式允许 http：成功且带 InsecureHttp 警告。
    let temp = TempDir::new("http-allowed");
    let backend = MockBackend::default();
    let service = new_service(&backend, &temp.data_dir());
    let mut request = https_request(
        "HTTP://Example.com:80/dav/",
        Some(drive("W:")),
        "synthetic-pass",
    );
    request.allow_http = true;
    let outcome = service.mount(&request).expect("allowed http mount");
    assert_eq!(outcome.url, "http://example.com/dav");
    assert_eq!(outcome.warnings, vec![MountWarning::InsecureHttp]);
    let calls = take_calls(&backend);
    assert!(matches!(&calls[1], Call::Connect { url, .. } if url == "http://example.com/dav"));

    // https 下 allow_http=true 被忽略且不产生警告。
    let temp = TempDir::new("https-allow-ignored");
    let backend = MockBackend::default();
    let service = new_service(&backend, &temp.data_dir());
    let mut request = https_request(
        "https://example.com/dav",
        Some(drive("W:")),
        "synthetic-pass",
    );
    request.allow_http = true;
    let outcome = service.mount(&request).expect("https with allow_http");
    assert!(outcome.warnings.is_empty());
    assert_eq!(outcome.url, "https://example.com/dav");
}

#[test]
#[allow(clippy::vec_init_then_push)] // 分组增量构造请求表，便于逐组注释验证顺序。
fn validation_order_and_credentials_errors_happen_before_any_backend_call() {
    let temp = TempDir::new("validation");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    let service = new_service(&backend, &data_dir);

    let saved_profile = service
        .save_profile(&ProfileInput {
            id: None,
            name: String::from("已保存配置"),
            url: String::from("https://example.com/dav"),
            drive: DrivePreference::Auto,
            username: String::from(" alice "),
        })
        .expect("seed profile");
    assert!(!saved_profile.has_saved_password);

    let mut requests: Vec<(MountRequest, ErrorCode)> = Vec::new();
    // URL 错误优先于 HTTP 门禁与凭据错误。
    requests.push((
        MountRequest {
            url: String::new(),
            drive: None,
            username: String::new(),
            password: PasswordSource::Inline(SecretString::new("")),
            allow_http: false,
        },
        ErrorCode::InvalidUrl,
    ));
    requests.push((
        MountRequest {
            url: String::from("ftp://example.com/dav"),
            drive: None,
            username: String::new(),
            password: PasswordSource::Inline(SecretString::new("")),
            allow_http: false,
        },
        ErrorCode::UnsupportedScheme,
    ));
    // HTTP 门禁优先于凭据校验。
    requests.push((
        MountRequest {
            url: String::from("http://example.com/dav"),
            drive: None,
            username: String::new(),
            password: PasswordSource::Inline(SecretString::new("")),
            allow_http: false,
        },
        ErrorCode::InsecureHttpNotAllowed,
    ));
    // 用户名/密码格式错误在盘符查询之前。
    requests.push((
        MountRequest {
            url: String::from("https://example.com/dav"),
            drive: None,
            username: String::from("   "),
            password: PasswordSource::Inline(SecretString::new("synthetic-pass")),
            allow_http: false,
        },
        ErrorCode::InvalidCredentials,
    ));
    for username in ["   ", "\t\r\n", "ali\nce", "bad\0user"] {
        requests.push((
            MountRequest {
                url: String::from("https://example.com/dav"),
                drive: None,
                username: username.to_owned(),
                password: PasswordSource::Inline(SecretString::new("")),
                allow_http: false,
            },
            ErrorCode::InvalidCredentials,
        ));
    }
    let nul_password = format!("synthetic-{}\0-tail", "secret");
    requests.push((
        https_request("https://example.com/dav", None, &nul_password),
        ErrorCode::InvalidCredentials,
    ));
    // Saved 来源：配置不存在、身份不一致、无密文均不调用后端。
    requests.push((
        MountRequest {
            url: String::from("https://example.com/dav"),
            drive: None,
            username: String::from("alice"),
            password: PasswordSource::Saved {
                profile_id: String::from("p_ffffffffffffffff"),
            },
            allow_http: false,
        },
        ErrorCode::ProfileNotFound,
    ));
    requests.push((
        MountRequest {
            url: String::from("https://other.example.com/dav"),
            drive: None,
            username: String::from("alice"),
            password: PasswordSource::Saved {
                profile_id: saved_profile.id.clone(),
            },
            allow_http: false,
        },
        ErrorCode::SavedPasswordUnavailable,
    ));
    requests.push((
        MountRequest {
            url: String::from("https://example.com/dav"),
            drive: None,
            username: String::from("bob"),
            password: PasswordSource::Saved {
                profile_id: saved_profile.id.clone(),
            },
            allow_http: false,
        },
        ErrorCode::SavedPasswordUnavailable,
    ));
    requests.push((
        MountRequest {
            url: String::from("https://example.com/dav"),
            drive: None,
            username: String::from(" alice "),
            password: PasswordSource::Saved {
                profile_id: saved_profile.id.clone(),
            },
            allow_http: false,
        },
        ErrorCode::SavedPasswordUnavailable,
    ));

    for (index, (request, expected)) in requests.iter().enumerate() {
        let error = service.mount(request).expect_err("request must fail");
        assert_eq!(error.code, *expected, "case {index}");
        assert!(!error.message.contains("synthetic-secret"));
        assert!(!error.message.contains("synthetic-pass"));
        assert!(
            !error.message.contains(['\r', '\n', '\t']),
            "case {index}: {}",
            error.message
        );
    }
    assert!(
        take_calls(&backend).is_empty(),
        "no validation failure may touch the backend"
    );
    assert!(!data_dir.join("mounts.json").exists());
}

#[test]
fn inline_empty_password_and_special_unicode_password_reach_backend_unmodified() {
    for (index, password) in ["", "  p@ss\twith\nlines-密码  "].into_iter().enumerate() {
        let temp = TempDir::new(&format!("inline-{index}"));
        let backend = MockBackend::default();
        let service = new_service(&backend, &temp.data_dir());
        let outcome = service
            .mount(&MountRequest {
                url: String::from("https://example.com/dav"),
                drive: None,
                username: String::from("\t alice \x0b"),
                password: PasswordSource::Inline(SecretString::new(password)),
                allow_http: false,
            })
            .expect("valid inline password must be accepted");
        assert_eq!(outcome.drive, drive("Z:"));
        let calls = take_calls(&backend);
        let Call::Connect {
            username,
            password: received,
            ..
        } = &calls[1]
        else {
            panic!("expected connect call, got {:?}", calls[1]);
        };
        assert_eq!(username, "alice");
        assert_eq!(received, password);
        let _ = password;
    }
}

#[test]
fn saved_password_is_protected_by_dpapi_and_decrypted_only_inside_core() {
    let temp = TempDir::new("saved-dpapi");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    let service = new_service(&backend, &data_dir);
    let sentinel = "core-test-saved-sentinel-9f3a-!密码";
    let stored = service
        .save_profile(&ProfileInput {
            id: None,
            name: String::from(" 团队网盘 "),
            url: String::from("HTTPS://DAV.Example.COM:443/dav/"),
            drive: DrivePreference::Auto,
            username: String::from(" alice "),
        })
        .expect("save profile");
    assert_eq!(stored.name, "团队网盘");
    assert_eq!(stored.url, "https://dav.example.com/dav");
    assert_eq!(stored.drive, DrivePreference::Auto);
    assert_eq!(stored.username, "alice");
    assert!(!stored.has_saved_password);
    assert!(stored.id.starts_with("p_") && stored.id.len() == 18);

    service
        .store_password(&stored.id, &SecretString::new(sentinel))
        .expect("DPAPI protect and atomic write");
    let config_bytes = fs::read(data_dir.join("config.json")).expect("config exists");
    assert!(!contains_bytes(&config_bytes, sentinel.as_bytes()));
    let config_text = String::from_utf8(config_bytes).expect("config utf8");
    assert!(
        !config_text.contains("password"),
        "config must not contain any password field"
    );
    let cipher_path = data_dir
        .join("secrets")
        .join(format!("{}.dpapi", stored.id));
    let cipher = fs::read(&cipher_path).expect("ciphertext exists");
    assert!(!cipher.is_empty());
    assert!(
        !contains_bytes(&cipher, sentinel.as_bytes()),
        "ciphertext must not contain plaintext"
    );
    assert_eq!(
        fs::read_dir(data_dir.join("secrets"))
            .expect("secrets dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        vec![format!("{}.dpapi", stored.id)],
        "only raw DPAPI blob should be stored, no temp leftovers"
    );
    assert!(
        service
            .get_profile(&stored.id)
            .expect("get")
            .has_saved_password
    );

    let request = MountRequest {
        url: String::from("https://DAV.example.com:443/dav/"),
        drive: Some(drive("W:")),
        username: String::from(" alice "),
        password: PasswordSource::Saved {
            profile_id: stored.id.clone(),
        },
        allow_http: false,
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains(sentinel));
    assert!(debug.contains("Saved") && !debug.contains("Inline"));
    let outcome = service
        .mount(&request)
        .expect("saved-password mount via mock");
    assert_eq!(outcome.drive, drive("W:"));
    assert_eq!(outcome.url, "https://dav.example.com/dav");
    let calls = take_calls(&backend);
    let Call::Connect {
        password: received, ..
    } = &calls[1]
    else {
        panic!("expected connect call");
    };
    assert_eq!(received, sentinel);
    assert_eq!(calls.len(), 2);
}

#[test]
fn saved_password_rejects_identity_change_even_if_ciphertext_still_exists() {
    let temp = TempDir::new("saved-identity");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    let service = new_service(&backend, &data_dir);
    let saved = service
        .save_profile(&ProfileInput {
            id: None,
            name: String::from("身份校验"),
            url: String::from("https://example.com/dav"),
            drive: DrivePreference::Auto,
            username: String::from("alice"),
        })
        .expect("save");
    service
        .store_password(&saved.id, &SecretString::new("synthetic-identity-pass"))
        .expect("store");
    for (url, username) in [
        ("https://example.com/other", "alice"),
        ("https://other.example.com/dav", "alice"),
        ("https://example.com/dav", "bob"),
    ] {
        let error = service
            .mount(&MountRequest {
                url: url.to_owned(),
                drive: None,
                username: username.to_owned(),
                password: PasswordSource::Saved {
                    profile_id: saved.id.clone(),
                },
                allow_http: false,
            })
            .expect_err("identity mismatch must not use saved password");
        assert_eq!(
            error.code,
            ErrorCode::SavedPasswordUnavailable,
            "{url} / {username}"
        );
        assert!(!error.message.contains("synthetic-identity-pass"));
    }
    assert!(
        take_calls(&backend).is_empty(),
        "mismatched Saved must never call backend"
    );
    assert!(
        service
            .get_profile(&saved.id)
            .expect("still exists")
            .has_saved_password
    );
}

#[test]
fn record_corruption_after_connect_rolls_back_and_never_overwrites_or_reports_success() {
    let temp = TempDir::new("rollback-ok");
    let data_dir = temp.data_dir();
    let corrupt = b"{ this is not valid mounts json";
    fs::create_dir_all(&data_dir).expect("data dir");
    fs::write(data_dir.join("mounts.json"), corrupt).expect("seed corrupt records");
    let backend = MockBackend::default();
    let service = new_service(&backend, &data_dir);
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("W:")),
            "synthetic-rollback-pass",
        ))
        .expect_err("corrupt records must fail mount after backend connect");
    assert_eq!(error.code, ErrorCode::ConfigCorrupt);
    assert!(!error.message.contains("synthetic-rollback-pass"));
    let calls = take_calls(&backend);
    assert_eq!(calls.len(), 3);
    assert!(matches!(&calls[0], Call::Occupied));
    assert!(matches!(&calls[1], Call::Connect { drive: d, .. } if *d == drive("W:")));
    assert_eq!(calls[2], Call::Disconnect(drive("W:")));
    assert!(
        backend.lock().connections.is_empty(),
        "successful rollback must leave no mapping behind"
    );
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("read"),
        corrupt
    );
}

#[test]
fn rollback_failure_reports_possible_residual_mapping_and_keeps_error_code() {
    let temp = TempDir::new("rollback-fail");
    let data_dir = temp.data_dir();
    fs::create_dir_all(&data_dir).expect("data dir");
    fs::write(data_dir.join("mounts.json"), b"[not json").expect("seed corrupt records");
    let backend = MockBackend::default();
    backend.lock().disconnect_errors.insert(
        drive("W:"),
        CoreError::with_win32(ErrorCode::UnmountFailed, "卸载失败（测试预设）", 5),
    );
    let service = new_service(&backend, &data_dir);
    let error = service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("W:")),
            "synthetic-rollback-pass",
        ))
        .expect_err("corrupt records and failed rollback");
    assert_eq!(error.code, ErrorCode::ConfigCorrupt);
    assert_eq!(
        error.win32_code, None,
        "original record error metadata is preserved"
    );
    assert!(
        error.message.contains("可能仍处于映射状态"),
        "message must warn about residual mapping: {}",
        error.message
    );
    assert!(!error.message.contains(['\r', '\n', '\t']));
    assert!(!error.message.contains("synthetic-rollback-pass"));
    let calls = take_calls(&backend);
    assert_eq!(calls.last(), Some(&Call::Disconnect(drive("W:"))));
    assert_eq!(
        backend.lock().connections.get(&drive("W:")),
        Some(&String::from("https://example.com/dav")),
        "mock mapping remains because rollback failed"
    );
}

#[test]
fn failed_mount_keeps_existing_old_record_bytes_untouched() {
    let temp = TempDir::new("old-record");
    let data_dir = temp.data_dir();
    let original = r#"{
  "schema_version": 1,
  "mounts": [ { "drive": "W:", "remote_name": "https://old.example/dav" } ]
}
"#;
    write_mounts(&data_dir, original);
    let backend = MockBackend::default();
    backend
        .lock()
        .connect_errors
        .push_back(CoreError::with_win32(
            ErrorCode::AuthenticationFailed,
            "用户名或密码不正确（测试预设）",
            86,
        ));
    let service = new_service(&backend, &data_dir);
    let error = service
        .mount(&https_request(
            "https://new.example/dav",
            Some(drive("W:")),
            "synthetic-pass",
        ))
        .expect_err("connect failure");
    assert_eq!(error.code, ErrorCode::AuthenticationFailed);
    assert_eq!(
        fs::read_to_string(data_dir.join("mounts.json")).expect("read"),
        original
    );
    let calls = take_calls(&backend);
    assert!(matches!(&calls[0], Call::Occupied));
    assert!(matches!(&calls[1], Call::Connect { .. }));
    assert_eq!(
        calls.len(),
        2,
        "no disconnect when backend connect itself failed"
    );
}

#[test]
fn list_marks_only_canonical_matching_records_as_managed_and_is_read_only() {
    let temp = TempDir::new("list");
    let data_dir = temp.data_dir();
    write_mounts(&data_dir, MANAGED_RECORDS);
    let before = fs::read(data_dir.join("mounts.json")).expect("read before");
    let backend = MockBackend::default();
    {
        let mut mock = backend.lock();
        mock.connections.insert(
            drive("W:"),
            String::from("https://MANAGED.example:443/dav/"),
        );
        mock.connections
            .insert(drive("Q:"), String::from("https://q.example/dav"));
        mock.connections
            .insert(drive("Z:"), String::from("https://external.example/dav"));
        mock.connections
            .insert(drive("X:"), String::from("https://x.example/dav"));
        mock.connections
            .insert(drive("Y:"), String::from("https://y.example/dav"));
        mock.connections
            .insert(drive("V:"), String::from("\\\\server\\share"));
    }
    let service = new_service(&backend, &data_dir);
    let listed = service.list_network_drives().expect("list network drives");
    let summary: Vec<(String, String, bool)> = listed
        .iter()
        .map(|item| {
            (
                item.drive.to_string(),
                item.remote_name.clone(),
                item.managed,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                String::from("Q:"),
                String::from("https://q.example/dav"),
                false
            ),
            (String::from("V:"), String::from("\\\\server\\share"), false),
            (
                String::from("W:"),
                String::from("https://MANAGED.example:443/dav/"),
                true
            ),
            (
                String::from("X:"),
                String::from("https://x.example/dav"),
                false
            ),
            (
                String::from("Y:"),
                String::from("https://y.example/dav"),
                false
            ),
            (
                String::from("Z:"),
                String::from("https://external.example/dav"),
                false
            ),
        ]
    );
    let calls = take_calls(&backend);
    assert!(matches!(&calls[0], Call::List));
    let matcher_calls: Vec<&Call> = calls
        .iter()
        .filter(|call| matches!(call, Call::RemoteMatches { .. }))
        .collect();
    assert_eq!(
        matcher_calls.len(),
        2,
        "invalid records Q/X must skip remote_matches"
    );
    assert!(calls
        .iter()
        .all(|call| !matches!(call, Call::Disconnect(_) | Call::Connect { .. })));
    assert!(matches!(
        &matcher_calls[0],
        Call::RemoteMatches { recorded, current } if recorded == "https://managed.example/dav" && current == "https://MANAGED.example:443/dav/"
    ));
    assert!(matches!(
        &matcher_calls[1],
        Call::RemoteMatches { recorded, current } if recorded == "https://recorded.example/dav" && current == "https://external.example/dav"
    ));
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("read after"),
        before
    );
    assert_eq!(
        backend.lock().connections.len(),
        6,
        "listing must not remove mappings"
    );
    assert!(!data_dir.join("config.json").exists());
    assert!(!data_dir.join("secrets").exists());
}

#[test]
fn list_enumerates_without_records_as_external_and_propagates_backend_or_record_errors() {
    // 没有 mounts.json：全部为外部映射，不创建记录文件或目录。
    let temp = TempDir::new("list-no-records");
    let data_dir = temp.data_dir();
    let backend = MockBackend::default();
    backend
        .lock()
        .connections
        .insert(drive("Z:"), String::from("https://external.example/dav"));
    let service = new_service(&backend, &data_dir);
    let listed = service.list_network_drives().expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].drive, drive("Z:"));
    assert!(!listed[0].managed);
    assert!(!data_dir.exists());
    let _ = take_calls(&backend);

    // 后端枚举失败：原样返回错误。
    let expected = CoreError::with_win32(
        ErrorCode::NetworkError,
        "枚举网络驱动器失败（测试预设）",
        1222,
    );
    backend.lock().list_error = Some(expected.clone());
    assert_eq!(
        service.list_network_drives().expect_err("backend error"),
        expected
    );
    assert!(take_calls(&backend)
        .iter()
        .all(|call| matches!(call, Call::List)));

    // mounts.json 损坏：返回 ConfigCorrupt，不调用 disconnect/connect，不修改记录。
    let corrupt = b"{broken";
    fs::create_dir_all(&data_dir).expect("data dir");
    fs::write(data_dir.join("mounts.json"), corrupt).expect("seed corrupt");
    backend.lock().list_error = None;
    let error = service.list_network_drives().expect_err("corrupt records");
    assert_eq!(error.code, ErrorCode::ConfigCorrupt);
    let calls = take_calls(&backend);
    assert!(matches!(calls.as_slice(), [Call::List]));
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("read"),
        corrupt
    );
    assert_eq!(
        backend.lock().connections.len(),
        1,
        "system connection must stay untouched"
    );
}

#[test]
fn unmount_managed_mapping_disconnects_removes_record_and_is_not_connected_afterwards() {
    let temp = TempDir::new("unmount-ok");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let service = new_service(&backend, &data_dir);
    service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("W:")),
            "synthetic-pass",
        ))
        .expect("mount");
    let _ = take_calls(&backend);
    let outcome = service.unmount(drive("w:")).expect("managed unmount");
    assert_eq!(outcome.drive, drive("W:"));
    assert_eq!(
        take_calls(&backend),
        vec![
            Call::Query(drive("W:")),
            Call::RemoteMatches {
                recorded: String::from("https://example.com/dav"),
                current: String::from("https://example.com/dav"),
            },
            Call::Disconnect(drive("W:")),
        ]
    );
    assert!(backend.lock().connections.is_empty());
    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(data_dir.join("mounts.json")).expect("records"))
            .expect("json");
    assert_eq!(
        records,
        serde_json::json!({ "schema_version": 1, "mounts": [] })
    );

    let error = service.unmount(drive("W:")).expect_err("already unmounted");
    assert_eq!(error.code, ErrorCode::NotConnected);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("W:"))]);
}

#[test]
fn unmount_never_disconnects_external_mapping_without_record_or_with_mismatched_record() {
    // 外部 Z: 已连接、没有任何记录。
    let temp = TempDir::new("unmount-external");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    backend.lock().connections.insert(
        drive("Z:"),
        String::from("\\\\existing.example@SSL\\DavWWWRoot"),
    );
    let service = new_service(&backend, &data_dir);
    let error = service.unmount(drive("Z:")).expect_err("external mapping");
    assert_eq!(error.code, ErrorCode::NotManaged);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("Z:"))]);
    assert_eq!(
        backend.lock().connections.get(&drive("Z:")),
        Some(&String::from("\\\\existing.example@SSL\\DavWWWRoot"))
    );
    assert!(
        !data_dir.exists(),
        "list/unmount of external must not create state"
    );

    // 有记录但远程名不匹配：不得 disconnect，记录保持不变。
    let temp = TempDir::new("unmount-mismatch");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let records = r#"{
  "schema_version": 1,
  "mounts": [ { "drive": "W:", "remote_name": "https://recorded.example/dav" } ]
}
"#;
    write_mounts(&data_dir, records);
    backend
        .lock()
        .connections
        .insert(drive("W:"), String::from("https://other.example/dav"));
    let service = new_service(&backend, &data_dir);
    let error = service.unmount(drive("W:")).expect_err("mismatch");
    assert_eq!(error.code, ErrorCode::NotManaged);
    assert!(matches!(
        take_calls(&backend).as_slice(),
        [Call::Query(d), Call::RemoteMatches { .. }] if *d == drive("W:")
    ));
    assert_eq!(backend.lock().connections.len(), 1);
    assert_eq!(
        fs::read_to_string(data_dir.join("mounts.json")).expect("read"),
        records
    );

    // 记录的 remote_name 不是规范化合法 URL：不调用 remote_matches、不 disconnect。
    let temp = TempDir::new("unmount-invalid-record");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let records = r#"{
  "schema_version": 1,
  "mounts": [ { "drive": "W:", "remote_name": "HTTPS://Recorded.Example/dav/" } ]
}
"#;
    write_mounts(&data_dir, records);
    backend
        .lock()
        .connections
        .insert(drive("W:"), String::from("https://recorded.example/dav"));
    let service = new_service(&backend, &data_dir);
    let error = service
        .unmount(drive("W:"))
        .expect_err("noncanonical record");
    assert_eq!(error.code, ErrorCode::NotManaged);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("W:"))]);
    assert_eq!(backend.lock().connections.len(), 1);
    assert_eq!(
        fs::read_to_string(data_dir.join("mounts.json")).expect("read"),
        records
    );
}

#[test]
fn unmount_with_corrupt_records_or_query_error_never_disconnects() {
    let temp = TempDir::new("unmount-corrupt");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let corrupt = b"{ definitely not mounts";
    fs::create_dir_all(&data_dir).expect("data dir");
    fs::write(data_dir.join("mounts.json"), corrupt).expect("seed");
    backend
        .lock()
        .connections
        .insert(drive("W:"), String::from("https://example.com/dav"));
    let service = new_service(&backend, &data_dir);
    let error = service
        .unmount(drive("W:"))
        .expect_err("corrupt records with connection");
    assert_eq!(error.code, ErrorCode::ConfigCorrupt);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("W:"))]);
    assert_eq!(backend.lock().connections.len(), 1);
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("read"),
        corrupt
    );

    let query_error = CoreError::with_win32(
        ErrorCode::NetworkError,
        "查询连接状态失败（测试预设）",
        1201,
    );
    backend
        .lock()
        .query_errors
        .insert(drive("W:"), query_error.clone());
    let error = service.unmount(drive("W:")).expect_err("query failure");
    assert_eq!(error, query_error);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("W:"))]);
    assert_eq!(backend.lock().connections.len(), 1);
}

#[test]
fn unmount_failure_keeps_record_and_mapping_for_safe_retry() {
    let temp = TempDir::new("unmount-retry");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let service = new_service(&backend, &data_dir);
    service
        .mount(&https_request(
            "https://example.com/dav",
            Some(drive("W:")),
            "synthetic-pass",
        ))
        .expect("mount");
    let _ = take_calls(&backend);
    let records_before = fs::read(data_dir.join("mounts.json")).expect("records before");
    backend.lock().disconnect_errors.insert(
        drive("W:"),
        CoreError::with_win32(ErrorCode::UnmountFailed, "卸载失败（测试预设占用）", 32),
    );
    let error = service
        .unmount(drive("W:"))
        .expect_err("disconnect failure");
    assert_eq!(error.code, ErrorCode::UnmountFailed);
    assert_eq!(error.win32_code, Some(32));
    let calls = take_calls(&backend);
    assert_eq!(calls.len(), 3);
    assert!(matches!(calls[0], Call::Query(_)));
    assert!(matches!(calls[1], Call::RemoteMatches { .. }));
    assert_eq!(calls[2], Call::Disconnect(drive("W:")));
    assert_eq!(
        backend.lock().connections.len(),
        1,
        "mapping kept on disconnect failure"
    );
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("records after"),
        records_before
    );

    backend.lock().disconnect_errors.clear();
    let outcome = service
        .unmount(drive("W:"))
        .expect("retry after failure must succeed");
    assert_eq!(outcome.drive, drive("W:"));
    assert!(backend.lock().connections.is_empty());
    let calls = take_calls(&backend);
    assert_eq!(calls.last(), Some(&Call::Disconnect(drive("W:"))));
    let records: serde_json::Value =
        serde_json::from_slice(&fs::read(data_dir.join("mounts.json")).expect("records"))
            .expect("json");
    assert_eq!(records["mounts"], serde_json::json!([]));
}

#[test]
fn unmount_not_connected_cleans_only_that_stale_record_and_ignores_corruption_during_cleanup() {
    let temp = TempDir::new("unmount-stale");
    let backend = MockBackend::default();
    let data_dir = temp.data_dir();
    let records = r#"{
  "schema_version": 1,
  "mounts": [
    { "drive": "Q:", "remote_name": "https://stale.example/dav" },
    { "drive": "W:", "remote_name": "https://keep.example/dav" }
  ]
}
"#;
    write_mounts(&data_dir, records);
    let service = new_service(&backend, &data_dir);
    let error = service.unmount(drive("Q:")).expect_err("not connected");
    assert_eq!(error.code, ErrorCode::NotConnected);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("Q:"))]);
    let remaining: serde_json::Value =
        serde_json::from_slice(&fs::read(data_dir.join("mounts.json")).expect("records"))
            .expect("json");
    assert_eq!(
        remaining["mounts"],
        serde_json::json!([ { "drive": "W:", "remote_name": "https://keep.example/dav" } ])
    );

    // 记录损坏时忽略清理并返回 NotConnected，原文件不被改写。
    let corrupt = b"{not valid";
    fs::write(data_dir.join("mounts.json"), corrupt).expect("seed corrupt");
    let _ = take_calls(&backend);
    let error = service
        .unmount(drive("Q:"))
        .expect_err("not connected with corrupt records");
    assert_eq!(error.code, ErrorCode::NotConnected);
    assert_eq!(take_calls(&backend), vec![Call::Query(drive("Q:"))]);
    assert_eq!(
        fs::read(data_dir.join("mounts.json")).expect("read"),
        corrupt
    );
}
