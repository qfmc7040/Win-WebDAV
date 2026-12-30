//! 纯函数：把后台结果组装成可直接显示的当前语言状态消息（文本来自 i18n 资源）。
//!
//! 所有来自 core 或系统返回的动态文本都先经 sanitize_inline 处理，避免控制字符破坏多行状态区；
//! 密码明文从不进入这些消息。

use winwebdav_core::{
    ConnectionProfile, CoreError, CoreResult, DriveInfo, ErrorCode, MountMode, MountWarning,
    UnmountOutcomeV2, WinFspAvailability, WinFspUnavailableReason,
};

use crate::i18n::{self, t, tf};
use crate::jobs::{ConnectSuccess, PersistOutcome, SaveSuccess};
use crate::model::{StatusLevel, StatusUpdate};
use crate::remount::{AutoRemountOutcome, AutoRemountReport};
use crate::settings::{CloseAction, MountModeSetting, SaveError, SettingsError};
use crate::util::sanitize_inline;

fn core_msg(error: &CoreError) -> String {
    sanitize_inline(&i18n::core_error_text(error))
}

fn profile_label(name: &str) -> String {
    sanitize_inline(name)
}

/// 刷新任务状态。
pub fn format_refresh(
    drives: &CoreResult<Vec<DriveInfo>>,
    profiles: &CoreResult<Vec<ConnectionProfile>>,
) -> StatusUpdate {
    match (drives, profiles) {
        (Ok(drives), Ok(profiles)) => {
            let drive_text = if drives.is_empty() {
                t("msg.refresh.drives_none").to_owned()
            } else {
                tf(
                    "msg.refresh.drives_some",
                    &[("count", &drives.len().to_string())],
                )
            };
            StatusUpdate::new(
                StatusLevel::Normal,
                tf(
                    "msg.refresh.ok",
                    &[
                        ("drives", &drive_text),
                        ("profiles", &profiles.len().to_string()),
                    ],
                ),
            )
        }
        (Err(drive_error), Ok(profiles)) => StatusUpdate::new(
            StatusLevel::Error,
            tf(
                "msg.refresh.drive_error",
                &[
                    ("error", &core_msg(drive_error)),
                    ("profiles", &profiles.len().to_string()),
                ],
            ),
        ),
        (Ok(drives), Err(profile_error)) => StatusUpdate::new(
            StatusLevel::Error,
            tf(
                "msg.refresh.profile_error",
                &[
                    ("count", &drives.len().to_string()),
                    ("error", &core_msg(profile_error)),
                ],
            ),
        ),
        (Err(drive_error), Err(profile_error)) => StatusUpdate::new(
            StatusLevel::Error,
            tf(
                "msg.refresh.both_error",
                &[
                    ("drives", &core_msg(drive_error)),
                    ("profiles", &core_msg(profile_error)),
                ],
            ),
        ),
    }
}

/// WinFsp 2.2 可用性的只读摘要（供刷新/切换模式时状态区展示；不自动切换模式、不产生挂载副作用）。
pub fn format_winfsp_status(
    availability: &WinFspAvailability,
    selected: MountModeSetting,
) -> String {
    match availability {
        WinFspAvailability::Available { version } => tf(
            "msg.winfsp.available",
            &[("version", &sanitize_inline(version))],
        ),
        WinFspAvailability::Unavailable { reason } => {
            let detail = match reason {
                WinFspUnavailableReason::NotInstalled => t("msg.winfsp.not_installed").to_owned(),
                WinFspUnavailableReason::UnsupportedVersion { found } => tf(
                    "msg.winfsp.unsupported_version",
                    &[("found", &sanitize_inline(found))],
                ),
                WinFspUnavailableReason::LoadFailed { .. } => {
                    t("msg.winfsp.load_failed").to_owned()
                }
            };
            let hint = if selected == MountModeSetting::WinFsp {
                t("msg.winfsp.hint_winfsp")
            } else {
                t("msg.winfsp.hint_webclient")
            };
            tf(
                "msg.winfsp.unavailable",
                &[("detail", &detail), ("hint", hint)],
            )
        }
    }
}

/// 挂载失败状态（包括 core 边界判定返回 INSECURE_HTTP_NOT_ALLOWED 时的重试提示）。
pub fn format_connect_failure(error: &CoreError) -> StatusUpdate {
    let mut text = tf("msg.connect.failed", &[("error", &core_msg(error))]);
    if error.code == ErrorCode::InsecureHttpNotAllowed {
        text.push_str(t("msg.connect.http_retry_hint"));
    }
    StatusUpdate::new(StatusLevel::Error, text)
}

