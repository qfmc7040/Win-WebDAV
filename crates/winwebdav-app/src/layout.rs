//! 纯布局计算：原生 Win32 界面的 DIP 坐标、DPI 缩放与可缩放窗口的自适应布局。
//!
//! 信息架构：一级导航为「连接 / 已挂载 / 设置」；「关于与许可」位于左下角作为次要入口。
//! 默认客户区为 900×680 DIP，同时也是允许的最小客户区；超出默认尺寸时，
//! 卡片、输入框、列表、许可全文与底部状态栏随窗口宽度/高度伸展。本模块不调用 Win32。

/// 默认客户区逻辑宽度（DIP），也是初次打开的期望宽度。
pub const DEFAULT_CLIENT_WIDTH: i32 = 900;
/// 默认客户区逻辑高度（DIP），也是初次打开的期望高度。
pub const DEFAULT_CLIENT_HEIGHT: i32 = 680;
/// 允许的最小客户区逻辑宽度（DIP）：保证所有标签、输入框与缓存目录按钮完整可读。
pub const MIN_CLIENT_WIDTH: i32 = 900;
/// 允许的最小客户区逻辑高度（DIP）：保证设置页最后一行与关于页返回按钮完整可见。
pub const MIN_CLIENT_HEIGHT: i32 = 680;
/// 下拉列表展开时的总高度（DIP）。
pub const COMBO_DROPDOWN_HEIGHT: i32 = 260;


/// 相对客户区原点的像素矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// 判断两个矩形是否有正面积交集。
    #[cfg(test)]
    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// 将 DIP 按 DPI 缩放为像素，四舍五入。
pub fn scale(dip: i32, dpi: u32) -> i32 {
    let dpi = dpi.max(48) as i64;
    ((dip as i64 * dpi + 48) / 96) as i32
}

/// 全部可见/分页控件的像素矩形（相对主窗口客户区）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub dpi: u32,
    pub client_w: i32,
    pub client_h: i32,
    pub combo_total_h: i32,
    /// 左上角品牌标识（始终可见）。
    pub caption: Rect,
    /// 左侧三个一级导航项（始终可见）。
    pub nav_home: Rect,
    pub nav_mount: Rect,
    pub nav_settings: Rect,
    /// 左下角次要入口「关于与许可」（始终可见，随窗口高度贴底）。
    pub nav_about: Rect,
    /// 当前页标题（始终可见，文本随页切换）。
    pub page_title: Rect,
    /// 挂载页。
    pub group_drives: Rect,
    pub mount_summary: Rect,
    pub list: Rect,
    pub refresh: Rect,
    pub disconnect: Rect,
    pub open_explorer: Rect,
    pub mount_status: Rect,
    /// 连接页（原首页）。
    pub group_settings: Rect,
    pub label_profile: Rect,
    pub profile_combo: Rect,
    pub manage_profiles: Rect,
    pub label_name: Rect,
    pub name_edit: Rect,
    pub label_url: Rect,
    pub url_edit: Rect,
    pub label_drive: Rect,
    pub drive_combo: Rect,
    pub label_username: Rect,
    pub username_edit: Rect,
    pub label_password: Rect,
    pub password_edit: Rect,
    pub remember_check: Rect,
    pub connect: Rect,
    pub save_profile: Rect,
    pub home_status: Rect,
    /// 设置页：按「常规 / 启动与托盘 / 高级」分组。
    pub group_preferences: Rect,
    pub settings_group_general: Rect,
    pub label_language: Rect,
    pub language_combo: Rect,
    pub label_mode: Rect,
    pub mode_combo: Rect,
    pub label_close_section: Rect,
    pub radio_close_ask: Rect,
    pub radio_close_minimize: Rect,
    pub radio_close_exit: Rect,
    pub settings_group_startup: Rect,
    pub autostart_check: Rect,
    pub auto_connect_check: Rect,
    pub silent_start_check: Rect,
    pub settings_group_advanced: Rect,
    pub label_cache_dir: Rect,
    pub cache_dir_edit: Rect,
    /// 路径框右侧、Windows 原生样式的文件夹图标按钮。
    pub cache_folder_btn: Rect,
    pub cache_browse: Rect,
    pub cache_reset: Rect,
    pub settings_status: Rect,
    /// 关于与许可：摘要视图（默认）与完整声明二级视图共用同一张卡片。
    pub about_card: Rect,
    pub about_app_name: Rect,
    pub about_tagline: Rect,
    pub about_repo_link: Rect,
    pub about_author_link: Rect,
    /// 合规必显：WinFsp 完整版权句与官方仓库链接。
    pub license_copyright: Rect,
    pub license_url: Rect,
    pub license_note: Rect,
    pub license_third_party: Rect,
    pub about_license_btn: Rect,
    /// 完整声明二级视图：只读全文与返回按钮（返回按钮贴卡片底部）。
    pub about_detail: Rect,
    pub about_license_back: Rect,
    /// 窗口底部一行全局状态与「查看详情」（贴底、贴右）。
    pub status_edit: Rect,
    pub details_btn: Rect,
}

