//! 配置、DPAPI 密文文件与数据完整性的集成测试：真实 WinWebDavService 的配置/凭据方法 + 临时隔离目录，
//! 不调用任何真实挂载后端方法。

mod common;

use std::fs;

use common::TempDir;
use winwebdav_core::{
    ConnectionProfile, DriveLetter, DrivePreference, ErrorCode, ProfileInput, SecretString,
    WinWebDavService,
};

fn service_at(temp: &TempDir) -> WinWebDavService {
    WinWebDavService::with_data_dir(temp.data_dir())
        .expect("construct real service for isolated dir")
}

fn input(name: &str, url: &str, drive: DrivePreference, username: &str) -> ProfileInput {
    ProfileInput {
        id: None,
        name: name.to_owned(),
        url: url.to_owned(),
        drive,
        username: username.to_owned(),
    }
}

fn valid_new_input(name: &str) -> ProfileInput {
    input(
        name,
        "https://example.com/dav",
        DrivePreference::Auto,
        "alice",
    )
}

fn create(temp: &TempDir, name: &str) -> ConnectionProfile {
    service_at(temp)
        .save_profile(&valid_new_input(name))
        .expect("save valid profile")
}

fn is_profile_id(id: &str) -> bool {
    match id.strip_prefix("p_") {
        Some(rest) => {
            rest.len() == 16
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        None => false,
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn config_bytes(temp: &TempDir) -> Vec<u8> {
    fs::read(temp.data_dir().join("config.json")).expect("config.json readable")
}

fn cipher_path(temp: &TempDir, id: &str) -> std::path::PathBuf {
    temp.data_dir().join("secrets").join(format!("{id}.dpapi"))
}

#[test]
fn missing_state_is_empty_and_read_only_profile_operations_do_not_create_directories() {
    let temp = TempDir::new("missing");
    let data_dir = temp.data_dir();
    let service = service_at(&temp);
    assert!(service
        .list_profiles()
        .expect("list on missing dir")
        .is_empty());
    let error = service
        .get_profile("p_0123456789abcdef")
        .expect_err("missing profile");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    let error = service
        .store_password("p_0123456789abcdef", &SecretString::new("x"))
        .expect_err("missing profile store");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    let error = service
        .forget_password("p_0123456789abcdef")
        .expect_err("missing profile forget");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    let error = service
        .delete_profile("p_0123456789abcdef")
        .expect_err("missing profile delete");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    assert!(
        !data_dir.exists(),
        "read-only operations must not create the data directory"
    );
    assert!(fs::read_dir(temp.path())
        .expect("temp root")
        .next()
        .is_none());
}

#[test]
fn save_profile_normalizes_validates_and_writes_exact_non_sensitive_schema() {
    let temp = TempDir::new("schema");
    let data_dir = temp.data_dir();
    let service = service_at(&temp);
    let saved = service
        .save_profile(&input(
            " 团队网盘 ",
            "HTTPS://Example.COM:443/dav/",
            DrivePreference::Fixed(DriveLetter::parse("w:").expect("W:")),
            " alice ",
        ))
        .expect("save first profile");
    assert!(is_profile_id(&saved.id), "id format: {}", saved.id);
    assert_eq!(saved.name, "团队网盘");
    assert_eq!(saved.url, "https://example.com/dav");
    assert_eq!(
        saved.drive,
        DrivePreference::Fixed(DriveLetter::parse("W:").expect("W:"))
    );
    assert_eq!(saved.username, "alice");
    assert!(!saved.has_saved_password);

    let raw = config_bytes(&temp);
    assert!(!contains_bytes(&raw, b"password"));
    assert!(!contains_bytes(&raw, b"has_saved_password"));
    let parsed: serde_json::Value = serde_json::from_slice(&raw).expect("config JSON");
    assert_eq!(
        parsed,
        serde_json::json!({
            "schema_version": 1,
            "profiles": [ {
                "id": saved.id,
                "name": "团队网盘",
                "url": "https://example.com/dav",
                "drive": "W:",
                "username": "alice"
            } ]
        })
    );
    assert!(
        !data_dir.join("secrets").exists(),
        "save_profile must never create ciphertext"
    );
    assert_eq!(service.get_profile(&saved.id).expect("get by id"), saved);
    assert_eq!(
        service_at(&temp)
            .list_profiles()
            .expect("new instance reads state"),
        vec![saved.clone()]
    );

    // http URL 可保存且规范化为小写主机/去默认端口，供后续显式允许时使用。
    let second = service
        .save_profile(&input(
            "实验室",
            " HTTP://Example.COM:80/dav/ ",
            DrivePreference::Auto,
            "\tbob\t",
        ))
        .expect("save second profile");
    assert_eq!(second.url, "http://example.com/dav");
    assert_eq!(second.username, "bob");
    assert_ne!(second.id, saved.id);
    assert!(is_profile_id(&second.id));
    let parsed: serde_json::Value =
        serde_json::from_slice(&config_bytes(&temp)).expect("config JSON");
    assert_eq!(parsed["profiles"].as_array().expect("profiles").len(), 2);
    assert_eq!(parsed["profiles"][1]["drive"], "auto");
    assert_eq!(parsed["profiles"][1]["url"], "http://example.com/dav");
}

#[test]
fn profile_name_url_drive_and_username_validation_errors_leave_state_untouched() {
    let temp = TempDir::new("validation");
    let service = service_at(&temp);
    let too_long = "名".repeat(129);
    let cases: Vec<(ProfileInput, ErrorCode)> = vec![
        (
            input(
                "",
                "https://example.com/dav",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::InvalidProfile,
        ),
        (
            input(
                " \t\r\n ",
                "https://example.com/dav",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::InvalidProfile,
        ),
        (
            input(
                &too_long,
                "https://example.com/dav",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::InvalidProfile,
        ),
        (
            input(
                "ok",
                "ftp://example.com/dav",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::UnsupportedScheme,
        ),
        (
            input(
                "ok",
                "https://user:pw@example.com/dav",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::InvalidUrl,
        ),
        (
            input(
                "ok",
                "https://example.com/a/../b",
                DrivePreference::Auto,
                "alice",
            ),
            ErrorCode::InvalidUrl,
        ),
        (
            input(
                "ok",
                "https://example.com/dav",
                DrivePreference::Auto,
                "   ",
            ),
            ErrorCode::InvalidCredentials,
        ),
        (
            input(
                "ok",
                "https://example.com/dav",
                DrivePreference::Auto,
                "bad\nname",
            ),
            ErrorCode::InvalidCredentials,
        ),
        (
            input(
                "ok",
                "https://example.com/dav",
                DrivePreference::Auto,
                "bad\0name",
            ),
            ErrorCode::InvalidCredentials,
        ),
        (
            input(
                "ok",
                "https://example.com/dav",
                DrivePreference::Auto,
                "bad\u{7f}name",
            ),
            ErrorCode::InvalidCredentials,
        ),
    ];
    for (index, (candidate, expected)) in cases.iter().enumerate() {
        let error = service
            .save_profile(candidate)
            .expect_err("invalid profile input");
        assert_eq!(error.code, *expected, "case {index}");
        assert!(
            !error.message.contains('\r')
                && !error.message.contains('\n')
                && !error.message.contains('\t')
        );
    }
    assert!(
        !temp.data_dir().exists(),
        "invalid input must not create state directory"
    );

    // 128 个 Unicode 标量（含多字节与 emoji）是合法边界。
    let max_name = format!("{}{}", "名".repeat(127), "🔐");
    assert_eq!(max_name.chars().count(), 128);
    let saved = service
        .save_profile(&input(
            &max_name,
            "https://example.com/dav",
            DrivePreference::Auto,
            "alice",
        ))
        .expect("128 scalar name allowed");
    assert_eq!(saved.name, max_name);
    let before = config_bytes(&temp);

    let unknown = ProfileInput {
        id: Some(String::from("p_ffffffffffffffff")),
        ..valid_new_input("无此配置")
    };
    let error = service
        .save_profile(&unknown)
        .expect_err("unknown id update");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    let invalid_update = ProfileInput {
        id: Some(saved.id.clone()),
        ..input(
            "",
            "https://example.com/dav",
            DrivePreference::Auto,
            "alice",
        )
    };
    let error = service
        .save_profile(&invalid_update)
        .expect_err("invalid update");
    assert_eq!(error.code, ErrorCode::InvalidProfile);
    assert_eq!(
        config_bytes(&temp),
        before,
        "failed saves must not rewrite config"
    );
    assert_eq!(service.get_profile(&saved.id).expect("unchanged"), saved);
}

#[test]
fn profiles_list_sorted_stably_and_config_order_is_append_or_update_in_place() {
    let temp = TempDir::new("order");
    let service = service_at(&temp);
    let created = [
        create(&temp, "zeta"),
        create(&temp, "Alpha"),
        create(&temp, "中文"),
        create(&temp, "Alpha"),
        create(&temp, "aardvark"),
    ];
    let stored_order: Vec<String> = created.iter().map(|profile| profile.id.clone()).collect();
    let raw: serde_json::Value = serde_json::from_slice(&config_bytes(&temp)).expect("config");
    let raw_ids: Vec<String> = raw["profiles"]
        .as_array()
        .expect("array")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect();
    assert_eq!(raw_ids, stored_order, "new profiles must be appended");

    let listed = service.list_profiles().expect("list");
    let names: Vec<&str> = listed.iter().map(|profile| profile.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Alpha", "aardvark", "zeta", "中文"]);
    let alpha_ids: Vec<&str> = listed
        .iter()
        .filter(|profile| profile.name == "Alpha")
        .map(|profile| profile.id.as_str())
        .collect();
    let mut expected_alpha = vec![created[1].id.as_str(), created[3].id.as_str()];
    expected_alpha.sort_unstable();
    assert_eq!(
        alpha_ids, expected_alpha,
        "same name must be ordered by id ascending"
    );
    let mut expected = created.clone();
    expected.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.id.cmp(&right.id))
    });
    assert_eq!(listed, expected);

    // 更新原位：改名称与盘符偏好保留 id、密文与原始数组位置，新配置继续追加。
    let target = created[0].clone();
    let updated = service
        .save_profile(&ProfileInput {
            id: Some(target.id.clone()),
            name: String::from("beta"),
            url: String::from(" HTTPS://EXAMPLE.com:443/dav/ "),
            drive: DrivePreference::Fixed(DriveLetter::parse("q").expect("Q")),
            username: String::from(" alice "),
        })
        .expect("update in place");
    assert_eq!(updated.id, target.id);
    assert_eq!(updated.name, "beta");
    assert_eq!(updated.url, "https://example.com/dav");
    assert_eq!(
        updated.drive,
        DrivePreference::Fixed(DriveLetter::parse("Q:").expect("Q:"))
    );
    let raw: serde_json::Value = serde_json::from_slice(&config_bytes(&temp)).expect("config");
    let raw_ids: Vec<String> = raw["profiles"]
        .as_array()
        .expect("array")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect();
    assert_eq!(raw_ids, stored_order, "update must stay in place");
    assert_eq!(raw["profiles"][0]["name"], "beta");
    assert_eq!(raw["profiles"][0]["drive"], "Q:");
    let listed = service.list_profiles().expect("list after update");
    let names: Vec<&str> = listed.iter().map(|profile| profile.name.as_str()).collect();
    // 原来的 zeta 已被原位改名为 beta，不再存在；其余名称按 Unicode 码点升序。
    assert_eq!(names, vec!["Alpha", "Alpha", "aardvark", "beta", "中文"]);
}

#[test]
fn store_password_uses_dpapi_raw_blob_without_modifying_config_and_forget_is_idempotent() {
    let temp = TempDir::new("secrets");
    let service = service_at(&temp);
    let first = create(&temp, "first");
    let second = create(&temp, "second");
    let config_before = config_bytes(&temp);
    assert!(!first.has_saved_password);
    assert!(!temp.data_dir().join("secrets").exists());

    let sentinel_a = "core-test-store-sentinel-A-9f3a-密码!@#";
    service
        .store_password(&first.id, &SecretString::new(sentinel_a))
        .expect("store password");
    assert_eq!(
        config_bytes(&temp),
        config_before,
        "store_password must not modify config"
    );
    let blob_a = fs::read(cipher_path(&temp, &first.id)).expect("cipher file");
    assert!(!blob_a.is_empty());
    assert!(!contains_bytes(&blob_a, sentinel_a.as_bytes()));
    let raw_config = String::from_utf8(config_bytes(&temp)).expect("utf8 config");
    assert!(!raw_config.contains(sentinel_a));
    assert!(
        service
            .get_profile(&first.id)
            .expect("get first")
            .has_saved_password
    );
    assert!(
        !service
            .get_profile(&second.id)
            .expect("get second")
            .has_saved_password
    );
    assert_eq!(
        service
            .list_profiles()
            .expect("list")
            .iter()
            .filter(|p| p.has_saved_password)
            .count(),
        1
    );

    // 覆盖保存：旧密文被原子替换，新密文解密语义由服务测试与 DPAPI 单测覆盖。
    let sentinel_b = "core-test-store-sentinel-B-replacement-更长";
    service
        .store_password(&first.id, &SecretString::new(sentinel_b))
        .expect("overwrite password");
    let blob_b = fs::read(cipher_path(&temp, &first.id)).expect("new cipher");
    assert!(!blob_b.is_empty());
    assert_ne!(
        blob_a, blob_b,
        "DPAPI ciphertext should change on replacement"
    );
    assert!(!contains_bytes(&blob_b, sentinel_b.as_bytes()));
    let entries: Vec<String> = fs::read_dir(temp.data_dir().join("secrets"))
        .expect("secrets dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        entries,
        vec![format!("{}.dpapi", first.id)],
        "no temp files may remain"
    );
    assert_eq!(config_bytes(&temp), config_before);

    // 空字符串密码也允许保存（真实 DPAPI blob，非空文件）。
    service
        .store_password(&second.id, &SecretString::new(""))
        .expect("store empty password");
    let empty_blob = fs::read(cipher_path(&temp, &second.id)).expect("empty password cipher file");
    assert!(
        !empty_blob.is_empty(),
        "DPAPI output for empty plaintext must still be a real blob"
    );
    assert!(
        service
            .get_profile(&second.id)
            .expect("second")
            .has_saved_password
    );

    // forget 幂等且不修改 config。
    service.forget_password(&first.id).expect("forget first");
    assert!(!cipher_path(&temp, &first.id).exists());
    assert!(
        !service
            .get_profile(&first.id)
            .expect("first")
            .has_saved_password
    );
    assert_eq!(config_bytes(&temp), config_before);
    service
        .forget_password(&first.id)
        .expect("forget again is idempotent");
    assert_eq!(config_bytes(&temp), config_before);
}

#[test]
fn delete_profile_removes_ciphertext_and_entry_but_leaves_other_profiles_working() {
    let temp = TempDir::new("delete");
    let service = service_at(&temp);
    let doomed = create(&temp, "删除目标");
    let keeper = create(&temp, "保留");
    service
        .store_password(&doomed.id, &SecretString::new("synthetic-doomed-secret"))
        .expect("store doomed");
    service
        .store_password(&keeper.id, &SecretString::new("synthetic-keeper-secret"))
        .expect("store keeper");
    let keeper_blob = fs::read(cipher_path(&temp, &keeper.id)).expect("keeper cipher exists");

    service.delete_profile(&doomed.id).expect("delete profile");
    assert!(!cipher_path(&temp, &doomed.id).exists());
    let error = service
        .get_profile(&doomed.id)
        .expect_err("deleted not found");
    assert_eq!(error.code, ErrorCode::ProfileNotFound);
    assert_eq!(
        service.get_profile(&keeper.id).expect("keeper"),
        keeper.clone_with_saved(true)
    );
    assert_eq!(
        fs::read(cipher_path(&temp, &keeper.id)).expect("keeper cipher still"),
        keeper_blob
    );
    let raw: serde_json::Value = serde_json::from_slice(&config_bytes(&temp)).expect("config");
    assert_eq!(raw["profiles"].as_array().expect("array").len(), 1);
    assert_eq!(raw["profiles"][0]["id"], keeper.id);

    // 已删除 id 的密文操作按未知配置拒绝，不触碰其他文件；再删除仍返回 ProfileNotFound。
    for error in [
        service
            .store_password(&doomed.id, &SecretString::new("x"))
            .expect_err("store deleted"),
        service
            .forget_password(&doomed.id)
            .expect_err("forget deleted"),
        service
            .delete_profile(&doomed.id)
            .expect_err("delete again"),
    ] {
        assert_eq!(error.code, ErrorCode::ProfileNotFound);
    }
    assert!(cipher_path(&temp, &keeper.id).exists());
}

trait WithSaved {
    fn clone_with_saved(&self, saved: bool) -> ConnectionProfile;
}
impl WithSaved for ConnectionProfile {
    fn clone_with_saved(&self, saved: bool) -> ConnectionProfile {
        let mut clone = self.clone();
        clone.has_saved_password = saved;
        clone
    }
}

#[test]
fn identity_change_clears_ciphertext_but_name_drive_or_equivalent_input_preserves_it() {
    let temp = TempDir::new("identity");
    let service = service_at(&temp);
    let created = service
        .save_profile(&input(
            "原名",
            "https://example.com/dav",
            DrivePreference::Auto,
            "alice",
        ))
        .expect("create");
    let secret = SecretString::new("synthetic-identity-secret");
    service.store_password(&created.id, &secret).expect("store");
    let original_blob = fs::read(cipher_path(&temp, &created.id)).expect("cipher");

    // 仅名称/盘符偏好变化，且 URL/用户名输入只是等价的不同写法 → 密文保留。
    let preserved = service
        .save_profile(&ProfileInput {
            id: Some(created.id.clone()),
            name: String::from("改名后"),
            url: String::from(" HTTPS://EXAMPLE.COM:443/dav/ "),
            drive: DrivePreference::Fixed(DriveLetter::parse("X").expect("X")),
            username: String::from("  alice  "),
        })
        .expect("update non-identity fields");
    assert!(preserved.has_saved_password);
    assert_eq!(preserved.name, "改名后");
    assert_eq!(preserved.url, "https://example.com/dav");
    assert_eq!(preserved.username, "alice");
    assert_eq!(
        fs::read(cipher_path(&temp, &created.id)).expect("preserved cipher"),
        original_blob
    );

    // 规范化 URL 改变 → 旧密文自动删除，即使仍能重存也要求重新输入。
    let url_changed = service
        .save_profile(&ProfileInput {
            id: Some(created.id.clone()),
            name: String::from("改名后"),
            url: String::from("https://example.com/other"),
            drive: DrivePreference::Auto,
            username: String::from("alice"),
        })
        .expect("update url");
    assert!(!url_changed.has_saved_password);
    assert_eq!(url_changed.url, "https://example.com/other");
    assert!(!cipher_path(&temp, &created.id).exists());

    service
        .store_password(&created.id, &secret)
        .expect("restore after url change");
    let username_changed = service
        .save_profile(&ProfileInput {
            id: Some(created.id.clone()),
            name: String::from("改名后"),
            url: String::from("https://example.com/other"),
            drive: DrivePreference::Auto,
            username: String::from(" bob "),
        })
        .expect("update username");
    assert!(!username_changed.has_saved_password);
    assert_eq!(username_changed.username, "bob");
    assert!(!cipher_path(&temp, &created.id).exists());
    assert!(
        !service
            .get_profile(&created.id)
            .expect("get")
            .has_saved_password
    );
}

#[test]
fn valid_config_with_unknown_fields_is_accepted_and_unknown_fields_are_ignored() {
    let temp = TempDir::new("unknown-fields");
    let data_dir = temp.create_data_dir();
    let id = "p_0123456789abcdef";
    let json = r#"{
  "schema_version": 1,
  "future_top_level": { "anything": true },
  "profiles": [
    {
      "id": "p_0123456789abcdef",
      "name": "兼容旧未来字段",
      "url": "https://example.com/dav",
      "drive": "auto",
      "username": "alice",
      "future_profile_field": 42,
      "nested": { "a": [1, 2, 3] }
    }
  ]
}"#;
    fs::write(data_dir.join("config.json"), json).expect("seed config");
    let service = service_at(&temp);
    let listed = service.list_profiles().expect("unknown fields ignored");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].name, "兼容旧未来字段");
    assert_eq!(listed[0].drive, DrivePreference::Auto);
    assert!(!listed[0].has_saved_password);
    assert_eq!(service.get_profile(id).expect("get"), listed[0]);
}

#[test]
fn corrupt_config_is_reported_and_bytes_are_never_rewritten() {
    let temp = TempDir::new("corrupt");
    let data_dir = temp.create_data_dir();
    let valid_id = "p_0123456789abcdef";
    let cases: Vec<String> = vec![
        String::from("{ not json"),
        String::new(),
        String::from("null"),
        String::from("{}"),
        String::from("{\"schema_version\":1}"),
        String::from("{\"schema_version\":2,\"profiles\":[]}"),
        String::from("{\"schema_version\":0,\"profiles\":[]}"),
        String::from("{\"schema_version\":\"1\",\"profiles\":[]}"),
        String::from("{\"schema_version\":1,\"profiles\":{}}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"../evil\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789ABCDEF\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_short\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        format!("{{\"schema_version\":1,\"profiles\":[{{\"id\":\"{valid_id}\",\"name\":\"a\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}},{{\"id\":\"{valid_id}\",\"name\":\"b\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"bob\"}}]}}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\" leading\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        format!("{{\"schema_version\":1,\"profiles\":[{{\"id\":\"{valid_id}\",\"name\":\"{}\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}}]}}", "长".repeat(129)),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"ftp://example.com/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"HTTPS://Example.COM/dav\",\"drive\":\"auto\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"C:\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"w:\",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto \",\"username\":\"alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\" alice\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"bad\\nname\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":\"https://example.com/dav\",\"drive\":\"auto\",\"username\":\"bad\\u0000name\"}]}"),
        String::from("{\"schema_version\":1,\"profiles\":[{\"id\":\"p_0123456789abcdef\",\"name\":\"ok\",\"url\":123,\"drive\":\"auto\",\"username\":\"alice\"}]}"),
    ];

    let service = service_at(&temp);
    for (index, contents) in cases.iter().enumerate() {
        fs::write(data_dir.join("config.json"), contents.as_bytes()).expect("seed corrupt config");
        let before = fs::read(data_dir.join("config.json")).expect("read before");
        let error = service
            .list_profiles()
            .expect_err("corrupt config must fail list");
        assert_eq!(
            error.code,
            ErrorCode::ConfigCorrupt,
            "case {index}: {contents}"
        );
        assert!(!error.message.contains(['\r', '\n', '\t']), "case {index}");
        let error = service
            .get_profile(valid_id)
            .expect_err("corrupt config must fail get");
        assert_eq!(error.code, ErrorCode::ConfigCorrupt, "case {index}");
        let error = service
            .save_profile(&valid_new_input("新配置"))
            .expect_err("corrupt config must fail save");
        assert_eq!(
            error.code,
            ErrorCode::ConfigCorrupt,
            "case {index}: save must not overwrite"
        );
        let error = service
            .store_password(valid_id, &SecretString::new("x"))
            .expect_err("corrupt config must fail store");
        assert_eq!(error.code, ErrorCode::ConfigCorrupt, "case {index}");
        let error = service
            .delete_profile(valid_id)
            .expect_err("corrupt config must fail delete");
        assert_eq!(error.code, ErrorCode::ConfigCorrupt, "case {index}");
        assert_eq!(
            fs::read(data_dir.join("config.json")).expect("read after"),
            before,
            "case {index}"
        );
        assert!(
            !data_dir.join("secrets").exists(),
            "case {index}: corrupt config must not trigger ciphertext ops"
        );
        assert!(
            !data_dir.join("mounts.json").exists(),
            "case {index}: profile ops must not touch mounts"
        );
    }
}

#[test]
fn data_directory_path_blocked_by_regular_file_returns_config_io() {
    let temp = TempDir::new("blocked");
    let blocked = temp.join("blocked-data-dir");
    fs::write(&blocked, b"i am a file, not a directory").expect("create blocking file");
    let service = WinWebDavService::with_data_dir(&blocked).expect("constructor stays lazy");
    let error = service.list_profiles().expect_err("list on blocked dir");
    assert_eq!(error.code, ErrorCode::ConfigIo);
    assert_eq!(error.win32_code, None);
    let error = service
        .save_profile(&valid_new_input("x"))
        .expect_err("save on blocked dir");
    assert_eq!(error.code, ErrorCode::ConfigIo);
    let error = service
        .get_profile("p_0123456789abcdef")
        .expect_err("get on blocked dir");
    assert_eq!(error.code, ErrorCode::ConfigIo);
    assert_eq!(
        fs::read(&blocked).expect("blocking file intact"),
        b"i am a file, not a directory"
    );
}
