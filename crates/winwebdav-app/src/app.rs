//! 应用状态、事件处理与主窗口过程（全部在 UI 线程执行）。

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, InvalidateRect, SetBkColor, SetBkMode, SetTextColor, HDC, HGDIOBJ, TRANSPARENT,
};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::UI::Controls::{
    EM_SETSEL, LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_DELETEALLITEMS,
    LVM_ENSUREVISIBLE, LVM_GETNEXTITEM, LVM_INSERTITEMW, LVM_SETITEMSTATE, LVM_SETITEMTEXTW,
    LVNI_SELECTED, LVN_ITEMCHANGED, NMHDR, NM_DBLCLK,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Shell::{ShellExecuteW, NIN_SELECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, DefWindowProcW, DestroyIcon, DestroyWindow, GetClientRect,
    GetForegroundWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindow, PostMessageW,
    PostQuitMessage, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, BN_CLICKED, CBN_SELCHANGE, GWLP_USERDATA, IDCANCEL, IDOK,
    SIZE_MINIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM,
    WM_ENDSESSION, WM_GETMINMAXINFO, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NCCREATE, WM_NCDESTROY,
    WM_NOTIFY, WM_NULL, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SIZE,
};
use winwebdav_core::{
    switch_data_dir, winfsp_availability, ConnectionProfile, CoreResult, DriveInfo,
    DrivePreference, MountMode, ShutdownOutcome, StorageResolution, UnmountOutcomeV2,
    WinFspAvailability, WinWebDavService, APP_VERSION,
};

use crate::about;
use crate::autostart::{AutostartService, AutostartState, AutostartToggleOutcome, LaunchMode};
use crate::close_policy::{AppliedClose, AskOutcome, CloseChoice, CloseDecision, ClosePolicy};
use crate::i18n::{self, t, tf};
use crate::jobs::{
    self, ConnectRequest, ConnectSuccess, JobMessage, JobQueue, JobResult, PersistOutcome,
    SaveRequest, SaveSuccess,
};
use crate::layout::{scale, Layout};
use crate::license::WINFSP_PROJECT_URL;
use crate::lifecycle::{ExitController, ExitTrigger};
use crate::messages;
use crate::model::{self, HttpRisk, Page, StatusLevel, StatusUpdate};
use crate::remount::{self, AutoRemountReport, MountLink, RecordUpdate};
use crate::settings::{
    CloseAction, LoadStatus, LoadedUiSettings, MountModeSetting, SaveError, UiSettings, UiStore,
};
use crate::theme;
use crate::tray::{self, PopupMenu, TrayDriveStatus, TrayIcon};
use crate::util::{sanitize_inline, to_edit_text, to_wide};
use crate::win::{self, Controls};

/// GetDriveTypeW 返回 DRIVE_REMOTE 的数值（windows-sys 将常量放在未启用的命名空间）。
const DRIVE_TYPE_REMOTE: u32 = 4;
/// NOTIFYICON_VERSION_4 的键盘激活回调（NIN_KEYSELECT = WM_USER + 1；windows-sys 0.59 未导出该名称）。
const NIN_KEYSELECT_EVENT: u32 = 1025;

thread_local! {
    /// 正在向 ListView 写入/选择条目时为 true；此期间同步到达的 WM_NOTIFY 一律忽略，
    /// 既避免误把程序性选中当成用户操作，也避免重入访问 AppState。
    static LIST_UPDATING: Cell<bool> = const { Cell::new(false) };
}

/// 一项在途后台任务。
pub struct PendingJob {
    pub request_id: u64,
    /// 提交前拥有键盘焦点的控件；完成后若仍可用则恢复焦点。
    pub restore_focus: HWND,
    /// 后台结果应显示在哪个页面的内联状态区（连接页/挂载页/设置页）或底部全局状态。
    pub status_target: StatusTarget,
}

/// 需要在消息循环中、AppState 借用之外执行的 UI 动作。
///
/// 原生任务对话框与 TrackPopupMenu 都有模态消息循环，会重入窗口过程；因此窗口过程只记录意图，
/// 由 pump_ui_actions 在释放 AppState 借用后执行，返回后再重新借用以应用结果。
enum UiAction {
    ShowMainWindow,
    ShowTrayMenu {
        lines: Vec<String>,
        ask_checked: bool,
        autostart_checked: bool,
    },
    AskClose,
    /// 在消息循环中打开原生文件夹选择器；期间不持有 AppState 借用。
    PickCacheDirectory,
    /// 恢复默认数据目录前的确认（在消息循环中执行）。
    ResetCacheDirectory,
    /// 弹出首页「管理配置…」菜单并在返回后执行选择（在消息循环中执行）。
    ShowProfileMenu { can_delete: bool },
    /// 查看长状态/错误全文（在消息循环中弹出只读对话框）。
    ShowDetails { text: String },
    MinimizeToTray,
    Exit(ExitTrigger),
    /// 后台 shutdown 已 clean 且 auto_remount 已清理；在 AppState 借用之外移除托盘/销毁窗口。
    FinalizeExit,
}

/// 主窗口的 UI 线程状态。仅由 UI 线程访问（通过 GWLP_USERDATA 指针）。
pub struct AppState {
    pub hwnd: HWND,
    /// 当前可见页面；默认首页，切页只改可见性/焦点，不清状态区消息。
    pub active_page: Page,
    pub dpi: u32,
    pub font: HGDIOBJ,
    /// 品牌、卡片/分组标题共用的半粗体标题字体（11pt）。
    pub heading_font: HGDIOBJ,
    /// 页面标题字体（16pt 半粗）。
    pub page_title_font: HGDIOBJ,
    pub layout: Layout,
    pub controls: Controls,
    pub service: Option<Arc<WinWebDavService>>,
    /// v2 统一驱动器视图：自有 WinFsp 虚拟盘 + WNet 映射（外部只读展示）。
    pub drives: Vec<DriveInfo>,
    pub profiles: Vec<ConnectionProfile>,
    pub selected_profile_id: Option<String>,
    pub pending: Option<PendingJob>,
    pub next_request_id: u64,
    pub queue: JobQueue,
    pub alive: Arc<AtomicBool>,
    pub status_level: StatusLevel,
    pub columns_ready: bool,
    /// ui.json 的内存副本（close_action 是关闭决策的唯一内存来源）。
    pub settings: UiSettings,
    /// ui.json 的唯一读写入口；APPDATA 不可用时仍为 None 路径的安全存储。
    pub store: UiStore,
    /// 当前解析的软件数据目录（默认安装目录 data\\，含旧版迁移与回退信息）。
    pub storage: Option<StorageResolution>,
    /// 启动时 ui.json 无效/不可持久化的非阻塞提示；在首次刷新结果后追加显示。
    pub startup_notice: Option<String>,
    /// 常驻通知区图标（NIM_ADD/NIM_MODIFY/NIM_DELETE 与 TaskbarCreated 恢复）。
    pub tray: TrayIcon,
    /// RegisterWindowMessageW("TaskbarCreated") 返回的动态消息 ID；0 表示注册失败。
    pub taskbar_created_message: u32,
    /// 统一安全退出协调器与可观察信号。
    pub exit: ExitController,
    /// 窗口过程记录的延迟意图：均由消息循环的 pump_ui_actions 消费。
    pub pending_close_request: bool,
    pub close_dialog_active: bool,
    pub pending_tray_menu: bool,
    pub tray_menu_active: bool,
    pub pending_pick_cache: bool,
    pub pending_show_window: bool,
    pub pending_exit_trigger: Option<ExitTrigger>,
    /// 启动模式：仅精确 --minimized-to-tray 时为 MinimizedToTray。
    pub launch_mode: LaunchMode,
    /// 本次启动是否应保持主窗口隐藏（需 MinimizedToTray 且托盘 NIM_ADD 成功；否则回退显示）。
    pub starts_hidden: bool,
    /// 开机自启 UI 服务（真实 HKCU Run 后端仅在用户显式勾选/取消勾选时写）。
    pub autostart: AutostartService,
    /// 启动时对 HKCU Run 的只读观察结果（用于复选框回显）。
    pub autostart_state: AutostartState,
    /// 本次 GUI 实例的盘符→配置关联（卸载成功时据此移除对应 auto_remount 记录）。
    pub mounted_links: Vec<MountLink>,
    /// 最近一次只读探测的 WinFsp 可用性（仅用于状态展示，不自动切换模式）。
    pub winfsp_status: Option<WinFspAvailability>,
    /// 后台 shutdown 已 clean：下一次 pump_ui_actions 在借用之外完成退出收尾。
    pub pending_finalize_exit: bool,
    /// 各页卡片底部内联状态：级别 + 原始全文（用于「详情」）。
    home_status_level: StatusLevel,
    home_status_text: String,
    mount_status_level: StatusLevel,
    mount_status_text: String,
    settings_status_level: StatusLevel,
    settings_status_text: String,
    /// 底部一行全局状态（后台/跨页消息）的原始全文。
    global_status_text: String,
    /// 关于页：是否正在显示完整开源许可与第三方声明的二级视图。
    pub about_license_open: bool,
    /// 延迟 UI 动作标志（在消息循环中、释放 AppState 借用后执行模态调用）。
    pending_profile_menu: bool,
    pending_reset_cache: bool,
    pending_show_details: bool,
    /// 当前在途任务的结果反馈目标（由 PendingJob 带入）。
    job_target: StatusTarget,
}

/// 任务/反馈的落点：页面内联状态或底部全局状态。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusTarget {
    Global,
    Home,
    Mount,
    Settings,
}

impl AppState {
    pub fn new(
        hwnd: HWND,
        dpi: u32,
        layout: Layout,
        controls: Controls,
        queue: JobQueue,
        launch_mode: LaunchMode,
        storage: Option<StorageResolution>,
        store: UiStore,
        loaded: LoadedUiSettings,
    ) -> Self {
        // ui.json 已由 run_gui 预读（静默启动需在创建窗口前决定样式）；language 必为已注册语言，
        // 先选定当前线程语言，再生成启动提示等全部文案。
        let _ = i18n::set_locale(&loaded.settings.language);
        let mut startup_notice = match &loaded.status {
            LoadStatus::Invalid(error) => Some(messages::format_settings_invalid(*error).text),
            LoadStatus::Unavailable => Some(messages::format_settings_unavailable().text),
            LoadStatus::Missing | LoadStatus::Loaded => None,
        };
        let autostart = AutostartService::production();
        let autostart_state = autostart.observe();
        if let Some(text) = autostart_notice(autostart_state) {
            append_startup_notice(&mut startup_notice, text);
        }
        if let Some(resolved) = &storage {
            if resolved.migrated_from_legacy {
                let path = resolved.data_dir.display().to_string();
                append_startup_notice(
                    &mut startup_notice,
                    tf("app.notice.storage_migrated", &[("path", &path)]),
                );
            }
            if let Some(notice) = &resolved.notice {
                append_startup_notice(&mut startup_notice, notice.clone());
            }
        }
        let taskbar_created_message = win::register_window_message("TaskbarCreated");
        Self {
            hwnd,
            active_page: Page::Home,
            dpi,
            font: std::ptr::null_mut(),
            heading_font: std::ptr::null_mut(),
            page_title_font: std::ptr::null_mut(),
            layout,
            controls,
            service: None,
            drives: Vec::new(),
            profiles: Vec::new(),
            selected_profile_id: None,
            pending: None,
            next_request_id: 0,
            queue,
            alive: Arc::new(AtomicBool::new(true)),
            status_level: StatusLevel::Normal,
            home_status_level: StatusLevel::Info,
            home_status_text: String::new(),
            mount_status_level: StatusLevel::Info,
            mount_status_text: String::new(),
            settings_status_level: StatusLevel::Info,
            settings_status_text: String::new(),
            global_status_text: String::new(),
            about_license_open: false,
            pending_profile_menu: false,
            pending_reset_cache: false,
            pending_show_details: false,
            job_target: StatusTarget::Global,
            columns_ready: false,
            settings: loaded.settings,
            store,
            storage,
            startup_notice,
            tray: TrayIcon::new(hwnd, model::WM_APP_TRAY),
            taskbar_created_message,
            exit: ExitController::new(),
            pending_close_request: false,
            close_dialog_active: false,
            pending_tray_menu: false,
            tray_menu_active: false,
            pending_pick_cache: false,
            pending_show_window: false,
            pending_exit_trigger: None,
            launch_mode,
            starts_hidden: false,
            autostart,
            autostart_state,
            mounted_links: Vec::new(),
            winfsp_status: None,
            pending_finalize_exit: false,
        }
    }

    /// 创建字体、放置控件、初始化下拉框与按钮状态（窗口显示前调用）。
    pub fn initialize(&mut self) {
        let font = win::create_ui_font(self.dpi);
        self.font = font as HGDIOBJ;
        win::apply_font(&self.controls, font);
        self.columns_ready = false;
        self.apply_layout();

        let c = self.controls;
        // 霜蓝线稿外观：品牌/卡片与分组标题使用 11pt 半粗；页面标题使用 16pt 半粗；正文 9pt。
        // 导航项使用正文字体并作为普通列表项绘制，不再用大号实心按钮。
        let heading = win::create_heading_font(self.dpi);
        if !heading.is_null() {
            self.heading_font = heading as HGDIOBJ;
            win::apply_font_to(
                &[
                    c.caption,
                    c.group_drives,
                    c.group_settings,
                    c.settings_group_general,
                    c.settings_group_startup,
                    c.settings_group_advanced,
                    c.about_app_name,
                ],
                heading,
            );
        }
        let title_font = win::create_page_title_font(self.dpi);
        if !title_font.is_null() {
            self.page_title_font = title_font as HGDIOBJ;
            win::apply_font_to(&[c.page_title], title_font);
        }
        // 下拉框均按当前语言构建；盘符/挂载方式保留当前选择，语言框勾选当前语言。
        self.rebuild_drive_choices();
        self.rebuild_mode_choices();
        self.rebuild_language_combo();

        self.rebuild_profile_combo();
        self.set_remember(false);
        // 启动只读回显自启复选框：仅精确匹配当前 exe + 参数时为勾选；绝不在此写入 Run。
        win::set_check(
            c.autostart_check,
            self.autostart_state == AutostartState::Enabled,
        );
        win::set_check(c.auto_connect_check, self.settings.auto_connect);
        win::set_check(c.silent_start_check, self.settings.silent_start);
        self.update_cache_path_text();
        // 完整声明全文（编译期内嵌完整 THIRD-PARTY-NOTICES）仅在关于页二级视图显示。
        win::set_text(c.about_detail, &to_edit_text(&about::about_detail_text()));
        self.sync_close_action_controls();
        self.active_page = Page::Home;
        self.about_license_open = false;
        self.apply_page_visibility(Some(Page::Home));
        self.update_page_chrome();
        self.update_password_cue();
        self.update_control_states();
        // 控件在创建时使用线程默认语言；现在 ui.json.language 已生效，统一重译所有静态文字、
        // 下拉选项、列标题与窗口标题，确保以 English 启动时首帧就是英文界面。
        self.retranslate_ui();
        self.set_status(StatusLevel::Info, t("app.status.starting"));

        // 无论普通启动还是托盘启动，进程启动即尝试添加托盘图标；失败不崩溃，稍后重试。
        let tip = tray::tooltip_text(self.drives.len());
        let added = self.tray.install(&tip);
        self.starts_hidden = self.launch_mode == LaunchMode::MinimizedToTray && added;
        let mut notices: Vec<String> = Vec::new();
        if self.launch_mode == LaunchMode::MinimizedToTray && !added {
            // 托盘不可用时不能留隐形进程：回退显示主窗口并如实说明。
            notices.push(t("app.status.tray_failed_startup").to_owned());
        }
        if let Some(notice) = self.startup_notice.clone() {
            notices.push(notice);
        }
        if !notices.is_empty() {
            let joined = notices.join("\n");
            self.set_status(
                StatusLevel::Warning,
                &format!("{joined}\n{}", t("app.status.starting")),
            );
            if added {
                let _ = self
                    .tray
                    .show_balloon(t("app.balloon.settings_title"), &joined, true);
            }
        }
    }

