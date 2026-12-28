//! 软件数据（配置、凭据密文、托管映射与界面设置）的目录解析、旧版迁移与用户切换。
//!
//! 旧版位于 %APPDATA%\\WinWebDAV。新布局默认使用软件安装目录下的 data\\，并在
//! %APPDATA%\\WinWebDAV\\storage.json 保存实际数据目录定位。首次启动且旧目录有数据时
//! 自动复制到默认目录（保留旧文件，不删除）；默认目录不可写时回退旧目录，绝不假装成功。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::windows::fsutil::atomic_write;
use crate::APP_NAME;

/// 旧版用户数据目录名（位于 %APPDATA% 下，也保存目录定位文件）。
pub const LEGACY_DATA_DIR_NAME: &str = APP_NAME;
/// 新布局默认数据子目录名（位于软件安装目录下）。
pub const DEFAULT_DATA_SUBDIR: &str = "data";
/// 定位文件名（仅位于旧版 %APPDATA% 目录中）。
pub const STORAGE_LOCATOR_FILE: &str = "storage.json";

const LOCATOR_SCHEMA_VERSION: u32 = 1;
/// 可选显式数据目录覆盖（仅用于自动化测试隔离；正常使用不依赖该变量）。
const DATA_DIR_ENV: &str = "WINWEBDAV_DATA_DIR";
const PAYLOAD_FILES: [&str; 3] = ["config.json", "ui.json", "mounts.json"];
const SECRETS_DIR: &str = "secrets";
const MAX_LOCATOR_BYTES: u64 = 64 * 1024;

/// 解析后的软件数据目录及诊断信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageResolution {
    /// 当前生效、可读写的数据目录。
    pub data_dir: PathBuf,
    /// 安装目录下的默认数据目录。
    pub default_dir: PathBuf,
    /// 旧版 %APPDATA%\\WinWebDAV 目录（定位文件也在这里）。
    pub legacy_dir: PathBuf,
    /// 本次解析是否刚从旧目录完成了首次复制迁移。
    pub migrated_from_legacy: bool,
    /// 非致命问题（例如默认目录不可写而回退旧目录）；正常时为 None。
    pub notice: Option<String>,
}

/// 切换数据目录的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageSwitchOutcome {
    /// 切换后的数据目录解析结果。
    pub resolution: StorageResolution,
    /// 目标目录已有数据时直接切换（不覆盖）；否则为复制迁移。
    pub switched_existing: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StorageLocator {
    schema_version: u32,
    data_dir: String,
}

fn io_error(action: &str, error: &io::Error) -> CoreError {
    let detail = error
        .to_string()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let detail = detail.trim();
    let message = if detail.is_empty() {
        format!("{action}失败，请检查目录访问权限和磁盘空间后重试。")
    } else {
        format!("{action}失败（{detail}），请检查目录访问权限和磁盘空间后重试。")
    };
    match error.raw_os_error() {
        Some(raw) if raw > 0 => CoreError::with_win32(ErrorCode::ConfigIo, message, raw as u32),
        _ => CoreError::new(ErrorCode::ConfigIo, message),
    }
}

fn legacy_dir_from_env() -> CoreResult<PathBuf> {
    let appdata = match std::env::var("APPDATA") {
        Ok(value) if !value.is_empty() => value,
        _ => {
            return Err(CoreError::new(
                ErrorCode::ConfigIo,
                "无法定位用户配置目录：环境变量 APPDATA 缺失、为空或不是有效的 Unicode 字符串。",
            ));
        }
    };
    Ok(PathBuf::from(appdata).join(LEGACY_DATA_DIR_NAME))
}

fn default_dir_from_exe() -> CoreResult<PathBuf> {
    let exe = std::env::current_exe().map_err(|error| io_error("定位软件安装目录", &error))?;
    let dir = exe.parent().ok_or_else(|| {
        CoreError::new(
            ErrorCode::ConfigIo,
            "无法定位软件安装目录：当前程序路径缺少父目录。",
        )
    })?;
    Ok(dir.join(DEFAULT_DATA_SUBDIR))
}

fn has_payload(dir: &Path) -> bool {
    PAYLOAD_FILES.iter().any(|name| dir.join(name).is_file()) || dir.join(SECRETS_DIR).is_dir()
}

