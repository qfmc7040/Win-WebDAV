//! 数据目录（%APPDATA%\WinWebDAV 或显式目录）中的持久化状态：config.json、secrets\id.dpapi、mounts.json。
//! 仅由 winwebdav-core 内部使用。读取不自动创建目录；写入采用原子替换并保留旧文件直到新内容落盘。

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::drive::DriveLetter;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::profile::{
    drive_preference_to_stored, is_valid_profile_id, is_valid_username, stored_to_drive_preference,
    trim_ascii_ws,
};
use crate::url::normalize_url;
use crate::windows::fsutil::atomic_write;

const SCHEMA_VERSION: u32 = 1;
const CONFIG_FILE: &str = "config.json";
const MOUNTS_FILE: &str = "mounts.json";
const SECRETS_DIR: &str = "secrets";

/// config.json 中一条非敏感配置的存储形态（字段名即 JSON schema）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoredProfile {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) drive: String,
    pub(crate) username: String,
}

#[derive(Serialize, Deserialize)]
struct ConfigFile {
    schema_version: u32,
    profiles: Vec<StoredProfile>,
}

/// mounts.json 中一条托管映射记录。remote_name 为规范化 URL（加载时不强制规范化，
/// 非法/失效记录保留给归属判断拒绝与后续 unmount 清理，绝不据此断开）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MountRecord {
    pub(crate) drive: String,
    pub(crate) remote_name: String,
}

#[derive(Serialize, Deserialize)]
struct MountsFile {
    schema_version: u32,
    mounts: Vec<MountRecord>,
}

fn corrupt_config_error() -> CoreError {
    CoreError::new(
        ErrorCode::ConfigCorrupt,
        "配置文件 config.json 已损坏、包含非法值或使用了不支持的版本；未修改或覆盖原文件，请备份后修复或删除该文件再重试。",
    )
}

fn corrupt_mounts_error() -> CoreError {
    CoreError::new(
        ErrorCode::ConfigCorrupt,
        "托管映射记录 mounts.json 已损坏、包含非法值或使用了不支持的版本；为保护外部映射未做任何更改，请检查该文件后重试。",
    )
}

fn sanitize_io_detail(error: &io::Error) -> String {
    error
        .to_string()
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn io_error(action: &str, error: &io::Error) -> CoreError {
    let detail = sanitize_io_detail(error);
    let message = if detail.is_empty() {
        format!("{action}失败，请检查当前用户对数据目录的访问权限和磁盘空间后重试。")
    } else {
        format!("{action}失败（{detail}），请检查当前用户对数据目录的访问权限和磁盘空间后重试。")
    };
    match error.raw_os_error() {
        Some(raw) if raw > 0 => CoreError::with_win32(ErrorCode::ConfigIo, message, raw as u32),
        _ => CoreError::new(ErrorCode::ConfigIo, message),
    }
}

fn invalid_data_dir_error(action: &str) -> CoreError {
    io_error(
        action,
        &io::Error::new(io::ErrorKind::InvalidInput, "数据目录路径不是目录"),
    )
}

/// 返回 true 表示目录存在且为目录，false 表示不存在；其他错误（含路径存在但不是目录）为 ConfigIo。
fn directory_exists_or_missing(dir: &Path, action: &str) -> CoreResult<bool> {
    match fs::metadata(dir) {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(invalid_data_dir_error(action)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(action, &error)),
    }
}

fn read_optional_file(path: &Path, dir: &Path, action: &str) -> CoreResult<Option<Vec<u8>>> {
    if !directory_exists_or_missing(dir, action)? {
        return Ok(None);
    }
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(action, &error)),
    }
}

fn serialize_pretty<T: Serialize>(value: &T) -> CoreResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "无法序列化本地状态数据，请稍后重试。"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CONFIG_FILE)
}

pub(crate) fn mounts_path(data_dir: &Path) -> PathBuf {
    data_dir.join(MOUNTS_FILE)
}

fn secrets_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(SECRETS_DIR)
}

fn password_path(data_dir: &Path, profile_id: &str) -> PathBuf {
    debug_assert!(is_valid_profile_id(profile_id));
    secrets_dir(data_dir).join(format!("{profile_id}.dpapi"))
}

/// URL 必须是由 normalize_url 产生的规范形式（保存/记录中不保留非规范写法）。
pub(crate) fn is_canonical_url(text: &str) -> bool {
    match normalize_url(text) {
        Ok(canonical) => canonical == text,
        Err(_) => false,
    }
}

fn validate_stored_profile(profile: &StoredProfile) -> CoreResult<()> {
    if !is_valid_profile_id(&profile.id) {
        return Err(corrupt_config_error());
    }
    if profile.name.is_empty()
        || profile.name.chars().count() > 128
        || trim_ascii_ws(&profile.name) != profile.name
    {
        return Err(corrupt_config_error());
    }
    if !is_canonical_url(&profile.url) {
        return Err(corrupt_config_error());
    }
    if stored_to_drive_preference(&profile.drive).is_none() {
        return Err(corrupt_config_error());
    }
    if !is_valid_username(&profile.username) || trim_ascii_ws(&profile.username) != profile.username
    {
        return Err(corrupt_config_error());
    }
    Ok(())
}