impl Layout {
    /// 按实际客户区像素尺寸生成自适应布局。
    ///
    /// 小于最小尺寸的输入会被夹到最小客户区（窗口本身另有 WM_GETMINMAXINFO 最小尺寸限制，
    /// 正常使用不会出现小于最小值的客户区）；宽度与高度变化时所有横向可伸展控件同步变化，
    /// 列表、关于页声明全文随窗口高度伸展，底部状态栏与左下角关于入口始终贴底。
    pub fn for_client(dpi: u32, client_w: i32, client_h: i32) -> Self {
        let dpi = dpi.max(48);
        let s = |v: i32| scale(v, dpi);
        let r = |x: i32, y: i32, w: i32, h: i32| Rect::new(s(x), s(y), s(w), s(h));

        let cw = client_w.max(s(MIN_CLIENT_WIDTH));
        let ch = client_h.max(s(MIN_CLIENT_HEIGHT));

        // 通用骨架：左侧导航固定宽；右侧内容区随窗口宽度伸展；卡片贴齐统一右边距。
        let gx = s(200);
        let card_right = cw - s(20);
        let card_w = (card_right - gx).max(s(400));
        let card_top = s(84);
        let card_bottom = ch - s(60);
        let card_h = (card_bottom - card_top).max(s(300));
        let inner_left = gx + s(24);
        let inner_right = card_right - s(24);
        let inner_w = (inner_right - inner_left).max(s(300));
        let label_x = s(224);
        let input_x = s(336);

        // 底部一行全局状态：贴底（在默认 680 高度位于 y=636）与右侧详情按钮对齐卡片右边缘。
        let status_y = ch - s(44);
        let details_w = s(68);
        let details_x = card_right - details_w;
        let status_edit = Rect::new(
            inner_left,
            status_y,
            (details_x - s(8) - inner_left).max(s(160)),
            s(24),
        );
        let details_btn = Rect::new(details_x, status_y, details_w, s(24));

        // ---------- 连接页 ----------
        let group_settings = Rect::new(gx, card_top, card_w, card_h);
        let manage_w = s(132);
        let manage_x = inner_right - manage_w;
        let profile_combo = Rect::new(input_x, s(136), (manage_x - s(8) - input_x).max(s(180)), s(28));
        let name_edit = Rect::new(input_x, s(180), s(360), s(28));
        let url_edit = Rect::new(input_x, s(224), (inner_right - input_x).max(s(200)), s(28));
        let drive_combo = Rect::new(input_x, s(268), s(240), s(28));
        let username_edit = Rect::new(input_x, s(312), s(360), s(28));
        let password_edit = Rect::new(input_x, s(356), s(360), s(28));
        let remember_check = Rect::new(input_x, s(392), (inner_right - input_x).max(s(200)), s(24));
        let connect = Rect::new(input_x, s(432), s(132), s(36));
        let save_profile = Rect::new(input_x + s(144), s(432), s(132), s(36));
        let home_status = Rect::new(inner_left, s(484), inner_w, s(24));

        // ---------- 已挂载页：列表高度与按钮、状态行随窗口高度伸缩 ----------
        let group_drives = Rect::new(gx, card_top, card_w, card_h);
        let mount_summary = Rect::new(inner_left, s(128), inner_w, s(24));
        let mount_status_y = card_bottom - s(48);
        let buttons_y = mount_status_y - s(8) - s(36);
        let list_top = s(156);
        let list_h = (buttons_y - s(16) - list_top).max(s(120));
        let list = Rect::new(inner_left, list_top, inner_w, list_h);
        let refresh = Rect::new(inner_left, buttons_y, s(88), s(36));
        let disconnect = Rect::new(inner_left + s(96), buttons_y, s(132), s(36));
        let open_explorer = Rect::new(inner_left + s(240), buttons_y, s(260), s(36));
        let mount_status = Rect::new(inner_left, mount_status_y, inner_w, s(24));

        // ---------- 设置页 ----------
        let group_preferences = Rect::new(gx, card_top, card_w, card_h);
        let mode_combo = Rect::new(s(368), s(184), (inner_right - s(368)).max(s(200)), s(28));
        let radio_w = (inner_right - s(240)).max(s(300));
        // 缓存数据目录：四个控件从右向左依次排布，路径输入框吃掉剩余宽度；
        // 文件夹图标按钮紧贴路径框右侧，其余按钮与它保持原有间距。
        let cache_reset_w = s(150);
        let cache_reset_x = inner_right - cache_reset_w;
        let cache_browse_w = s(120);
        let cache_browse_x = cache_reset_x - s(8) - cache_browse_w;
        let cache_folder_w = s(32);
        let cache_folder_x = cache_browse_x - s(8) - cache_folder_w;
        let cache_dir_edit = Rect::new(
            input_x,
            s(510),
            (cache_folder_x - s(4) - input_x).max(s(140)),
            s(28),
        );
        let cache_folder_btn = Rect::new(cache_folder_x, s(508), cache_folder_w, s(32));
        let cache_browse = Rect::new(cache_browse_x, s(508), cache_browse_w, s(32));
        let cache_reset = Rect::new(cache_reset_x, s(508), cache_reset_w, s(32));
        let settings_status = Rect::new(inner_left, s(568), inner_w, s(24));

        // ---------- 关于与许可 ----------
        let about_card = Rect::new(gx, card_top, card_w, card_h);
        let about_link_w = inner_w;
        let back_h = s(32);
        let back_y = card_bottom - s(24) - back_h;
        let detail_top = s(120);
        let detail_bottom = back_y - s(8);
        let about_detail = Rect::new(
            inner_left,
            detail_top,
            inner_w,
            (detail_bottom - detail_top).max(s(160)),
        );
        let about_license_back = Rect::new(inner_left, back_y, s(140), back_h);

        Self {
            dpi,
            client_w: cw,
            client_h: ch,
            combo_total_h: s(COMBO_DROPDOWN_HEIGHT),
            caption: r(24, 26, 160, 34),
            nav_home: r(16, 96, 152, 40),
            nav_mount: r(16, 140, 152, 40),
            nav_settings: r(16, 184, 152, 40),
            nav_about: r(16, 0, 152, 32),
            page_title: Rect::new(s(204), s(24), (cw - s(204) - s(24)).max(s(300)), s(42)),

            // 已挂载
            group_drives,
            mount_summary,
            list,
            refresh,
            disconnect,
            open_explorer,
            mount_status,

            // 连接
            group_settings,
            label_profile: r(224, 136, 104, 28),
            profile_combo,
            manage_profiles: Rect::new(manage_x, s(134), manage_w, s(32)),
            label_name: r(224, 180, 104, 28),
            name_edit,
            label_url: r(224, 224, 104, 28),
            url_edit,
            label_drive: r(224, 268, 104, 28),
            drive_combo,
            label_username: r(224, 312, 104, 28),
            username_edit,
            label_password: r(224, 356, 104, 28),
            password_edit,
            remember_check,
            connect,
            save_profile,
            home_status,

            // 设置
            group_preferences,
            settings_group_general: r(224, 108, 300, 24),
            label_language: r(224, 144, 104, 28),
            language_combo: r(336, 144, 260, 28),
            label_mode: r(224, 184, 136, 28),
            mode_combo,
            label_close_section: Rect::new(label_x, s(224), inner_w, s(24)),
            radio_close_ask: Rect::new(s(240), s(250), radio_w, s(24)),
            radio_close_minimize: Rect::new(s(240), s(278), radio_w, s(24)),
            radio_close_exit: Rect::new(s(240), s(306), radio_w, s(24)),
            settings_group_startup: r(224, 344, 300, 24),
            autostart_check: Rect::new(label_x, s(374), inner_w, s(26)),
            auto_connect_check: Rect::new(label_x, s(404), inner_w, s(26)),
            silent_start_check: Rect::new(label_x, s(434), inner_w, s(26)),
            settings_group_advanced: r(224, 476, 300, 24),
            label_cache_dir: r(224, 510, 104, 28),
            cache_dir_edit,
            cache_folder_btn,
            cache_browse,
            cache_reset,
            settings_status,

            // 关于与许可
            about_card,
            about_app_name: Rect::new(inner_left, s(124), (inner_w - s(0)).max(s(200)), s(32)),
            about_tagline: Rect::new(inner_left, s(164), about_link_w, s(24)),
            about_repo_link: Rect::new(inner_left, s(212), about_link_w, s(24)),
            about_author_link: Rect::new(inner_left, s(240), about_link_w, s(24)),
            license_copyright: Rect::new(inner_left, s(284), about_link_w, s(24)),
            license_url: Rect::new(inner_left, s(312), about_link_w, s(24)),
            license_note: Rect::new(inner_left, s(344), about_link_w, s(32)),
            license_third_party: Rect::new(inner_left, s(380), about_link_w, s(32)),
            about_license_btn: Rect::new(inner_left, s(432), s(280), s(36)),
            about_detail,
            about_license_back,

            // 底部一行全局状态
            status_edit,
            details_btn,
        }
        .with_nav_about(ch)
    }