    /// 按当前语言重建盘符下拉框，保留用户已选索引（索引语义固定：0=自动，1..=23=D..Z）。
    fn rebuild_drive_choices(&self) {
        let combo = self.controls.drive_combo;
        let selected = win::combo_get_index(combo)
            .unwrap_or(model::DRIVE_COMBO_AUTO_INDEX)
            .clamp(model::DRIVE_COMBO_AUTO_INDEX, 23);
        win::combo_reset(combo);
        let _ = win::combo_add(combo, t("app.drive_combo.auto"));
        for letter in b'D'..=b'Z' {
            let item = format!("{}:", letter as char);
            let _ = win::combo_add(combo, &item);
        }
        win::combo_set_index(combo, selected);
    }

    /// 按当前语言重建挂载方式下拉框，保留用户已选索引；空框时回落到已保存默认模式。
    fn rebuild_mode_choices(&self) {
        let combo = self.controls.mode_combo;
        let fallback = match self.settings.default_mount_mode {
            MountModeSetting::WinFsp => 0,
            MountModeSetting::WebClient => 1,
        };
        let selected = win::combo_get_index(combo).unwrap_or(fallback).clamp(0, 1);
        win::combo_reset(combo);
        for mode in MountMode::ALL {
            let _ = win::combo_add(combo, i18n::mount_mode_name(mode));
        }
        win::combo_set_index(combo, selected);
    }

    /// 重建界面语言下拉框：列出全部已注册语言的自称，并选中当前语言。
    fn rebuild_language_combo(&self) {
        let combo = self.controls.language_combo;
        win::combo_reset(combo);
        for index in 0..i18n::locale_count() {
            if let Some(native_name) = i18n::native_name_at(index) {
                let _ = win::combo_add(combo, native_name);
            }
        }
        win::combo_set_index(combo, i18n::current_index() as isize);
    }

    /// 切换界面语言：先保存 ui.json.language，再立即刷新全部可见/隐藏页控件、下拉框、列表与托盘提示。
    /// 保存失败时仍让新语言在本次运行生效，并明确提示下次启动可能恢复原语言；已有挂载不受影响。
    fn select_language(&mut self, index: usize) {
        if self.exit.is_exiting() {
            return;
        }
        let Some(code) = i18n::code_at(index) else {
            return;
        };
        if index == i18n::current_index() {
            self.rebuild_language_combo();
            return;
        }
        let code = code.to_owned();
        let mut candidate = self.settings.clone();
        candidate.language = code.clone();
        let save_result = self.store.save(&candidate);
        if !i18n::set_current(index) {
            return;
        }
        self.settings = candidate;
        // 旧语言的启动提示已不再适用：成功保存后它已无必要；保存失败时本次状态区立即给出当前语言说明。
        self.startup_notice = None;
        self.retranslate_ui();
        let language = i18n::current_native_name();
        match save_result {
            Ok(()) => {
                self.set_settings_status(
                    StatusLevel::Info,
                    &tf("app.status.language_switched", &[("language", language)]),
                );
            }
            Err(error) => {
                let text = tf(
                    "app.status.language_switch_save_failed",
                    &[("language", language), ("error", &error.to_string())],
                );
                self.show_settings_and_balloon(StatusLevel::Warning, &text, true);
            }
        }
    }

