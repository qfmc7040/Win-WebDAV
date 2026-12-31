//! 应用内部模型：控件 ID、状态级别、表单与密码来源的纯决策函数。

use winwebdav_core::{normalize_url, ConnectionProfile, DriveLetter, DrivePreference};

use crate::util::trim_ascii_ws;

/// 子线程通知 UI 线程“结果队列已有数据”的自定义消息。
pub const WM_APP_JOB_READY: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
/// Shell_NotifyIconW 回调消息：wParam 为图标 ID，lParam 为鼠标/上下文事件。
pub const WM_APP_TRAY: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;
/// 第二实例投递给主实例的激活请求：显示、恢复并前置已有主窗口，不创建新进程/窗口。
pub const WM_APP_ACTIVATE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 3;

/// 主窗口注册类名；单实例仲裁按此查找现有进程的顶层窗口。
pub const MAIN_WINDOW_CLASS: &str = "WinWebDAV.MainWindow";

// 托盘菜单命令 ID（经 TrackPopupMenu(TPM_RETURNCMD) 返回，不走 WM_COMMAND）。
pub const IDM_TRAY_SHOW: u32 = 2001;
pub const IDM_TRAY_RESTORE_ASK: u32 = 2002;
pub const IDM_TRAY_EXIT: u32 = 2003;
/// 右键菜单：切换开机自启（与设置页复选框共用同一注册表逻辑）。
pub const IDM_TRAY_AUTOSTART: u32 = 2004;
/// 右键菜单语言子菜单的命令 ID 起点：第 index 个已注册语言使用 BASE + index。
pub const IDM_TRAY_LANGUAGE_BASE: u32 = 2100;
/// 首页“管理配置…”弹出菜单命令 ID（TrackPopupMenu + TPM_RETURNCMD 返回，不走 WM_COMMAND）。
pub const IDM_PROFILE_NEW: u32 = 2201;
pub const IDM_PROFILE_DELETE: u32 = 2202;

/// 把托盘语言子菜单返回的命令 ID 解析为当前内嵌注册表中的语言索引。
/// 非语言范围或超出已注册语言数量的命令返回 None；新增语言后自动扩展有效范围。
pub fn tray_language_index(command: u32) -> Option<usize> {
    let index = command.checked_sub(IDM_TRAY_LANGUAGE_BASE)? as usize;
    (index < crate::i18n::locale_count()).then_some(index)
}

// 控件 ID：全部大于 1000，避免与 IDOK(1)/IDCANCEL(2) 冲突。
pub const IDC_DRIVE_LIST: u16 = 1001;
pub const IDC_REFRESH: u16 = 1002;
pub const IDC_DISCONNECT: u16 = 1003;
pub const IDC_OPEN_EXPLORER: u16 = 1004;
pub const IDC_PROFILE_COMBO: u16 = 1005;
#[allow(dead_code)]
pub const IDC_NEW_PROFILE: u16 = 1006;
#[allow(dead_code)]
pub const IDC_DELETE_PROFILE: u16 = 1007;
pub const IDC_NAME_EDIT: u16 = 1008;
pub const IDC_URL_EDIT: u16 = 1009;
pub const IDC_DRIVE_COMBO: u16 = 1010;
pub const IDC_USERNAME_EDIT: u16 = 1011;
pub const IDC_PASSWORD_EDIT: u16 = 1012;
pub const IDC_REMEMBER_CHECK: u16 = 1013;
pub const IDC_CONNECT: u16 = 1014;
pub const IDC_SAVE_PROFILE: u16 = 1015;
pub const IDC_STATUS_EDIT: u16 = 1016;
pub const IDC_AUTOSTART_CHECK: u16 = 1017;
/// v2 挂载方式下拉框（应用内 WinFsp / WebClient 兼容模式）。
pub const IDC_MODE_COMBO: u16 = 1018;

