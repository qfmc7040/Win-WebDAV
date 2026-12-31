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
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu, DestroyWindow,
    GetWindowRect, MINMAXINFO,
    MessageBoxW, PostMessageW, SetForegroundWindow, TrackPopupMenu, MB_ICONINFORMATION, MB_OK,
    MF_DISABLED, MF_GRAYED, MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN,
    WM_NULL, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, IsWindowVisible, MoveWindow, RegisterWindowMessageW, SendMessageW,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, UpdateLayeredWindow, BM_GETCHECK,
    BM_SETCHECK, BM_SETIMAGE, BS_AUTOCHECKBOX, BS_ICON, BS_OWNERDRAW, BS_RADIOBUTTON, HICON,
    IMAGE_ICON, CBS_DROPDOWNLIST, CBS_HASSTRINGS,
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
use crate::layout::{scale, Layout, Rect, MIN_CLIENT_HEIGHT, MIN_CLIENT_WIDTH};
use crate::license::{WINFSP_COPYRIGHT_NOTICE, WINFSP_PROJECT_URL};
use crate::model::{
    IDC_ABOUT_APP_NAME, IDC_ABOUT_AUTHOR_LINK, IDC_ABOUT_CARD, IDC_ABOUT_DETAIL, IDC_ABOUT_LICENSE_BACK,
    IDC_ABOUT_LICENSE_BTN, IDC_ABOUT_REPO_LINK, IDC_AUTO_CONNECT_CHECK, IDC_AUTOSTART_CHECK,
    IDC_CACHE_BROWSE, IDC_CACHE_DIR_EDIT, IDC_CACHE_FOLDER_BTN, IDC_CACHE_RESET, IDC_CAPTION, IDC_CONNECT,
    IDC_DETAILS_BTN, IDC_DISCONNECT, IDC_DRIVE_COMBO, IDC_DRIVE_LIST, IDC_GROUP_DRIVES,
    IDC_GROUP_PREFERENCES, IDC_GROUP_SETTINGS, IDC_HOME_STATUS, IDC_LABEL_CACHE_DIR,
    IDC_LABEL_CLOSE_SECTION, IDC_LABEL_DRIVE, IDC_LABEL_LANGUAGE, IDC_LABEL_MODE, IDC_LABEL_NAME,
    IDC_LABEL_PASSWORD, IDC_LABEL_PROFILE, IDC_LABEL_URL, IDC_LABEL_USERNAME, IDC_LANGUAGE_COMBO,
    IDC_LICENSE_COPYRIGHT, IDC_LICENSE_NOTE, IDC_LICENSE_THIRD_PARTY, IDC_LICENSE_URL,
    IDC_MANAGE_PROFILES, IDC_MODE_COMBO, IDC_MOUNT_STATUS, IDC_MOUNT_SUMMARY, IDC_NAME_EDIT,
    IDC_NAV_ABOUT, IDC_NAV_HOME, IDC_NAV_MOUNT, IDC_NAV_SETTINGS, IDC_OPEN_EXPLORER,
    IDC_PAGE_TITLE, IDC_PASSWORD_EDIT, IDC_PROFILE_COMBO, IDC_RADIO_CLOSE_ASK,
    IDC_RADIO_CLOSE_EXIT, IDC_RADIO_CLOSE_MINIMIZE, IDC_REFRESH, IDC_REMEMBER_CHECK,
    IDC_SAVE_PROFILE, IDC_SETTINGS_GROUP_ADVANCED, IDC_SETTINGS_GROUP_GENERAL,
    IDC_SETTINGS_GROUP_STARTUP, IDC_SETTINGS_STATUS, IDC_SILENT_START_CHECK, IDC_STATUS_EDIT,
    IDC_ABOUT_TAGLINE,
    IDC_URL_EDIT, IDC_USERNAME_EDIT, IDM_PROFILE_DELETE, IDM_PROFILE_NEW,
};
use crate::util::{to_wide, wipe_u16};

