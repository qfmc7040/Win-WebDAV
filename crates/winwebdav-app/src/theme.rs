//! 霜蓝线稿（Frostline）原生绘制主题。
//!
//! 视觉沿用应用图标：瓷白渐变卡片、冰蓝细描边、墨蓝到天蓝的线稿蓝，以及作为状态点缀的暖橙。
//! 分组卡片与普通按钮使用原生 owner-draw；复选框、输入框、列表等保留系统原生交互与无障碍行为。
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, Ellipse, FillRect,
    RoundRect, SelectObject, SetBkMode, SetTextColor, HBRUSH, HDC, HGDIOBJ,
};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;

use crate::layout::scale;
use crate::model::{
    Page, IDC_ABOUT_CARD, IDC_CACHE_BROWSE, IDC_CACHE_RESET, IDC_CONNECT, IDC_DELETE_PROFILE,
    IDC_DISCONNECT, IDC_GROUP_DRIVES, IDC_GROUP_PREFERENCES, IDC_GROUP_SETTINGS, IDC_NEW_PROFILE,
    IDC_OPEN_EXPLORER, IDC_REFRESH, IDC_SAVE_PROFILE,
};

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

/// 主背景：霜雾蓝白（#F2F7FF），与瓷白卡片形成清晰但柔和的层次。
pub const APP_BG: u32 = rgb(242, 247, 255);
/// 卡片底色：瓷白（#FFFFFF）。
pub const CARD_BG: u32 = 0x00FF_FFFF;
/// 卡片柔和投影（#DDE9F8）。
pub const SHADOW: u32 = rgb(221, 233, 248);
/// 卡片/输入区域霜蓝描边（#C9DDF8）。
pub const RIM: u32 = rgb(201, 221, 248);
/// 更浅的冰蓝分隔描边（#DCEBFF）。
pub const RIM_SOFT: u32 = rgb(220, 235, 255);
/// 主墨蓝（图标线稿中段 #2563EB）。
pub const INK_BLUE: u32 = rgb(37, 99, 235);
/// 深墨蓝（图标线稿起点 #173EA8）。
pub const INK_DARK: u32 = rgb(23, 62, 168);
/// 天蓝（图标线稿终点 #0A9ADF）。
pub const INK_SKY: u32 = rgb(10, 154, 223);
/// 主文字：墨蓝黑（#14284A）。
pub const TEXT_NAVY: u32 = rgb(20, 40, 74);
/// 正文/标签。
pub const TEXT_BODY: u32 = rgb(30, 48, 80);
/// 次要说明。
pub const MUTED: u32 = rgb(83, 106, 140);
/// 禁用文字/不可用描边。
pub const MUTED_LIGHT: u32 = rgb(143, 166, 201);
/// 图标暖橙点缀（#FB923C）。
pub const ORANGE: u32 = rgb(251, 146, 60);
/// 警告文字暖橙深色（#C2410C）。
pub const ORANGE_DARK: u32 = rgb(194, 65, 12);
/// 成功状态青绿（#0F766E）。
pub const SUCCESS: u32 = rgb(15, 118, 110);
/// 错误状态红（#B42318）。
pub const ERROR_RED: u32 = rgb(180, 35, 24);
/// 链接蓝（#0A74C8）。
pub const LINK_BLUE: u32 = rgb(10, 116, 200);

const WHITE: u32 = CARD_BG;
const DT_CENTER: u32 = 0x1;
const DT_RIGHT: u32 = 0x2;
const DT_VCENTER: u32 = 0x4;
const DT_SINGLELINE: u32 = 0x20;
const DT_NOPREFIX: u32 = 0x800;

static APP_BRUSH: OnceLock<usize> = OnceLock::new();
static CARD_BRUSH: OnceLock<usize> = OnceLock::new();

fn cached_brush(cell: &OnceLock<usize>, color: u32) -> HBRUSH {
    *cell.get_or_init(|| unsafe { CreateSolidBrush(color) as usize }) as HBRUSH
}

/// 主窗口背景画刷（进程生命周期内复用，不重复创建/泄漏 GDI 对象）。
pub fn app_background_brush() -> HBRUSH {
    cached_brush(&APP_BRUSH, APP_BG)
}

/// 瓷白卡片画刷，供卡片内部静态标签/只读文本返回透明底色。
pub fn card_brush() -> HBRUSH {
    cached_brush(&CARD_BRUSH, WHITE)
}

fn dpi_of(item: &DRAWITEMSTRUCT) -> u32 {
    let dpi = unsafe { GetDpiForWindow(item.hwndItem) };
    if dpi < 48 {
        96
    } else {
        dpi
    }
}

fn fill_rect(hdc: HDC, rect: &RECT, color: u32) {
    let brush = unsafe { CreateSolidBrush(color) };
    if brush.is_null() {
        return;
    }
    unsafe {
        FillRect(hdc, rect, brush as HBRUSH);
        DeleteObject(brush as HGDIOBJ);
    }
}