    /// 把所有原生控件文字、下拉选项、列表内容、关于页声明与窗口标题切换到当前线程语言。
    fn retranslate_ui(&mut self) {
        let c = self.controls;
        win::set_text(
            self.hwnd,
            &tf("app.window_title", &[("version", APP_VERSION)]),
        );
        win::set_text(c.group_drives, t("win.group.drives"));
        win::set_text(c.refresh, t("win.refresh"));
        win::set_text(c.disconnect, t("win.disconnect"));
        win::set_text(c.open_explorer, t("win.open_explorer"));
        win::set_text(c.group_settings, t("win.group.settings"));
        win::set_text(c.label_profile, t("win.label.profile"));
        win::set_text(c.manage_profiles, t("win.manage_profiles"));
        win::set_text(c.label_name, t("win.label.name"));
        win::set_text(c.label_url, t("win.label.url"));
        win::set_text(c.label_drive, t("win.label.drive"));
        win::set_text(c.label_username, t("win.label.username"));
        win::set_text(c.label_password, t("win.label.password"));
        win::set_text(c.remember_check, t("win.remember"));
        win::set_text(c.connect, t("win.connect"));
        win::set_text(c.save_profile, t("win.save_profile"));
        win::set_text(c.settings_group_general, t("win.settings.general"));
        win::set_text(c.label_language, t("win.label.language"));
        win::set_text(c.label_mode, t("win.label.mode"));
        win::set_text(c.label_close_section, t("win.label.close_section"));
        win::set_text(c.radio_close_ask, t("win.radio.close_ask"));
        win::set_text(c.radio_close_minimize, t("win.radio.close_minimize"));
        win::set_text(c.radio_close_exit, t("win.radio.close_exit"));
        win::set_text(c.settings_group_startup, t("win.settings.startup"));
        win::set_text(c.autostart_check, t("win.autostart"));
        win::set_text(c.auto_connect_check, t("win.auto_connect"));
        win::set_text(c.silent_start_check, t("win.silent_start"));
        win::set_text(c.settings_group_advanced, t("win.settings.advanced"));
        win::set_text(c.label_cache_dir, t("win.label.cache_dir"));
        win::set_text(c.cache_folder_btn, t("win.cache.pick_folder"));
        win::set_text(c.cache_browse, t("win.cache.browse"));
        win::set_text(c.cache_reset, t("win.cache.reset"));
        win::set_text(c.details_btn, t("win.details"));
        for card in [c.group_drives, c.group_settings] {
            // SAFETY: card 为当前线程创建的 owner-draw 卡片；文字变化后请求重绘标题。
            unsafe {
                InvalidateRect(card, std::ptr::null(), 1);
            }
        }
        self.update_cache_path_text();
        win::set_text(
            c.about_app_name,
            &tf("win.about.app_name", &[("version", APP_VERSION)]),
        );
        win::set_text(c.about_tagline, t("page.about.subtitle"));
        win::set_text(c.license_note, crate::license::license_brief_note());
        win::set_text(
            c.license_third_party,
            crate::license::license_third_party_note(),
        );
        win::set_text(c.about_repo_link, about::project_repo_link_text());
        win::set_text(c.about_author_link, about::author_github_link_text());
        win::set_text(c.about_license_btn, t("win.about.license_btn"));
        win::set_text(c.about_license_back, t("win.about.license_back"));
        win::set_text(c.about_detail, &to_edit_text(&about::about_detail_text()));
        self.rebuild_drive_choices();
        self.rebuild_mode_choices();
        self.rebuild_language_combo();
        self.rebuild_profile_combo();
        self.update_password_cue();

        // 已挂载列表：就地更新表头，再按当前语言重填行内容并恢复原选中盘符。
        let selected_drive = self.selected_drive_index();
        win::retitle_list_columns(c.list);
        self.populate_drive_list();
        self.select_drive_index(selected_drive);
        self.update_page_chrome();
        self.update_list_columns();
        self.update_control_states();
        // 初始化阶段托盘尚未安装，由 initialize 用当前语言的 tooltip 安装；运行中切换则刷新现有图标提示。
        if self.tray.is_added() {
            self.refresh_tray_tip();
        }
        self.sync_details_button();
        // SAFETY: hwnd 属于当前 UI 线程；仅请求重绘已更新的文字，不改变可见性或焦点。
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 1);
        }
    }

    /// 按当前 DPI 放置全部控件并调整 ListView 列宽。
    fn apply_layout(&mut self) {
        let l = self.layout;
        let c = self.controls;
        let combo_h = Some(l.combo_total_h);
        win::place(c.caption, l.caption, None);
        win::place(c.nav_home, l.nav_home, None);
        win::place(c.nav_mount, l.nav_mount, None);
        win::place(c.nav_settings, l.nav_settings, None);
        win::place(c.nav_about, l.nav_about, None);
        win::place(c.page_title, l.page_title, None);
        // 已挂载
        win::place(c.group_drives, l.group_drives, None);
        win::place(c.mount_summary, l.mount_summary, None);
        win::place(c.list, l.list, None);
        win::place(c.refresh, l.refresh, None);
        win::place(c.disconnect, l.disconnect, None);
        win::place(c.open_explorer, l.open_explorer, None);
        win::place(c.mount_status, l.mount_status, None);
        // 连接
        win::place(c.group_settings, l.group_settings, None);
        win::place(c.label_profile, l.label_profile, None);
        win::place(c.profile_combo, l.profile_combo, combo_h);
        win::place(c.manage_profiles, l.manage_profiles, None);
        win::place(c.label_name, l.label_name, None);
        win::place(c.name_edit, l.name_edit, None);
        win::place(c.label_url, l.label_url, None);
        win::place(c.url_edit, l.url_edit, None);
        win::place(c.label_drive, l.label_drive, None);
        win::place(c.drive_combo, l.drive_combo, combo_h);
        win::place(c.label_username, l.label_username, None);
        win::place(c.username_edit, l.username_edit, None);
        win::place(c.label_password, l.label_password, None);
        win::place(c.password_edit, l.password_edit, None);
        win::place(c.remember_check, l.remember_check, None);
        win::place(c.connect, l.connect, None);
        win::place(c.save_profile, l.save_profile, None);
        win::place(c.home_status, l.home_status, None);
        // 设置
        win::place(c.group_preferences, l.group_preferences, None);
        win::place(c.settings_group_general, l.settings_group_general, None);
        win::place(c.label_language, l.label_language, None);
        win::place(c.language_combo, l.language_combo, combo_h);
        win::place(c.label_mode, l.label_mode, None);
        win::place(c.mode_combo, l.mode_combo, combo_h);
        win::place(c.label_close_section, l.label_close_section, None);
        win::place(c.radio_close_ask, l.radio_close_ask, None);
        win::place(c.radio_close_minimize, l.radio_close_minimize, None);
        win::place(c.radio_close_exit, l.radio_close_exit, None);
        win::place(c.settings_group_startup, l.settings_group_startup, None);
        win::place(c.autostart_check, l.autostart_check, None);
        win::place(c.auto_connect_check, l.auto_connect_check, None);
        win::place(c.silent_start_check, l.silent_start_check, None);
        win::place(c.settings_group_advanced, l.settings_group_advanced, None);
        win::place(c.label_cache_dir, l.label_cache_dir, None);
        win::place(c.cache_dir_edit, l.cache_dir_edit, None);
        win::place(c.cache_folder_btn, l.cache_folder_btn, None);
        win::place(c.cache_browse, l.cache_browse, None);
        win::place(c.cache_reset, l.cache_reset, None);
        win::place(c.settings_status, l.settings_status, None);
        // 关于与许可
        win::place(c.about_card, l.about_card, None);
        win::place(c.about_app_name, l.about_app_name, None);
        win::place(c.about_tagline, l.about_tagline, None);
        win::place(c.about_repo_link, l.about_repo_link, None);
        win::place(c.about_author_link, l.about_author_link, None);
        win::place(c.license_copyright, l.license_copyright, None);
        win::place(c.license_url, l.license_url, None);
        win::place(c.license_note, l.license_note, None);
        win::place(c.license_third_party, l.license_third_party, None);
        win::place(c.about_license_btn, l.about_license_btn, None);
        win::place(c.about_detail, l.about_detail, None);
        win::place(c.about_license_back, l.about_license_back, None);
        // 底部一行全局状态
        win::place(c.status_edit, l.status_edit, None);
        win::place(c.details_btn, l.details_btn, None);
        self.update_list_columns();
    }

    /// 按当前页切换子控件可见性：隐藏页不参与命中、Tab 遍历与键盘默认动作；
    /// 全局一行状态与导航始终可见；底部「查看详情」由当前上下文是否有长文本决定。
    fn apply_page_visibility(&self, page: Option<Page>) {
        let c = self.controls;
        let home = page == Some(Page::Home);
        let mount = page == Some(Page::Mount);
        let settings = page == Some(Page::Settings);
        let about = page == Some(Page::About);
        for h in [
            c.group_settings, c.label_profile, c.profile_combo, c.manage_profiles, c.label_name,
            c.name_edit, c.label_url, c.url_edit, c.label_drive, c.drive_combo, c.label_username,
            c.username_edit, c.label_password, c.password_edit, c.remember_check, c.connect,
            c.save_profile, c.home_status,
        ] {
            win::show_control(h, home);
        }
        for h in [
            c.group_drives, c.mount_summary, c.list, c.refresh, c.disconnect, c.open_explorer,
            c.mount_status,
        ] {
            win::show_control(h, mount);
        }
        for h in [
            c.group_preferences, c.settings_group_general, c.label_language, c.language_combo,
            c.label_mode, c.mode_combo, c.label_close_section, c.radio_close_ask,
            c.radio_close_minimize, c.radio_close_exit, c.settings_group_startup,
            c.autostart_check, c.auto_connect_check, c.silent_start_check,
            c.settings_group_advanced, c.label_cache_dir, c.cache_dir_edit, c.cache_folder_btn,
            c.cache_browse, c.cache_reset, c.settings_status,
        ] {
            win::show_control(h, settings);
        }
        // 关于与许可：摘要视图与完整声明二级视图互斥显示，共用同一张卡片。
        let about_summary = about && !self.about_license_open;
        let about_license = about && self.about_license_open;
        for h in [
            c.about_app_name, c.about_tagline, c.about_repo_link, c.about_author_link,
            c.license_copyright, c.license_url, c.license_note, c.license_third_party,
            c.about_license_btn,
        ] {
            win::show_control(h, about_summary);
        }
        for h in [c.about_detail, c.about_license_back] {
            win::show_control(h, about_license);
        }
        win::show_control(c.about_card, about);
        // 始终可见：品牌、导航（含左下角关于入口）、页标题、底部一行全局状态。
        for h in [
            c.caption, c.nav_home, c.nav_mount, c.nav_settings, c.nav_about, c.page_title,
            c.status_edit,
        ] {
            win::show_control(h, true);
        }
        self.sync_details_button();
    }

    /// 同步页标题、导航选中标记与挂载摘要。
    fn update_page_chrome(&self) {
        let c = self.controls;
        win::set_text(c.page_title, self.active_page.title());
        for page in Page::ALL {
            let h = match page {
                Page::Home => c.nav_home,
                Page::Mount => c.nav_mount,
                Page::Settings => c.nav_settings,
                Page::About => c.nav_about,
            };
            win::set_text(h, page.label());
            // SAFETY: h 为当前窗口导航/关于入口；文本/选中页变化后请求重绘 owner-draw 外观。
            unsafe {
                InvalidateRect(h, std::ptr::null(), 1);
            }
        }
        self.refresh_mount_summary();
    }

    fn refresh_mount_summary(&self) {
        let total = self.drives.len();
        let managed = self.drives.iter().filter(|drive| drive.managed).count();
        win::set_text(
            self.controls.mount_summary,
            &tf(
                "app.mount_summary",
                &[
                    ("total", &total.to_string()),
                    ("managed", &managed.to_string()),
                ],
            ),
        );
    }

    /// 将关闭行为单选与唯一内存来源 settings.close_action 同步（包含对话框记住、托盘恢复 ask）。
    fn sync_close_action_controls(&self) {
        let c = self.controls;
        win::set_check(
            c.radio_close_ask,
            self.settings.close_action == CloseAction::Ask,
        );
        win::set_check(
            c.radio_close_minimize,
            self.settings.close_action == CloseAction::MinimizeToTray,
        );
        win::set_check(
            c.radio_close_exit,
            self.settings.close_action == CloseAction::Exit,
        );
    }

    /// 切页/任务完成后把焦点放到当前页第一个合理控件；隐藏页控件绝不聚焦。
    fn focus_active_page(&self) {
        let c = self.controls;
        let target = match self.active_page {
            Page::Home => {
                if win::is_enabled(c.url_edit) {
                    c.url_edit
                } else {
                    c.nav_home
                }
            }
            Page::Mount => {
                if win::is_enabled(c.list) {
                    c.list
                } else {
                    c.nav_mount
                }
            }
            Page::Settings => {
                if win::is_enabled(c.mode_combo) {
                    c.mode_combo
                } else {
                    c.nav_settings
                }
            }
            Page::About => {
                if self.about_license_open {
                    c.about_detail
                } else {
                    c.about_license_btn
                }
            }
        };
        if win::is_visible(target) {
            win::set_focus(target);
        }
    }

    /// 导航切页：只改可见性与焦点；全局状态消息/级别原样保留，业务任务不中断。
    ///
    /// 主窗口全程保持可见：不再隐藏/重新显示顶层窗口（那会让 DWM 移除并重建窗口表面，整窗闪动）。
    /// 换页时先用不透明的旧画面快照 `ClientSnapshot` 盖住客户区，再在快照下方同步完成：
    /// 1. 隐藏全部页内控件并擦除父窗口背景——此时旧页像素区域不再被 `WS_CLIPCHILDREN` 排除；
    /// 2. 为当前页重铺白色卡片底，再显示并更新新页控件、文字、状态与焦点；
    /// 3. 强制整窗重绘完成后销毁快照，一次性露出完整新页，避免"旧页→空白→逐控件出现"的中间帧。
    fn switch_page(&mut self, page: Page) {
        if self.exit.is_exiting() {
            return;
        }
        let changed = self.active_page != page;
        // 离开/重进关于页时总是回到摘要视图；完整声明由页内二级入口打开。
        if changed {
            self.about_license_open = false;
        }
        let snapshot = if changed {
            win::ClientSnapshot::cover(self.hwnd)
        } else {
            None
        };
        if changed {
            self.apply_page_visibility(None);
            win::erase_client_background_now(self.hwnd);
            let card = match page {
                Page::Home => Some(self.layout.group_settings),
                Page::Mount => Some(self.layout.group_drives),
                Page::Settings => Some(self.layout.group_preferences),
                Page::About => Some(self.layout.about_card),
            };
            if let Some(card) = card {
                win::paint_white_card(self.hwnd, card);
            }
        }
        self.active_page = page;
        self.apply_page_visibility(Some(page));
        self.update_page_chrome();
        self.update_control_states();
        self.focus_active_page();
        if changed {
            // 快照覆盖期间强制把新页（含焦点外观）完整画好，随后销毁快照一次性露出最终画面。
            win::redraw_all_now(self.hwnd);
            drop(snapshot);
        }
    }

    /// 设置页关闭行为单选（即时保存；失败回滚内存与控件并提示，不改变关闭弹窗/托盘/退出逻辑）。
    fn on_close_action_selected(&mut self, id: u16) {
        let desired = match id {
            model::IDC_RADIO_CLOSE_ASK => CloseAction::Ask,
            model::IDC_RADIO_CLOSE_MINIMIZE => CloseAction::MinimizeToTray,
            model::IDC_RADIO_CLOSE_EXIT => CloseAction::Exit,
            _ => return,
        };
        let previous = self.settings.close_action;
        if desired == previous {
            self.sync_close_action_controls();
            return;
        }
        let mut candidate = self.settings.clone();
        candidate.close_action = desired;
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.startup_notice = None;
                // 成功由单选控件本身回显，不再写状态消息。
                self.sync_close_action_controls();
            }
            Err(error) => {
                // self.settings.close_action 保持原值；把三个单选回滚显示原设置。
                self.sync_close_action_controls();
                let label = t(match previous {
                    CloseAction::Ask => "close_action.ask",
                    CloseAction::MinimizeToTray => "close_action.minimize",
                    CloseAction::Exit => "close_action.exit",
                });
                let text = tf(
                    "app.status.close_save_failed",
                    &[("error", &error.to_string()), ("label", label)],
                );
                self.show_settings_and_balloon(StatusLevel::Warning, &text, true);
            }
        }
    }

    /// 挂载列表双击/Enter 快捷切换：复用现有打开逻辑，仅切换视图不自动断开其他盘。
    fn on_mount_list_activated(&mut self) {
        if self.active_page == Page::Mount && self.pending.is_none() && !self.exit.is_exiting() {
            self.begin_open_explorer();
        }
    }

    /// 打开关于页的「完整开源许可与第三方声明」二级视图（同一主窗口内切换可见控件）。
    fn show_about_license_view(&mut self) {
        if self.active_page != Page::About {
            return;
        }
        self.about_license_open = true;
        self.apply_page_visibility(Some(Page::About));
        self.focus_active_page();
        win::redraw_all_now(self.hwnd);
    }

    /// 从完整声明二级视图返回关于摘要。
    fn hide_about_license_view(&mut self) {
        if self.active_page != Page::About || !self.about_license_open {
            return;
        }
        self.about_license_open = false;
        self.apply_page_visibility(Some(Page::About));
        self.focus_active_page();
        win::redraw_all_now(self.hwnd);
    }

    /// 关于页固定 HTTPS 链接白名单：仅编译期常量，不接受外部输入；只由真实点击进入。
    fn open_about_link(&mut self, id: u16) {
        let (url, label) = match id {
            model::IDC_ABOUT_REPO_LINK => (about::PROJECT_REPO_URL, t("about.label.repo")),
            model::IDC_ABOUT_AUTHOR_LINK => (about::AUTHOR_GITHUB_URL, t("about.label.author")),
            _ => return,
        };
        let operation = to_wide("open");
        let file = to_wide(url);
        // SAFETY: operation/file 在调用期间存活且 NUL 结尾；url 来自固定编译期 HTTPS 白名单。
        let result = unsafe {
            ShellExecuteW(
                self.hwnd,
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result as isize;
        if code > 32 {
            self.set_status(
                StatusLevel::Normal,
                &tf("app.link.opened", &[("label", label), ("url", url)]),
            );
        } else {
            self.set_status(
                StatusLevel::Warning,
                &tf(
                    "app.link.open_failed",
                    &[("code", &code.to_string()), ("url", url)],
                ),
            );
        }
    }

    /// 计算并写入五列宽度：盘符/方式/归属/容量固定，远程名称占据剩余空间。
    fn update_list_columns(&mut self) {
        let dpi = self.layout.dpi;
        let list = self.controls.list;
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: rc 是有效的输出缓冲；list 为有效的 ListView 控件。
        let got = unsafe { GetClientRect(list, &mut rc) };
        let avail = if got != 0 && rc.right > rc.left {
            rc.right - rc.left
        } else {
            self.layout.list.w
        };
        // 中文与英文采用不同初始列宽；窗口变窄时先压缩「容量」「方式」列，保证远程名称仍可读，
        // 最小客户区宽度下也不会出现横向滚动条；窗口变宽时剩余宽度全部分配给远程名称列。
        let (drive_w, mut mode_w, owner_w, mut capacity_w) = if i18n::is_default_locale() {
            (
                scale(60, dpi),
                scale(170, dpi),
                scale(104, dpi),
                scale(260, dpi),
            )
        } else {
            (
                scale(60, dpi),
                scale(150, dpi),
                scale(120, dpi),
                scale(290, dpi),
            )
        };
        let spare = scale(8, dpi);
        let min_remote = scale(104, dpi);
        let mut need = min_remote - (avail - drive_w - mode_w - owner_w - capacity_w - spare);
        if need > 0 {
            let floor_capacity = scale(170, dpi);
            let cut = need.min((capacity_w - floor_capacity).max(0));
            capacity_w -= cut;
            need -= cut;
        }
        if need > 0 {
            let floor_mode = scale(120, dpi);
            let cut = need.min((mode_w - floor_mode).max(0));
            mode_w -= cut;
            need -= cut;
        }
        let remote_w = if need > 0 {
            // 窗口被系统强制压到低于最小尺寸的极端情况：至少保留可读的最小远程名称列。
            (avail - drive_w - mode_w - owner_w - capacity_w - spare).max(scale(72, dpi))
        } else {
            avail - drive_w - mode_w - owner_w - capacity_w - spare
        };
        let widths = [drive_w, mode_w, owner_w, capacity_w, remote_w];
        if self.columns_ready {
            win::resize_list_columns(list, widths);
        } else {
            win::insert_list_columns(list, widths);
            self.columns_ready = true;
        }
    }

    /// 更新底部一行全局状态（后台/跨页消息）。原始全文保留给「查看详情」。
    pub fn set_status(&mut self, level: StatusLevel, text: &str) {
        self.status_level = level;
        self.global_status_text = text.to_owned();
        win::set_text(self.controls.status_edit, &compact_status_text(text));
        // SAFETY: 仅操作本线程创建的只读单行状态框；选中开头使长文本回到起点。
        unsafe {
            SendMessageW(self.controls.status_edit, EM_SETSEL, 0, 0);
            InvalidateRect(self.controls.status_edit, std::ptr::null(), 1);
        }
        self.sync_details_button();
    }

    /// 写入某页卡片底部的内联状态；原始全文保留给「查看详情」。
    fn set_page_status(&mut self, page: Page, level: StatusLevel, text: &str) {
        let compact = compact_status_text(text);
        match page {
            Page::Home => {
                self.home_status_level = level;
                self.home_status_text = text.to_owned();
                win::set_text(self.controls.home_status, &compact);
            }
            Page::Mount => {
                self.mount_status_level = level;
                self.mount_status_text = text.to_owned();
                win::set_text(self.controls.mount_status, &compact);
            }
            Page::Settings => {
                self.settings_status_level = level;
                self.settings_status_text = text.to_owned();
                win::set_text(self.controls.settings_status, &compact);
            }
            Page::About => {
                self.set_status(level, text);
                return;
            }
        }
        self.sync_details_button();
    }

    fn set_target_status(&mut self, target: StatusTarget, level: StatusLevel, text: &str) {
        match target {
            StatusTarget::Global => self.set_status(level, text),
            StatusTarget::Home => self.set_page_status(Page::Home, level, text),
            StatusTarget::Mount => self.set_page_status(Page::Mount, level, text),
            StatusTarget::Settings => self.set_settings_status(level, text),
        }
    }

    fn set_home_status(&mut self, level: StatusLevel, text: &str) {
        self.set_page_status(Page::Home, level, text);
    }

    fn set_mount_status(&mut self, level: StatusLevel, text: &str) {
        self.set_page_status(Page::Mount, level, text);
    }

    /// 设置页反馈：停留在设置页时写入卡片底部；从托盘等其它页面触发时退回底部全局状态。
    fn set_settings_status(&mut self, level: StatusLevel, text: &str) {
        if self.active_page == Page::Settings {
            self.set_page_status(Page::Settings, level, text);
        } else {
            self.set_status(level, text);
        }
    }

    fn set_active_status(&mut self, level: StatusLevel, text: &str) {
        let target = match self.active_page {
            Page::Home => StatusTarget::Home,
            Page::Mount => StatusTarget::Mount,
            Page::Settings => StatusTarget::Settings,
            Page::About => StatusTarget::Global,
        };
        self.set_target_status(target, level, text);
    }

    /// 当前上下文中需要「查看详情」的长文本：优先当前页内联状态，其次底部全局状态。
    fn current_detail_text(&self) -> Option<String> {
        let inline = match self.active_page {
            Page::Home => Some(self.home_status_text.as_str()),
            Page::Mount => Some(self.mount_status_text.as_str()),
            Page::Settings => Some(self.settings_status_text.as_str()),
            Page::About => None,
        };
        if let Some(text) = inline {
            if status_needs_details(text) {
                return Some(text.to_owned());
            }
        }
        if status_needs_details(&self.global_status_text) {
            Some(self.global_status_text.clone())
        } else {
            None
        }
    }

    /// 仅当当前上下文存在长文本时显示底部「查看详情」。
    fn sync_details_button(&self) {
        let show = self.current_detail_text().is_some();
        win::show_control(self.controls.details_btn, show);
        if show {
            // SAFETY: 仅请求重绘 owner-draw 文字按钮，不改变其它状态。
            unsafe {
                InvalidateRect(self.controls.details_btn, std::ptr::null(), 1);
            }
        }
    }

    fn level_color(level: StatusLevel) -> u32 {
        match level {
            StatusLevel::Normal => theme::TEXT_BODY,
            StatusLevel::Info => theme::INK_DARK,
            StatusLevel::Success => theme::SUCCESS,
            StatusLevel::Warning => theme::ORANGE_DARK,
            StatusLevel::Error => theme::ERROR_RED,
        }
    }

    fn status_color(&self) -> u32 {
        Self::level_color(self.status_level)
    }

    /// 处理静态/只读控件颜色：卡片内标签以瓷白为底，卡片外（品牌、页标题、底部全局状态）以霜雾蓝为底；
    /// 页面内联状态使用所在卡片白底，并按级别着色。
    pub fn on_ctl_color(&self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let hdc = wparam as HDC;
        let control = lparam as HWND;
        let c = self.controls;
        let outer = control.is_null()
            || control == c.status_edit
            || control == c.caption
            || control == c.page_title;
        let (brush, background) = if outer {
            (theme::app_background_brush(), theme::APP_BG)
        } else {
            (theme::card_brush(), theme::CARD_BG)
        };
        if hdc.is_null() {
            return brush as LRESULT;
        }
        let color = if control == c.status_edit {
            self.status_color()
        } else if control == c.home_status {
            Self::level_color(self.home_status_level)
        } else if control == c.mount_status {
            Self::level_color(self.mount_status_level)
        } else if control == c.settings_status {
            Self::level_color(self.settings_status_level)
        } else if control == c.license_url
            || control == c.about_repo_link
            || control == c.about_author_link
        {
            theme::LINK_BLUE
        } else if control == c.caption
            || control == c.about_app_name
            || control == c.label_close_section
            || control == c.settings_group_general
            || control == c.settings_group_startup
            || control == c.settings_group_advanced
        {
            if control == c.caption {
                theme::INK_DARK
            } else {
                theme::INK_DARK
            }
        } else if control == c.page_title {
            theme::TEXT_NAVY
        } else if control == c.about_tagline
            || control == c.license_note
            || control == c.license_third_party
            || control == c.mount_summary
        {
            theme::MUTED
        } else if win::is_enabled(control) {
            theme::TEXT_BODY
        } else {
            theme::MUTED_LIGHT
        };
        // SAFETY: hdc 由系统在 WM_CTLCOLOR* 中提供，仅在本次调用内使用。
        unsafe {
            SetBkColor(hdc, background);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, color);
        }
        brush as LRESULT
    }

    /// 取得（必要时创建）核心服务；失败时把中文错误显示在状态区。
    fn acquire_service(&mut self) -> Option<Arc<WinWebDavService>> {
        if let Some(service) = &self.service {
            return Some(Arc::clone(service));
        }
        let created = match &self.storage {
            Some(resolved) => WinWebDavService::with_data_dir(&resolved.data_dir),
            None => WinWebDavService::new(),
        };
        match created {
            Ok(service) => {
                let service = Arc::new(service);
                self.service = Some(Arc::clone(&service));
                Some(service)
            }
            Err(error) => {
                let update = messages::format_init_failure(&error);
                self.set_active_status(update.level, &update.text);
                self.flush_startup_notice(update.level, &update.text);
                None
            }
        }
    }

    /// 提交一项后台任务：记录在途状态、禁用相关控件、启动工作线程。
    fn submit_job<F>(&mut self, service: Arc<WinWebDavService>, work: F, status_target: StatusTarget)
    where
        F: FnOnce(Arc<WinWebDavService>) -> JobResult + Send + 'static,
    {
        if self.pending.is_some() {
            return;
        }
        self.next_request_id = self.next_request_id.wrapping_add(1).max(1);
        let request_id = self.next_request_id;
        let restore_focus = win::focus();
        self.pending = Some(PendingJob {
            request_id,
            restore_focus,
            status_target,
        });
        self.update_control_states();
        let hwnd_addr = self.hwnd as usize;
        let alive = Arc::clone(&self.alive);
        let queue = Arc::clone(&self.queue);
        if let Err(error) = jobs::spawn_job(hwnd_addr, alive, queue, request_id, service, work) {
            self.pending = None;
            self.update_control_states();
            self.set_target_status(
                status_target,
                StatusLevel::Error,
                &tf("app.error.spawn_thread", &[("error", &error.to_string())]),
            );
            self.restore_focus_after_job(restore_focus);
        }
    }

    fn restore_focus_after_job(&self, restore: HWND) {
        // SAFETY: IsWindow 对任意句柄都安全；已销毁的句柄只会返回 0。
        let usable = !restore.is_null()
            && unsafe { IsWindow(restore) != 0 }
            && win::is_enabled(restore)
            && win::is_visible(restore);
        if usable {
            win::set_focus(restore);
        } else {
            // 原焦点属于已隐藏页或已禁用时，回到当前页的主焦点，绝不聚焦隐藏连接按钮。
            self.focus_active_page();
        }
    }

    /// 根据在途状态、列表选中项与所选配置刷新控件可用性。
    pub fn update_control_states(&self) {
        let busy = self.pending.is_some() || self.exit.is_exiting();
        let c = self.controls;
        let selected_drive = self
            .selected_drive_index()
            .and_then(|index| self.drives.get(index));
        let can_disconnect = selected_drive.is_some_and(|drive| drive.managed);
        let can_open = selected_drive.is_some();
        let has_profile = self.selected_profile_id.is_some();

        win::enable(c.refresh, !busy);
        win::enable(c.disconnect, !busy && can_disconnect);
        win::enable(c.open_explorer, !busy && can_open);
        win::enable(c.list, !busy);
        win::enable(c.profile_combo, !busy);
        win::enable(c.manage_profiles, !busy);
        let _ = has_profile;
        win::enable(c.name_edit, !busy);
        win::enable(c.url_edit, !busy);
        win::enable(c.drive_combo, !busy);
        win::enable(c.mode_combo, !busy);
        win::enable(c.username_edit, !busy);
        win::enable(c.password_edit, !busy);
        win::enable(c.remember_check, !busy);
        win::enable(c.connect, !busy);
        win::enable(c.save_profile, !busy);
        win::enable(c.auto_connect_check, !busy);
        win::enable(c.silent_start_check, !busy);
        // 更改数据目录会重建服务，必须先确保没有任何由本实例托管的盘符。
        let can_switch_dir = !busy && !self.drives.iter().any(|drive| drive.managed);
        win::enable(c.cache_folder_btn, can_switch_dir);
        win::enable(c.cache_browse, can_switch_dir);
        win::enable(c.cache_reset, can_switch_dir);
        // 语言切换只改界面与 ui.json.language，不触碰挂载；后台任务进行中与退出阶段仍可切换。
        win::enable(c.language_combo, !self.exit.is_exiting());
    }

    fn selected_drive_index(&self) -> Option<usize> {
        if self.controls.list.is_null() {
            return None;
        }
        // SAFETY: 仅向 ListView 查询当前选中项。
        let result = unsafe {
            SendMessageW(
                self.controls.list,
                LVM_GETNEXTITEM,
                (-1isize) as usize,
                LVNI_SELECTED as LPARAM,
            )
        };
        if result < 0 {
            return None;
        }
        let index = result as usize;
        if index < self.drives.len() {
            Some(index)
        } else {
            None
        }
    }

    /// 把 self.drives 写入 ListView（期间忽略程序性通知）。
    fn populate_drive_list(&self) {
        let list = self.controls.list;
        LIST_UPDATING.with(|flag| flag.set(true));
        // SAFETY: 只向本线程创建的 ListView 发送消息；所有文本缓冲在调用期间存活。
        unsafe {
            SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        }
        for (index, drive) in self.drives.iter().enumerate() {
            let row = index as i32;
            let mut item: LVITEMW = unsafe { std::mem::zeroed() };
            let mut drive_text = to_wide(&drive.drive.to_string());
            item.mask = LVIF_TEXT;
            item.iItem = row;
            item.iSubItem = 0;
            item.pszText = drive_text.as_mut_ptr();
            item.cchTextMax = drive_text.len() as i32;
            // SAFETY: item 与 drive_text 在调用期间存活。
            unsafe {
                SendMessageW(list, LVM_INSERTITEMW, 0, &item as *const LVITEMW as LPARAM);
            }
            // 列：盘符 | 方式（界面全名）| 归属 | 容量真实文字 | 远程名称/规范化 URL。
            set_subitem(list, row, 1, i18n::mount_mode_table_name(drive.mode));
            let owner = if drive.managed {
                t("app.owner.managed")
            } else {
                t("app.owner.external")
            };
            set_subitem(list, row, 2, owner);
            set_subitem(
                list,
                row,
                3,
                &sanitize_inline(&i18n::capacity_text(drive.capacity)),
            );
            set_subitem(list, row, 4, &sanitize_inline(&drive.remote_name));
        }
        LIST_UPDATING.with(|flag| flag.set(false));
    }

    fn select_drive_index(&self, index: Option<usize>) {
        let Some(index) = index.filter(|index| *index < self.drives.len()) else {
            return;
        };
        let mut item: LVITEMW = unsafe { std::mem::zeroed() };
        item.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        item.state = LVIS_SELECTED | LVIS_FOCUSED;
        LIST_UPDATING.with(|flag| flag.set(true));
        // SAFETY: item 在调用期间存活；索引来自 self.drives。
        unsafe {
            SendMessageW(
                self.controls.list,
                LVM_SETITEMSTATE,
                index as WPARAM,
                &item as *const LVITEMW as LPARAM,
            );
            SendMessageW(self.controls.list, LVM_ENSUREVISIBLE, index as WPARAM, 0);
        }
        LIST_UPDATING.with(|flag| flag.set(false));
    }

    /// 用新列表替换驱动器缓存并重绘；优先选中 prefer 指定的盘符，否则保留原选中盘符。
    fn apply_drives(&mut self, fresh: Vec<DriveInfo>, prefer: Option<char>) {
        let previous = self
            .selected_drive_index()
            .and_then(|index| self.drives.get(index))
            .map(|drive| drive.drive.as_char());
        let wanted = prefer.or(previous);
        self.drives = fresh;
        self.refresh_mount_summary();
        self.populate_drive_list();
        let select = wanted.and_then(|letter| {
            self.drives
                .iter()
                .position(|drive| drive.drive.as_char() == letter)
        });
        self.select_drive_index(select);
        self.refresh_tray_tip();
    }

    fn selected_profile(&self) -> Option<&ConnectionProfile> {
        let id = self.selected_profile_id.as_deref()?;
        self.profiles.iter().find(|profile| profile.id == id)
    }

    /// 重建配置下拉框：索引 0 为新建占位，1.. 对应 profiles；保持 selected_profile_id。
    fn rebuild_profile_combo(&mut self) {
        let combo = self.controls.profile_combo;
        win::combo_reset(combo);
        let _ = win::combo_add(combo, t("app.profile.new_placeholder"));
        for profile in &self.profiles {
            let text = format!(
                "{} — {}",
                sanitize_inline(&profile.name),
                sanitize_inline(&profile.url)
            );
            let _ = win::combo_add(combo, &text);
        }
        let selection = self.selected_profile_id.as_deref().and_then(|id| {
            self.profiles
                .iter()
                .position(|profile| profile.id == id)
                .map(|index| (index + 1) as isize)
        });
        if selection.is_none() {
            self.selected_profile_id = None;
        }
        win::combo_set_index(combo, selection.unwrap_or(0));
        self.update_password_cue();
    }

    fn update_password_cue(&self) {
        let has_saved = self
            .selected_profile()
            .is_some_and(|profile| profile.has_saved_password);
        let cue = if has_saved {
            t("app.password.cue_saved")
        } else {
            t("app.password.cue_enter")
        };
        win::set_cue_banner(self.controls.password_edit, cue);
    }

    fn set_remember(&self, checked: bool) {
        win::set_check(self.controls.remember_check, checked);
    }

    fn clear_password_edit(&self) {
        win::set_text(self.controls.password_edit, "");
    }

    /// 用配置中的非敏感字段回填表单（不读取密文，也不修改密码框）。
    fn set_form_fields_from_profile(&self, profile: &ConnectionProfile) {
        let c = self.controls;
        win::set_text(c.name_edit, &profile.name);
        win::set_text(c.url_edit, &profile.url);
        win::set_text(c.username_edit, &profile.username);
        win::combo_set_index(c.drive_combo, model::drive_combo_index(profile.drive));
    }

    /// 清空为“新建配置”初始状态。
    fn reset_form_new(&mut self) {
        let c = self.controls;
        self.selected_profile_id = None;
        win::set_text(c.name_edit, "");
        win::set_text(c.url_edit, "");
        win::set_text(c.username_edit, "");
        win::set_text(c.password_edit, "");
        win::combo_set_index(c.drive_combo, model::DRIVE_COMBO_AUTO_INDEX);
        self.set_remember(false);
        self.rebuild_profile_combo();
        self.update_control_states();
    }

    fn current_drive_preference(&self) -> DrivePreference {
        let index = win::combo_get_index(self.controls.drive_combo)
            .unwrap_or(model::DRIVE_COMBO_AUTO_INDEX);
        model::drive_preference_from_index(index)
    }

    /// 当前下拉框选中的显式挂载方式（索引 0=WinFsp，1=WebClient；读取失败保守按默认 WinFsp）。
    fn current_mount_mode(&self) -> MountModeSetting {
        match win::combo_get_index(self.controls.mode_combo) {
            Some(1) => MountModeSetting::WebClient,
            _ => MountModeSetting::WinFsp,
        }
    }

    /// 用户切换“挂载方式”：立即尽力把偏好写入 ui.json.default_mount_mode；失败仅非阻塞提示，
    /// 不阻止本次选择/连接，绝不自动改写为另一模式。仅影响之后的手动连接，已有挂载/自动重挂条目不变。
    fn on_mode_selected(&mut self) {
        if self.pending.is_some() || self.exit.is_exiting() {
            return;
        }
        let selected = self.current_mount_mode();
        let previous = self.settings.default_mount_mode;
        if selected == previous {
            self.sync_mode_combo();
            return;
        }
        let mut candidate = self.settings.clone();
        candidate.default_mount_mode = selected;
        if let Err(error) = self.store.save(&candidate) {
            // 设置页要求：保存失败时回滚内存与下拉框到原值并提示，不改本次后续连接所用模式。
            self.settings.default_mount_mode = previous;
            self.sync_mode_combo();
            let label = i18n::mount_mode_name(jobs::core_mount_mode(previous));
            let text = tf(
                "app.status.mode_save_failed",
                &[("error", &error.to_string()), ("label", label)],
            );
            self.show_settings_and_balloon(StatusLevel::Warning, &text, true);
            return;
        }
        self.settings = candidate;
        self.startup_notice = None;
        self.sync_mode_combo();
        let availability = winfsp_availability();
        let winfsp_text = messages::format_winfsp_status(&availability, selected);
        let available = availability.is_available();
        self.winfsp_status = Some(availability);
        let core_mode = jobs::core_mount_mode(selected);
        let text = tf(
            "app.status.mode_saved",
            &[
                ("mode", i18n::mount_mode_name(core_mode)),
                ("winfsp", &winfsp_text),
            ],
        );
        let level = if selected == MountModeSetting::WinFsp && !available {
            StatusLevel::Warning
        } else {
            StatusLevel::Info
        };
        self.set_settings_status(level, &text);
    }

    /// 刷新设置页显示的当前软件数据目录。
    fn update_cache_path_text(&self) {
        let path = self
            .storage
            .as_ref()
            .map(|resolved| resolved.data_dir.display().to_string())
            .unwrap_or_default();
        win::set_text(self.controls.cache_dir_edit, &path);
    }

    /// 用户切换“启动后自动连接”：立即原子保存 ui.json.auto_connect；失败回滚复选框与内存值。
    fn on_auto_connect_toggled(&mut self) {
        let c = self.controls;
        if self.pending.is_some() || self.exit.is_exiting() {
            win::set_check(c.auto_connect_check, self.settings.auto_connect);
            return;
        }
        let desired = win::get_check(c.auto_connect_check);
        let previous = self.settings.auto_connect;
        if desired == previous {
            win::set_check(c.auto_connect_check, previous);
            return;
        }
        let mut candidate = self.settings.clone();
        candidate.auto_connect = desired;
        if desired {
            // 补齐本实例已成功挂载且已保存密码的配置记录，保证开启后下次启动有明确重连目标。
            remount::seed_auto_remount_for_active_links(
                &mut candidate,
                &self.mounted_links,
                &self.profiles,
            );
        }
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.startup_notice = None;
                // 成功由复选框状态本身体现，不再写状态消息。
            }
            Err(error) => {
                self.settings.auto_connect = previous;
                win::set_check(c.auto_connect_check, previous);
                let text = tf(
                    "app.status.auto_connect_failed",
                    &[("error", &error.to_string())],
                );
                self.show_settings_and_balloon(StatusLevel::Warning, &text, true);
            }
        }
    }

    /// 用户切换“静默启动”：立即原子保存 ui.json.silent_start；失败回滚复选框与内存值。
    /// 仅影响之后的启动；本次已在运行的进程（无论主窗口可见与否）不切换显示状态。
    fn on_silent_start_toggled(&mut self) {
        let c = self.controls;
        if self.pending.is_some() || self.exit.is_exiting() {
            win::set_check(c.silent_start_check, self.settings.silent_start);
            return;
        }
        let desired = win::get_check(c.silent_start_check);
        let previous = self.settings.silent_start;
        if desired == previous {
            win::set_check(c.silent_start_check, previous);
            return;
        }
        let mut candidate = self.settings.clone();
        candidate.silent_start = desired;
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.startup_notice = None;
                // 成功由复选框状态本身体现，不再写状态消息。
            }
            Err(error) => {
                self.settings.silent_start = previous;
                win::set_check(c.silent_start_check, previous);
                let text = tf(
                    "app.status.silent_start_failed",
                    &[("error", &error.to_string())],
                );
                self.show_settings_and_balloon(StatusLevel::Warning, &text, true);
            }
        }
    }

    /// 切换软件数据目录：复制当前数据或接管目标已有数据，立即重载设置并重建核心服务。
    /// 仅在没有任何在途任务与本应用托管挂载时调用，避免旧服务析构误卸载正在使用的盘符。
    fn apply_data_dir_target(&mut self, target: &Path) {
        if self.pending.is_some() {
            self.set_settings_status(StatusLevel::Warning, t("app.status.cache_busy"));
            return;
        }
        if self.exit.is_exiting() {
            return;
        }
        if self.drives.iter().any(|drive| drive.managed) {
            self.show_settings_and_balloon(StatusLevel::Warning, t("app.status.cache_busy"), true);
            return;
        }
        // 切换是显式设置修改：先尽力把当前内存设置保存到旧目录，再让核心复制到新目录。
        let _ = self.store.save(&self.settings);
        let outcome = match switch_data_dir(target) {
            Ok(outcome) => outcome,
            Err(error) => {
                let detail = sanitize_inline(&i18n::core_error_text(&error));
                let text = tf("app.status.cache_switch_failed", &[("error", &detail)]);
                self.show_settings_and_balloon(StatusLevel::Error, &text, true);
                return;
            }
        };
        let switched_existing = outcome.switched_existing;
        let resolved = outcome.resolution;
        let (new_store, loaded) = UiStore::with_data_dir(&resolved.data_dir);
        let load_warning = match &loaded.status {
            LoadStatus::Invalid(error) => Some(messages::format_settings_invalid(*error).text),
            LoadStatus::Unavailable => Some(messages::format_settings_unavailable().text),
            LoadStatus::Missing | LoadStatus::Loaded => None,
        };
        self.storage = Some(resolved.clone());
        self.store = new_store;
        self.settings = loaded.settings.clone();
        self.startup_notice = load_warning.clone();
        // 此刻没有托管挂载或后台任务：安全释放旧服务，后续操作全部使用新目录。
        self.service = None;
        if switched_existing {
            self.profiles.clear();
            self.selected_profile_id = None;
        }
        if let Some(index) = i18n::index_of(&self.settings.language) {
            let _ = i18n::set_current(index);
        }
        win::set_check(self.controls.auto_connect_check, self.settings.auto_connect);
        win::set_check(self.controls.silent_start_check, self.settings.silent_start);
        self.sync_mode_combo();
        self.sync_close_action_controls();
        self.rebuild_profile_combo();
        self.retranslate_ui();
        let path_text = resolved.data_dir.display().to_string();
        let key = if switched_existing {
            "app.status.cache_existing_switched"
        } else {
            "app.status.cache_switched"
        };
        let confirmation = tf(key, &[("path", &path_text)]);
        // 新服务从新目录加载配置与凭据；后台刷新完成后仍保留本次切换的最终提示。
        if self.acquire_service().is_some() {
            self.begin_refresh();
            // 刷新结果会覆盖状态区，因此把切换确认同时放入启动提示并在刷新后显示。
            if let Some(warning) = load_warning {
                self.startup_notice = Some(format!("{warning}\n{confirmation}"));
            } else {
                self.startup_notice = Some(confirmation);
            }
            if self.pending.is_some() {
                self.set_settings_status(StatusLevel::Info, t("app.status.refreshing"));
            }
        }
    }

    /// 将模式下拉框与 settings.default_mount_mode 同步（初始、保存成功、失败回滚共用）。
    fn sync_mode_combo(&self) {
        let index = match self.settings.default_mount_mode {
            MountModeSetting::WinFsp => 0,
            MountModeSetting::WebClient => 1,
        };
        win::combo_set_index(self.controls.mode_combo, index);
    }

    // ---------- 用户命令 ----------

    /// 启动或手动刷新：读取两个列表。
    pub fn begin_refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(service) = self.acquire_service() else {
            return;
        };
        // 挂载页手动刷新显示在列表下方；设置在切换数据目录后触发时显示在设置页；启动刷新走底部全局状态。
        let target = match self.active_page {
            Page::Mount => StatusTarget::Mount,
            Page::Settings => StatusTarget::Settings,
            _ => StatusTarget::Global,
        };
        self.set_target_status(target, StatusLevel::Info, t("app.status.refreshing"));
        self.submit_job(service, |service| jobs::refresh(service.as_ref()), target);
    }

    fn begin_new_profile(&mut self) {
        if self.pending.is_some() {
            return;
        }
        self.reset_form_new();
        win::set_focus(self.controls.url_edit);
    }

    fn begin_delete_profile(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(profile) = self.selected_profile().cloned() else {
            self.set_home_status(StatusLevel::Warning, t("app.status.delete_no_profile"));
            return;
        };
        let Some(service) = self.acquire_service() else {
            return;
        };
        let name = sanitize_inline(&profile.name);
        let prompt = tf("app.confirm.delete_profile.text", &[("name", &name)]);
        if !win::confirm_yes_no(
            self.hwnd,
            t("app.confirm.delete_profile.caption"),
            &prompt,
            false,
        ) {
            return;
        }
        let id = profile.id.clone();
        self.set_home_status(StatusLevel::Info, t("app.status.deleting"));
        self.submit_job(
            service,
            move |service| jobs::delete_profile(service.as_ref(), id),
            StatusTarget::Home,
        );
    }

    fn begin_connect(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(service) = self.acquire_service() else {
            return;
        };
        let c = self.controls;
        let url = win::get_text(c.url_edit);

        // 明文 HTTP 必须在调用 mount 之前取得显式确认；取消则完全不触碰服务。
        let allow_http = match model::http_risk(&url) {
            HttpRisk::NeedsConfirm => {
                let prompt = t("app.confirm.http.text");
                if !win::confirm_yes_no(self.hwnd, t("app.confirm.http.caption"), prompt, true) {
                    self.set_home_status(StatusLevel::Warning, t("app.status.http_cancelled"));
                    return;
                }
                true
            }
            HttpRisk::NoPrompt => false,
        };

        let name = win::get_text(c.name_edit);
        let username = win::get_text(c.username_edit);
        let drive_preference = self.current_drive_preference();
        let (password, password_nonempty) = win::read_password(c.password_edit);
        let remember = win::get_check(c.remember_check);
        let selected = self.selected_profile().cloned();
        let use_saved_password =
            model::should_use_saved_password(selected.as_ref(), password_nonempty, &url, &username);
        let profile_id = selected.as_ref().map(|profile| profile.id.clone());
        let selected_had_saved_password = selected
            .as_ref()
            .is_some_and(|profile| profile.has_saved_password);

        let request = ConnectRequest {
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
            mode: self.current_mount_mode(),
        };
        let selected_mode = jobs::core_mount_mode(request.mode);
        self.set_home_status(
            StatusLevel::Info,
            &tf(
                "app.status.connecting",
                &[("mode", i18n::mount_mode_name(selected_mode))],
            ),
        );
        self.submit_job(
            service,
            move |service| jobs::connect(service.as_ref(), request),
            StatusTarget::Home,
        );
    }

    fn begin_save_profile(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(service) = self.acquire_service() else {
            return;
        };
        let c = self.controls;
        let name = win::get_text(c.name_edit);
        let url = win::get_text(c.url_edit);
        let username = win::get_text(c.username_edit);
        let drive_preference = self.current_drive_preference();
        let remember = win::get_check(c.remember_check);
        let selected = self.selected_profile().cloned();
        let profile_id = selected.as_ref().map(|profile| profile.id.clone());
        let selected_had_saved_password = selected
            .as_ref()
            .is_some_and(|profile| profile.has_saved_password);
        // 仅勾选记住密码时才读取密码框；未勾选时不把密码带入任何持久化路径。
        let password = if remember {
            let (secret, nonempty) = win::read_password(c.password_edit);
            if nonempty {
                Some(secret)
            } else {
                drop(secret);
                None
            }
        } else {
            None
        };
        let request = SaveRequest {
            profile_id,
            name,
            url,
            drive_preference,
            username,
            remember,
            password,
            selected_had_saved_password,
        };
        self.set_home_status(StatusLevel::Info, t("app.status.saving_profile"));
        self.submit_job(
            service,
            move |service| jobs::save_profile(service.as_ref(), request),
            StatusTarget::Home,
        );
    }

    fn begin_disconnect(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(index) = self.selected_drive_index() else {
            self.set_mount_status(
                StatusLevel::Warning,
                t("app.status.disconnect_no_selection"),
            );
            return;
        };
        let Some(drive) = self.drives.get(index).cloned() else {
            return;
        };
        if !drive.managed {
            self.set_mount_status(StatusLevel::Warning, t("app.status.disconnect_external"));
            return;
        }
        let Some(service) = self.acquire_service() else {
            return;
        };
        let letter = drive.drive;
        self.set_mount_status(
            StatusLevel::Info,
            &tf(
                "app.status.disconnecting",
                &[("drive", &letter.to_string())],
            ),
        );
        self.submit_job(
            service,
            move |service| jobs::unmount(service.as_ref(), letter),
            StatusTarget::Mount,
        );
    }

    fn begin_open_explorer(&mut self) {
        let Some(index) = self.selected_drive_index() else {
            self.set_mount_status(StatusLevel::Warning, t("app.status.open_no_selection"));
            return;
        };
        let Some(drive) = self.drives.get(index).cloned() else {
            return;
        };
        let root = format!("{}:\\", drive.drive.as_char());
        let root_w = to_wide(&root);
        // SAFETY: root_w 为 NUL 结尾宽字符串，仅查询驱动器类型，不修改任何映射。
        let drive_type = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        // v2：自有 WinFsp 虚拟盘表现为本地卷（通常 DRIVE_FIXED），允许直接打开；
        // WebClient 映射必须仍是远程驱动器；外部只读项也仅在真实存在时打开，不改变任何挂载。
        let winfsp_owned = drive.mode == MountMode::WinFsp && drive.managed;
        if !winfsp_owned && drive_type != DRIVE_TYPE_REMOTE {
            self.set_mount_status(
                StatusLevel::Error,
                &tf(
                    "app.status.open_not_available",
                    &[("drive", &drive.drive.to_string())],
                ),
            );
            return;
        }
        let operation = to_wide("open");
        let file = to_wide("explorer.exe");
        let params = to_wide(&root);
        // SAFETY: 所有宽字符串在调用期间存活；这是唯一允许的外部进程（系统资源管理器），
        // 参数只含盘符根路径，不含任何凭据。
        let result = unsafe {
            ShellExecuteW(
                self.hwnd,
                operation.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result as isize;
        if code > 32 {
            self.set_mount_status(
                StatusLevel::Normal,
                &tf(
                    "app.status.opened_in_explorer",
                    &[("drive", &drive.drive.to_string())],
                ),
            );
        } else {
            self.set_mount_status(
                StatusLevel::Error,
                &tf(
                    "app.status.explorer_failed",
                    &[
                        ("code", &code.to_string()),
                        ("drive", &drive.drive.to_string()),
                    ],
                ),
            );
        }
    }

    /// 用户在配置下拉框中选择了其他项：回填非敏感字段，密码框始终保持清空。
    fn on_profile_selected(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(index) = win::combo_get_index(self.controls.profile_combo) else {
            return;
        };
        if index <= 0 {
            if self.selected_profile_id.is_some() {
                self.reset_form_new();
            }
            return;
        }
        let Some(profile) = self.profiles.get((index - 1) as usize).cloned() else {
            return;
        };
        self.selected_profile_id = Some(profile.id.clone());
        self.set_form_fields_from_profile(&profile);
        self.clear_password_edit();
        self.set_remember(profile.has_saved_password);
        self.update_password_cue();
        self.update_control_states();
    }

    /// 用户点击主窗口常显许可栏的 WinFsp 官方链接：仅用固定 HTTPS 官方常量经系统默认浏览器打开。
    ///
    /// 不接受任何外部输入/配置/剪贴板内容；自动化探针只读取控件文本与样式，绝不发送本命令。
    fn open_winfsp_project_url(&mut self) {
        let operation = to_wide("open");
        let file = to_wide(WINFSP_PROJECT_URL);
        // SAFETY: 两个宽字符串在调用期间存活且以 NUL 结尾；URL 为编译期固定的官方 HTTPS 常量；
        // ShellExecuteW 只请求系统以默认浏览器打开该 http(s) 地址，不执行命令或脚本。
        let result = unsafe {
            ShellExecuteW(
                self.hwnd,
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result as isize;
        if code > 32 {
            self.set_status(StatusLevel::Normal, t("app.status.winfsp_site_opened"));
        } else {
            self.set_status(
                StatusLevel::Warning,
                &tf(
                    "app.status.browser_failed",
                    &[("code", &code.to_string()), ("url", WINFSP_PROJECT_URL)],
                ),
            );
        }
    }

    /// 处理 WM_COMMAND 中的按钮点击与下拉选择通知。
    pub fn handle_command(&mut self, id: u16, code: u16) {
        if code == CBN_SELCHANGE as u16 && id == model::IDC_PROFILE_COMBO {
            self.on_profile_selected();
            return;
        }
        if code == CBN_SELCHANGE as u16 && id == model::IDC_MODE_COMBO {
            self.on_mode_selected();
            return;
        }
        if code == CBN_SELCHANGE as u16 && id == model::IDC_LANGUAGE_COMBO {
            if let Some(index) = win::combo_get_index(self.controls.language_combo) {
                if index >= 0 {
                    self.select_language(index as usize);
                }
            }
            return;
        }
        if code != BN_CLICKED as u16 {
            return;
        }
        if let Some(page) = Page::from_nav_id(id) {
            // 导航（含左下角「关于与许可」）始终可切换；不中断在途任务，页面内联/全局状态各自保留。
            self.switch_page(page);
            return;
        }
        if id == model::IDC_MANAGE_PROFILES {
            if self.pending.is_none() && !self.exit.is_exiting() {
                self.pending_profile_menu = true;
            }
            return;
        }
        if id == model::IDC_ABOUT_LICENSE_BTN {
            self.show_about_license_view();
            return;
        }
        if id == model::IDC_ABOUT_LICENSE_BACK {
            self.hide_about_license_view();
            return;
        }
        if id == model::IDC_DETAILS_BTN {
            if self.current_detail_text().is_some() {
                self.pending_show_details = true;
            }
            return;
        }
        if id == model::IDC_RADIO_CLOSE_ASK
            || id == model::IDC_RADIO_CLOSE_MINIMIZE
            || id == model::IDC_RADIO_CLOSE_EXIT
        {
            self.on_close_action_selected(id);
            return;
        }
        if id == model::IDC_ABOUT_REPO_LINK || id == model::IDC_ABOUT_AUTHOR_LINK {
            // 仅真实 STN_CLICKED(0)；固定 HTTPS 白名单，自动化探针不发送点击。
            self.open_about_link(id);
            return;
        }
        if id == model::IDC_AUTOSTART_CHECK {
            // 开机自启仅由用户显式点击触发写/删 Run；不依赖后台挂载任务，可在操作进行中切换。
            self.on_autostart_toggled();
            return;
        }
        if id == model::IDC_AUTO_CONNECT_CHECK {
            self.on_auto_connect_toggled();
            return;
        }
        if id == model::IDC_SILENT_START_CHECK {
            self.on_silent_start_toggled();
            return;
        }
        if id == model::IDC_LICENSE_URL {
            // SS_NOTIFY 静态文本的 STN_CLICKED 与 BN_CLICKED 同为 0；仅真实鼠标点击进入此分支。
            // 自动化探针只读文本/样式，不发送本命令，避免打开浏览器或联网。
            self.open_winfsp_project_url();
            return;
        }
        if self.pending.is_some() {
            return;
        }
        match id {
            model::IDC_REFRESH => self.begin_refresh(),
            model::IDC_CONNECT => self.begin_connect(),
            model::IDC_SAVE_PROFILE => self.begin_save_profile(),
            model::IDC_DISCONNECT => self.begin_disconnect(),
            model::IDC_OPEN_EXPLORER => self.begin_open_explorer(),
            model::IDC_CACHE_FOLDER_BTN | model::IDC_CACHE_BROWSE
                if !self.drives.iter().any(|drive| drive.managed) =>
            {
                self.pending_pick_cache = true;
            }
            model::IDC_CACHE_RESET if !self.drives.iter().any(|drive| drive.managed) => {
                // 恢复默认同样先弹出说明与确认，再由消息循环调用 apply_data_dir_target。
                self.pending_reset_cache = true;
            }
            // 复选框点击只改变掩码状态，无需额外处理。
            _ => {}
        }
    }

    // ---------- 后台结果应用 ----------

    /// 读取队列并处理属于当前在途请求的结果；过期序号直接丢弃。
    pub fn on_job_ready(&mut self) {
        let mut incoming: Vec<JobMessage> = Vec::new();
        {
            let mut guard = match self.queue.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            while let Some(message) = guard.pop_front() {
                incoming.push(message);
            }
        }
        for message in incoming {
            let expected = self.pending.as_ref().map(|pending| pending.request_id);
            if expected != Some(message.request_id) {
                continue;
            }
            let pending = self.pending.take();
            if let Some(pending) = &pending {
                self.job_target = pending.status_target;
            }
            let restore = pending
                .map(|pending| pending.restore_focus)
                .unwrap_or(std::ptr::null_mut());
            self.handle_job_result(message.result);
            if self.pending_finalize_exit {
                // 后台 shutdown clean：不在此处销毁窗口（仍借用 AppState）；
                // 由消息循环 pump_ui_actions 的 FinalizeExit 在借用之外收尾。
                return;
            }
            self.update_control_states();
            self.restore_focus_after_job(restore);
        }
    }

    fn handle_job_result(&mut self, result: JobResult) {
        match result {
            JobResult::Refresh {
                drives,
                profiles,
                winfsp,
            } => self.apply_refresh_result(drives, profiles, winfsp),
            JobResult::Connect { mount } => self.apply_connect_result(mount),
            JobResult::Save { save } => self.apply_save_result(save),
            JobResult::Delete {
                id,
                outcome,
                profiles,
            } => self.apply_delete_result(&id, outcome, profiles),
            JobResult::Unmount { outcome, drives } => self.apply_unmount_result(outcome, drives),
            JobResult::Shutdown { outcome } => self.apply_shutdown_result(outcome),
            JobResult::AutoRemount { report } => self.apply_auto_remount_result(*report),
            JobResult::InternalFailure => {
                let update = messages::format_internal_failure();
                self.set_target_status(self.job_target, update.level, &update.text);
            }
        }
    }

    fn apply_refresh_result(
        &mut self,
        drives: CoreResult<Vec<DriveInfo>>,
        profiles: CoreResult<Vec<ConnectionProfile>>,
        winfsp: WinFspAvailability,
    ) {
        let update = messages::format_refresh(&drives, &profiles);
        let selected = self.current_mount_mode();
        let winfsp_text = messages::format_winfsp_status(&winfsp, selected);
        let winfsp_unavailable_for_selected =
            selected == MountModeSetting::WinFsp && !winfsp.is_available();
        self.winfsp_status = Some(winfsp);
        if let Ok(fresh) = drives {
            self.apply_drives(fresh, None);
        }
        if let Ok(fresh) = profiles {
            self.profiles = fresh;
            self.rebuild_profile_combo();
        }
        let level = if update.level == StatusLevel::Normal && winfsp_unavailable_for_selected {
            StatusLevel::Warning
        } else {
            update.level
        };
        let combined = format!("{}\n{winfsp_text}", update.text);
        self.set_target_status(self.job_target, level, &combined);
        self.flush_startup_notice(level, &combined);
    }

    fn apply_connect_result(&mut self, mount: CoreResult<Box<ConnectSuccess>>) {
        let success = match mount {
            Ok(success) => success,
            Err(error) => {
                let update = messages::format_connect_failure(&error);
                self.set_target_status(self.job_target, update.level, &update.text);
                return;
            }
        };
        let update = messages::format_connect_success(&success);
        let saved = success.saved_profile.clone();

        if let Ok(fresh) = &success.drives {
            self.apply_drives(fresh.clone(), Some(success.outcome.drive.as_char()));
        }
        match &success.profiles {
            Ok(fresh) => {
                self.profiles = fresh.clone();
                if let Some(saved) = &saved {
                    if !self.profiles.iter().any(|profile| profile.id == saved.id) {
                        upsert_profile(&mut self.profiles, saved);
                    }
                }
            }
            Err(_) => {
                if let Some(saved) = &saved {
                    upsert_profile(&mut self.profiles, saved);
                }
            }
        }

        if let Some(saved) = &saved {
            // 挂载成功后自动保存了配置：回填规范化字段并选中该配置。
            self.selected_profile_id = Some(saved.id.clone());
            self.set_form_fields_from_profile(saved);
            let has_saved = self
                .profiles
                .iter()
                .find(|profile| profile.id == saved.id)
                .map(|profile| profile.has_saved_password)
                .unwrap_or(saved.has_saved_password);
            self.set_remember(has_saved);
            if matches!(success.persistence, PersistOutcome::Stored) {
                self.clear_password_edit();
            }
            self.rebuild_profile_combo();
        } else {
            if let Some(id) = self.selected_profile_id.clone() {
                if !self.profiles.iter().any(|profile| profile.id == id) {
                    self.selected_profile_id = None;
                }
            }
            self.rebuild_profile_combo();
            if let Some(profile) = self.selected_profile().cloned() {
                self.set_remember(profile.has_saved_password);
            }
        }
        self.update_password_cue();
        // 只有真实挂载成功后才维护 5C 记录：已确认保存密码才 upsert，失败/未保存则移除旧记录。
        let record_warning = self.apply_record_update(remount::record_update_after_connect(
            &success,
            success.profile_id.as_deref(),
        ));
        let link_profile_id = success
            .saved_profile
            .as_ref()
            .map(|profile| profile.id.clone())
            .or_else(|| success.profile_id.clone());
        remount::upsert_mount_link(
            &mut self.mounted_links,
            MountLink {
                drive: success.outcome.drive,
                profile_id: link_profile_id,
                mode: success.actual_mode,
            },
        );
        self.set_status_with_record_warning(self.job_target, &update, record_warning);
    }

    fn apply_save_result(&mut self, save: CoreResult<Box<SaveSuccess>>) {
        let success = match save {
            Ok(success) => success,
            Err(error) => {
                self.set_target_status(
                    self.job_target,
                    StatusLevel::Error,
                    &tf(
                        "app.status.save_profile_failed",
                        &[("error", &sanitize_inline(&i18n::core_error_text(&error)))],
                    ),
                );
                return;
            }
        };
        let update = messages::format_save_success(&success);
        match &success.profiles {
            Ok(fresh) => {
                self.profiles = fresh.clone();
                if !self
                    .profiles
                    .iter()
                    .any(|profile| profile.id == success.profile.id)
                {
                    upsert_profile(&mut self.profiles, &success.profile);
                }
            }
            Err(_) => upsert_profile(&mut self.profiles, &success.profile),
        }
        self.selected_profile_id = Some(success.profile.id.clone());
        self.set_form_fields_from_profile(&success.profile);
        let has_saved = self
            .profiles
            .iter()
            .find(|profile| profile.id == success.profile.id)
            .map(|profile| profile.has_saved_password)
            .unwrap_or(success.profile.has_saved_password);
        self.set_remember(has_saved);
        // 保存密码失败时保留密码框内容，便于用户修正后重试；其余成功路径清空密码框。
        if !matches!(success.persistence, PersistOutcome::StoreFailed(_)) {
            self.clear_password_edit();
        }
        self.rebuild_profile_combo();
        self.update_password_cue();
        // 保存配置本身不产生挂载记录；取消记住成功/保存密码失败/确认无保存密码时保守移除旧记录。
        let record_warning = self.apply_record_update(remount::record_update_after_save(
            &success.profile.id,
            &success.persistence,
        ));
        self.set_status_with_record_warning(self.job_target, &update, record_warning);
    }

    fn apply_delete_result(
        &mut self,
        id: &str,
        outcome: CoreResult<()>,
        profiles: CoreResult<Vec<ConnectionProfile>>,
    ) {
        let deleted_name = self
            .profiles
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.name.clone())
            .unwrap_or_else(|| t("app.profile.selected_fallback").to_owned());
        match outcome {
            Ok(()) => {
                let update = messages::format_delete_success(&deleted_name, &profiles);
                match profiles {
                    Ok(mut fresh) => {
                        fresh.retain(|profile| profile.id != id);
                        self.profiles = fresh;
                    }
                    Err(_) => self.profiles.retain(|profile| profile.id != id),
                }
                let record_warning = self.apply_record_update(RecordUpdate::Remove(id.to_owned()));
                remount::forget_mount_links_for_profile(&mut self.mounted_links, id);
                if self.selected_profile_id.as_deref() == Some(id) {
                    self.reset_form_new();
                } else {
                    self.rebuild_profile_combo();
                }
                self.set_status_with_record_warning(self.job_target, &update, record_warning);
            }
            Err(error) => {
                if let Ok(fresh) = profiles {
                    self.profiles = fresh;
                    self.rebuild_profile_combo();
                }
                let update = messages::format_delete_failure(&error);
                self.set_target_status(self.job_target, update.level, &update.text);
            }
        }
    }

    fn apply_unmount_result(
        &mut self,
        outcome: CoreResult<UnmountOutcomeV2>,
        drives: CoreResult<Vec<DriveInfo>>,
    ) {
        // 仅显式卸载成功才移除该盘对应的 auto_remount 项；失败保留记录与账本。
        let record_warning = match &outcome {
            Ok(done) => remount::take_mount_link_for_drive(&mut self.mounted_links, done.drive)
                .and_then(|link| link.profile_id)
                .and_then(|profile_id| self.apply_record_update(RecordUpdate::Remove(profile_id))),
            Err(_) => None,
        };
        let update = messages::format_unmount(&outcome, &drives);
        if let Ok(fresh) = &drives {
            self.apply_drives(fresh.clone(), None);
        }
        self.set_status_with_record_warning(self.job_target, &update, record_warning);
    }

    /// 应用后台 shutdown 结果（ADR-0003 §9.4）：
    /// - clean：关闭自动连接时先清空全部 auto_remount 并尽力原子保存；开启时保留重连清单。
    ///   随后置 pending_finalize_exit，窗口由 pump 在借用外销毁。
    /// - failed 非空或全局错误：exit.abort、保留全部自动重挂记录/窗口/托盘，显示逐项中文错误并恢复主窗口供重试。
    fn apply_shutdown_result(&mut self, outcome: CoreResult<ShutdownOutcome>) {
        match outcome {
            Ok(report) if report.is_clean() => {
                self.clear_auto_remount_for_exit();
                self.pending_finalize_exit = true;
            }
            Ok(report) => {
                self.exit.abort();
                let mut lines = vec![t("app.shutdown.failed_header").to_owned()];
                for failure in &report.failed {
                    let drive = failure.drive.to_string();
                    let error = sanitize_inline(&i18n::core_error_text(&failure.error));
                    lines.push(tf(
                        "app.shutdown.failure_item",
                        &[
                            ("drive", &drive),
                            ("mode", i18n::mount_mode_name(failure.mode)),
                            ("error", &error),
                        ],
                    ));
                }
                if !report.unmounted.is_empty() {
                    let done: Vec<String> = report
                        .unmounted
                        .iter()
                        .map(|item| {
                            tf(
                                "app.shutdown.unmounted_item",
                                &[
                                    ("drive", &item.drive.to_string()),
                                    ("mode", i18n::mount_mode_name(item.mode)),
                                ],
                            )
                        })
                        .collect();
                    let joined = done.join(t("app.list.separator"));
                    lines.push(tf("app.shutdown.unmounted", &[("drives", &joined)]));
                }
                lines.push(t("app.shutdown.guidance").to_owned());
                let text = lines.join("\n");
                self.show_status_and_balloon(StatusLevel::Error, &text, true);
                // 若原先隐藏在托盘，恢复显示主窗口让用户看见逐项错误（在 pump 中借用之外执行）。
                self.pending_show_window = true;
            }
            Err(error) => {
                self.exit.abort();
                let text = tf(
                    "app.shutdown.error",
                    &[("error", &sanitize_inline(&i18n::core_error_text(&error)))],
                );
                self.show_status_and_balloon(StatusLevel::Error, &text, true);
                self.pending_show_window = true;
            }
        }
    }

    // ---------- 开机自启、启动到托盘与 5C 自动重挂 ----------

    /// 用户显式点击设置页复选框：读取勾选状态并交给统一自启切换逻辑。
    fn on_autostart_toggled(&mut self) {
        let desired = win::get_check(self.controls.autostart_check);
        self.apply_autostart_desired(desired);
    }

    /// 右键托盘菜单“开机自启”：与设置页复选框共用同一注册表写入/删除流程与结果提示。
    /// 菜单勾选状态来自真实观察到的 AutostartState，切换后同步复选框与托盘下次菜单快照。
    fn toggle_autostart_from_tray(&mut self) {
        if self.exit.is_exiting() {
            return;
        }
        let currently_enabled = self.autostart_state == AutostartState::Enabled;
        self.apply_autostart_desired(!currently_enabled);
    }

    /// 按期望状态写入或删除 HKCU Run；先按真实结果恢复复选框，再给出当前语言的可读状态。
    fn apply_autostart_desired(&mut self, desired: bool) {
        let control = self.controls.autostart_check;
        let outcome = self.autostart.set_enabled(desired);
        win::set_check(control, outcome.checkbox_checked());
        match outcome {
            AutostartToggleOutcome::Enabled => {
                self.autostart_state = AutostartState::Enabled;
                if self.active_page != Page::Settings {
                    self.set_status(StatusLevel::Success, t("app.autostart.enabled"));
                }
            }
            AutostartToggleOutcome::Disabled => {
                self.autostart_state = AutostartState::Disabled;
                if self.active_page != Page::Settings {
                    self.set_status(StatusLevel::Info, t("app.autostart.disabled"));
                }
            }
            AutostartToggleOutcome::EnableFailed(error) => {
                let text = tf(
                    "app.autostart.enable_failed",
                    &[("error", &error.to_string())],
                );
                self.show_settings_and_balloon(StatusLevel::Error, &text, true);
            }
            AutostartToggleOutcome::DisableFailed(error) => {
                let text = tf(
                    "app.autostart.disable_failed",
                    &[("error", &error.to_string())],
                );
                self.show_settings_and_balloon(StatusLevel::Error, &text, true);
            }
        }
    }

    /// 启动后的首个后台任务：自动连接开关开启且 ui.json 含上次成功记录时，开机自启与手动打开
    /// 都会在后台重连（默认关闭）；关闭或没有记录时沿用只读刷新（不触发、不清空 auto_remount）。
    pub fn begin_startup_refresh(&mut self) {
        if self.settings.auto_connect && !self.settings.auto_remount.is_empty() {
            if self.pending.is_some() {
                return;
            }
            let Some(service) = self.acquire_service() else {
                return;
            };
            let entries = self.settings.auto_remount.clone();
            self.set_status(StatusLevel::Info, t("app.status.auto_remount_starting"));
            self.submit_job(
                service,
                move |service| jobs::auto_remount(service.as_ref(), entries),
                StatusTarget::Global,
            );
        } else {
            self.begin_refresh();
        }
    }

    /// 把记录维护动作落到 ui.json：只有原子保存成功才提交内存；失败返回非阻塞警告文本并发气泡。
    fn apply_record_update(&mut self, update: RecordUpdate) -> Option<String> {
        let removing = matches!(&update, RecordUpdate::Remove(_));
        let mut candidate = self.settings.clone();
        if !remount::apply_record_update(&mut candidate, update) {
            return None;
        }
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.startup_notice = None;
                None
            }
            Err(error) => {
                let warning = messages::format_record_save_failure(removing, &error).text;
                let _ = self
                    .tray
                    .show_balloon(t("app.balloon.remount_title"), &warning, true);
                Some(warning)
            }
        }
    }

    /// 自动阶段批量清理失效记录（一次原子保存）；失败时不提交内存并返回非阻塞警告。
    fn apply_auto_removals(&mut self, ids: &[String]) -> Option<String> {
        if ids.is_empty() {
            return None;
        }
        let mut candidate = self.settings.clone();
        if !remount::remove_auto_remount_many(&mut candidate, ids) {
            return None;
        }
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
                self.startup_notice = None;
                None
            }
            Err(error) => {
                let warning = messages::format_record_save_failure(true, &error).text;
                let _ = self
                    .tray
                    .show_balloon(t("app.balloon.remount_title"), &warning, true);
                Some(warning)
            }
        }
    }

    /// 状态区显示基础结果；记录落盘失败时追加警告并提升级别，不覆盖/谎报挂载成功。
    fn set_status_with_record_warning(
        &mut self,
        target: StatusTarget,
        base: &StatusUpdate,
        warning: Option<String>,
    ) {
        if let Some(warning) = warning {
            let level = if base.level == StatusLevel::Error {
                StatusLevel::Error
            } else {
                StatusLevel::Warning
            };
            let text = format!("{}\n{}", base.text, warning);
            self.set_target_status(target, level, &text);
        } else {
            self.set_target_status(target, base.level, &base.text);
        }
    }

    /// 应用 5C 后台报告：更新驱动器/配置缓存、挂载账本、失效记录清理、状态区与逐项非阻塞气泡。
    fn apply_auto_remount_result(&mut self, report: AutoRemountReport) {
        let removal_ids = report.removal_ids();
        let links = report.successful_links();
        // 先尝试落盘失效记录清理；失败时后续文案明确不谎称已清理。
        let record_warning = self.apply_auto_removals(&removal_ids);
        let notices = messages::auto_remount_notices(&report.outcomes, record_warning.is_none());
        for link in links {
            remount::upsert_mount_link(&mut self.mounted_links, link);
        }
        if let Ok(fresh) = &report.drives {
            self.apply_drives(fresh.clone(), None);
        }
        if let Ok(fresh) = &report.profiles {
            self.profiles = fresh.clone();
            self.rebuild_profile_combo();
        }
        let update = messages::format_auto_remount(&report, record_warning.as_deref());
        self.set_status(update.level, &update.text);
        for notice in notices {
            let _ = self
                .tray
                .show_balloon(notice.title, &notice.text, notice.warning);
        }
    }

    /// 显式退出 clean 收尾：关闭“启动后自动连接”时清空全部 auto_remount 并原子保存；
    /// 开启时保留记录作为下次启动的重连清单；无需变更时不写盘、不改设置。
    /// t7 接线点：只有 core shutdown 成功（failed 为空）后才可调用；失败必须不清理记录并保留进程。
    fn clear_auto_remount_for_exit(&mut self) {
        let mut candidate = self.settings.clone();
        if !remount::clear_auto_remount_on_exit(&mut candidate) {
            return;
        }
        match self.store.save(&candidate) {
            Ok(()) => {
                self.settings = candidate;
            }
            Err(error) => {
                // ADR §9.4：卸载已成功时记录清理写盘失败仍退出，但必须如实告知下次可能按旧记录重挂。
                let text = tf(
                    "app.remount.clear_save_failed",
                    &[("error", &error.to_string())],
                );
                self.set_status(StatusLevel::Warning, &text);
                let _ = self
                    .tray
                    .show_balloon(t("app.balloon.remount_title"), &text, true);
            }
        }
    }

    // ---------- 托盘、关闭策略与统一退出 ----------

    /// 根据当前缓存刷新托盘提示（NIM_MODIFY；图标尚未添加时回退 NIM_ADD 重试）。
    fn refresh_tray_tip(&mut self) {
        let tip = tray::tooltip_text(self.drives.len());
        let _ = self.tray.update_tip(&tip);
    }

    /// 托盘只读状态区文字。数据仅来自最近一次 list_drives 缓存的真实模式与容量文字：
    /// WinFsp Known → display_text；WinFsp Unknown → “容量未知（服务端未提供配额）”；
    /// WebClient（含外部 WNet）→ “容量未知（WebClient 兼容模式不读取服务端配额）”。打开菜单前不阻塞刷新。
    fn tray_status_lines(&self) -> Vec<String> {
        let statuses: Vec<TrayDriveStatus> = self
            .drives
            .iter()
            .map(TrayDriveStatus::from_drive_info)
            .collect();
        tray::status_lines(&statuses)
    }

    /// 启动时 ui.json 无效/不可持久化的提示：在首个最终状态后追加到状态区（不弹阻塞消息框）。
    fn flush_startup_notice(&mut self, level: StatusLevel, text: &str) {
        let Some(notice) = self.startup_notice.take() else {
            return;
        };
        // 启动/迁移/损坏配置等后台通知与本次结果显示的底部一行全局状态中（单行折叠，完整文本
        // 通过「查看详情」阅读）；页面内联状态仍只保留本次操作结果。
        let combined_level = if level == StatusLevel::Error {
            StatusLevel::Error
        } else {
            StatusLevel::Warning
        };
        let combined = format!("{notice} {text}");
        self.set_status(combined_level, &combined);
    }

    /// 设置状态区并按需发送非阻塞托盘气泡；绝不调用 MessageBox 阻塞 UI。
    fn show_status_and_balloon(&mut self, level: StatusLevel, text: &str, balloon: bool) {
        self.set_status(level, text);
        if balloon {
            let owned = text.to_owned();
            let warning = matches!(level, StatusLevel::Warning | StatusLevel::Error);
            let _ = self
                .tray
                .show_balloon(t("app.balloon.settings_title"), &owned, warning);
        }
    }

    /// 设置页失败提示：停留在设置页时写入卡片底部，同时按需发托盘气泡。
    fn show_settings_and_balloon(&mut self, level: StatusLevel, text: &str, balloon: bool) {
        self.set_settings_status(level, text);
        if balloon {
            let owned = text.to_owned();
            let warning = matches!(level, StatusLevel::Warning | StatusLevel::Error);
            let _ = self
                .tray
                .show_balloon(t("app.balloon.settings_title"), &owned, warning);
        }
    }

    /// TaskbarCreated：Explorer 重启后重新 NIM_ADD 并刷新提示；失败不崩溃。
    fn on_taskbar_created(&mut self) {
        let _ = self.tray.on_taskbar_created();
    }

    /// Shell_NotifyIconW 回调：只记录意图，真正的菜单/恢复动作由消息循环在借用之外执行。
    ///
    /// NOTIFYICON_VERSION_4 的 lParam 低 16 位为事件码、高 16 位为图标 ID；旧协议低 16 位同样是事件。
    /// 同时兼容 v4 的 NIN_SELECT / NIN_KEYSELECT 与旧协议的 WM_LBUTTONUP / WM_LBUTTONDBLCLK。
    fn on_tray_callback(&mut self, lparam: LPARAM) -> bool {
        let event = (lparam as usize & 0xFFFF) as u32;
        match event {
            NIN_SELECT | NIN_KEYSELECT_EVENT | WM_LBUTTONUP | WM_LBUTTONDBLCLK
                if !self.exit.is_exiting() =>
            {
                // 若对话框/菜单正在模态，恢复动作由消息循环在借用之外执行。
                self.pending_show_window = true;
                true
            }
            // 右键单击只打开上下文菜单；菜单已打开或退出阶段不重复弹出。
            WM_RBUTTONUP | WM_CONTEXTMENU if !self.tray_menu_active && !self.exit.is_exiting() => {
                self.pending_tray_menu = true;
                true
            }
            _ => false,
        }
    }

    /// 处理 TrackPopupMenu 返回的命令 ID（在模态菜单关闭后调用）。
    fn handle_tray_command(&mut self, command: u32) {
        match command {
            model::IDM_TRAY_SHOW => self.pending_show_window = true,
            model::IDM_TRAY_AUTOSTART => self.toggle_autostart_from_tray(),
            model::IDM_TRAY_RESTORE_ASK => self.restore_ask_setting(),
            model::IDM_TRAY_EXIT if !self.exit.is_exiting() => {
                self.pending_exit_trigger = Some(ExitTrigger::TrayMenu);
            }
            _ => {
                if let Some(index) = model::tray_language_index(command) {
                    self.select_language(index);
                }
            }
        }
    }

    /// 托盘菜单“关闭时每次询问”：把 close_action 设回 ask 并原子保存（含修复损坏文件）。
    fn restore_ask_setting(&mut self) {
        let store = self.store.clone();
        let base = self.settings.clone();
        let mut failure: Option<SaveError> = None;
        let mut policy = ClosePolicy::new(self.settings.close_action);
        let saved_ok = policy.restore_ask(|action| {
            let mut candidate = base.clone();
            candidate.close_action = action;
            match store.save(&candidate) {
                Ok(()) => true,
                Err(error) => {
                    failure = Some(error);
                    false
                }
            }
        });
        // 无论保存成功与否，本次运行的内存值都恢复为每次询问（保存失败时下次启动可能读旧值）。
        self.settings.close_action = policy.action();
        self.sync_close_action_controls();
        if saved_ok {
            self.startup_notice = None;
            let update = messages::format_restore_ask(Ok(()));
            self.set_status(update.level, &update.text);
        } else {
            let error = failure.unwrap_or(SaveError::Unavailable);
            let update = messages::format_restore_ask(Err(error));
            self.show_status_and_balloon(update.level, &update.text, true);
        }
    }

    /// 应用任务对话框返回值：记住/不记住/保存失败回退 ask，均由纯 ClosePolicy 决策。
    fn apply_close_outcome(&mut self, outcome: AskOutcome) -> AppliedClose {
        let base = self.settings.clone();
        let store = self.store.clone();
        let mut failure: Option<SaveError> = None;
        let mut policy = ClosePolicy::new(self.settings.close_action);
        let applied = policy.apply_dialog_outcome(outcome, |action| {
            let mut candidate = base.clone();
            candidate.close_action = action;
            match store.save(&candidate) {
                Ok(()) => true,
                Err(error) => {
                    failure = Some(error);
                    false
                }
            }
        });
        self.settings.close_action = policy.action();
        // 记住/恢复/取消等对话框结果同步到设置页三单选；取消不写文件、内存仍 ask。
        self.sync_close_action_controls();
        if applied.save_failed {
            let error = failure.unwrap_or(SaveError::Unavailable);
            let chosen = match applied.choice {
                CloseChoice::MinimizeToTray => CloseAction::MinimizeToTray,
                CloseChoice::Exit => CloseAction::Exit,
                CloseChoice::Cancel => CloseAction::Ask,
            };
            let update = messages::format_remember_save_failure(chosen, &error);
            self.show_status_and_balloon(update.level, &update.text, true);
        } else if applied.remembered {
            // 用户显式修改设置并保存成功：损坏的旧文件已被合法内容原子替换，清除启动提示。
            self.startup_notice = None;
        }
        applied
    }

    /// 取出下一个延迟 UI 动作（只读/清标志，不执行任何模态调用）。
    fn take_pending_ui_action(&mut self) -> Option<UiAction> {
        if self.pending_finalize_exit {
            self.pending_finalize_exit = false;
            return Some(UiAction::FinalizeExit);
        }
        if self.exit.is_exiting() {
            self.pending_show_window = false;
            self.pending_tray_menu = false;
            self.pending_pick_cache = false;
            self.pending_reset_cache = false;
            self.pending_profile_menu = false;
            self.pending_show_details = false;
            self.pending_close_request = false;
            self.pending_exit_trigger = None;
            return None;
        }
        if self.pending_show_details {
            self.pending_show_details = false;
            if let Some(text) = self.current_detail_text() {
                return Some(UiAction::ShowDetails { text });
            }
        }
        if self.pending_profile_menu {
            self.pending_profile_menu = false;
            if self.pending.is_none() && !self.exit.is_exiting() {
                return Some(UiAction::ShowProfileMenu {
                    can_delete: self.selected_profile_id.is_some(),
                });
            }
        }
        if self.pending_reset_cache {
            self.pending_reset_cache = false;
            return Some(UiAction::ResetCacheDirectory);
        }
        if self.pending_pick_cache {
            self.pending_pick_cache = false;
            return Some(UiAction::PickCacheDirectory);
        }
        if let Some(trigger) = self.pending_exit_trigger.take() {
            if self.pending.is_some() {
                self.set_status(StatusLevel::Warning, t("app.status.busy_exit"));
            } else {
                return Some(UiAction::Exit(trigger));
            }
        }
        if self.pending_show_window {
            self.pending_show_window = false;
            return Some(UiAction::ShowMainWindow);
        }
        if self.pending_tray_menu {
            self.pending_tray_menu = false;
            if self.tray_menu_active {
                return None;
            }
            self.tray_menu_active = true;
            return Some(UiAction::ShowTrayMenu {
                lines: self.tray_status_lines(),
                ask_checked: self.settings.close_action == CloseAction::Ask,
                autostart_checked: self.autostart_state == AutostartState::Enabled,
            });
        }
        if self.pending_close_request {
            self.pending_close_request = false;
            if self.close_dialog_active {
                return None;
            }
            let policy = ClosePolicy::new(self.settings.close_action);
            match policy.decision(self.pending.is_some(), self.exit.is_exiting()) {
                CloseDecision::IgnoreBusy => {
                    self.set_status(StatusLevel::Warning, t("app.status.busy_close"));
                }
                CloseDecision::MinimizeToTray => return Some(UiAction::MinimizeToTray),
                CloseDecision::BeginExit => {
                    return Some(UiAction::Exit(ExitTrigger::ConfiguredClose));
                }
                CloseDecision::Ask => {
                    // 标记对话框活动：模态期间再次到达的 WM_CLOSE 被忽略，避免叠加弹窗。
                    self.close_dialog_active = true;
                    return Some(UiAction::AskClose);
                }
            }
        }
        None
    }

    // ---------- 窗口生命周期与 DPI ----------

    /// WM_DPICHANGED：按新 DPI 重建字体、重新布局控件，并采用系统建议的窗口矩形。
    pub fn on_dpi_changed(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let new_dpi = ((wparam >> 16) & 0xFFFF) as u32;
        let suggested = lparam as *const RECT;
        if new_dpi < 48 || suggested.is_null() {
            return;
        }
        let new_font = win::create_ui_font(new_dpi);
        if !new_font.is_null() {
            win::apply_font(&self.controls, new_font);
            if !self.font.is_null() {
                // SAFETY: 旧字体由本状态创建，切换完全部控件后释放。
                unsafe {
                    DeleteObject(self.font);
                }
            }
            self.font = new_font as HGDIOBJ;
        }
        let new_heading = win::create_heading_font(new_dpi);
        if !new_heading.is_null() {
            let c = self.controls;
            win::apply_font_to(
                &[
                    c.caption,
                    c.group_drives,
                    c.group_settings,
                    c.settings_group_general,
                    c.settings_group_startup,
                    c.settings_group_advanced,
                    c.about_app_name,
                ],
                new_heading,
            );
            if !self.heading_font.is_null() {
                // SAFETY: 旧标题字体由本状态创建，切换完全部控件后释放。
                unsafe {
                    DeleteObject(self.heading_font);
                }
            }
            self.heading_font = new_heading as HGDIOBJ;
        }
        let new_page_title = win::create_page_title_font(new_dpi);
        if !new_page_title.is_null() {
            win::apply_font_to(&[self.controls.page_title], new_page_title);
            if !self.page_title_font.is_null() {
                // SAFETY: 旧页标题字体由本状态创建，切换后释放。
                unsafe {
                    DeleteObject(self.page_title_font);
                }
            }
            self.page_title_font = new_page_title as HGDIOBJ;
        }
        self.dpi = new_dpi;
        let rect = unsafe { *suggested };
        // SAFETY: hwnd 为当前主窗口；按系统建议矩形移动，不改变 Z 序与激活状态。
        // 系统建议矩形已按新 DPI 缩放；SetWindowPos 会同步触发 WM_SIZE，由 on_size_changed 重新生成自适应布局。
        unsafe {
            SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        // 不假设 WM_SIZE 一定先于此处到达：按当前实际客户区再校准一次（布局相等时是空操作）。
        let mut client: RECT = unsafe { std::mem::zeroed() };
        // SAFETY: hwnd 有效；GetClientRect 只读客户区尺寸。
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        self.on_size_changed(client.right - client.left, client.bottom - client.top);
        // SAFETY: list 为当前主窗口的 ListView；列宽已由 apply_layout 重算，此处请求重绘。
        unsafe {
            InvalidateRect(self.controls.list, std::ptr::null(), 1);
        }
    }

    /// WM_SIZE：窗口被拖动缩放或最大化后，按新的客户区像素尺寸重新计算并应用自适应布局。
    pub fn on_size_changed(&mut self, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let new_layout = Layout::for_client(self.dpi, width, height);
        if new_layout == self.layout {
            return;
        }
        self.layout = new_layout;
        self.apply_layout();
        // 列表列宽随可用宽度重算；其余控件由 MoveWindow 触发重绘，不在此强制整窗同步重绘以避免拖动卡顿。
        // SAFETY: list 为当前主窗口的 ListView；仅请求重绘。
        unsafe {
            InvalidateRect(self.controls.list, std::ptr::null(), 1);
        }
    }

    /// WM_DESTROY：移除托盘图标、标记不再接收后台消息、释放字体并退出消息循环。
    pub fn on_destroy(&mut self) {
        // 安全退出路径已先 NIM_DELETE；这里再次调用是幂等的最终保障（例如系统直接销毁窗口）。
        self.tray.remove();
        self.exit.mark_finished();
        self.alive.store(false, Ordering::Release);
        if !self.font.is_null() {
            // SAFETY: 子控件此时已销毁，字体由本状态独占，可安全释放。
            unsafe {
                DeleteObject(self.font);
            }
            self.font = std::ptr::null_mut();
        }
        if !self.heading_font.is_null() {
            // SAFETY: 子控件此时已销毁，标题字体由本状态独占，可安全释放。
            unsafe {
                DeleteObject(self.heading_font);
            }
            self.heading_font = std::ptr::null_mut();
        }
        if !self.page_title_font.is_null() {
            // SAFETY: 子控件此时已销毁，页标题字体由本状态独占，可安全释放。
            unsafe {
                DeleteObject(self.page_title_font);
            }
            self.page_title_font = std::ptr::null_mut();
        }
        if !self.controls.cache_folder_icon.is_null() {
            // SAFETY: 文件夹按钮窗口已销毁，库存图标句柄由本实例独占，仅释放一次。
            unsafe {
                DestroyIcon(self.controls.cache_folder_icon);
            }
            self.controls.cache_folder_icon = std::ptr::null_mut();
        }
        // SAFETY: 通知消息循环在主窗口销毁后退出。
        unsafe {
            PostQuitMessage(0);
        }
    }
}