/// 挂载成功后的状态，包含持久化结果、HTTP 风险保留提示与列表刷新失败提示。
pub fn format_connect_success(success: &ConnectSuccess) -> StatusUpdate {
    let mut lines: Vec<String> = Vec::new();
    let mut warning = false;

    let mode = success.outcome.mode;
    lines.push(tf(
        "msg.connect.success",
        &[
            ("drive", &success.outcome.drive.to_string()),
            ("url", &sanitize_inline(&success.outcome.url)),
        ],
    ));
    lines.push(tf(
        "msg.connect.mode",
        &[("mode", i18n::mount_mode_name(mode))],
    ));
    // 容量始终来自 CapacityReport：Known 为真实配额快照，Unknown 为当前语言的明确未知文案。
    lines.push(tf(
        "msg.capacity.sentence",
        &[("capacity", &i18n::capacity_text(success.outcome.capacity))],
    ));
    match mode {
        MountMode::WinFsp => {
            if !success.outcome.capacity.is_known() {
                lines.push(t("msg.connect.capacity_unknown_hint").to_owned());
            }
        }
        MountMode::WebClient => {
            lines.push(tf(
                "msg.connect.webclient_location",
                &[("drive", &success.outcome.drive.as_char().to_string())],
            ));
        }
    }
    if success.used_saved_password {
        lines.push(t("msg.connect.used_saved_password").to_owned());
    }

    let http_risky = success.confirmed_http
        || success
            .outcome
            .warnings
            .iter()
            .any(|warning| matches!(warning, MountWarning::InsecureHttp));
    if http_risky {
        warning = true;
        let key = if mode == MountMode::WebClient {
            "msg.connect.http_warning_webclient"
        } else {
            "msg.connect.http_warning"
        };
        lines.push(t(key).to_owned());
    }

    match &success.persistence {
        PersistOutcome::NotRequested => {}
        PersistOutcome::Stored => {
            if let Some(saved) = &success.saved_profile {
                lines.push(tf(
                    "msg.connect.profile_saved_with_password",
                    &[("name", &profile_label(&saved.name))],
                ));
            } else {
                lines.push(t("msg.password.new_saved").to_owned());
            }
        }
        PersistOutcome::KeptExisting => {
            lines.push(t("msg.password.kept_existing").to_owned());
        }
        PersistOutcome::NoPasswordProvided => {
            warning = true;
            lines.push(t("msg.connect.saved_without_password").to_owned());
        }
        PersistOutcome::StoreFailed(error) => {
            warning = true;
            lines.push(tf(
                "msg.connect.save_password_failed",
                &[("error", &core_msg(error))],
            ));
        }
        PersistOutcome::ConfigSaveFailed(error) => {
            warning = true;
            lines.push(tf(
                "msg.connect.save_config_failed",
                &[("error", &core_msg(error))],
            ));
        }
        PersistOutcome::Forgotten {
            error: Some(error), ..
        } => {
            warning = true;
            lines.push(tf(
                "msg.connect.forget_failed",
                &[("error", &core_msg(error))],
            ));
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: true,
        } => {
            lines.push(t("msg.connect.forgot_old_password").to_owned());
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: false,
        } => {}
    }

    if let Err(error) = &success.drives {
        warning = true;
        lines.push(tf(
            "msg.connect.refresh_drives_failed",
            &[("error", &core_msg(error))],
        ));
    }
    if let Err(error) = &success.profiles {
        warning = true;
        lines.push(tf(
            "msg.connect.refresh_profiles_failed",
            &[("error", &core_msg(error))],
        ));
    }

    let level = if warning {
        StatusLevel::Warning
    } else {
        StatusLevel::Success
    };
    StatusUpdate::new(level, lines.join("\n"))
}

/// 显式保存配置的结果状态（配置与密码是两个可分别报告的步骤）。
pub fn format_save_success(success: &SaveSuccess) -> StatusUpdate {
    let mut lines = vec![tf(
        "msg.save.profile_saved",
        &[("name", &profile_label(&success.profile.name))],
    )];
    let mut warning = false;

    match &success.persistence {
        PersistOutcome::NotRequested => {}
        PersistOutcome::Stored => {
            lines.push(t("msg.save.password_saved").to_owned());
        }
        PersistOutcome::KeptExisting => {
            lines.push(t("msg.password.kept_existing").to_owned());
        }
        PersistOutcome::NoPasswordProvided => {
            warning = true;
            lines.push(t("msg.save.no_password_hint").to_owned());
        }
        PersistOutcome::StoreFailed(error) => {
            warning = true;
            lines.push(tf(
                "msg.save.password_failed",
                &[("error", &core_msg(error))],
            ));
        }
        PersistOutcome::ConfigSaveFailed(error) => {
            warning = true;
            lines.push(tf("msg.save.incomplete", &[("error", &core_msg(error))]));
        }
        PersistOutcome::Forgotten {
            error: Some(error), ..
        } => {
            warning = true;
            lines.push(tf("msg.save.forget_failed", &[("error", &core_msg(error))]));
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: true,
        } => {
            lines.push(t("msg.save.forgot_old_password").to_owned());
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: false,
        } => {
            lines.push(t("msg.save.no_password").to_owned());
        }
    }

    if let Err(error) = &success.profiles {
        warning = true;
        lines.push(tf(
            "msg.save.refresh_profiles_failed",
            &[("error", &core_msg(error))],
        ));
    }

    let level = if warning {
        StatusLevel::Warning
    } else {
        StatusLevel::Success
    };
    StatusUpdate::new(level, lines.join("\n"))
}

