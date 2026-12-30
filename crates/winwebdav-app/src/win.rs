//! Win32 用户界面薄封装：创建原生控件、设置字体、读写控件文本与消息框。
//!
//! 本模块不访问任何 WNet/DPAPI/状态文件；只使用 user32/gdi32/comctl32 的界面 API。

use std::path::PathBuf;

use windows_sys::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, FillRect, GetDC, RedrawWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CAPTUREBLT,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    FF_DONTCARE, FW_NORMAL, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, RDW_ALLCHILDREN,
    RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, SRCCOPY,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_LEFT, SS_NOPREFIX, SS_NOTIFY};
use windows_sys::Win32::UI::Controls::{
    TaskDialogIndirect, BST_CHECKED, BST_UNCHECKED, EM_SETCUEBANNER, ICC_LISTVIEW_CLASSES,
    INITCOMMONCONTROLSEX, LVCFMT_LEFT, LVCF_FMT, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW,
    LVM_INSERTCOLUMNW, LVM_SETCOLUMNW, LVM_SETEXTENDEDLISTVIEWSTYLE, LVS_EX_DOUBLEBUFFER,
    LVS_EX_FULLROWSELECT, LVS_EX_GRIDLINES, LVS_NOSORTHEADER, LVS_REPORT, LVS_SHOWSELALWAYS,
    LVS_SINGLESEL, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_POSITION_RELATIVE_TO_WINDOW, TD_INFORMATION_ICON, TD_WARNING_ICON,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus,
};
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, IsWindowVisible, MoveWindow, RegisterWindowMessageW, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, UpdateLayeredWindow, BM_GETCHECK,
    BM_SETCHECK, BS_AUTOCHECKBOX, BS_OWNERDRAW, BS_RADIOBUTTON, CBS_DROPDOWNLIST, CBS_HASSTRINGS,
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, ES_AUTOHSCROLL, ES_AUTOVSCROLL,
    ES_LEFT, ES_MULTILINE, ES_NOHIDESEL, ES_PASSWORD, ES_READONLY, GWL_EXSTYLE, HWND_BOTTOM,
    HWND_TOPMOST, IDCANCEL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOW, ULW_ALPHA, WM_SETFONT, WNDCLASS_STYLES, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};
use winwebdav_core::SecretString;

use crate::about;
use crate::close_policy::{AskOutcome, CloseChoice};
use crate::i18n;
use crate::layout::{Layout, Rect};
use crate::license::{WINFSP_COPYRIGHT_NOTICE, WINFSP_PROJECT_URL};
use crate::model::{
    IDC_ABOUT_AUTHOR_LINK, IDC_ABOUT_CARD, IDC_ABOUT_DETAIL, IDC_ABOUT_REPO_LINK,
    IDC_ABOUT_WINFSP_RS_LINK, IDC_AUTOSTART_CHECK, IDC_AUTO_CONNECT_CHECK, IDC_CACHE_BROWSE,
    IDC_CACHE_DIR_EDIT, IDC_CACHE_RESET, IDC_CAPTION, IDC_CONNECT, IDC_DELETE_PROFILE,
    IDC_DISCONNECT, IDC_DRIVE_COMBO, IDC_DRIVE_LIST, IDC_GROUP_DRIVES, IDC_GROUP_PREFERENCES,
    IDC_GROUP_SETTINGS, IDC_HINT_CACHE, IDC_HINT_CONNECT, IDC_HINT_DRIVE, IDC_HINT_DRIVE_MODE,
    IDC_HINT_NAME, IDC_HINT_PREFERENCES, IDC_HINT_URL, IDC_LABEL_CACHE_DIR,
    IDC_LABEL_CLOSE_SECTION, IDC_LABEL_DRIVE, IDC_LABEL_LANGUAGE, IDC_LABEL_MODE, IDC_LABEL_NAME,
    IDC_LABEL_PASSWORD, IDC_LABEL_PROFILE, IDC_LABEL_STATUS, IDC_LABEL_URL, IDC_LABEL_USERNAME,
    IDC_LANGUAGE_COMBO, IDC_LICENSE_COPYRIGHT, IDC_LICENSE_NOTE, IDC_LICENSE_THIRD_PARTY,
    IDC_LICENSE_URL, IDC_MODE_COMBO, IDC_MOUNT_SUMMARY, IDC_NAME_EDIT, IDC_NAV_ABOUT, IDC_NAV_HOME,
    IDC_NAV_MOUNT, IDC_NAV_SETTINGS, IDC_NEW_PROFILE, IDC_OPEN_EXPLORER, IDC_PAGE_SUBTITLE,
    IDC_PAGE_TITLE, IDC_PASSWORD_EDIT, IDC_PROFILE_COMBO, IDC_RADIO_CLOSE_ASK,
    IDC_RADIO_CLOSE_EXIT, IDC_RADIO_CLOSE_MINIMIZE, IDC_REFRESH, IDC_REMEMBER_CHECK,
    IDC_SAVE_PROFILE, IDC_SILENT_START_CHECK, IDC_STATUS_EDIT, IDC_URL_EDIT, IDC_USERNAME_EDIT,
};
use crate::util::{to_wide, wipe_u16};

