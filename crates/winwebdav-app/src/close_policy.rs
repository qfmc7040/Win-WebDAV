//! 关闭按钮（WM_CLOSE）策略的纯逻辑：决策、记住选择、保存失败回退与恢复每次询问。
//!
//! 本模块不访问 Win32/文件系统；持久化由调用方以闭包注入（返回 true 表示已成功原子保存），
//! 因此所有分支都可在无桌面会话的离线单测中精确验证。

use crate::settings::CloseAction;

/// 原生关闭选择对话框的三个明确选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    MinimizeToTray,
    Exit,
    Cancel,
}

impl CloseChoice {
    /// 只有「最小化到托盘」与「直接关闭」可以记住；取消永远不写入记忆值。
    pub fn remember_action(self) -> Option<CloseAction> {
        match self {
            Self::MinimizeToTray => Some(CloseAction::MinimizeToTray),
            Self::Exit => Some(CloseAction::Exit),
            Self::Cancel => None,
        }
    }
}

/// 一次 WM_CLOSE 应执行的动作（在弹窗前由 close_action 与忙碌状态决定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// 正在挂载/卸载/保存/安全退出中：不弹窗、不隐藏、不退出、不并发启动第二次退出。
    IgnoreBusy,
    /// 不弹窗，直接隐藏到托盘。
    MinimizeToTray,
    /// 不弹窗，直接进入统一安全退出。
    BeginExit,
    /// 显示原生任务对话框（三选项 + 记住我的选择）。
    Ask,
}

/// 对一次关闭请求的纯决策。忙碌或已在退出时优先于已配置策略。
pub fn decide_close(action: CloseAction, busy: bool, exit_in_progress: bool) -> CloseDecision {
    if busy || exit_in_progress {
        return CloseDecision::IgnoreBusy;
    }
    match action {
        CloseAction::Ask => CloseDecision::Ask,
        CloseAction::MinimizeToTray => CloseDecision::MinimizeToTray,
        CloseAction::Exit => CloseDecision::BeginExit,
    }
}

/// 任务对话框返回值：用户选择与「记住我的选择」复选框（默认未勾选）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AskOutcome {
    pub choice: CloseChoice,
    pub remember: bool,
}

impl AskOutcome {
    pub fn new(choice: CloseChoice, remember: bool) -> Self {
        Self { choice, remember }
    }

    /// Esc / 关闭对话框的保守结果：取消且不记住（单测与调用方约定）。
    #[cfg(test)]
    pub fn cancel() -> Self {
        Self {
            choice: CloseChoice::Cancel,
            remember: false,
        }
    }
}

/// 应用对话框结果后应执行的本次动作与保存结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedClose {
    /// 本次要执行的动作（即使记住保存失败也照常执行，取消除外）。
    pub choice: CloseChoice,
    /// 是否已成功把所选动作持久化为下次的记忆值。
    pub remembered: bool,
    /// 是否尝试记住但保存失败（此时内存 close_action 已回退为 ask，本次动作仍执行）。
    pub save_failed: bool,
}

/// 关闭偏好状态机（仅持有内存中的 close_action）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosePolicy {
    action: CloseAction,
}

impl ClosePolicy {
    pub fn new(action: CloseAction) -> Self {
        Self { action }
    }

    /// 当前内存中的 close_action（也是ui.json 应持久化的值）。
    pub fn action(&self) -> CloseAction {
        self.action
    }

    /// 当前策略下对关闭请求的决策。
    pub fn decision(&self, busy: bool, exit_in_progress: bool) -> CloseDecision {
        decide_close(self.action, busy, exit_in_progress)
    }

    /// 应用任务对话框结果。
    ///
    /// persist 只在「选择最小化或直接关闭」且勾选记住时调用一次；取消时即使勾选也绝不调用。
    /// 保存成功 → 内存记忆为所选动作；保存失败 → 本次动作照常执行但内存回退 ask。
    pub fn apply_dialog_outcome<F>(&mut self, outcome: AskOutcome, persist: F) -> AppliedClose
    where
        F: FnOnce(CloseAction) -> bool,
    {
        let Some(remember_action) = outcome.choice.remember_action() else {
            // 取消：窗口保持/恢复可见，不退出、不卸载；即使勾选记住也不保存。
            return AppliedClose {
                choice: CloseChoice::Cancel,
                remembered: false,
                save_failed: false,
            };
        };
        if !outcome.remember {
            // 不勾选：本次按选择执行，close_action 保持原值（询问流程中即 ask），下次仍询问。
            return AppliedClose {
                choice: outcome.choice,
                remembered: false,
                save_failed: false,
            };
        }
        if persist(remember_action) {
            self.action = remember_action;
            AppliedClose {
                choice: outcome.choice,
                remembered: true,
                save_failed: false,
            }
        } else {
            // ADR §8.2：写入失败时内存 close_action 回退 ask；本次已选动作仍执行。
            self.action = CloseAction::Ask;
            AppliedClose {
                choice: outcome.choice,
                remembered: false,
                save_failed: true,
            }
        }
    }