/// 读取并严格校验 config.json。文件缺失（含目录不存在）返回空列表；损坏返回 ConfigCorrupt 且绝不重写。
pub(crate) fn load_config(data_dir: &Path) -> CoreResult<Vec<StoredProfile>> {
    let action = "读取配置文件 config.json";
    let Some(bytes) = read_optional_file(&config_path(data_dir), data_dir, action)? else {
        return Ok(Vec::new());
    };
    let parsed: ConfigFile = serde_json::from_slice(&bytes).map_err(|_| corrupt_config_error())?;
    if parsed.schema_version != SCHEMA_VERSION {
        return Err(corrupt_config_error());
    }
    let mut seen_ids = HashSet::new();
    for profile in &parsed.profiles {
        validate_stored_profile(profile)?;
        if !seen_ids.insert(profile.id.as_str()) {
            return Err(corrupt_config_error());
        }
    }
    Ok(parsed.profiles)
}

/// 原子写回 config.json（保持传入顺序：新建追加、更新原位）。
pub(crate) fn save_config(data_dir: &Path, profiles: &[StoredProfile]) -> CoreResult<()> {
    let file = ConfigFile {
        schema_version: SCHEMA_VERSION,
        profiles: profiles.to_vec(),
    };
    let bytes = serialize_pretty(&file)?;
    atomic_write(&config_path(data_dir), &bytes)
        .map_err(|error| io_error("写入配置文件 config.json", &error))
}

/// 是否存在普通文件形态的已保存密文；读取元数据失败按不存在处理，仅用于派生 has_saved_password。
pub(crate) fn has_saved_password(data_dir: &Path, profile_id: &str) -> bool {
    if !is_valid_profile_id(profile_id) {
        return false;
    }
    fs::metadata(password_path(data_dir, profile_id))
        .map(|metadata| metadata.is_file())
        .unwrap_or(false)
}

/// 读取 DPAPI 原始密文；不存在返回 None；读取失败返回 ConfigIo。
pub(crate) fn read_ciphertext(data_dir: &Path, profile_id: &str) -> CoreResult<Option<Vec<u8>>> {
    let action = "读取已保存的密码密文";
    if !directory_exists_or_missing(data_dir, action)? {
        return Ok(None);
    }
    let secrets = secrets_dir(data_dir);
    match fs::metadata(&secrets) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(invalid_data_dir_error(action)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(action, &error)),
    }
    match fs::read(password_path(data_dir, profile_id)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(action, &error)),
    }
}

/// 原子写入/替换 secrets\id.dpapi；失败时旧密文保持不变（尽力），返回 ConfigIo。
pub(crate) fn write_ciphertext(data_dir: &Path, profile_id: &str, blob: &[u8]) -> CoreResult<()> {
    atomic_write(&password_path(data_dir, profile_id), blob)
        .map_err(|error| io_error("写入已保存的密码密文", &error))
}

/// 删除密文；本来不存在视为成功；其他删除失败返回 ConfigIo。
pub(crate) fn remove_ciphertext(data_dir: &Path, profile_id: &str) -> CoreResult<()> {
    let action = "删除已保存的密码密文";
    if !directory_exists_or_missing(data_dir, action)? {
        return Ok(());
    }
    match fs::remove_file(password_path(data_dir, profile_id)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error(action, &error)),
    }
}

fn is_valid_mount_record_drive(text: &str) -> bool {
    match DriveLetter::parse(text) {
        Ok(drive) => drive.to_string() == text,
        Err(_) => false,
    }
}

/// 读取并校验 mounts.json。文件缺失返回空记录；JSON/版本/字段类型错误、盘符非法或重复返回 ConfigCorrupt。
pub(crate) fn load_mounts(data_dir: &Path) -> CoreResult<Vec<MountRecord>> {
    let action = "读取托管映射记录 mounts.json";
    let Some(bytes) = read_optional_file(&mounts_path(data_dir), data_dir, action)? else {
        return Ok(Vec::new());
    };
    let parsed: MountsFile = serde_json::from_slice(&bytes).map_err(|_| corrupt_mounts_error())?;
    if parsed.schema_version != SCHEMA_VERSION {
        return Err(corrupt_mounts_error());
    }
    let mut seen_drives = HashSet::new();
    for record in &parsed.mounts {
        if !is_valid_mount_record_drive(&record.drive) {
            return Err(corrupt_mounts_error());
        }
        if !seen_drives.insert(record.drive.as_str()) {
            return Err(corrupt_mounts_error());
        }
    }
    Ok(parsed.mounts)
}

/// 原子写回 mounts.json。
pub(crate) fn save_mounts(data_dir: &Path, records: &[MountRecord]) -> CoreResult<()> {
    let file = MountsFile {
        schema_version: SCHEMA_VERSION,
        mounts: records.to_vec(),
    };
    let bytes = serialize_pretty(&file)?;
    atomic_write(&mounts_path(data_dir), &bytes)
        .map_err(|error| io_error("写入托管映射记录 mounts.json", &error))
}

/// 校验并转换成对调用者可见的配置副本（含派生的 has_saved_password）。
pub(crate) fn to_connection_profile(
    data_dir: &Path,
    stored: &StoredProfile,
) -> CoreResult<crate::ConnectionProfile> {
    let drive = stored_to_drive_preference(&stored.drive).ok_or_else(corrupt_config_error)?;
    Ok(crate::ConnectionProfile {
        id: stored.id.clone(),
        name: stored.name.clone(),
        url: stored.url.clone(),
        drive,
        username: stored.username.clone(),
        has_saved_password: has_saved_password(data_dir, &stored.id),
    })
}

/// 构造新配置的存储形态（调用前已校验字段）。
pub(crate) fn new_stored_profile(
    id: String,
    name: String,
    url: String,
    drive: crate::DrivePreference,
    username: String,
) -> StoredProfile {
    StoredProfile {
        id,
        name,
        url,
        drive: drive_preference_to_stored(drive),
        username,
    }
}
