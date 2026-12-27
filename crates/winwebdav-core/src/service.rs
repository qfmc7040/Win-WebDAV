//! 应用服务入口与挂载请求/结果模型：校验、后端调用、托管记录、配置与 DPAPI 编排。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use winwebdav_fs::{DiskDrive, VirtualDiskOptions, VirtualDiskState};

use crate::backend::{MountBackend, WindowsBackend};
use crate::drive::{DriveLetter, NetworkDrive};
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::profile::{is_valid_username, trim_ascii_ws, ConnectionProfile, ProfileInput};
use crate::secret::{PasswordSource, SecretString};
use crate::state::{self, MountRecord, StoredProfile};
use crate::url::normalize_url;
pub(crate) use crate::v2::{
    map_fs_error, new_virtual_disks, to_disk_drive, webclient_capacity, DriveInfo, LedgerEntry,
    MountMode, MountOutcomeV2, MountRequestV2, ShutdownFailure, ShutdownOutcome, UnmountOutcomeV2,
    VirtualDiskBackend,
};
use crate::windows::{dpapi, random_bytes};
use crate::APP_NAME;

/// 一次挂载的完整请求。
///
/// Debug 自动脱敏：Inline 内的 SecretString 只输出占位，绝不包含密码原值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountRequest {
    /// 原始或规范化 URL，服务内部规范化。
    pub url: String,
    /// 目标盘符；None 表示从 Z 到 D 自动选空闲盘符。
    pub drive: Option<DriveLetter>,
    /// 原始用户名，服务内部去首尾 ASCII 空白后校验非空。
    pub username: String,
    /// 密码来源（内存明文或已保存的 DPAPI 密文）。
    pub password: PasswordSource,
    /// 仅 http:// 需要为 true；https 下无效果。
    pub allow_http: bool,
}

/// 成功挂载时附带的非致命警告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountWarning {
    /// 已显式允许的明文 HTTP；提醒凭据与内容可能被窃听。
    InsecureHttp,
}

/// 挂载成功的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOutcome {
    /// 实际使用的盘符。
    pub drive: DriveLetter,
    /// 实际使用的规范化 URL。
    pub url: String,
    /// 成功挂载 http 时含 InsecureHttp；https 时为空。
    pub warnings: Vec<MountWarning>,
}

/// 卸载成功的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountOutcome {
    /// 已被取消映射的盘符。
    pub drive: DriveLetter,
}

/// 应用服务。默认泛型参数与类型别名让 UI 无需书写泛型。
///
/// 同一实例上的操作由内部互斥串行化；WinWebDavService 实现 Send + Sync，
/// 可通过 Arc 交给后台线程调用。所有方法为阻塞调用（文件或网络 I/O）。
pub struct WebDavService<B: MountBackend = WindowsBackend> {
    backend: B,
    data_dir: PathBuf,
    state_lock: Mutex<()>,
    /// v2 虚拟盘后端（仅 WinFsp 模式使用；构造无系统副作用）。
    virtual_disks: Arc<dyn VirtualDiskBackend>,
    /// v2 本实例挂载账本（仅内存）：记录本实例通过 mount_v2 成功建立的映射。
    ledger: Mutex<Vec<LedgerEntry>>,
}

/// UI/CLI 使用的具体类型别名（等于 WebDavService<WindowsBackend>）。
pub type WinWebDavService = WebDavService<WindowsBackend>;

impl WebDavService<WindowsBackend> {
    /// 生产入口：真实 WindowsBackend + 默认数据目录 %APPDATA%\WinWebDAV。
    /// 目录不存在不报错；不自动创建文件。APPDATA 缺失、为空或非 Unicode 时返回 ConfigIo。
    pub fn new() -> CoreResult<Self> {
        let appdata = match std::env::var("APPDATA") {
            Ok(value) if !value.is_empty() => value,
            _ => {
                return Err(CoreError::new(
                    ErrorCode::ConfigIo,
                    "无法定位用户配置目录：环境变量 APPDATA 缺失、为空或不是有效的 Unicode 字符串。",
                ));
            }
        };
        Self::with_data_dir(PathBuf::from(appdata).join(APP_NAME))
    }

    /// 真实后端 + 显式数据目录（测试/工具隔离）；目录可以尚不存在，构造时不创建。
    pub fn with_data_dir(data_dir: impl Into<PathBuf>) -> CoreResult<Self> {
        Self::with_backend(WindowsBackend::new(), data_dir)
    }
}