    /// 「关闭时每次询问」设置入口：把 close_action 设回 ask 并原子保存。
    ///
    /// 返回是否保存成功。无论保存是否成功，内存值都恢复为 ask（保存失败时下次启动可能仍按旧文件）。
    pub fn restore_ask<F>(&mut self, persist: F) -> bool
    where
        F: FnOnce(CloseAction) -> bool,
    {
        let saved = persist(CloseAction::Ask);
        self.action = CloseAction::Ask;
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn outcome(choice: CloseChoice, remember: bool) -> AskOutcome {
        AskOutcome::new(choice, remember)
    }

    #[test]
    fn ask_default_shows_dialog() {
        let policy = ClosePolicy::new(CloseAction::Ask);
        assert_eq!(policy.action(), CloseAction::Ask);
        assert_eq!(policy.decision(false, false), CloseDecision::Ask);
    }

    #[test]
    fn remembered_minimize_hides_without_dialog() {
        let policy = ClosePolicy::new(CloseAction::MinimizeToTray);
        assert_eq!(policy.decision(false, false), CloseDecision::MinimizeToTray);
    }

    #[test]
    fn remembered_exit_begins_unified_exit_without_dialog() {
        let policy = ClosePolicy::new(CloseAction::Exit);
        assert_eq!(policy.decision(false, false), CloseDecision::BeginExit);
    }

    #[test]
    fn busy_or_exiting_never_prompts_or_restarts_exit() {
        for action in [
            CloseAction::Ask,
            CloseAction::MinimizeToTray,
            CloseAction::Exit,
        ] {
            assert_eq!(decide_close(action, true, false), CloseDecision::IgnoreBusy);
            assert_eq!(decide_close(action, false, true), CloseDecision::IgnoreBusy);
            assert_eq!(decide_close(action, true, true), CloseDecision::IgnoreBusy);
        }
    }

    #[test]
    fn cancel_never_persists_even_when_remember_checked() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let called = Cell::new(false);
        let applied = policy.apply_dialog_outcome(outcome(CloseChoice::Cancel, true), |_| {
            called.set(true);
            true
        });
        assert!(!called.get(), "cancel must not call persist");
        assert_eq!(
            applied,
            AppliedClose {
                choice: CloseChoice::Cancel,
                remembered: false,
                save_failed: false
            }
        );
        assert_eq!(policy.action(), CloseAction::Ask);
        assert_eq!(policy.decision(false, false), CloseDecision::Ask);

        // 关闭对话框（X/Esc）映射为 cancel()，同样不保存。
        let applied =
            policy.apply_dialog_outcome(AskOutcome::cancel(), |_| panic!("must not persist"));
        assert_eq!(applied.choice, CloseChoice::Cancel);
        assert_eq!(policy.action(), CloseAction::Ask);
    }