/// 所有界面控件的 HWND。仅由 UI 线程读写。
#[derive(Clone, Copy)]
pub struct Controls {
    pub caption: HWND,
    /// 一级导航（三个主要任务）+ 左下角「关于与许可」次要入口，始终可见。
    pub nav_home: HWND,
    pub nav_mount: HWND,
    pub nav_settings: HWND,
    pub nav_about: HWND,
    /// 当前页标题（不再有页副标题）。
    pub page_title: HWND,
    /// 已挂载页。
    pub mount_summary: HWND,
    pub group_drives: HWND,
    pub list: HWND,
    pub refresh: HWND,
    pub disconnect: HWND,
    pub open_explorer: HWND,
    pub mount_status: HWND,
    /// 连接页（原首页）。
    pub group_settings: HWND,
    pub label_profile: HWND,
    pub profile_combo: HWND,
    pub manage_profiles: HWND,
    pub label_name: HWND,
    pub name_edit: HWND,
    pub label_url: HWND,
    pub url_edit: HWND,
    pub label_drive: HWND,
    pub drive_combo: HWND,
    pub label_username: HWND,
    pub username_edit: HWND,
    pub label_password: HWND,
    pub password_edit: HWND,
    pub remember_check: HWND,
    pub connect: HWND,
    pub save_profile: HWND,
    pub home_status: HWND,
    /// 设置页：常规 / 启动与托盘 / 高级 三组。
    pub group_preferences: HWND,
    pub settings_group_general: HWND,
    pub label_language: HWND,
    pub language_combo: HWND,
    pub label_mode: HWND,
    pub mode_combo: HWND,
    pub label_close_section: HWND,
    pub radio_close_ask: HWND,
    pub radio_close_minimize: HWND,
    pub radio_close_exit: HWND,
    pub settings_group_startup: HWND,
    pub autostart_check: HWND,
    pub auto_connect_check: HWND,
    pub silent_start_check: HWND,
    pub settings_group_advanced: HWND,
    pub label_cache_dir: HWND,
    pub cache_dir_edit: HWND,
    /// 路径框右侧、Windows 原生样式的文件夹图标按钮。
    pub cache_folder_btn: HWND,
    /// 文件夹按钮使用的系统库存图标；窗口销毁后由 AppState 调用 DestroyIcon 释放一次。
    pub cache_folder_icon: HICON,
    pub cache_browse: HWND,
    pub cache_reset: HWND,
    pub settings_status: HWND,
    /// 关于与许可：摘要视图 + 完整声明二级视图。
    pub about_card: HWND,
    pub about_app_name: HWND,
    pub about_tagline: HWND,
    pub about_repo_link: HWND,
    pub about_author_link: HWND,
    pub license_copyright: HWND,
    pub license_url: HWND,
    pub license_note: HWND,
    pub license_third_party: HWND,
    pub about_license_btn: HWND,
    pub about_detail: HWND,
    pub about_license_back: HWND,
    /// 底部一行全局状态与「查看详情」。
    pub status_edit: HWND,
    pub details_btn: HWND,
}