/// 显示并前置主窗口：隐藏到托盘的窗口用 SW_SHOW，已最小化到任务栏的用 SW_RESTORE。
fn show_main_window_now(hwnd: HWND) {
    // 若以 --minimized-to-tray 隐藏常驻，窗口仍带 WS_EX_NOACTIVATE；真正要显示时先恢复可激活，
    // 之后 ShowWindow + SetForegroundWindow 才能把主窗口显示并前置。
    win::allow_activation(hwnd);
    // SAFETY: hwnd 为当前 UI 线程的主窗口；仅在无 AppState 借用时调用。
    unsafe {
        let iconic = IsIconic(hwnd) != 0;
        ShowWindow(hwnd, if iconic { SW_RESTORE } else { SW_SHOW });
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            // 系统前台锁可能拒绝隐藏常驻进程的 SetForegroundWindow（例如二次启动的调用方本身没有前台权限）。
            // 临时附加到当前前台窗口的输入队列后再前置；无论成功与否都立即解除附加，不持有其它线程状态。
            let foreground = GetForegroundWindow();
            let fg_thread = if foreground.is_null() {
                0
            } else {
                GetWindowThreadProcessId(foreground, std::ptr::null_mut())
            };
            let current = GetCurrentThreadId();
            let attached = fg_thread != 0 && fg_thread != current && AttachThreadInput(current, fg_thread, 1) != 0;
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(current, fg_thread, 0);
            }
        }
    }
}