/// 画一个霜蓝圆角形状：先填充不透明底色，再以指定颜色/线宽描边。
fn rounded_box(hdc: HDC, rect: RECT, radius: i32, fill: u32, border: u32, border_width: i32) {
    let brush = unsafe { CreateSolidBrush(fill) };
    let pen = unsafe { CreatePen(0, border_width.max(1), border) };
    if brush.is_null() || pen.is_null() {
        if !brush.is_null() {
            unsafe { DeleteObject(brush as HGDIOBJ) };
        }
        if !pen.is_null() {
            unsafe { DeleteObject(pen as HGDIOBJ) };
        }
        return;
    }
    unsafe {
        let old_brush = SelectObject(hdc, brush as HGDIOBJ);
        let old_pen = SelectObject(hdc, pen as HGDIOBJ);
        RoundRect(
            hdc,
            rect.left,
            rect.top,
            rect.right + 1,
            rect.bottom + 1,
            radius * 2,
            radius * 2,
        );
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        DeleteObject(pen as HGDIOBJ);
        DeleteObject(brush as HGDIOBJ);
    }
}

fn draw_dot(hdc: HDC, cx: i32, cy: i32, radius: i32, fill: u32, border: u32) {
    let brush = unsafe { CreateSolidBrush(fill) };
    let pen = unsafe { CreatePen(0, 1, border) };
    if brush.is_null() || pen.is_null() {
        return;
    }
    unsafe {
        let old_brush = SelectObject(hdc, brush as HGDIOBJ);
        let old_pen = SelectObject(hdc, pen as HGDIOBJ);
        Ellipse(
            hdc,
            cx - radius,
            cy - radius,
            cx + radius + 1,
            cy + radius + 1,
        );
        SelectObject(hdc, old_pen);
        SelectObject(hdc, old_brush);
        DeleteObject(pen as HGDIOBJ);
        DeleteObject(brush as HGDIOBJ);
    }
}

fn control_text(item: &DRAWITEMSTRUCT) -> Vec<u16> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(item.hwndItem, buf.as_mut_ptr(), buf.len() as i32) };
    let len = len.max(0) as usize;
    buf[..len.min(buf.len())].to_vec()
}

fn text_color(hdc: HDC, color: u32) {
    unsafe {
        SetBkMode(hdc, windows_sys::Win32::Graphics::Gdi::TRANSPARENT as i32);
        SetTextColor(hdc, color);
    }
}

fn draw_label(hdc: HDC, mut rect: RECT, text: &[u16], color: u32, format: u32) {
    text_color(hdc, color);
    unsafe {
        DrawTextW(hdc, text.as_ptr(), text.len() as i32, &mut rect, format);
    }
}

fn draw_nav(item: &DRAWITEMSTRUCT, active: Page) {
    let Some(page) = Page::from_nav_id(item.CtlID as u16) else {
        return;
    };
    let hdc = item.hDC;
    let rc = item.rcItem;
    let dpi = dpi_of(item);
    fill_rect(hdc, &rc, APP_BG);
    let selected = page == active;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let hot = item.itemState & ODS_HOTLIGHT != 0;
    let (fill, border, text) = if selected {
        (INK_BLUE, INK_DARK, WHITE)
    } else if pressed {
        (rgb(225, 237, 255), INK_BLUE, INK_DARK)
    } else if hot {
        (WHITE, INK_SKY, INK_DARK)
    } else {
        (WHITE, RIM_SOFT, INK_DARK)
    };
    let inset = scale(2, dpi);
    let body = RECT {
        left: rc.left + inset,
        top: rc.top,
        right: rc.right - inset,
        bottom: rc.bottom - 1,
    };
    rounded_box(hdc, body, scale(15, dpi), fill, border, scale(1, dpi));
    let dot_x = body.left + scale(20, dpi);
    let dot_y = (body.top + body.bottom) / 2;
    if selected {
        draw_dot(hdc, dot_x, dot_y, scale(4, dpi), ORANGE, ORANGE);
    } else {
        draw_dot(
            hdc,
            dot_x,
            dot_y,
            scale(4, dpi),
            rgb(234, 244, 255),
            rgb(156, 196, 245),
        );
    }
    let text_rc = RECT {
        left: body.left + scale(34, dpi),
        top: body.top,
        right: body.right - scale(6, dpi),
        bottom: body.bottom,
    };
    let label = control_text(item);
    draw_label(
        hdc,
        text_rc,
        &label,
        text,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_RIGHT,
    );
    if item.itemState & ODS_FOCUS != 0 && !selected {
        let mut focus = body;
        focus.left += scale(4, dpi);
        focus.right -= scale(4, dpi);
        focus.top += scale(3, dpi);
        focus.bottom -= scale(3, dpi);
        unsafe {
            DrawFocusRect(hdc, &focus);
        }
    }
}

