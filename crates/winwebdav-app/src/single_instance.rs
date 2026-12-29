//! 单实例仲裁与第二实例激活。
//!
//! 每个交互式登录会话（`Local\` 命名空间）只运行一个 GUI 主实例：
//! - 启动最早阶段创建命名互斥体；成功者是主实例，并在整个 UI 生命周期持有该句柄。
//! - 已有主实例时，普通启动（双击无参数快捷方式）不再创建第二个窗口、托盘或服务，
//!   只向主窗口投递 [`WM_APP_ACTIVATE`] 后退出；主实例复用托盘“显示主窗口”路径显示、恢复并前置。
//! - `--minimized-to-tray` 的重复调用（例如开机自启与手动启动重叠）静默退出，不把隐藏的主实例唤出。
//! - 主实例正在退出并释放互斥体时，第二实例在短时限内重试成为主实例，避免两边都退出。
//! - 单实例设施自身异常（非“已有实例/拒绝访问”）时放行启动，不让辅助机制阻断应用。

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};

use crate::model::{MAIN_WINDOW_CLASS, WM_APP_ACTIVATE};
use crate::util::to_wide;

/// 当前登录会话内唯一的 GUI 命名互斥体；`Local\` 前缀避免跨会话相互影响。
const INSTANCE_MUTEX_NAME: &str = "Local\\WinWebDAV.Gui.SingleInstance";
/// 第二实例等待主窗口出现并接受激活请求的总时限。
const HANDOFF_BUDGET: Duration = Duration::from_secs(3);
/// 主窗口尚未创建/尚未就绪时的轮询间隔。
const RETRY_INTERVAL: Duration = Duration::from_millis(25);