impl<B: MountBackend> WebDavService<B> {
    /// 显式后端 + 数据目录（mock 单测入口）；不执行 I/O，不创建目录。
    pub fn with_backend(backend: B, data_dir: impl Into<PathBuf>) -> CoreResult<Self> {
        Ok(Self {
            backend,
            data_dir: data_dir.into(),
            state_lock: Mutex::new(()),
            virtual_disks: new_virtual_disks(),
            ledger: Mutex::new(Vec::new()),
        })
    }

    /// 单测注入 fake 虚拟盘后端；生产路径始终使用真实 VirtualDiskManager。
    #[cfg(test)]
    pub(crate) fn with_virtual_disks(
        backend: B,
        virtual_disks: Arc<dyn VirtualDiskBackend>,
        data_dir: impl Into<PathBuf>,
    ) -> CoreResult<Self> {
        Ok(Self {
            backend,
            data_dir: data_dir.into(),
            state_lock: Mutex::new(()),
            virtual_disks,
            ledger: Mutex::new(Vec::new()),
        })
    }

    fn lock_ledger(&self) -> CoreResult<MutexGuard<'_, Vec<LedgerEntry>>> {
        self.ledger.lock().map_err(|_| {
            CoreError::new(
                ErrorCode::Internal,
                "内部挂载账本锁不可用，请重新启动应用后重试。",
            )
        })
    }

    fn forget_ledger_drive(&self, drive: DriveLetter) {
        if let Ok(mut ledger) = self.ledger.lock() {
            ledger.retain(|entry| entry.drive != drive);
        }
    }

    fn lock_state(&self) -> CoreResult<MutexGuard<'_, ()>> {
        self.state_lock.lock().map_err(|_| {
            CoreError::new(
                ErrorCode::Internal,
                "内部状态锁不可用，请重新启动应用后重试。",
            )
        })
    }

    /// 当前已连接网络驱动器，按盘符升序；包含外部映射并正确标注 managed。
    pub fn list_network_drives(&self) -> CoreResult<Vec<NetworkDrive>> {
        let _guard = self.lock_state()?;
        let raw_connections = self.backend.list_connections()?;
        let records = state::load_mounts(&self.data_dir)?;
        let mut drives = Vec::with_capacity(raw_connections.len());
        for connection in raw_connections {
            let drive_text = connection.drive.to_string();
            let managed = records
                .iter()
                .find(|record| record.drive == drive_text)
                .is_some_and(|record| {
                    state::is_canonical_url(&record.remote_name)
                        && self
                            .backend
                            .remote_matches(&record.remote_name, &connection.remote_name)
                });
            drives.push(NetworkDrive {
                drive: connection.drive,
                remote_name: connection.remote_name,
                managed,
            });
        }
        drives.sort_by_key(|drive| drive.drive);
        Ok(drives)
    }

    /// 挂载（校验→后端→托管记录）；阻塞调用，可在线程池/工作线程调用。
    /// v1 冻结方法：只走 WebClient，不写 v2 账本。
    pub fn mount(&self, request: &MountRequest) -> CoreResult<MountOutcome> {
        let _guard = self.lock_state()?;
        self.mount_webclient_locked(request)
    }

    /// v1 WebClient 挂载实现；调用者必须已持有 state_lock，且不触碰虚拟盘后端或 v2 账本。
    fn mount_webclient_locked(&self, request: &MountRequest) -> CoreResult<MountOutcome> {
        // 1. URL 规范化与校验。
        let url = normalize_url(&request.url)?;
        let is_http = url.starts_with("http://");

        // 2. HTTP 门禁：未显式允许时绝不调用后端。
        if is_http && !request.allow_http {
            return Err(CoreError::new(
                ErrorCode::InsecureHttpNotAllowed,
                "明文 HTTP 未获允许：默认仅接受 HTTPS；http:// 可能泄露用户名、密码与数据，且可能被系统策略阻止。如确需使用，请显式允许并确认网络可信。",
            ));
        }

        // 3. 凭据校验与解析。
        let username = trim_ascii_ws(&request.username);
        if !is_valid_username(username) {
            return Err(invalid_credentials_error());
        }
        let password: SecretString = match &request.password {
            PasswordSource::Inline(secret) => {
                if secret.expose_secret().contains('\0') {
                    return Err(invalid_credentials_error());
                }
                secret.clone()
            }
            PasswordSource::Saved { profile_id } => {
                resolve_saved_password(&self.data_dir, profile_id, &url, username)?
            }
        };

        // 4. 盘符决策：自动模式按 Z→D 降序选第一个未被任何逻辑驱动器占用的候选。
        let occupied: HashSet<DriveLetter> = self.backend.occupied_drives()?.into_iter().collect();
        let drive = match request.drive {
            Some(requested) => {
                if occupied.contains(&requested) {
                    return Err(CoreError::new(
                        ErrorCode::DriveInUse,
                        format!(
                            "盘符 {requested} 已被占用：请选择未被本地磁盘、光驱或其他映射占用的盘符后重试。"
                        ),
                    ));
                }
                requested
            }
            None => DriveLetter::candidates_descending()
                .find(|candidate| !occupied.contains(candidate))
                .ok_or_else(|| {
                    CoreError::new(
                        ErrorCode::NoFreeDriveLetter,
                        "没有空闲盘符可用：D: 到 Z: 均已被占用；请先断开不再需要的映射或指定其他可用盘符。",
                    )
                })?,
        };

        // 5. 调用系统后端；失败直接映射返回，绝不写托管记录。
        self.backend.connect(drive, &url, username, &password)?;

        // 5b. 在资源管理器“网络位置”发布指向该映射盘符的快捷入口；失败则取消刚建立的映射。
        if let Err(error) = self.backend.publish_network_location(drive) {
            let _ = self.backend.disconnect(drive);
            return Err(error);
        }

        // 6. 成功建立映射后原子写托管记录；写入失败必须尽力回滚（入口与盘符映射），不能报告成功。
        let record_result = (|| -> CoreResult<()> {
            let mut records = state::load_mounts(&self.data_dir)?;
            let drive_text = drive.to_string();
            let new_record = MountRecord {
                drive: drive_text.clone(),
                remote_name: url.clone(),
            };
            if let Some(existing) = records.iter_mut().find(|record| record.drive == drive_text) {
                *existing = new_record;
            } else {
                records.push(new_record);
            }
            state::save_mounts(&self.data_dir, &records)
        })();
        if let Err(error) = record_result {
            let _ = self.backend.remove_network_location(drive);
            return match self.backend.disconnect(drive) {
                Ok(()) => Err(error),
                Err(_rollback_error) => Err(CoreError {
                    code: error.code,
                    message: format!(
                        "{}；自动回滚断开盘符 {drive} 也失败，该盘符可能仍处于映射状态，请检查资源管理器并手动处理。",
                        error.message.trim_end_matches('。')
                    ),
                    win32_code: error.win32_code,
                }),
            };
        }

        let warnings = if is_http {
            vec![MountWarning::InsecureHttp]
        } else {
            Vec::new()
        };
        Ok(MountOutcome {
            drive,
            url,
            warnings,
        })
    }

    /// 仅卸载本应用托管且远程匹配的映射（v1 冻结方法：只走 WebClient，不查询虚拟盘后端）。
    pub fn unmount(&self, drive: DriveLetter) -> CoreResult<UnmountOutcome> {
        let _guard = self.lock_state()?;
        let outcome = self.unmount_webclient_locked(drive, false)?;
        self.forget_ledger_drive(drive);
        Ok(outcome)
    }

    /// v1 WebClient 卸载实现；调用者必须已持有 state_lock。
    /// protect_foreign_local=true（v2 使用）时，若盘符不是网络连接但被本地卷/其他进程虚拟盘占用，返回 NotManaged 而非清理。
    fn unmount_webclient_locked(
        &self,
        drive: DriveLetter,
        protect_foreign_local: bool,
    ) -> CoreResult<UnmountOutcome> {
        let drive_text = drive.to_string();
        let current = match self.backend.query_connection(drive)? {
            Some(current) => current,
            None => {
                if protect_foreign_local && self.backend.occupied_drives()?.contains(&drive) {
                    return Err(foreign_local_volume_error(drive));
                }
                // 无连接：尽力清理该盘符可能残留的网络位置入口与失效记录；损坏或失败不影响返回 NotConnected。
                let _ = self.backend.remove_network_location(drive);
                if let Ok(mut stale_records) = state::load_mounts(&self.data_dir) {
                    let before = stale_records.len();
                    stale_records.retain(|record| record.drive != drive_text);
                    if stale_records.len() != before {
                        let _ = state::save_mounts(&self.data_dir, &stale_records);
                    }
                }
                return Err(not_connected_error(drive));
            }
        };

        let mut records = state::load_mounts(&self.data_dir)?;
        let Some(index) = records.iter().position(|record| record.drive == drive_text) else {
            return Err(not_managed_error(drive));
        };
        let recorded_url = records[index].remote_name.clone();
        if !state::is_canonical_url(&recorded_url)
            || !self.backend.remote_matches(&recorded_url, &current)
        {
            return Err(not_managed_error(drive));
        }

        // 归属确认后才允许移除本应用的网络位置入口并断开；入口移除失败则不改变映射，
        // 断开失败时尽力恢复入口并保留记录以便重试。
        self.backend.remove_network_location(drive)?;
        if let Err(error) = self.backend.disconnect(drive) {
            let _ = self.backend.publish_network_location(drive);
            return Err(error);
        }

        // 已成功断开：写回移除记录；写回失败时记录可能残留，但不得把成功断开说成失败。
        records.remove(index);
        let _ = state::save_mounts(&self.data_dir, &records);
        Ok(UnmountOutcome { drive })
    }

    /// 列出配置（按 name、id 升序）。
    pub fn list_profiles(&self) -> CoreResult<Vec<ConnectionProfile>> {
        let _guard = self.lock_state()?;
        let stored_profiles = state::load_config(&self.data_dir)?;
        let mut profiles = Vec::with_capacity(stored_profiles.len());
        for stored in &stored_profiles {
            profiles.push(state::to_connection_profile(&self.data_dir, stored)?);
        }
        profiles.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(profiles)
    }

    /// 读取单个配置；不存在返回 PROFILE_NOT_FOUND。
    pub fn get_profile(&self, profile_id: &str) -> CoreResult<ConnectionProfile> {
        let _guard = self.lock_state()?;
        let stored_profiles = state::load_config(&self.data_dir)?;
        let stored = stored_profiles
            .iter()
            .find(|profile| profile.id.as_str() == profile_id)
            .ok_or_else(profile_not_found_error)?;
        state::to_connection_profile(&self.data_dir, stored)
    }

    /// 新建或更新非敏感配置，返回最终保存值（含 has_saved_password）。
    pub fn save_profile(&self, input: &ProfileInput) -> CoreResult<ConnectionProfile> {
        let _guard = self.lock_state()?;
        let mut stored_profiles = state::load_config(&self.data_dir)?;

        let name = trim_ascii_ws(&input.name).to_owned();
        if name.is_empty() || name.chars().count() > 128 {
            return Err(invalid_profile_error());
        }
        let url = normalize_url(&input.url)?;
        let username = trim_ascii_ws(&input.username).to_owned();
        if !is_valid_username(&username) {
            return Err(invalid_credentials_error());
        }

        match &input.id {
            None => {
                let id = generate_unique_profile_id(&self.data_dir, &stored_profiles)?;
                stored_profiles.push(state::new_stored_profile(
                    id,
                    name,
                    url,
                    input.drive,
                    username,
                ));
                state::save_config(&self.data_dir, &stored_profiles)?;
                let index = stored_profiles.len() - 1;
                state::to_connection_profile(&self.data_dir, &stored_profiles[index])
            }
            Some(existing_id) => {
                let index = stored_profiles
                    .iter()
                    .position(|profile| profile.id.as_str() == existing_id.as_str())
                    .ok_or_else(profile_not_found_error)?;
                let identity_changed = stored_profiles[index].url != url
                    || stored_profiles[index].username != username;
                if identity_changed {
                    // URL 或用户名变化：先删除旧密文；删除失败则整体失败且不写回新配置。
                    state::remove_ciphertext(&self.data_dir, &stored_profiles[index].id)?;
                }
                stored_profiles[index] = state::new_stored_profile(
                    stored_profiles[index].id.clone(),
                    name,
                    url,
                    input.drive,
                    username,
                );
                state::save_config(&self.data_dir, &stored_profiles)?;
                state::to_connection_profile(&self.data_dir, &stored_profiles[index])
            }
        }
    }

    /// 删除配置及其已保存密文；配置不存在返回 PROFILE_NOT_FOUND。
    pub fn delete_profile(&self, profile_id: &str) -> CoreResult<()> {
        let _guard = self.lock_state()?;
        let mut stored_profiles = state::load_config(&self.data_dir)?;
        let index = stored_profiles
            .iter()
            .position(|profile| profile.id.as_str() == profile_id)
            .ok_or_else(profile_not_found_error)?;
        let id = stored_profiles[index].id.clone();
        // 先删密文（失败则配置保持不变），再写回移除条目后的配置。
        state::remove_ciphertext(&self.data_dir, &id)?;
        stored_profiles.remove(index);
        state::save_config(&self.data_dir, &stored_profiles)
    }

    /// 用当前用户 DPAPI 加密并原子保存密码；覆盖旧密文；profile 必须存在。
    pub fn store_password(&self, profile_id: &str, password: &SecretString) -> CoreResult<()> {
        let _guard = self.lock_state()?;
        let stored_profiles = state::load_config(&self.data_dir)?;
        let stored = stored_profiles
            .iter()
            .find(|profile| profile.id.as_str() == profile_id)
            .ok_or_else(profile_not_found_error)?;
        let blob = dpapi::protect(password.expose_secret())?;
        state::write_ciphertext(&self.data_dir, &stored.id, &blob)
    }

    /// 删除已保存密文（幂等：没有密文也成功）；profile 必须存在。
    pub fn forget_password(&self, profile_id: &str) -> CoreResult<()> {
        let _guard = self.lock_state()?;
        let stored_profiles = state::load_config(&self.data_dir)?;
        let stored = stored_profiles
            .iter()
            .find(|profile| profile.id.as_str() == profile_id)
            .ok_or_else(profile_not_found_error)?;
        state::remove_ciphertext(&self.data_dir, &stored.id)
    }
}

