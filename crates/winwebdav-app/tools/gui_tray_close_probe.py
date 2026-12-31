#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV v2 托盘 / 关闭选择 / ui.json 容错的隔离 Win32 消息探针（t5）。

只启动 --exe 指定的 WinWebDAV.exe，并为每次启动注入唯一随机的临时 APPDATA；
不读取/修改真实用户 %APPDATA% 的设置、不触碰真实凭据、不挂载网络驱动器、不写注册表。
结束时删除自己创建的临时目录。所有动作仅针对本次启动的进程：

  * 默认 ask：PostMessage(WM_CLOSE) -> 定位原生 TaskDialog (#32770) -> Win32 按钮/样式检查
    + 只读 UIA 快照核对“记住我的选择”默认 Off / 可切换 On / 三个明确选项；
  * 取消（即使已勾选记住）不保存、窗口保持、下一次仍弹窗且复选框回到默认 Off；
  * 最小化到托盘：SW_HIDE 隐藏但进程/窗口句柄/消息循环/托盘图标继续；托盘双击回调恢复；
  * 直接关闭：走统一安全退出 -> 进程退出码 0、托盘图标已移除；
  * 勾选记住 + 最小化：ui.json 精确 schema；同一进程再次 WM_CLOSE 不弹窗直接隐藏；
  * 主窗口 Esc -> 任务对话框 Esc / 默认 Enter / 标题栏 X 均等同取消且不写设置；
 * 托盘菜单“关闭时每次询问”：向原生 #32768 菜单定向投递方向键/Enter 选择，保存 ask 后下一次点关闭再弹窗；
  * 托盘菜单“退出”：经统一安全退出，不弹关闭选择；
  * 勾选记住 + 直接关闭：ui.json close_action=exit；重启后 WM_CLOSE 不再弹窗直接退出；
  * ui.json 损坏/语义非法：整份回退默认 ask 并给出非阻塞状态提示，不自动改写；显式记住后原子替换为合法文件；
  * APPDATA 缺失 / ui.json 只读：记住保存失败回落 ask，本次动作仍执行，下一次再询问；
  * TaskbarCreated：探针先外部移除本进程孤立托盘图标，再广播 TaskbarCreated，应用以 NIM_ADD 恢复；
  * 同步发送型托盘回调：无其它队列消息唤醒时，NIN_SELECT 恢复主窗口、WM_CONTEXTMENU 弹出菜单也须立即执行。

退出码：0=全部场景通过，1=有场景失败，2=找不到可执行文件/参数错误。输出为 JSON。
"""
from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import traceback
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DEFAULT_EXE = ROOT / "target" / "debug" / "WinWebDAV.exe"
UIA_HELPER = Path(__file__).resolve().with_name("uia_taskdialog_snapshot.ps1")
TEMP_PREFIX = "winwebdav-tray-close-probe-"

user32 = ctypes.WinDLL("user32", use_last_error=True)
shell32 = ctypes.WinDLL("shell32", use_last_error=True)

EnumProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM, wintypes.UINT, wintypes.UINT, ctypes.POINTER(ctypes.c_size_t)]
user32.SendMessageTimeoutW.restype = ctypes.c_ssize_t
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.PostMessageW.restype = wintypes.BOOL
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetWindowLongPtrW.restype = ctypes.c_ssize_t
user32.GetDlgItem.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetDlgItem.restype = wintypes.HWND
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsWindowEnabled.argtypes = [wintypes.HWND]
user32.IsWindow.argtypes = [wintypes.HWND]
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.RegisterWindowMessageW.argtypes = [wintypes.LPCWSTR]
user32.RegisterWindowMessageW.restype = wintypes.UINT
user32.EnumWindows.argtypes = [EnumProc, wintypes.LPARAM]
user32.EnumChildWindows.argtypes = [wintypes.HWND, EnumProc, wintypes.LPARAM]

WM_NULL = 0x0000
WM_GETTEXT = 0x000D
WM_CLOSE = 0x0010
WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_APP_TRAY = 0x8000 + 2
WM_LBUTTONDBLCLK = 0x0203
WM_RBUTTONUP = 0x0205
WM_CONTEXTMENU = 0x007B
NIN_SELECT = 0x0400
BM_CLICK = 0x00F5
TDM_CLICK_VERIFICATION = 1137
GWL_STYLE = -16
BS_DEFPUSHBUTTON = 0x01
SMTO_ABORTIFHUNG = 0x0002
VK_RETURN = 0x0D
VK_UP = 0x26
VK_DOWN = 0x28
VK_ESCAPE = 0x1B
STATUS_EDIT_ID = 1016
TRAY_U_ID = 1
NIM_DELETE = 2


class ProbeFailure(Exception):
    pass


def check(condition, message):
    if not condition:
        raise ProbeFailure(message)


def wait_until(predicate, timeout):
    deadline = time.monotonic() + timeout
    while True:
        value = predicate()
        if value:
            return value
        if time.monotonic() >= deadline:
            return None
        time.sleep(0.035)


class GUID(ctypes.Structure):
    _fields_ = [("Data1", ctypes.c_uint32), ("Data2", ctypes.c_uint16), ("Data3", ctypes.c_uint16), ("Data4", ctypes.c_ubyte * 8)]


class NOTIFYICONIDENTIFIER(ctypes.Structure):
    _fields_ = [("cbSize", ctypes.c_uint32), ("hWnd", wintypes.HWND), ("uID", ctypes.c_uint32), ("guidItem", GUID)]


class NOTIFYICONDATAW(ctypes.Structure):
    # 与 windows-sys 0.59 x86_64 NOTIFYICONDATAW 布局一致（探针仅用于外部移除自己启动的进程的孤立图标）。
    _fields_ = [
        ("cbSize", wintypes.DWORD), ("hWnd", wintypes.HWND), ("uID", wintypes.UINT), ("uFlags", wintypes.UINT),
        ("uCallbackMessage", wintypes.UINT), ("hIcon", ctypes.c_void_p), ("szTip", wintypes.WCHAR * 128),
        ("dwState", wintypes.DWORD), ("dwStateMask", wintypes.DWORD), ("szInfo", wintypes.WCHAR * 256),
        ("uVersion", wintypes.UINT), ("szInfoTitle", wintypes.WCHAR * 64), ("dwInfoFlags", wintypes.DWORD),
        ("guidItem", GUID), ("hBalloonIcon", ctypes.c_void_p),
    ]


shell32.Shell_NotifyIconGetRect.argtypes = [ctypes.c_void_p, ctypes.POINTER(wintypes.RECT)]
shell32.Shell_NotifyIconGetRect.restype = ctypes.c_long
shell32.Shell_NotifyIconW.argtypes = [wintypes.DWORD, ctypes.c_void_p]
shell32.Shell_NotifyIconW.restype = wintypes.BOOL


def class_name(hwnd):
    buf = ctypes.create_unicode_buffer(256)
    user32.GetClassNameW(hwnd, buf, 256)
    return buf.value


def ctrl_text(hwnd, max_chars=2048):
    if not hwnd:
        return ""
    buf = ctypes.create_unicode_buffer(max_chars)
    user32.SendMessageW(hwnd, WM_GETTEXT, max_chars, ctypes.cast(buf, ctypes.c_void_p).value)
    return buf.value


def top_windows(pid):
    out = []

    @EnumProc
    def callback(hwnd, _lparam):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid:
            out.append(int(hwnd))
        return True

    user32.EnumWindows(callback, 0)
    return out


def visible(hwnd):
    return bool(user32.IsWindowVisible(hwnd))


def enabled(hwnd):
    return bool(user32.IsWindowEnabled(hwnd))


def stop_process(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except Exception:
            proc.kill()
            try:
                proc.wait(timeout=3)
            except Exception:
                pass


# 当前产品默认关闭静默启动（silent_start 缺省 false），手动启动显示主窗口。
# 探针仍在隔离数据目录中预置一份显式「静默启动关闭」的 ui.json，保证窗口显示场景稳定且不依赖缺省值。
VISIBLE_SETTINGS = {
    "schema_version": 1,
    "close_action": "ask",
    "default_mount_mode": "winfsp",
    "language": "zh-CN",
    "auto_connect": False,
    "silent_start": False,
    "auto_remount": [],
}


def seed_visible_settings(appdata):
    """在隔离目录写入可显示主窗口的基线 ui.json（已存在则不改，保护各场景自备夹具）。"""
    if appdata is None:
        return None
    path = Path(appdata) / "WinWebDAV" / "ui.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists():
        path.write_text(json.dumps(VISIBLE_SETTINGS, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return path


def seeded_ui_unchanged(appdata):
    """探针预置的基线 ui.json 是否保持未变（不把“预置基线存在”误判为应用写入）。"""
    try:
        data, _ = read_settings(appdata)
    except ProbeFailure:
        return False
    return data == VISIBLE_SETTINGS


def restore_from_tray(main):
    """通过托盘左键回调恢复主窗口（静默启动、隐藏启动或窗口尚未显示时使用）。"""
    user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, NIN_SELECT)


def launch(exe, appdata, args=(), seed=True):
    env = dict(os.environ)
    if appdata is None:
        env.pop("APPDATA", None)
        env.pop("WINWEBDAV_DATA_DIR", None)
    else:
        env["APPDATA"] = str(appdata)
        # 仅自动化测试使用的显式数据目录覆盖：避免读写真实安装目录 data/ 或真实 %APPDATA%，
        # 也不会生成 storage.json 定位文件。
        env["WINWEBDAV_DATA_DIR"] = str(Path(appdata) / "WinWebDAV")
        if seed:
            seed_visible_settings(appdata)
    return subprocess.Popen([str(exe), *args], env=env, cwd=str(ROOT))


def find_main(proc, timeout=10.0):
    found = []

    def locate():
        if proc.poll() is not None:
            return None
        for hwnd in top_windows(proc.pid):
            if class_name(hwnd) == "WinWebDAV.MainWindow":
                found.append(hwnd)
                return hwnd
        return None

    hwnd = wait_until(locate, timeout)
    check(hwnd is not None, f"main window not found (process rc={proc.poll()})")
    return found[0]


INLINE_STATUS_IDS = (1241, 1242, 1243)  # 连接 / 已挂载 / 设置 页卡片底部内联状态


def latest_status_text(main):
    """底部一行全局状态（id=1016）的原始文本。"""
    return ctrl_text(user32.GetDlgItem(main, STATUS_EDIT_ID), 8192)


def status_text(main):
    """探针统一读取的状态文本：全局状态 + 三个页面内联状态（仅用于等待/核对提示出现）。"""
    parts = [latest_status_text(main)]
    for cid in INLINE_STATUS_IDS:
        text = ctrl_text(user32.GetDlgItem(main, cid), 2048)
        if text:
            parts.append(text)
    return "\n".join(part for part in parts if part)


FINAL_STATUS_MARKERS = ("列表已刷新", "已刷新网络驱动器", "刷新网络驱动器失败", "无法初始化核心服务")


def wait_refresh_settled(main, timeout=8.0):
    wait_until(lambda: any(marker in status_text(main) for marker in FINAL_STATUS_MARKERS), timeout)
    return status_text(main)


def visible_dialogs(pid):
    return [h for h in top_windows(pid) if visible(h) and class_name(h) == "#32770"]


def wait_dialog(pid, proc=None, timeout=3.0):
    def probe():
        if proc is not None and proc.poll() is not None:
            return None
        ds = visible_dialogs(pid)
        return ds[0] if ds else None

    return wait_until(probe, timeout)


def win32_dialog_buttons(dialog):
    buttons = []

    @EnumProc
    def callback(hwnd, _lparam):
        if class_name(hwnd) == "Button":
            label = ctrl_text(hwnd)
            if label:
                style = user32.GetWindowLongPtrW(hwnd, GWL_STYLE) & 0xFFFFFFFF
                buttons.append({"label": label, "hwnd": int(hwnd), "deepushbutton": (style & 0x0F) == BS_DEFPUSHBUTTON})
        return True

    user32.EnumChildWindows(dialog, callback, 0)
    return buttons


def click_button(buttons, label):
    button = next((b for b in buttons if b["label"] == label), None)
    check(button is not None, f"dialog button not found: {label}; available={[b['label'] for b in buttons]}")
    user32.SendMessageW(button["hwnd"], BM_CLICK, 0, 0)
    return button


def uia_snapshot(hwnd):
    proc = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(UIA_HELPER), "-Hwnd", str(int(hwnd))],
        capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30,
    )
    check(proc.returncode == 0, f"UIA snapshot helper failed rc={proc.returncode}: {proc.stderr[:300]}")
    text = proc.stdout.strip().lstrip("\ufeff")
    try:
        data = json.loads(text)
    except Exception as exc:
        raise ProbeFailure(f"UIA snapshot JSON parse failed: {exc}; raw={text[:400]!r}")
    if isinstance(data, dict):
        data = [data]
    return data


def uia_checkbox(snapshot):
    checkbox = next((e for e in snapshot if e.get("type") == "ControlType.CheckBox" and e.get("name") == "记住我的选择"), None)
    check(checkbox is not None, f"UIA checkbox 记住我的选择 missing; elements={[e.get('name') for e in snapshot]}")
    return checkbox


def uia_button_names(snapshot):
    buttons = []
    for element in snapshot:
        if element.get("type") == "ControlType.Pane" and str(element.get("id", "")).startswith("CommandButton_"):
            buttons.append({"name": element.get("name"), "id": element.get("id"), "enabled": element.get("enabled")})
    return buttons


def toggle_remember(dialog):
    return int(user32.SendMessageW(dialog, TDM_CLICK_VERIFICATION, 1, 0))


def tray_rect(main):
    ident = NOTIFYICONIDENTIFIER()
    ident.cbSize = ctypes.sizeof(NOTIFYICONIDENTIFIER)
    ident.hWnd = main
    ident.uID = TRAY_U_ID
    rect = wintypes.RECT()
    hr = int(shell32.Shell_NotifyIconGetRect(ctypes.byref(ident), ctypes.byref(rect)))
    return hr, (rect.left, rect.top, rect.right, rect.bottom)


def tray_present(main):
    return tray_rect(main)[0] == 0


def simulate_icon_loss(main):
    check(ctypes.sizeof(NOTIFYICONDATAW) == 976, "unexpected NOTIFYICONDATAW size on this architecture")
    data = NOTIFYICONDATAW()
    data.cbSize = ctypes.sizeof(NOTIFYICONDATAW)
    data.hWnd = main
    data.uID = TRAY_U_ID
    return bool(shell32.Shell_NotifyIconW(NIM_DELETE, ctypes.byref(data)))


KEY_SCAN_CODES = {VK_RETURN: 0x1C, 0x1B: 0x01, VK_UP: 0x48, VK_DOWN: 0x50}


def post_key(hwnd, vk):
    """把标准 WM_KEYDOWN/WM_KEYUP 定向投递给本次隔离进程拥有的原生对话框或菜单窗口。

    不调用 keybd_event/SendInput，不要求目标位于前台：系统通知（ShellExperienceHost 等）或用户其它
    窗口即使抢走前台也收不到这些输入。lParam 按 WM_KEYDOWN 规范携带扫描码与抬起转换位；原生对话框
    管理器与菜单跟踪循环从队列读取后执行 Esc/默认 Enter/方向键选择（与真实键盘消息路径一致）。
    """
    scan = KEY_SCAN_CODES[vk]
    down = 1 | (scan << 16)
    up = down | (1 << 30) | (1 << 31)
    user32.PostMessageW(hwnd, WM_KEYDOWN, vk, down)
    time.sleep(0.06)
    user32.PostMessageW(hwnd, WM_KEYUP, vk, up)
    time.sleep(0.18)


def find_menu_window(pid):
    for hwnd in top_windows(pid):
        if visible(hwnd) and class_name(hwnd) == "#32768":
            return hwnd
    return None


def send_tray_callback(main, event):
    """同步发送托盘回调，模拟 Shell 以 SendMessage 类型派发回调的实际路径。

    同步发送的消息由 GetMessageW 在等待期间直接派发给窗口过程，GetMessageW 本身不会返回；
    应用若只在窗口过程记录待办标志而不主动唤醒消息循环，动作就会一直搁置到其它消息偶然到来。
    """
    result = ctypes.c_size_t(0)
    ok = user32.SendMessageTimeoutW(main, WM_APP_TRAY, TRAY_U_ID, event, SMTO_ABORTIFHUNG, 1000, ctypes.byref(result))
    check(ok != 0, f"SendMessageTimeout tray callback 0x{event:04x} failed")

def open_tray_menu(proc, main):
    check(proc.poll() is None, "process exited while opening tray menu")
    menu = find_menu_window(proc.pid)
    if menu is None:
        send_tray_callback(main, WM_RBUTTONUP)
        menu = wait_until(lambda: find_menu_window(proc.pid), 3.0)
    check(menu is not None, "tray right-click did not open native popup menu (#32768)")
    time.sleep(0.22)
    check(proc.poll() is None and bool(user32.IsWindow(menu)) and visible(menu), "tray popup menu closed unexpectedly before key delivery")
    return menu


def select_in_tray_menu(proc, main, keys):
    menu = open_tray_menu(proc, main)
    for index, vk in enumerate(keys):
        check(proc.poll() is None, "process exited before tray menu selection completed")
        check(bool(user32.IsWindow(menu)) and visible(menu), f"tray menu closed before key #{index + 1}")
        post_key(menu, vk)
    wait_until(lambda: not any(visible(h) and class_name(h) == "#32768" for h in top_windows(proc.pid)), 3.0)


def menu_choose_exit(proc, main):
    select_in_tray_menu(proc, main, [VK_UP, VK_RETURN])
    try:
        rc = proc.wait(timeout=6)
    except subprocess.TimeoutExpired:
        raise ProbeFailure("tray menu Exit did not terminate process")
    return rc


def menu_choose_restore_ask(proc, main):
    select_in_tray_menu(proc, main, [VK_UP, VK_UP, VK_RETURN])


def menu_choose_show_main(proc, main):
    select_in_tray_menu(proc, main, [VK_DOWN, VK_RETURN])


def settings_path(appdata):
    return Path(appdata) / "WinWebDAV" / "ui.json"


def read_settings(appdata):
    path = settings_path(appdata)
    check(path.is_file(), f"ui.json not found at isolated path {path}")
    raw = path.read_bytes()
    try:
        data = json.loads(raw.decode("utf-8"))
    except Exception as exc:
        raise ProbeFailure(f"ui.json is not valid UTF-8 JSON: {exc}")
    return data, raw


def list_appdata_files(appdata):
    base = Path(appdata)
    return sorted(str(p.relative_to(base)).replace("\\", "/") for p in base.rglob("*") if p.is_file())


def assert_schema(data, close_action, *, silent_start=False):
    check(set(data.keys()) == {"schema_version", "close_action", "default_mount_mode", "language", "auto_connect", "silent_start", "auto_remount"}, f"ui.json keys unexpected: {sorted(data.keys())}")
    check(data["schema_version"] == 1 and isinstance(data["schema_version"], int) and not isinstance(data["schema_version"], bool), "schema_version must be integer 1")
    check(data["close_action"] == close_action, f"close_action expected {close_action!r}, got {data['close_action']!r}")
    check(data["default_mount_mode"] == "winfsp", f"default_mount_mode expected winfsp, got {data['default_mount_mode']!r}")
    check(data["language"] == "zh-CN", f"language expected zh-CN, got {data['language']!r}")
    check(data["auto_connect"] is False, f"auto_connect expected false, got {data['auto_connect']!r}")
    check(data["silent_start"] is silent_start, f"silent_start expected {silent_start}, got {data['silent_start']!r}")
    check(data["auto_remount"] == [], f"auto_remount expected [], got {data['auto_remount']!r}")


def force_rmtree(path):
    if not path or not Path(path).exists():
        return
    for root, dirs, files in os.walk(path):
        for name in dirs + files:
            try:
                os.chmod(os.path.join(root, name), stat.S_IWRITE | stat.S_IREAD)
            except OSError:
                pass
    shutil.rmtree(path, ignore_errors=True)


def fresh_appdata(tag):
    return Path(tempfile.mkdtemp(prefix=f"{TEMP_PREFIX}{tag}-"))


def dialog_summary(dialog, snapshot=None):
    buttons = win32_dialog_buttons(dialog)
    summary = {
        "class": class_name(dialog),
        "title": ctrl_text(dialog),
        "win32_buttons": [b["label"] for b in buttons],
        "default_button_is_cancel": any(b["label"] == "取消" and b["deepushbutton"] for b in buttons),
    }
    if snapshot is not None:
        summary["uia_checkbox"] = {k: uia_checkbox(snapshot).get(k) for k in ("name", "id", "toggle")}
        summary["uia_buttons"] = uia_button_names(snapshot)
        summary["uia_main_instruction"] = next((e.get("name") for e in snapshot if e.get("id") == "MainInstruction"), None)
    return summary, buttons


def assert_dialog_default(dialog, snapshot, expected_checkbox_state="Off"):
    summary, buttons = dialog_summary(dialog, snapshot)
    check(summary["class"] == "#32770" and summary["title"] == "WinWebDAV", f"unexpected dialog identity: {summary}")
    check(set(summary["win32_buttons"]) == {"最小化到托盘", "直接关闭", "取消"}, f"dialog buttons mismatch: {summary['win32_buttons']}")
    check(summary["default_button_is_cancel"], "取消 must be the default push button")
    check(summary["uia_checkbox"]["name"] == "记住我的选择", "checkbox label mismatch")
    check(summary["uia_checkbox"]["toggle"] == expected_checkbox_state, f"checkbox expected {expected_checkbox_state}, got {summary['uia_checkbox']}")
    names = [b["name"] for b in summary["uia_buttons"]]
    check(names == ["最小化到托盘", "直接关闭", "取消"], f"UIA button names/order mismatch: {names}")
    check(all(b["enabled"] for b in summary["uia_buttons"]), "all three dialog options must be enabled")
    return summary, buttons


def scenario_default_ask_cancel_minimize_direct(exe):
    appdata = fresh_appdata("default")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        startup_status = wait_refresh_settled(main)
        check(visible(main) and enabled(main) and proc.poll() is None, "normal startup should show an enabled main window")
        check("已刷新" in startup_status, f"initial refresh did not settle as expected: {startup_status[:160]!r}")
        hr_initial, rect_initial = tray_rect(main)
        check(hr_initial == 0, f"tray icon not registered after startup: hr={hr_initial}")
        evidence = {"startup_status": startup_status, "tray_rect": rect_initial}

        # TaskbarCreated：外部移除本进程托盘图标（模拟 Explorer 重启丢失），广播后应由 NIM_ADD 恢复。
        check(simulate_icon_loss(main), "could not remove isolated process tray icon for simulation")
        check(wait_until(lambda: not tray_present(main), 2.5), "tray icon still reported present after simulated loss")
        taskbar_msg = int(user32.RegisterWindowMessageW("TaskbarCreated"))
        check(taskbar_msg != 0, "RegisterWindowMessageW(TaskbarCreated) failed")
        user32.PostMessageW(main, taskbar_msg, 0, 0)
        recovered = wait_until(lambda: tray_present(main), 3.5)
        check(recovered is not None, "tray icon was not re-added after TaskbarCreated")
        check(proc.poll() is None, "process died during TaskbarCreated recovery")
        evidence["taskbar_created"] = {"simulated_loss_removed_icon": True, "message_id": taskbar_msg, "icon_restored": True}

        # 1) ask 默认弹窗；重复 WM_CLOSE 不叠加；取消（即使勾选记住）不保存。
        check(user32.PostMessageW(main, WM_CLOSE, 0, 0) != 0, "PostMessage WM_CLOSE failed")
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "WM_CLOSE with default ask did not open native dialog")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        time.sleep(0.4)
        check(len(visible_dialogs(proc.pid)) == 1, f"repeated WM_CLOSE while dialog active must not stack dialogs: {len(visible_dialogs(proc.pid))}")
        check(not enabled(main), "owner main window should be disabled while modal dialog is open")
        snap1 = uia_snapshot(dialog)
        summary1, buttons1 = assert_dialog_default(dialog, snap1, "Off")
        evidence["default_dialog"] = summary1
        check(int(toggle_remember(dialog)) == 0, "TDM_CLICK_VERIFICATION failed")
        snap_toggled = uia_snapshot(dialog)
        check(uia_checkbox(snap_toggled)["toggle"] == "On", "checkbox did not switch to On via TDM_CLICK_VERIFICATION")
        evidence["checkbox_after_toggle"] = "On"
        click_button(buttons1, "取消")
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "dialog did not close as cancel / main did not re-enable")
        check(proc.poll() is None and visible(main), "cancel must keep process alive and window visible")
        check(seeded_ui_unchanged(appdata), "cancel with remember checked must not modify ui.json")
        evidence["cancel_with_remember_checked"] = {"saved": False, "main_visible": True, "alive": True}

        # 2) 再次点关闭仍弹窗，复选框回到默认未勾选；不勾选选最小化 -> 本次隐藏、不写设置。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog2 = wait_dialog(proc.pid, proc)
        check(dialog2 is not None and dialog2 != dialog, "next close must ask again after cancel")
        snap2 = uia_snapshot(dialog2)
        summary2, buttons2 = assert_dialog_default(dialog2, snap2, "Off")
        check(seeded_ui_unchanged(appdata), "cancel must not modify ui.json")
        click_button(buttons2, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "minimize-to-tray did not hide main window while keeping process alive")
        check(wait_until(lambda: not visible_dialogs(proc.pid), 1.5) or not visible_dialogs(proc.pid), "dialog remained after choosing minimize")
        check(bool(user32.IsWindow(main)) and proc.poll() is None, "hidden-to-tray window/process must persist")
        check(tray_present(main), "tray icon must remain while hidden to tray")
        check(seeded_ui_unchanged(appdata), "choosing minimize without remember must not modify ui.json")
        result = ctypes.c_size_t(0)
        check(bool(user32.SendMessageTimeoutW(main, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 1000, ctypes.byref(result))) and proc.poll() is None, "message loop not responsive while hidden to tray")
        evidence["minimize_without_remember"] = {"window_visible": False, "window_handle_alive": True, "process_alive": True, "message_loop_responsive": True, "tray_icon_present": True, "ui_json_written": False}

        # 托盘图标双击恢复并前置。
        user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, WM_LBUTTONDBLCLK)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "tray double-click did not restore main window")
        check(proc.poll() is None, "process should stay alive after restoring from tray")
        evidence["tray_double_click_restore"] = {"window_visible": True, "process_alive": True}

        # 3) 不勾选记住选直接关闭 -> 统一安全退出，退出码 0，托盘移除，不写设置。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog3 = wait_dialog(proc.pid, proc)
        check(dialog3 is not None, "close dialog missing before direct-close test")
        snap3 = uia_snapshot(dialog3)
        _, buttons3 = assert_dialog_default(dialog3, snap3, "Off")
        click_button(buttons3, "直接关闭")
        try:
            rc = proc.wait(timeout=6)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("choosing 直接关闭 without remember did not exit process")
        check(rc == 0, f"direct close exit code expected 0, got {rc}")
        check(wait_until(lambda: not tray_present(main), 3.0), "tray icon still registered after clean exit (NIM_DELETE missing)")
        check(seeded_ui_unchanged(appdata), "direct close without remember must not modify ui.json")
        check(not visible_dialogs(proc.pid), "dialog window still exists after exit")
        evidence["direct_close_without_remember"] = {"exit_code": rc, "tray_icon_removed": True, "ui_json_written": False}
        evidence["appdata_files"] = list_appdata_files(appdata)
        check(evidence["appdata_files"] == ["WinWebDAV/ui.json"], f"only the seeded isolated ui.json should exist, got {evidence['appdata_files']}")
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_remember_minimize_restore_ask_and_tray_exit(exe):
    appdata = fresh_appdata("remember-min")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        settle = wait_refresh_settled(main)
        check("已刷新" in settle, f"initial refresh not settled: {settle[:160]!r}")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "default ask dialog missing")
        snap = uia_snapshot(dialog)
        summary, buttons = assert_dialog_default(dialog, snap, "Off")
        check(int(toggle_remember(dialog)) == 0, "TDM_CLICK_VERIFICATION failed")
        check(uia_checkbox(uia_snapshot(dialog))["toggle"] == "On", "checkbox should be On before choosing minimize")
        click_button(buttons, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "remembered minimize did not hide window / keep process")
        check(wait_until(lambda: settings_path(appdata).is_file(), 2.0), "ui.json was not written when remembering minimize")
        saved, raw_saved = read_settings(appdata)
        assert_schema(saved, "minimize_to_tray")
        raw_lower = raw_saved.decode("utf-8").lower()
        check(not any(word in raw_lower for word in ("password", "secret", "dpapi", "token", "authorization", "cookie")), "ui.json unexpectedly contains credential-like fields")
        check(list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"temporary files left behind: {list_appdata_files(appdata)}")
        evidence = {"dialog": summary, "saved_after_remember_minimize": saved, "hidden_alive": True, "appdata_files": list_appdata_files(appdata)}

        # 同进程再次关闭：close_action=minimize_to_tray 生效，不弹窗直接隐藏。
        user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, WM_LBUTTONDBLCLK)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "tray double-click restore failed before remembered-minimize check")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        hidden_now = wait_until(lambda: (not visible(main)) or bool(visible_dialogs(proc.pid)), 1.5)
        check(hidden_now is not None and not visible(main), "remembered minimize did not hide synchronously")
        time.sleep(0.55)
        check(not visible_dialogs(proc.pid), "remembered minimize must not open close dialog")
        check(proc.poll() is None and bool(user32.IsWindow(main)), "process/window must continue after remembered minimize")
        evidence["remembered_minimize_next_close"] = {"dialog_shown": False, "window_hidden": True, "process_alive": True}

        # 托盘菜单恢复“关闭时每次询问”（向原生菜单定向投递 VK_UP×2 + Enter 选择第二项可用命令）。
        user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, WM_LBUTTONDBLCLK)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "tray double-click restore failed before restore-ask menu")
        menu_choose_restore_ask(proc, main)
        check(proc.poll() is None, "tray menu restore-ask unexpectedly exited process")
        restored = wait_until(lambda: read_settings(appdata)[0].get("close_action") == "ask", 3.0)
        check(restored is not None, f"tray menu 关闭时每次询问 did not persist ask: {read_settings(appdata)[0]}")
        saved_ask, _ = read_settings(appdata)
        assert_schema(saved_ask, "ask")
        check(wait_until(lambda: "恢复为每次询问" in status_text(main), 2.0), f"restore-ask success not shown in status: {status_text(main)[:200]!r}")
        evidence["tray_menu_restore_ask"] = {"saved": saved_ask, "status": status_text(main)}

        # 恢复后下一次关闭重新弹窗（复选框重置于 Off）；取消不改变已保存的 ask。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog2 = wait_dialog(proc.pid, proc)
        check(dialog2 is not None, "after restoring ask the next WM_CLOSE did not show dialog")
        summary2, buttons2 = assert_dialog_default(dialog2, uia_snapshot(dialog2), "Off")
        evidence["after_restore_ask_dialog"] = summary2
        click_button(buttons2, "取消")
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "cancel after restore-ask failed")
        check(proc.poll() is None and visible(main), "process should remain after cancel")
        assert_schema(read_settings(appdata)[0], "ask")
        evidence["files_after_restore"] = list_appdata_files(appdata)
        check(evidence["files_after_restore"] == ["WinWebDAV/ui.json"], f"unexpected files after restore: {evidence['files_after_restore']}")

        # 托盘菜单“退出”：统一安全退出，不弹关闭对话框、不额外询问是否记住。
        rc = menu_choose_exit(proc, main)
        check(rc == 0, f"tray menu Exit exit code expected 0, got {rc}")
        check(not visible_dialogs(proc.pid), "tray Exit should not show close dialog")
        check(wait_until(lambda: not tray_present(main), 3.0), "tray icon not removed after tray menu Exit")
        saved_after_exit, _ = read_settings(appdata)
        assert_schema(saved_after_exit, "ask")
        evidence["tray_menu_exit"] = {"exit_code": rc, "dialog_shown": False, "tray_icon_removed": True, "settings_unchanged": True}
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_remember_exit_across_restart(exe):
    appdata = fresh_appdata("remember-exit")
    proc = launch(exe, appdata)
    proc2 = None
    try:
        main = find_main(proc)
        settle = wait_refresh_settled(main)
        check("已刷新" in settle, f"initial refresh not settled: {settle[:160]!r}")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "default ask dialog missing")
        summary, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        check(int(toggle_remember(dialog)) == 0, "TDM_CLICK_VERIFICATION failed")
        check(uia_checkbox(uia_snapshot(dialog))["toggle"] == "On", "checkbox should be On before choosing direct close")
        click_button(buttons, "直接关闭")
        try:
            rc = proc.wait(timeout=6)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("remembered direct close did not exit")
        check(rc == 0, f"remembered direct close exit code expected 0, got {rc}")
        check(wait_until(lambda: not tray_present(main), 3.0), "tray icon not removed after remembered direct close")
        saved, raw_saved = read_settings(appdata)
        assert_schema(saved, "exit")
        check(list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"temporary files left behind: {list_appdata_files(appdata)}")
        evidence = {"dialog": summary, "saved_after_remember_exit": saved, "first_exit_code": rc}

        # 重启读取已保存 exit：WM_CLOSE 不再弹窗，直接统一安全退出。
        proc2 = launch(exe, appdata)
        main2 = find_main(proc2)
        settle2 = wait_refresh_settled(main2)
        check("已刷新" in settle2, f"second launch refresh not settled: {settle2[:160]!r}")
        user32.PostMessageW(main2, WM_CLOSE, 0, 0)
        dialog_seen = False
        exited = False
        deadline = time.monotonic() + 4.0
        while time.monotonic() < deadline:
            if visible_dialogs(proc2.pid):
                dialog_seen = True
                break
            if proc2.poll() is not None:
                exited = True
                break
            time.sleep(0.03)
        check(not dialog_seen, "remembered exit still showed close dialog after restart")
        check(exited and proc2.returncode == 0, f"remembered exit after restart did not exit cleanly: exited={exited} rc={proc2.poll()}")
        check(wait_until(lambda: not tray_present(main2), 3.0), "tray icon not removed after remembered exit on restarted process")
        _, raw_after = read_settings(appdata)
        check(raw_after == raw_saved, "exit without changing settings should not rewrite ui.json bytes")
        evidence["restart_with_remembered_exit"] = {"dialog_shown": False, "exit_code": proc2.returncode, "tray_icon_removed": True, "ui_json_unchanged": True}
        return evidence
    finally:
        stop_process(proc)
        if proc2 is not None:
            stop_process(proc2)
        force_rmtree(appdata)


def scenario_corrupt_settings_fallback(exe):
    appdata = fresh_appdata("corrupt")
    ui_path = settings_path(appdata)
    ui_path.parent.mkdir(parents=True, exist_ok=True)
    # 语义非法（auto_remount 第二项 profile_id 非法）：即使前面的 close_action=exit / webclient 看似合法，也必须整份无效。
    corrupt = b'{"schema_version":1,"close_action":"exit","default_mount_mode":"webclient","auto_remount":[{"profile_id":"p_0123456789abcdef","mode":"winfsp"},{"profile_id":"bad","mode":"winfsp"}]}'
    ui_path.write_bytes(corrupt)
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        final_status = wait_refresh_settled(main)
        check("ui.json 无效" in final_status, f"startup did not surface non-blocking invalid-settings notice: {final_status[:260]!r}")
        # 损坏文件回退全部默认值，其中 silent_start 缺省 false（手动启动显示主窗口）；若窗口尚未显示则通过真实托盘回调恢复。
        if not visible(main):
            restore_from_tray(main)
            check(wait_until(lambda: visible(main) and enabled(main), 2.5), "corrupt-settings fallback window did not restore from tray")
        check("默认" in final_status and "关闭时每次询问" in final_status, f"invalid-settings notice should explain defaults: {final_status[:260]!r}")
        check(proc.poll() is None and visible(main) and enabled(main), "invalid ui.json must not crash or block startup")
        check(wait_until(lambda: tray_present(main), 2.0), "tray icon should still be installed with invalid ui.json")
        check(ui_path.read_bytes() == corrupt, "invalid ui.json must not be auto-rewritten on load")
        evidence = {"startup_status": final_status, "file_unchanged_before_user_edit": True, "process_alive": True}

        # 部分看似合法但整份无效 -> 必须仍按 ask 弹窗（而非 exit 直接退出或 minimize）。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "invalid settings must fall back to ask dialog")
        summary, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        evidence["fallback_dialog"] = summary
        click_button(buttons, "取消")
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "cancel after corrupt fallback failed")
        check(proc.poll() is None and visible(main), "cancel after corrupt fallback must keep window")
        check(ui_path.read_bytes() == corrupt, "cancel after invalid file must still not rewrite it")

        # 用户显式选择并记住 -> 以合法新文件原子替换损坏文件（整份默认值 + 新 close_action）。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog2 = wait_dialog(proc.pid, proc)
        check(dialog2 is not None, "second close after corrupt fallback did not show dialog")
        _, buttons2 = assert_dialog_default(dialog2, uia_snapshot(dialog2), "Off")
        check(int(toggle_remember(dialog2)) == 0, "TDM_CLICK_VERIFICATION failed on fallback dialog")
        click_button(buttons2, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "remembered minimize after corrupt fallback failed")
        check(wait_until(lambda: ui_path.read_bytes() != corrupt, 2.0), "explicit remember did not replace corrupt ui.json")
        saved, _ = read_settings(appdata)
        # 损坏文件整份回退默认值：silent_start 缺省 false（静默启动关闭）一并写回修复后的合法文件。
        assert_schema(saved, "minimize_to_tray", silent_start=False)
        check(saved["default_mount_mode"] == "winfsp", "invalid file values must not leak into repaired file")
        check(list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"temporary files left behind: {list_appdata_files(appdata)}")
        evidence["repaired_after_explicit_remember"] = saved
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_unavailable_appdata(exe):
    appdata = None
    proc = launch(exe, None)
    try:
        main = find_main(proc)
        final_status = wait_refresh_settled(main)
        check("APPDATA 不可用" in final_status and "关闭时每次询问" in final_status, f"missing APPDATA notice missing: {final_status[:300]!r}")
        # APPDATA 缺失时设置无法加载/持久化，使用内存默认值（silent_start=false，手动启动显示主窗口）；若窗口尚未显示则通过托盘回调恢复。
        if not visible(main):
            restore_from_tray(main)
            check(wait_until(lambda: visible(main) and enabled(main), 2.5), "missing-APPDATA window did not restore from tray")
        check(proc.poll() is None and visible(main), "missing APPDATA must not crash GUI")
        check(wait_until(lambda: tray_present(main), 2.0), "tray icon should still be installed when APPDATA missing")
        evidence = {"startup_status": final_status, "main_visible": True, "tray_icon_present": True}

        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "missing APPDATA should fall back to ask dialog")
        summary, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        check(int(toggle_remember(dialog)) == 0, "TDM_CLICK_VERIFICATION failed")
        check(uia_checkbox(uia_snapshot(dialog))["toggle"] == "On", "checkbox should be On before failed save attempt")
        click_button(buttons, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "current minimize action should still execute when save fails")
        notice_ok = wait_until(lambda: "无法保存关闭偏好" in status_text(main) and "APPDATA 不可用" in status_text(main) and "本次仍最小化到托盘" in status_text(main), 2.5)
        check(notice_ok is not None, f"save failure notice missing: {status_text(main)[:300]!r}")
        evidence["unavailable_save_failure"] = {"dialog": summary, "status": status_text(main), "current_action_executed": True, "hidden_alive": True}

        # 保存失败后内存回退 ask：恢复窗口再点关闭必须重新弹窗且复选框默认 Off。
        user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, WM_LBUTTONDBLCLK)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "restore after unavailable-save fallback failed")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog2 = wait_dialog(proc.pid, proc)
        check(dialog2 is not None, "after failed remember save, memory must fall back to ask (dialog expected)")
        summary2, buttons2 = assert_dialog_default(dialog2, uia_snapshot(dialog2), "Off")
        evidence["memory_fallback_ask_dialog"] = summary2
        click_button(buttons2, "取消")
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "cancel after unavailable-save fallback failed")
        check(proc.poll() is None and visible(main), "window should remain after cancel")

        # 收尾：再点关闭 -> 直接关闭（不勾记住）退出 0。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog3 = wait_dialog(proc.pid, proc)
        check(dialog3 is not None, "closing dialog missing for cleanup")
        _, buttons3 = assert_dialog_default(dialog3, uia_snapshot(dialog3), "Off")
        click_button(buttons3, "直接关闭")
        try:
            rc = proc.wait(timeout=6)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("direct close with unavailable APPDATA did not exit")
        check(rc == 0, f"direct close exit expected 0 got {rc}")
        evidence["exit_code"] = rc
        return evidence
    finally:
        stop_process(proc)
        if appdata is not None:
            force_rmtree(appdata)


def scenario_readonly_settings_file(exe):
    appdata = fresh_appdata("readonly")
    ui_path = settings_path(appdata)
    ui_path.parent.mkdir(parents=True, exist_ok=True)
    initial = (json.dumps({**VISIBLE_SETTINGS}, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    ui_path.write_bytes(initial)
    os.chmod(ui_path, stat.S_IREAD)
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        final_status = wait_refresh_settled(main)
        check("ui.json 无效" not in final_status, f"valid read-only ui.json should load normally: {final_status[:240]!r}")
        check(proc.poll() is None and visible(main) and enabled(main), "read-only ui.json should not block startup")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "ask dialog missing for read-only settings test")
        summary, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        check(int(toggle_remember(dialog)) == 0, "TDM_CLICK_VERIFICATION failed")
        click_button(buttons, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "minimize should still execute when atomic replace fails")
        notice_ok = wait_until(lambda: "无法保存关闭偏好" in status_text(main) and "替换设置文件失败" in status_text(main) and "本次仍最小化到托盘" in status_text(main), 2.5)
        check(notice_ok is not None, f"write failure notice missing: {status_text(main)[:320]!r}")
        check(ui_path.read_bytes() == initial, "failed replace must preserve original ui.json bytes")
        check((os.stat(ui_path).st_file_attributes & stat.FILE_ATTRIBUTE_READONLY) != 0, "original read-only attribute should remain")
        check(list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"failed replace leaked temp files: {list_appdata_files(appdata)}")
        evidence = {"dialog": summary, "write_failure_status": status_text(main), "current_action_executed": True, "hidden_alive": True, "old_file_preserved": True, "temp_files_cleaned": True}

        user32.PostMessageW(main, WM_APP_TRAY, TRAY_U_ID, WM_LBUTTONDBLCLK)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "restore after write-failure fallback failed")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog2 = wait_dialog(proc.pid, proc)
        check(dialog2 is not None, "after failed remember save, next close must ask again")
        summary2, buttons2 = assert_dialog_default(dialog2, uia_snapshot(dialog2), "Off")
        evidence["memory_fallback_ask_dialog"] = summary2
        click_button(buttons2, "取消")
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "cancel after write-failure fallback failed")
        check(proc.poll() is None and visible(main), "window should stay after cancel")
        check(ui_path.read_bytes() == initial, "cancel must not alter read-only settings file")
        return evidence
    finally:
        stop_process(proc)
        try:
            os.chmod(ui_path, stat.S_IWRITE | stat.S_IREAD)
        except OSError:
            pass
        force_rmtree(appdata)


def scenario_tray_menu_show_from_hidden(exe):
    appdata = fresh_appdata("menu-show")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        settle = wait_refresh_settled(main)
        check("已刷新" in settle, f"initial refresh not settled: {settle[:160]!r}")
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "ask dialog missing before hidden-menu test")
        summary, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        click_button(buttons, "最小化到托盘")
        check(wait_until(lambda: not visible(main) and proc.poll() is None, 2.5), "could not hide to tray for menu-show test")
        check(tray_present(main), "tray icon missing while hidden before menu-show test")
        menu_choose_show_main(proc, main)
        check(wait_until(lambda: visible(main) and enabled(main), 2.5), "tray menu 显示主窗口 did not restore hidden window")
        check(proc.poll() is None, "process should stay alive after tray menu show")
        evidence = {"dialog": summary, "hidden_before_menu": True, "restored_by_menu_show": True, "process_alive": True}
        rc = menu_choose_exit(proc, main)
        check(rc == 0, f"tray menu Exit after show expected 0 got {rc}")
        check(wait_until(lambda: not tray_present(main), 3.0), "tray icon not removed after clean exit")
        evidence["exit_code"] = rc
        check(seeded_ui_unchanged(appdata), "show/exit menu commands without remember must not modify ui.json")
        evidence["ui_json_written"] = False
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_sent_tray_callbacks_immediately_pumped(exe):
    """回归：Shell 同步发送的托盘回调不能等其它消息“顺带”唤醒。

    修复前窗口过程只置 pending 标志；同步发送时 GetMessageW 不返回，左键恢复/右键菜单会一直搁置。
    这里用 --minimized-to-tray 启动隐藏主实例，等待刷新完成后仅同步发送一个托盘回调，
    不投递 WM_NULL 等唤醒消息，要求动作在 1 秒内发生。
    """
    evidence = {}
    appdata = fresh_appdata("sent-menu")
    proc = launch(exe, appdata, ("--minimized-to-tray",))
    try:
        main = find_main(proc)
        settle = wait_refresh_settled(main)
        check("已刷新" in settle, f"hidden startup refresh not settled: {settle[:160]!r}")
        check(not visible(main), "minimized-to-tray should start hidden")
        check(wait_until(lambda: tray_present(main), 2.0), "tray icon missing after hidden start")
        time.sleep(0.35)
        started = time.monotonic()
        send_tray_callback(main, WM_CONTEXTMENU)
        menu = wait_until(lambda: find_menu_window(proc.pid), 1.0)
        right_ms = round((time.monotonic() - started) * 1000.0, 2)
        check(menu is not None, "synchronously sent WM_CONTEXTMENU did not open tray menu within 1s")
        check(proc.poll() is None and bool(user32.IsWindow(menu)) and visible(menu), "sent-callback tray menu not alive/visible")
        evidence["sent_context_menu_ms"] = right_ms
        post_key(menu, VK_ESCAPE)
        check(wait_until(lambda: find_menu_window(proc.pid) is None, 2.0), "sent-callback tray menu did not close on Esc")
    finally:
        stop_process(proc)
        force_rmtree(appdata)
    appdata2 = fresh_appdata("sent-select")
    proc2 = launch(exe, appdata2, ("--minimized-to-tray",))
    try:
        main2 = find_main(proc2)
        settle2 = wait_refresh_settled(main2)
        check("已刷新" in settle2, f"hidden startup refresh not settled: {settle2[:160]!r}")
        check(not visible(main2), "minimized-to-tray should start hidden (left select)")
        check(wait_until(lambda: tray_present(main2), 2.0), "tray icon missing after hidden start (left select)")
        time.sleep(0.35)
        started = time.monotonic()
        send_tray_callback(main2, NIN_SELECT)
        check(wait_until(lambda: visible(main2) and enabled(main2), 1.0), "synchronously sent NIN_SELECT did not show main window within 1s")
        left_ms = round((time.monotonic() - started) * 1000.0, 2)
        check(proc2.poll() is None, "process should stay alive after sent NIN_SELECT")
        evidence["sent_select_ms"] = left_ms
        evidence["select_visible"] = True
        return evidence
    finally:
        stop_process(proc2)
        force_rmtree(appdata2)

def scenario_keyboard_cancel_paths(exe):
    appdata = fresh_appdata("keyboard-cancel")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        settle = wait_refresh_settled(main)
        check("已刷新" in settle, f"initial refresh not settled: {settle[:160]!r}")
        evidence = {}

        def send_dialog_key(vk):
            post_key(dialog, vk)

        # 主窗口 Esc：沿用原 intercept_key -> PostMessage(WM_CLOSE) -> 新契约下先弹询问对话框。
        check(user32.PostMessageW(main, 0x0100, 0x1B, 0) != 0, "PostMessage WM_KEYDOWN Esc failed")
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "main window Esc did not reach the v2 close dialog")
        summary, _ = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        check(not enabled(main), "owner disabled while Esc-opened dialog is active")
        send_dialog_key(VK_ESCAPE)
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "Esc in close dialog did not cancel")
        check(proc.poll() is None and visible(main), "Esc must return to the window without exiting")
        check(seeded_ui_unchanged(appdata), "Esc cancel must not modify ui.json")
        evidence["main_esc_then_dialog_esc"] = {"dialog": summary, "canceled": True, "alive": True, "ui_json_written": False}

        # 主窗口 Esc -> 对话框内真实 Enter：默认按钮为取消，因此保持窗口、不保存、不退出。
        user32.PostMessageW(main, 0x0100, 0x1B, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "second Esc did not open dialog")
        summary2, _ = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        send_dialog_key(VK_RETURN)
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "Enter on default (取消) button did not cancel")
        check(proc.poll() is None and visible(main), "default Enter must cancel rather than exit/hide")
        check(seeded_ui_unchanged(appdata), "default Enter cancel must not modify ui.json")
        evidence["default_button_enter_is_cancel"] = {"dialog": summary2, "canceled": True, "alive": True, "ui_json_written": False}

        # 主窗口 Esc -> 对话框标题栏关闭(X)：等同取消。
        user32.PostMessageW(main, 0x0100, 0x1B, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "third Esc did not open dialog")
        summary3, _ = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        user32.PostMessageW(dialog, WM_CLOSE, 0, 0)
        check(wait_until(lambda: not visible_dialogs(proc.pid) and enabled(main), 2.5), "closing dialog via title-bar X did not cancel")
        check(proc.poll() is None and visible(main), "X on close dialog must keep window visible/alive")
        check(seeded_ui_unchanged(appdata), "X cancel must not modify ui.json")
        evidence["dialog_titlebar_x_is_cancel"] = {"dialog": summary3, "canceled": True, "alive": True, "ui_json_written": False}

        # 收尾：对话框直接关闭（不勾记住）退出 0，临时 APPDATA 保持空。
        user32.PostMessageW(main, WM_CLOSE, 0, 0)
        dialog = wait_dialog(proc.pid, proc)
        check(dialog is not None, "cleanup dialog missing")
        _, buttons = assert_dialog_default(dialog, uia_snapshot(dialog), "Off")
        click_button(buttons, "直接关闭")
        try:
            rc = proc.wait(timeout=6)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("cleanup direct close did not exit")
        check(rc == 0, f"cleanup exit expected 0 got {rc}")
        evidence["cleanup_exit_code"] = rc
        evidence["appdata_files"] = list_appdata_files(appdata)
        check(evidence["appdata_files"] == ["WinWebDAV/ui.json"], f"cancel-only keyboard scenario must keep only the seeded ui.json: {evidence['appdata_files']}")
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_adaptive_resize_and_min_track(exe):
    """自适应窗口回归：可缩放样式、最小整窗跟踪尺寸、最小/放大时的控件自适应与页面可达性。"""
    appdata = fresh_appdata("adaptive-resize")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        wait_refresh_settled(main)
        check(proc.poll() is None and visible(main), "resize fixture window not ready")

        class MINMAXINFO(ctypes.Structure):
            _fields_ = [("ptReserved", wintypes.POINT), ("ptMaxSize", wintypes.POINT), ("ptMaxPosition", wintypes.POINT), ("ptMinTrackSize", wintypes.POINT), ("ptMaxTrackSize", wintypes.POINT)]

        u = user32
        u.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
        u.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
        u.MapWindowPoints.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.POINTER(wintypes.POINT), ctypes.c_uint]
        u.MoveWindow.argtypes = [wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.BOOL]
        u.GetDpiForWindow.argtypes = [wintypes.HWND]
        u.GetDpiForWindow.restype = wintypes.UINT

        dpi = int(u.GetDpiForWindow(main) or 96)
        dpi = dpi if dpi >= 48 else 96
        s = lambda dip: (dip * dpi + 48) // 96

        def client_size():
            rc = wintypes.RECT()
            u.GetClientRect(main, ctypes.byref(rc))
            return rc.right - rc.left, rc.bottom - rc.top

        def rel(cid):
            h = int(u.GetDlgItem(main, cid) or 0)
            check(h != 0 and visible(h), f"control {cid} missing/hidden")
            rc = wintypes.RECT()
            u.GetWindowRect(h, ctypes.byref(rc))
            pt = wintypes.POINT(rc.left, rc.top)
            u.MapWindowPoints(0, main, ctypes.byref(pt), 1)
            return pt.x, pt.y, rc.right - rc.left, rc.bottom - rc.top

        def inside(cw, ch, cid, name):
            x, y, w, h = rel(cid)
            check(x >= 0 and y >= 0 and x + w <= cw + 1 and y + h <= ch + 1, f"{name}: control {cid} outside client {cw}x{ch}: {(x, y, w, h)}")
            return w, h

        style = int(u.GetWindowLongPtrW(main, GWL_STYLE)) & 0xFFFFFFFF
        check((style & 0x00040000) != 0, "main window missing WS_THICKFRAME (not resizable)")
        check((style & 0x00010000) != 0, "main window missing WS_MAXIMIZEBOX")
        check((style & 0x00020000) != 0, "main window missing WS_MINIMIZEBOX")
        info = MINMAXINFO()
        u.SendMessageW(main, 0x0024, 0, ctypes.addressof(info))
        cw, ch = client_size()
        wr = wintypes.RECT()
        u.GetWindowRect(main, ctypes.byref(wr))
        overhead_w, overhead_h = (wr.right - wr.left) - cw, (wr.bottom - wr.top) - ch
        check(info.ptMinTrackSize.x == overhead_w + s(900), f"min track width {info.ptMinTrackSize.x} != frame {overhead_w}+{s(900)}")
        check(info.ptMinTrackSize.y == overhead_h + s(680), f"min track height {info.ptMinTrackSize.y} != frame {overhead_h}+{s(680)}")

        # 缩到最小允许整窗尺寸：客户区应等于 900×680 DIP；四页控件均在客户区内。
        u.MoveWindow(main, wr.left, wr.top, info.ptMinTrackSize.x, info.ptMinTrackSize.y, True)
        check(wait_until(lambda: abs(client_size()[0] - s(900)) <= 1 and abs(client_size()[1] - s(680)) <= 1, 2.0), f"minimum client not reached: {client_size()} expected {(s(900), s(680))}")
        cw, ch = client_size()
        url_min_w, _ = inside(cw, ch, 1009, "min home url")
        inside(cw, ch, 1014, "min connect")
        inside(cw, ch, 1016, "min global status")
        inside(cw, ch, 1238, "min manage profiles")
        # 已挂载
        nav_mount = int(u.GetDlgItem(main, 1202) or 0)
        check(nav_mount != 0, "nav mount id=1202 missing")
        u.SendMessageW(nav_mount, BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1001) or 0)), 2.0), "Mount page not visible after nav click")
        list_min_w, list_min_h = inside(cw, ch, 1001, "min drive list")
        inside(cw, ch, 1002, "min refresh")
        inside(cw, ch, 1003, "min disconnect")
        inside(cw, ch, 1004, "min open explorer")
        inside(cw, ch, 1242, "min mount inline status")
        # 设置
        u.SendMessageW(int(u.GetDlgItem(main, 1203) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1226) or 0)), 2.0), "Settings page not visible after nav click")
        for cid, name in ((1226, "language"), (1018, "mode"), (1017, "autostart"), (1230, "auto-connect"), (1237, "silent-start"), (1232, "cache edit"), (1250, "cache folder button"), (1233, "cache browse"), (1234, "cache reset"), (1243, "settings inline status")):
            inside(cw, ch, cid, f"min {name}")
        ex, _, ew, _ = rel(1232)
        fx, _, fw, fh = rel(1250)
        bx, _, bw, _ = rel(1233)
        rx, _, rw, _ = rel(1234)
        check(ex + ew <= fx and fx + fw <= bx and bx + bw <= rx and ew >= s(140), f"min settings cache row overlaps or too narrow: edit={(ex, ew)} folder={(fx, fw)} browse={(bx, bw)} reset={(rx, rw)}")
        check(fw == fh and s(28) <= fw <= s(36), f"cache folder button should be a compact square: {(fx, fw, fh)}")
        # 文件夹按钮保留 Windows 原生 BUTTON 样式：BS_ICON(0x40) 且非 BS_OWNERDRAW(0xF)，并已绑定图标句柄。
        fh_btn = int(u.GetDlgItem(main, 1250) or 0)
        fstyle = int(u.GetWindowLongPtrW(fh_btn, GWL_STYLE)) & 0xFFFFFFFF
        check((fstyle & 0xF) == 0 and (fstyle & 0x40) != 0, f"cache folder button is not native BS_ICON style: {hex(fstyle)}")
        icon = int(u.SendMessageW(fh_btn, 0x00F6, 1, 0))  # BM_GETIMAGE/IMAGE_ICON
        check(icon != 0, "cache folder button has no native folder icon")
        # 关于与许可：摘要 + 二级全文
        u.SendMessageW(int(u.GetDlgItem(main, 1204) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1117) or 0)), 2.0), "About summary not visible after nav click")
        inside(cw, ch, 1117, "min copyright")
        inside(cw, ch, 1118, "min license url")
        inside(cw, ch, 1239, "min license button")
        u.SendMessageW(int(u.GetDlgItem(main, 1239) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1223) or 0)), 2.0), "license secondary view not visible")
        detail_min_w, detail_min_h = inside(cw, ch, 1223, "min license detail")
        inside(cw, ch, 1240, "min license back")
        u.SendMessageW(int(u.GetDlgItem(main, 1240) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1239) or 0)), 2.0), "license back failed")

        # 放大到 1300×880 DIP 客户区：可伸展控件同步增大，底部状态栏贴底。
        u.MoveWindow(main, wr.left, wr.top, overhead_w + s(1300), overhead_h + s(880), True)
        check(wait_until(lambda: abs(client_size()[0] - s(1300)) <= 1 and abs(client_size()[1] - s(880)) <= 1, 2.0), f"grown client not reached: {client_size()} expected {(s(1300), s(880))}")
        cw, ch = client_size()
        u.SendMessageW(int(u.GetDlgItem(main, 1201) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1009) or 0)), 2.0), "Home page not visible after growing")
        url_big_w, _ = inside(cw, ch, 1009, "big home url")
        status_y = rel(1016)[1]
        check(url_big_w > url_min_w and status_y > s(680) - s(44), f"home did not adapt when grown: url {url_min_w}->{url_big_w}, status_y={status_y}")
        u.SendMessageW(int(u.GetDlgItem(main, 1202) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1001) or 0)), 2.0), "Mount page not visible after growing")
        list_big_w, list_big_h = inside(cw, ch, 1001, "big drive list")
        check(list_big_w > list_min_w and list_big_h > list_min_h, f"drive list did not grow: {list_min_w}x{list_min_h} -> {list_big_w}x{list_big_h}")
        u.SendMessageW(int(u.GetDlgItem(main, 1204) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1117) or 0)), 2.0), "About page not visible after growing")
        u.SendMessageW(int(u.GetDlgItem(main, 1239) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1223) or 0)), 2.0), "license view not visible after growing")
        detail_big_w, detail_big_h = inside(cw, ch, 1223, "big license detail")
        check(detail_big_w > detail_min_w and detail_big_h > detail_min_h, f"license detail did not grow: {detail_min_w}x{detail_min_h} -> {detail_big_w}x{detail_big_h}")
        evidence = {
            "dpi": dpi,
            "style_resizable": True,
            "min_track": [info.ptMinTrackSize.x, info.ptMinTrackSize.y],
            "min_client": [s(900), s(680)],
            "grown_client": [cw, ch],
            "home_url_w": [url_min_w, url_big_w],
            "drive_list": [list_min_w, list_min_h, list_big_w, list_big_h],
            "license_detail": [detail_min_w, detail_min_h, detail_big_w, detail_big_h],
            "global_status_y_at_grown": status_y,
        }
        return evidence
    finally:
        stop_process(proc)
        force_rmtree(appdata)


def scenario_z_order_cards_below_controls(exe):
    """回归：四页卡片背景必须处于同级 Z 序底部，所有可见控件不得被卡片遮挡。"""
    appdata = fresh_appdata("z-order")
    proc = launch(exe, appdata)
    try:
        main = find_main(proc)
        wait_refresh_settled(main)
        check(proc.poll() is None and visible(main), "z-order fixture window not ready")

        u = user32
        u.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
        u.GetDlgCtrlID.argtypes = [wintypes.HWND]
        u.GetDlgCtrlID.restype = ctypes.c_int
        u.GetWindow.argtypes = [wintypes.HWND, wintypes.UINT]
        u.GetWindow.restype = wintypes.HWND
        u.MapWindowPoints.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.POINTER(wintypes.POINT), wintypes.UINT]
        u.MapWindowPoints.restype = ctypes.c_int
        u.ChildWindowFromPointEx.argtypes = [wintypes.HWND, wintypes.POINT, wintypes.UINT]
        u.ChildWindowFromPointEx.restype = wintypes.HWND

        card_ids = (1102, 1103, 1224, 1236)  # 已挂载 / 连接 / 偏好 / 关于四张页面卡片
        gw_child, gw_hwndnext = 5, 2

        def cid(hwnd):
            return int(u.GetDlgCtrlID(hwnd))

        def z_order():
            out = []
            hwnd = u.GetWindow(main, gw_child)
            while hwnd:
                out.append(int(hwnd))
                hwnd = u.GetWindow(hwnd, gw_hwndnext)
            return out

        def rect_of(hwnd):
            rc = wintypes.RECT()
            u.GetWindowRect(hwnd, ctypes.byref(rc))
            return rc

        chain = z_order()
        check(len(chain) >= len(card_ids), "unexpected direct child count {0}".format(len(chain)))
        bottom = [cid(h) for h in chain[-len(card_ids):]]
        check(set(bottom) == set(card_ids), "bottom four Z-order siblings must be page cards {0}, got {1}".format(sorted(card_ids), bottom))
        cards = {cid(h) for h in chain if cid(h) in card_ids}
        check(cards == set(card_ids), "missing page card windows: {0}".format(sorted(cards)))

        def check_page(page_name, expected_card, required_ids):
            chain_now = z_order()
            visible_controls = {}
            for hwnd in chain_now:
                ident = cid(hwnd)
                if ident in card_ids or not visible(hwnd):
                    continue
                rc = rect_of(hwnd)
                if rc.right <= rc.left or rc.bottom <= rc.top:
                    continue
                visible_controls[hwnd] = ident
                cx = (rc.left + rc.right) // 2
                cy = (rc.top + rc.bottom) // 2
                # 1) 按同级 Z 序从顶到底找第一个覆盖中心的可见兄弟：必须就是该控件自身。
                top = None
                for sibling in chain_now:
                    if not visible(sibling):
                        continue
                    sr = rect_of(sibling)
                    if sr.left <= cx < sr.right and sr.top <= cy < sr.bottom:
                        top = sibling
                        break
                check(top == hwnd, "{0}: control {1} center is covered by higher sibling id={2}; z-order={3}".format(
                    page_name, ident, cid(top) if top else None,
                    [cid(x) for x in chain_now if visible(x)][:12]))
                # 2) 再做进程内命中测试（不受前台/遮挡窗口影响）：父窗口的 ChildWindowFromPointEx 必须返回该控件自身。
                pt = wintypes.POINT(cx, cy)
                u.MapWindowPoints(0, main, ctypes.byref(pt), 1)
                hit = int(u.ChildWindowFromPointEx(main, pt, 1) or 0)  # CWP_SKIPINVISIBLE
                check(hit == hwnd, "{0}: control {1} is not hit-testable at its center; hit id={2} class={3}".format(
                    page_name, ident, cid(hit) if hit else None, class_name(hit) if hit else None))
            card_hwnd = int(u.GetDlgItem(main, expected_card) or 0)
            check(card_hwnd != 0 and visible(card_hwnd), "{0}: expected page card {1} not visible".format(page_name, expected_card))
            visible_ids = sorted(visible_controls.values())
            for required in required_ids:
                check(required in visible_ids, "{0}: expected control {1} not visible; visible={2}".format(page_name, required, visible_ids))
            return len(visible_controls)

        pages = {}
        pages["home"] = check_page("home", 1103, (1009, 1014, 1016, 1238))
        u.SendMessageW(int(u.GetDlgItem(main, 1202) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1001) or 0)), 2.0), "Mount page not visible for z-order check")
        pages["mount"] = check_page("mount", 1102, (1001, 1002, 1003, 1004, 1242))
        u.SendMessageW(int(u.GetDlgItem(main, 1203) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1226) or 0)), 2.0), "Settings page not visible for z-order check")
        pages["settings"] = check_page("settings", 1224, (1226, 1018, 1017, 1230, 1237, 1232, 1233, 1234, 1243))
        u.SendMessageW(int(u.GetDlgItem(main, 1204) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1117) or 0)), 2.0), "About page not visible for z-order check")
        pages["about"] = check_page("about", 1236, (1117, 1118, 1119, 1120, 1239))
        u.SendMessageW(int(u.GetDlgItem(main, 1239) or 0), BM_CLICK, 0, 0)
        check(wait_until(lambda: visible(int(u.GetDlgItem(main, 1223) or 0)), 2.0), "license secondary view not visible for z-order check")
        pages["license"] = check_page("license", 1236, (1223, 1240))
        return {
            "cards": sorted(card_ids),
            "z_order_bottom_four": bottom,
            "visible_controls_checked": pages,
            "hit_test": "topmost visible sibling at every control center is the control itself; ChildWindowFromPointEx resolves to the control",
        }
    finally:
        stop_process(proc)
        force_rmtree(appdata)


SCENARIOS = [
    ("default_ask_cancel_minimize_direct_taskbar_created", scenario_default_ask_cancel_minimize_direct),
    ("keyboard_cancel_paths", scenario_keyboard_cancel_paths),
    ("tray_menu_show_from_hidden", scenario_tray_menu_show_from_hidden),
    ("sent_tray_callbacks_immediately_pumped", scenario_sent_tray_callbacks_immediately_pumped),
    ("remember_minimize_restore_ask_and_tray_exit", scenario_remember_minimize_restore_ask_and_tray_exit),
    ("remember_exit_across_restart", scenario_remember_exit_across_restart),
    ("corrupt_settings_fallback_and_repair", scenario_corrupt_settings_fallback),
    ("unavailable_appdata_fallback", scenario_unavailable_appdata),
    ("readonly_settings_file_fallback", scenario_readonly_settings_file),
    ("adaptive_resize_and_min_track", scenario_adaptive_resize_and_min_track),
    ("z_order_cards_below_controls", scenario_z_order_cards_below_controls),
]


def main(argv):
    parser = argparse.ArgumentParser(description="WinWebDAV v2 tray/close/ui.json isolated Win32 message probe")
    parser.add_argument("--exe", default=str(DEFAULT_EXE), help="path to WinWebDAV.exe (default: target/debug/WinWebDAV.exe)")
    parser.add_argument("--only", default="", help="comma-separated scenario name substrings to run")
    parser.add_argument("--debug", action="store_true", help="include python traceback for unexpected errors")
    args = parser.parse_args(argv)
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(json.dumps({"probe": "gui-tray-close", "result": "FAIL", "error": f"missing executable: {exe}"}, ensure_ascii=False))
        return 2
    if not UIA_HELPER.is_file():
        print(json.dumps({"probe": "gui-tray-close", "result": "FAIL", "error": f"missing helper: {UIA_HELPER}"}, ensure_ascii=False))
        return 2
    selected = [(name, fn) for name, fn in SCENARIOS if not args.only or any(token and token in name for token in args.only.split(","))]
    if not selected:
        print(json.dumps({"probe": "gui-tray-close", "result": "FAIL", "error": f"no scenario matches --only {args.only!r}"}, ensure_ascii=False))
        return 2
    results = []
    for name, fn in selected:
        started = time.monotonic()
        try:
            evidence = fn(exe)
            results.append({"scenario": name, "status": "passed", "seconds": round(time.monotonic() - started, 2), "evidence": evidence})
        except ProbeFailure as exc:
            results.append({"scenario": name, "status": "failed", "seconds": round(time.monotonic() - started, 2), "error": str(exc)})
        except Exception as exc:  # noqa: BLE001 - probe must report unexpected environment errors as failure JSON
            detail = f"{type(exc).__name__}: {exc}"
            if args.debug:
                detail += "\n" + traceback.format_exc()
            results.append({"scenario": name, "status": "failed", "seconds": round(time.monotonic() - started, 2), "error": detail})
    passed = sum(1 for item in results if item["status"] == "passed")
    report = {
        "probe": "gui-tray-close",
        "exe": str(exe),
        "isolation": "unique random temporary APPDATA per scenario; no real credentials/network mappings/registry writes; temporary dirs removed",
        "checks_note": "Win32 messages; native TaskDialog/menu receive targeted WM_KEYDOWN/WM_KEYUP only on their own isolated windows (no global keybd_event/SendInput, foreground-independent); TaskDialog checkbox/buttons read via read-only UI Automation",
        "total": len(results),
        "passed": passed,
        "failed": len(results) - passed,
        "result": "PASS" if passed == len(results) and results else "FAIL",
        "scenarios": results,
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if report["result"] == "PASS" else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