/// 删除配置成功状态。
pub fn format_delete_success(
    name: &str,
    profiles: &CoreResult<Vec<ConnectionProfile>>,
) -> StatusUpdate {
    let mut lines = vec![tf("msg.delete.success", &[("name", &profile_label(name))])];
    let mut warning = false;
    if let Err(error) = profiles {
        warning = true;
        lines.push(tf(
            "msg.delete.refresh_failed",
            &[("error", &core_msg(error))],
        ));
    }
    let level = if warning {
        StatusLevel::Warning
    } else {
        StatusLevel::Success
    };
    StatusUpdate::new(level, lines.join("\n"))
}

/// 删除配置失败状态。
pub fn format_delete_failure(error: &CoreError) -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Error,
        tf("msg.delete.failed", &[("error", &core_msg(error))]),
    )
}

/// 卸载任务的最终状态（失败时保留主错误，同时如实说明列表刷新失败）。
pub fn format_unmount(
    outcome: &CoreResult<UnmountOutcomeV2>,
    drives: &CoreResult<Vec<DriveInfo>>,
) -> StatusUpdate {
    match outcome {
        Ok(done) => {
            let mut lines = vec![tf(
                "msg.unmount.success",
                &[("drive", &done.drive.to_string())],
            )];
            let mut warning = false;
            if let Err(error) = drives {
                warning = true;
                lines.push(tf(
                    "msg.unmount.refresh_failed",
                    &[("error", &core_msg(error))],
                ));
            }
            let level = if warning {
                StatusLevel::Warning
            } else {
                StatusLevel::Success
            };
            StatusUpdate::new(level, lines.join("\n"))
        }
        Err(error) => {
            let mut text = tf("msg.unmount.failed", &[("error", &core_msg(error))]);
            if let Err(list_error) = drives {
                text.push_str(&tf(
                    "msg.unmount.refresh_also_failed",
                    &[("error", &core_msg(list_error))],
                ));
            }
            StatusUpdate::new(StatusLevel::Error, text)
        }
    }
}

/// 核心服务初始化失败。
pub fn format_init_failure(error: &CoreError) -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Error,
        tf("msg.init.failed", &[("error", &core_msg(error))]),
    )
}

/// 工作线程或其他内部意外失败。
pub fn format_internal_failure() -> StatusUpdate {
    StatusUpdate::new(StatusLevel::Error, t("msg.internal_failure"))
}

/// ui.json 损坏/非法：整份回退默认的非阻塞提示（不弹阻塞消息框，不暴露文件内容）。
pub fn format_settings_invalid(error: SettingsError) -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Warning,
        tf("msg.settings.invalid", &[("error", &error.to_string())]),
    )
}

/// APPDATA 缺失/不可用：仅内存默认值且不可持久化的非阻塞提示。
pub fn format_settings_unavailable() -> StatusUpdate {
    StatusUpdate::new(StatusLevel::Warning, t("msg.settings.unavailable"))
}

/// 勾选“记住我的选择”但原子保存失败：本次所选动作仍执行，内存回退每次询问。
pub fn format_remember_save_failure(choice: CloseAction, error: &SaveError) -> StatusUpdate {
    let consequence = t(match choice {
        CloseAction::MinimizeToTray => "msg.remember.consequence.minimize",
        CloseAction::Exit => "msg.remember.consequence.exit",
        CloseAction::Ask => "msg.remember.consequence.ask",
    });
    StatusUpdate::new(
        StatusLevel::Warning,
        tf(
            "msg.remember.failure",
            &[("error", &error.to_string()), ("consequence", consequence)],
        ),
    )
}

/// 托盘菜单“关闭时每次询问”的结果提示；保存失败时如实说明下次启动可能仍用旧值。
pub fn format_restore_ask(saved: Result<(), SaveError>) -> StatusUpdate {
    match saved {
        Ok(()) => StatusUpdate::new(StatusLevel::Info, t("msg.restore_ask.ok")),
        Err(error) => StatusUpdate::new(
            StatusLevel::Warning,
            tf("msg.restore_ask.failed", &[("error", &error.to_string())]),
        ),
    }
}

/// 非阻塞托盘气泡内容（失败/跳过项）；success 只更新状态区与托盘提示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayNotice {
    pub title: &'static str,
    pub text: String,
    pub warning: bool,
}

fn outcome_label(name: Option<&str>) -> String {
    match name {
        Some(name) => tf(
            "msg.remount.label.some",
            &[("name", &sanitize_inline(name))],
        ),
        None => t("msg.remount.label.none").to_owned(),
    }
}

