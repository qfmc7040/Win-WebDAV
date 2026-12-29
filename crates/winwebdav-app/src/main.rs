//! WinWebDAV.exe：Windows 原生 Win32 图形界面入口（GUI 子系统，无控制台）。
//!
//! 界面只经 winwebdav-core 的公共 API（WinWebDavService 及其类型）完成列表、挂载、
//! 卸载、配置与凭据操作；自身只负责 Win32 界面、线程与消息循环、以及调用系统资源管理器。
//! 单文件发布，不依赖额外 DLL 或资源目录。

#![cfg_attr(not(test), windows_subsystem = "windows")]

mod about;
mod app;
mod autostart;
mod close_policy;
mod i18n;
mod icon;
mod jobs;
mod layout;
mod license;
mod lifecycle;
mod messages;
mod model;
mod remount;
mod settings;
mod single_instance;
mod theme;
mod tray;
mod ui;
mod util;
mod win;

fn main() {
    // 即使意外发生未捕获的 panic，也以中文消息告知用户而不是静默消失。
    match std::panic::catch_unwind(ui::run_gui) {
        Ok(Ok(())) => {}
        Ok(Err(message)) => ui::show_fatal_error(&message),
        Err(_) => ui::show_fatal_error(i18n::t("app.fatal_internal")),
    }
}