/// 最小化到托盘：仅 SW_HIDE 隐藏主窗口，保留窗口句柄、消息循环、托盘与全部挂载。
/// 托盘图标不可用时不隐藏，避免留下无入口的隐形进程，并给出非阻塞提示。
unsafe fn minimize_to_tray_now(state_ptr: *mut AppState) -> bool {
    // SAFETY: state_ptr 由 run_gui 的 Box::into_raw 产生，在窗口销毁前有效；调用期间无其他借用。
    let (hwnd, tray_ready) = {
        let state = &mut *state_ptr;
        if state.exit.is_exiting() {
            return false;
        }
        let mut ready = state.tray.is_added();
        if !ready {
            // 启动瞬间 Shell 未就绪导致 NIM_ADD 失败：隐藏前再重试一次。
            let tip = tray::tooltip_text(state.drives.len());
            ready = state.tray.update_tip(&tip);
        }
        (state.hwnd, ready)
    };
    if !tray_ready {
        let state = &mut *state_ptr;
        state.show_status_and_balloon(
            StatusLevel::Warning,
            t("app.status.tray_failed_close"),
            true,
        );
        return false;
    }
    // SAFETY: hwnd 有效；ShowWindow(SW_HIDE) 不在持有 AppState 借用时调用，可安全重入窗口过程。
    ShowWindow(hwnd, SW_HIDE);
    true
}