impl<B: MountBackend> WebDavService<B> {
    /// v2 统一挂载：只使用 request.mode 指定的一种后端；失败绝不回退另一模式。
    ///
    /// 顺序冻结（ADR-0003 §7.3）：URL 规范化 → HTTP 门禁 → 用户名/密码校验（Saved 经 DPAPI）→ 模式分派。
    /// WinFsp 模式不调用 WindowsBackend 的占用/连接/快捷方式接口，不读写 mounts.json。
    pub fn mount_v2(&self, request: &MountRequestV2) -> CoreResult<MountOutcomeV2> {
        let _guard = self.lock_state()?;

        // 1. URL 规范化与校验（v1 相同错误码）。
        let url = normalize_url(&request.url)?;
        let is_http = url.starts_with("http://");

        // 2. HTTP 门禁：未显式允许时绝不调用任何后端/不探测 WinFsp。
        if is_http && !request.allow_http {
            return Err(CoreError::new(
                ErrorCode::InsecureHttpNotAllowed,
                "明文 HTTP 未获允许：默认仅接受 HTTPS；http:// 可能泄露用户名、密码与数据，且可能被系统策略阻止。如确需使用，请显式允许并确认网络可信。",
            ));
        }

        // 3. 凭据校验与解析：Saved 只在此处按 v1 规则 DPAPI 解密。
        let username = trim_ascii_ws(&request.username);
        if !is_valid_username(username) {
            return Err(invalid_credentials_error());
        }
        let password: SecretString = match &request.password {
            PasswordSource::Inline(secret) => {
                if secret.expose_secret().contains('\0') {
                    return Err(invalid_credentials_error());
                }
                secret.clone()
            }
            PasswordSource::Saved { profile_id } => {
                resolve_saved_password(&self.data_dir, profile_id, &url, username)?
            }
        };

        // 4. 严格按请求模式分派，不探测另一后端、不互相回退。
        match request.mode {
            MountMode::WinFsp => {
                let options = VirtualDiskOptions {
                    url: url.clone(),
                    username: username.to_owned(),
                    drive: match request.drive {
                        Some(drive) => Some(to_disk_drive(drive)?),
                        None => None,
                    },
                    allow_http: request.allow_http,
                };
                let info = self
                    .virtual_disks
                    .mount(&options, password.expose_secret())
                    .map_err(map_fs_error)?;
                let drive = fs_drive_to_core(info.drive)?;
                {
                    let mut ledger = self.lock_ledger()?;
                    ledger.retain(|entry| entry.drive != drive);
                    ledger.push(LedgerEntry {
                        drive,
                        url: info.url.clone(),
                        mode: MountMode::WinFsp,
                    });
                }
                let warnings = if is_http {
                    vec![MountWarning::InsecureHttp]
                } else {
                    Vec::new()
                };
                Ok(MountOutcomeV2 {
                    drive,
                    url: info.url,
                    mode: MountMode::WinFsp,
                    warnings,
                    capacity: info.capacity,
                })
            }
            MountMode::WebClient => {
                // 复用 v1 WebClient 的占用检测→connect→网络位置→mounts.json 全流程与错误映射。
                // 密码已按 v1 规则解析；以内联副本交给内部实现，不二次 DPAPI 解密、不触碰 fs。
                let inner = MountRequest {
                    url: request.url.clone(),
                    drive: request.drive,
                    username: request.username.clone(),
                    password: PasswordSource::Inline(password.clone()),
                    allow_http: request.allow_http,
                };
                let outcome = self.mount_webclient_locked(&inner)?;
                {
                    let mut ledger = self.lock_ledger()?;
                    ledger.retain(|entry| entry.drive != outcome.drive);
                    ledger.push(LedgerEntry {
                        drive: outcome.drive,
                        url: outcome.url.clone(),
                        mode: MountMode::WebClient,
                    });
                }
                Ok(MountOutcomeV2 {
                    drive: outcome.drive,
                    url: outcome.url,
                    mode: MountMode::WebClient,
                    warnings: outcome.warnings,
                    capacity: webclient_capacity(),
                })
            }
        }
    }