/// 所有界面控件的 HWND。仅由 UI 线程读写。
#[derive(Clone, Copy)]
pub struct Controls {
    pub caption: HWND,
    /// 四页导航（始终可见，当前页高亮）。
    pub nav_home: HWND,
    pub nav_mount: HWND,
    pub nav_settings: HWND,
    pub nav_about: HWND,
    /// 当前页标题/副标题。
    pub page_title: HWND,
    pub page_subtitle: HWND,
    /// 挂载页已挂计数摘要。
    pub mount_summary: HWND,
    /// 设置页偏好分组。
    pub group_preferences: HWND,
    /// 界面语言标签与下拉框。
    pub label_language: HWND,
    pub language_combo: HWND,
    pub label_close_section: HWND,
    pub radio_close_ask: HWND,
    pub radio_close_minimize: HWND,
    pub radio_close_exit: HWND,
    pub hint_preferences: HWND,
    /// 关于页霜蓝瓷白圆角卡片（自绘，仅视觉）。
    pub about_card: HWND,
    /// 关于页固定 HTTPS 链接与只读声明全文。
    pub about_repo_link: HWND,
    pub about_author_link: HWND,
    pub about_rs_link: HWND,
    pub about_detail: HWND,
    pub group_drives: HWND,
    pub list: HWND,
    pub refresh: HWND,
    pub disconnect: HWND,
    pub open_explorer: HWND,
    pub hint_drive: HWND,
    pub group_settings: HWND,
    pub label_profile: HWND,
    pub profile_combo: HWND,
    pub new_profile: HWND,
    pub delete_profile: HWND,
    pub label_name: HWND,
    pub name_edit: HWND,
    pub hint_name: HWND,
    pub label_url: HWND,
    pub url_edit: HWND,
    pub hint_url: HWND,
    pub label_drive: HWND,
    pub drive_combo: HWND,
    pub hint_drive_mode: HWND,
    /// “挂载方式”标签与下拉框。
    pub label_mode: HWND,
    pub mode_combo: HWND,
    pub label_username: HWND,
    pub username_edit: HWND,
    pub label_password: HWND,
    pub password_edit: HWND,
    pub remember_check: HWND,
    /// “登录 Windows 后自动启动（最小化到托盘）”原生复选框（默认未勾选）。
    pub autostart_check: HWND,
    /// 启动后自动连接上次成功配置的开关（默认关闭）。
    pub auto_connect_check: HWND,
    /// 静默启动开关：开机或手动启动直接常驻托盘，不弹出主窗口（默认开启）。
    pub silent_start_check: HWND,
    /// 软件数据目录标签、只读路径、更改/恢复默认按钮与说明。
    pub label_cache_dir: HWND,
    pub cache_dir_edit: HWND,
    pub cache_browse: HWND,
    pub cache_reset: HWND,
    pub hint_cache: HWND,
    pub connect: HWND,
    pub save_profile: HWND,
    pub hint_connect: HWND,
    pub label_status: HWND,
    pub status_edit: HWND,
    /// 常显许可栏：WinFsp 完整版权句（只读静态，无 WS_TABSTOP）。
    pub license_copyright: HWND,
    /// 常显许可栏：WinFsp 官方仓库 URL（只读静态 + SS_NOTIFY，可点击；无 WS_TABSTOP）。
    pub license_url: HWND,
    /// 常显许可栏：WinWebDAV 自身源码 MIT、发行二进制还包含 LGPL-3.0-only 组件（只读静态，无 WS_TABSTOP）。
    pub license_note: HWND,
    /// 常显许可栏：WinFsp 是独立第三方组件，完整许可证与第三方声明见安装目录（只读静态，无 WS_TABSTOP）。
    pub license_third_party: HWND,
}

impl Controls {
    /// 全部控件句柄，供统一设置字体等操作使用。
    pub fn handles(&self) -> [HWND; 65] {
        [
            self.caption,
            self.nav_home,
            self.nav_mount,
            self.nav_settings,
            self.nav_about,
            self.page_title,
            self.page_subtitle,
            self.mount_summary,
            self.group_preferences,
            self.label_language,
            self.language_combo,
            self.label_close_section,
            self.radio_close_ask,
            self.radio_close_minimize,
            self.radio_close_exit,
            self.hint_preferences,
            self.about_card,
            self.about_repo_link,
            self.about_author_link,
            self.about_rs_link,
            self.about_detail,
            self.group_drives,
            self.list,
            self.refresh,
            self.disconnect,
            self.open_explorer,
            self.hint_drive,
            self.group_settings,
            self.label_profile,
            self.profile_combo,
            self.new_profile,
            self.delete_profile,
            self.label_name,
            self.name_edit,
            self.hint_name,
            self.label_url,
            self.url_edit,
            self.hint_url,
            self.label_drive,
            self.drive_combo,
            self.hint_drive_mode,
            self.label_mode,
            self.mode_combo,
            self.label_username,
            self.username_edit,
            self.label_password,
            self.password_edit,
            self.remember_check,
            self.autostart_check,
            self.auto_connect_check,
            self.silent_start_check,
            self.label_cache_dir,
            self.cache_dir_edit,
            self.cache_browse,
            self.cache_reset,
            self.hint_cache,
            self.connect,
            self.save_profile,
            self.hint_connect,
            self.label_status,
            self.status_edit,
            self.license_copyright,
            self.license_url,
            self.license_note,
            self.license_third_party,
        ]
    }
}

/// 初始化公共控件（ListView 所需的 comctl32 类）。
pub fn init_common_controls() -> bool {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    // SAFETY: icc 是有效的输入结构，调用期间存活。
    unsafe { windows_sys::Win32::UI::Controls::InitCommonControlsEx(&icc) != 0 }
}

#[allow(clippy::too_many_arguments)]
fn create_child(
    parent: HWND,
    hinstance: HINSTANCE,
    class_name: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    id: u16,
    rect: Rect,
    height_override: Option<i32>,
) -> HWND {
    let class_w = to_wide(class_name);
    let text_w = to_wide(text);
    let height = height_override.unwrap_or(rect.h);
    // SAFETY: 所有字符串在调用期间存活；parent/hinstance 来自当前 UI 线程已创建的窗口。
    unsafe {
        CreateWindowExW(
            ex_style,
            class_w.as_ptr(),
            text_w.as_ptr(),
            style,
            rect.x,
            rect.y,
            rect.w,
            height,
            parent,
            id as usize as *mut core::ffi::c_void,
            hinstance,
            std::ptr::null(),
        )
    }
}