/// 统一安全退出入口（显式退出/直接关闭/托盘退出的唯一启动路径）。
///
/// 进入退出阶段后立即在后台工作线程调用 core shutdown()（不冻结消息循环，仍可重绘/响应托盘）；
/// 此期间 exit.is_exiting() 为真，重复关闭/退出请求一律忽略。后台结果由 apply_shutdown_result 处理：
/// 仅 clean 才清空 auto_remount 并经 FinalizeExit 在借用之外移除托盘/销毁窗口；失败 abort 并保留全部状态。
/// 返回 true 仅表示窗口已同步销毁（当前异步路径恒为 false，由消息循环在 FinalizeExit 后结束）。
unsafe fn request_safe_exit(state_ptr: *mut AppState, trigger: ExitTrigger) -> bool {
    // SAFETY: state_ptr 有效且调用方未持有借用。
    let state = &mut *state_ptr;
    if !state.exit.begin(trigger) {
        return false;
    }
    if state.pending.is_some() {
        state.exit.abort();
        state.set_status(StatusLevel::Warning, t("app.status.busy_exit"));
        return false;
    }
    let Some(service) = state.service.clone() else {
        // 本实例从未成功初始化核心服务（例如 APPDATA 不可用），因此不可能创建过自有挂载：
        // 没有需要 shutdown 的对象，按 clean 处理，允许清理自动重挂意图（尽力保存，失败如实提示）并退出。
        state.clear_auto_remount_for_exit();
        state.pending_finalize_exit = true;
        return false;
    };
    state.set_status(StatusLevel::Info, t("app.status.securely_exiting"));
    state.submit_job(
        service,
        |service| jobs::shutdown(service.as_ref()),
        StatusTarget::Global,
    );
    if state.pending.is_none() {
        // spawn_job 失败：submit_job 已显示错误并回滚 pending；取消退出状态，不清理任何记录。
        state.exit.abort();
        return false;
    }
    false
}