    /// 左下角「关于与许可」贴窗口底部（与右下角全局状态栏同一基线区域）。
    fn with_nav_about(mut self, ch: i32) -> Self {
        self.nav_about.y = ch - scale(60, self.dpi);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DPIS: [u32; 5] = [96, 120, 144, 168, 192];
    const SIZES: [(i32, i32); 5] = [
        (MIN_CLIENT_WIDTH, MIN_CLIENT_HEIGHT),
        (DEFAULT_CLIENT_WIDTH, DEFAULT_CLIENT_HEIGHT),
        (1100, 820),
        (1280, 900),
        (1600, 1000),
    ];

    #[test]
    fn scale_rounds_to_nearest_pixel() {
        assert_eq!(scale(1, 96), 1);
        assert_eq!(scale(1, 120), 1);
        assert_eq!(scale(100, 120), 125);
        assert_eq!(scale(100, 144), 150);
        assert_eq!(scale(100, 192), 200);
    }

    #[test]
    fn default_client_is_minimum_and_smaller_inputs_are_clamped() {
        assert_eq!((DEFAULT_CLIENT_WIDTH, DEFAULT_CLIENT_HEIGHT), (900, 680));
        assert_eq!(
            (DEFAULT_CLIENT_WIDTH, DEFAULT_CLIENT_HEIGHT),
            (MIN_CLIENT_WIDTH, MIN_CLIENT_HEIGHT)
        );
        for dpi in DPIS {
            let tiny = Layout::for_client(dpi, 10, 10);
            assert_eq!(tiny.client_w, scale(MIN_CLIENT_WIDTH, dpi));
            assert_eq!(tiny.client_h, scale(MIN_CLIENT_HEIGHT, dpi));
            let big = Layout::for_client(
                dpi,
                scale(DEFAULT_CLIENT_WIDTH + 300, dpi),
                scale(DEFAULT_CLIENT_HEIGHT + 200, dpi),
            );
            assert_eq!(big.client_w, scale(DEFAULT_CLIENT_WIDTH + 300, dpi));
            assert_eq!(big.client_h, scale(DEFAULT_CLIENT_HEIGHT + 200, dpi));
        }
    }

    fn page_sets(l: &Layout) -> Vec<(&'static str, Vec<(&'static str, Rect)>)> {
        vec![
            (
                "home",
                vec![
                    ("nav_home", l.nav_home),
                    ("nav_mount", l.nav_mount),
                    ("nav_settings", l.nav_settings),
                    ("nav_about", l.nav_about),
                    ("caption", l.caption),
                    ("page_title", l.page_title),
                    ("label_profile", l.label_profile),
                    ("profile_combo", l.profile_combo),
                    ("manage_profiles", l.manage_profiles),
                    ("label_name", l.label_name),
                    ("name_edit", l.name_edit),
                    ("label_url", l.label_url),
                    ("url_edit", l.url_edit),
                    ("label_drive", l.label_drive),
                    ("drive_combo", l.drive_combo),
                    ("label_username", l.label_username),
                    ("username_edit", l.username_edit),
                    ("label_password", l.label_password),
                    ("password_edit", l.password_edit),
                    ("remember_check", l.remember_check),
                    ("connect", l.connect),
                    ("save_profile", l.save_profile),
                    ("home_status", l.home_status),
                    ("status_edit", l.status_edit),
                    ("details_btn", l.details_btn),
                ],
            ),
            (
                "mount",
                vec![
                    ("nav_home", l.nav_home),
                    ("nav_mount", l.nav_mount),
                    ("nav_settings", l.nav_settings),
                    ("nav_about", l.nav_about),
                    ("caption", l.caption),
                    ("page_title", l.page_title),
                    ("mount_summary", l.mount_summary),
                    ("list", l.list),
                    ("refresh", l.refresh),
                    ("disconnect", l.disconnect),
                    ("open_explorer", l.open_explorer),
                    ("mount_status", l.mount_status),
                    ("status_edit", l.status_edit),
                    ("details_btn", l.details_btn),
                ],
            ),
            (
                "settings",
                vec![
                    ("nav_home", l.nav_home),
                    ("nav_mount", l.nav_mount),
                    ("nav_settings", l.nav_settings),
                    ("nav_about", l.nav_about),
                    ("caption", l.caption),
                    ("page_title", l.page_title),
                    ("settings_group_general", l.settings_group_general),
                    ("label_language", l.label_language),
                    ("language_combo", l.language_combo),
                    ("label_mode", l.label_mode),
                    ("mode_combo", l.mode_combo),
                    ("label_close_section", l.label_close_section),
                    ("radio_close_ask", l.radio_close_ask),
                    ("radio_close_minimize", l.radio_close_minimize),
                    ("radio_close_exit", l.radio_close_exit),
                    ("settings_group_startup", l.settings_group_startup),
                    ("autostart_check", l.autostart_check),
                    ("auto_connect_check", l.auto_connect_check),
                    ("silent_start_check", l.silent_start_check),
                    ("settings_group_advanced", l.settings_group_advanced),
                    ("label_cache_dir", l.label_cache_dir),
                    ("cache_dir_edit", l.cache_dir_edit),
                    ("cache_folder_btn", l.cache_folder_btn),
                    ("cache_browse", l.cache_browse),
                    ("cache_reset", l.cache_reset),
                    ("settings_status", l.settings_status),
                    ("status_edit", l.status_edit),
                    ("details_btn", l.details_btn),
                ],
            ),
            (
                "about_summary",
                vec![
                    ("nav_home", l.nav_home),
                    ("nav_mount", l.nav_mount),
                    ("nav_settings", l.nav_settings),
                    ("nav_about", l.nav_about),
                    ("caption", l.caption),
                    ("page_title", l.page_title),
                    ("about_app_name", l.about_app_name),
                    ("about_tagline", l.about_tagline),
                    ("about_repo_link", l.about_repo_link),
                    ("about_author_link", l.about_author_link),
                    ("license_copyright", l.license_copyright),
                    ("license_url", l.license_url),
                    ("license_note", l.license_note),
                    ("license_third_party", l.license_third_party),
                    ("about_license_btn", l.about_license_btn),
                    ("status_edit", l.status_edit),
                    ("details_btn", l.details_btn),
                ],
            ),
            (
                "about_license",
                vec![
                    ("nav_home", l.nav_home),
                    ("nav_mount", l.nav_mount),
                    ("nav_settings", l.nav_settings),
                    ("nav_about", l.nav_about),
                    ("caption", l.caption),
                    ("page_title", l.page_title),
                    ("about_detail", l.about_detail),
                    ("about_license_back", l.about_license_back),
                    ("status_edit", l.status_edit),
                    ("details_btn", l.details_btn),
                ],
            ),
        ]
    }

