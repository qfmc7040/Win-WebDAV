//! 主窗口创建、DPI 感知与消息循环。

use std::collections::VecDeque;
use std::mem::size_of;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{GetLastError, HWND, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwareness, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, PROCESS_PER_MONITOR_DPI_AWARE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetClientRect, GetMessageW, GetNextDlgTabItem,
    GetSystemMetrics, IsDialogMessageW, LoadCursorW, MessageBoxW, PostMessageW, RegisterClassExW,
    SendMessageW, SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, TranslateMessage, BM_CLICK,
    CB_GETDROPPEDSTATE, GWLP_USERDATA, IDC_ARROW, MB_ICONERROR, MB_OK, MSG, SM_CXSCREEN,
    SM_CYSCREEN, SPI_GETWORKAREA, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSEXW,
    WS_CAPTION, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_CONTROLPARENT, WS_EX_NOACTIVATE,
    WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
};
use winwebdav_core::{APP_NAME, APP_VERSION};

use crate::app::{pump_ui_actions, wnd_proc, AppState};
use crate::autostart::LaunchMode;
use crate::layout::{
    scale, Layout, DEFAULT_CLIENT_HEIGHT, DEFAULT_CLIENT_WIDTH, MIN_CLIENT_HEIGHT, MIN_CLIENT_WIDTH,
};
use crate::model;
use crate::settings::UiStore;
use crate::single_instance::{self, LaunchOutcome};
use crate::theme;
use crate::util::to_wide;
use crate::win::{self, Controls};

/// 可缩放/可最大化的主窗口样式：保留最小化、关闭与系统菜单，增加可调整边框与最大化按钮。
pub(crate) const WINDOW_STYLE: u32 = WS_OVERLAPPED
    | WS_CAPTION
    | WS_SYSMENU
    | WS_MINIMIZEBOX
    | WS_MAXIMIZEBOX
    | WS_THICKFRAME
    | WS_CLIPCHILDREN;
pub(crate) const WINDOW_EX_STYLE: u32 = WS_EX_CONTROLPARENT | WS_EX_APPWINDOW;
const WINDOW_CLASS: &str = model::MAIN_WINDOW_CLASS;

/// 在进程启动早期声明 Per-Monitor V2 DPI 感知；旧系统失败时退回 Per-Monitor。
fn enable_dpi_awareness() {
    // SAFETY: 两个 API 均只设置当前进程的 DPI 感知上下文，不访问内存或外部资源。
    let ok = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if ok == 0 {
        // 失败原因可能是系统过旧；再尝试 Windows 8.1 的接口，仍失败则保持系统默认。
        let _ = unsafe { SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE) };
    }
}

fn init_common_controls() -> Result<(), String> {
    if win::init_common_controls() {
        Ok(())
    } else {
        Err("无法初始化 Windows 公共控件（InitCommonControlsEx 失败）。".to_owned())
    }
}

fn register_window_class(
    hinstance: windows_sys::Win32::Foundation::HINSTANCE,
) -> Result<(), String> {
    let class_name = to_wide(WINDOW_CLASS);
    // 主窗口与小图标均来自本 exe 内嵌的品牌图标组；缺失时加载器退回系统共享图标。
    let (icon, icon_small) = (
        crate::icon::load_large_icon(),
        crate::icon::load_small_icon(),
    );
    // SAFETY: 光标使用系统预定义共享资源 ID，不需要释放。
    let cursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: win::CLASS_STYLE_HREDRAW_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: theme::app_background_brush(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: icon_small,
    };
    // SAFETY: class 与 class_name 在调用期间存活；窗口过程为 extern "system" 且内部捕获 panic。
    let atom = unsafe { RegisterClassExW(&class) };
    if atom == 0 {
        // SAFETY: GetLastError 仅读取当前线程的错误码。
        let code = unsafe { GetLastError() };
        return Err(format!("注册窗口类失败（Win32 错误 {code}）。"));
    }
    Ok(())
}

fn work_area() -> RECT {
    let mut work = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: work 是有效输出缓冲；失败时退回屏幕尺寸，仍给出合理位置。
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0) };
    if ok == 0 || work.right <= work.left || work.bottom <= work.top {
        work = RECT {
            left: 0,
            top: 0,
            right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
            bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
        };
    }
    work
}