impl Controls {
    /// 全部控件句柄，供统一设置字体等操作使用。
    pub fn handles(&self) -> [HWND; 66] {
        [
            self.caption, self.nav_home, self.nav_mount, self.nav_settings, self.nav_about,
            self.page_title, self.mount_summary, self.group_drives, self.list, self.refresh,
            self.disconnect, self.open_explorer, self.mount_status, self.group_settings,
            self.label_profile, self.profile_combo, self.manage_profiles, self.label_name,
            self.name_edit, self.label_url, self.url_edit, self.label_drive, self.drive_combo,
            self.label_username, self.username_edit, self.label_password, self.password_edit,
            self.remember_check, self.connect, self.save_profile, self.home_status,
            self.group_preferences, self.settings_group_general, self.label_language,
            self.language_combo, self.label_mode, self.mode_combo, self.label_close_section,
            self.radio_close_ask, self.radio_close_minimize, self.radio_close_exit,
            self.settings_group_startup, self.autostart_check, self.auto_connect_check,
            self.silent_start_check, self.settings_group_advanced, self.label_cache_dir,
            self.cache_dir_edit, self.cache_folder_btn, self.cache_browse, self.cache_reset,
            self.settings_status,
            self.about_card, self.about_app_name, self.about_tagline, self.about_repo_link,
            self.about_author_link, self.license_copyright, self.license_url, self.license_note,
            self.license_third_party, self.about_license_btn, self.about_detail,
            self.about_license_back, self.status_edit, self.details_btn,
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
    parent: HWND, hinstance: HINSTANCE, class_name: &str, text: &str, style: u32,
    ex_style: u32, id: u16, rect: Rect, height_override: Option<i32>,
) -> HWND {
    let class_w = to_wide(class_name);
    let text_w = to_wide(text);
    let height = height_override.unwrap_or(rect.h);
    // SAFETY: 所有字符串在调用期间存活；parent/hinstance 来自当前 UI 线程已创建的窗口。
    unsafe {
        CreateWindowExW(ex_style, class_w.as_ptr(), text_w.as_ptr(), style, rect.x, rect.y,
            rect.w, height, parent, id as usize as *mut core::ffi::c_void, hinstance,
            std::ptr::null())
    }
}

/// 按布局创建全部子控件，并返回句柄集合。
///
/// 普通按钮统一 owner-draw（主/次/文字/危险四级由 theme 决定）；导航也是 owner-draw BUTTON，
/// 但绘制为无边框列表项。软件数据目录右侧的文件夹图标按钮保留 Windows 原生 BUTTON 主题样式；
/// 复选框与单选保留系统原生交互与无障碍行为。
pub fn create_controls(parent: HWND, hinstance: HINSTANCE, layout: &Layout) -> Controls {
    let base = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
    let tab = base | WS_TABSTOP;
    let edit_style = tab | (ES_LEFT as u32) | (ES_AUTOHSCROLL as u32);
    let edit_ex = WS_EX_CLIENTEDGE;
    let text_style = base | SS_LEFT | SS_CENTERIMAGE | SS_NOPREFIX;
    let button = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "BUTTON", text, tab | BS_OWNERDRAW as u32, 0, id, rect, None)
    };
    let label = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "STATIC", text, text_style, 0, id, rect, None)
    };
    let text_link = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "STATIC", text, text_style | SS_NOTIFY, 0, id, rect, None)
    };
    let edit = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "EDIT", text, edit_style, edit_ex, id, rect, None)
    };
    let check = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "BUTTON", text, tab | (BS_AUTOCHECKBOX as u32), 0, id, rect, None)
    };
    let radio = |text: &str, id: u16, rect: Rect| {
        create_child(parent, hinstance, "BUTTON", text, tab | (BS_RADIOBUTTON as u32), 0, id, rect, None)
    };
    let combo_style = tab | WS_VSCROLL | (CBS_DROPDOWNLIST as u32) | (CBS_HASSTRINGS as u32);
    let combo = |id: u16, rect: Rect| {
        create_child(parent, hinstance, "COMBOBOX", "", combo_style, 0, id, rect, Some(layout.combo_total_h))
    };

    let caption = label("WinWebDAV", IDC_CAPTION, layout.caption);
    // 一级导航与关于入口都使用同一 owner-draw BUTTON；样式由 theme::draw_nav 统一绘制。
    let nav_home = button(i18n::t("nav.home"), IDC_NAV_HOME, layout.nav_home);
    let nav_mount = button(i18n::t("nav.mount"), IDC_NAV_MOUNT, layout.nav_mount);
    let nav_settings = button(i18n::t("nav.settings"), IDC_NAV_SETTINGS, layout.nav_settings);
    let nav_about = button(i18n::t("nav.about"), IDC_NAV_ABOUT, layout.nav_about);
    let page_title = label(i18n::t("page.home.title"), IDC_PAGE_TITLE, layout.page_title);

    // ---------- 已挂载 ----------
    let group_drives = create_child(parent, hinstance, "BUTTON", i18n::t("win.group.drives"),
        base | BS_OWNERDRAW as u32, 0, IDC_GROUP_DRIVES, layout.group_drives, None);
    let list_style = tab | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER;
    let list = create_child(parent, hinstance, "SysListView32", "", list_style, WS_EX_CLIENTEDGE,
        IDC_DRIVE_LIST, layout.list, None);
    // SAFETY: list 为刚创建的 ListView；仅发送窗口消息设置扩展样式。
    unsafe {
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0,
            (LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_DOUBLEBUFFER) as LPARAM);
    }
    let mount_summary = label(i18n::t("win.mount_summary.initial"), IDC_MOUNT_SUMMARY, layout.mount_summary);
    let refresh = button(i18n::t("win.refresh"), IDC_REFRESH, layout.refresh);
    let disconnect = button(i18n::t("win.disconnect"), IDC_DISCONNECT, layout.disconnect);
    let open_explorer = button(i18n::t("win.open_explorer"), IDC_OPEN_EXPLORER, layout.open_explorer);
    let mount_status = label("", IDC_MOUNT_STATUS, layout.mount_status);

    // ---------- 连接 ----------
    let group_settings = create_child(parent, hinstance, "BUTTON", i18n::t("win.group.settings"),
        base | BS_OWNERDRAW as u32, 0, IDC_GROUP_SETTINGS, layout.group_settings, None);
    let label_profile = label(i18n::t("win.label.profile"), IDC_LABEL_PROFILE, layout.label_profile);
    let profile_combo = combo(IDC_PROFILE_COMBO, layout.profile_combo);
    let manage_profiles = button(i18n::t("win.manage_profiles"), IDC_MANAGE_PROFILES, layout.manage_profiles);
    let label_name = label(i18n::t("win.label.name"), IDC_LABEL_NAME, layout.label_name);
    let name_edit = edit("", IDC_NAME_EDIT, layout.name_edit);
    let label_url = label(i18n::t("win.label.url"), IDC_LABEL_URL, layout.label_url);
    let url_edit = edit("", IDC_URL_EDIT, layout.url_edit);
    let label_drive = label(i18n::t("win.label.drive"), IDC_LABEL_DRIVE, layout.label_drive);
    let drive_combo = combo(IDC_DRIVE_COMBO, layout.drive_combo);
    let label_username = label(i18n::t("win.label.username"), IDC_LABEL_USERNAME, layout.label_username);
    let username_edit = edit("", IDC_USERNAME_EDIT, layout.username_edit);
    let label_password = label(i18n::t("win.label.password"), IDC_LABEL_PASSWORD, layout.label_password);
    let password_edit = create_child(parent, hinstance, "EDIT", "",
        edit_style | (ES_PASSWORD as u32), edit_ex, IDC_PASSWORD_EDIT, layout.password_edit, None);
    let remember_check = check(i18n::t("win.remember"), IDC_REMEMBER_CHECK, layout.remember_check);
    let connect = button(i18n::t("win.connect"), IDC_CONNECT, layout.connect);
    let save_profile = button(i18n::t("win.save_profile"), IDC_SAVE_PROFILE, layout.save_profile);
    let home_status = label("", IDC_HOME_STATUS, layout.home_status);

    // ---------- 设置：三组标题 + 对应控件 ----------
    // 卡片本身不绘制总标题，三个分组标题由静态文本承担，避免第四层标题叠加。
    let group_preferences = create_child(parent, hinstance, "BUTTON", "",
        base | BS_OWNERDRAW as u32, 0, IDC_GROUP_PREFERENCES, layout.group_preferences, None);
    let settings_group_general = label(i18n::t("win.settings.general"), IDC_SETTINGS_GROUP_GENERAL, layout.settings_group_general);
    let label_language = label(i18n::t("win.label.language"), IDC_LABEL_LANGUAGE, layout.label_language);
    let language_combo = combo(IDC_LANGUAGE_COMBO, layout.language_combo);
    let label_mode = label(i18n::t("win.label.mode"), IDC_LABEL_MODE, layout.label_mode);
    let mode_combo = combo(IDC_MODE_COMBO, layout.mode_combo);
    let label_close_section = label(i18n::t("win.label.close_section"), IDC_LABEL_CLOSE_SECTION, layout.label_close_section);
    let radio_close_ask = radio(i18n::t("win.radio.close_ask"), IDC_RADIO_CLOSE_ASK, layout.radio_close_ask);
    let radio_close_minimize = radio(i18n::t("win.radio.close_minimize"), IDC_RADIO_CLOSE_MINIMIZE, layout.radio_close_minimize);
    let radio_close_exit = radio(i18n::t("win.radio.close_exit"), IDC_RADIO_CLOSE_EXIT, layout.radio_close_exit);
    let settings_group_startup = label(i18n::t("win.settings.startup"), IDC_SETTINGS_GROUP_STARTUP, layout.settings_group_startup);
    let autostart_check = check(i18n::t("win.autostart"), IDC_AUTOSTART_CHECK, layout.autostart_check);
    let auto_connect_check = check(i18n::t("win.auto_connect"), IDC_AUTO_CONNECT_CHECK, layout.auto_connect_check);
    let silent_start_check = check(i18n::t("win.silent_start"), IDC_SILENT_START_CHECK, layout.silent_start_check);
    let settings_group_advanced = label(i18n::t("win.settings.advanced"), IDC_SETTINGS_GROUP_ADVANCED, layout.settings_group_advanced);
    let label_cache_dir = label(i18n::t("win.label.cache_dir"), IDC_LABEL_CACHE_DIR, layout.label_cache_dir);
    let cache_style = tab | (ES_LEFT as u32) | (ES_AUTOHSCROLL as u32) | (ES_READONLY as u32);
    let cache_dir_edit = create_child(parent, hinstance, "EDIT", "", cache_style, WS_EX_CLIENTEDGE,
        IDC_CACHE_DIR_EDIT, layout.cache_dir_edit, None);
    // 文件夹图标按钮：BS_ICON + 系统库存文件夹图标，由系统主题原生绘制（不进入 owner-draw 分支）。
    let cache_folder_btn = create_child(
        parent, hinstance, "BUTTON", i18n::t("win.cache.pick_folder"),
        tab | BS_ICON as u32, 0, IDC_CACHE_FOLDER_BTN, layout.cache_folder_btn, None,
    );
    let cache_folder_icon = crate::icon::load_folder_icon();
    if !cache_folder_btn.is_null() && !cache_folder_icon.is_null() {
        // SAFETY: BM_SETIMAGE 仅把图标绑定到按钮；句柄由 Controls 保管，
        // 等按钮窗口销毁后统一 DestroyIcon，避免绘制期间提前释放。
        unsafe {
            SendMessageW(
                cache_folder_btn,
                BM_SETIMAGE,
                IMAGE_ICON as WPARAM,
                cache_folder_icon as LPARAM,
            );
        }
    }
    let cache_browse = button(i18n::t("win.cache.browse"), IDC_CACHE_BROWSE, layout.cache_browse);
    let cache_reset = button(i18n::t("win.cache.reset"), IDC_CACHE_RESET, layout.cache_reset);
    let settings_status = label("", IDC_SETTINGS_STATUS, layout.settings_status);

    // ---------- 关于与许可 ----------
    let about_card = create_child(parent, hinstance, "BUTTON", "",
        base | BS_OWNERDRAW as u32, 0, IDC_ABOUT_CARD, layout.about_card, None);
    let about_app_name = label("", IDC_ABOUT_APP_NAME, layout.about_app_name);
    let about_tagline = label(i18n::t("page.about.subtitle"), IDC_ABOUT_TAGLINE, layout.about_tagline);
    let about_repo_link = text_link(about::project_repo_link_text(), IDC_ABOUT_REPO_LINK, layout.about_repo_link);
    let about_author_link = text_link(about::author_github_link_text(), IDC_ABOUT_AUTHOR_LINK, layout.about_author_link);
    let license_copyright = label(WINFSP_COPYRIGHT_NOTICE, IDC_LICENSE_COPYRIGHT, layout.license_copyright);
    let license_url = text_link(WINFSP_PROJECT_URL, IDC_LICENSE_URL, layout.license_url);
    let license_note = label(crate::license::license_brief_note(), IDC_LICENSE_NOTE, layout.license_note);
    let license_third_party = label(crate::license::license_third_party_note(), IDC_LICENSE_THIRD_PARTY, layout.license_third_party);
    let about_license_btn = button(i18n::t("win.about.license_btn"), IDC_ABOUT_LICENSE_BTN, layout.about_license_btn);
    let about_license_back = button(i18n::t("win.about.license_back"), IDC_ABOUT_LICENSE_BACK, layout.about_license_back);
    let detail_style = tab | WS_VSCROLL | (ES_MULTILINE as u32) | (ES_READONLY as u32)
        | (ES_LEFT as u32) | (ES_AUTOVSCROLL as u32) | (ES_NOHIDESEL as u32);
    let about_detail = create_child(parent, hinstance, "EDIT", "", detail_style, 0,
        IDC_ABOUT_DETAIL, layout.about_detail, None);

    // ---------- 底部一行全局状态（不进入 Tab 顺序） + 查看详情 ----------
    let status_style = base | (ES_READONLY as u32) | (ES_LEFT as u32) | (ES_AUTOHSCROLL as u32);
    let status_edit = create_child(parent, hinstance, "EDIT", "", status_style, 0,
        IDC_STATUS_EDIT, layout.status_edit, None);
    let details_btn = button(i18n::t("win.details"), IDC_DETAILS_BTN, layout.details_btn);

    // 四张页面卡片是 owner-draw 的 BUTTON，只承担背景/描边绘制。Win32 子窗口按创建顺序排 Z 序，
    // 卡片先创建会压在其后创建的全部控件之上（句柄存在、IsWindowVisible 为真，但实际被遮住）。
    // 因此创建完成后必须把卡片移到同级 Z 序底部，确保输入框、按钮、列表与文字可见且可点击。
    for card in [group_drives, group_settings, group_preferences, about_card] {
        send_groupbox_to_bottom(card);
    }

    Controls {
        caption, nav_home, nav_mount, nav_settings, nav_about, page_title,
        mount_summary, group_drives, list, refresh, disconnect, open_explorer, mount_status,
        group_settings, label_profile, profile_combo, manage_profiles, label_name, name_edit,
        label_url, url_edit, label_drive, drive_combo, label_username, username_edit,
        label_password, password_edit, remember_check, connect, save_profile, home_status,
        group_preferences, settings_group_general, label_language, language_combo, label_mode,
        mode_combo, label_close_section, radio_close_ask, radio_close_minimize, radio_close_exit,
        settings_group_startup, autostart_check, auto_connect_check, silent_start_check,
        settings_group_advanced, label_cache_dir, cache_dir_edit, cache_folder_btn,
        cache_folder_icon, cache_browse, cache_reset, settings_status, about_card, about_app_name,
        about_tagline, about_repo_link,
        about_author_link, license_copyright, license_url, license_note, license_third_party,
        about_license_btn, about_detail, about_license_back, status_edit, details_btn,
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

/// 将仅作卡片背景的 owner-draw 控件放到同级控件 Z 序底部，确保内部控件可见并可响应命中测试。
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

/// 客户区像素尺寸对应的整窗尺寸（含标题栏与可缩放边框，使用指定 DPI）。
pub fn window_size_for_client(style: u32, ex_style: u32, dpi: u32, client_w: i32, client_h: i32) -> (i32, i32) {
    let dpi = dpi.max(48);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: client_w.max(1),
        bottom: client_h.max(1),
    };
    // SAFETY: rc 是有效输入输出矩形；样式与本应用主窗口一致。
    let ok = unsafe { AdjustWindowRectExForDpi(&mut rc, style, 0, ex_style, dpi) };
    if ok == 0 {
        // 旧系统没有 ForDpi 版本时退回按线程 DPI 计算的旧 API。
        // SAFETY: rc 仍是有效输入输出矩形。
        unsafe {
            let _ = AdjustWindowRectEx(&mut rc, style, 0, ex_style);
        }
    }
    ((rc.right - rc.left).max(1), (rc.bottom - rc.top).max(1))
}

