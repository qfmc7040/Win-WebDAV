//! 纯布局计算：四页原生 Win32 界面（首页 → 挂载 → 设置 → 关于）的 DIP 坐标，运行时按 DPI 缩放。
//!
//! 本模块不调用 Win32；分页可见性由 AppState 控制，隐藏页的控件不参与命中与 Tab 遍历。

/// 客户区逻辑宽度（DIP）。
pub const CLIENT_WIDTH: i32 = 1000;
/// 客户区逻辑高度（DIP）。
pub const CLIENT_HEIGHT: i32 = 760;
/// 下拉列表展开时的总高度（DIP）。
pub const COMBO_DROPDOWN_HEIGHT: i32 = 260;
/// 全局状态区高度（DIP）。
pub const STATUS_HEIGHT: i32 = 80;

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
    /// 左侧四项导航（始终可见）。
    pub nav_home: Rect,
    pub nav_mount: Rect,
    pub nav_settings: Rect,
    pub nav_about: Rect,
    /// 当前页标题/副标题（始终可见，文本随页切换）。
    pub page_title: Rect,
    pub page_subtitle: Rect,
    /// 挂载页。
    pub group_drives: Rect,
    pub mount_summary: Rect,
    pub list: Rect,
    pub refresh: Rect,
    pub disconnect: Rect,
    pub open_explorer: Rect,
    pub hint_drive: Rect,
    /// 首页连接卡片。
    pub group_settings: Rect,
    pub label_profile: Rect,
    pub profile_combo: Rect,
    pub new_profile: Rect,
    pub delete_profile: Rect,
    pub label_name: Rect,
    pub name_edit: Rect,
    pub hint_name: Rect,
    pub label_url: Rect,
    pub url_edit: Rect,
    pub hint_url: Rect,
    pub label_drive: Rect,
    pub drive_combo: Rect,
    pub hint_drive_mode: Rect,
    pub label_username: Rect,
    pub username_edit: Rect,
    pub label_password: Rect,
    pub password_edit: Rect,
    pub remember_check: Rect,
    pub connect: Rect,
    pub save_profile: Rect,
    pub hint_connect: Rect,
    /// 设置页。
    pub group_preferences: Rect,
    pub label_language: Rect,
    pub language_combo: Rect,
    pub label_mode: Rect,
    pub mode_combo: Rect,
    pub autostart_check: Rect,
    pub auto_connect_check: Rect,
    /// 静默启动开关：开机或手动启动直接常驻托盘，不弹出主窗口。
    pub silent_start_check: Rect,
    pub label_cache_dir: Rect,
    pub cache_dir_edit: Rect,
    pub cache_browse: Rect,
    pub cache_reset: Rect,
    pub hint_cache: Rect,
    pub label_close_section: Rect,
    pub radio_close_ask: Rect,
    pub radio_close_minimize: Rect,
    pub radio_close_exit: Rect,
    pub hint_preferences: Rect,
    /// 关于页霜蓝瓷白卡片（纯视觉，自绘）。
    pub about_card: Rect,
    /// 关于页（许可/链接只在此页可见）。
    pub license_copyright: Rect,
    pub license_url: Rect,
    pub license_note: Rect,
    pub license_third_party: Rect,
    pub about_repo_link: Rect,
    pub about_author_link: Rect,
    pub about_rs_link: Rect,
    pub about_detail: Rect,
    /// 跨页底部全局状态条（始终可见，不随切页清空）。
    pub label_status: Rect,
    pub status_edit: Rect,
}