/// 启动 GUI：注册窗口类、创建主窗口与控件、进入消息循环。返回 Err 表示启动失败。
pub fn run_gui() -> Result<(), String> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let launch_mode = LaunchMode::from_args(args);
    // 单实例仲裁先于任何窗口/托盘/服务初始化：普通重复启动只唤醒现有主实例并直接退出；
    // --minimized-to-tray 的重复调用静默退出。凭证随本函数返回（进程退出）自动释放。
    let _instance_guard =
        match single_instance::claim_or_activate(launch_mode == LaunchMode::Normal) {
            LaunchOutcome::RunPrimary(guard) => guard,
            LaunchOutcome::HandledByExisting => return Ok(()),
        };
    // 单实例仲裁完成后才解析数据目录并预读 ui.json：首次运行迁移只发生一次，重复实例不会触碰数据。
    // 必须在创建主窗口前读取 silent_start，才能决定是否附带 WS_EX_NOACTIVATE 并保持隐藏。
    let resolved_storage = winwebdav_core::resolve_storage().ok();
    let (store, loaded) = match &resolved_storage {
        Some(resolved) => UiStore::with_data_dir(&resolved.data_dir),
        None => UiStore::from_env(),
    };
    // 静默启动：显式 --minimized-to-tray（开机自启）始终静默；手动启动（无该参数）在
    // ui.json.silent_start=true 时同样直接常驻托盘。设置缺省为 true，显式 false 才显示主窗口。
    let effective_launch_mode = launch_mode.with_silent_setting(loaded.settings.silent_start);
    // 隐藏启动创建窗口时附带 WS_EX_NOACTIVATE，并在整个隐藏常驻期间保留该样式：
    // 不抢夺前台/不激活、不显示任务栏按钮。只有真正要显示主窗口时（普通启动/托盘失败回退/
    // 托盘双击或菜单显示）才由 win::allow_activation 去掉该位，再 ShowWindow + SetForegroundWindow。
    let create_ex_style = if effective_launch_mode == LaunchMode::MinimizedToTray {
        WINDOW_EX_STYLE | WS_EX_NOACTIVATE
    } else {
        WINDOW_EX_STYLE
    };
    enable_dpi_awareness();
    init_common_controls()?;

    // SAFETY: 传入 NULL 获取当前模块句柄。
    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if hinstance.is_null() {
        return Err("无法获取当前模块实例句柄。".to_owned());
    }
    register_window_class(hinstance)?;

    // SAFETY: GetDpiForSystem 只读；进程已声明 DPI 感知。
    let system_dpi = unsafe { GetDpiForSystem() };
    let initial_dpi = if system_dpi >= 48 { system_dpi } else { 96 };
    let work = work_area();
    let desired_cw = scale(DEFAULT_CLIENT_WIDTH, initial_dpi);
    let desired_ch = scale(DEFAULT_CLIENT_HEIGHT, initial_dpi);
    let min_cw = scale(MIN_CLIENT_WIDTH, initial_dpi);
    let min_ch = scale(MIN_CLIENT_HEIGHT, initial_dpi);
    // 初次打开期望 1000×760 DIP；若当前工作区放不下，则先按可用空间收缩客户区（不低于最小客户区），
    // 之后用户仍可自由拉伸/最大化。非客户区尺寸由带 DPI 的整窗换算得到。
    let (desired_win_w, desired_win_h) = win::window_size_for_client(
        WINDOW_STYLE,
        WINDOW_EX_STYLE,
        initial_dpi,
        desired_cw,
        desired_ch,
    );
    let overhead_w = (desired_win_w - desired_cw).max(0);
    let overhead_h = (desired_win_h - desired_ch).max(0);
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    let fit_cw = (work_w - overhead_w).clamp(min_cw, desired_cw);
    let fit_ch = (work_h - overhead_h).clamp(min_ch, desired_ch);
    let (window_w, window_h) = win::window_size_for_client(
        WINDOW_STYLE,
        WINDOW_EX_STYLE,
        initial_dpi,
        fit_cw,
        fit_ch,
    );
    let x = work.left + (work_w - window_w).max(0) / 2;
    let y = work.top + (work_h - window_h).max(0) / 2;

    let class_name = to_wide(WINDOW_CLASS);
    let title = format!("{APP_NAME} v{APP_VERSION} — WebDAV 网络驱动器");
    let title_w = to_wide(&title);
    // SAFETY: 所有指针在调用期间有效；主窗口在 UI 线程创建，尚未显示。
    let hwnd = unsafe {
        CreateWindowExW(
            create_ex_style,
            class_name.as_ptr(),
            title_w.as_ptr(),
            WINDOW_STYLE,
            x,
            y,
            window_w,
            window_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        // SAFETY: GetLastError 只读取当前线程错误码。
        let code = unsafe { GetLastError() };
        return Err(format!("创建主窗口失败（Win32 错误 {code}）。"));
    }

    // SAFETY: hwnd 是刚创建的有效窗口，GetDpiForWindow 只读。
    let window_dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if window_dpi >= 48 {
        window_dpi
    } else {
        initial_dpi
    };
    let mut client_rect: RECT = unsafe { std::mem::zeroed() };
    // SAFETY: hwnd 有效；GetClientRect 只读当前客户区尺寸（可能因工作区收缩而与期望尺寸不同）。
    unsafe {
        let _ = GetClientRect(hwnd, &mut client_rect);
    }
    let actual_cw = (client_rect.right - client_rect.left).max(1);
    let actual_ch = (client_rect.bottom - client_rect.top).max(1);
    let layout = Layout::for_client(dpi, actual_cw, actual_ch);
    let controls = win::create_controls(hwnd, hinstance, &layout);
    let queue = Arc::new(Mutex::new(VecDeque::new()));
    // 数据目录已在仲裁后解析（失败时为 None，界面仍以不可持久化的内存默认值启动并给出提示）；
    // 直接复用同一份 UiStore 与已加载设置，避免窗口样式与实际启动行为在两次读取之间不一致。
    let mut state = Box::new(AppState::new(
        hwnd,
        dpi,
        layout,
        controls,
        queue,
        effective_launch_mode,
        resolved_storage,
        store,
        loaded,
    ));
    state.initialize();
    let state_ptr = Box::into_raw(state);
    // SAFETY: 把 Box 裸指针交给窗口；WM_NCDESTROY 中取回并释放，生命周期与窗口一致。
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
    }
    // 普通启动显示主窗口；--minimized-to-tray 且托盘 NIM_ADD 成功时保持创建时的隐藏状态
    // （不调用 ShowWindow，因而没有可见任务栏按钮/前台激活），仅托盘与消息循环运行。
    // 托盘不可用时 initialize 已标记 starts_hidden=false 并给出可读提示，这里回退显示窗口。
    let starts_hidden = unsafe { (*state_ptr).starts_hidden };
    if !starts_hidden {
        // 普通窗口无 NOACTIVATE；托盘 NIM_ADD 失败回退时先去掉隐藏启动临时样式再显示。
        win::allow_activation(hwnd);
        // SAFETY: 窗口与状态均已就绪；普通启动或托盘失败回退时显示主窗口。
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
        win::set_focus(controls.url_edit);
    }
    // SAFETY: 状态指针有效且未持有其它借用；按启动模式选择 5C 后台阶段或普通只读刷新。
    unsafe {
        (*state_ptr).begin_startup_refresh();
    }

    run_message_loop(hwnd, controls, state_ptr);
    Ok(())
}