    fn all_layouts() -> Vec<(String, Layout)> {
        let mut out = Vec::new();
        for dpi in DPIS {
            for (w, h) in SIZES {
                out.push((
                    format!("dpi={dpi} {w}x{h}"),
                    Layout::for_client(dpi, scale(w, dpi), scale(h, dpi)),
                ));
            }
            out.push((
                format!("dpi={dpi} default_new"),
                Layout::for_client(
                    dpi,
                    scale(DEFAULT_CLIENT_WIDTH, dpi),
                    scale(DEFAULT_CLIENT_HEIGHT, dpi),
                ),
            ));
        }
        out
    }

    #[test]
    fn page_controls_do_not_overlap_and_stay_inside_client_at_all_sizes() {
        for (label, l) in all_layouts() {
            for (page, controls) in page_sets(&l) {
                for (name, r) in &controls {
                    assert!(r.w > 0 && r.h > 0, "{label} {page} {name} empty");
                    assert!(
                        r.x >= 0 && r.y >= 0 && r.x + r.w <= l.client_w && r.y + r.h <= l.client_h,
                        "{label} {page} {name} {r:?} outside {}x{}",
                        l.client_w,
                        l.client_h
                    );
                }
                for (i, (a, ra)) in controls.iter().enumerate() {
                    for (b, rb) in controls.iter().skip(i + 1) {
                        assert!(!ra.intersects(rb), "{label} {page}: {a} overlaps {b}");
                    }
                }
                if page != "home" {
                    assert!(
                        !controls.iter().any(|(name, _)| *name == "connect"),
                        "{page} must not expose connect"
                    );
                }
            }
        }
    }