impl Layout {
    /// 按给定 DPI 生成全部控件矩形。
    pub fn new(dpi: u32) -> Self {
        let dpi = dpi.max(48);
        let s = |v: i32| scale(v, dpi);
        let r = |x: i32, y: i32, w: i32, h: i32| Rect::new(s(x), s(y), s(w), s(h));
        let gx = 200;
        let gy = 112;
        Self {
            dpi,
            client_w: s(CLIENT_WIDTH),
            client_h: s(CLIENT_HEIGHT),
            combo_total_h: s(COMBO_DROPDOWN_HEIGHT),
            caption: r(22, 22, 148, 34),
            nav_home: r(18, 96, 148, 42),
            nav_mount: r(18, 154, 148, 42),
            nav_settings: r(18, 212, 148, 42),
            nav_about: r(18, 270, 148, 42),
            page_title: r(208, 24, 764, 38),
            page_subtitle: r(208, 66, 764, 26),
            // 挂载页
            group_drives: r(gx, gy, 780, 448),
            // 卡片标题绘制在卡片内部顶部，内容整体留出标题带与内边距。
            mount_summary: r(gx + 22, gy + 40, 736, 22),
            list: r(gx + 18, gy + 68, 744, 252),
            refresh: r(gx + 18, gy + 338, 100, 34),
            disconnect: r(gx + 130, gy + 338, 132, 34),
            open_explorer: r(gx + 274, gy + 338, 250, 34),
            // 英文说明较长时会折成两行，预留两行高度。
            hint_drive: r(gx + 18, gy + 394, 744, 38),
            // 首页连接卡片
            group_settings: r(gx, gy, 780, 428),
            label_profile: r(224, 150, 104, 26),
            profile_combo: r(336, 150, 360, 26),
            new_profile: r(712, 148, 96, 30),
            delete_profile: r(820, 148, 112, 30),
            label_name: r(224, 192, 104, 26),
            name_edit: r(336, 192, 360, 26),
            hint_name: r(712, 192, 260, 26),
            label_url: r(224, 234, 104, 26),
            url_edit: r(336, 234, 592, 26),
            hint_url: r(336, 266, 592, 20),
            label_drive: r(224, 300, 104, 26),
            drive_combo: r(336, 300, 240, 26),
            hint_drive_mode: r(594, 300, 340, 26),
            label_username: r(224, 342, 104, 26),
            username_edit: r(336, 342, 300, 26),
            label_password: r(224, 382, 104, 26),
            password_edit: r(336, 382, 300, 26),
            remember_check: r(336, 420, 500, 22),
            connect: r(336, 462, 132, 36),
            save_profile: r(480, 462, 132, 36),
            // 允许英文提示折成两行，不与按钮或卡片边界重叠。
            hint_connect: r(628, 462, 348, 38),
            // 设置页：启动行为、数据目录与关闭行为统一排布在偏好卡片内。
            group_preferences: r(gx, gy, 780, 496),
            label_language: r(224, 146, 148, 26),
            language_combo: r(376, 146, 260, 26),
            label_mode: r(224, 184, 148, 26),
            mode_combo: r(376, 184, 380, 26),
            autostart_check: r(224, 222, 720, 26),
            auto_connect_check: r(224, 254, 720, 26),
            // 静默启动为设置页新增的第三个启动行为开关；其后的数据目录与关闭行为整体下移。
            silent_start_check: r(224, 286, 720, 26),
            label_cache_dir: r(224, 318, 148, 26),
            cache_dir_edit: r(376, 316, 324, 28),
            cache_browse: r(708, 314, 100, 32),
            cache_reset: r(816, 314, 140, 32),
            hint_cache: r(224, 352, 724, 42),
            label_close_section: r(224, 400, 640, 26),
            radio_close_ask: r(240, 432, 680, 26),
            radio_close_minimize: r(240, 468, 680, 26),
            radio_close_exit: r(240, 504, 680, 26),
            hint_preferences: r(224, 540, 720, 48),
            // 关于页：同样置于瓷白霜边卡片中，标题由自绘卡片绘制。
            about_card: r(gx, gy, 780, 488),
            license_copyright: r(224, 156, 732, 24),
            license_url: r(224, 184, 732, 24),
            // 许可说明保留两行高度，确保较长的译文（如 English）完整可读。
            license_note: r(224, 216, 732, 32),
            license_third_party: r(224, 252, 732, 32),
            about_repo_link: r(224, 296, 732, 24),
            about_author_link: r(224, 322, 732, 24),
            about_rs_link: r(224, 348, 732, 24),
            about_detail: r(220, 384, 740, 192),
            // 全局状态条
            label_status: r(208, 620, 400, 20),
            status_edit: r(204, 644, 772, STATUS_HEIGHT),
        }
    }