    /// v2 统一卸载：本进程自有 WinFsp 虚拟盘（含 Failed 回收）优先；否则走 WebClient 归属校验。
    /// 对非本实例的非 WNet 本地卷（如其他进程的虚拟盘）绝不调用停止/断开，返回 NOT_MANAGED。
    pub fn unmount_v2(&self, drive: DriveLetter) -> CoreResult<UnmountOutcomeV2> {
        let _guard = self.lock_state()?;
        let disk = to_disk_drive(drive)?;
        if self.virtual_disks.status(disk).is_some() {
            self.virtual_disks.unmount(disk).map_err(map_fs_error)?;
            self.forget_ledger_drive(drive);
            return Ok(UnmountOutcomeV2 {
                drive,
                mode: MountMode::WinFsp,
            });
        }
        let outcome = self.unmount_webclient_locked(drive, true)?;
        self.forget_ledger_drive(drive);
        Ok(UnmountOutcomeV2 {
            drive: outcome.drive,
            mode: MountMode::WebClient,
        })
    }

    /// v2 统一只读列表：本实例存活的 WinFsp 虚拟盘 + 当前 Windows 网络驱动器（含外部）。
    /// 对自有 WinFsp 盘尽力刷新容量（失败保留旧快照）；绝不将任意本地固定盘列为自有项。
    pub fn list_drives(&self) -> CoreResult<Vec<DriveInfo>> {
        let _guard = self.lock_state()?;
        let mut merged: BTreeMap<DriveLetter, DriveInfo> = BTreeMap::new();
        for info in self.virtual_disks.list() {
            if !matches!(info.state, VirtualDiskState::Mounted) {
                continue;
            }
            let drive = fs_drive_to_core(info.drive)?;
            let capacity = match self.virtual_disks.refresh_capacity(info.drive) {
                Ok(fresh) => fresh,
                Err(_) => info.capacity,
            };
            merged.insert(
                drive,
                DriveInfo {
                    drive,
                    remote_name: info.url,
                    managed: true,
                    mode: MountMode::WinFsp,
                    capacity,
                },
            );
        }
        let raw_connections = self.backend.list_connections()?;
        let records = state::load_mounts(&self.data_dir)?;
        for connection in raw_connections {
            let drive_text = connection.drive.to_string();
            let managed = records
                .iter()
                .find(|record| record.drive == drive_text)
                .is_some_and(|record| {
                    state::is_canonical_url(&record.remote_name)
                        && self
                            .backend
                            .remote_matches(&record.remote_name, &connection.remote_name)
                });
            merged.entry(connection.drive).or_insert(DriveInfo {
                drive: connection.drive,
                remote_name: connection.remote_name,
                managed,
                mode: MountMode::WebClient,
                capacity: webclient_capacity(),
            });
        }
        Ok(merged.into_values().collect())
    }