fn draw_card(item: &DRAWITEMSTRUCT) {
    let hdc = item.hDC;
    let rc = item.rcItem;
    let dpi = dpi_of(item);
    fill_rect(hdc, &rc, APP_BG);
    let radius = scale(18, dpi);
    // 底边留出一像素柔和投影，营造瓷片轻微悬浮感。
    let shadow = RECT {
        left: rc.left + scale(1, dpi),
        top: rc.top + scale(2, dpi),
        right: rc.right - scale(1, dpi),
        bottom: rc.bottom - 1,
    };
    rounded_box(hdc, shadow, radius, SHADOW, SHADOW, 1);
    let card = RECT {
        left: rc.left,
        top: rc.top,
        right: rc.right - 1,
        bottom: rc.bottom - scale(2, dpi),
    };
    rounded_box(hdc, card, radius, WHITE, RIM, scale(1, dpi));
    let title = control_text(item);
    if !title.is_empty() {
        let dot_x = card.left + scale(26, dpi);
        let dot_y = card.top + scale(23, dpi);
        draw_dot(hdc, dot_x, dot_y, scale(3, dpi), ORANGE, ORANGE);
        let title_rc = RECT {
            left: card.left + scale(38, dpi),
            top: card.top + scale(10, dpi),
            right: card.right - scale(22, dpi),
            bottom: card.top + scale(38, dpi),
        };
        draw_label(
            hdc,
            title_rc,
            &title,
            INK_DARK,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }
}

fn draw_push_button(item: &DRAWITEMSTRUCT) {
    let id = item.CtlID as u16;
    let hdc = item.hDC;
    let rc = item.rcItem;
    let dpi = dpi_of(item);
    // 所有普通按钮都位于瓷白卡片内：先铺满父卡片底色，圆角外不会出现未初始化像素。
    fill_rect(hdc, &rc, WHITE);
    let primary = id == IDC_CONNECT || id == IDC_SAVE_PROFILE;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let hot = item.itemState & ODS_HOTLIGHT != 0;
    let focus = item.itemState & ODS_FOCUS != 0;
    let (fill, border, text) = match (primary, disabled) {
        (true, true) => (rgb(220, 232, 248), rgb(190, 209, 234), rgb(112, 137, 175)),
        (true, false) if pressed => (INK_DARK, INK_DARK, WHITE),
        (true, false) if hot => (rgb(45, 115, 240), INK_DARK, WHITE),
        (true, false) => (INK_BLUE, INK_DARK, WHITE),
        (false, true) => (rgb(247, 250, 255), rgb(226, 236, 250), MUTED_LIGHT),
        (false, false) if pressed => (rgb(225, 237, 255), INK_BLUE, INK_DARK),
        (false, false) if hot => (WHITE, INK_SKY, INK_DARK),
        (false, false) => (rgb(248, 251, 255), rgb(142, 185, 244), INK_DARK),
    };
    let border_color = if focus && !disabled { ORANGE } else { border };
    let border_width = if focus && !disabled {
        scale(2, dpi)
    } else {
        scale(1, dpi)
    };
    let inset = if primary { 0 } else { scale(1, dpi) };
    let body = RECT {
        left: rc.left + inset,
        top: rc.top + scale(1, dpi),
        right: rc.right - inset,
        bottom: rc.bottom - scale(2, dpi),
    };
    let radius = (body.bottom - body.top).max(1) / 2;
    rounded_box(hdc, body, radius, fill, border_color, border_width);
    let label = control_text(item);
    draw_label(
        hdc,
        body,
        &label,
        text,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    if focus && !disabled {
        let mut focus_rc = body;
        focus_rc.left += scale(4, dpi);
        focus_rc.right -= scale(4, dpi);
        focus_rc.top += scale(3, dpi);
        focus_rc.bottom -= scale(3, dpi);
        unsafe {
            DrawFocusRect(hdc, &focus_rc);
        }
    }
}

/// 处理所有自绘控件：左侧导航、霜蓝瓷白分组卡片与主/次操作按钮。
/// 返回 TRUE(1) 表示已绘制；其它控件返回 0 交系统默认绘制。
pub fn draw_item(_wparam: WPARAM, lparam: LPARAM, active: Page) -> LRESULT {
    if lparam == 0 {
        return 0;
    }
    // SAFETY: lParam 为系统在 WM_DRAWITEM 中提供的有效 DRAWITEMSTRUCT 指针，仅在本次调用内读取。
    let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
    if Page::from_nav_id(item.CtlID as u16).is_some() {
        draw_nav(item, active);
        return 1;
    }
    match item.CtlID as u16 {
        IDC_GROUP_DRIVES | IDC_GROUP_SETTINGS | IDC_GROUP_PREFERENCES | IDC_ABOUT_CARD => {
            draw_card(item);
            1
        }
        IDC_REFRESH | IDC_DISCONNECT | IDC_OPEN_EXPLORER | IDC_NEW_PROFILE | IDC_DELETE_PROFILE
        | IDC_CONNECT | IDC_SAVE_PROFILE | IDC_CACHE_BROWSE | IDC_CACHE_RESET => {
            draw_push_button(item);
            1
        }
        _ => 0,
    }
}