    /// 交互/可聚焦控件矩形（仅测试用于越界/重叠校验；分页重叠以各自可见集合为准）。
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn interactive(&self) -> Vec<(&'static str, Rect)> {
        vec![
            ("nav_home", self.nav_home),
            ("nav_mount", self.nav_mount),
            ("nav_settings", self.nav_settings),
            ("nav_about", self.nav_about),
            ("list", self.list),
            ("refresh", self.refresh),
            ("disconnect", self.disconnect),
            ("open_explorer", self.open_explorer),
            ("profile_combo", self.profile_combo),
            ("new_profile", self.new_profile),
            ("delete_profile", self.delete_profile),
            ("name_edit", self.name_edit),
            ("url_edit", self.url_edit),
            ("drive_combo", self.drive_combo),
            ("language_combo", self.language_combo),
            ("mode_combo", self.mode_combo),
            ("autostart_check", self.autostart_check),
            ("auto_connect_check", self.auto_connect_check),
            ("silent_start_check", self.silent_start_check),
            ("cache_dir_edit", self.cache_dir_edit),
            ("cache_browse", self.cache_browse),
            ("cache_reset", self.cache_reset),
            ("username_edit", self.username_edit),
            ("password_edit", self.password_edit),
            ("remember_check", self.remember_check),
            ("radio_close_ask", self.radio_close_ask),
            ("radio_close_minimize", self.radio_close_minimize),
            ("radio_close_exit", self.radio_close_exit),
            ("about_detail", self.about_detail),
            ("connect", self.connect),
            ("save_profile", self.save_profile),
            ("status_edit", self.status_edit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DPIS: [u32; 5] = [96, 120, 144, 168, 192];

    #[test]
    fn scale_rounds_to_nearest_pixel() {
        assert_eq!(scale(1, 96), 1);
        assert_eq!(scale(1, 120), 1);
        assert_eq!(scale(100, 120), 125);
        assert_eq!(scale(100, 144), 150);
        assert_eq!(scale(100, 192), 200);
    }

    fn page_sets(l: &Layout) -> Vec<(&'static str, Vec<(&'static str, Rect)>)> {
        vec![
            (
                "home",
                vec![
                    ("profile_combo", l.profile_combo),
                    ("name_edit", l.name_edit),
                    ("url_edit", l.url_edit),
                    ("drive_combo", l.drive_combo),
                    ("username_edit", l.username_edit),
                    ("password_edit", l.password_edit),
                    ("remember_check", l.remember_check),
                    ("connect", l.connect),
                    ("save_profile", l.save_profile),
                    ("status_edit", l.status_edit),
                ],
            ),
            (
                "mount",
                vec![
                    ("list", l.list),
                    ("refresh", l.refresh),
                    ("disconnect", l.disconnect),
                    ("open_explorer", l.open_explorer),
                    ("status_edit", l.status_edit),
                ],
            ),
            (
                "settings",
                vec![
                    ("language_combo", l.language_combo),
                    ("mode_combo", l.mode_combo),
                    ("autostart_check", l.autostart_check),
                    ("auto_connect_check", l.auto_connect_check),
                    ("silent_start_check", l.silent_start_check),
                    ("cache_dir_edit", l.cache_dir_edit),
                    ("cache_browse", l.cache_browse),
                    ("cache_reset", l.cache_reset),
                    ("radio_close_ask", l.radio_close_ask),
                    ("radio_close_minimize", l.radio_close_minimize),
                    ("radio_close_exit", l.radio_close_exit),
                    ("status_edit", l.status_edit),
                ],
            ),
            (
                "about",
                vec![
                    ("about_detail", l.about_detail),
                    ("status_edit", l.status_edit),
                ],
            ),
        ]
    }

    #[test]
    fn page_controls_do_not_overlap_and_stay_inside_client() {
        for dpi in DPIS {
            let l = Layout::new(dpi);
            for (page, controls) in page_sets(&l) {
                for (name, r) in &controls {
                    assert!(r.w > 0 && r.h > 0, "{dpi} {page} {name} empty");
                    assert!(
                        r.x >= 0 && r.y >= 0 && r.x + r.w <= l.client_w && r.y + r.h <= l.client_h,
                        "{dpi} {page} {name} {r:?} outside {}x{}",
                        l.client_w,
                        l.client_h
                    );
                }
                for (i, (a, ra)) in controls.iter().enumerate() {
                    for (b, rb) in controls.iter().skip(i + 1) {
                        assert!(!ra.intersects(rb), "{dpi} {page}: {a} overlaps {b}");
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
    fn navigation_and_global_status_are_always_available_and_cards_enclose_children() {
        for dpi in DPIS {
            let l = Layout::new(dpi);
            for nav in [l.nav_home, l.nav_mount, l.nav_settings, l.nav_about] {
                assert!(
                    nav.w > 0
                        && nav.h > 0
                        && nav.x + nav.w <= l.client_w
                        && nav.y + nav.h <= l.client_h
                );
            }
            let check_child = |name: &str, r: Rect, g: Rect| {
                assert!(
                    r.x >= g.x && r.y >= g.y && r.x + r.w <= g.x + g.w && r.y + r.h <= g.y + g.h,
                    "{dpi} {name} escapes card"
                );
            };
            for (name, r) in [
                ("profile", l.profile_combo),
                ("name", l.name_edit),
                ("url", l.url_edit),
                ("drive", l.drive_combo),
                ("user", l.username_edit),
                ("pass", l.password_edit),
                ("remember", l.remember_check),
                ("connect", l.connect),
                ("save", l.save_profile),
            ] {
                check_child(name, r, l.group_settings);
            }
            for (name, r) in [
                ("language", l.language_combo),
                ("mode", l.mode_combo),
                ("autostart", l.autostart_check),
                ("auto_connect", l.auto_connect_check),
                ("silent_start", l.silent_start_check),
                ("ask", l.radio_close_ask),
                ("min", l.radio_close_minimize),
                ("exit", l.radio_close_exit),
                ("hint", l.hint_preferences),
            ] {
                check_child(name, r, l.group_preferences);
            }
            assert!(!l.status_edit.intersects(&l.group_settings));
            assert!(!l.status_edit.intersects(&l.group_preferences));
            assert_eq!(l.client_w, scale(1000, dpi));
            assert_eq!(l.client_h, scale(760, dpi));
        }
    }
}