/// 按布局创建全部子控件，并返回句柄集合。
pub fn create_controls(parent: HWND, hinstance: HINSTANCE, layout: &Layout) -> Controls {
    let base = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
    let tab = base | WS_TABSTOP;
    let edit_style = tab | (ES_LEFT as u32) | (ES_AUTOHSCROLL as u32);
    let edit_ex = WS_EX_CLIENTEDGE;
    let text_style = base | SS_LEFT | SS_CENTERIMAGE | SS_NOPREFIX;
    // 所有普通按钮统一 BS_OWNERDRAW：由 theme 模块按霜蓝线稿风格绘制圆角主/次按钮，
    // 仍保留原生 BUTTON 的消息、焦点、启用状态与 BN_CLICKED 语义。
    let button = |text: &str, id: u16, rect: Rect, _default: bool| {
        create_child(
            parent,
            hinstance,
            "BUTTON",
            text,
            tab | BS_OWNERDRAW as u32,
            0,
            id,
            rect,
            None,
        )
    };
    let label = |text: &str, id: u16, rect: Rect| {
        create_child(
            parent, hinstance, "STATIC", text, text_style, 0, id, rect, None,
        )
    };
    let edit = |text: &str, id: u16, rect: Rect| {
        create_child(
            parent, hinstance, "EDIT", text, edit_style, edit_ex, id, rect, None,
        )
    };

    let caption = label("WinWebDAV", IDC_CAPTION, layout.caption);
    let nav = |text: &str, id: u16, rect: Rect| {
        create_child(
            parent,
            hinstance,
            "BUTTON",
            text,
            tab | (BS_OWNERDRAW as u32),
            0,
            id,
            rect,
            None,
        )
    };
    let nav_home = nav(i18n::t("nav.home"), IDC_NAV_HOME, layout.nav_home);
    let nav_mount = nav(i18n::t("nav.mount"), IDC_NAV_MOUNT, layout.nav_mount);
    let nav_settings = nav(
        i18n::t("nav.settings"),
        IDC_NAV_SETTINGS,
        layout.nav_settings,
    );
    let nav_about = nav(i18n::t("nav.about"), IDC_NAV_ABOUT, layout.nav_about);
    let page_title = label(
        i18n::t("page.home.title"),
        IDC_PAGE_TITLE,
        layout.page_title,
    );
    let page_subtitle = label("", IDC_PAGE_SUBTITLE, layout.page_subtitle);
    let group_drives = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.group.drives"),
        base | BS_OWNERDRAW as u32,
        0,
        IDC_GROUP_DRIVES,
        layout.group_drives,
        None,
    );
    let list_style = tab | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER;
    let list = create_child(
        parent,
        hinstance,
        "SysListView32",
        "",
        list_style,
        WS_EX_CLIENTEDGE,
        IDC_DRIVE_LIST,
        layout.list,
        None,
    );
    // SAFETY: list 为刚创建的 ListView；仅发送窗口消息设置扩展样式。
    unsafe {
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_DOUBLEBUFFER) as LPARAM,
        );
    }
    let mount_summary = label(
        i18n::t("win.mount_summary.initial"),
        IDC_MOUNT_SUMMARY,
        layout.mount_summary,
    );
    let refresh = button(i18n::t("win.refresh"), IDC_REFRESH, layout.refresh, false);
    let disconnect = button(
        i18n::t("win.disconnect"),
        IDC_DISCONNECT,
        layout.disconnect,
        false,
    );
    let open_explorer = button(
        i18n::t("win.open_explorer"),
        IDC_OPEN_EXPLORER,
        layout.open_explorer,
        false,
    );
    let hint_drive = label(i18n::t("win.hint.drive"), IDC_HINT_DRIVE, layout.hint_drive);

    let group_settings = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.group.settings"),
        base | BS_OWNERDRAW as u32,
        0,
        IDC_GROUP_SETTINGS,
        layout.group_settings,
        None,
    );
    let label_profile = label(
        i18n::t("win.label.profile"),
        IDC_LABEL_PROFILE,
        layout.label_profile,
    );
    let combo_style = tab | WS_VSCROLL | (CBS_DROPDOWNLIST as u32) | (CBS_HASSTRINGS as u32);
    let profile_combo = create_child(
        parent,
        hinstance,
        "COMBOBOX",
        "",
        combo_style,
        0,
        IDC_PROFILE_COMBO,
        layout.profile_combo,
        Some(layout.combo_total_h),
    );
    let new_profile = button(
        i18n::t("win.new_profile"),
        IDC_NEW_PROFILE,
        layout.new_profile,
        false,
    );
    let delete_profile = button(
        i18n::t("win.delete_profile"),
        IDC_DELETE_PROFILE,
        layout.delete_profile,
        false,
    );
    let label_name = label(i18n::t("win.label.name"), IDC_LABEL_NAME, layout.label_name);
    let name_edit = edit("", IDC_NAME_EDIT, layout.name_edit);
    let hint_name = label(i18n::t("win.hint.name"), IDC_HINT_NAME, layout.hint_name);
    let label_url = label(i18n::t("win.label.url"), IDC_LABEL_URL, layout.label_url);
    let url_edit = edit("", IDC_URL_EDIT, layout.url_edit);
    let hint_url = label(i18n::t("win.hint.url"), IDC_HINT_URL, layout.hint_url);
    let label_drive = label(
        i18n::t("win.label.drive"),
        IDC_LABEL_DRIVE,
        layout.label_drive,
    );
    let drive_combo = create_child(
        parent,
        hinstance,
        "COMBOBOX",
        "",
        combo_style,
        0,
        IDC_DRIVE_COMBO,
        layout.drive_combo,
        Some(layout.combo_total_h),
    );
    let hint_drive_mode = label(
        i18n::t("win.hint.drive_mode"),
        IDC_HINT_DRIVE_MODE,
        layout.hint_drive_mode,
    );
    let label_mode = label(i18n::t("win.label.mode"), IDC_LABEL_MODE, layout.label_mode);
    let mode_combo = create_child(
        parent,
        hinstance,
        "COMBOBOX",
        "",
        combo_style,
        0,
        IDC_MODE_COMBO,
        layout.mode_combo,
        Some(layout.combo_total_h),
    );
    let label_username = label(
        i18n::t("win.label.username"),
        IDC_LABEL_USERNAME,
        layout.label_username,
    );
    let username_edit = edit("", IDC_USERNAME_EDIT, layout.username_edit);
    let label_password = label(
        i18n::t("win.label.password"),
        IDC_LABEL_PASSWORD,
        layout.label_password,
    );
    let password_edit = create_child(
        parent,
        hinstance,
        "EDIT",
        "",
        edit_style | (ES_PASSWORD as u32),
        edit_ex,
        IDC_PASSWORD_EDIT,
        layout.password_edit,
        None,
    );
    let remember_check = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.remember"),
        tab | (BS_AUTOCHECKBOX as u32),
        0,
        IDC_REMEMBER_CHECK,
        layout.remember_check,
        None,
    );
    let autostart_check = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.autostart"),
        tab | (BS_AUTOCHECKBOX as u32),
        0,
        IDC_AUTOSTART_CHECK,
        layout.autostart_check,
        None,
    );
    let auto_connect_check = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.auto_connect"),
        tab | (BS_AUTOCHECKBOX as u32),
        0,
        IDC_AUTO_CONNECT_CHECK,
        layout.auto_connect_check,
        None,
    );
    let silent_start_check = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.silent_start"),
        tab | (BS_AUTOCHECKBOX as u32),
        0,
        IDC_SILENT_START_CHECK,
        layout.silent_start_check,
        None,
    );
    let group_preferences = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.group.preferences"),
        base | BS_OWNERDRAW as u32,
        0,
        IDC_GROUP_PREFERENCES,
        layout.group_preferences,
        None,
    );
    let label_language = label(
        i18n::t("win.label.language"),
        IDC_LABEL_LANGUAGE,
        layout.label_language,
    );
    let language_combo = create_child(
        parent,
        hinstance,
        "COMBOBOX",
        "",
        combo_style,
        0,
        IDC_LANGUAGE_COMBO,
        layout.language_combo,
        Some(layout.combo_total_h),
    );
    let label_close_section = label(
        i18n::t("win.label.close_section"),
        IDC_LABEL_CLOSE_SECTION,
        layout.label_close_section,
    );
    let radio = |text: &str, id: u16, rect: Rect| {
        create_child(
            parent,
            hinstance,
            "BUTTON",
            text,
            tab | (BS_RADIOBUTTON as u32),
            0,
            id,
            rect,
            None,
        )
    };
    let radio_close_ask = radio(
        i18n::t("win.radio.close_ask"),
        IDC_RADIO_CLOSE_ASK,
        layout.radio_close_ask,
    );
    let radio_close_minimize = radio(
        i18n::t("win.radio.close_minimize"),
        IDC_RADIO_CLOSE_MINIMIZE,
        layout.radio_close_minimize,
    );
    let radio_close_exit = radio(
        i18n::t("win.radio.close_exit"),
        IDC_RADIO_CLOSE_EXIT,
        layout.radio_close_exit,
    );
    let label_cache_dir = label(
        i18n::t("win.label.cache_dir"),
        IDC_LABEL_CACHE_DIR,
        layout.label_cache_dir,
    );
    let cache_style = tab | (ES_LEFT as u32) | (ES_AUTOHSCROLL as u32) | (ES_READONLY as u32);
    let cache_dir_edit = create_child(
        parent,
        hinstance,
        "EDIT",
        "",
        cache_style,
        WS_EX_CLIENTEDGE,
        IDC_CACHE_DIR_EDIT,
        layout.cache_dir_edit,
        None,
    );
    let cache_browse = button(
        i18n::t("win.cache.browse"),
        IDC_CACHE_BROWSE,
        layout.cache_browse,
        false,
    );
    let cache_reset = button(
        i18n::t("win.cache.reset"),
        IDC_CACHE_RESET,
        layout.cache_reset,
        false,
    );
    let hint_cache = label(i18n::t("win.hint.cache"), IDC_HINT_CACHE, layout.hint_cache);
    let hint_preferences = label(
        i18n::t("win.hint.preferences"),
        IDC_HINT_PREFERENCES,
        layout.hint_preferences,
    );
    let connect = button(i18n::t("win.connect"), IDC_CONNECT, layout.connect, true);
    let save_profile = button(
        i18n::t("win.save_profile"),
        IDC_SAVE_PROFILE,
        layout.save_profile,
        false,
    );
    let hint_connect = label(
        i18n::t("win.hint.connect"),
        IDC_HINT_CONNECT,
        layout.hint_connect,
    );

    let label_status = label(
        i18n::t("win.label.status"),
        IDC_LABEL_STATUS,
        layout.label_status,
    );
    let status_style = tab
        | WS_VSCROLL
        | (ES_MULTILINE as u32)
        | (ES_READONLY as u32)
        | (ES_LEFT as u32)
        | (ES_AUTOVSCROLL as u32)
        | (ES_NOHIDESEL as u32);
    let status_edit = create_child(
        parent,
        hinstance,
        "EDIT",
        "",
        status_style,
        0,
        IDC_STATUS_EDIT,
        layout.status_edit,
        None,
    );

    // 主窗口底部常显许可栏（t8 验收缺口 + 独立评审 BLK-02 文案修订）：四行只读 STATIC，始终随主窗口可见，
    // 无需登录/联网。创建时不带 WS_TABSTOP：不进入 Tab 顺序、不抢焦点；
    // SS_NOPREFIX 确保版权句中的 & 等字符原样显示（当前句无 &，仍防御性保留）。
    let license_copyright = label(
        WINFSP_COPYRIGHT_NOTICE,
        IDC_LICENSE_COPYRIGHT,
        layout.license_copyright,
    );
    // URL 使用固定 HTTPS 官方常量作为窗口文本；SS_NOTIFY 使鼠标点击发送 STN_CLICKED(BN_CLICKED=0)。
    let license_url = create_child(
        parent,
        hinstance,
        "STATIC",
        WINFSP_PROJECT_URL,
        text_style | SS_NOTIFY,
        0,
        IDC_LICENSE_URL,
        layout.license_url,
        None,
    );
    // 说明拆为两行单行静态文本：第一行区分自身源码 MIT 与发行二进制含 LGPL-3.0-only 组件；
    // 第二行说明 WinFsp 独立第三方与安装目录完整声明。两行都没有 WS_TABSTOP/SS_NOTIFY。
    let license_note = label(
        crate::license::license_brief_note(),
        IDC_LICENSE_NOTE,
        layout.license_note,
    );
    let license_third_party = label(
        crate::license::license_third_party_note(),
        IDC_LICENSE_THIRD_PARTY,
        layout.license_third_party,
    );
    // 关于页固定 HTTPS 链接：蓝色 SS_NOTIFY 只读静态文本；仅真实鼠标点击进入命令处理。
    let about_repo_link = create_child(
        parent,
        hinstance,
        "STATIC",
        about::project_repo_link_text(),
        text_style | SS_NOTIFY,
        0,
        IDC_ABOUT_REPO_LINK,
        layout.about_repo_link,
        None,
    );
    let about_author_link = create_child(
        parent,
        hinstance,
        "STATIC",
        about::author_github_link_text(),
        text_style | SS_NOTIFY,
        0,
        IDC_ABOUT_AUTHOR_LINK,
        layout.about_author_link,
        None,
    );
    let about_card = create_child(
        parent,
        hinstance,
        "BUTTON",
        i18n::t("win.group.about"),
        base | BS_OWNERDRAW as u32,
        0,
        IDC_ABOUT_CARD,
        layout.about_card,
        None,
    );
    let about_rs_link = create_child(
        parent,
        hinstance,
        "STATIC",
        about::winfsp_rs_link_text(),
        text_style | SS_NOTIFY,
        0,
        IDC_ABOUT_WINFSP_RS_LINK,
        layout.about_rs_link,
        None,
    );
    let detail_style = tab
        | WS_VSCROLL
        | (ES_MULTILINE as u32)
        | (ES_READONLY as u32)
        | (ES_LEFT as u32)
        | (ES_AUTOVSCROLL as u32)
        | (ES_NOHIDESEL as u32);
    let about_detail = create_child(
        parent,
        hinstance,
        "EDIT",
        "",
        detail_style,
        0,
        IDC_ABOUT_DETAIL,
        layout.about_detail,
        None,
    );

    // BS_GROUPBOX 仅用于绘制边框与标题，必须位于内部控件下方。
    // 子窗口按创建顺序自上而下排列，因此分组框虽然先创建以占位，创建完毕后要显式移到同级 Z 序底部；
    // 否则分组框会覆盖其后创建的列表、输入框、下拉框和按钮（窗口句柄都存在且可点击测试，但实际不可见）。
    send_groupbox_to_bottom(group_drives);
    send_groupbox_to_bottom(group_settings);
    send_groupbox_to_bottom(group_preferences);
    send_groupbox_to_bottom(about_card);

    Controls {
        caption,
        nav_home,
        nav_mount,
        nav_settings,
        nav_about,
        page_title,
        page_subtitle,
        mount_summary,
        group_preferences,
        label_language,
        language_combo,
        label_close_section,
        radio_close_ask,
        radio_close_minimize,
        radio_close_exit,
        hint_preferences,
        about_card,
        about_repo_link,
        about_author_link,
        about_rs_link,
        about_detail,
        group_drives,
        list,
        refresh,
        disconnect,
        open_explorer,
        hint_drive,
        group_settings,
        label_profile,
        profile_combo,
        new_profile,
        delete_profile,
        label_name,
        name_edit,
        hint_name,
        label_url,
        url_edit,
        hint_url,
        label_drive,
        drive_combo,
        hint_drive_mode,
        label_mode,
        mode_combo,
        label_username,
        username_edit,
        label_password,
        password_edit,
        remember_check,
        autostart_check,
        auto_connect_check,
        silent_start_check,
        label_cache_dir,
        cache_dir_edit,
        cache_browse,
        cache_reset,
        hint_cache,
        connect,
        save_profile,
        hint_connect,
        label_status,
        status_edit,
        license_copyright,
        license_url,
        license_note,
        license_third_party,
    }
}