pub const IDC_CAPTION: u16 = 1101;
pub const IDC_GROUP_DRIVES: u16 = 1102;
pub const IDC_GROUP_SETTINGS: u16 = 1103;
#[allow(dead_code)]
pub const IDC_HINT_DRIVE: u16 = 1104;
pub const IDC_LABEL_PROFILE: u16 = 1105;
pub const IDC_LABEL_NAME: u16 = 1106;
#[allow(dead_code)]
pub const IDC_HINT_NAME: u16 = 1107;
pub const IDC_LABEL_URL: u16 = 1108;
#[allow(dead_code)]
pub const IDC_HINT_URL: u16 = 1109;
pub const IDC_LABEL_DRIVE: u16 = 1110;
#[allow(dead_code)]
pub const IDC_HINT_DRIVE_MODE: u16 = 1111;
pub const IDC_LABEL_USERNAME: u16 = 1112;
pub const IDC_LABEL_PASSWORD: u16 = 1113;
#[allow(dead_code)]
pub const IDC_HINT_CONNECT: u16 = 1114;
#[allow(dead_code)]
pub const IDC_LABEL_STATUS: u16 = 1115;
pub const IDC_LABEL_MODE: u16 = 1116;
/// 主窗口常显许可栏：WinFsp 完整版权句（只读静态文本）。
pub const IDC_LICENSE_COPYRIGHT: u16 = 1117;
/// 主窗口常显许可栏：WinFsp 官方项目 URL（只读静态文本，SS_NOTIFY 可点击打开固定 HTTPS 地址）。
pub const IDC_LICENSE_URL: u16 = 1118;
/// 主窗口常显许可栏：WinWebDAV 自身源码 MIT、发行二进制还包含 LGPL-3.0-only 组件（只读静态文本）。
pub const IDC_LICENSE_NOTE: u16 = 1119;
/// 主窗口常显许可栏：WinFsp 是独立第三方组件，完整许可证与第三方声明见安装目录（只读静态文本）。
pub const IDC_LICENSE_THIRD_PARTY: u16 = 1120;

