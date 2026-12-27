//! 后台工作任务、线程隔离与结果队列。
//!
//! 所有可能阻塞的 core 调用都在独立工作线程中执行；工作线程不触碰任何 HWND 的控件，
//! 只把结果放入线程安全队列，再用 PostMessageW 唤醒 UI 线程。

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
use winwebdav_core::{
    winfsp_availability, ConnectionProfile, CoreError, CoreResult, DriveInfo, DriveLetter,
    DrivePreference, MountMode, MountOutcomeV2, MountRequestV2, PasswordSource, ProfileInput,
    SecretString, ShutdownOutcome, UnmountOutcomeV2, WinFspAvailability, WinWebDavService,
};

use crate::model::WM_APP_JOB_READY;
use crate::remount::{self, AutoRemountReport};
use crate::settings::{AutoRemountEntry, MountModeSetting};

/// GUI 设置层模式 → 核心 v2 模式（一一对应，无 auto）。
pub fn core_mount_mode(mode: MountModeSetting) -> MountMode {
    match mode {
        MountModeSetting::WinFsp => MountMode::WinFsp,
        MountModeSetting::WebClient => MountMode::WebClient,
    }
}

/// 核心实际成功模式 → GUI 设置/提示层模式。
pub fn setting_mount_mode(mode: MountMode) -> MountModeSetting {
    match mode {
        MountMode::WinFsp => MountModeSetting::WinFsp,
        MountMode::WebClient => MountModeSetting::WebClient,
    }
}

/// 后台结果队列；UI 与在途工作线程共享。
pub type JobQueue = Arc<Mutex<VecDeque<JobMessage>>>;

/// 一条后台结果，携带提交时的请求序号。
pub struct JobMessage {
    pub request_id: u64,
    pub result: JobResult,
}

/// 挂载成功后，本应用在后台完成的配置/密码持久化结果。
pub enum PersistOutcome {
    /// 无需持久化（例如使用已保存密码且勾选保持不变，或未选配置且未勾选记住密码）。
    NotRequested,
    /// 新密码已通过 DPAPI 加密保存成功。
    Stored,
    /// 保存配置时密码框留空，继续使用原有已保存密码。
    KeptExisting,
    /// 勾选了记住密码但密码框为空，且没有可沿用的已保存密码；未保存任何密码。
    NoPasswordProvided,
    /// 配置已保存/已存在，但 store_password 失败；旧密文可能仍然有效。
    StoreFailed(CoreError),
    /// 挂载成功后自动保存配置失败，因而未保存密码。
    ConfigSaveFailed(CoreError),
    /// 未勾选记住密码：已尝试清除所选配置的旧密文。
    Forgotten {
        error: Option<CoreError>,
        had_saved_password: bool,
    },
}

/// 一次连接任务的完整后台结果。
pub struct ConnectSuccess {
    pub outcome: MountOutcomeV2,
    /// UI 是否已就 HTTP 风险取得用户确认（仅此时为 true）。
    pub confirmed_http: bool,
    /// 本次挂载是否使用所选配置的已保存密码。
    pub used_saved_password: bool,
    /// 本次实际成功挂载使用的模式（取 core mount_v2 返回的实际 mode；失败不切换）。
    pub actual_mode: MountModeSetting,
    /// 提交时表单选中的配置 id（临时连接为 None；新配置自动保存后的真实 id 见 saved_profile）。
    pub profile_id: Option<String>,
    pub persistence: PersistOutcome,
    /// 挂载成功后自动保存配置时，save_profile 返回的最终配置。
    pub saved_profile: Option<ConnectionProfile>,
    pub drives: CoreResult<Vec<DriveInfo>>,
    pub profiles: CoreResult<Vec<ConnectionProfile>>,
}

/// 一次保存配置任务的完整后台结果。
pub struct SaveSuccess {
    /// save_profile 返回的最终配置（has_saved_password 已按后续步骤更新）。
    pub profile: ConnectionProfile,
    pub persistence: PersistOutcome,
    pub profiles: CoreResult<Vec<ConnectionProfile>>,
}