/// 分页显示/隐藏控件；隐藏控件不接收键盘、Tab 或鼠标命中，切回后保留内容。
pub fn show_control(hwnd: HWND, visible: bool) {
    if !hwnd.is_null() {
        // SAFETY: hwnd 为本窗口子控件；ShowWindow 只切换可见性，不销毁或移动控件。
        unsafe {
            ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
        }
    }
}

/// 切页期间覆盖在主窗口客户区上的旧画面快照（顶层分层弹出窗口，不抢焦点、不接收鼠标）。
///
/// 只用于把同步换页过程中间产生的空白/半成品重绘挡在屏幕之外：创建后立即以屏幕当前真实像素
/// 覆盖客户区，期间真实控件可正常隐藏、换页、重绘；守卫销毁时一次性露出已完整绘好的新页。
/// 快照获取或分层显示任一环节失败时 `cover` 返回 `None`，调用方降级为普通换页（画面最终仍正确）。
pub struct ClientSnapshot {
    window: HWND,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
}

impl ClientSnapshot {
    /// 抓取 `hwnd` 客户区当前屏幕画面并立即用分层窗口盖在原位置；失败返回 `None`。
    pub fn cover(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        // SAFETY: 所有 GDI/USER 句柄均在当前 UI 线程创建、使用并在失败分支或 Drop 中释放；
        // 指针只在对应 API 调用期间有效，位图编辑范围由 GetClientRect 返回的宽高限定。
        unsafe {
            let mut client = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetClientRect(hwnd, &mut client) == 0 {
                return None;
            }
            let (w, h) = (client.right - client.left, client.bottom - client.top);
            if w <= 0 || h <= 0 {
                return None;
            }
            let mut origin = POINT { x: 0, y: 0 };
            if ClientToScreen(hwnd, &mut origin) == 0 {
                return None;
            }
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return None;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w;
            // 负高度表示自上而下存储，与 UpdateLayeredWindow 要求的 32bpp 预乘 BGRA 布局一致。
            bmi.bmiHeader.biHeight = -h;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return None;
            }
            let old_bitmap = SelectObject(mem_dc, bitmap as HGDIOBJ);
            let copied = BitBlt(
                mem_dc,
                0,
                0,
                w,
                h,
                screen_dc,
                origin.x,
                origin.y,
                SRCCOPY | CAPTUREBLT,
            );
            if copied == 0 {
                SelectObject(mem_dc, old_bitmap);
                DeleteObject(bitmap as HGDIOBJ);
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return None;
            }
            // 屏幕 BitBlt 不保证写入 alpha 字节；逐像素置为不透明（alpha=255 时预乘颜色值不变）。
            let pixels =
                std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w as usize) * (h as usize));
            for pixel in pixels.iter_mut() {
                *pixel |= 0xFF00_0000;
            }
            let class = to_wide("STATIC");
            let title = to_wide("");
            let overlay = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                origin.x,
                origin.y,
                w,
                h,
                hwnd,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            if overlay.is_null() {
                SelectObject(mem_dc, old_bitmap);
                DeleteObject(bitmap as HGDIOBJ);
                DeleteDC(mem_dc);
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return None;
            }
            let destination = POINT {
                x: origin.x,
                y: origin.y,
            };
            let size = SIZE { cx: w, cy: h };
            let source = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let updated = UpdateLayeredWindow(
                overlay,
                screen_dc,
                &destination,
                &size,
                mem_dc,
                &source,
                0,
                &blend,
                ULW_ALPHA,
            );
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            let shown = updated != 0
                && SetWindowPos(
                    overlay,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                ) != 0;
            if !shown {
                DestroyWindow(overlay);
                SelectObject(mem_dc, old_bitmap);
                DeleteObject(bitmap as HGDIOBJ);
                DeleteDC(mem_dc);
                return None;
            }
            Some(Self {
                window: overlay,
                mem_dc,
                bitmap,
                old_bitmap,
            })
        }
    }
}