/// 5C 后台阶段结束后的状态区消息：成功/跳过/失败逐项列出；失败项记录保留，另有记录落盘失败时如实追加。
pub fn format_auto_remount(
    report: &AutoRemountReport,
    record_warning: Option<&str>,
) -> StatusUpdate {
    let mut successes = 0usize;
    let mut removed = 0usize;
    let mut failures = 0usize;
    let mut details: Vec<String> = Vec::new();
    for outcome in &report.outcomes {
        match outcome {
            AutoRemountOutcome::Success {
                name, drive, mode, ..
            } => {
                successes += 1;
                details.push(tf(
                    "msg.remount.success",
                    &[
                        ("label", &outcome_label(Some(name))),
                        ("drive", &drive.to_string()),
                        ("mode", mode.display_name()),
                    ],
                ));
            }
            AutoRemountOutcome::Removed { name, reason, .. } => {
                removed += 1;
                let key = if record_warning.is_some() {
                    "msg.remount.removed_stale_cleanup_failed"
                } else {
                    "msg.remount.removed"
                };
                details.push(tf(
                    key,
                    &[
                        ("label", &outcome_label(name.as_deref())),
                        ("reason", reason.description()),
                    ],
                ));
            }
            AutoRemountOutcome::Failed {
                name,
                mode,
                failure,
                ..
            } => {
                failures += 1;
                details.push(tf(
                    "msg.remount.failed_detail",
                    &[
                        ("label", &outcome_label(name.as_deref())),
                        ("mode", mode.display_name()),
                        ("failure", &failure.summary()),
                    ],
                ));
            }
        }
    }
    let level = if failures > 0 || record_warning.is_some() {
        StatusLevel::Warning
    } else if successes > 0 {
        StatusLevel::Success
    } else if removed > 0 {
        StatusLevel::Warning
    } else {
        StatusLevel::Info
    };
    let header = if report.outcomes.is_empty() {
        t("msg.remount.header.empty").to_owned()
    } else if failures > 0 {
        tf(
            "msg.remount.header.failures",
            &[
                ("successes", &successes.to_string()),
                ("removed", &removed.to_string()),
                ("failures", &failures.to_string()),
            ],
        )
    } else if record_warning.is_some() {
        tf(
            "msg.remount.header.record_warning",
            &[
                ("successes", &successes.to_string()),
                ("removed", &removed.to_string()),
            ],
        )
    } else if removed > 0 {
        tf(
            "msg.remount.header.removed",
            &[
                ("successes", &successes.to_string()),
                ("removed", &removed.to_string()),
            ],
        )
    } else {
        tf(
            "msg.remount.header.success",
            &[("successes", &successes.to_string())],
        )
    };
    let mut text = header;
    for detail in details {
        text.push('\n');
        text.push_str(&detail);
    }
    if let Some(warning) = record_warning {
        text.push('\n');
        text.push_str(warning);
    }
    StatusUpdate::new(level, text)
}

/// 自动阶段需要托盘气泡的项：每个失败项一条（warning）；每个被跳过的项一条说明，
/// removal_persisted=false（失效记录清理落盘失败）时改为 warning 且不谎称已移除。
pub fn auto_remount_notices(
    outcomes: &[AutoRemountOutcome],
    removal_persisted: bool,
) -> Vec<TrayNotice> {
    let mut notices = Vec::new();
    for outcome in outcomes {
        match outcome {
            AutoRemountOutcome::Failed {
                name,
                mode,
                failure,
                ..
            } => notices.push(TrayNotice {
                title: t("msg.remount.notice.failed_title"),
                text: tf(
                    "msg.remount.notice.failed_text",
                    &[
                        ("label", &outcome_label(name.as_deref())),
                        ("mode", mode.display_name()),
                        ("summary", &failure.summary()),
                    ],
                ),
                warning: true,
            }),
            AutoRemountOutcome::Removed { name, reason, .. } => notices.push(TrayNotice {
                title: t("msg.remount.notice.skipped_title"),
                text: tf(
                    if removal_persisted {
                        "msg.remount.notice.removed"
                    } else {
                        "msg.remount.notice.removal_not_saved"
                    },
                    &[
                        ("label", &outcome_label(name.as_deref())),
                        ("reason", reason.description()),
                    ],
                ),
                warning: !removal_persisted,
            }),
            AutoRemountOutcome::Success { .. } => {}
        }
    }
    notices
}