fn read_locator(legacy_dir: &Path) -> Result<Option<PathBuf>, String> {
    let path = legacy_dir.join(STORAGE_LOCATOR_FILE);
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法读取数据目录设置（{}）", error)),
    };
    if !metadata.is_file() || metadata.len() > MAX_LOCATOR_BYTES {
        return Err("数据目录设置文件无效".to_owned());
    }
    let bytes = fs::read(&path).map_err(|error| format!("无法读取数据目录设置（{error}）"))?;
    let locator: StorageLocator = serde_json::from_slice(&bytes)
        .map_err(|_| "数据目录设置文件已损坏或包含未知字段".to_owned())?;
    if locator.schema_version != LOCATOR_SCHEMA_VERSION {
        return Err("数据目录设置文件使用了不支持的版本".to_owned());
    }
    let target = PathBuf::from(&locator.data_dir);
    if locator.data_dir.is_empty() || !target.is_absolute() {
        return Err("数据目录设置中的路径不是绝对路径".to_owned());
    }
    Ok(Some(target))
}

fn write_locator(legacy_dir: &Path, target: &Path) -> CoreResult<()> {
    let target_text = target
        .to_str()
        .ok_or_else(|| CoreError::new(ErrorCode::ConfigIo, "数据目录路径包含无法保存的字符。"))?;
    let locator = StorageLocator {
        schema_version: LOCATOR_SCHEMA_VERSION,
        data_dir: target_text.to_owned(),
    };
    let mut bytes = serde_json::to_vec_pretty(&locator)
        .map_err(|_| CoreError::new(ErrorCode::ConfigIo, "无法序列化数据目录设置。"))?;
    bytes.push(b'\n');
    fs::create_dir_all(legacy_dir)
        .map_err(|error| io_error("创建数据目录定位文件所在目录", &error))?;
    atomic_write(&legacy_dir.join(STORAGE_LOCATOR_FILE), &bytes)
        .map_err(|error| io_error("保存数据目录设置", &error))
}

fn probe_writable(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    if !fs::metadata(dir)?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "路径不是目录"));
    }
    for attempt in 0..32u32 {
        let probe = dir.join(format!(
            ".winwebdav-write-probe-{}-{attempt}",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
        {
            Ok(file) => {
                drop(file);
                let _ = fs::remove_file(&probe);
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "无法创建写入探测文件",
    ))
}

/// 把 source 的白名单数据文件复制到 target 中尚不存在的对应项；不覆盖任何已有文件。
fn copy_missing_payload(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    let mut created_files: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let result = (|| -> io::Result<()> {
        for name in PAYLOAD_FILES {
            let from = source.join(name);
            if !from.is_file() {
                continue;
            }
            let to = target.join(name);
            if to.exists() {
                continue;
            }
            let bytes = fs::read(&from)?;
            atomic_write(&to, &bytes)?;
            created_files.push(to);
        }
        let secrets_from = source.join(SECRETS_DIR);
        if secrets_from.is_dir() {
            let secrets_to = target.join(SECRETS_DIR);
            if !secrets_to.exists() {
                fs::create_dir_all(&secrets_to)?;
                created_dirs.push(secrets_to.clone());
            }
            if !secrets_to.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "secrets 目标不是目录",
                ));
            }
            for entry in fs::read_dir(&secrets_from)? {
                let entry = entry?;
                let from = entry.path();
                if !from.is_file() {
                    continue;
                }
                let Some(name) = from.file_name() else {
                    continue;
                };
                let to = secrets_to.join(name);
                if to.exists() {
                    continue;
                }
                let bytes = fs::read(&from)?;
                atomic_write(&to, &bytes)?;
                created_files.push(to);
            }
        }
        Ok(())
    })();
    if result.is_err() {
        for path in created_files.iter().rev() {
            let _ = fs::remove_file(path);
        }
        for path in created_dirs.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
    result
}

fn ensure_dir(dir: &Path, action: &str) -> CoreResult<()> {
    fs::create_dir_all(dir).map_err(|error| io_error(action, &error))?;
    if !fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(CoreError::new(
            ErrorCode::ConfigIo,
            format!("{action}失败：路径不是目录。"),
        ));
    }
    Ok(())
}