impl Drop for ClientSnapshot {
    fn drop(&mut self) {
        // SAFETY: 先销毁分层窗口让它不再引用位图，再恢复 DC 原对象并释放位图/DC；均为本结构创建的句柄。
        unsafe {
            let _ = DestroyWindow(self.window);
            SelectObject(self.mem_dc, self.old_bitmap);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.mem_dc);
        }
    }
}

/// 同步擦除并重绘主窗口客户区背景，不隐藏顶层窗口、不移动或销毁任何控件。
///
/// 切页时先隐藏全部页内控件再调用：旧页文字/边框所在区域此时不再被 `WS_CLIPCHILDREN` 排除，
/// 会被父窗口背景完整覆盖；随后显示新页控件，分组框只画边框也不会留下旧页残影。
pub fn erase_client_background_now(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 为当前 UI 线程的有效主窗口；空矩形/空区域表示整个客户区，
    // RDW_INVALIDATE|RDW_ERASE 请求擦除背景，RDW_UPDATENOW 同步完成绘制后才返回。
    unsafe {
        let _ = RedrawWindow(
            hwnd,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW,
        );
    }
}

/// 在主窗口客户区坐标 `card` 内直接涂白，恢复带分组框页面的白色卡片底。
///
/// 仅供切页时在隐藏全部页内控件、擦除父窗口背景之后、显示新页控件之前调用；随后分组框只画边框，
/// 透明子控件使用白底，与冷启动首帧的原始观感一致。`card` 为已按当前 DPI 缩放的客户区矩形。
pub fn paint_white_card(hwnd: HWND, card: Rect) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 为当前 UI 线程的有效主窗口；card 为按 DPI 缩放的客户区矩形，
    // 纯白画刷仅在本次调用期间使用并在结束后释放。
    unsafe {
        let brush = CreateSolidBrush(0x00FF_FFFF);
        if brush.is_null() {
            return;
        }
        let area = RECT {
            left: card.x,
            top: card.y,
            right: card.x + card.w,
            bottom: card.y + card.h,
        };
        let dc = GetDC(hwnd);
        if !dc.is_null() {
            FillRect(dc, &area, brush);
            ReleaseDC(hwnd, dc);
        }
        DeleteObject(brush as HGDIOBJ);
    }
}