/// 后台任务结果。大对象装箱，避免枚举各分支尺寸差异过大。
pub enum JobResult {
    Refresh {
        drives: CoreResult<Vec<DriveInfo>>,
        profiles: CoreResult<Vec<ConnectionProfile>>,
        winfsp: WinFspAvailability,
    },
    Connect {
        mount: CoreResult<Box<ConnectSuccess>>,
    },
    Save {
        save: CoreResult<Box<SaveSuccess>>,
    },
    Delete {
        id: String,
        outcome: CoreResult<()>,
        profiles: CoreResult<Vec<ConnectionProfile>>,
    },
    Unmount {
        outcome: CoreResult<UnmountOutcomeV2>,
        drives: CoreResult<Vec<DriveInfo>>,
    },
    /// 显式安全退出：后台调用 core shutdown()，仅在 clean 后由 UI 线程清理记录并销毁窗口。
    Shutdown {
        outcome: CoreResult<ShutdownOutcome>,
    },
    /// 启动到托盘的 5C 自动重挂后台阶段报告（t6 过渡实现，见 remount::run_auto_remount_phase）。
    AutoRemount {
        report: Box<AutoRemountReport>,
    },
    /// 工作线程内发生 panic，已被捕获并转换为可读错误。
    InternalFailure,
}

/// 连接任务提交时的表单快照（密码只保存在 SecretString 中）。
pub struct ConnectRequest {
    pub profile_id: Option<String>,
    pub name: String,
    pub url: String,
    pub drive_preference: DrivePreference,
    pub username: String,
    pub password: SecretString,
    pub password_nonempty: bool,
    pub remember: bool,
    pub allow_http: bool,
    /// 由 UI 按 ADR §10.2.4 判定：密码框留空且所选配置可沿用已保存密码。
    pub use_saved_password: bool,
    /// 所选配置在本次提交时是否原本带有已保存密码（仅用于提示是否清除了旧密文）。
    pub selected_had_saved_password: bool,
    /// 用户提交时下拉框选中的挂载方式（显式，无自动回退）。
    pub mode: MountModeSetting,
}

/// 保存配置任务提交时的表单快照。仅当勾选记住密码且密码框非空时携带新密码。
pub struct SaveRequest {
    pub profile_id: Option<String>,
    pub name: String,
    pub url: String,
    pub drive_preference: DrivePreference,
    pub username: String,
    pub remember: bool,
    pub password: Option<SecretString>,
    pub selected_had_saved_password: bool,
}

/// 在独立线程中执行一项任务，并把结果放入队列后唤醒 UI。
///
/// 线程句柄被丢弃（detached）：窗口关闭时即使后端调用仍在阻塞，进程也能正常退出。
/// 工作线程内 panic 会被捕获为 JobResult::InternalFailure，不会拖垮进程。
pub fn spawn_job<F>(
    hwnd_addr: usize,
    alive: Arc<AtomicBool>,
    queue: JobQueue,
    request_id: u64,
    service: Arc<WinWebDavService>,
    work: F,
) -> std::io::Result<()>
where
    F: FnOnce(Arc<WinWebDavService>) -> JobResult + Send + 'static,
{
    std::thread::Builder::new()
        .name("winwebdav-worker".to_owned())
        .spawn(move || {
            let result = match catch_unwind(AssertUnwindSafe(|| work(service))) {
                Ok(result) => result,
                Err(_) => JobResult::InternalFailure,
            };
            {
                // 结果队列的锁只在极短的入队/出队期间持有；若曾中毒仍继续使用，避免结果丢失。
                let mut guard = match queue.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => poisoned.into_inner(),
                };
                guard.push_back(JobMessage { request_id, result });
            }
            if alive.load(Ordering::Acquire) {
                // SAFETY: hwnd_addr 来自 UI 线程上的主窗口；窗口若已销毁，PostMessageW 只返回失败。
                // 这里不解引用窗口指针，也不从工作线程访问任何控件。
                let _ = unsafe { PostMessageW(hwnd_addr as HWND, WM_APP_JOB_READY, 0, 0) };
            }
        })
        .map(|_handle| ())
}