// v3 四页界面新增控件 ID：全部 >1120，避开既有 1001..1120。
/// 左侧导航按钮（始终可见）。
pub const IDC_NAV_HOME: u16 = 1201;
pub const IDC_NAV_MOUNT: u16 = 1202;
pub const IDC_NAV_SETTINGS: u16 = 1203;
pub const IDC_NAV_ABOUT: u16 = 1204;
/// 当前页标题/副标题（文本随页切换）。
pub const IDC_PAGE_TITLE: u16 = 1210;
#[allow(dead_code)]
pub const IDC_PAGE_SUBTITLE: u16 = 1211;
/// 挂载页已挂盘计数摘要。
pub const IDC_MOUNT_SUMMARY: u16 = 1212;
/// 设置页关闭行为标签与三原生单选。
pub const IDC_LABEL_CLOSE_SECTION: u16 = 1213;
pub const IDC_RADIO_CLOSE_ASK: u16 = 1214;
pub const IDC_RADIO_CLOSE_MINIMIZE: u16 = 1215;
pub const IDC_RADIO_CLOSE_EXIT: u16 = 1216;
#[allow(dead_code)]
pub const IDC_HINT_PREFERENCES: u16 = 1217;
/// 关于页固定 HTTPS 链接（蓝色 SS_NOTIFY，仅实际点击才打开）。
pub const IDC_ABOUT_REPO_LINK: u16 = 1220;
pub const IDC_ABOUT_AUTHOR_LINK: u16 = 1221;
#[allow(dead_code)]
pub const IDC_ABOUT_WINFSP_RS_LINK: u16 = 1222;
/// 关于页只读滚动声明全文（结构化摘要 + 内嵌 THIRD-PARTY-NOTICES）。
pub const IDC_ABOUT_DETAIL: u16 = 1223;
/// 设置页偏好分组框（纯视觉，不参与交互）。
pub const IDC_GROUP_PREFERENCES: u16 = 1224;
/// 设置页界面语言标签与下拉框。
pub const IDC_LABEL_LANGUAGE: u16 = 1225;
pub const IDC_LANGUAGE_COMBO: u16 = 1226;
/// 设置页：启动后自动连接开关。
pub const IDC_AUTO_CONNECT_CHECK: u16 = 1230;
/// 设置页：静默启动开关（开机或手动启动直接常驻托盘）。
pub const IDC_SILENT_START_CHECK: u16 = 1237;
/// 设置页：软件数据目录标签、只读路径、文件夹图标按钮、选择与恢复默认按钮、说明。
pub const IDC_LABEL_CACHE_DIR: u16 = 1231;
pub const IDC_CACHE_DIR_EDIT: u16 = 1232;
pub const IDC_CACHE_BROWSE: u16 = 1233;
pub const IDC_CACHE_RESET: u16 = 1234;
/// 设置页：紧邻路径框右侧的 Windows 原生文件夹图标按钮（打开资源管理器风格目录选择器）。
pub const IDC_CACHE_FOLDER_BTN: u16 = 1250;
#[allow(dead_code)]
pub const IDC_HINT_CACHE: u16 = 1235;
/// 关于页：霜蓝瓷白圆角自绘卡片（纯视觉）。
pub const IDC_ABOUT_CARD: u16 = 1236;
/// 首页：管理配置入口（弹出新建/删除菜单）。
pub const IDC_MANAGE_PROFILES: u16 = 1238;
/// 关于页：打开完整开源许可与第三方声明二级视图。
pub const IDC_ABOUT_LICENSE_BTN: u16 = 1239;
/// 许可二级视图：返回关于摘要。
pub const IDC_ABOUT_LICENSE_BACK: u16 = 1240;
/// 页面内联状态行（首页/挂载/设置）。
pub const IDC_HOME_STATUS: u16 = 1241;
pub const IDC_MOUNT_STATUS: u16 = 1242;
pub const IDC_SETTINGS_STATUS: u16 = 1243;
/// 底部全局状态栏的“查看详情”按钮。
pub const IDC_DETAILS_BTN: u16 = 1244;
/// 设置页分组小标题（纯视觉静态文本）。
pub const IDC_SETTINGS_GROUP_GENERAL: u16 = 1245;
pub const IDC_SETTINGS_GROUP_STARTUP: u16 = 1246;
pub const IDC_SETTINGS_GROUP_ADVANCED: u16 = 1247;
/// 关于页摘要：应用名与版本、定位语。
pub const IDC_ABOUT_APP_NAME: u16 = 1248;
pub const IDC_ABOUT_TAGLINE: u16 = 1249;

/// 主窗口四个页面；默认连接页，顺序固定：连接 → 已挂载 → 设置 → 关于与许可。
/// 前三个是一级导航；关于与许可为左下角次要入口，仍使用独立页面。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Home,
    Mount,
    Settings,
    About,
}

impl Page {
    /// 固定页面顺序（前三个为一级导航，About 为次要入口）。
    pub const ALL: [Page; 4] = [Page::Home, Page::Mount, Page::Settings, Page::About];

    /// 导航按钮 ID（同时用于高亮当前页）。
    #[allow(dead_code)]
    pub fn nav_id(self) -> u16 {
        match self {
            Self::Home => IDC_NAV_HOME,
            Self::Mount => IDC_NAV_MOUNT,
            Self::Settings => IDC_NAV_SETTINGS,
            Self::About => IDC_NAV_ABOUT,
        }
    }

