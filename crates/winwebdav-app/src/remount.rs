//! 5C 自动重挂界面策略：资格判定、显式模式挂载、失败摘要、记录维护与 GUI 实例挂载账本。
//!
//! v2（t7）：已保存配置按各自记录的 mode 调用 core mount_v2 + PasswordSource::Saved 实际尝试；
//! WinFsp 与 WebClient 走同一显式模式入口，失败只非阻塞报告并保留记录，绝不改用另一模式重试。
//! 资格判定、记录维护与 UI 结果类型保持不变。

use std::fmt;

use winwebdav_core::{
    normalize_url, ConnectionProfile, CoreResult, DriveInfo, DriveLetter, DrivePreference,
    ErrorCode, MountOutcomeV2, MountRequestV2, PasswordSource, WinWebDavService,
};

use crate::jobs::{self, ConnectSuccess, PersistOutcome};
use crate::settings::{is_valid_profile_id, AutoRemountEntry, MountModeSetting, UiSettings};

/// 不自动挂载并从 auto_remount 移除的原因（ADR §9.6 第 2 步）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
    /// get_profile 返回 PROFILE_NOT_FOUND。
    ProfileMissing,
    /// has_saved_password == false：绝不使用空密码/未记住的密码。
    NoSavedPassword,
    /// 规范化 URL 为明文 http://：每次必须手动确认风险，不推定长期同意。
    PlainHttp,
    /// normalize_url 失败或规范化结果不是 HTTPS。
    NonHttps,
}

impl RemovalReason {
    /// 面向用户的当前语言原因摘要（不含 URL/账号/密码）。
    pub fn description(self) -> &'static str {
        crate::i18n::t(match self {
            Self::ProfileMissing => "remount.reason.profile_missing",
            Self::NoSavedPassword => "remount.reason.no_saved_password",
            Self::PlainHttp => "remount.reason.plain_http",
            Self::NonHttps => "remount.reason.non_https",
        })
    }
}

/// 自动重挂失败分类：失败只非阻塞呈现并保留记录；不切换模式、不自动重试。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemountFailure {
    /// 读取配置失败（PROFILE_NOT_FOUND 已在更早分支处理并移除）。
    ProfileLookup(ErrorCode),
    /// 按记录模式调用 mount_v2 失败；仅携带稳定错误码，不携带可能含 URL 的原始消息。
    Mount(ErrorCode),
}

impl RemountFailure {
    /// 稳定的当前语言原因摘要（不含配置 URL、用户名、密码或 DPAPI 数据）。
    pub fn summary(self) -> String {
        let (key, code) = match self {
            Self::ProfileLookup(code) => ("remount.failure.profile_lookup", code),
            Self::Mount(code) => ("remount.failure.mount", code),
        };
        crate::i18n::tf(key, &[("detail", &error_code_summary(code))])
    }
}

/// Win32/核心错误码的当前语言摘要（仅基于冻结的 ErrorCode）。
pub fn error_code_summary(code: ErrorCode) -> String {
    let key = match code {
        ErrorCode::InvalidUrl => "core.error.invalid_url",
        ErrorCode::UnsupportedScheme => "core.error.unsupported_scheme",
        ErrorCode::InsecureHttpNotAllowed => "core.error.insecure_http_not_allowed",
        ErrorCode::InvalidDriveLetter => "core.error.invalid_drive_letter",
        ErrorCode::InvalidCredentials => "core.error.invalid_credentials",
        ErrorCode::InvalidProfile => "core.error.invalid_profile",
        ErrorCode::ProfileNotFound => "core.error.profile_not_found",
        ErrorCode::SavedPasswordUnavailable => "core.error.saved_password_unavailable",
        ErrorCode::CredentialProtectionFailed => "core.error.credential_protection_failed",
        ErrorCode::DriveInUse => "core.error.drive_in_use",
        ErrorCode::NoFreeDriveLetter => "core.error.no_free_drive_letter",
        ErrorCode::WebClientUnavailable => "core.error.webclient_unavailable",
        ErrorCode::AuthenticationFailed => "core.error.authentication_failed",
        ErrorCode::NetworkError => "core.error.network_error",
        ErrorCode::MountFailed => "core.error.mount_failed",
        ErrorCode::NotManaged => "core.error.not_managed",
        ErrorCode::NotConnected => "core.error.not_connected",
        ErrorCode::UnmountFailed => "core.error.unmount_failed",
        ErrorCode::ConfigCorrupt => "core.error.config_corrupt",
        ErrorCode::ConfigIo => "core.error.config_io",
        ErrorCode::Internal => "core.error.internal",
        ErrorCode::WinFspUnavailable => "core.error.winfs_unavailable",
    };
    crate::i18n::tf(
        "remount.error_code",
        &[("summary", crate::i18n::t(key)), ("code", code.as_str())],
    )
}

/// 单个 auto_remount 条目的自动阶段结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoRemountOutcome {
    /// 已按记录的模式成功挂载（WinFsp 或 WebClient，均为实际结果）。
    Success {
        profile_id: String,
        name: String,
        drive: DriveLetter,
        mode: MountModeSetting,
    },
    /// 不满足自动重挂资格：已从记录移除（是否已落盘由 UI 线程处理并如实提示）。
    Removed {
        profile_id: String,
        name: Option<String>,
        reason: RemovalReason,
    },
    /// 尝试失败：记录保留，本次启动不再重试，不自动切换模式。
    Failed {
        profile_id: String,
        name: Option<String>,
        mode: MountModeSetting,
        failure: RemountFailure,
    },
}

/// 后台自动阶段报告：由工作线程返回，UI 线程统一更新列表、账本、ui.json 与提示。
#[derive(Debug)]
pub struct AutoRemountReport {
    pub outcomes: Vec<AutoRemountOutcome>,
    pub drives: CoreResult<Vec<DriveInfo>>,
    pub profiles: CoreResult<Vec<ConnectionProfile>>,
}

impl AutoRemountReport {
    /// 需要从 auto_remount 移除的 profile_id（保持报告顺序）。
    pub fn removal_ids(&self) -> Vec<String> {
        self.outcomes
            .iter()
            .filter_map(|outcome| match outcome {
                AutoRemountOutcome::Removed { profile_id, .. } => Some(profile_id.clone()),
                _ => None,
            })
            .collect()
    }

    /// 成功挂载的账本项（drive / profile_id / 实际模式）。
    pub fn successful_links(&self) -> Vec<MountLink> {
        self.outcomes
            .iter()
            .filter_map(|outcome| match outcome {
                AutoRemountOutcome::Success {
                    profile_id,
                    drive,
                    mode,
                    ..
                } => Some(MountLink {
                    drive: *drive,
                    profile_id: Some(profile_id.clone()),
                    mode: *mode,
                }),
                _ => None,
            })
            .collect()
    }
}

