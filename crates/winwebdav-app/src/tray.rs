//! 原生 Win32 托盘图标与弹出菜单封装（Shell_NotifyIconW / TrackPopupMenu）。
//!
//! 图标取自本 exe 内嵌的品牌资源，缺失时退回系统共享图标；不引入外部 DLL 或资源目录。
//! 提示与菜单只使用挂载状态视图模型，绝不包含账号、密码、令牌或远程 URL。所有函数只在 UI 线程调用。

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO,
    NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW,
    NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    SetMenuDefaultItem, TrackPopupMenu, HICON, HMENU, MF_CHECKED, MF_DISABLED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};
use winwebdav_core::{DriveInfo, MountMode, APP_NAME};

use crate::i18n;
use crate::model::{
    IDM_TRAY_AUTOSTART, IDM_TRAY_EXIT, IDM_TRAY_LANGUAGE_BASE, IDM_TRAY_RESTORE_ASK, IDM_TRAY_SHOW,
};
use crate::util::to_wide;

/// 托盘图标在 NOTIFYICONDATAW 中的唯一 ID。
pub const TRAY_ICON_ID: u32 = 1;

/// 托盘状态区在无任何驱动器时的简体中文兼容常量；运行时文案来自语言资源。
#[allow(dead_code)]
pub const NO_DRIVES_TEXT: &str = "未挂载任何盘符";
/// 托盘菜单“显示主窗口”的简体中文兼容常量。
#[allow(dead_code)]
pub const LABEL_SHOW_MAIN: &str = "显示主窗口";
/// 托盘菜单恢复每次询问的设置入口（简体中文兼容常量）。
#[allow(dead_code)]
pub const LABEL_RESTORE_ASK: &str = "关闭时每次询问";
/// 托盘菜单退出项（简体中文兼容常量）。
#[allow(dead_code)]
pub const LABEL_EXIT: &str = "退出";

/// WebClient 兼容模式（含外部 WNet 映射）的容量文案；与 ADR-0003 §6.3 一致。
/// 生产视图改用 core CapacityReport::display_text() 提供同一文案；常量保留给旧单测/兼容说明。
#[allow(dead_code)]
pub const WEB_CLIENT_UNKNOWN_CAPACITY: &str = "容量未知（WebClient 兼容模式不读取服务端配额）";

/// 托盘只读状态视图模型：盘符、模式显示名与容量真实文字。
///
/// v2 由 core list_drives 的 DriveInfo.mode / capacity.display_text 填充（真实模式与真实容量文字）；
/// 旧 web_client_unknown 保留给 WebClient 兼容模式与既有单测。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayDriveStatus {
    pub drive: String,
    pub mode: &'static str,
    pub capacity_text: String,
}

impl TrayDriveStatus {
    /// 兼容旧单测/外部 WNet 展示的辅助构造：WebClient 模式、容量未知文案。
    #[allow(dead_code)]
    pub fn web_client_unknown(drive: impl Into<String>) -> Self {
        Self {
            drive: drive.into(),
            mode: "WebClient",
            capacity_text: i18n::t("capacity.unknown.webclient").to_owned(),
        }
    }

    /// 由 core v2 统一视图项构造：模式取实际归属，容量取 CapacityReport::display_text()。
    pub fn from_drive_info(info: &DriveInfo) -> Self {
        let mode = match info.mode {
            MountMode::WinFsp => "WinFsp",
            MountMode::WebClient => "WebClient",
        };
        Self {
            drive: info.drive.to_string(),
            mode,
            capacity_text: i18n::capacity_text(info.capacity),
        }
    }
}

/// 单条状态行：盘符（模式）容量文字，例如 W:（WinFsp）容量未知（服务端未提供配额）。
pub fn format_status_line(status: &TrayDriveStatus) -> String {
    i18n::tf(
        "tray.status_line",
        &[
            ("drive", &status.drive),
            ("mode", status.mode),
            ("capacity", &status.capacity_text),
        ],
    )
}

/// 托盘菜单状态区全部行；没有任何驱动器时为当前语言的“未挂载任何盘符”。
pub fn status_lines(statuses: &[TrayDriveStatus]) -> Vec<String> {
    if statuses.is_empty() {
        vec![i18n::t("tray.no_drives").to_owned()]
    } else {
        statuses.iter().map(format_status_line).collect()
    }
}