    /// 导航按钮短标签。
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            Self::Home => "nav.home",
            Self::Mount => "nav.mount",
            Self::Settings => "nav.settings",
            Self::About => "nav.about",
        })
    }

    /// 页面标题。
    pub fn title(self) -> &'static str {
        crate::i18n::t(match self {
            Self::Home => "page.home.title",
            Self::Mount => "page.mount.title",
            Self::Settings => "page.settings.title",
            Self::About => "page.about.title",
        })
    }


    /// 从导航按钮 ID 解析目标页。
    pub fn from_nav_id(id: u16) -> Option<Self> {
        match id {
            IDC_NAV_HOME => Some(Self::Home),
            IDC_NAV_MOUNT => Some(Self::Mount),
            IDC_NAV_SETTINGS => Some(Self::Settings),
            IDC_NAV_ABOUT => Some(Self::About),
            _ => None,
        }
    }
}

/// 状态区语义级别；仅影响文字颜色，不改变内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    Normal,
    Info,
    Success,
    Warning,
    Error,
}

/// 可直接显示在状态区的消息与级别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusUpdate {
    pub level: StatusLevel,
    pub text: String,
}

impl StatusUpdate {
    pub fn new(level: StatusLevel, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
        }
    }
}

/// 连接前对 URL 的轻量判断结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpRisk {
    /// 不是合法的明文 HTTP 地址（包括规范化失败、HTTPS、其他协议等）。不弹确认，由 core 最终裁定。
    NoPrompt,
    /// 规范化后协议为 http，必须先取得用户显式确认。
    NeedsConfirm,
}

/// 判断是否需要弹出明文 HTTP 风险确认。仅使用 core 的公共纯函数 normalize_url。
pub fn http_risk(raw_url: &str) -> HttpRisk {
    match normalize_url(raw_url) {
        Ok(normalized) if is_plain_http(&normalized) => HttpRisk::NeedsConfirm,
        _ => HttpRisk::NoPrompt,
    }
}

fn is_plain_http(normalized_url: &str) -> bool {
    normalized_url
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
}

/// 密码框留空时，是否可使用所选配置的已保存密码。
///
/// 条件（ADR §10.2.4）：密码框为空、存在所选配置且 has_saved_password=true、
/// 表单 URL 规范化后与配置一致、用户名去首尾 ASCII 空白后与配置一致。
/// 只是体验优化：最终是否接受 Saved 仍由 core 校验。
pub fn should_use_saved_password(
    selected: Option<&ConnectionProfile>,
    password_box_nonempty: bool,
    raw_url: &str,
    raw_username: &str,
) -> bool {
    if password_box_nonempty {
        return false;
    }
    let Some(profile) = selected else {
        return false;
    };
    if !profile.has_saved_password {
        return false;
    }
    match normalize_url(raw_url) {
        Ok(normalized) => {
            normalized == profile.url && trim_ascii_ws(raw_username) == profile.username
        }
        Err(_) => false,
    }
}

/// 盘符下拉框中的自动选项索引。
pub const DRIVE_COMBO_AUTO_INDEX: isize = 0;

/// 由盘符偏好得到下拉框索引：0=自动，1..=23 对应 D..=Z。
pub fn drive_combo_index(preference: DrivePreference) -> isize {
    match preference {
        DrivePreference::Auto => DRIVE_COMBO_AUTO_INDEX,
        DrivePreference::Fixed(letter) => (letter.as_char() as isize - 'D' as isize) + 1,
    }
}

