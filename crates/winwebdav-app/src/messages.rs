//! 纯函数：把后台结果组装成可直接显示的中文状态消息。
//!
//! 所有来自 core 或系统返回的动态文本都先经 sanitize_inline 处理，避免控制字符破坏多行状态区；
//! 密码明文从不进入这些消息。

use winwebdav_core::{
    ConnectionProfile, CoreError, CoreResult, DriveInfo, ErrorCode, MountMode, MountWarning,
    UnmountOutcomeV2, WinFspAvailability, WinFspUnavailableReason,
};

use crate::jobs::{ConnectSuccess, PersistOutcome, SaveSuccess};
use crate::model::{StatusLevel, StatusUpdate};
use crate::remount::{AutoRemountOutcome, AutoRemountReport};
use crate::settings::{CloseAction, MountModeSetting, SaveError, SettingsError};
use crate::util::sanitize_inline;

fn core_msg(error: &CoreError) -> String {
    sanitize_inline(&error.message)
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
                "当前没有已连接的网络驱动器".to_owned()
            } else {
                format!("发现 {} 个已连接的网络驱动器", drives.len())
            };
            StatusUpdate::new(
                StatusLevel::Normal,
                format!(
                    "列表已刷新：{drive_text}；已保存配置 {} 个。",
                    profiles.len()
                ),
            )
        }
        (Err(drive_error), Ok(profiles)) => StatusUpdate::new(
            StatusLevel::Error,
            format!(
                "刷新网络驱动器失败：{}\n已保存配置 {} 个。",
                core_msg(drive_error),
                profiles.len()
            ),
        ),
        (Ok(drives), Err(profile_error)) => StatusUpdate::new(
            StatusLevel::Error,
            format!(
                "已刷新网络驱动器（{} 个），但读取已保存配置失败：{}",
                drives.len(),
                core_msg(profile_error)
            ),
        ),
        (Err(drive_error), Err(profile_error)) => StatusUpdate::new(
            StatusLevel::Error,
            format!(
                "刷新失败：\n网络驱动器：{}\n已保存配置：{}",
                core_msg(drive_error),
                core_msg(profile_error)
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
        WinFspAvailability::Available { version } => {
            format!("WinFsp 运行时：可用（版本 {}）。", sanitize_inline(version))
        }
        WinFspAvailability::Unavailable { reason } => {
            let detail = match reason {
                WinFspUnavailableReason::NotInstalled => "未安装官方 WinFsp 2.2".to_owned(),
                WinFspUnavailableReason::UnsupportedVersion { found } => format!(
                    "版本不兼容（检测到 {}，需要官方 2.2）",
                    sanitize_inline(found)
                ),
                WinFspUnavailableReason::LoadFailed { .. } => "运行时加载失败".to_owned(),
            };
            let hint = if selected == MountModeSetting::WinFsp {
                "当前选择应用内虚拟盘（WinFsp）：连接将明确报错并提示安装 WinFsp 2.2 后重试，或由您显式切换为 WebClient 兼容模式；不会自动回退。"
            } else {
                "当前已显式选择 WebClient 兼容模式，仍可正常使用 WebClient 路径；应用不会自动切换模式。"
            };
            format!("WinFsp 运行时：不可用（{detail}）。{hint}")
        }
    }
}

/// 挂载失败状态（包括 core 边界判定返回 INSECURE_HTTP_NOT_ALLOWED 时的重试提示）。
pub fn format_connect_failure(error: &CoreError) -> StatusUpdate {
    let mut text = format!("连接失败：{}", core_msg(error));
    if error.code == ErrorCode::InsecureHttpNotAllowed {
        text.push_str(
            "\n该地址使用明文 HTTP。若确认要继续，请再次点击“连接”并在风险确认中选择“是”。",
        );
    }
    StatusUpdate::new(StatusLevel::Error, text)
}