/// 托盘提示（最多 127 个 UTF-16 单元）：含应用名与连接数量，不含账号/URL/凭据。
pub fn tooltip_text(drive_count: usize) -> String {
    if drive_count == 0 {
        i18n::tf("tray.tooltip.empty", &[("app", APP_NAME)])
    } else {
        i18n::tf(
            "tray.tooltip.connected",
            &[("app", APP_NAME), ("count", &drive_count.to_string())],
        )
    }
}

fn copy_utf16(dst: &mut [u16], text: &str) {
    let max_units = dst.len().saturating_sub(1);
    let mut written = 0usize;
    for unit in text.encode_utf16() {
        if written >= max_units {
            break;
        }
        dst[written] = unit;
        written += 1;
    }
    if let Some(slot) = dst.get_mut(written) {
        *slot = 0;
    }
}

/// 常驻通知区图标状态。added=false 时不会假装已注册，可由后续 update_tip 或 TaskbarCreated 重试。
pub struct TrayIcon {
    hwnd: HWND,
    u_id: u32,
    callback_message: u32,
    icon: HICON,
    added: bool,
    tip: String,
}

impl TrayIcon {
    /// 构造但尚未注册；hwnd 为主窗口，callback_message 为托盘回调的自定义消息。
    pub fn new(hwnd: HWND, callback_message: u32) -> Self {
        // 使用本 exe 的内嵌品牌小图标；LR_SHARED 句柄由系统缓存管理，不能 DestroyIcon。
        let icon = crate::icon::load_small_icon();
        Self {
            hwnd,
            u_id: TRAY_ICON_ID,
            callback_message,
            icon,
            added: false,
            tip: tooltip_text(0),
        }
    }

    /// 是否已成功 NIM_ADD 且尚未删除/失效。
    pub fn is_added(&self) -> bool {
        self.added
    }

    fn base_data(&self) -> NOTIFYICONDATAW {
        // SAFETY: NOTIFYICONDATAW 是纯旧式数据（全零合法）；逐个写入所需字段。
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = self.u_id;
        data
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut data = self.base_data();
        // NIF_SHOWTIP 让 Explorer 按 v4 协议使用标准提示计时；旧系统忽略该位。
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = self.callback_message;
        data.hIcon = self.icon;
        copy_utf16(&mut data.szTip, &self.tip);
        data
    }

    fn try_add(&mut self) -> bool {
        let data = self.icon_data();
        // SAFETY: data 在调用期间有效；Shell_NotifyIconW 只读取它。
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
        if added {
            // 优先使用 NOTIFYICON_VERSION_4：现代任务栏直接派发 NIN_SELECT / WM_CONTEXTMENU，
            // 避免旧协议对单击的兼容性延迟；失败时保留旧协议回调（仍由 on_tray_callback 兼容）。
            let mut version_data = self.base_data();
            version_data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            // SAFETY: version_data 有效且已 NIM_ADD；仅设置本图标实例的回调协议版本。
            let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &version_data) };
        }
        self.added = added;
        added
    }

    /// 启动时添加托盘图标（NIM_ADD）。失败只返回 false，不崩溃；TaskbarCreated/update_tip 可重试。
    pub fn install(&mut self, tip: &str) -> bool {
        self.tip = tip.to_owned();
        self.try_add()
    }

    /// 更新提示：已添加时用 NIM_MODIFY；失败（例如 Explorer 重启后旧图标丢失）则回退 NIM_ADD 重试。
    pub fn update_tip(&mut self, tip: &str) -> bool {
        self.tip = tip.to_owned();
        if self.added {
            let data = self.icon_data();
            // SAFETY: 仅修改本图标实例的提示文字。
            if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } != 0 {
                return true;
            }
            self.added = false;
        }
        self.try_add()
    }

    /// Explorer 重建任务栏后重新 NIM_ADD（带最新提示）。失败可等下次 TaskbarCreated/update_tip 重试。
    pub fn on_taskbar_created(&mut self) -> bool {
        self.added = false;
        let ok = self.try_add();
        if ok {
            // 额外一次 NIM_MODIFY 确保提示/图标为最新状态（部分 Shell 版本重建后需显式刷新）。
            let data = self.icon_data();
            // SAFETY: 图标刚成功添加；NIM_MODIFY 仅更新本实例属性，失败不影响已注册状态。
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        }
        ok
    }

    /// 删除托盘图标（NIM_DELETE）。即使 added 标志为 false 也尽力通知 Shell，随后标记未添加。
    pub fn remove(&mut self) {
        let data = self.base_data();
        // SAFETY: 仅请求移除本窗口/本 ID 的通知区图标；对不存在的图标是无害的。
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
        self.added = false;
    }

    /// 非阻塞气泡通知（NIM_MODIFY + NIF_INFO）；未添加图标或 Shell 拒绝时返回 false，不阻塞 UI。
    pub fn show_balloon(&mut self, title: &str, text: &str, warning: bool) -> bool {
        if !self.added {
            return false;
        }
        let mut data = self.base_data();
        data.uFlags = NIF_INFO;
        copy_utf16(&mut data.szInfoTitle, title);
        copy_utf16(&mut data.szInfo, text);
        data.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        // SAFETY: 仅向已注册的本图标提交信息气泡；系统异步显示，不等待用户操作。
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.remove();
    }
}