    /// 安全退出：卸载本实例拥有的全部挂载（WinFsp 自有虚拟盘 + 本实例 ledger 的 WebClient 映射）。
    /// 单项失败不短路，全部尝试并逐项返回；非本实例的旧/外部映射不处理；不读写 ui.json。
    pub fn shutdown(&self) -> CoreResult<ShutdownOutcome> {
        let _guard = self.lock_state()?;
        let mut outcome = ShutdownOutcome::default();

        // WinFsp：核验后端表（Mounted + Failed/清理失败待重试）与本实例 ledger 的并集。
        // 任何一方缺失都不能当作已经安全释放：正常修复后的管理器会在卸载失败时保留后端条目，
        // 而本处额外的 ledger 核验可防止旧行为/后端异常丢失所有权时被误判 clean 并清空 auto_remount。
        let mut fs_targets: Vec<(DiskDrive, crate::drive::DriveLetter)> = Vec::new();
        for info in self.virtual_disks.list() {
            let drive = fs_drive_to_core(info.drive)?;
            if !fs_targets.iter().any(|(disk, _)| *disk == info.drive) {
                fs_targets.push((info.drive, drive));
            }
        }
        {
            let ledger = self.lock_ledger()?;
            for entry in ledger
                .iter()
                .filter(|entry| entry.mode == MountMode::WinFsp)
            {
                let disk = to_disk_drive(entry.drive)?;
                if fs_targets.iter().any(|(existing, _)| *existing == disk) {
                    continue;
                }
                if self.virtual_disks.status(disk).is_none() {
                    outcome.failed.push(ShutdownFailure {
                        drive: entry.drive,
                        mode: MountMode::WinFsp,
                        error: CoreError::new(
                            ErrorCode::UnmountFailed,
                            format!(
                                "盘符 {} 仍在本实例 WinFsp 账本中，但虚拟盘后端已无所有权记录，无法确认已安全卸载；已保留记录供重试/核验。",
                                entry.drive
                            ),
                        ),
                    });
                    continue;
                }
                // 状态可查但 list 暂未返回：仍按自有盘尝试卸载，成功才清账。
                fs_targets.push((disk, entry.drive));
            }
        }
        for (disk, drive) in fs_targets {
            match self.virtual_disks.unmount(disk) {
                Ok(_) => {
                    self.forget_ledger_drive(drive);
                    outcome.unmounted.push(UnmountOutcomeV2 {
                        drive,
                        mode: MountMode::WinFsp,
                    });
                }
                Err(error) => outcome.failed.push(ShutdownFailure {
                    drive,
                    mode: MountMode::WinFsp,
                    error: map_fs_error(error),
                }),
            }
        }

        // WebClient：仅本实例 ledger 中的条目；重新核对 mounts.json 归属，绝不碰外部/旧映射。
        let web_entries: Vec<LedgerEntry> = {
            let ledger = self.lock_ledger()?;
            ledger
                .iter()
                .filter(|entry| entry.mode == MountMode::WebClient)
                .cloned()
                .collect()
        };
        for entry in web_entries {
            let drive = entry.drive;
            let mut forget = false;
            match self.backend.query_connection(drive) {
                Err(error) => outcome.failed.push(ShutdownFailure {
                    drive,
                    mode: MountMode::WebClient,
                    error,
                }),
                Ok(None) => {
                    // 映射已不存在（被卸载/外部接管为非网络卷）：安静移出本实例 ledger。
                    forget = true;
                }
                Ok(Some(current)) => match state::load_mounts(&self.data_dir) {
                    Err(error) => outcome.failed.push(ShutdownFailure {
                        drive,
                        mode: MountMode::WebClient,
                        error,
                    }),
                    Ok(mut records) => {
                        let Some(index) = records
                            .iter()
                            .position(|record| record.drive == drive.to_string())
                        else {
                            if let Ok(mut ledger) = self.ledger.lock() {
                                ledger.retain(|item| item.drive != drive);
                            }
                            continue;
                        };
                        let recorded_url = records[index].remote_name.clone();
                        if !state::is_canonical_url(&recorded_url)
                            || !self.backend.remote_matches(&recorded_url, &current)
                        {
                            // 外部接管/记录被改：不 disconnect、不改外部，安静移出 ledger，不宣称已卸载。
                            forget = true;
                        } else {
                            let mut failure: Option<CoreError> = None;
                            if let Err(error) = self.backend.remove_network_location(drive) {
                                failure = Some(error);
                            } else if let Err(error) = self.backend.disconnect(drive) {
                                let _ = self.backend.publish_network_location(drive);
                                failure = Some(error);
                            }
                            match failure {
                                Some(error) => outcome.failed.push(ShutdownFailure {
                                    drive,
                                    mode: MountMode::WebClient,
                                    error,
                                }),
                                None => {
                                    records.remove(index);
                                    let _ = state::save_mounts(&self.data_dir, &records);
                                    outcome.unmounted.push(UnmountOutcomeV2 {
                                        drive,
                                        mode: MountMode::WebClient,
                                    });
                                    forget = true;
                                }
                            }
                        }
                    }
                },
            }
            if forget {
                if let Ok(mut ledger) = self.ledger.lock() {
                    ledger.retain(|item| item.drive != drive);
                }
            }
        }
        Ok(outcome)
    }
}