/// 消息循环前处理 Enter/Esc：Enter 默认触发“连接”，焦点在其它按钮时激活该按钮；
/// 下拉列表展开时交给 IsDialogMessageW 正常选择/收起。
fn intercept_key(
    main_hwnd: HWND,
    controls: &Controls,
    msg: &MSG,
    state_ptr: *mut AppState,
) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    // SAFETY: 主窗口存活期间 state_ptr 有效；仅在 UI 线程读取当前页枚举。
    let active_page = unsafe { (*state_ptr).active_page };
    let focus = win::focus();
    let combo_dropped = (focus == controls.profile_combo
        || focus == controls.drive_combo
        || focus == controls.mode_combo)
        && unsafe { SendMessageW(focus, CB_GETDROPPEDSTATE, 0, 0) } != 0;
    if msg.wParam == VK_TAB as usize && focus == controls.about_detail {
        // 只读多行 EDIT 会把 Tab 当成输入字符而不交出焦点；用对话框管理器在当前可见页的
        // Tab 顺序中找下一个/上一个控件：隐藏页无 WS_VISIBLE 会被跳过，不误入其他页。
        // SAFETY: main_hwnd/focus 有效；GetKeyState 只读本线程键盘状态。
        let shift_down = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
        let next = unsafe { GetNextDlgTabItem(main_hwnd, focus, shift_down as i32) };
        if !next.is_null() && next != focus {
            win::set_focus(next);
        } else {
            win::set_focus(if shift_down || active_page == crate::model::Page::About {
                match active_page {
                    crate::model::Page::Home => controls.nav_home,
                    crate::model::Page::Mount => controls.nav_mount,
                    crate::model::Page::Settings => controls.nav_settings,
                    crate::model::Page::About => controls.nav_about,
                }
            } else {
                controls.nav_home
            });
        }
        return true;
    }
    if msg.wParam == VK_ESCAPE as usize {
        if combo_dropped {
            return false;
        }
        // 关于页的完整许可二级视图：Esc 先返回关于摘要；其它情况与点击关闭按钮一致。
        // SAFETY: 仅读取当前页状态并投递与返回按钮相同的 WM_COMMAND。
        if active_page == crate::model::Page::About
            && unsafe { (*state_ptr).about_license_open }
        {
            unsafe {
                let _ = PostMessageW(main_hwnd, WM_COMMAND, model::IDC_ABOUT_LICENSE_BACK as WPARAM, 0);
            }
            return true;
        }
        // SAFETY: 通过消息队列请求关闭；与点击关闭按钮走同一 WM_CLOSE 路径。
        unsafe {
            let _ = PostMessageW(main_hwnd, WM_CLOSE, 0, 0);
        }
        return true;
    }
    if msg.wParam == VK_RETURN as usize {
        if combo_dropped {
            return false;
        }
        let buttons = [
            controls.nav_home,
            controls.nav_mount,
            controls.nav_settings,
            controls.nav_about,
            controls.refresh,
            controls.disconnect,
            controls.open_explorer,
            controls.manage_profiles,
            controls.connect,
            controls.save_profile,
            controls.details_btn,
            controls.about_license_btn,
            controls.about_license_back,
            controls.radio_close_ask,
            controls.radio_close_minimize,
            controls.radio_close_exit,
        ];
        if buttons.contains(&focus) {
            if win::is_enabled(focus) {
                // SAFETY: 激活当前拥有焦点的按钮，等价于用户按下该按钮。
                unsafe {
                    SendMessageW(focus, BM_CLICK, 0, 0);
                }
            }
            return true;
        }
        if active_page == crate::model::Page::Mount && focus == controls.list {
            // 挂载页列表 Enter 快捷切换到所选盘，绝不触发隐藏的首页连接。
            // SAFETY: 向本窗口投递与按钮点击相同的 WM_COMMAND；begin_open_explorer 会再次校验归属。
            unsafe {
                let _ = PostMessageW(main_hwnd, WM_COMMAND, model::IDC_OPEN_EXPLORER as WPARAM, 0);
            }
            return true;
        }
        if active_page != crate::model::Page::Home {
            // 非首页不误触隐藏连接；闭合下拉框/单选/只读声明交给系统默认处理。
            return false;
        }
        // 首页编辑框（含密码框）、复选框、关闭的下拉框等：回车触发默认按钮“连接”。
        // 提交时控件立即被禁用，因此按住回车产生的重复 WM_KEYDOWN 不会重复调用服务。
        // SAFETY: 向主窗口投递与按钮点击相同形式的 WM_COMMAND（BN_CLICKED）。
        unsafe {
            let _ = PostMessageW(main_hwnd, WM_COMMAND, model::IDC_CONNECT as WPARAM, 0);
        }
        return true;
    }
    false
}