/// 纯路径解析：legacy_dir 保存定位文件，default_dir 是安装目录下的默认目录。
pub fn resolve_storage_in(legacy_dir: &Path, default_dir: &Path) -> CoreResult<StorageResolution> {
    let locator = read_locator(legacy_dir);
    if let Ok(Some(target)) = locator {
        match ensure_dir(&target, "初始化已选数据目录").and_then(|_| {
            probe_writable(&target).map_err(|error| io_error("检查数据目录写入权限", &error))
        }) {
            Ok(()) => {
                return Ok(StorageResolution {
                    data_dir: target,
                    default_dir: default_dir.to_path_buf(),
                    legacy_dir: legacy_dir.to_path_buf(),
                    migrated_from_legacy: false,
                    notice: None,
                });
            }
            Err(error) => {
                ensure_dir(legacy_dir, "创建回退数据目录")?;
                return Ok(StorageResolution {
                    data_dir: legacy_dir.to_path_buf(),
                    default_dir: default_dir.to_path_buf(),
                    legacy_dir: legacy_dir.to_path_buf(),
                    migrated_from_legacy: false,
                    notice: Some(format!(
                        "无法使用已保存的数据目录（{}），已回退到 {}。",
                        error.message,
                        legacy_dir.display()
                    )),
                });
            }
        }
    }

    let mut locator_notice: Option<String> = None;
    if let Err(reason) = locator {
        locator_notice = Some(format!(
            "数据目录定位文件无效（{reason}），本次使用旧版数据目录；请重新选择目录以修复。"
        ));
    }

    let legacy_has_data = has_payload(legacy_dir);
    let default_ready = probe_writable(default_dir).is_ok();
    if default_ready {
        let mut migrated = false;
        if legacy_has_data && !has_payload(default_dir) {
            if let Err(error) = copy_missing_payload(legacy_dir, default_dir) {
                // 回退旧目录；保留旧数据不变。
                ensure_dir(legacy_dir, "创建回退数据目录")?;
                return Ok(StorageResolution {
                    data_dir: legacy_dir.to_path_buf(),
                    default_dir: default_dir.to_path_buf(),
                    legacy_dir: legacy_dir.to_path_buf(),
                    migrated_from_legacy: false,
                    notice: Some(format!(
                        "迁移旧版数据到默认目录失败（{error}）；已继续使用旧版数据目录 {}。",
                        legacy_dir.display()
                    )),
                });
            }
            migrated = legacy_has_data;
        }
        // 若用户手工把旧数据放到默认目录而无定位文件，则沿用默认目录已有数据。
        match write_locator(legacy_dir, default_dir) {
            Ok(()) => {
                return Ok(StorageResolution {
                    data_dir: default_dir.to_path_buf(),
                    default_dir: default_dir.to_path_buf(),
                    legacy_dir: legacy_dir.to_path_buf(),
                    migrated_from_legacy: migrated,
                    notice: locator_notice,
                });
            }
            Err(_) if legacy_has_data => {
                return Ok(StorageResolution {
                    data_dir: legacy_dir.to_path_buf(),
                    default_dir: default_dir.to_path_buf(),
                    legacy_dir: legacy_dir.to_path_buf(),
                    migrated_from_legacy: false,
                    notice: Some(format!(
                        "无法记录新的数据目录，已继续使用旧版数据目录 {}。",
                        legacy_dir.display()
                    )),
                });
            }
            Err(error) => return Err(error),
        }
    }

    // 默认目录不可写（例如普通用户无法写入 Program Files）：透明回退旧版用户目录。
    ensure_dir(legacy_dir, "创建回退数据目录")?;
    let notice = match locator_notice {
        Some(existing) => Some(format!("{existing} 默认目录不可写，已使用旧版数据目录。")),
        None => Some(format!(
            "默认数据目录 {} 当前不可写（例如安装在受保护的 Program Files 且未授予写权限），已回退到 {}。可在设置中选择有写入权限的目录。",
            default_dir.display(),
            legacy_dir.display()
        )),
    };
    Ok(StorageResolution {
        data_dir: legacy_dir.to_path_buf(),
        default_dir: default_dir.to_path_buf(),
        legacy_dir: legacy_dir.to_path_buf(),
        migrated_from_legacy: false,
        notice,
    })
}