    #[test]
    fn minimize_without_remember_executes_once_and_keeps_asking() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let applied = policy
            .apply_dialog_outcome(outcome(CloseChoice::MinimizeToTray, false), |_| {
                panic!("unchecked remember must not persist")
            });
        assert_eq!(
            applied,
            AppliedClose {
                choice: CloseChoice::MinimizeToTray,
                remembered: false,
                save_failed: false
            }
        );
        assert_eq!(policy.action(), CloseAction::Ask);
        assert_eq!(
            policy.decision(false, false),
            CloseDecision::Ask,
            "next close still asks"
        );
    }

    #[test]
    fn exit_without_remember_executes_once_and_keeps_asking() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let applied = policy.apply_dialog_outcome(outcome(CloseChoice::Exit, false), |_| {
            panic!("unchecked remember must not persist")
        });
        assert_eq!(
            applied,
            AppliedClose {
                choice: CloseChoice::Exit,
                remembered: false,
                save_failed: false
            }
        );
        assert_eq!(policy.action(), CloseAction::Ask);
        assert_eq!(policy.decision(false, false), CloseDecision::Ask);
    }

    #[test]
    fn remember_minimize_persists_and_next_close_skips_dialog() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let saved = Cell::new(None);
        let applied =
            policy.apply_dialog_outcome(outcome(CloseChoice::MinimizeToTray, true), |value| {
                saved.set(Some(value));
                true
            });
        assert_eq!(saved.get(), Some(CloseAction::MinimizeToTray));
        assert_eq!(
            applied,
            AppliedClose {
                choice: CloseChoice::MinimizeToTray,
                remembered: true,
                save_failed: false
            }
        );
        assert_eq!(policy.action(), CloseAction::MinimizeToTray);
        assert_eq!(policy.decision(false, false), CloseDecision::MinimizeToTray);
    }

    #[test]
    fn remember_exit_persists_and_next_close_exits_without_dialog() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let saved = Cell::new(None);
        let applied = policy.apply_dialog_outcome(outcome(CloseChoice::Exit, true), |value| {
            saved.set(Some(value));
            true
        });
        assert_eq!(saved.get(), Some(CloseAction::Exit));
        assert_eq!(
            applied,
            AppliedClose {
                choice: CloseChoice::Exit,
                remembered: true,
                save_failed: false
            }
        );
        assert_eq!(policy.action(), CloseAction::Exit);
        assert_eq!(policy.decision(false, false), CloseDecision::BeginExit);
    }

    #[test]
    fn remember_save_failure_falls_back_to_ask_but_still_executes_current_choice() {
        for (choice, expected_action) in [
            (CloseChoice::MinimizeToTray, CloseAction::MinimizeToTray),
            (CloseChoice::Exit, CloseAction::Exit),
        ] {
            let mut policy = ClosePolicy::new(CloseAction::Ask);
            let saved = Cell::new(None);
            let applied = policy.apply_dialog_outcome(outcome(choice, true), |value| {
                saved.set(Some(value));
                false
            });
            assert_eq!(
                saved.get(),
                Some(expected_action),
                "attempted to persist the chosen action"
            );
            assert_eq!(applied.choice, choice, "current action still executes");
            assert!(!applied.remembered);
            assert!(applied.save_failed);
            assert_eq!(
                policy.action(),
                CloseAction::Ask,
                "memory falls back to ask"
            );
            assert_eq!(policy.decision(false, false), CloseDecision::Ask);
        }
    }

    #[test]
    fn restore_ask_from_remembered_actions_persists_and_reshows_dialog() {
        for initial in [CloseAction::MinimizeToTray, CloseAction::Exit] {
            let mut policy = ClosePolicy::new(initial);
            let saved = Cell::new(None);
            let ok = policy.restore_ask(|value| {
                saved.set(Some(value));
                true
            });
            assert!(ok);
            assert_eq!(saved.get(), Some(CloseAction::Ask));
            assert_eq!(policy.action(), CloseAction::Ask);
            assert_eq!(policy.decision(false, false), CloseDecision::Ask);
        }
    }

    #[test]
    fn restore_ask_when_already_ask_still_saves_explicitly() {
        let mut policy = ClosePolicy::new(CloseAction::Ask);
        let saved = Cell::new(None);
        assert!(policy.restore_ask(|value| {
            saved.set(Some(value));
            true
        }));
        assert_eq!(saved.get(), Some(CloseAction::Ask));
        assert_eq!(policy.action(), CloseAction::Ask);
    }

    #[test]
    fn restore_ask_save_failure_keeps_memory_ask_and_reports_failure() {
        let mut policy = ClosePolicy::new(CloseAction::Exit);
        let ok = policy.restore_ask(|_| false);
        assert!(!ok, "caller must show a non-blocking warning");
        assert_eq!(
            policy.action(),
            CloseAction::Ask,
            "this session still asks every time"
        );
        assert_eq!(policy.decision(false, false), CloseDecision::Ask);
    }

    #[test]
    fn only_minimize_and_exit_are_rememberable_values() {
        assert_eq!(
            CloseChoice::MinimizeToTray.remember_action(),
            Some(CloseAction::MinimizeToTray)
        );
        assert_eq!(CloseChoice::Exit.remember_action(), Some(CloseAction::Exit));
        assert_eq!(CloseChoice::Cancel.remember_action(), None);
    }
}