fn run_message_loop(main_hwnd: HWND, controls: Controls, state_ptr: *mut AppState) {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: msg 为有效输出缓冲；GetMessageW 返回 -1 表示错误，0 表示 WM_QUIT。
        let result = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if result == -1 || result == 0 {
            break;
        }
        if intercept_key(main_hwnd, &controls, &msg, state_ptr) {
            continue;
        }
        // SAFETY: IsDialogMessageW 提供 Tab/Shift+Tab 焦点遍历与下拉框键盘处理；
        // 未被其消费的消息再走标准 Translate/Dispatch。
        let handled = unsafe { IsDialogMessageW(main_hwnd, &msg) };
        if handled == 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // 窗口过程只记录托盘/关闭意图；模态对话框、弹出菜单、隐藏/恢复与统一退出
        // 在此处（Dispatch 返回后、AppState 借用之外）执行，避免模态消息循环重入造成别名。
        if pump_ui_actions(state_ptr) {
            break;
        }
    }
}

/// 启动阶段的致命错误提示（无控制台可用时仍能让用户看到原因）。
pub fn show_fatal_error(message: &str) {
    let caption = to_wide(APP_NAME);
    let text = to_wide(message);
    // SAFETY: 两个宽字符串在调用期间存活；仅显示阻塞式消息框。
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