/// 生产入口：读取 APPDATA 与当前程序目录，解析/首次迁移数据目录。
pub fn resolve_storage() -> CoreResult<StorageResolution> {
    let legacy = legacy_dir_from_env()?;
    let default = default_dir_from_exe()?;
    if let Some(raw) = std::env::var_os(DATA_DIR_ENV) {
        if !raw.is_empty() {
            let path = PathBuf::from(raw);
            if !path.is_absolute() {
                return Err(CoreError::new(
                    ErrorCode::ConfigIo,
                    "显式数据目录环境变量必须是绝对路径。",
                ));
            }
            // 显式覆盖保持与 with_data_dir 相同的只读语义：构造/status 不创建任何目录或文件。
            return Ok(StorageResolution {
                data_dir: path,
                default_dir: default,
                legacy_dir: legacy,
                migrated_from_legacy: false,
                notice: None,
            });
        }
    }
    resolve_storage_in(&legacy, &default)
}

/// 切换到 target 并返回新的解析结果。
///
/// - target 已有应用数据：保留目标原文件，直接切换；
/// - target 为空或仅含无关文件：复制当前数据（缺失项），成功后写入定位文件；
/// - 任一步失败：保持原定位不变并返回错误，不覆盖任何已有文件。
pub fn switch_data_dir(target: &Path) -> CoreResult<StorageSwitchOutcome> {
    let current = resolve_storage()?;
    switch_data_dir_in(&current, target)
}

fn switch_data_dir_in(
    current: &StorageResolution,
    target: &Path,
) -> CoreResult<StorageSwitchOutcome> {
    if !target.is_absolute() {
        return Err(CoreError::new(
            ErrorCode::ConfigIo,
            "目标数据目录必须是绝对路径。",
        ));
    }
    let same_path = |a: &Path, b: &Path| -> bool {
        let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
        let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
        ca == cb
    };
    if same_path(&current.data_dir, target) {
        return Ok(StorageSwitchOutcome {
            resolution: current.clone(),
            switched_existing: false,
        });
    }
    let target = target.to_path_buf();
    ensure_dir(&target, "创建目标数据目录")?;
    probe_writable(&target).map_err(|error| io_error("检查目标数据目录写入权限", &error))?;
    let switched_existing = has_payload(&target);
    if !switched_existing {
        copy_missing_payload(&current.data_dir, &target)
            .map_err(|error| io_error("迁移软件数据到新目录", &error))?;
    }
    write_locator(&current.legacy_dir, &target)?;
    Ok(StorageSwitchOutcome {
        resolution: StorageResolution {
            data_dir: target.clone(),
            default_dir: current.default_dir.clone(),
            legacy_dir: current.legacy_dir.clone(),
            migrated_from_legacy: false,
            notice: None,
        },
        switched_existing,
    })
}

/// 恢复安装目录下的默认数据目录。
pub fn reset_data_dir() -> CoreResult<StorageSwitchOutcome> {
    let default = default_dir_from_exe()?;
    switch_data_dir(&default)
}