/// 拥有原生 HMENU 生命周期的托盘弹出菜单；离开作用域即 DestroyMenu。
pub struct PopupMenu {
    handle: HMENU,
}

fn append_item(menu: HMENU, id: u32, text: &str, flags: u32) -> bool {
    let wide = to_wide(text);
    // SAFETY: wide 在调用期间以 NUL 结尾；AppendMenuW 复制字符串内容而不保留指针。
    unsafe { AppendMenuW(menu, flags, id as usize, wide.as_ptr()) != 0 }
}

fn append_separator(menu: HMENU) -> bool {
    // SAFETY: 仅追加分隔线。
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) != 0 }
}

/// 追加一个真正拥有子菜单的原生弹出项；光标悬停时由系统自动展开二级菜单。
fn append_submenu(menu: HMENU, submenu: HMENU, text: &str) -> bool {
    let wide = to_wide(text);
    // SAFETY: wide 在调用期间以 NUL 结尾；成功后子菜单句柄归父菜单所有，随父菜单一起销毁。
    unsafe { AppendMenuW(menu, MF_POPUP, submenu as usize, wide.as_ptr()) != 0 }
}

/// 动态构建语言二级菜单：每个已注册语言一项，当前语言带勾选标记。
/// 新增翻译 JSON 后会自动出现在这里，无需修改菜单代码。
fn build_language_submenu(current_language: usize) -> Option<HMENU> {
    // SAFETY: CreatePopupMenu 无前置条件；空指针表示创建失败。
    let handle = unsafe { CreatePopupMenu() };
    if handle.is_null() {
        return None;
    }
    let count = i18n::locale_count();
    let mut ok = count > 0;
    for index in 0..count {
        let Some(native_name) = i18n::native_name_at(index) else {
            ok = false;
            break;
        };
        let flags = if index == current_language {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        ok = ok
            && append_item(
                handle,
                IDM_TRAY_LANGUAGE_BASE.saturating_add(index as u32),
                native_name,
                flags,
            );
        if !ok {
            break;
        }
    }
    if ok {
        Some(handle)
    } else {
        // SAFETY: 子菜单尚未挂到父菜单；创建/追加中途失败时在此释放，避免句柄泄漏。
        unsafe {
            DestroyMenu(handle);
        }
        None
    }
}

impl PopupMenu {
    /// 构建右键上下文菜单：显示主窗口（默认项）/只读挂载状态/开机自启（可勾选）/
    /// 语言二级菜单（动态语言列表，当前项勾选）/关闭时每次询问（可勾选）/退出。
    pub fn build(
        lines: &[String],
        ask_checked: bool,
        autostart_checked: bool,
        current_language: usize,
    ) -> Option<Self> {
        // SAFETY: CreatePopupMenu 无前置条件；返回空指针表示失败。
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return None;
        }
        let menu = Self { handle };
        let mut ok = append_item(
            menu.handle,
            IDM_TRAY_SHOW,
            i18n::t("tray.show_main"),
            MF_STRING,
        );
        ok = ok && append_separator(menu.handle);
        if lines.is_empty() {
            ok = ok
                && append_item(
                    menu.handle,
                    0,
                    i18n::t("tray.no_drives"),
                    MF_STRING | MF_DISABLED | MF_GRAYED,
                );
        } else {
            for line in lines {
                // 状态项只读：禁用并置灰，点击不会触发卸载或任何动作。
                ok = ok && append_item(menu.handle, 0, line, MF_STRING | MF_DISABLED | MF_GRAYED);
            }
        }
        ok = ok && append_separator(menu.handle);
        let autostart_flags = if autostart_checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        ok = ok
            && append_item(
                menu.handle,
                IDM_TRAY_AUTOSTART,
                i18n::t("tray.menu.autostart"),
                autostart_flags,
            );
        if ok {
            match build_language_submenu(current_language) {
                Some(submenu) => {
                    if !append_submenu(menu.handle, submenu, i18n::t("tray.menu.language")) {
                        // SAFETY: 追加失败时父菜单尚未接管子菜单所有权。
                        unsafe {
                            DestroyMenu(submenu);
                        }
                        ok = false;
                    }
                }
                None => ok = false,
            }
        }
        let ask_flags = if ask_checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        ok = ok
            && append_item(
                menu.handle,
                IDM_TRAY_RESTORE_ASK,
                i18n::t("tray.restore_ask"),
                ask_flags,
            );
        ok = ok && append_separator(menu.handle);
        ok = ok && append_item(menu.handle, IDM_TRAY_EXIT, i18n::t("tray.exit"), MF_STRING);
        // SAFETY: 仅标记菜单默认项；失败时菜单仍可用。
        unsafe {
            SetMenuDefaultItem(menu.handle, IDM_TRAY_SHOW, 0);
        }
        if ok {
            Some(menu)
        } else {
            None
        }
    }

    /// 原生菜单句柄，只供 TrackPopupMenu 使用；生命周期由本对象管理。
    pub fn handle(&self) -> HMENU {
        self.handle
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: handle 由 CreatePopupMenu 创建且仅在此处销毁一次。
            unsafe {
                DestroyMenu(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

/// 在鼠标位置弹出菜单并返回被选中的命令 ID（0 表示取消/未选择）。
///
/// 必须在 AppState 借用之外调用：TrackPopupMenu 的模态循环会派发消息并可能重入窗口过程。
pub fn track_popup_menu(owner: HWND, menu: &PopupMenu) -> u32 {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: point 是有效输出缓冲；GetCursorPos 失败时退回 (0,0)。
    unsafe {
        let _ = GetCursorPos(&mut point);
        // 规范要求：先置前台，菜单关闭后 PostMessage(WM_NULL) 以确保点击外部时菜单消失。
        let _ = SetForegroundWindow(owner);
    }
    // SAFETY: menu 在调用期间存活；TPM_RETURNCMD 使返回值即命令 ID，不发送 WM_COMMAND。
    let command = unsafe {
        TrackPopupMenu(
            menu.handle(),
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            0,
            owner,
            std::ptr::null(),
        )
    };
    // SAFETY: 仅向本线程窗口投递空消息唤醒菜单收尾。
    unsafe {
        let _ = PostMessageW(owner, WM_NULL, 0, 0);
    }
    command.max(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_status_shows_exact_no_drives_text() {
        assert_eq!(status_lines(&[]), vec!["未挂载任何盘符".to_owned()]);
        assert_eq!(NO_DRIVES_TEXT, "未挂载任何盘符");
    }

    #[test]
    fn current_webclient_entries_show_unknown_capacity_exact_text() {
        let statuses = vec![
            TrayDriveStatus::web_client_unknown("W:"),
            TrayDriveStatus::web_client_unknown("X:"),
        ];
        assert_eq!(
            status_lines(&statuses),
            vec![
                "W:（WebClient）容量未知（WebClient 兼容模式不读取服务端配额）".to_owned(),
                "X:（WebClient）容量未知（WebClient 兼容模式不读取服务端配额）".to_owned(),
            ]
        );
    }

    #[test]
    fn winfsp_status_lines_use_real_display_text_for_known_and_unknown() {
        let known = TrayDriveStatus {
            drive: "W:".to_owned(),
            mode: "WinFsp",
            capacity_text: "容量：总计 10.00 GiB，已用 1.00 GiB，可用 9.00 GiB".to_owned(),
        };
        let unknown = TrayDriveStatus {
            drive: "X:".to_owned(),
            mode: "WinFsp",
            capacity_text: "容量未知（服务端未提供配额）".to_owned(),
        };
        assert_eq!(
            status_lines(&[known, unknown]),
            vec![
                "W:（WinFsp）容量：总计 10.00 GiB，已用 1.00 GiB，可用 9.00 GiB".to_owned(),
                "X:（WinFsp）容量未知（服务端未提供配额）".to_owned(),
            ]
        );
    }

    #[test]
    fn tooltip_contains_app_name_and_count_but_never_credentials_or_urls() {
        let zero = tooltip_text(0);
        assert!(zero.contains("WinWebDAV"));
        assert!(zero.contains("未挂载任何盘符"));
        let some = tooltip_text(3);
        assert!(some.contains("WinWebDAV"));
        assert!(some.contains('3'));
        for text in [zero, some] {
            assert!(
                text.encode_utf16().count() < 128,
                "tip fits NOTIFYICONDATAW.szTip"
            );
            assert!(!text.contains("http"));
            assert!(!text.contains('@'));
            assert!(!text.contains("密码"));
            assert!(!text.contains("Authorization"));
        }
    }

    #[test]
    fn menu_labels_are_exact_and_contain_restore_entry() {
        assert_eq!(LABEL_SHOW_MAIN, "显示主窗口");
        assert!(LABEL_RESTORE_ASK.contains("每次询问"));
        assert_eq!(LABEL_EXIT, "退出");
        assert_eq!(TRAY_ICON_ID, 1);
    }

    #[test]
    fn copy_utf16_truncates_and_always_terminates() {
        let mut buf = [0xABCDu16; 8];
        copy_utf16(&mut buf, "WinWebDAV — 很长很长的提示文字");
        assert_eq!(buf[7], 0);
        let mut small = [0xABCDu16; 4];
        copy_utf16(&mut small, "abcdef");
        assert_eq!(&small[..4], &[b'a' as u16, b'b' as u16, b'c' as u16, 0]);
        let mut empty = [0xABCDu16; 3];
        copy_utf16(&mut empty, "");
        assert_eq!(empty[0], 0);
    }

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMenuItemCount, GetMenuItemID, GetMenuState, GetMenuStringW, GetSubMenu, MF_BYPOSITION,
    };

    struct LocaleReset;
    impl Drop for LocaleReset {
        fn drop(&mut self) {
            i18n::reset_current();
        }
    }

    fn menu_text(menu: HMENU, position: u32) -> String {
        let mut buffer = [0u16; 128];
        // SAFETY: buffer 可写且在调用期间有效；按位置读取本测试刚创建的菜单文字。
        let len = unsafe {
            GetMenuStringW(
                menu,
                position,
                buffer.as_mut_ptr(),
                buffer.len() as i32,
                MF_BYPOSITION,
            )
        };
        let len = len.max(0) as usize;
        String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
    }

    #[test]
    fn right_click_menu_has_status_autostart_dynamic_language_submenu_and_exit() {
        let _guard = LocaleReset;
        i18n::reset_current();
        let lines = vec!["W:（WinFsp）容量未知（服务端未提供配额）".to_owned()];
        let menu = PopupMenu::build(&lines, true, false, 0).expect("native popup menu");
        let handle = menu.handle();
        // SAFETY: handle 是当前测试拥有的有效 HMENU；只读查询其结构。
        unsafe {
            // 显示主窗口 / 分隔线 / 只读状态 / 分隔线 / 开机自启 / 语言 / 关闭时询问 / 分隔线 / 退出。
            assert_eq!(GetMenuItemCount(handle), 9);
            assert_eq!(GetMenuItemID(handle, 0), IDM_TRAY_SHOW);
            assert_eq!(menu_text(handle, 0), "显示主窗口");
            assert_eq!(menu_text(handle, 2), lines[0]);
            assert_eq!(GetMenuItemID(handle, 2), 0);
            assert_ne!(GetMenuState(handle, 2, MF_BYPOSITION) & MF_DISABLED, 0);
            assert_eq!(menu_text(handle, 4), "开机自启");
            assert_eq!(GetMenuItemID(handle, 4), IDM_TRAY_AUTOSTART);
            assert_eq!(GetMenuState(handle, 4, MF_BYPOSITION) & MF_CHECKED, 0);
            // 语言项是真正的弹出子菜单（悬停由系统展开），不是普通命令项。
            assert_ne!(GetMenuState(handle, 5, MF_BYPOSITION) & MF_POPUP, 0);
            assert_eq!(menu_text(handle, 5), "语言");
            let submenu = GetSubMenu(handle, 5);
            assert!(!submenu.is_null());
            assert_eq!(GetMenuItemCount(submenu), i18n::locale_count() as i32);
            let mut seen_ids = Vec::new();
            for index in 0..i18n::locale_count() {
                let id = GetMenuItemID(submenu, index as i32);
                seen_ids.push(id);
                assert_eq!(id, IDM_TRAY_LANGUAGE_BASE + index as u32);
                assert_eq!(
                    menu_text(submenu, index as u32),
                    i18n::native_name_at(index).unwrap()
                );
                let state = GetMenuState(submenu, index as u32, MF_BYPOSITION);
                if index == 0 {
                    assert_ne!(state & MF_CHECKED, 0);
                } else {
                    assert_eq!(state & MF_CHECKED, 0);
                }
            }
            assert_eq!(
                seen_ids,
                vec![IDM_TRAY_LANGUAGE_BASE, IDM_TRAY_LANGUAGE_BASE + 1]
            );
            assert_eq!(menu_text(handle, 6), "关闭时每次询问");
            assert_ne!(GetMenuState(handle, 6, MF_BYPOSITION) & MF_CHECKED, 0);
            assert_eq!(menu_text(handle, 8), "退出");
            assert_eq!(GetMenuItemID(handle, 8), IDM_TRAY_EXIT);
        }
    }

    #[test]
    fn right_click_menu_follows_selected_language_and_autostart_state() {
        let _guard = LocaleReset;
        i18n::set_locale("en-US").expect("English bundled");
        let menu = PopupMenu::build(&[], false, true, 1).expect("native popup menu");
        let handle = menu.handle();
        // SAFETY: handle 有效且仅由本测试读取。
        unsafe {
            assert_eq!(GetMenuItemCount(handle), 9);
            assert_eq!(menu_text(handle, 0), "Show main window");
            assert!(!menu_text(handle, 2)
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
            assert_eq!(menu_text(handle, 4), "Start with Windows");
            assert_ne!(GetMenuState(handle, 4, MF_BYPOSITION) & MF_CHECKED, 0);
            assert_eq!(menu_text(handle, 5), "Language");
            assert_ne!(GetMenuState(handle, 5, MF_BYPOSITION) & MF_POPUP, 0);
            let submenu = GetSubMenu(handle, 5);
            assert!(!submenu.is_null());
            assert_eq!(GetMenuItemCount(submenu), 2);
            assert_eq!(menu_text(submenu, 0), "简体中文");
            assert_eq!(menu_text(submenu, 1), "English");
            assert_eq!(GetMenuState(submenu, 0, MF_BYPOSITION) & MF_CHECKED, 0);
            assert_ne!(GetMenuState(submenu, 1, MF_BYPOSITION) & MF_CHECKED, 0);
            assert_eq!(menu_text(handle, 6), "Ask every time when closing");
            assert_eq!(GetMenuState(handle, 6, MF_BYPOSITION) & MF_CHECKED, 0);
            assert_eq!(menu_text(handle, 8), "Exit");
        }
    }

    #[test]
    fn english_tooltip_and_status_are_localized_and_never_expose_credentials() {
        let _guard = LocaleReset;
        i18n::set_locale("en-US").expect("English bundled");
        assert_eq!(status_lines(&[]), vec!["No drives mounted".to_owned()]);
        let zero = tooltip_text(0);
        let some = tooltip_text(3);
        assert_eq!(zero, "WinWebDAV — No drives mounted");
        assert_eq!(some, "WinWebDAV — Connected network drives: 3");
        for text in [zero, some] {
            assert!(text.encode_utf16().count() < 128);
            assert!(!text.contains("http") && !text.contains('@'));
        }
        let known = TrayDriveStatus {
            drive: "W:".to_owned(),
            mode: "WinFsp",
            capacity_text: i18n::capacity_text(winwebdav_core::CapacityReport::Known {
                total_bytes: 10 * 1024 * 1024 * 1024,
                free_bytes: 9 * 1024 * 1024 * 1024,
                used_bytes: 1024 * 1024 * 1024,
            }),
        };
        assert_eq!(
            status_lines(&[known]),
            vec!["W: (WinFsp) Total 10.00 GiB, used 1.00 GiB, free 9.00 GiB".to_owned()]
        );
    }
}