/// 立即使整个窗口及所有可见子控件同步重绘（含背景擦除）。
pub fn redraw_all_now(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 为当前 UI 线程的有效窗口；全部参数均为只读/RDW 标志。
    unsafe {
        let _ = RedrawWindow(
            hwnd,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
        );
    }
}

/// 当前控件是否可见（用于焦点恢复/键盘分支跳过隐藏页控件）。
pub fn is_visible(hwnd: HWND) -> bool {
    !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) != 0 }
}

/// 将仅作分组边框的 GROUPBOX 放到同级控件 Z 序底部，确保内部控件可见并可响应命中测试。
fn send_groupbox_to_bottom(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 是刚创建的同级 GROUPBOX；只调整 Z 序，不移动、不改尺寸、不激活。
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// 创建界面字体（9pt Microsoft YaHei UI，按 DPI 缩放，ClearType）。失败时返回空指针。
pub fn create_ui_font(dpi: u32) -> HFONT {
    create_font(dpi, 9, FW_NORMAL as i32)
}

/// 创建品牌/页面标题共用的半粗体标题字体（11pt，按 DPI 缩放，ClearType）。
pub fn create_heading_font(dpi: u32) -> HFONT {
    create_font(dpi, 11, 600)
}

fn create_font(dpi: u32, point: i32, weight: i32) -> HFONT {
    let dpi = dpi.clamp(48, 960) as i32;
    let height = -((point * dpi + 36) / 72).max(9);
    let face = to_wide("Microsoft YaHei UI");
    let pitch = (DEFAULT_PITCH | FF_DONTCARE) as u32;
    // SAFETY: face 为 NUL 结尾宽字符串，调用期间存活；其余参数为 GDI 文档允许的常量。
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            pitch,
            face.as_ptr(),
        )
    }
}

/// 把字体应用到所有子控件（lParam=TRUE 立即重绘）。
pub fn apply_font(controls: &Controls, font: HFONT) {
    if font.is_null() {
        return;
    }
    apply_font_to(&controls.handles(), font);
}

/// 把字体应用到指定控件集合（用于在统一正文字体之上覆盖标题/导航半粗体）。
pub fn apply_font_to(handles: &[HWND], font: HFONT) {
    if font.is_null() {
        return;
    }
    for hwnd in handles {
        if !hwnd.is_null() {
            // SAFETY: hwnd 属于当前窗口；WM_SETFONT 不转移字体所有权，字体由 AppState 管理生命周期。
            unsafe {
                SendMessageW(*hwnd, WM_SETFONT, font as usize, 1);
            }
        }
    }
}

/// 允许窗口被正常激活：仅移除 --minimized-to-tray 隐藏常驻期间使用的 WS_EX_NOACTIVATE。
///
/// 只在真正要显示主窗口时调用（普通启动/托盘失败回退/托盘双击或菜单显示）；
/// 隐藏常驻期间保持该样式可确保创建窗口、刷新状态或托盘气泡都不夺取前台。
pub fn allow_activation(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: hwnd 为本进程有效窗口；仅清除一个扩展样式位，不改变位置/大小/Z 序。
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_NOACTIVATE != 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style & !WS_EX_NOACTIVATE) as isize);
        }
    }
}

/// 启用或禁用控件（禁用项在系统主题下呈灰色）。
pub fn enable(hwnd: HWND, enabled: bool) {
    if !hwnd.is_null() {
        // SAFETY: hwnd 属于当前 UI 线程；只改变窗口启用状态。
        unsafe {
            EnableWindow(hwnd, i32::from(enabled));
        }
    }
}

/// 当前线程键盘焦点窗口；没有焦点时为空指针。
pub fn focus() -> HWND {
    // SAFETY: GetFocus 仅查询调用线程消息队列的焦点。
    unsafe { GetFocus() }
}

/// 把键盘焦点移到指定控件（调用线程必须拥有该窗口）。
pub fn set_focus(hwnd: HWND) {
    if !hwnd.is_null() {
        // SAFETY: hwnd 是本线程创建的控件，且当前调用发生在 UI 线程。
        unsafe {
            SetFocus(hwnd);
        }
    }
}

/// 窗口当前是否处于启用状态。
pub fn is_enabled(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: 只查询窗口状态。
    unsafe { IsWindowEnabled(hwnd) != 0 }
}

/// 把控件移动到布局矩形；下拉框使用包含展开列表的总高度。
pub fn place(hwnd: HWND, rect: Rect, height_override: Option<i32>) {
    if hwnd.is_null() {
        return;
    }
    let height = height_override.unwrap_or(rect.h);
    // SAFETY: MoveWindow 仅操作本线程创建的控件句柄。
    unsafe {
        MoveWindow(hwnd, rect.x, rect.y, rect.w, height, 1);
    }
}

/// 设置控件文本（用于标签、按钮、编辑框、状态区）。
pub fn set_text(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let wide = to_wide(text);
    // SAFETY: wide 在调用期间存活且以 NUL 结尾。
    unsafe {
        SetWindowTextW(hwnd, wide.as_ptr());
    }
}

/// 读取普通（非密码）控件文本。
pub fn get_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    // SAFETY: 先查询长度再读取同一控件；GetWindowTextW 写入不超过缓冲区长度。
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

/// 读取密码框：返回 SecretString 与“是否非空”。中间 UTF-16 缓冲在返回前清零。
pub fn read_password(hwnd: HWND) -> (SecretString, bool) {
    if hwnd.is_null() {
        return (SecretString::new(String::new()), false);
    }
    // SAFETY: 与 get_text 相同；读取后立即用 wipe_u16 清零原始缓冲。
    let text = unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return (SecretString::new(String::new()), false);
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let copied = copied.max(0) as usize;
        let text = if copied == 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..copied.min(buf.len())])
        };
        wipe_u16(&mut buf);
        text
    };
    let nonempty = !text.is_empty();
    (SecretString::new(text), nonempty)
}