/// 判断已读取配置是否具备自动重挂资格。
///
/// Ok(规范化后的 HTTPS URL) 表示具备资格；Err 表示必须移除记录、绝不调用挂载。
pub fn classify_profile(profile: &ConnectionProfile) -> Result<String, RemovalReason> {
    if !profile.has_saved_password {
        return Err(RemovalReason::NoSavedPassword);
    }
    match normalize_url(&profile.url) {
        Ok(url) if url.starts_with("https://") => Ok(url),
        Ok(url) if url.starts_with("http://") => Err(RemovalReason::PlainHttp),
        Ok(_) | Err(_) => Err(RemovalReason::NonHttps),
    }
}

/// 由已保存配置与记录的模式构造 v2 自动重挂请求：只使用 PasswordSource::Saved、allow_http 恒为 false，
/// mode 完全取 auto_remount 记录（不受当前默认模式影响，也不提供回退）。
pub fn build_remount_request(
    profile: &ConnectionProfile,
    profile_id: &str,
    mode: MountModeSetting,
) -> MountRequestV2 {
    MountRequestV2 {
        url: profile.url.clone(),
        drive: match profile.drive {
            DrivePreference::Auto => None,
            DrivePreference::Fixed(letter) => Some(letter),
        },
        username: profile.username.clone(),
        password: PasswordSource::Saved {
            profile_id: profile_id.to_owned(),
        },
        allow_http: false,
        mode: jobs::core_mount_mode(mode),
    }
}

/// 自动重挂 worker 与核心之间的窄接口，便于离线单测验证顺序、资格与模式不串线。
/// 唯一挂载入口是 core v2 mount_v2：严格使用请求中记录的 mode，无自动回退。
pub trait RemountCore {
    fn get_profile(&self, profile_id: &str) -> CoreResult<ConnectionProfile>;
    fn mount_v2(&self, request: &MountRequestV2) -> CoreResult<MountOutcomeV2>;
    fn list_drives(&self) -> CoreResult<Vec<DriveInfo>>;
    fn list_profiles(&self) -> CoreResult<Vec<ConnectionProfile>>;
}

impl RemountCore for WinWebDavService {
    fn get_profile(&self, profile_id: &str) -> CoreResult<ConnectionProfile> {
        WinWebDavService::get_profile(self, profile_id)
    }

    fn mount_v2(&self, request: &MountRequestV2) -> CoreResult<MountOutcomeV2> {
        WinWebDavService::mount_v2(self, request)
    }

    fn list_drives(&self) -> CoreResult<Vec<DriveInfo>> {
        WinWebDavService::list_drives(self)
    }

    fn list_profiles(&self) -> CoreResult<Vec<ConnectionProfile>> {
        WinWebDavService::list_profiles(self)
    }
}

/// 后台自动阶段（在工作线程调用；绝不直接触碰 HWND/ui.json）。
///
/// 严格按 entries 顺序逐项处理：get_profile → 资格分类 → 按记录 mode 调用核心 v2 mount_v2。
/// WinFsp 与 WebClient 共用同一调用入口；请求 mode 完全来自 entry.mode，响应 actual mode 应一致。
pub fn run_auto_remount_phase<C: RemountCore + ?Sized>(
    service: &C,
    entries: &[AutoRemountEntry],
) -> AutoRemountReport {
    let mut outcomes = Vec::with_capacity(entries.len());
    for entry in entries {
        let profile_id = entry.profile_id.clone();
        match service.get_profile(&profile_id) {
            Err(error) if error.code == ErrorCode::ProfileNotFound => {
                outcomes.push(AutoRemountOutcome::Removed {
                    profile_id,
                    name: None,
                    reason: RemovalReason::ProfileMissing,
                });
            }
            Err(error) => {
                outcomes.push(AutoRemountOutcome::Failed {
                    profile_id,
                    name: None,
                    mode: entry.mode,
                    failure: RemountFailure::ProfileLookup(error.code),
                });
            }
            Ok(profile) => match classify_profile(&profile) {
                Err(reason) => {
                    outcomes.push(AutoRemountOutcome::Removed {
                        profile_id,
                        name: Some(profile.name),
                        reason,
                    });
                }
                Ok(_) => {
                    // 唯一挂载入口：严格按记录的模式调用 mount_v2（Saved 密码由核心 DPAPI 解密）。
                    // WinFsp 失败（含 WINFS_UNAVAILABLE）与 WebClient 失败均只报告并保留记录，绝不换模式重试。
                    let request = build_remount_request(&profile, &profile_id, entry.mode);
                    match service.mount_v2(&request) {
                        Ok(outcome) => outcomes.push(AutoRemountOutcome::Success {
                            profile_id,
                            name: profile.name,
                            drive: outcome.drive,
                            mode: jobs::setting_mount_mode(outcome.mode),
                        }),
                        Err(error) => outcomes.push(AutoRemountOutcome::Failed {
                            profile_id,
                            name: Some(profile.name),
                            mode: entry.mode,
                            failure: RemountFailure::Mount(error.code),
                        }),
                    }
                }
            },
        }
    }
    AutoRemountReport {
        outcomes,
        drives: service.list_drives(),
        profiles: service.list_profiles(),
    }
}

/// 记录维护动作（纯数据）；由 UI 线程在原子保存成功后才提交到内存设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordUpdate {
    NoChange,
    Upsert {
        profile_id: String,
        mode: MountModeSetting,
    },
    Remove(String),
}

/// 手动连接结果对应的 auto_remount 维护动作（ADR §9.6 第 5 步）。
///
/// 只有真实挂载成功才调用；saved_profile 缺失时使用请求时选中的 profile_id。
pub fn record_update_after_connect(
    success: &ConnectSuccess,
    request_profile_id: Option<&str>,
) -> RecordUpdate {
    let saved_id = success
        .saved_profile
        .as_ref()
        .map(|profile| profile.id.as_str());
    let upsert = |profile_id: &str| RecordUpdate::Upsert {
        profile_id: profile_id.to_owned(),
        mode: success.actual_mode,
    };
    match &success.persistence {
        PersistOutcome::Stored => match &success.saved_profile {
            Some(saved) if saved.has_saved_password => upsert(&saved.id),
            _ => RecordUpdate::NoChange,
        },
        PersistOutcome::KeptExisting => match &success.saved_profile {
            Some(saved) if saved.has_saved_password => upsert(&saved.id),
            _ => {
                if success.used_saved_password {
                    request_profile_id
                        .map(upsert)
                        .unwrap_or(RecordUpdate::NoChange)
                } else {
                    RecordUpdate::NoChange
                }
            }
        },
        PersistOutcome::StoreFailed(_) => request_profile_id
            .or(saved_id)
            .map(|id| RecordUpdate::Remove(id.to_owned()))
            .unwrap_or(RecordUpdate::NoChange),
        PersistOutcome::ConfigSaveFailed(_)
        | PersistOutcome::NoPasswordProvided
        | PersistOutcome::Forgotten { error: None, .. } => request_profile_id
            .map(|id| RecordUpdate::Remove(id.to_owned()))
            .unwrap_or(RecordUpdate::NoChange),
        PersistOutcome::Forgotten { error: Some(_), .. } => RecordUpdate::NoChange,
        PersistOutcome::NotRequested => {
            if success.used_saved_password {
                request_profile_id
                    .map(upsert)
                    .unwrap_or(RecordUpdate::NoChange)
            } else {
                RecordUpdate::NoChange
            }
        }
    }
}

