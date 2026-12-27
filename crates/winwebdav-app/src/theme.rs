//! 轻量原生绘制主题：左侧导航使用 owner-draw（品牌蓝选中态、浅色未选中态），其余控件保持系统原生交互与可访问性。
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, DrawFocusRect, DrawTextW, FillRect, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;

use crate::model::Page;

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}
const BRAND_BLUE: u32 = rgb(37, 99, 235);
const NAV_IDLE_BG: u32 = rgb(241, 245, 249);
const NAV_IDLE_TEXT: u32 = rgb(51, 65, 85);
const WHITE: u32 = 0x00FF_FFFF;
const DT_CENTER: u32 = 0x1;
const DT_VCENTER: u32 = 0x4;
const DT_SINGLELINE: u32 = 0x20;
const DT_NOPREFIX: u32 = 0x800;

/// 仅处理四个导航按钮的 WM_DRAWITEM；active 页使用品牌蓝底白字，其余浅灰蓝底深色字。
/// 返回 TRUE(1) 表示已绘制；非导航直接返回 0 交系统默认。
pub fn draw_nav_button(_wparam: WPARAM, lparam: LPARAM, active: Page) -> LRESULT {
    if lparam == 0 {
        return 0;
    }
    // SAFETY: lParam 为系统在 WM_DRAWITEM 中提供的有效 DRAWITEMSTRUCT 指针，仅在本次调用内读取。
    let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
    let Some(page) = Page::from_nav_id(item.CtlID as u16) else {
        return 0;
    };
    let selected = page == active;
    let bg = unsafe { CreateSolidBrush(if selected { BRAND_BLUE } else { NAV_IDLE_BG }) };
    if bg.is_null() {
        return 0;
    }
    // SAFETY: item.hDC/rcItem 为系统提供的有效绘图目标；画刷在调用期间存活。
    unsafe {
        FillRect(item.hDC, &item.rcItem, bg as _);
        DeleteObject(bg as _);
        SetBkMode(item.hDC, TRANSPARENT as i32);
        SetTextColor(item.hDC, if selected { WHITE } else { NAV_IDLE_TEXT });
    }
    let mut buf = [0u16; 96];
    // SAFETY: 缓冲区可写且长度匹配；hwndItem 为本进程导航按钮。
    let len = unsafe { GetWindowTextW(item.hwndItem, buf.as_mut_ptr(), buf.len() as i32) };
    let mut rc: RECT = item.rcItem;
    let format = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    // SAFETY: rc 为独立可变副本，buf 在调用期间有效，文字长度 -1 表示 NUL 结尾。
    unsafe {
        DrawTextW(
            item.hDC,
            buf.as_ptr(),
            if len > 0 { len } else { -1 },
            &mut rc,
            format,
        );
    }
    if item.itemState & ODS_FOCUS != 0 {
        // SAFETY: 仅在键盘焦点时绘制系统虚线焦点框，不改变布局/命中。
        unsafe {
            DrawFocusRect(item.hDC, &item.rcItem);
        }
    }
    1
}