/// 读取复选框状态。
pub fn get_check(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: BM_GETCHECK 仅返回按钮状态。
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

/// 设置复选框状态（不触发 BN_CLICKED）。
pub fn set_check(hwnd: HWND, checked: bool) {
    if hwnd.is_null() {
        return;
    }
    let state = if checked {
        BST_CHECKED as WPARAM
    } else {
        BST_UNCHECKED as WPARAM
    };
    // SAFETY: BM_SETCHECK 仅设置按钮状态。
    unsafe {
        SendMessageW(hwnd, BM_SETCHECK, state, 0);
    }
}

/// 清空下拉框并加入一项，返回是否成功。
pub fn combo_reset(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: CB_RESETCONTENT 清空组合框条目。
    unsafe {
        SendMessageW(hwnd, CB_RESETCONTENT, 0, 0);
    }
}

/// 向组合框追加一项；返回索引，失败返回 None。
pub fn combo_add(hwnd: HWND, text: &str) -> Option<isize> {
    if hwnd.is_null() {
        return None;
    }
    let wide = to_wide(text);
    // SAFETY: wide 在调用期间存活；CB_ADDSTRING 返回 CB_ERR(-1)。
    let index = unsafe { SendMessageW(hwnd, CB_ADDSTRING, 0, wide.as_ptr() as LPARAM) };
    if index < 0 {
        None
    } else {
        Some(index)
    }
}

/// 设置组合框当前选中索引（不产生 CBN_SELCHANGE）。
pub fn combo_set_index(hwnd: HWND, index: isize) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: 仅设置当前选择。
    unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, index as WPARAM, 0);
    }
}

/// 读取组合框选中索引；无选中返回 None。
pub fn combo_get_index(hwnd: HWND) -> Option<isize> {
    if hwnd.is_null() {
        return None;
    }
    // SAFETY: 仅读取当前选择。
    let index = unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0) };
    if index < 0 {
        None
    } else {
        Some(index)
    }
}

/// 设置编辑框的灰色提示文字（EM_SETCUEBANNER，失败时静默忽略）。
pub fn set_cue_banner(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let wide = to_wide(text);
    // SAFETY: wide 在调用期间存活；不支持提示的老系统只会返回 FALSE。
    unsafe {
        SendMessageW(hwnd, EM_SETCUEBANNER, 1, wide.as_ptr() as LPARAM);
    }
}