fn fs_drive_to_core(drive: DiskDrive) -> CoreResult<DriveLetter> {
    DriveLetter::parse(&drive.to_string()).map_err(|_| {
        CoreError::new(
            ErrorCode::Internal,
            format!("虚拟盘引擎返回了无效盘符 {drive}。"),
        )
    })
}

fn foreign_local_volume_error(drive: DriveLetter) -> CoreError {
    CoreError::new(
        ErrorCode::NotManaged,
        format!(
            "拒绝卸载盘符 {drive}：它未被本进程托管，可能由其他进程/程序的应用内虚拟盘（WinFsp）或其他本地卷占用。应用内虚拟盘由运行挂载的进程托管；请在托管窗口按 Ctrl+C 或在该程序中安全退出/断开，本进程不会停止或触碰该卷。"
        ),
    )
}

fn resolve_saved_password(
    data_dir: &Path,
    profile_id: &str,
    normalized_url: &str,
    username: &str,
) -> CoreResult<SecretString> {
    let stored_profiles = state::load_config(data_dir)?;
    let stored = stored_profiles
        .iter()
        .find(|profile| profile.id.as_str() == profile_id)
        .ok_or_else(profile_not_found_error)?;
    if stored.url.as_str() != normalized_url || stored.username.as_str() != username {
        return Err(saved_password_unavailable_error());
    }
    let blob = match state::read_ciphertext(data_dir, &stored.id)? {
        Some(blob) => blob,
        None => return Err(saved_password_unavailable_error()),
    };
    dpapi::unprotect(&blob)
}