/// FinalizeExit（在 AppState 借用之外调用）：后台 shutdown 已 clean 且 auto_remount 已清理。
/// 移除托盘图标后销毁主窗口；WM_DESTROY 幂等移除并 PostQuitMessage，WM_NCDESTROY 释放 AppState。
/// 返回 true 表示窗口已销毁、消息循环应结束；DestroyWindow 极少数失败时回滚退出状态并恢复托盘提示。
unsafe fn finalize_exit_now(state_ptr: *mut AppState) -> bool {
    let hwnd = {
        // SAFETY: state_ptr 有效；调用方（pump_ui_actions）未持有任何借用。
        let state = &mut *state_ptr;
        state.tray.remove();
        state.hwnd
    };
    // SAFETY: hwnd 有效；此时不持有 AppState 借用，DestroyWindow 重入 WM_DESTROY/WM_NCDESTROY 安全。
    let destroyed = DestroyWindow(hwnd);
    if destroyed == 0 {
        let state = &mut *state_ptr;
        state.exit.abort();
        let tip = tray::tooltip_text(state.drives.len());
        let _ = state.tray.update_tip(&tip);
        state.show_status_and_balloon(
            StatusLevel::Error,
            t("app.status.close_window_failed"),
            true,
        );
        return false;
    }
    // 成功：WM_DESTROY/WM_NCDESTROY 已在 DestroyWindow 内完成，此后不再解引用指针。
    true
}