/// 原生资源管理器风格文件夹选择器；取消或失败返回 None。仅选择已存在的文件系统路径。
///
/// 调用期间有模态消息循环，必须从消息循环泵中在释放 AppState 借用后调用。
pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    let title_w = to_wide(title);
    // SAFETY: 可选 COM 初始化；已有不同线程模型时忽略错误并仍尝试系统对话框。
    let com_status = unsafe {
        CoInitializeEx(
            std::ptr::null_mut(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    let should_uninitialize = com_status >= 0;
    let mut display_name = [0u16; 260];
    // SAFETY: BROWSEINFOW 为纯旧式数据；字段均在调用期间指向有效缓冲。
    let mut info: BROWSEINFOW = unsafe { std::mem::zeroed() };
    info.hwndOwner = owner;
    info.pszDisplayName = display_name.as_mut_ptr();
    info.lpszTitle = title_w.as_ptr();
    info.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    // SAFETY: info 在调用期间有效；系统返回需 CoTaskMemFree 释放的 PIDL 或空指针。
    let pidl = unsafe { SHBrowseForFolderW(&info) };
    if pidl.is_null() {
        if should_uninitialize {
            // SAFETY: 与本函数成功的 CoInitializeEx 配对。
            unsafe { CoUninitialize() };
        }
        return None;
    }
    let mut path_buffer = [0u16; 32768];
    // SAFETY: path_buffer 足够容纳 NT 最大路径；pidl 是系统刚返回的有效 PIDL。
    let ok = unsafe { SHGetPathFromIDListW(pidl, path_buffer.as_mut_ptr()) };
    // SAFETY: pidl 由 Shell 分配，必须用 CoTaskMemFree 释放一次。
    unsafe { CoTaskMemFree(pidl as *const core::ffi::c_void) };
    if should_uninitialize {
        // SAFETY: 与本函数成功的 CoInitializeEx 配对。
        unsafe { CoUninitialize() };
    }
    if ok == 0 {
        return None;
    }
    let len = path_buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(path_buffer.len());
    if len == 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&path_buffer[..len]);
    Some(PathBuf::from(text))
}

/// 危险操作确认框：默认按钮为“否”。
pub fn confirm_yes_no(owner: HWND, caption: &str, text: &str, warning: bool) -> bool {
    const TD_BUTTON_CONFIRM_YES: i32 = 1003;
    const TD_BUTTON_CONFIRM_NO: i32 = 1004;
    let caption_w = to_wide(caption);
    let text_w = to_wide(text);
    // 不使用系统 MessageBox 的 MB_YESNO：其按钮文字跟随 Windows 显示语言，而不是应用内语言。
    // 原生任务对话框使用应用语言资源中的“是/否”(Yes/No)，默认焦点仍为否。
    let yes_w = to_wide(i18n::t("common.yes"));
    let no_w = to_wide(i18n::t("common.no"));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: TD_BUTTON_CONFIRM_YES,
            pszButtonText: yes_w.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: TD_BUTTON_CONFIRM_NO,
            pszButtonText: no_w.as_ptr(),
        },
    ];
    // SAFETY: TASKDIALOGCONFIG 为全零合法的 Win32 结构；所有字符串/按钮数组在调用期间存活。
    let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
    config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    config.hwndParent = owner;
    config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    config.dwCommonButtons = 0;
    config.pszWindowTitle = caption_w.as_ptr();
    config.Anonymous1.pszMainIcon = if warning {
        TD_WARNING_ICON
    } else {
        TD_INFORMATION_ICON
    };
    config.pszContent = text_w.as_ptr();
    config.cButtons = buttons.len() as u32;
    config.pButtons = buttons.as_ptr();
    config.nDefaultButton = TD_BUTTON_CONFIRM_NO;
    let mut pressed: i32 = TD_BUTTON_CONFIRM_NO;
    // SAFETY: owner 是本线程有效窗口；配置、按钮与所有宽字符串在调用期间有效。
    let hr = unsafe {
        TaskDialogIndirect(
            &config,
            &mut pressed,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    hr == 0 && pressed == TD_BUTTON_CONFIRM_YES
}

/// 当前语言的五列表头文字。
fn list_column_titles() -> [&'static str; 5] {
    [
        i18n::t("win.col.drive"),
        i18n::t("win.col.mode"),
        i18n::t("win.col.ownership"),
        i18n::t("win.col.capacity"),
        i18n::t("win.col.remote"),
    ]
}

/// 切换语言后就地更新已有列的表头文字（保留列与行，不重建 ListView）。
pub fn retitle_list_columns(list: HWND) {
    if list.is_null() {
        return;
    }
    for (index, title) in list_column_titles().iter().enumerate() {
        let mut title_w = to_wide(title);
        let mut column: LVCOLUMNW = unsafe { std::mem::zeroed() };
        column.mask = LVCF_TEXT;
        column.pszText = title_w.as_mut_ptr();
        column.cchTextMax = title_w.len() as i32;
        column.iSubItem = index as i32;
        // SAFETY: title_w 与 column 在调用期间存活；LVM_SETCOLUMNW 只读取它们。
        unsafe {
            SendMessageW(
                list,
                LVM_SETCOLUMNW,
                index as WPARAM,
                &column as *const LVCOLUMNW as LPARAM,
            );
        }
    }
}

/// 插入 v2 五列表头（首次创建 ListView 后调用）：盘符、方式、归属、真实容量文字、远程名称/URL。
pub fn insert_list_columns(list: HWND, widths: [i32; 5]) {
    if list.is_null() {
        return;
    }
    let titles = list_column_titles();
    for (index, (title, width)) in titles.iter().zip(widths.iter()).enumerate() {
        let mut title_w = to_wide(title);
        let mut column: LVCOLUMNW = unsafe { std::mem::zeroed() };
        column.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT | LVCF_SUBITEM;
        column.fmt = LVCFMT_LEFT;
        column.cx = *width;
        column.pszText = title_w.as_mut_ptr();
        column.cchTextMax = title_w.len() as i32;
        column.iSubItem = index as i32;
        // SAFETY: title_w 与 column 在调用期间存活；LVM_INSERTCOLUMNW 只读取它们。
        unsafe {
            SendMessageW(
                list,
                LVM_INSERTCOLUMNW,
                index as WPARAM,
                &column as *const LVCOLUMNW as LPARAM,
            );
        }
    }
}

/// 调整已有列宽（DPI 改变后调用）。
pub fn resize_list_columns(list: HWND, widths: [i32; 5]) {
    if list.is_null() {
        return;
    }
    for (index, width) in widths.iter().enumerate() {
        let mut column: LVCOLUMNW = unsafe { std::mem::zeroed() };
        column.mask = LVCF_WIDTH;
        column.cx = *width;
        // SAFETY: column 在调用期间存活；只修改列宽。
        unsafe {
            SendMessageW(
                list,
                LVM_SETCOLUMNW,
                index as WPARAM,
                &column as *const LVCOLUMNW as LPARAM,
            );
        }
    }
}

/// 注册系统广播消息（例如 TaskbarCreated）；同名字符串在会话内返回相同消息 ID。
pub fn register_window_message(name: &str) -> u32 {
    let wide = to_wide(name);
    // SAFETY: wide 以 NUL 结尾且在调用期间存活。
    unsafe { RegisterWindowMessageW(wide.as_ptr()) }
}

// 原生任务对话框的自定义按钮 ID；取消使用系统 IDCANCEL(2)。
const TD_BUTTON_MINIMIZE_TO_TRAY: i32 = 1001;
const TD_BUTTON_EXIT_DIRECTLY: i32 = 1002;

/// 关闭选择：原生 TaskDialogIndirect（comctl32 v6，由内嵌清单激活）。
///
/// 三个明确选项“最小化到托盘 / 直接关闭 / 取消”+ 复选框“记住我的选择”（默认未勾选）。
/// 默认按钮为取消；TDF_ALLOW_DIALOG_CANCELLATION 使 Esc 与标题栏关闭都等同取消。
/// 返回 None 表示对话框 API 失败（调用方保持窗口打开并提示重试）；任何非预期返回值按取消处理。
pub fn ask_close_choice(owner: HWND) -> Option<AskOutcome> {
    let title = to_wide(winwebdav_core::APP_NAME);
    let instruction = to_wide(i18n::t("win.ask_close.instruction"));
    let content = to_wide(i18n::t("win.ask_close.content"));
    let verification_text = to_wide(i18n::t("win.ask_close.remember"));
    let minimize_text = to_wide(i18n::t("win.ask_close.minimize"));
    let exit_text = to_wide(i18n::t("win.ask_close.exit"));
    let cancel_text = to_wide(i18n::t("win.ask_close.cancel"));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: TD_BUTTON_MINIMIZE_TO_TRAY,
            pszButtonText: minimize_text.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: TD_BUTTON_EXIT_DIRECTLY,
            pszButtonText: exit_text.as_ptr(),
        },
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL,
            pszButtonText: cancel_text.as_ptr(),
        },
    ];
    // SAFETY: TASKDIALOGCONFIG 为全零合法的 Win32 结构；所有指针/缓冲区在调用期间存活。
    let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
    config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
    config.hwndParent = owner;
    config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    config.dwCommonButtons = 0;
    config.pszWindowTitle = title.as_ptr();
    config.Anonymous1.pszMainIcon = TD_INFORMATION_ICON;
    config.pszMainInstruction = instruction.as_ptr();
    config.pszContent = content.as_ptr();
    config.cButtons = buttons.len() as u32;
    config.pButtons = buttons.as_ptr();
    // 取消为默认按钮：Enter 误触不会直接隐藏或退出。
    config.nDefaultButton = IDCANCEL;
    config.pszVerificationText = verification_text.as_ptr();
    let mut verification_checked: BOOL = 0;
    let mut pressed: i32 = IDCANCEL;
    // SAFETY: owner 为当前线程的有效窗口（模态期间由系统禁用）；配置、按钮与字符串均有效。
    let hr = unsafe {
        TaskDialogIndirect(
            &config,
            &mut pressed,
            std::ptr::null_mut(),
            &mut verification_checked,
        )
    };
    if hr != 0 {
        return None;
    }
    let choice = match pressed {
        TD_BUTTON_MINIMIZE_TO_TRAY => CloseChoice::MinimizeToTray,
        TD_BUTTON_EXIT_DIRECTLY => CloseChoice::Exit,
        // IDCANCEL、Esc、标题栏关闭与任何非预期按钮一律按取消处理，绝不误记或误退出。
        _ => CloseChoice::Cancel,
    };
    let remember = choice != CloseChoice::Cancel && verification_checked != 0;
    Some(AskOutcome::new(choice, remember))
}

/// 窗口类样式常量（避免在别处重复魔法数字）。
pub const CLASS_STYLE_HREDRAW_VREDRAW: WNDCLASS_STYLES = 0x0003;