/// 处理 WM_GETMINMAXINFO：把最小跟踪尺寸设为能容纳最小客户区（MIN_CLIENT_WIDTH×MIN_CLIENT_HEIGHT DIP）
/// 的整窗尺寸。窗口可继续放大/最大化，但不能被拖到小于最小客户区的尺寸。
pub fn enforce_min_track_size(hwnd: HWND, lparam: LPARAM) {
    if lparam == 0 {
        return;
    }
    // SAFETY: lParam 来自 WM_GETMINMAXINFO，是指向系统 MINMAXINFO 的有效可写指针；仅在本次调用内使用。
    let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
    // SAFETY: GetDpiForWindow/GetDpiForSystem 只读；创建早期 GetDpiForWindow 可能返回 0，退回系统 DPI。
    let mut dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi < 48 {
        dpi = unsafe { GetDpiForSystem() };
    }
    if dpi < 48 {
        dpi = 96;
    }
    let min_cw = scale(MIN_CLIENT_WIDTH, dpi);
    let min_ch = scale(MIN_CLIENT_HEIGHT, dpi);
    let (min_w, min_h) = window_size_for_client(
        crate::ui::WINDOW_STYLE,
        crate::ui::WINDOW_EX_STYLE,
        dpi,
        min_cw,
        min_ch,
    );
    info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(min_w);
    info.ptMinTrackSize.y = info.ptMinTrackSize.y.max(min_h);
    info.ptMaxTrackSize.x = info.ptMaxTrackSize.x.max(info.ptMinTrackSize.x);
    info.ptMaxTrackSize.y = info.ptMaxTrackSize.y.max(info.ptMinTrackSize.y);
}

