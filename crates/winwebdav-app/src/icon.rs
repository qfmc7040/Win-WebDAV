//! 应用自有图标的运行时加载。
//!
//! `WinWebDAV.exe` 的资源 ID 1（RT_GROUP_ICON）内嵌多尺寸 .ico。窗口类与托盘都从当前模块
//! 按系统大/小图标度量取帧，避免把默认 32 px 位图直接缩小到标题栏或通知区。
//! 所有句柄均以 `LR_SHARED` 加载，由系统缓存管理，调用方不得 DestroyIcon。

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadIconW, LoadImageW, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR,
    LR_SHARED, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
};

/// `resources/app.rc` 中 `1 ICON` 定义的图标组资源 ID。
pub const APP_ICON_RESOURCE_ID: usize = 1;

fn fallback_icon() -> HICON {
    // SAFETY: IDI_APPLICATION 是系统预定义共享图标；不需要也不可 DestroyIcon。
    unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) }
}

fn load_metric_icon(metric_x: i32, metric_y: i32) -> HICON {
    // SAFETY: NULL 请求当前进程的主模块句柄；不转移所有权。
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if instance.is_null() {
        return fallback_icon();
    }
    // SAFETY: GetSystemMetrics 只读当前会话的图标尺寸。
    let (cx, cy) = unsafe { (GetSystemMetrics(metric_x), GetSystemMetrics(metric_y)) };
    // SAFETY: 资源名是 MAKEINTRESOURCEW(1) 形式的整数原子；LR_SHARED 允许系统缓存句柄，
    // 对同一资源的不同 cx/cy 请求选取或缩放出对应尺寸。
    let handle = unsafe {
        LoadImageW(
            instance,
            APP_ICON_RESOURCE_ID as *const u16,
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR | LR_SHARED,
        )
    };
    if handle.is_null() {
        // 资源缺失时退回系统默认图标，主窗口与托盘仍可创建。
        fallback_icon()
    } else {
        handle
    }
}

/// 当前进程嵌入的大图标（标题栏、任务切换与任务栏使用；随系统 DPI 取 32/40/48 px 等）。
pub fn load_large_icon() -> HICON {
    load_metric_icon(SM_CXICON, SM_CYICON)
}

/// 当前进程嵌入的小图标（通知区与窗口类小图标使用；随系统 DPI 取 16/20/24 px 等）。
pub fn load_small_icon() -> HICON {
    load_metric_icon(SM_CXSMICON, SM_CYSMICON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_brand_icons_are_not_the_system_fallback() {
        let system_default = fallback_icon();
        let large = load_large_icon();
        let small = load_small_icon();
        assert!(!system_default.is_null(), "系统默认图标句柄不应为空");
        assert!(
            !large.is_null() && !small.is_null(),
            "内嵌大/小图标句柄不应为空"
        );
        assert_ne!(
            large, system_default,
            "窗口大图标应来自 exe 内嵌资源，而不是 IDI_APPLICATION"
        );
        assert_ne!(
            small, system_default,
            "托盘/标题栏小图标应来自 exe 内嵌资源，而不是 IDI_APPLICATION"
        );
    }
}