/// 挂载成功后的状态，包含持久化结果、HTTP 风险保留提示与列表刷新失败提示。
pub fn format_connect_success(success: &ConnectSuccess) -> StatusUpdate {
    let mut lines: Vec<String> = Vec::new();
    let mut warning = false;

    let mode = success.outcome.mode;
    lines.push(format!(
        "已连接到 {}：{}。",
        success.outcome.drive,
        sanitize_inline(&success.outcome.url)
    ));
    lines.push(format!("挂载方式：{}。", mode.display_name()));
    // 容量始终使用 CapacityReport::display_text()：Known 为真实配额快照，Unknown 为明确未知文案。
    lines.push(format!("{}。", success.outcome.capacity.display_text()));
    match mode {
        MountMode::WinFsp => {
            if !success.outcome.capacity.is_known() {
                lines.push(
                    "提示：容量未知时资源管理器可能不显示容量条或显示 0 字节，那不是网盘真实容量；本应用不会用本地盘容量或占位值冒充。"
                        .to_owned(),
                );
            }
        }
        MountMode::WebClient => {
            lines.push(format!(
                "已在资源管理器“网络位置”中创建入口：WinWebDAV ({})。",
                success.outcome.drive.as_char()
            ));
        }
    }
    if success.used_saved_password {
        lines.push("已使用所选配置中保存的密码（不会显示明文）。".to_owned());
    }

    let http_risky = success.confirmed_http
        || success
            .outcome
            .warnings
            .iter()
            .any(|warning| matches!(warning, MountWarning::InsecureHttp));
    if http_risky {
        warning = true;
        let text = if mode == MountMode::WebClient {
            "警告：当前使用明文 HTTP，用户名、密码与传输内容可能被窃听，且可能受系统策略限制；建议改用 HTTPS。"
        } else {
            "警告：当前使用明文 HTTP，用户名、密码与传输内容可能被窃听；建议改用 HTTPS。"
        };
        lines.push(text.to_owned());
    }

    match &success.persistence {
        PersistOutcome::NotRequested => {}
        PersistOutcome::Stored => {
            if let Some(saved) = &success.saved_profile {
                lines.push(format!(
                    "配置“{}”已保存，密码已使用当前用户 DPAPI 加密保存。",
                    profile_label(&saved.name)
                ));
            } else {
                lines.push("新输入的密码已使用当前用户 DPAPI 加密保存。".to_owned());
            }
        }
        PersistOutcome::KeptExisting => {
            lines.push("密码框留空，继续使用该配置已保存的密码。".to_owned());
        }
        PersistOutcome::NoPasswordProvided => {
            warning = true;
            lines.push("已挂载，但未保存密码：密码框为空，请输入密码后再保存配置。".to_owned());
        }
        PersistOutcome::StoreFailed(error) => {
            warning = true;
            lines.push(format!(
                "已挂载，但保存密码失败：{}。可检查后点击“保存配置”重试。",
                core_msg(error)
            ));
        }
        PersistOutcome::ConfigSaveFailed(error) => {
            warning = true;
            lines.push(format!(
                "已挂载，但保存配置失败，密码未保存：{}。请检查配置名称后点击“保存配置”重试。",
                core_msg(error)
            ));
        }
        PersistOutcome::Forgotten {
            error: Some(error), ..
        } => {
            warning = true;
            lines.push(format!(
                "已挂载，但清除此前保存的密码失败：{}。",
                core_msg(error)
            ));
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: true,
        } => {
            lines.push("已挂载，并按当前设置清除了所选配置之前保存的密码。".to_owned());
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: false,
        } => {}
    }

    if let Err(error) = &success.drives {
        warning = true;
        lines.push(format!(
            "已挂载，但刷新网络驱动器列表失败：{}。",
            core_msg(error)
        ));
    }
    if let Err(error) = &success.profiles {
        warning = true;
        lines.push(format!("刷新已保存配置列表失败：{}。", core_msg(error)));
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
    let mut lines = vec![format!(
        "配置“{}”已保存。",
        profile_label(&success.profile.name)
    )];
    let mut warning = false;

    match &success.persistence {
        PersistOutcome::NotRequested => {}
        PersistOutcome::Stored => {
            lines.push("密码已使用当前用户 DPAPI 加密保存。".to_owned());
        }
        PersistOutcome::KeptExisting => {
            lines.push("密码框留空，继续使用该配置已保存的密码。".to_owned());
        }
        PersistOutcome::NoPasswordProvided => {
            warning = true;
            lines.push("未保存密码：请输入密码后再保存，或取消勾选“记住密码”。".to_owned());
        }
        PersistOutcome::StoreFailed(error) => {
            warning = true;
            lines.push(format!(
                "但保存密码失败：{}。可检查后点击“保存配置”重试。",
                core_msg(error)
            ));
        }
        PersistOutcome::ConfigSaveFailed(error) => {
            warning = true;
            lines.push(format!("保存未完成：{}。", core_msg(error)));
        }
        PersistOutcome::Forgotten {
            error: Some(error), ..
        } => {
            warning = true;
            lines.push(format!("但清除此前保存的密码失败：{}。", core_msg(error)));
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: true,
        } => {
            lines.push("已按当前设置清除此前保存的密码；当前未保存密码。".to_owned());
        }
        PersistOutcome::Forgotten {
            error: None,
            had_saved_password: false,
        } => {
            lines.push("当前未保存密码。".to_owned());
        }
    }

    if let Err(error) = &success.profiles {
        warning = true;
        lines.push(format!("已保存配置列表刷新失败：{}。", core_msg(error)));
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
    let mut lines = vec![format!(
        "已删除配置“{}”及其已保存的密码。",
        profile_label(name)
    )];
    let mut warning = false;
    if let Err(error) = profiles {
        warning = true;
        lines.push(format!("但刷新已保存配置列表失败：{}。", core_msg(error)));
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
        format!("删除配置失败：{}", core_msg(error)),
    )
}

/// 卸载任务的最终状态（失败时保留主错误，同时如实说明列表刷新失败）。
pub fn format_unmount(
    outcome: &CoreResult<UnmountOutcomeV2>,
    drives: &CoreResult<Vec<DriveInfo>>,
) -> StatusUpdate {
    match outcome {
        Ok(done) => {
            let mut lines = vec![format!("已断开 {}。", done.drive)];
            let mut warning = false;
            if let Err(error) = drives {
                warning = true;
                lines.push(format!("但刷新网络驱动器列表失败：{}。", core_msg(error)));
            }
            let level = if warning {
                StatusLevel::Warning
            } else {
                StatusLevel::Success
            };
            StatusUpdate::new(level, lines.join("\n"))
        }
        Err(error) => {
            let mut text = format!("断开失败：{}", core_msg(error));
            if let Err(list_error) = drives {
                text.push_str(&format!(
                    "\n刷新网络驱动器列表也失败：{}",
                    core_msg(list_error)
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
        format!(
            "无法初始化核心服务：{}\n请检查用户配置目录（环境变量 APPDATA）后点击“刷新”重试。",
            core_msg(error)
        ),
    )
}

/// 工作线程或其他内部意外失败。
pub fn format_internal_failure() -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Error,
        "后台操作发生内部错误，已取消本次操作；请重试。",
    )
}

/// ui.json 损坏/非法：整份回退默认的非阻塞提示（不弹阻塞消息框，不暴露文件内容）。
pub fn format_settings_invalid(error: SettingsError) -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Warning,
        format!(
            "界面设置文件 ui.json 无效（{error}）：本次全部使用默认值（关闭时每次询问，不自动重挂任何盘符），不会自动覆盖原文件。可在托盘菜单选择“关闭时每次询问”保存合法的新设置。"
        ),
    )
}

/// APPDATA 缺失/不可用：仅内存默认值且不可持久化的非阻塞提示。
pub fn format_settings_unavailable() -> StatusUpdate {
    StatusUpdate::new(
        StatusLevel::Warning,
        "无法访问界面设置目录（APPDATA 不可用）：本次使用内存默认值（关闭时每次询问），设置更改仅本次有效、退出后不保留。".to_owned(),
    )
}

/// 勾选“记住我的选择”但原子保存失败：本次所选动作仍执行，内存回退每次询问。
pub fn format_remember_save_failure(choice: CloseAction, error: &SaveError) -> StatusUpdate {
    let consequence = match choice {
        CloseAction::MinimizeToTray => "本次仍最小化到托盘；下次点击关闭将重新询问。",
        CloseAction::Exit => "仍将尝试安全退出；下次点击关闭将重新询问。",
        CloseAction::Ask => "本次仍按您的选择执行；下次点击关闭将重新询问。",
    };
    StatusUpdate::new(
        StatusLevel::Warning,
        format!("无法保存关闭偏好（{error}）：{consequence}"),
    )
}

/// 托盘菜单“关闭时每次询问”的结果提示；保存失败时如实说明下次启动可能仍用旧值。
pub fn format_restore_ask(saved: Result<(), SaveError>) -> StatusUpdate {
    match saved {
        Ok(()) => StatusUpdate::new(
            StatusLevel::Info,
            "已将关闭行为恢复为每次询问，并已保存到界面设置。",
        ),
        Err(error) => StatusUpdate::new(
            StatusLevel::Warning,
            format!(
                "已将本次关闭行为恢复为每次询问，但保存关闭偏好失败（{error}）；下次启动时可能仍按旧设置执行。"
            ),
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
        Some(name) => format!("“{}”", sanitize_inline(name)),
        None => "配置".to_owned(),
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
                details.push(format!(
                    "已自动重挂{}到 {drive}（{}）。",
                    outcome_label(Some(name)),
                    mode.display_name()
                ));
            }
            AutoRemountOutcome::Removed { name, reason, .. } => {
                removed += 1;
                if record_warning.is_some() {
                    details.push(format!(
                        "已跳过{}：{}；但失效记录未能从 ui.json 清理。",
                        outcome_label(name.as_deref()),
                        reason.description()
                    ));
                } else {
                    details.push(format!(
                        "已跳过并清理{}的自动重挂记录：{}。",
                        outcome_label(name.as_deref()),
                        reason.description()
                    ));
                }
            }
            AutoRemountOutcome::Failed {
                name,
                mode,
                failure,
                ..
            } => {
                failures += 1;
                details.push(format!(
                    "自动重挂{}失败（{}）：{}；记录已保留。",
                    outcome_label(name.as_deref()),
                    mode.display_name(),
                    failure.summary()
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
        "自动重挂：没有需要处理的记录。".to_owned()
    } else if failures > 0 {
        format!(
            "自动重挂结束：成功 {successes} 个，跳过并清理 {removed} 个，失败 {failures} 个（失败项已保留记录，本次不再重试）。"
        )
    } else if record_warning.is_some() {
        format!("自动重挂结束：成功 {successes} 个，跳过 {removed} 个（失效记录清理未保存）。")
    } else if removed > 0 {
        format!("自动重挂结束：成功 {successes} 个，跳过并清理 {removed} 个。")
    } else {
        format!("自动重挂完成：成功 {successes} 个。")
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
                title: "自动重挂失败",
                text: format!(
                    "{}（{}）：{}",
                    outcome_label(name.as_deref()),
                    mode.display_name(),
                    failure.summary()
                ),
                warning: true,
            }),
            AutoRemountOutcome::Removed { name, reason, .. } => notices.push(TrayNotice {
                title: "自动重挂已跳过",
                text: if removal_persisted {
                    format!(
                        "{}：{}。已从自动重挂记录移除。",
                        outcome_label(name.as_deref()),
                        reason.description()
                    )
                } else {
                    format!(
                        "{}：{}。但失效记录未能保存清理，下次登录可能仍会尝试处理它。",
                        outcome_label(name.as_deref()),
                        reason.description()
                    )
                },
                warning: !removal_persisted,
            }),
            AutoRemountOutcome::Success { .. } => {}
        }
    }
    notices
}

/// 自动重挂记录原子保存失败时的非阻塞警告（不谎报已保存/已清理）。
pub fn format_record_save_failure(removing: bool, error: &SaveError) -> StatusUpdate {
    let consequence = if removing {
        "未能移除失效的自动重挂记录，下次登录可能仍会尝试处理它。"
    } else {
        "未能保存此配置的自动重挂记录，下次登录不会自动重挂它。"
    };
    StatusUpdate::new(
        StatusLevel::Warning,
        format!("自动重挂记录保存失败（{error}）：{consequence}"),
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
            update
                .text
                .contains("资源管理器可能不显示容量条或显示 0 字节"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("那不是网盘真实容量"),
            "{}",
            update.text
        );
        assert!(
            update.text.contains("不会用本地盘容量或占位值冒充"),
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