/// 创建页面标题字体（16pt 半粗，按 DPI 缩放，ClearType）。失败时返回空指针。
pub fn create_page_title_font(dpi: u32) -> HFONT {
    create_font(dpi, 16, 600)
}

/// 在「管理配置…」按钮下方弹出原生菜单，返回被选中的命令 ID（0 表示取消）。
///
/// 必须在 AppState 借用之外调用：TrackPopupMenu 的模态循环会派发消息并重入窗口过程。
pub fn show_profile_menu(owner: HWND, anchor: HWND, can_delete: bool) -> u32 {
    // SAFETY: CreatePopupMenu 返回空句柄表示失败，此时不调用任何菜单 API。
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return 0;
    }
    let add = |id: u32, text: &str, enabled: bool| {
        let wide = to_wide(text);
        let flags = MF_STRING | if enabled { 0 } else { MF_DISABLED | MF_GRAYED };
        // SAFETY: wide 在调用期间以 NUL 结尾；AppendMenuW 复制字符串内容。
        unsafe { AppendMenuW(menu, flags, id as usize, wide.as_ptr()) != 0 }
    };
    let _ = add(IDM_PROFILE_NEW, i18n::t("win.menu.new_profile"), true);
    let _ = add(IDM_PROFILE_DELETE, i18n::t("win.menu.delete_profile"), can_delete);
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    // SAFETY: anchor 为「管理配置…」按钮句柄；GetWindowRect 只读其屏幕矩形。
    unsafe {
        let _ = GetWindowRect(anchor, &mut rc);
        let _ = SetForegroundWindow(owner);
    }
    // SAFETY: menu 在调用期间存活；TPM_RETURNCMD 使返回值即命令 ID，不发送 WM_COMMAND。
    let command = unsafe {
        TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            rc.left, rc.bottom + 2, 0, owner, std::ptr::null())
    };
    // SAFETY: 销毁本次弹出的菜单；PostMessageW(WM_NULL) 唤醒消息循环收尾。
    unsafe {
        DestroyMenu(menu);
        let _ = PostMessageW(owner, WM_NULL, 0, 0);
    }
    command.max(0) as u32
}

/// 显示只读详情对话框（长错误/完整提示）。必须在 AppState 借用之外调用。
pub fn show_details(owner: HWND, title: &str, text: &str) {
    let title_w = to_wide(title);
    let text_w = to_wide(text);
    // SAFETY: 两个宽字符串在调用期间存活且 NUL 结尾；调用方不持有 AppState 借用。
    unsafe {
        MessageBoxW(owner, text_w.as_ptr(), title_w.as_ptr(), MB_OK | MB_ICONINFORMATION);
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
/// 使用 Shell 原生 SHBrowseForFolderW（BIF_NEWDIALOGSTYLE）而非 IFileOpenDialog：
/// 后者依赖系统 FileOpenDialog COM 类注册，部分环境会将其替换为不兼容的第三方实现而卡住。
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