    #[test]
    fn cards_enclose_children_and_fill_available_height_at_all_sizes() {
        for (label, l) in all_layouts() {
            let check_child = |name: &str, r: Rect, g: Rect| {
                assert!(
                    r.x >= g.x && r.y >= g.y && r.x + r.w <= g.x + g.w && r.y + r.h <= g.y + g.h,
                    "{label} {name} escapes card"
                );
            };
            for g in [l.group_settings, l.group_drives, l.group_preferences, l.about_card] {
                assert_eq!(g.x, scale(200, l.dpi), "{label} card x");
                assert_eq!(g.y, scale(84, l.dpi), "{label} card y");
                assert_eq!(g.x + g.w, l.client_w - scale(20, l.dpi), "{label} card right");
                assert_eq!(g.y + g.h, l.client_h - scale(60, l.dpi), "{label} card bottom");
            }
            for (name, r) in [
                ("label_profile", l.label_profile),
                ("profile", l.profile_combo),
                ("manage_profiles", l.manage_profiles),
                ("name", l.name_edit),
                ("url", l.url_edit),
                ("drive", l.drive_combo),
                ("user", l.username_edit),
                ("pass", l.password_edit),
                ("remember", l.remember_check),
                ("connect", l.connect),
                ("save", l.save_profile),
                ("home_status", l.home_status),
            ] {
                check_child(name, r, l.group_settings);
            }
            for (name, r) in [
                ("mount_summary", l.mount_summary),
                ("list", l.list),
                ("refresh", l.refresh),
                ("disconnect", l.disconnect),
                ("open_explorer", l.open_explorer),
                ("mount_status", l.mount_status),
            ] {
                check_child(name, r, l.group_drives);
            }
            for (name, r) in [
                ("settings_group_general", l.settings_group_general),
                ("language", l.language_combo),
                ("mode", l.mode_combo),
                ("ask", l.radio_close_ask),
                ("min", l.radio_close_minimize),
                ("exit", l.radio_close_exit),
                ("settings_group_startup", l.settings_group_startup),
                ("autostart", l.autostart_check),
                ("auto_connect", l.auto_connect_check),
                ("silent_start", l.silent_start_check),
                ("settings_group_advanced", l.settings_group_advanced),
                ("cache_dir_edit", l.cache_dir_edit),
                ("cache_folder_btn", l.cache_folder_btn),
                ("cache_browse", l.cache_browse),
                ("cache_reset", l.cache_reset),
                ("settings_status", l.settings_status),
            ] {
                check_child(name, r, l.group_preferences);
            }
            for (name, r) in [
                ("about_app_name", l.about_app_name),
                ("about_tagline", l.about_tagline),
                ("about_repo_link", l.about_repo_link),
                ("about_author_link", l.about_author_link),
                ("license_copyright", l.license_copyright),
                ("license_url", l.license_url),
                ("license_note", l.license_note),
                ("license_third_party", l.license_third_party),
                ("about_license_btn", l.about_license_btn),
                ("about_detail", l.about_detail),
                ("about_license_back", l.about_license_back),
            ] {
                check_child(name, r, l.about_card);
            }
            // 页面内联状态在操作按钮下方；全局状态为单行、贴底并位于卡片之外。
            assert!(l.home_status.y > l.connect.y + l.connect.h);
            assert!(l.mount_status.y > l.refresh.y + l.refresh.h);
            assert!(l.settings_status.y > l.cache_browse.y + l.cache_browse.h);
            // 软件数据目录行：路径框 -> 文件夹图标按钮 -> 更改目录 -> 恢复默认，自左向右依次相邻。
            assert!(
                l.cache_dir_edit.x + l.cache_dir_edit.w <= l.cache_folder_btn.x
                    && l.cache_folder_btn.x + l.cache_folder_btn.w <= l.cache_browse.x
                    && l.cache_browse.x + l.cache_browse.w <= l.cache_reset.x,
                "{label} cache row controls out of order"
            );
            assert_eq!(
                l.cache_folder_btn.w, l.cache_folder_btn.h,
                "{label} folder button must be square"
            );
            assert!(l.status_edit.h <= scale(28, l.dpi));
            assert_eq!(l.status_edit.y, l.client_h - scale(44, l.dpi));
            assert_eq!(l.nav_about.y + l.nav_about.h, l.client_h - scale(28, l.dpi));
            assert!(l.status_edit.y >= l.home_status.y + l.home_status.h);
            assert!(l.status_edit.y >= l.about_card.y + l.about_card.h);
            assert!(l.status_edit.y >= l.group_preferences.y + l.group_preferences.h);
            assert!(!l.status_edit.intersects(&l.details_btn));
        }
    }