/// 显式“保存配置”结果对应的 auto_remount 维护动作。
///
/// 仅保存配置/密码本身不产生挂载记录；取消记住成功、确认无保存密码或保存新密码失败时保守移除旧记录。
pub fn record_update_after_save(profile_id: &str, persistence: &PersistOutcome) -> RecordUpdate {
    match persistence {
        PersistOutcome::Stored
        | PersistOutcome::KeptExisting
        | PersistOutcome::NotRequested
        | PersistOutcome::ConfigSaveFailed(_) => RecordUpdate::NoChange,
        PersistOutcome::StoreFailed(_)
        | PersistOutcome::NoPasswordProvided
        | PersistOutcome::Forgotten { error: None, .. } => {
            RecordUpdate::Remove(profile_id.to_owned())
        }
        PersistOutcome::Forgotten { error: Some(_), .. } => RecordUpdate::NoChange,
    }
}

/// 按动作修改 candidate；返回是否实际改变。非法 profile_id 永不写入。
pub fn apply_record_update(settings: &mut UiSettings, update: RecordUpdate) -> bool {
    match update {
        RecordUpdate::NoChange => false,
        RecordUpdate::Upsert { profile_id, mode } => {
            upsert_auto_remount(settings, &profile_id, mode)
        }
        RecordUpdate::Remove(profile_id) => remove_auto_remount(settings, &profile_id),
    }
}

/// upsert 一条 {profile_id, mode}；已存在时只更新 mode（保持首次位置），值相同则未改变。
pub fn upsert_auto_remount(
    settings: &mut UiSettings,
    profile_id: &str,
    mode: MountModeSetting,
) -> bool {
    if !is_valid_profile_id(profile_id) {
        return false;
    }
    if let Some(existing) = settings
        .auto_remount
        .iter_mut()
        .find(|entry| entry.profile_id == profile_id)
    {
        if existing.mode == mode {
            false
        } else {
            existing.mode = mode;
            true
        }
    } else {
        settings.auto_remount.push(AutoRemountEntry {
            profile_id: profile_id.to_owned(),
            mode,
        });
        true
    }
}

/// 移除指定 profile_id 的 auto_remount 项；不存在返回 false。
pub fn remove_auto_remount(settings: &mut UiSettings, profile_id: &str) -> bool {
    let before = settings.auto_remount.len();
    settings
        .auto_remount
        .retain(|entry| entry.profile_id != profile_id);
    settings.auto_remount.len() != before
}

/// 批量移除自动阶段判定失效的记录；保留其余项的原有顺序与 mode。
pub fn remove_auto_remount_many(settings: &mut UiSettings, profile_ids: &[String]) -> bool {
    let before = settings.auto_remount.len();
    settings
        .auto_remount
        .retain(|entry| !profile_ids.iter().any(|id| id == &entry.profile_id));
    settings.auto_remount.len() != before
}

/// 清空全部 auto_remount（显式安全退出 clean 后）；本来就为空返回 false，不产生无意义写盘。
pub fn clear_auto_remount(settings: &mut UiSettings) -> bool {
    if settings.auto_remount.is_empty() {
        false
    } else {
        settings.auto_remount.clear();
        true
    }
}

/// 显式安全退出 clean 成功后应做的记录清理：仅当“启动后自动连接”关闭时清空 auto_remount。
///
/// 开启自动连接时，auto_remount 就是“上次成功且已保存密码的配置及实际模式”的持久清单，
/// 必须跨正常退出/重启保留，下一次开机自启或手动打开才能据此重连；显式断开单个盘、
/// 取消记住密码或删除配置仍会立即按 profile_id 移除对应记录。
pub fn clear_auto_remount_on_exit(settings: &mut UiSettings) -> bool {
    if settings.auto_connect {
        false
    } else {
        clear_auto_remount(settings)
    }
}

/// 开启“启动后自动连接”时，用本实例已成功挂载的账本补齐缺失记录。
///
/// 只接受当前配置列表中仍存在且 has_saved_password=true 的托管挂载，并沿用其实际模式；
/// 已有记录及其顺序保持不变。用于切换开关前记录恰好已被清理的场景，避免下次启动无目标可连。
pub fn seed_auto_remount_for_active_links(
    settings: &mut UiSettings,
    links: &[MountLink],
    profiles: &[ConnectionProfile],
) -> bool {
    let mut changed = false;
    for link in links {
        let Some(profile_id) = link.profile_id.as_deref() else {
            continue;
        };
        let Some(profile) = profiles.iter().find(|profile| profile.id == profile_id) else {
            continue;
        };
        if !profile.has_saved_password {
            continue;
        }
        changed |= upsert_auto_remount(settings, profile_id, link.mode);
    }
    changed
}

/// GUI 本次实例的挂载关联账本项：用于手动卸载成功时按盘符找到 profile_id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountLink {
    pub drive: DriveLetter,
    pub profile_id: Option<String>,
    pub mode: MountModeSetting,
}

/// 记录/更新一个盘符的挂载归属（同一盘符后来被新连接占用时覆盖旧项）。
pub fn upsert_mount_link(links: &mut Vec<MountLink>, link: MountLink) {
    if let Some(existing) = links.iter_mut().find(|item| item.drive == link.drive) {
        *existing = link;
    } else {
        links.push(link);
    }
}

/// 移除并返回指定盘符的账本项（卸载成功后调用）。
pub fn take_mount_link_for_drive(
    links: &mut Vec<MountLink>,
    drive: DriveLetter,
) -> Option<MountLink> {
    let index = links.iter().position(|item| item.drive == drive)?;
    Some(links.remove(index))
}