/// 消息循环泵：在 AppState 借用之外执行模态 UI（TaskDialog/TrackPopupMenu）与窗口状态切换。
/// 返回 true 表示主窗口已销毁/统一退出完成，调用方应立即结束消息循环。
pub fn pump_ui_actions(state_ptr: *mut AppState) -> bool {
    loop {
        // SAFETY: 主窗口存活期间 state_ptr 有效；此处的借用在下一次模态调用前结束。
        let action = {
            let state = unsafe { &mut *state_ptr };
            state.take_pending_ui_action()
        };
        let Some(action) = action else {
            return false;
        };
        match action {
            UiAction::ShowMainWindow => {
                let hwnd = unsafe { (*state_ptr).hwnd };
                show_main_window_now(hwnd);
            }
            UiAction::PickCacheDirectory => {
                let owner = unsafe { (*state_ptr).hwnd };
                if let Some(path) = win::pick_folder(owner, t("win.cache.dialog_title")) {
                    let path_text = path.display().to_string();
                    let prompt = tf("app.confirm.cache_change.text", &[("path", &path_text)]);
                    if win::confirm_yes_no(
                        owner,
                        t("app.confirm.cache_change.caption"),
                        &prompt,
                        false,
                    ) {
                        let state = unsafe { &mut *state_ptr };
                        state.apply_data_dir_target(&path);
                    }
                }
            }
            UiAction::ResetCacheDirectory => {
                let owner = unsafe { (*state_ptr).hwnd };
                let target = unsafe { (*state_ptr).storage.as_ref().map(|r| r.default_dir.clone()) };
                if let Some(path) = target {
                    let path_text = path.display().to_string();
                    let prompt = tf("app.confirm.cache_change.text", &[("path", &path_text)]);
                    if win::confirm_yes_no(
                        owner,
                        t("app.confirm.cache_change.caption"),
                        &prompt,
                        false,
                    ) {
                        let state = unsafe { &mut *state_ptr };
                        state.apply_data_dir_target(&path);
                    }
                }
            }
            UiAction::ShowProfileMenu { can_delete } => {
                let (owner, anchor) = unsafe {
                    let state = &*state_ptr;
                    (state.hwnd, state.controls.manage_profiles)
                };
                // TrackPopupMenu 为模态调用，必须在 AppState 借用之外执行。
                let command = win::show_profile_menu(owner, anchor, can_delete);
                let state = unsafe { &mut *state_ptr };
                match command {
                    model::IDM_PROFILE_NEW => state.begin_new_profile(),
                    model::IDM_PROFILE_DELETE => state.begin_delete_profile(),
                    _ => {}
                }
            }
            UiAction::ShowDetails { text } => {
                let owner = unsafe { (*state_ptr).hwnd };
                win::show_details(owner, t("win.details"), &text);
            }
            UiAction::MinimizeToTray => {
                let _ = unsafe { minimize_to_tray_now(state_ptr) };
            }
            UiAction::Exit(trigger) => {
                if unsafe { request_safe_exit(state_ptr, trigger) } {
                    return true;
                }
            }
            UiAction::FinalizeExit => {
                if unsafe { finalize_exit_now(state_ptr) } {
                    return true;
                }
            }
            UiAction::ShowTrayMenu {
                lines,
                ask_checked,
                autostart_checked,
            } => {
                let owner = unsafe { (*state_ptr).hwnd };
                let Some(menu) = PopupMenu::build(
                    &lines,
                    ask_checked,
                    autostart_checked,
                    i18n::current_index(),
                ) else {
                    let state = unsafe { &mut *state_ptr };
                    state.tray_menu_active = false;
                    state.show_status_and_balloon(
                        StatusLevel::Warning,
                        t("app.status.tray_menu_failed"),
                        false,
                    );
                    continue;
                };
                // 模态菜单期间会派发消息并重入窗口过程；此时不持有任何 AppState 借用。
                let command = tray::track_popup_menu(owner, &menu);
                drop(menu);
                let state = unsafe { &mut *state_ptr };
                state.tray_menu_active = false;
                if command != 0 {
                    state.handle_tray_command(command);
                }
            }
            UiAction::AskClose => {
                let owner = unsafe { (*state_ptr).hwnd };
                // 原生 TaskDialogIndirect 的模态循环在借用之外运行；嵌套消息可安全更新状态。
                let outcome = win::ask_close_choice(owner);
                let Some(outcome) = outcome else {
                    let state = unsafe { &mut *state_ptr };
                    state.close_dialog_active = false;
                    state.show_status_and_balloon(
                        StatusLevel::Warning,
                        t("app.status.close_dialog_failed"),
                        true,
                    );
                    continue;
                };
                let applied = {
                    let state = unsafe { &mut *state_ptr };
                    state.close_dialog_active = false;
                    state.apply_close_outcome(outcome)
                };
                match applied.choice {
                    CloseChoice::Cancel => {}
                    CloseChoice::MinimizeToTray => {
                        let _ = unsafe { minimize_to_tray_now(state_ptr) };
                    }
                    CloseChoice::Exit => {
                        if unsafe { request_safe_exit(state_ptr, ExitTrigger::AskDialogChoice) } {
                            return true;
                        }
                    }
                }
            }
        }
    }
}

/// 单行状态框显示文本：把换行折叠为空格并压缩空白，保留原始全文供「查看详情」。
fn compact_status_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 超过一行可舒适显示的阈值（按字符数）或含换行时，提供「查看详情」。
fn status_needs_details(text: &str) -> bool {
    text.contains('\n') || text.chars().count() > 52
}

/// 启动时对 Run 值的失败/不匹配给出可选的非阻塞说明；缺失或精确匹配不提示。
fn autostart_notice(state: AutostartState) -> Option<String> {
    match state {
        AutostartState::OtherPathOrArgs => Some(t("app.autostart.notice.other_path").to_owned()),
        AutostartState::ReadFailed(code) => Some(tf(
            "app.autostart.notice.read_failed",
            &[("code", &code.to_string())],
        )),
        AutostartState::Disabled | AutostartState::Enabled => None,
    }
}

fn append_startup_notice(slot: &mut Option<String>, text: String) {
    match slot {
        Some(existing) => {
            existing.push('\n');
            existing.push_str(&text);
        }
        None => *slot = Some(text),
    }
}

fn upsert_profile(cache: &mut Vec<ConnectionProfile>, saved: &ConnectionProfile) {
    if let Some(existing) = cache.iter_mut().find(|profile| profile.id == saved.id) {
        *existing = saved.clone();
    } else {
        cache.push(saved.clone());
    }
    cache.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn set_subitem(list: HWND, row: i32, column: i32, text: &str) {
    let mut wide = to_wide(text);
    let mut item: LVITEMW = unsafe { std::mem::zeroed() };
    item.iSubItem = column;
    item.pszText = wide.as_mut_ptr();
    item.cchTextMax = wide.len() as i32;
    // SAFETY: wide 与 item 在 SendMessageW 调用期间存活；LVM_SETITEMTEXTW 只读取它们。
    unsafe {
        SendMessageW(
            list,
            LVM_SETITEMTEXTW,
            row as usize,
            &item as *const LVITEMW as LPARAM,
        );
    }
}

/// 主窗口过程：用 catch_unwind 确保任何 panic 都不会越过 FFI 边界。
pub unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: 由窗口过程直接调用，参数来自系统。
        unsafe { wnd_proc_inner(hwnd, msg, wparam, lparam) }
    }));
    match outcome {
        Ok(result) => result,
        Err(_) => {
            if msg == WM_NCDESTROY {
                0
            } else {
                // SAFETY: 回退到系统默认处理，不访问可能不一致的内部状态。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }
}

unsafe fn wnd_proc_inner(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // 在状态指针安装前后都可能收到：只依赖 hwnd 与最小客户区 DIP 常量，确保最小尺寸限制始终生效。
    if msg == WM_GETMINMAXINFO {
        win::enforce_min_track_size(hwnd, lparam);
        return 0;
    }
    if msg == WM_NOTIFY && LIST_UPDATING.with(|flag| flag.get()) {
        return 0;
    }
    // SAFETY: GWLP_USERDATA 仅在窗口创建完成后由本模块写入 Box<AppState> 裸指针。
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        // SAFETY: 指针由 Box::into_raw 产生且只在此处取回并释放一次。
        let state = Box::from_raw(state_ptr);
        drop(state);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // SAFETY: 窗口存活期间指针有效，所有访问都在 UI 线程执行。
    let state = &mut *state_ptr;
    if state.taskbar_created_message != 0 && msg == state.taskbar_created_message {
        state.on_taskbar_created();
        return 0;
    }
    match msg {
        model::WM_APP_TRAY => {
            if state.on_tray_callback(lparam) {
                // Shell 可能以同步发送（而非投递）送达托盘回调；此时 GetMessageW 不会带着该回调返回，
                // pump_ui_actions 也就不会被调用。自投递一条空消息唤醒消息循环，
                // 让显示主窗口/托盘菜单在 AppState 借用之外立即执行。
                let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
            }
            0
        }
        model::WM_APP_ACTIVATE => {
            // 第二实例（例如再次双击快捷方式）请求显示已有主窗口：只记录意图，
            // 由消息循环在释放 AppState 借用后复用托盘“显示主窗口”路径显示/恢复并前置。
            if !state.exit.is_exiting() {
                state.pending_show_window = true;
                1
            } else {
                0
            }
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            let code = ((wparam >> 16) & 0xFFFF) as u16;
            if id == IDCANCEL as u16 {
                let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                return 0;
            }
            if id == IDOK as u16 {
                return 0;
            }
            state.handle_command(id, code);
            0
        }
        WM_NOTIFY => {
            let header = lparam as *const NMHDR;
            if !header.is_null() {
                // SAFETY: WM_NOTIFY 的 lParam 指向系统提供的 NMHDR。
                let header = &*header;
                if header.hwndFrom == state.controls.list && header.code == LVN_ITEMCHANGED {
                    state.update_control_states();
                } else if header.hwndFrom == state.controls.list && header.code == NM_DBLCLK {
                    // 挂载页列表双击：快捷切换到所选盘（复用打开逻辑，不断开其他盘）。
                    state.on_mount_list_activated();
                }
            }
            0
        }
        model::WM_APP_JOB_READY => {
            state.on_job_ready();
            0
        }
        WM_CTLCOLORSTATIC => state.on_ctl_color(wparam, lparam),
        WM_DRAWITEM => theme::draw_item(wparam, lparam, state.active_page),
        WM_CLOSE => {
            // 只记录关闭意图；决策、任务对话框与安全退出在消息循环中、释放 AppState 借用后执行。
            if !state.close_dialog_active && !state.exit.is_exiting() {
                state.pending_close_request = true;
            }
            0
        }
        WM_DESTROY => {
            state.on_destroy();
            0
        }
        WM_GETMINMAXINFO => {
            // 状态指针已安装时也走同一处理（在 WM_NCCREATE 之后的早期分支已覆盖创建阶段）。
            win::enforce_min_track_size(hwnd, lparam);
            0
        }
        WM_SIZE => {
            // 最小化时 lParam 为 0；只处理正常/最大化尺寸变化。
            if wparam != SIZE_MINIMIZED as usize {
                let width = (lparam as usize & 0xFFFF) as i32;
                let height = ((lparam as usize >> 16) & 0xFFFF) as i32;
                state.on_size_changed(width, height);
            }
            0
        }
        WM_DPICHANGED => {
            state.on_dpi_changed(wparam, lparam);
            0
        }
        WM_QUERYENDSESSION => {
            // 注销/关机/重启：不弹关闭选择、不阻止会话结束；不触碰 ui.json auto_remount/close_action。
            1
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                // 会话确实结束：不弹任何对话框、不写 auto_remount 清理/close_action；
                // 尽力停止本实例自有虚拟盘/断开 ledger 映射（best-effort，不要求成功、不据此清理记录）。
                // 记录保留供下次 --minimized-to-tray 的 5C；随后移除托盘并结束消息循环。
                if let Some(service) = state.service.clone() {
                    let _ = service.shutdown();
                }
                state.alive.store(false, Ordering::Release);
                state.tray.remove();
                // SAFETY: 通知本线程消息循环退出；进程终止由系统会话结束流程接管。
                unsafe {
                    PostQuitMessage(0);
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