/// 自动重挂记录原子保存失败时的非阻塞警告（不谎报已保存/已清理）。
pub fn format_record_save_failure(removing: bool, error: &SaveError) -> StatusUpdate {
    let consequence = t(if removing {
        "msg.remount.record_failed.consequence.remove"
    } else {
        "msg.remount.record_failed.consequence.save"
    });
    StatusUpdate::new(
        StatusLevel::Warning,
        tf(
            "msg.remount.record_failed",
            &[("error", &error.to_string()), ("consequence", consequence)],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::PersistOutcome;
    use winwebdav_core::{
        CapacityReport, CapacityUnknownReason, DriveInfo, DriveLetter, DrivePreference, MountMode,
        MountOutcomeV2,
    };

    fn err(code: ErrorCode, message: &str) -> CoreError {
        CoreError::new(code, message)
    }

    fn drive(letter: &str) -> DriveLetter {
        DriveLetter::parse(letter).expect("测试盘符合法")
    }

    fn network_drive(letter: &str, managed: bool) -> DriveInfo {
        DriveInfo {
            drive: drive(letter),
            remote_name: "https://dav.example.com/webdav".to_owned(),
            managed,
            mode: MountMode::WebClient,
            capacity: CapacityReport::Unknown {
                reason: CapacityUnknownReason::WebClientMode,
            },
        }
    }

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

    fn success(persistence: PersistOutcome, warnings: Vec<MountWarning>) -> ConnectSuccess {
        ConnectSuccess {
            outcome: MountOutcomeV2 {
                drive: drive("W:"),
                url: "https://dav.example.com/webdav".to_owned(),
                mode: MountMode::WebClient,
                warnings,
                capacity: CapacityReport::Unknown {
                    reason: CapacityUnknownReason::WebClientMode,
                },
            },
            confirmed_http: false,
            used_saved_password: false,
            actual_mode: crate::settings::MountModeSetting::WebClient,
            profile_id: None,
            persistence,
            saved_profile: None,
            drives: Ok(vec![network_drive("W:", true), network_drive("Z:", false)]),
            profiles: Ok(vec![]),
        }
    }

    #[test]
    fn refresh_reports_counts_and_both_errors() {
        let update = format_refresh(
            &Ok(vec![network_drive("W:", true), network_drive("Z:", false)]),
            &Ok(vec![profile("工作", false)]),
        );
        assert_eq!(update.level, StatusLevel::Normal);
        assert!(update.text.contains("2 个已连接"));
        assert!(update.text.contains("已保存配置 1 个"));

        let update = format_refresh(&Ok(vec![]), &Ok(vec![]));
        assert!(update.text.contains("当前没有已连接的网络驱动器"));
        assert_eq!(update.level, StatusLevel::Normal);

        let update = format_refresh(
            &Err(err(
                ErrorCode::WebClientUnavailable,
                "WebClient 服务不可用。",
            )),
            &Err(err(ErrorCode::ConfigCorrupt, "配置损坏。")),
        );
        assert_eq!(update.level, StatusLevel::Error);
        assert!(update.text.contains("WebClient 服务不可用。"));
        assert!(update.text.contains("配置损坏。"));
    }

    #[test]
    fn connect_plain_https_success_is_green() {
        let update = format_connect_success(&success(PersistOutcome::Stored, vec![]));
        assert_eq!(update.level, StatusLevel::Success);
        assert!(update
            .text
            .contains("已连接到 W:：https://dav.example.com/webdav。"));
        assert!(!update.text.contains("明文 HTTP"));
    }

    #[test]
    fn connect_http_warning_stays_visible_even_if_confirmed_or_reported() {
        let mut s = success(
            PersistOutcome::NotRequested,
            vec![MountWarning::InsecureHttp],
        );
        let update = format_connect_success(&s);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("警告：当前使用明文 HTTP"));
        s.outcome.warnings.clear();
        s.confirmed_http = true;
        let update = format_connect_success(&s);
        assert!(update.text.contains("警告：当前使用明文 HTTP"));
    }

    #[test]
    fn connect_password_save_failure_says_mounted_not_failed() {
        let mut s = success(
            PersistOutcome::StoreFailed(err(
                ErrorCode::CredentialProtectionFailed,
                "DPAPI 加密失败。",
            )),
            vec![],
        );
        s.saved_profile = Some(profile("工作", true));
        let update = format_connect_success(&s);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("已连接到 W:"));
        assert!(update
            .text
            .contains("已挂载，但保存密码失败：DPAPI 加密失败。"));
        assert!(!update.text.starts_with("连接失败"));
    }

    #[test]
    fn connect_reports_config_failure_no_password_and_forget_failure() {
        let s = success(
            PersistOutcome::ConfigSaveFailed(err(ErrorCode::InvalidProfile, "配置名称无效。")),
            vec![],
        );
        let update = format_connect_success(&s);
        assert!(update
            .text
            .contains("保存配置失败，密码未保存：配置名称无效。"));
        assert_eq!(update.level, StatusLevel::Warning);

        let s = success(PersistOutcome::NoPasswordProvided, vec![]);
        let update = format_connect_success(&s);
        assert!(update.text.contains("已挂载，但未保存密码"));
        assert_eq!(update.level, StatusLevel::Warning);

        let s = success(
            PersistOutcome::Forgotten {
                error: Some(err(ErrorCode::ConfigIo, "删除密文失败。")),
                had_saved_password: true,
            },
            vec![],
        );
        let update = format_connect_success(&s);
        assert!(update
            .text
            .contains("清除此前保存的密码失败：删除密文失败。"));
        assert_eq!(update.level, StatusLevel::Warning);

        let s = success(
            PersistOutcome::Forgotten {
                error: None,
                had_saved_password: true,
            },
            vec![],
        );
        let update = format_connect_success(&s);
        assert!(update.text.contains("清除了所选配置之前保存的密码"));
        assert_eq!(update.level, StatusLevel::Success);
    }

    #[test]
    fn connect_mount_failure_includes_http_retry_hint_only_when_relevant() {
        let update = format_connect_failure(&err(
            ErrorCode::InsecureHttpNotAllowed,
            "该地址使用明文 HTTP，需要显式允许。",
        ));
        assert_eq!(update.level, StatusLevel::Error);
        assert!(update.text.starts_with("连接失败："));
        assert!(update.text.contains("再次点击“连接”"));

        let update =
            format_connect_failure(&err(ErrorCode::AuthenticationFailed, "用户名或密码错误。"));
        assert!(!update.text.contains("再次点击“连接”"));
        assert_eq!(update.text, "连接失败：用户名或密码错误。");
    }

    #[test]
    fn save_result_keeps_partial_success_honest() {
        let s = SaveSuccess {
            profile: profile("工作", true),
            persistence: PersistOutcome::Stored,
            profiles: Ok(vec![profile("工作", true)]),
        };
        let update = format_save_success(&s);
        assert_eq!(update.level, StatusLevel::Success);
        assert!(update.text.contains("配置“工作”已保存。"));
        assert!(update.text.contains("DPAPI 加密保存"));

        let s = SaveSuccess {
            profile: profile("工作", false),
            persistence: PersistOutcome::StoreFailed(err(ErrorCode::ConfigIo, "磁盘已满。")),
            profiles: Ok(vec![]),
        };
        let update = format_save_success(&s);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("配置“工作”已保存。"));
        assert!(update.text.contains("但保存密码失败：磁盘已满。"));

        let s = SaveSuccess {
            profile: profile("新配置", false),
            persistence: PersistOutcome::NoPasswordProvided,
            profiles: Ok(vec![]),
        };
        let update = format_save_success(&s);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("未保存密码：请输入密码"));
    }

    #[test]
    fn dynamic_text_is_sanitized_and_cannot_inject_lines() {
        let mut s = success(
            PersistOutcome::StoreFailed(err(ErrorCode::Internal, "第一行\r\n伪造第二行")),
            vec![],
        );
        s.outcome.url = "https://example.com/a\n伪造行".to_owned();
        let update = format_connect_success(&s);
        assert!(!update.text.contains("伪造\n"));
        assert!(update.text.contains("第一行  伪造第二行"));
        assert!(update.text.contains("https://example.com/a 伪造行"));
    }

    #[test]
    fn delete_and_unmount_statuses_distinguish_primary_and_refresh_errors() {
        let update = format_delete_success("工作", &Ok(vec![]));
        assert_eq!(update.level, StatusLevel::Success);
        assert!(update.text.contains("已删除配置“工作”"));
        let update =
            format_delete_success("工作\r\n", &Err(err(ErrorCode::ConfigIo, "读取失败。")));
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("已删除配置“工作  ”"));
        assert!(update.text.contains("读取失败。"));

        let done = UnmountOutcomeV2 {
            drive: drive("W:"),
            mode: MountMode::WebClient,
        };
        let update = format_unmount(&Ok(done), &Ok(vec![]));
        assert_eq!(update.level, StatusLevel::Success);
        assert_eq!(update.text, "已断开 W:。");

        let update = format_unmount(
            &Err(err(ErrorCode::UnmountFailed, "驱动器正被占用。")),
            &Err(err(ErrorCode::WebClientUnavailable, "服务不可用。")),
        );
        assert_eq!(update.level, StatusLevel::Error);
        assert!(update.text.contains("断开失败：驱动器正被占用。"));
        assert!(update
            .text
            .contains("刷新网络驱动器列表也失败：服务不可用。"));
    }

    #[test]
    fn auto_remount_status_lists_success_skip_failure_without_credentials_or_urls() {
        use crate::remount::{
            AutoRemountOutcome, AutoRemountReport, RemountFailure, RemovalReason,
        };
        use crate::settings::MountModeSetting;
        let report = AutoRemountReport {
            outcomes: vec![
                AutoRemountOutcome::Success {
                    profile_id: "p_0000000000000001".to_owned(),
                    name: "工作\n伪造行".to_owned(),
                    drive: drive("W:"),
                    mode: MountModeSetting::WinFsp,
                },
                AutoRemountOutcome::Removed {
                    profile_id: "p_0000000000000002".to_owned(),
                    name: None,
                    reason: RemovalReason::ProfileMissing,
                },
                AutoRemountOutcome::Failed {
                    profile_id: "p_0000000000000003".to_owned(),
                    name: Some("个人".to_owned()),
                    mode: MountModeSetting::WebClient,
                    failure: RemountFailure::Mount(ErrorCode::NetworkError),
                },
            ],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        let update = format_auto_remount(&report, None);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update
            .text
            .starts_with("自动重挂结束：成功 1 个，跳过并清理 1 个，失败 1 个"));
        assert!(
            update
                .text
                .contains("已自动重挂“工作 伪造行”到 W:（WinFsp）。"),
            "actor name sanitized to single line: {}",
            update.text
        );
        assert!(update
            .text
            .contains("已跳过并清理配置的自动重挂记录：配置已不存在。"));
        assert!(update.text.contains("自动重挂“个人”失败（WebClient）：挂载失败：网络不可用或服务器无法连接（NETWORK_ERROR）；记录已保留。"));
        for forbidden in ["http://", "https://", "password", "dpapi", "Authorization"] {
            assert!(!update
                .text
                .to_lowercase()
                .contains(&forbidden.to_lowercase()));
        }

        let notices = auto_remount_notices(&report.outcomes, true);
        assert_eq!(
            notices.len(),
            2,
            "success has no balloon; removal + failure each have one"
        );
        assert_eq!(notices[0].title, "自动重挂已跳过");
        assert!(!notices[0].warning);
        assert!(notices[0].text.contains("配置已不存在"));
        assert_eq!(notices[1].title, "自动重挂失败");
        assert!(notices[1].warning);
        assert!(notices[1].text.contains("个人"));
        assert!(notices[1].text.contains("WebClient"));
        assert!(notices[1].text.contains("NETWORK_ERROR"));
    }

    #[test]
    fn auto_remount_status_success_and_skip_and_record_warning_levels() {
        use crate::remount::{
            AutoRemountOutcome, AutoRemountReport, RemountFailure, RemovalReason,
        };
        use crate::settings::MountModeSetting;
        let success_only = AutoRemountReport {
            outcomes: vec![AutoRemountOutcome::Success {
                profile_id: "p_0000000000000001".to_owned(),
                name: "工作".to_owned(),
                drive: drive("W:"),
                mode: MountModeSetting::WebClient,
            }],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        let update = format_auto_remount(&success_only, None);
        assert_eq!(update.level, StatusLevel::Success);
        assert!(update.text.contains("成功 1 个"));
        assert!(update.text.contains("W:（WebClient）"));
        let update = format_auto_remount(&success_only, Some("自动重挂记录保存失败（测试）"));
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("自动重挂记录保存失败（测试）"));

        let removed_only = AutoRemountReport {
            outcomes: vec![AutoRemountOutcome::Removed {
                profile_id: "p_0000000000000002".to_owned(),
                name: Some("无密码".to_owned()),
                reason: RemovalReason::NoSavedPassword,
            }],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        let update = format_auto_remount(&removed_only, None);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("未保存密码，不会自动重挂"));

        // 失效记录清理落盘失败：不得谎称已清理/已移除，状态与气泡都降为 warning。
        let warning = "自动重挂记录保存失败（测试）";
        let update = format_auto_remount(&removed_only, Some(warning));
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(
            update.text.contains("但失效记录未能从 ui.json 清理"),
            "{}",
            update.text
        );
        assert!(!update.text.contains("已跳过并清理"));
        assert!(update.text.contains(warning));
        let notices = auto_remount_notices(&removed_only.outcomes, false);
        assert_eq!(notices.len(), 1);
        assert!(notices[0].warning);
        assert!(notices[0].text.contains("未能保存清理"));
        assert!(!notices[0].text.contains("已从自动重挂记录移除"));

        let winfsp = AutoRemountReport {
            outcomes: vec![AutoRemountOutcome::Failed {
                profile_id: "p_0000000000000003".to_owned(),
                name: Some("虚拟盘".to_owned()),
                mode: MountModeSetting::WinFsp,
                failure: RemountFailure::Mount(ErrorCode::WinFspUnavailable),
            }],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        let update = format_auto_remount(&winfsp, None);
        assert_eq!(update.level, StatusLevel::Warning);
        assert!(update.text.contains("自动重挂“虚拟盘”失败（WinFsp）"));
        assert!(update.text.contains("WinFsp 2.2 不可用"));
        assert!(update.text.contains("WINFS_UNAVAILABLE"));
        assert!(update.text.contains("记录已保留"));
        assert!(!update.text.contains("尚未接入"));
        let notices = auto_remount_notices(&winfsp.outcomes, true);
        assert_eq!(notices.len(), 1);
        assert!(notices[0].warning);
        assert!(notices[0].text.contains("WinFsp"));
        assert!(notices[0].text.contains("WINFS_UNAVAILABLE"));

        let empty = AutoRemountReport {
            outcomes: vec![],
            drives: Ok(vec![]),
            profiles: Ok(vec![]),
        };
        assert_eq!(format_auto_remount(&empty, None).level, StatusLevel::Info);
    }

    #[test]
    fn record_save_failure_messages_are_honest_for_upsert_and_removal() {
        let error = SaveError::Replace(5);
        let upsert = format_record_save_failure(false, &error);
        assert_eq!(upsert.level, StatusLevel::Warning);
        assert!(upsert.text.contains("自动重挂记录保存失败"));
        assert!(upsert.text.contains("Win32 错误 5"));
        assert!(upsert.text.contains("下次登录不会自动重挂它"));
        let removal = format_record_save_failure(true, &error);
        assert_eq!(removal.level, StatusLevel::Warning);
        assert!(removal.text.contains("下次登录可能仍会尝试处理它"));
    }

    #[test]
    fn winfsp_unknown_capacity_uses_exact_text_and_explorer_hint_never_local_fallback() {
        let mut s = success(PersistOutcome::Stored, vec![]);
        s.outcome.mode = MountMode::WinFsp;
        s.outcome.capacity = CapacityReport::Unknown {
            reason: CapacityUnknownReason::NotProvided,
        };
        s.actual_mode = crate::settings::MountModeSetting::WinFsp;
        let update = format_connect_success(&s);
        assert_eq!(update.level, StatusLevel::Success);
        assert!(
            update.text.contains("挂载方式：应用内虚拟盘（WinFsp）。"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("容量未知（服务端未提供配额）。"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("为让资源管理器正常复制和上传"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("固定的兼容占位空间（约 1 PiB）"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("它不是网盘真实容量"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("实际可用空间以服务端为准"),
            "{}",
            update.text
        );
        // WinFsp 虚拟盘不经过 Explorer“网络位置”快捷方式，也不得展示 C: 回退数字。
        assert!(!update.text.contains("网络位置"), "{}", update.text);
        assert!(!update.text.contains("C:"), "{}", update.text);
        assert!(!update.text.contains("总计 0"), "{}", update.text);
    }

    #[test]
    fn winfsp_known_capacity_uses_real_display_text_without_unknown_hint() {
        let mut s = success(PersistOutcome::NotRequested, vec![]);
        s.outcome.mode = MountMode::WinFsp;
        s.outcome.capacity = CapacityReport::Known {
            total_bytes: 10 * 1024 * 1024 * 1024,
            free_bytes: 9 * 1024 * 1024 * 1024,
            used_bytes: 1024 * 1024 * 1024,
        };
        let update = format_connect_success(&s);
        assert_eq!(update.level, StatusLevel::Success);
        assert!(
            update
                .text
                .contains("容量：总计 10.00 GiB，已用 1.00 GiB，可用 9.00 GiB。"),
            "{}",
            update.text
        );
        assert!(!update.text.contains("容量未知"), "{}", update.text);
        assert!(
            !update.text.contains("资源管理器可能不显示容量条"),
            "{}",
            update.text
        );
    }

    #[test]
    fn webclient_success_keeps_v1_location_notice_and_webclient_unknown_text() {
        let update = format_connect_success(&success(PersistOutcome::Stored, vec![]));
        assert_eq!(update.level, StatusLevel::Success);
        assert!(
            update.text.contains("挂载方式：WebClient 兼容模式。"),
            "{}",
            update.text
        );
        assert!(
            update
                .text
                .contains("已在资源管理器“网络位置”中创建入口：WinWebDAV (W)。"),
            "{}",
            update.text
        );
        assert!(
            update
                .text
                .contains("容量未知（WebClient 兼容模式不读取服务端配额）。"),
            "{}",
            update.text
        );
        assert!(
            !update.text.contains("资源管理器可能不显示容量条"),
            "{}",
            update.text
        );
    }

    #[test]
    fn winfsp_availability_status_text_covers_available_unavailable_and_explicit_webclient() {
        use winwebdav_core::{WinFspAvailability, WinFspUnavailableReason};
        let available = WinFspAvailability::Available {
            version: "2.2".to_owned(),
        };
        let text = format_winfsp_status(&available, MountModeSetting::WinFsp);
        assert!(text.contains("可用（版本 2.2）"), "{text}");
        assert!(!text.contains("不可用"), "{text}");

        let missing = WinFspAvailability::Unavailable {
            reason: WinFspUnavailableReason::NotInstalled,
        };
        let text = format_winfsp_status(&missing, MountModeSetting::WinFsp);
        assert!(text.contains("不可用（未安装官方 WinFsp 2.2）"), "{text}");
        assert!(text.contains("显式切换为 WebClient 兼容模式"), "{text}");
        assert!(text.contains("不会自动回退"), "{text}");

        let old = WinFspAvailability::Unavailable {
            reason: WinFspUnavailableReason::UnsupportedVersion {
                found: "2.1".to_owned(),
            },
        };
        let text = format_winfsp_status(&old, MountModeSetting::WebClient);
        assert!(text.contains("检测到 2.1，需要官方 2.2"), "{text}");
        assert!(text.contains("当前已显式选择 WebClient 兼容模式"), "{text}");
        assert!(text.contains("不会自动切换模式"), "{text}");

        let failed = WinFspAvailability::Unavailable {
            reason: WinFspUnavailableReason::LoadFailed { win32_code: 126 },
        };
        let text = format_winfsp_status(&failed, MountModeSetting::WinFsp);
        assert!(text.contains("运行时加载失败"), "{text}");
        assert!(
            !text.contains("126"),
            "status text need not leak raw win32 code: {text}"
        );
    }
}