/// 删除配置成功后清理该 profile 的账本关联（不把盘符当作已卸载）。
pub fn forget_mount_links_for_profile(links: &mut [MountLink], profile_id: &str) {
    for link in links.iter_mut() {
        if link.profile_id.as_deref() == Some(profile_id) {
            link.profile_id = None;
        }
    }
}

impl fmt::Display for RemountFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::ConnectSuccess;
    use winwebdav_core::{
        CapacityReport, CapacityUnknownReason, CoreError, MountMode, MountOutcomeV2,
    };

    fn profile(name: &str, has_saved: bool) -> ConnectionProfile {
        ConnectionProfile {
            id: "p_0123456789abcdef".to_owned(),
            name: name.to_owned(),
            url: "https://dav.example.com/webdav".to_owned(),
            drive: DrivePreference::Auto,
            username: "alice".to_owned(),
            has_saved_password: has_saved,
        }
    }

    fn err(code: ErrorCode) -> CoreError {
        CoreError::new(code, "测试错误")
    }

    fn saved_profile(has_saved: bool) -> ConnectionProfile {
        let mut p = profile("工作", has_saved);
        p.has_saved_password = has_saved;
        p
    }

    fn connect_success(
        persistence: PersistOutcome,
        saved: Option<ConnectionProfile>,
        used_saved: bool,
        mode: MountModeSetting,
    ) -> ConnectSuccess {
        ConnectSuccess {
            outcome: MountOutcomeV2 {
                drive: DriveLetter::parse("W:").expect("drive"),
                url: "https://dav.example.com/webdav".to_owned(),
                mode: jobs::core_mount_mode(mode),
                warnings: vec![],
                capacity: match mode {
                    MountModeSetting::WinFsp => CapacityReport::Unknown {
                        reason: CapacityUnknownReason::NotProvided,
                    },
                    MountModeSetting::WebClient => CapacityReport::Unknown {
                        reason: CapacityUnknownReason::WebClientMode,
                    },
                },
            },
            confirmed_http: false,
            used_saved_password: used_saved,
            actual_mode: mode,
            profile_id: Some("p_0123456789abcdef".to_owned()),
            persistence,
            saved_profile: saved,
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        }
    }

    #[test]
    fn eligibility_requires_saved_password_and_normalized_https() {
        assert_eq!(
            classify_profile(&profile("工作", true)),
            Ok("https://dav.example.com/webdav".to_owned())
        );
        let mut upper = profile("工作", true);
        upper.url = "HTTPS://DAV.EXAMPLE.COM/webdav".to_owned();
        assert!(classify_profile(&upper).is_ok());

        assert_eq!(
            classify_profile(&profile("工作", false)),
            Err(RemovalReason::NoSavedPassword)
        );
        for url in [
            "http://dav.example.com/webdav",
            "HTTP://dav.example.com/dav",
            "http://127.0.0.1:8080/x",
        ] {
            let mut p = profile("明文", true);
            p.url = url.to_owned();
            assert_eq!(
                classify_profile(&p),
                Err(RemovalReason::PlainHttp),
                "url={url}"
            );
        }
        for url in [
            "",
            "not a url",
            "ftp://dav.example.com/x",
            "https://bad host/with space",
        ] {
            let mut p = profile("非法", true);
            p.url = url.to_owned();
            assert_eq!(
                classify_profile(&p),
                Err(RemovalReason::NonHttps),
                "url={url}"
            );
        }
    }

    #[test]
    fn saved_password_absent_wins_before_url_classification() {
        let mut p = profile("明文无密码", false);
        p.url = "http://dav.example.com/webdav".to_owned();
        assert_eq!(classify_profile(&p), Err(RemovalReason::NoSavedPassword));
    }

    #[test]
    fn remount_request_uses_saved_password_source_only_and_recorded_mode() {
        let mut p = profile("工作", true);
        p.username = " alice ".to_owned();
        p.drive = DrivePreference::Fixed(DriveLetter::parse("Y:").expect("drive"));
        let request = build_remount_request(&p, &p.id, MountModeSetting::WebClient);
        assert_eq!(request.mode, MountMode::WebClient);
        assert_eq!(request.url, "https://dav.example.com/webdav");
        assert_eq!(
            request.drive,
            Some(DriveLetter::parse("Y:").expect("drive"))
        );
        assert_eq!(request.username, " alice ");
        assert!(!request.allow_http);
        assert!(
            matches!(&request.password, PasswordSource::Saved { profile_id } if profile_id == &p.id)
        );

        p.drive = DrivePreference::Auto;
        assert_eq!(
            build_remount_request(&p, &p.id, MountModeSetting::WebClient).drive,
            None
        );
        // 记录为 WinFsp 时请求必须严格是 WinFsp；allow_http 恒 false，Saved 不变。
        let winfsp = build_remount_request(&p, &p.id, MountModeSetting::WinFsp);
        assert_eq!(winfsp.mode, MountMode::WinFsp);
        assert!(!winfsp.allow_http);
        assert!(
            matches!(&winfsp.password, PasswordSource::Saved { profile_id } if profile_id == &p.id)
        );
        // Debug 输出只应出现 Saved 的 profile_id，绝不出现明文密码字段。
        let debug = format!("{:?}", request);
        assert!(debug.contains("Saved"));
    }

    #[test]
    fn winfsp_unavailable_failure_summary_is_honest_and_never_falls_back() {
        // 旧“尚未接线”文案与变体已删除；真实失败按稳定错误码报告并保留记录。
        let failure = RemountFailure::Mount(ErrorCode::WinFspUnavailable);
        let summary = failure.summary();
        assert!(summary.contains("WinFsp 2.2 不可用"), "{summary}");
        assert!(summary.contains("WINFS_UNAVAILABLE"), "{summary}");
        assert!(!summary.contains("尚未接入"));
        assert!(!summary.contains("未改用 WebClient"));
        assert!(failure.to_string() == summary);
    }

    #[test]
    fn mount_failure_summary_uses_only_stable_code_and_chinese_reason() {
        for code in [
            ErrorCode::AuthenticationFailed,
            ErrorCode::NetworkError,
            ErrorCode::DriveInUse,
            ErrorCode::CredentialProtectionFailed,
            ErrorCode::WebClientUnavailable,
            ErrorCode::WinFspUnavailable,
        ] {
            let summary = RemountFailure::Mount(code).summary();
            assert!(
                summary.contains(code.as_str()),
                "summary should include stable code: {summary}"
            );
            assert!(!summary.contains("测试错误"));
            assert!(!summary.contains("http://"));
            assert!(!summary.contains("https://"));
        }
        let lookup = RemountFailure::ProfileLookup(ErrorCode::ConfigCorrupt).summary();
        assert!(lookup.contains("CONFIG_CORRUPT"));
    }

    #[test]
    fn record_update_helpers_upsert_remove_clear_with_validation() {
        let mut settings = UiSettings::default();
        assert!(!clear_auto_remount(&mut settings));
        assert!(upsert_auto_remount(
            &mut settings,
            "p_0123456789abcdef",
            MountModeSetting::WebClient
        ));
        assert!(
            !upsert_auto_remount(
                &mut settings,
                "p_0123456789abcdef",
                MountModeSetting::WebClient
            ),
            "same value is no change"
        );
        assert!(upsert_auto_remount(
            &mut settings,
            "p_fedcba9876543210",
            MountModeSetting::WinFsp
        ));
        assert!(
            upsert_auto_remount(
                &mut settings,
                "p_0123456789abcdef",
                MountModeSetting::WinFsp
            ),
            "mode update"
        );
        assert_eq!(
            settings.auto_remount,
            vec![
                AutoRemountEntry {
                    profile_id: "p_0123456789abcdef".to_owned(),
                    mode: MountModeSetting::WinFsp
                },
                AutoRemountEntry {
                    profile_id: "p_fedcba9876543210".to_owned(),
                    mode: MountModeSetting::WinFsp
                },
            ]
        );
        assert!(!upsert_auto_remount(
            &mut settings,
            "bad",
            MountModeSetting::WebClient
        ));
        assert!(!upsert_auto_remount(
            &mut settings,
            "p_0123456789ABCDEF",
            MountModeSetting::WebClient
        ));
        assert_eq!(settings.auto_remount.len(), 2);
        assert!(!remove_auto_remount(&mut settings, "p_0000000000000000"));
        assert!(remove_auto_remount(&mut settings, "p_0123456789abcdef"));
        assert_eq!(settings.auto_remount.len(), 1);
        assert!(clear_auto_remount(&mut settings));
        assert!(settings.auto_remount.is_empty());
        assert!(!clear_auto_remount(&mut settings));
    }

    #[test]
    fn clean_exit_keeps_auto_remount_only_when_auto_connect_is_enabled() {
        let mut settings = UiSettings {
            close_action: crate::settings::CloseAction::Ask,
            default_mount_mode: MountModeSetting::WinFsp,
            language: crate::i18n::DEFAULT_LOCALE.to_owned(),
            auto_connect: true,
            silent_start: true,
            auto_remount: vec![AutoRemountEntry {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WinFsp,
            }],
        };
        assert!(
            !clear_auto_remount_on_exit(&mut settings),
            "auto-connect on: clean exit must retain the last successful records"
        );
        assert_eq!(
            settings.auto_remount,
            vec![AutoRemountEntry {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WinFsp,
            }]
        );
        settings.auto_connect = false;
        assert!(
            clear_auto_remount_on_exit(&mut settings),
            "auto-connect off: old clean-exit cleanup contract stays intact"
        );
        assert!(settings.auto_remount.is_empty());
        assert!(!clear_auto_remount_on_exit(&mut settings));
    }

    #[test]
    fn enabling_auto_connect_seeds_only_saved_active_links_and_keeps_existing_order() {
        let mut saved = saved_profile(true);
        saved.id = "p_0123456789abcdef".to_owned();
        let mut no_saved = saved_profile(false);
        no_saved.id = "p_1111111111111111".to_owned();
        let mut not_listed = saved_profile(true);
        not_listed.id = "p_2222222222222222".to_owned();
        let profiles = vec![saved.clone(), no_saved];
        let mut settings = UiSettings::default();
        assert!(upsert_auto_remount(
            &mut settings,
            "p_aaaaaaaaaaaaaaaa",
            MountModeSetting::WinFsp
        ));
        let links = vec![
            MountLink {
                drive: DriveLetter::parse("D").unwrap(),
                profile_id: Some(saved.id.clone()),
                mode: MountModeSetting::WebClient,
            },
            MountLink {
                drive: DriveLetter::parse("E").unwrap(),
                profile_id: Some("p_1111111111111111".to_owned()),
                mode: MountModeSetting::WinFsp,
            },
            MountLink {
                drive: DriveLetter::parse("F").unwrap(),
                profile_id: Some(not_listed.id.clone()),
                mode: MountModeSetting::WinFsp,
            },
            MountLink {
                drive: DriveLetter::parse("G").unwrap(),
                profile_id: None,
                mode: MountModeSetting::WinFsp,
            },
            MountLink {
                drive: DriveLetter::parse("H").unwrap(),
                profile_id: Some("bad".to_owned()),
                mode: MountModeSetting::WinFsp,
            },
        ];
        assert!(seed_auto_remount_for_active_links(
            &mut settings,
            &links,
            &profiles
        ));
        assert_eq!(
            settings.auto_remount,
            vec![
                AutoRemountEntry {
                    profile_id: "p_aaaaaaaaaaaaaaaa".to_owned(),
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountEntry {
                    profile_id: saved.id,
                    mode: MountModeSetting::WebClient,
                },
            ]
        );
        assert!(
            !seed_auto_remount_for_active_links(&mut settings, &links, &profiles),
            "already seeded links are no change"
        );
    }

    #[test]
    fn stored_new_password_upserts_actual_mode_only_after_success() {
        let success = connect_success(
            PersistOutcome::Stored,
            Some(saved_profile(true)),
            false,
            MountModeSetting::WebClient,
        );
        assert_eq!(
            record_update_after_connect(&success, None),
            RecordUpdate::Upsert {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WebClient
            }
        );
        // 未来接线：actual_mode=WinFsp 时必须记录实际模式而非默认/旧模式。
        let success = connect_success(
            PersistOutcome::Stored,
            Some(saved_profile(true)),
            false,
            MountModeSetting::WinFsp,
        );
        assert_eq!(
            record_update_after_connect(&success, None),
            RecordUpdate::Upsert {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WinFsp
            }
        );
    }

    #[test]
    fn used_saved_password_success_upserts_without_rewriting_credentials() {
        let success = connect_success(
            PersistOutcome::NotRequested,
            None,
            true,
            MountModeSetting::WebClient,
        );
        assert_eq!(
            record_update_after_connect(&success, Some("p_0123456789abcdef")),
            RecordUpdate::Upsert {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WebClient
            }
        );
        // 临时直接输入（无 profile_id）永不记录。
        assert_eq!(
            record_update_after_connect(&success, None),
            RecordUpdate::NoChange
        );
        // 未使用保存密码且无持久化：不记录。
        let mut temp = connect_success(
            PersistOutcome::NotRequested,
            None,
            false,
            MountModeSetting::WebClient,
        );
        temp.profile_id = None;
        assert_eq!(
            record_update_after_connect(&temp, None),
            RecordUpdate::NoChange
        );
    }

    #[test]
    fn missing_unconfirmed_or_failed_password_save_never_upserts_and_removes_old_record() {
        let cases = [
            PersistOutcome::StoreFailed(err(ErrorCode::ConfigIo)),
            PersistOutcome::ConfigSaveFailed(err(ErrorCode::ConfigIo)),
            PersistOutcome::NoPasswordProvided,
            PersistOutcome::Forgotten {
                error: None,
                had_saved_password: true,
            },
        ];
        for persistence in cases {
            let success = connect_success(persistence, None, false, MountModeSetting::WebClient);
            assert_eq!(
                record_update_after_connect(&success, Some("p_0123456789abcdef")),
                RecordUpdate::Remove("p_0123456789abcdef".to_owned())
            );
        }
        // StoreFailed 即便刚保存出新配置 id，也只移除旧记录、不新建记录。
        let failed_new = connect_success(
            PersistOutcome::StoreFailed(err(ErrorCode::ConfigIo)),
            Some(saved_profile(false)),
            false,
            MountModeSetting::WebClient,
        );
        assert_eq!(
            record_update_after_connect(&failed_new, None),
            RecordUpdate::Remove("p_0123456789abcdef".to_owned())
        );
        let temp_failed = connect_success(
            PersistOutcome::NoPasswordProvided,
            None,
            false,
            MountModeSetting::WebClient,
        );
        let mut no_id = temp_failed;
        no_id.profile_id = None;
        assert_eq!(
            record_update_after_connect(&no_id, None),
            RecordUpdate::NoChange
        );
    }

    #[test]
    fn forget_failure_leaves_record_unchanged_and_reports_through_status() {
        let success = connect_success(
            PersistOutcome::Forgotten {
                error: Some(err(ErrorCode::ConfigIo)),
                had_saved_password: true,
            },
            None,
            false,
            MountModeSetting::WebClient,
        );
        assert_eq!(
            record_update_after_connect(&success, Some("p_0123456789abcdef")),
            RecordUpdate::NoChange
        );
    }

    #[test]
    fn save_profile_only_removes_record_for_failed_or_forgotten_credentials() {
        let id = "p_0123456789abcdef";
        for persistence in [
            PersistOutcome::Stored,
            PersistOutcome::KeptExisting,
            PersistOutcome::NotRequested,
            PersistOutcome::Forgotten {
                error: Some(err(ErrorCode::ConfigIo)),
                had_saved_password: true,
            },
        ] {
            assert_eq!(
                record_update_after_save(id, &persistence),
                RecordUpdate::NoChange
            );
        }
        for persistence in [
            PersistOutcome::StoreFailed(err(ErrorCode::ConfigIo)),
            PersistOutcome::NoPasswordProvided,
            PersistOutcome::Forgotten {
                error: None,
                had_saved_password: true,
            },
        ] {
            assert_eq!(
                record_update_after_save(id, &persistence),
                RecordUpdate::Remove(id.to_owned())
            );
        }
    }

    #[test]
    fn apply_record_update_mutates_only_when_value_changes() {
        let mut settings = UiSettings {
            close_action: crate::settings::CloseAction::MinimizeToTray,
            default_mount_mode: MountModeSetting::WebClient,
            language: crate::i18n::DEFAULT_LOCALE.to_owned(),
            auto_connect: false,
            silent_start: true,
            auto_remount: vec![],
        };
        assert!(apply_record_update(
            &mut settings,
            RecordUpdate::Upsert {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WebClient
            }
        ));
        assert!(!apply_record_update(
            &mut settings,
            RecordUpdate::Upsert {
                profile_id: "p_0123456789abcdef".to_owned(),
                mode: MountModeSetting::WebClient
            }
        ));
        assert!(!apply_record_update(&mut settings, RecordUpdate::NoChange));
        assert!(
            settings.close_action == crate::settings::CloseAction::MinimizeToTray
                && settings.default_mount_mode == MountModeSetting::WebClient,
            "other fields preserved"
        );
        assert!(apply_record_update(
            &mut settings,
            RecordUpdate::Remove("p_0123456789abcdef".to_owned())
        ));
        assert!(!apply_record_update(
            &mut settings,
            RecordUpdate::Remove("p_0123456789abcdef".to_owned())
        ));
        assert!(settings.auto_remount.is_empty());
    }

    #[test]
    fn removal_ids_and_success_links_preserve_report_order_and_modes() {
        let drive_w = DriveLetter::parse("W:").expect("drive");
        let drive_x = DriveLetter::parse("X:").expect("drive");
        let report = AutoRemountReport {
            outcomes: vec![
                AutoRemountOutcome::Removed {
                    profile_id: "p_0000000000000001".to_owned(),
                    name: None,
                    reason: RemovalReason::ProfileMissing,
                },
                AutoRemountOutcome::Success {
                    profile_id: "p_0000000000000002".to_owned(),
                    name: "甲".to_owned(),
                    drive: drive_w,
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountOutcome::Failed {
                    profile_id: "p_0000000000000003".to_owned(),
                    name: Some("乙".to_owned()),
                    mode: MountModeSetting::WinFsp,
                    failure: RemountFailure::Mount(ErrorCode::WinFspUnavailable),
                },
                AutoRemountOutcome::Removed {
                    profile_id: "p_0000000000000004".to_owned(),
                    name: Some("丙".to_owned()),
                    reason: RemovalReason::NoSavedPassword,
                },
                AutoRemountOutcome::Success {
                    profile_id: "p_0000000000000005".to_owned(),
                    name: "丁".to_owned(),
                    drive: drive_x,
                    mode: MountModeSetting::WebClient,
                },
            ],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        assert_eq!(
            report.removal_ids(),
            vec![
                "p_0000000000000001".to_owned(),
                "p_0000000000000004".to_owned()
            ]
        );
        assert_eq!(
            report.successful_links(),
            vec![
                MountLink {
                    drive: drive_w,
                    profile_id: Some("p_0000000000000002".to_owned()),
                    mode: MountModeSetting::WinFsp
                },
                MountLink {
                    drive: drive_x,
                    profile_id: Some("p_0000000000000005".to_owned()),
                    mode: MountModeSetting::WebClient
                },
            ]
        );
        let mut settings = UiSettings {
            auto_remount: vec![
                AutoRemountEntry {
                    profile_id: "p_0000000000000001".to_owned(),
                    mode: MountModeSetting::WebClient,
                },
                AutoRemountEntry {
                    profile_id: "p_0000000000000002".to_owned(),
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountEntry {
                    profile_id: "p_0000000000000003".to_owned(),
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountEntry {
                    profile_id: "p_0000000000000004".to_owned(),
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountEntry {
                    profile_id: "p_0000000000000005".to_owned(),
                    mode: MountModeSetting::WebClient,
                },
            ],
            ..UiSettings::default()
        };
        assert!(remove_auto_remount_many(
            &mut settings,
            &report.removal_ids()
        ));
        assert_eq!(
            settings
                .auto_remount
                .iter()
                .map(|e| e.profile_id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "p_0000000000000002",
                "p_0000000000000003",
                "p_0000000000000005"
            ]
        );
        assert!(!remove_auto_remount_many(
            &mut settings,
            &report.removal_ids()
        ));
    }

    #[test]
    fn mount_link_ledger_tracks_drive_replacement_unmount_and_profile_cleanup() {
        let mut links = Vec::new();
        let w = DriveLetter::parse("W:").expect("drive");
        let x = DriveLetter::parse("X:").expect("drive");
        upsert_mount_link(
            &mut links,
            MountLink {
                drive: w,
                profile_id: Some("p_0123456789abcdef".to_owned()),
                mode: MountModeSetting::WebClient,
            },
        );
        upsert_mount_link(
            &mut links,
            MountLink {
                drive: x,
                profile_id: None,
                mode: MountModeSetting::WebClient,
            },
        );
        assert_eq!(links.len(), 2);
        // 同一盘符被新连接占用：覆盖旧归属而不是积累两条。
        upsert_mount_link(
            &mut links,
            MountLink {
                drive: w,
                profile_id: Some("p_fedcba9876543210".to_owned()),
                mode: MountModeSetting::WinFsp,
            },
        );
        assert_eq!(links.len(), 2);
        assert_eq!(
            links
                .iter()
                .find(|l| l.drive == w)
                .map(|l| l.profile_id.as_deref()),
            Some(Some("p_fedcba9876543210"))
        );
        let removed = take_mount_link_for_drive(&mut links, w).expect("linked drive");
        assert_eq!(removed.profile_id.as_deref(), Some("p_fedcba9876543210"));
        assert!(take_mount_link_for_drive(&mut links, w).is_none());
        forget_mount_links_for_profile(&mut links, "p_fedcba9876543210");
        assert_eq!(links.len(), 1);
        upsert_mount_link(
            &mut links,
            MountLink {
                drive: x,
                profile_id: Some("p_fedcba9876543210".to_owned()),
                mode: MountModeSetting::WebClient,
            },
        );
        forget_mount_links_for_profile(&mut links, "p_fedcba9876543210");
        assert_eq!(links[0].profile_id, None);
        assert_eq!(links[0].drive, x);
    }

    struct FakeCore {
        profiles: Vec<ConnectionProfile>,
        mount_failures: Vec<(String, ErrorCode)>,
        calls: std::cell::RefCell<Vec<MountRequestV2>>,
        drives: Vec<DriveInfo>,
    }

    impl RemountCore for FakeCore {
        fn get_profile(&self, profile_id: &str) -> CoreResult<ConnectionProfile> {
            self.profiles
                .iter()
                .find(|profile| profile.id == profile_id)
                .cloned()
                .ok_or_else(|| CoreError::new(ErrorCode::ProfileNotFound, "missing"))
        }

        fn mount_v2(&self, request: &MountRequestV2) -> CoreResult<MountOutcomeV2> {
            let profile_id = match &request.password {
                PasswordSource::Saved { profile_id } => profile_id.clone(),
                _ => panic!("automatic remount must only use PasswordSource::Saved"),
            };
            self.calls.borrow_mut().push(request.clone());
            if let Some((_, code)) = self.mount_failures.iter().find(|(id, _)| id == &profile_id) {
                // 失败只返回错误，绝不尝试另一模式。
                return Err(CoreError::new(*code, "fake mount failure"));
            }
            let (drive, capacity) = match request.mode {
                MountMode::WinFsp => (
                    DriveLetter::parse("W:").expect("drive"),
                    CapacityReport::Known {
                        total_bytes: 4 * 1024 * 1024 * 1024,
                        free_bytes: 3 * 1024 * 1024 * 1024,
                        used_bytes: 1024 * 1024 * 1024,
                    },
                ),
                MountMode::WebClient => (
                    DriveLetter::parse("X:").expect("drive"),
                    CapacityReport::Unknown {
                        reason: CapacityUnknownReason::WebClientMode,
                    },
                ),
            };
            Ok(MountOutcomeV2 {
                drive,
                url: request.url.clone(),
                mode: request.mode,
                warnings: vec![],
                capacity,
            })
        }

        fn list_drives(&self) -> CoreResult<Vec<DriveInfo>> {
            Ok(self.drives.clone())
        }

        fn list_profiles(&self) -> CoreResult<Vec<ConnectionProfile>> {
            Ok(self.profiles.clone())
        }
    }

    fn fixture(id: &str, name: &str, url: &str, saved: bool) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_owned(),
            name: name.to_owned(),
            url: url.to_owned(),
            drive: DrivePreference::Auto,
            username: "fixture-user".to_owned(),
            has_saved_password: saved,
        }
    }

    #[test]
    fn auto_phase_order_qualification_mode_isolation_and_failure_continue() {
        let id_winfsp = "p_0000000000000001";
        let id_ok = "p_0000000000000002";
        let id_authfail = "p_0000000000000003";
        let id_http = "p_0000000000000004";
        let id_nosaved = "p_0000000000000005";
        let id_missing = "p_0000000000000006";
        let core = FakeCore {
            profiles: vec![
                fixture(id_winfsp, "虚拟盘", "https://dav.invalid/winfsp", true),
                fixture(id_ok, "正常网页", "https://dav.invalid/ok", true),
                fixture(id_authfail, "认证失败", "https://dav.invalid/auth", true),
                fixture(id_http, "明文", "http://dav.invalid/plain", true),
                fixture(id_nosaved, "未保存", "https://dav.invalid/nosaved", false),
            ],
            mount_failures: vec![
                (id_winfsp.to_owned(), ErrorCode::WinFspUnavailable),
                (id_authfail.to_owned(), ErrorCode::AuthenticationFailed),
            ],
            calls: std::cell::RefCell::new(Vec::new()),
            drives: vec![],
        };
        let entries: Vec<AutoRemountEntry> = [
            (id_winfsp, MountModeSetting::WinFsp),
            (id_missing, MountModeSetting::WebClient),
            (id_nosaved, MountModeSetting::WebClient),
            (id_ok, MountModeSetting::WebClient),
            (id_authfail, MountModeSetting::WebClient),
            (id_http, MountModeSetting::WinFsp),
        ]
        .into_iter()
        .map(|(profile_id, mode)| AutoRemountEntry {
            profile_id: profile_id.to_owned(),
            mode,
        })
        .collect();

        let report = run_auto_remount_phase(&core, &entries);
        let calls = core.calls.borrow();
        assert_eq!(
            calls.len(),
            3,
            "only the three eligible entries may mount: WinFsp once (fails) + two WebClient"
        );
        // 严格按 auto_remount 数组顺序：WinFsp 失败项只尝试 mount_v2(WinFsp) 一次，绝不回退 WebClient。
        assert_eq!(calls[0].url, "https://dav.invalid/winfsp");
        assert_eq!(calls[0].mode, MountMode::WinFsp);
        assert_eq!(calls[1].url, "https://dav.invalid/ok");
        assert_eq!(calls[1].mode, MountMode::WebClient);
        assert_eq!(calls[2].url, "https://dav.invalid/auth");
        assert_eq!(calls[2].mode, MountMode::WebClient);
        for call in calls.iter() {
            assert!(!call.allow_http);
            assert_eq!(call.username, "fixture-user");
            assert_eq!(call.drive, None);
            assert!(
                matches!(&call.password, PasswordSource::Saved { profile_id } if profile_id == id_winfsp || profile_id == id_ok || profile_id == id_authfail)
            );
        }
        assert_eq!(report.outcomes.len(), 6);
        assert!(
            matches!(&report.outcomes[0], AutoRemountOutcome::Failed { profile_id, mode: MountModeSetting::WinFsp, failure: RemountFailure::Mount(ErrorCode::WinFspUnavailable), .. } if profile_id == id_winfsp)
        );
        assert!(
            matches!(&report.outcomes[1], AutoRemountOutcome::Removed { profile_id, reason: RemovalReason::ProfileMissing, .. } if profile_id == id_missing)
        );
        assert!(
            matches!(&report.outcomes[2], AutoRemountOutcome::Removed { profile_id, reason: RemovalReason::NoSavedPassword, .. } if profile_id == id_nosaved)
        );
        assert!(
            matches!(&report.outcomes[3], AutoRemountOutcome::Success { profile_id, drive, mode: MountModeSetting::WebClient, .. } if profile_id == id_ok && drive.as_char() == 'X')
        );
        assert!(
            matches!(&report.outcomes[4], AutoRemountOutcome::Failed { profile_id, mode: MountModeSetting::WebClient, failure: RemountFailure::Mount(ErrorCode::AuthenticationFailed), .. } if profile_id == id_authfail)
        );
        assert!(
            matches!(&report.outcomes[5], AutoRemountOutcome::Removed { profile_id, reason: RemovalReason::PlainHttp, .. } if profile_id == id_http)
        );
        // 失败继续下一项；WinFsp/失败项保留，成功项保留，不满足资格项移除。
        assert_eq!(
            report.removal_ids(),
            vec![
                id_missing.to_owned(),
                id_nosaved.to_owned(),
                id_http.to_owned()
            ]
        );
        assert_eq!(
            report.successful_links(),
            vec![MountLink {
                drive: DriveLetter::parse("X:").expect("drive"),
                profile_id: Some(id_ok.to_owned()),
                mode: MountModeSetting::WebClient
            }]
        );
        assert!(report.drives.is_ok() && report.profiles.is_ok());
        let mut settings = UiSettings {
            auto_remount: entries,
            ..UiSettings::default()
        };
        assert!(remove_auto_remount_many(
            &mut settings,
            &report.removal_ids()
        ));
        assert_eq!(
            settings
                .auto_remount
                .iter()
                .map(|e| e.profile_id.as_str())
                .collect::<Vec<_>>(),
            vec![id_winfsp, id_ok, id_authfail]
        );
    }

    #[test]
    fn auto_phase_winfsp_success_uses_mount_v2_and_reports_actual_mode_and_capacity() {
        let id_virtual = "p_0000000000000011";
        let id_web = "p_0000000000000012";
        let core = FakeCore {
            profiles: vec![
                fixture(id_virtual, "虚拟盘", "https://dav.invalid/virtual", true),
                fixture(id_web, "兼容", "https://dav.invalid/web", true),
            ],
            mount_failures: vec![],
            calls: std::cell::RefCell::new(Vec::new()),
            drives: vec![],
        };
        let entries = vec![
            AutoRemountEntry {
                profile_id: id_virtual.to_owned(),
                mode: MountModeSetting::WinFsp,
            },
            AutoRemountEntry {
                profile_id: id_web.to_owned(),
                mode: MountModeSetting::WebClient,
            },
        ];
        let report = run_auto_remount_phase(&core, &entries);
        let calls = core.calls.borrow();
        assert_eq!(
            calls.len(),
            2,
            "WinFsp must really call mount_v2, not report not-wired"
        );
        assert_eq!(calls[0].mode, MountMode::WinFsp);
        assert_eq!(calls[1].mode, MountMode::WebClient);
        assert_eq!(report.outcomes.len(), 2);
        match &report.outcomes[0] {
            AutoRemountOutcome::Success {
                profile_id,
                drive,
                mode,
                ..
            } => {
                assert_eq!(profile_id, id_virtual);
                assert_eq!(drive.as_char(), 'W');
                assert_eq!(*mode, MountModeSetting::WinFsp);
            }
            other => panic!("expected WinFsp success, got {other:?}"),
        }
        match &report.outcomes[1] {
            AutoRemountOutcome::Success {
                profile_id,
                drive,
                mode,
                ..
            } => {
                assert_eq!(profile_id, id_web);
                assert_eq!(drive.as_char(), 'X');
                assert_eq!(*mode, MountModeSetting::WebClient);
            }
            other => panic!("expected WebClient success, got {other:?}"),
        }
        assert_eq!(
            report.successful_links(),
            vec![
                MountLink {
                    drive: DriveLetter::parse("W:").expect("drive"),
                    profile_id: Some(id_virtual.to_owned()),
                    mode: MountModeSetting::WinFsp,
                },
                MountLink {
                    drive: DriveLetter::parse("X:").expect("drive"),
                    profile_id: Some(id_web.to_owned()),
                    mode: MountModeSetting::WebClient,
                },
            ]
        );
        assert!(report.removal_ids().is_empty());
        assert!(report.drives.is_ok() && report.profiles.is_ok());
    }

    #[test]
    fn auto_phase_with_empty_snapshot_never_mounts_anything() {
        let core = FakeCore {
            profiles: vec![],
            mount_failures: vec![],
            calls: std::cell::RefCell::new(Vec::new()),
            drives: vec![],
        };
        let report = run_auto_remount_phase(&core, &[]);
        assert!(report.outcomes.is_empty());
        assert!(core.calls.borrow().is_empty());
        assert!(report.removal_ids().is_empty());
        assert!(report.successful_links().is_empty());
    }
}
