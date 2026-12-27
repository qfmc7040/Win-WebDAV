//! 统一安全退出入口的协调器与可观测信号。
//!
//! t5 只负责入口与信号：显式退出（记住的直接关闭、对话框选择直接关闭、托盘菜单“退出”）
//! 都经 AppState::request_exit 进入同一路径，先置信号再移除托盘图标并销毁窗口。
//! t7 接入 winwebdav-core v2 的 shutdown 后，在该入口启动后台卸载，只有全部自有盘符安全卸载
//! 成功才调用 finalize_exit；失败则 abort_exit 让窗口/托盘继续运行并显示错误。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 显式退出的来源（仅用于状态/诊断，不改变安全退出语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitTrigger {
    /// 已记住 close_action=exit 时点击关闭按钮（未弹窗）。
    ConfiguredClose,
    /// 询问对话框中选择“直接关闭”（无论是否记住）。
    AskDialogChoice,
    /// 托盘菜单“退出”（不弹窗、不额外询问是否记住）。
    TrayMenu,
}

/// 可克隆的统一退出信号；请求后为 true，成功退出/放弃前可被观察。
#[derive(Debug, Clone, Default)]
pub struct ExitSignal {
    requested: Arc<AtomicBool>,
}

impl ExitSignal {
    pub fn new() -> Self {
        Self::default()
    }

    /// 触发统一退出信号。
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
    }

    /// 是否已请求退出（观察用；当前由单测与后续集成探针使用）。
    #[cfg(test)]
    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    fn clear(&self) {
        self.requested.store(false, Ordering::Release);
    }
}

/// 退出协调阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitPhase {
    Idle,
    /// 已请求退出并置信号，安全卸载/收尾进行中；拒绝重复退出或再次弹窗。
    InProgress,
    /// 安全卸载与收尾已完成，进程即将/正在结束。
    Finished,
}

/// 统一安全退出协调器：保证并发/重复的 WM_CLOSE、托盘退出不会启动第二次退出。
#[derive(Debug)]
pub struct ExitController {
    phase: ExitPhase,
    signal: ExitSignal,
    trigger: Option<ExitTrigger>,
}

impl Default for ExitController {
    fn default() -> Self {
        Self::new()
    }
}

impl ExitController {
    pub fn new() -> Self {
        Self {
            phase: ExitPhase::Idle,
            signal: ExitSignal::new(),
            trigger: None,
        }
    }

    #[cfg(test)]
    pub fn phase(&self) -> ExitPhase {
        self.phase
    }

    #[cfg(test)]
    pub fn trigger(&self) -> Option<ExitTrigger> {
        self.trigger
    }

    /// 是否已有退出在进行或完成（此期间关闭请求一律忽略）。
    pub fn is_exiting(&self) -> bool {
        self.phase != ExitPhase::Idle
    }

    /// 可克隆信号，供后续后台 shutdown 工作线程或验证探针观察。
    #[cfg(test)]
    pub fn signal(&self) -> ExitSignal {
        self.signal.clone()
    }

    /// 进入统一退出：仅首次调用返回 true 并置信号；重复调用返回 false 且不改变状态。
    pub fn begin(&mut self, trigger: ExitTrigger) -> bool {
        if self.phase != ExitPhase::Idle {
            return false;
        }
        self.phase = ExitPhase::InProgress;
        self.trigger = Some(trigger);
        self.signal.request();
        true
    }

    /// 安全退出全部完成后调用（幂等）。
    pub fn mark_finished(&mut self) {
        if self.phase == ExitPhase::InProgress {
            self.phase = ExitPhase::Finished;
        }
    }

    /// 退出失败/被取消时回滚到可继续使用状态并清除信号；仅 InProgress 可回滚。
    pub fn abort(&mut self) -> bool {
        if self.phase == ExitPhase::InProgress {
            self.phase = ExitPhase::Idle;
            self.trigger = None;
            self.signal.clear();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_state_is_idle_without_signal() {
        let controller = ExitController::new();
        assert_eq!(controller.phase(), ExitPhase::Idle);
        assert_eq!(controller.trigger(), None);
        assert!(!controller.is_exiting());
        assert!(!controller.signal().is_requested());
    }

    #[test]
    fn all_triggers_share_one_signal_and_reject_reentry() {
        for trigger in [
            ExitTrigger::ConfiguredClose,
            ExitTrigger::AskDialogChoice,
            ExitTrigger::TrayMenu,
        ] {
            let mut controller = ExitController::new();
            let observed = controller.signal();
            assert!(controller.begin(trigger));
            assert!(
                observed.is_requested(),
                "cloned signal observes the same request"
            );
            assert_eq!(controller.phase(), ExitPhase::InProgress);
            assert_eq!(controller.trigger(), Some(trigger));
            assert!(controller.is_exiting());
            assert!(
                !controller.begin(ExitTrigger::TrayMenu),
                "second exit must be refused"
            );
            assert_eq!(
                controller.trigger(),
                Some(trigger),
                "first trigger preserved"
            );
            controller.mark_finished();
            assert_eq!(controller.phase(), ExitPhase::Finished);
            assert!(observed.is_requested());
            assert!(!controller.begin(ExitTrigger::AskDialogChoice));
        }
    }

    #[test]
    fn abort_only_from_in_progress_restores_usable_state() {
        let mut controller = ExitController::new();
        assert!(!controller.abort(), "idle cannot abort");
        assert!(controller.begin(ExitTrigger::AskDialogChoice));
        assert!(controller.abort());
        assert_eq!(controller.phase(), ExitPhase::Idle);
        assert_eq!(controller.trigger(), None);
        assert!(!controller.signal().is_requested());
        assert!(!controller.is_exiting());
        assert!(
            controller.begin(ExitTrigger::TrayMenu),
            "can retry after aborted shutdown"
        );
        controller.mark_finished();
        assert!(!controller.abort(), "finished exit cannot be rolled back");
        assert_eq!(controller.phase(), ExitPhase::Finished);
    }
}