/// 本进程成功成为唯一主实例的凭证；Drop 时关闭命名互斥体句柄。
pub struct InstanceGuard {
    handle: HANDLE,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: handle 来自本对象唯一拥有的 CreateMutexW 成功返回值，只在此处关闭一次。
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

/// 本次启动的处理结果。
pub enum LaunchOutcome {
    /// 当前进程应继续创建 GUI；Some 为持有的单实例凭证，None 表示互斥体不可用而放行。
    RunPrimary(Option<InstanceGuard>),
    /// 已由现有主实例处理（其窗口已收到激活请求，或隐藏启动的重复调用无需处理），本进程应直接退出。
    HandledByExisting,
}

/// 启动仲裁：成为主实例，或把普通启动交给现有主实例显示窗口。
///
/// `activate_existing` 仅在用户普通启动（无 `--minimized-to-tray`）时为 true。
pub fn claim_or_activate(activate_existing: bool) -> LaunchOutcome {
    let deadline = Instant::now() + HANDOFF_BUDGET;
    loop {
        match acquire_mutex(INSTANCE_MUTEX_NAME) {
            Ok(Some(guard)) => return LaunchOutcome::RunPrimary(Some(guard)),
            // 命名互斥体不可用不是退出应用的理由：按原有方式启动，不阻断正常使用。
            Err(_) => return LaunchOutcome::RunPrimary(None),
            Ok(None) => {
                if !activate_existing {
                    return LaunchOutcome::HandledByExisting;
                }
                let Some(remaining) = remaining_until(deadline) else {
                    return LaunchOutcome::HandledByExisting;
                };
                if activate_main_window(remaining) {
                    return LaunchOutcome::HandledByExisting;
                }
                // 激活未送达：主实例可能正在退出并即将释放互斥体，立即下一轮重新仲裁。
            }
        }
    }
}

/// 尝试创建/打开命名互斥体。
/// - `Ok(Some(guard))`：本次是唯一持有者（新建了命名对象）；
/// - `Ok(None)`：同名互斥体已存在（含无权打开时，按已有实例处理）；
/// - `Err(code)`：单实例设施不可用的其它 Win32 错误。
fn acquire_mutex(name: &str) -> Result<Option<InstanceGuard>, u32> {
    let wide = to_wide(name);
    // SAFETY: wide 以 NUL 结尾且在调用期间存活；不请求初始所有权，仅用对象是否存在仲裁。
    let handle = unsafe {
        SetLastError(0);
        CreateMutexW(std::ptr::null(), 0, wide.as_ptr())
    };
    if handle.is_null() {
        // SAFETY: GetLastError 只读取刚失败调用的当前线程错误码。
        let code = unsafe { GetLastError() };
        if code == ERROR_ACCESS_DENIED {
            // 互斥体已存在但其 DACL 不允许本进程打开（例如不同完整性级别/用户）：仍不得重复启动。
            return Ok(None);
        }
        return Err(code);
    }
    // SAFETY: GetLastError 只读；CreateMutexW 成功且同名对象此前存在时返回 ERROR_ALREADY_EXISTS。
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = InstanceGuard { handle };
    if already_exists {
        // 关闭本次打开的重复句柄；主实例仍持有其句柄，命名对象保持不变。
        drop(guard);
        Ok(None)
    } else {
        Ok(Some(guard))
    }
}

/// 向现有主窗口投递激活请求，直到成功、主窗口消失或到达截止时间。
///
/// 主窗口可能仍在启动中（主实例先持有互斥体、随后才创建窗口），因此需要短暂重试。
fn activate_window(class_name: &str, deadline: Instant) -> bool {
    let class = to_wide(class_name);
    loop {
        // SAFETY: class 以 NUL 结尾且在调用期间存活；仅查找当前桌面的顶层窗口。
        let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() {
            let mut owner_pid = 0u32;
            // SAFETY: hwnd 是 system 返回的有效窗口句柄；owner_pid 为有效输出缓冲。
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut owner_pid);
            }
            // SAFETY: hwnd 有效；允许本次由用户手势启动的进程把前台让给持有该窗口的主实例进程，
            // 再非阻塞投递消息。PostMessage 返回非零表示已进入主实例消息队列，由 UI 线程自行显示/恢复。
            let posted = unsafe {
                if owner_pid != 0 {
                    let _ = AllowSetForegroundWindow(owner_pid);
                }
                PostMessageW(hwnd, WM_APP_ACTIVATE, 0, 0)
            };
            if posted != 0 {
                return true;
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep(RETRY_INTERVAL.min(deadline - now));
    }
}

fn activate_main_window(timeout: Duration) -> bool {
    activate_window(MAIN_WINDOW_CLASS, Instant::now() + timeout)
}

fn remaining_until(deadline: Instant) -> Option<Duration> {
    let now = Instant::now();
    (now < deadline).then(|| deadline - now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassExW, UnregisterClassW, MSG, PM_REMOVE, WNDCLASSEXW, WS_OVERLAPPED,
    };

    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    static TEST_ACTIVATIONS: AtomicUsize = AtomicUsize::new(0);

    fn unique_name(prefix: &str) -> String {
        format!(
            "{prefix}.{}.{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        )
    }

    #[test]
    fn second_acquire_reports_existing_and_drop_releases_name() {
        let name = format!("Local\\{}", unique_name("WinWebDAV.Test.Mutex"));
        let first = acquire_mutex(&name)
            .expect("first mutex creation")
            .expect("first caller must be primary");
        assert!(
            acquire_mutex(&name).expect("second acquire").is_none(),
            "a second process sharing the name must observe an existing instance"
        );
        drop(first);
        let again = acquire_mutex(&name)
            .expect("reacquire after release")
            .expect("name must be released together with the guard");
        drop(again);
    }

    #[test]
    fn waiting_for_missing_window_times_out() {
        let class_name = unique_name("WinWebDAV.Test.MissingWindow");
        let started = Instant::now();
        let found = activate_window(&class_name, started + Duration::from_millis(70));
        assert!(!found, "no window exists for this class");
        assert!(
            started.elapsed() >= Duration::from_millis(50),
            "activation must wait briefly for a primary window that is still starting"
        );
    }

    unsafe extern "system" fn test_window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_APP_ACTIVATE {
            TEST_ACTIVATIONS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        // SAFETY: 与窗口过程调用约定一致，转发给系统默认处理。
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    #[test]
    fn activation_request_is_posted_to_existing_window() {
        let class_name = unique_name("WinWebDAV.Test.ActivationWindow");
        let class = to_wide(&class_name);
        let title = to_wide("WinWebDAV single-instance test");
        // SAFETY: 获取本测试模块句柄，仅用于注册测试窗口类。
        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        assert!(!hinstance.is_null(), "module handle must be available");
        let window_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(test_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        // SAFETY: 类名/窗口过程在调用期间及窗口存活期间有效。
        let atom = unsafe { RegisterClassExW(&window_class) };
        assert_ne!(atom, 0, "test window class registration failed");
        // SAFETY: 所有指针有效；创建从不显示的顶层测试窗口，仅用于接收投递消息。
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null(), "test window creation failed");
        TEST_ACTIVATIONS.store(0, Ordering::SeqCst);

        let posted = activate_window(&class_name, Instant::now() + Duration::from_secs(2));
        assert!(
            posted,
            "existing window must accept the posted activation request"
        );
        // SAFETY: msg 是有效输出缓冲；同一线程的投递消息由消息队列取出并派发到测试窗口过程。
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) } != 0 {
            // SAFETY: msg 来自本线程窗口队列。
            unsafe {
                DispatchMessageW(&msg);
            }
        }
        assert_eq!(TEST_ACTIVATIONS.load(Ordering::SeqCst), 1);

        // SAFETY: hwnd 与类均由本测试创建且只清理一次。
        unsafe {
            DestroyWindow(hwnd);
            UnregisterClassW(class.as_ptr(), hinstance);
        }
    }
}