    #[test]
    fn content_grows_with_window_dimensions() {
        for dpi in DPIS {
            let min = Layout::for_client(
                dpi,
                scale(MIN_CLIENT_WIDTH, dpi),
                scale(MIN_CLIENT_HEIGHT, dpi),
            );
            let big = Layout::for_client(
                dpi,
                scale(1400, dpi),
                scale(960, dpi),
            );
            // 宽度增大：输入框、列表、状态栏与详情按钮同步伸展。
            assert!(big.url_edit.w > min.url_edit.w);
            assert!(big.profile_combo.w >= min.profile_combo.w);
            assert!(big.list.w > min.list.w);
            assert!(big.mount_summary.w > min.mount_summary.w);
            assert!(big.status_edit.w > min.status_edit.w);
            assert!(big.details_btn.x > min.details_btn.x);
            assert!(big.cache_dir_edit.w > min.cache_dir_edit.w);
            assert!(big.mode_combo.w > min.mode_combo.w);
            assert!(big.about_detail.w > min.about_detail.w);
            // 高度增大：列表与关于页声明区域伸展，按钮/状态栏随卡片底部下移。
            assert!(big.list.h > min.list.h);
            assert!(big.about_detail.h > min.about_detail.h);
            assert!(big.open_explorer.y > min.open_explorer.y);
            assert!(big.mount_status.y > min.mount_status.y);
            assert!(big.about_license_back.y > min.about_license_back.y);
            assert!(big.status_edit.y > min.status_edit.y);
            // 最小尺寸下仍保留可用宽度。
            assert!(min.cache_dir_edit.w >= scale(140, dpi));
            assert!(min.url_edit.w >= scale(200, dpi));
            assert!(min.list.h >= scale(120, dpi));
            assert!(min.about_detail.h >= scale(160, dpi));
        }
    }
}