/// 由下拉框索引得到盘符偏好；非法索引按自动处理（下拉框只包含合法项）。
pub fn drive_preference_from_index(index: isize) -> DrivePreference {
    if !(1..=23).contains(&index) {
        return DrivePreference::Auto;
    }
    let letter = (b'D' + (index - 1) as u8) as char;
    DriveLetter::parse(&letter.to_string())
        .map(DrivePreference::Fixed)
        .unwrap_or(DrivePreference::Auto)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(has_saved: bool) -> ConnectionProfile {
        ConnectionProfile {
            id: "p_0123456789abcdef".to_owned(),
            name: "测试".to_owned(),
            url: "https://dav.example.com/webdav".to_owned(),
            drive: DrivePreference::Auto,
            username: "alice".to_owned(),
            has_saved_password: has_saved,
        }
    }

    #[test]
    fn http_risk_only_prompts_for_normalized_http() {
        assert_eq!(
            http_risk("http://dav.example.com/webdav"),
            HttpRisk::NeedsConfirm
        );
        assert_eq!(
            http_risk("  HTTP://DAV.EXAMPLE.COM:80/dav "),
            HttpRisk::NeedsConfirm
        );
        assert_eq!(
            http_risk("https://dav.example.com/webdav"),
            HttpRisk::NoPrompt
        );
        assert_eq!(http_risk("dav.example.com/webdav"), HttpRisk::NoPrompt);
        assert_eq!(
            http_risk("ftp://dav.example.com/webdav"),
            HttpRisk::NoPrompt
        );
        assert_eq!(http_risk("http://"), HttpRisk::NoPrompt);
        assert_eq!(http_risk(""), HttpRisk::NoPrompt);
        assert_eq!(http_risk("https://例子.测试/"), HttpRisk::NoPrompt);
    }

    #[test]
    fn saved_password_requires_matching_identity_and_saved_flag() {
        let p = profile(true);
        assert!(should_use_saved_password(
            Some(&p),
            false,
            "https://dav.example.com/webdav",
            "alice"
        ));
        assert!(should_use_saved_password(
            Some(&p),
            false,
            " https://DAV.example.com:443/webdav ",
            " \talice\x0c "
        ));
        // 密码框非空时永远不使用 Saved。
        assert!(!should_use_saved_password(
            Some(&p),
            true,
            "https://dav.example.com/webdav",
            "alice"
        ));
        // 未选配置、未保存密码、URL/用户名不匹配时都不使用 Saved。
        assert!(!should_use_saved_password(
            None,
            false,
            "https://dav.example.com/webdav",
            "alice"
        ));
        assert!(!should_use_saved_password(
            Some(&profile(false)),
            false,
            "https://dav.example.com/webdav",
            "alice"
        ));
        assert!(!should_use_saved_password(
            Some(&p),
            false,
            "https://dav.example.com/other",
            "alice"
        ));
        assert!(!should_use_saved_password(
            Some(&p),
            false,
            "https://dav.example.com/webdav",
            "bob"
        ));
        assert!(!should_use_saved_password(
            Some(&p),
            false,
            "::bad::",
            "alice"
        ));
    }

    #[test]
    fn drive_combo_maps_between_auto_fixed_and_indices() {
        assert_eq!(drive_preference_from_index(0), DrivePreference::Auto);
        assert_eq!(drive_preference_from_index(-1), DrivePreference::Auto);
        assert_eq!(drive_preference_from_index(24), DrivePreference::Auto);
        for index in 1..=23isize {
            let pref = drive_preference_from_index(index);
            let DrivePreference::Fixed(letter) = pref else {
                panic!("索引 {index} 应映射到固定盘符");
            };
            let expected = (b'D' + (index - 1) as u8) as char;
            assert_eq!(letter.as_char(), expected);
            assert_eq!(drive_combo_index(pref), index);
        }
        assert_eq!(drive_combo_index(DrivePreference::Auto), 0);
    }

    #[test]
    fn tray_language_commands_map_only_to_registered_locales() {
        let count = crate::i18n::locale_count();
        assert!(count >= 2);
        for index in 0..count {
            assert_eq!(
                tray_language_index(IDM_TRAY_LANGUAGE_BASE + index as u32),
                Some(index)
            );
        }
        assert_eq!(
            tray_language_index(IDM_TRAY_LANGUAGE_BASE + count as u32),
            None
        );
        assert_eq!(tray_language_index(IDM_TRAY_LANGUAGE_BASE - 1), None);
        assert_eq!(tray_language_index(IDM_TRAY_AUTOSTART), None);
        assert_eq!(tray_language_index(0), None);
        assert_eq!(tray_language_index(u32::MAX), None);
        assert_eq!(IDM_TRAY_LANGUAGE_BASE, 2100);
    }
}