fn profile_not_found_error() -> CoreError {
    CoreError::new(
        ErrorCode::ProfileNotFound,
        "未找到指定的连接配置（可能已被删除）；请刷新配置列表后重试。",
    )
}

fn invalid_profile_error() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidProfile,
        "配置名称无效：去除首尾空白后不能为空，且长度不能超过 128 个字符。",
    )
}

fn invalid_credentials_error() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidCredentials,
        "凭据格式无效：用户名去除首尾空白后不能为空且不能包含控制字符；密码可以为空，但不能包含 NUL 字符。",
    )
}

fn saved_password_unavailable_error() -> CoreError {
    CoreError::new(
        ErrorCode::SavedPasswordUnavailable,
        "没有可用的已保存密码：该配置尚未保存密码，或其地址/用户名已与请求不一致；请重新输入密码并选择记住密码，或核对地址与用户名。",
    )
}

fn not_managed_error(drive: DriveLetter) -> CoreError {
    CoreError::new(
        ErrorCode::NotManaged,
        format!(
            "拒绝卸载盘符 {drive}：它不是 WinWebDAV 建立且仍与托管记录匹配的映射；外部映射只读，本应用不会断开或重连它。"
        ),
    )
}

fn not_connected_error(drive: DriveLetter) -> CoreError {
    CoreError::new(
        ErrorCode::NotConnected,
        format!("盘符 {drive} 当前不是已连接的网络驱动器，无需卸载。"),
    )
}

fn generate_profile_id() -> CoreResult<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = random_bytes(8)?;
    let mut id = String::with_capacity(18);
    id.push_str("p_");
    for byte in bytes {
        id.push(HEX[(byte >> 4) as usize] as char);
        id.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok(id)
}

fn generate_unique_profile_id(data_dir: &Path, profiles: &[StoredProfile]) -> CoreResult<String> {
    for _ in 0..64 {
        let id = generate_profile_id()?;
        if profiles.iter().any(|profile| profile.id == id) {
            continue;
        }
        // 新配置不继承任何密文：若系统中存在同名的孤儿密文文件，也重新生成 id。
        if state::has_saved_password(data_dir, &id) {
            continue;
        }
        return Ok(id);
    }
    Err(CoreError::new(
        ErrorCode::Internal,
        "无法生成唯一的配置标识，请稍后重试。",
    ))
}