/// 刷新统一驱动器视图（自有 WinFsp 虚拟盘 + WNet 映射）、已保存配置与 WinFsp 可用性（只读）。
pub fn refresh(service: &WinWebDavService) -> JobResult {
    let drives = service.list_drives();
    let profiles = service.list_profiles();
    let winfsp = winfsp_availability();
    JobResult::Refresh {
        drives,
        profiles,
        winfsp,
    }
}

/// 执行挂载；仅在挂载成功后按 ADR §10.2.4 保存配置/密码或清除旧密文，并刷新两个列表。
pub fn connect(service: &WinWebDavService, request: ConnectRequest) -> JobResult {
    let ConnectRequest {
        profile_id,
        name,
        url,
        drive_preference,
        username,
        password,
        password_nonempty,
        remember,
        allow_http,
        use_saved_password,
        selected_had_saved_password,
        mode,
    } = request;

    // 勾选记住密码且本次是新的非空密码输入时才需要保留一份用于挂载成功后的保存。
    let secret_for_store = if remember && !use_saved_password && password_nonempty {
        Some(password.clone())
    } else {
        None
    };

    let password_source = if use_saved_password {
        // 留空沿用已保存密码：立刻释放密码框读到的空 SecretString，只传配置 id。
        drop(password);
        match profile_id.as_deref() {
            Some(id) => PasswordSource::Saved {
                profile_id: id.to_owned(),
            },
            // 正常流程不会发生（use_saved_password 仅在有选中配置时为真）；保守回退为空密码。
            None => PasswordSource::Inline(SecretString::new(String::new())),
        }
    } else {
        PasswordSource::Inline(password)
    };

    // v2：严格按用户所选 mode 调用 mount_v2；WinFsp 失败不回退 WebClient，反之亦然。
    let mount_request = MountRequestV2 {
        url: url.clone(),
        drive: match drive_preference {
            DrivePreference::Auto => None,
            DrivePreference::Fixed(letter) => Some(letter),
        },
        username: username.clone(),
        password: password_source,
        allow_http,
        mode: core_mount_mode(mode),
    };

    let outcome = match service.mount_v2(&mount_request) {
        Ok(outcome) => outcome,
        Err(error) => return JobResult::Connect { mount: Err(error) },
    };
    // 挂载请求（含密码来源副本）不再需要，尽早释放并清零。
    drop(mount_request);

    let mut saved_profile: Option<ConnectionProfile> = None;
    let persistence = if remember {
        if let Some(secret) = secret_for_store.as_ref() {
            // 连接成功后才保存配置与新输入的密码；两步分别报告结果。
            let input = ProfileInput {
                id: profile_id.clone(),
                name,
                url: url.clone(),
                drive: drive_preference,
                username,
            };
            match service.save_profile(&input) {
                Ok(mut saved) => match service.store_password(&saved.id, secret) {
                    Ok(()) => {
                        saved.has_saved_password = true;
                        saved_profile = Some(saved);
                        PersistOutcome::Stored
                    }
                    Err(error) => {
                        saved_profile = Some(saved);
                        PersistOutcome::StoreFailed(error)
                    }
                },
                Err(error) => PersistOutcome::ConfigSaveFailed(error),
            }
        } else if use_saved_password {
            PersistOutcome::NotRequested
        } else {
            PersistOutcome::NoPasswordProvided
        }
    } else if let Some(id) = profile_id.as_deref() {
        // 用户取消勾选记住密码：挂载成功后清除该配置的旧密文。
        match service.forget_password(id) {
            Ok(()) => PersistOutcome::Forgotten {
                error: None,
                had_saved_password: selected_had_saved_password,
            },
            Err(error) => PersistOutcome::Forgotten {
                error: Some(error),
                had_saved_password: selected_had_saved_password,
            },
        }
    } else {
        PersistOutcome::NotRequested
    };
    drop(secret_for_store);

    let actual_mode = setting_mount_mode(outcome.mode);
    let drives = service.list_drives();
    let profiles = service.list_profiles();
    JobResult::Connect {
        mount: Ok(Box::new(ConnectSuccess {
            outcome,
            confirmed_http: allow_http,
            used_saved_password: use_saved_password,
            actual_mode,
            profile_id,
            persistence,
            saved_profile,
            drives,
            profiles,
        })),
    }
}