/// 读取数据目录定位文件中的当前目标（不存在或无效时返回 None；用于只读诊断）。
pub fn locate_stored_data_dir() -> CoreResult<Option<PathBuf>> {
    let legacy = legacy_dir_from_env()?;
    read_locator(&legacy).map_err(|reason| CoreError::new(ErrorCode::ConfigCorrupt, reason))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new(tag: &str) -> Self {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "winwebdav-storage-{tag}-{}-{nanos}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn seed_legacy(legacy: &Path) {
        write(
            &legacy.join("config.json"),
            br#"{"schema_version":1,"profiles":[]}"#,
        );
        write(&legacy.join("ui.json"), b"legacy-ui");
        write(&legacy.join("mounts.json"), b"legacy-mounts");
        write(
            &legacy.join("secrets").join("p_0123456789abcdef.dpapi"),
            b"cipher",
        );
    }

    #[test]
    fn first_run_migrates_legacy_payload_to_default_and_keeps_source() {
        let root = TempRoot::new("migrate");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        let default = root.0.join("install").join("data");
        seed_legacy(&legacy);
        let out = resolve_storage_in(&legacy, &default).unwrap();
        assert!(out.migrated_from_legacy);
        assert_eq!(out.data_dir, default);
        assert_eq!(out.notice, None);
        assert_eq!(
            fs::read(default.join("config.json")).unwrap(),
            br#"{"schema_version":1,"profiles":[]}"#
        );
        assert_eq!(
            fs::read(default.join("secrets").join("p_0123456789abcdef.dpapi")).unwrap(),
            b"cipher"
        );
        assert_eq!(
            fs::read(legacy.join("config.json")).unwrap(),
            br#"{"schema_version":1,"profiles":[]}"#
        );
        assert!(legacy.join("storage.json").is_file());
        let again = resolve_storage_in(&legacy, &default).unwrap();
        assert!(!again.migrated_from_legacy);
        assert_eq!(again.data_dir, default);
    }

    #[test]
    fn fresh_install_uses_default_directory() {
        let root = TempRoot::new("fresh");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        let default = root.0.join("install").join("data");
        let out = resolve_storage_in(&legacy, &default).unwrap();
        assert_eq!(out.data_dir, default);
        assert!(!out.migrated_from_legacy);
        assert_eq!(out.notice, None);
        assert!(root.0.join("install").join("data").is_dir());
    }

    #[test]
    fn unwritable_default_falls_back_to_legacy_with_notice() {
        let root = TempRoot::new("fallback");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        seed_legacy(&legacy);
        let blocked = root.0.join("blocked");
        write(&blocked, b"file occupying path");
        let default = blocked.join("data");
        let out = resolve_storage_in(&legacy, &default).unwrap();
        assert_eq!(out.data_dir, legacy);
        assert!(out.notice.is_some());
    }

    #[test]
    fn invalid_locator_falls_back_and_reports() {
        let root = TempRoot::new("badlocator");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        seed_legacy(&legacy);
        write(&legacy.join("storage.json"), b"{not json");
        let default = root.0.join("install").join("data");
        let out = resolve_storage_in(&legacy, &default).unwrap();
        assert_eq!(out.data_dir, default);
        assert!(out.notice.unwrap().contains("定位文件无效"));
    }

    #[test]
    fn copy_missing_payload_does_not_overwrite_existing_target_files() {
        let root = TempRoot::new("switch");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        let target = root.0.join("custom-cache");
        seed_legacy(&legacy);
        write(
            &target.join("secrets").join("p_0123456789abcdef.dpapi"),
            b"existing-cipher",
        );
        fs::create_dir_all(&target).unwrap();
        copy_missing_payload(&legacy, &target).unwrap();
        assert_eq!(
            fs::read(target.join("secrets").join("p_0123456789abcdef.dpapi")).unwrap(),
            b"existing-cipher"
        );
        assert!(target.join("config.json").is_file());
        assert!(target.join("ui.json").is_file());
    }

    #[test]
    fn custom_locator_target_is_used_without_touching_default() {
        let root = TempRoot::new("custom");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        let custom = root.0.join("custom-cache");
        let default = root.0.join("install").join("data");
        fs::create_dir_all(&custom).unwrap();
        fs::create_dir_all(&legacy).unwrap();
        write_locator(&legacy, &custom).unwrap();
        let out = resolve_storage_in(&legacy, &default).unwrap();
        assert_eq!(out.data_dir, custom);
        assert!(!default.exists());
    }

    #[test]
    fn switch_moves_locator_to_new_directory_and_copies_current_data() {
        let root = TempRoot::new("switch-real");
        let legacy = root.0.join("roaming").join("WinWebDAV");
        let default = root.0.join("install").join("data");
        let target = root.0.join("custom-cache");
        seed_legacy(&legacy);
        let current = resolve_storage_in(&legacy, &default).unwrap();
        fs::write(default.join("ui.json"), b"updated-ui").unwrap();
        let out = switch_data_dir_in(&current, &target).unwrap();
        assert!(!out.switched_existing);
        assert_eq!(out.resolution.data_dir, target);
        assert_eq!(fs::read(target.join("ui.json")).unwrap(), b"updated-ui");
        assert_eq!(
            fs::read(target.join("config.json")).unwrap(),
            br#"{"schema_version":1,"profiles":[]}"#
        );
        let again = resolve_storage_in(&legacy, &default).unwrap();
        assert_eq!(again.data_dir, target);
        assert!(!again.migrated_from_legacy);
        // 切回已有数据的默认目录：保留目标数据，不覆盖。
        fs::write(default.join("ui.json"), b"existing-default-ui").unwrap();
        let back = switch_data_dir_in(&out.resolution, &default).unwrap();
        assert!(back.switched_existing);
        assert_eq!(back.resolution.data_dir, default);
        assert_eq!(
            fs::read(default.join("ui.json")).unwrap(),
            b"existing-default-ui"
        );
    }
}
