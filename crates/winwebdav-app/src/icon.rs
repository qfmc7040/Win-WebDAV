//! 应用自有图标与系统库存按钮图标的运行时加载。
//!
//! `WinWebDAV.exe` 的资源 ID 1（RT_GROUP_ICON）内嵌多尺寸 .ico。窗口类与托盘都从当前模块
//! 按系统大/小图标度量取帧，避免把默认 32 px 位图直接缩小到标题栏或通知区。
//! 应用自有图标均以 `LR_SHARED` 加载，由系统缓存管理，调用方不得 DestroyIcon；
//! `load_folder_icon` 返回调用方独占的系统库存图标，需在控件销毁后 DestroyIcon。

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    SHGetStockIconInfo, SHGSI_ICON, SHGSI_SMALLICON, SHSTOCKICONINFO, SIID_FOLDER,
};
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

/// 系统 Shell 提供的原生文件夹小图标，用于“选择软件数据目录”按钮。
///
/// 返回由调用方独占的 HICON；控件销毁后必须调用 DestroyIcon 释放一次。失败返回空指针。
pub fn load_folder_icon() -> HICON {
    // SAFETY: SHSTOCKICONINFO 为全零合法的 Win32 结构；cbSize 正确且调用期间有效。
    let mut info: SHSTOCKICONINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHSTOCKICONINFO>() as u32;
    // SAFETY: info 是有效输出缓冲；成功时系统把需 DestroyIcon 的库存图标写入 hIcon。
    let hr = unsafe { SHGetStockIconInfo(SIID_FOLDER, SHGSI_ICON | SHGSI_SMALLICON, &mut info) };
    if hr < 0 {
        std::ptr::null_mut()
    } else {
        info.hIcon
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    #[test]
    fn native_folder_stock_icon_loads_and_can_be_destroyed() {
        let icon = load_folder_icon();
        assert!(!icon.is_null(), "系统库存文件夹图标句柄不应为空");
        // SAFETY: icon 由 load_folder_icon 返回，测试中只销毁一次。
        unsafe {
            assert_ne!(DestroyIcon(icon), 0);
        }
    }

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