/// 保存配置（可选保存/清除密码），随后刷新配置列表。
pub fn save_profile(service: &WinWebDavService, request: SaveRequest) -> JobResult {
    let SaveRequest {
        profile_id,
        name,
        url,
        drive_preference,
        username,
        remember,
        password,
        selected_had_saved_password,
    } = request;

    let input = ProfileInput {
        id: profile_id,
        name,
        url,
        drive: drive_preference,
        username,
    };
    let mut saved = match service.save_profile(&input) {
        Ok(saved) => saved,
        Err(error) => return JobResult::Save { save: Err(error) },
    };

    let persistence = if remember {
        match password.as_ref() {
            Some(secret) => match service.store_password(&saved.id, secret) {
                Ok(()) => {
                    saved.has_saved_password = true;
                    PersistOutcome::Stored
                }
                Err(error) => PersistOutcome::StoreFailed(error),
            },
            None => {
                if saved.has_saved_password {
                    PersistOutcome::KeptExisting
                } else {
                    PersistOutcome::NoPasswordProvided
                }
            }
        }
    } else {
        match service.forget_password(&saved.id) {
            Ok(()) => {
                saved.has_saved_password = false;
                PersistOutcome::Forgotten {
                    error: None,
                    had_saved_password: selected_had_saved_password,
                }
            }
            Err(error) => PersistOutcome::Forgotten {
                error: Some(error),
                had_saved_password: selected_had_saved_password,
            },
        }
    };
    drop(password);

    let profiles = service.list_profiles();
    JobResult::Save {
        save: Ok(Box::new(SaveSuccess {
            profile: saved,
            persistence,
            profiles,
        })),
    }
}

/// 5C 后台阶段：按 ui.json 快照顺序逐项以记录的 mode 调用 core mount_v2(Saved)，
/// 失败只非阻塞报告并保留记录，绝不改用另一模式重试（阻塞网络调用只发生在本工作线程）。
pub fn auto_remount(service: &WinWebDavService, entries: Vec<AutoRemountEntry>) -> JobResult {
    let report = remount::run_auto_remount_phase(service, &entries);
    JobResult::AutoRemount {
        report: Box::new(report),
    }
}

/// 删除配置及其已保存密文，随后刷新配置列表。
pub fn delete_profile(service: &WinWebDavService, id: String) -> JobResult {
    let outcome = service.delete_profile(&id);
    let profiles = service.list_profiles();
    JobResult::Delete {
        id,
        outcome,
        profiles,
    }
}

/// v2 统一卸载本应用托管项（自有 WinFsp 虚拟盘优先，其后 WebClient 归属匹配），随后刷新统一列表。
pub fn unmount(service: &WinWebDavService, drive: DriveLetter) -> JobResult {
    let outcome = service.unmount_v2(drive);
    let drives = service.list_drives();
    JobResult::Unmount { outcome, drives }
}

/// 显式安全退出：后台调用 core shutdown()，逐项卸载本实例 ledger 的 WinFsp/WebClient 挂载。
pub fn shutdown(service: &WinWebDavService) -> JobResult {
    JobResult::Shutdown {
        outcome: service.shutdown(),
    }
}
