#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV 单实例 / 双击快捷方式唤醒探针（Windows 原生 GUI 回归）。

只启动 --exe 指定的 WinWebDAV.exe，并为每次启动注入独立的临时 APPDATA 与
WINWEBDAV_DATA_DIR（ui.json 预置 close_action=exit）；不读取或修改真实用户配置，
不挂载网络驱动器，不写注册表。所有清理仅针对本探针启动的进程与临时目录。

验证场景：
  1. --minimized-to-tray 启动的主实例隐藏常驻（无 WS_EX_NOACTIVATE 以外的可见窗口）；
  2. 再次 --minimized-to-tray：不产生第二个常驻实例，也不把已隐藏主实例唤出；
  3. 普通启动（等价双击无参数快捷方式）：启动器进程以退出码 0 结束，主实例仍是
     原 PID 与原 HWND，窗口变为可见、去掉 WS_EX_NOACTIVATE 并成为前台窗口；
  4. 主窗口已可见时再次普通启动：仍复用同一主实例与窗口；
  5. 主窗口最小化到任务栏后普通启动：原窗口从最小化恢复并保持可见。

退出码：0=全部场景通过，1=有场景失败，2=找不到可执行文件。输出为 JSON。
"""
from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
DEFAULT_EXE = ROOT / "target" / "debug" / "WinWebDAV.exe"
WINDOW_CLASS = "WinWebDAV.MainWindow"
TEMP_PREFIX = "winwebdav-single-instance-probe-"

user32 = ctypes.WinDLL("user32", use_last_error=True)
EnumProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumWindows.argtypes = [EnumProc, wintypes.LPARAM]
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetClassNameW.restype = ctypes.c_int
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsWindowVisible.restype = wintypes.BOOL
user32.IsWindow.argtypes = [wintypes.HWND]
user32.IsWindow.restype = wintypes.BOOL
user32.GetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetWindowLongPtrW.restype = ctypes.c_ssize_t
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.PostMessageW.restype = wintypes.BOOL
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.ShowWindow.restype = wintypes.BOOL
user32.IsIconic.argtypes = [wintypes.HWND]
user32.IsIconic.restype = wintypes.BOOL
user32.GetForegroundWindow.restype = wintypes.HWND
user32.GetDlgItem.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetDlgItem.restype = wintypes.HWND
user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t

WM_CLOSE = 0x0010
WM_GETTEXT = 0x000D
WM_SYSCOMMAND = 0x0112
SC_MINIMIZE = 0xF020
SW_MINIMIZE = 6
GWL_EXSTYLE = -20
WS_EX_NOACTIVATE = 0x08000000
STATUS_EDIT_ID = 1016
FINAL_STATUS_MARKERS = ("列表已刷新", "已刷新网络驱动器", "刷新网络驱动器失败", "无法初始化核心服务")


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
        time.sleep(0.025)


def class_name(hwnd):
    buf = ctypes.create_unicode_buffer(256)
    length = user32.GetClassNameW(hwnd, buf, len(buf))
    return buf.value[:length]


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


def find_main(pid, timeout=10.0):
    def locate():
        for hwnd in top_windows(pid):
            if class_name(hwnd) == WINDOW_CLASS:
                return hwnd
        return None

    return wait_until(locate, timeout)


def visible(hwnd):
    return bool(user32.IsWindowVisible(hwnd))


def extended_style(hwnd):
    return int(user32.GetWindowLongPtrW(hwnd, GWL_EXSTYLE))


def status_text(hwnd):
    edit = user32.GetDlgItem(hwnd, STATUS_EDIT_ID)
    if not edit:
        return ""
    buf = ctypes.create_unicode_buffer(8192)
    user32.SendMessageW(edit, WM_GETTEXT, len(buf), ctypes.addressof(buf))
    return buf.value


def wait_refresh_settled(hwnd, timeout=8.0):
    wait_until(lambda: any(marker in status_text(hwnd) for marker in FINAL_STATUS_MARKERS), timeout)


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


def launch(exe, env, *args):
    return subprocess.Popen([str(exe), *args], env=env, cwd=str(ROOT))


def expect_launcher_exits(proc, timeout=6.0):
    try:
        rc = proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        raise ProbeFailure(f"handoff launcher pid={proc.pid} did not exit within {timeout}s (duplicate resident instance?)")
    check(rc == 0, f"handoff launcher pid={proc.pid} exited with rc={rc}, expected 0")


def force_rmtree(path):
    for _ in range(20):
        try:
            shutil.rmtree(path)
            if not path.exists():
                return True
        except OSError:
            pass
        time.sleep(0.05)
    return not path.exists()


def run_probe(exe):
    checks = []
    temp_root = Path(tempfile.mkdtemp(prefix=TEMP_PREFIX))
    data_dir = temp_root / "data"
    appdata_dir = temp_root / "appdata"
    data_dir.mkdir()
    appdata_dir.mkdir()
    # 预置隔离退出偏好：正常 WM_CLOSE 走安全退出，不弹出默认的“关闭时每次询问”对话框。
    (data_dir / "ui.json").write_text(json.dumps({
        "schema_version": 1,
        "close_action": "exit",
        "default_mount_mode": "winfsp",
        "language": "zh-CN",
        "auto_connect": False,
        "silent_start": False,
        "auto_remount": [],
    }), encoding="utf-8")
    env = dict(os.environ)
    env["APPDATA"] = str(appdata_dir)
    env["WINWEBDAV_DATA_DIR"] = str(data_dir)

    primary = None
    main_hwnd = None
    spare = []
    try:
        # 1. 隐藏常驻主实例。
        primary = launch(exe, env, "--minimized-to-tray")
        main_hwnd = find_main(primary.pid)
        check(main_hwnd is not None, f"primary pid={primary.pid} did not create the main window")
        wait_refresh_settled(main_hwnd)
        check(primary.poll() is None, "primary exited during startup")
        check(not visible(main_hwnd), "primary started with --minimized-to-tray but its window is visible")
        check(bool(extended_style(main_hwnd) & WS_EX_NOACTIVATE), "hidden primary lost WS_EX_NOACTIVATE before activation")
        checks.append({"case": "primary_hidden_in_tray", "pass": True, "pid": primary.pid})

        # 2. 重复的隐藏启动（如开机自启与手动启动重叠）：不弹第二个实例，也不唤出隐藏主实例。
        duplicate_hidden = launch(exe, env, "--minimized-to-tray")
        expect_launcher_exits(duplicate_hidden)
        check(primary.poll() is None, "primary exited after a duplicate --minimized-to-tray launch")
        check(user32.IsWindow(main_hwnd) and not visible(main_hwnd), "duplicate --minimized-to-tray changed hidden primary window visibility")
        checks.append({"case": "duplicate_minimized_is_noop", "pass": True, "launcher_rc": duplicate_hidden.returncode})
        checks.append({"case": "still_only_primary_instance", "pass": True})

        # 3. 普通启动（等价双击快捷方式）：第二进程退出，原主实例的窗口显示并前置。
        normal = launch(exe, env)
        spare.append(normal)
        expect_launcher_exits(normal)
        spare.remove(normal)
        check(primary.poll() is None, "primary exited instead of showing its window")
        check(wait_until(lambda: visible(main_hwnd), 4.0), "existing primary window was not shown after normal relaunch")
        check(bool(extended_style(main_hwnd) & WS_EX_NOACTIVATE) is False, "WS_EX_NOACTIVATE was not cleared before showing the window")
        check(user32.IsWindow(main_hwnd) and find_main(primary.pid, 1.0) == main_hwnd, "primary window handle changed during activation")
        foreground = wait_until(lambda: user32.GetForegroundWindow() == main_hwnd, 3.0)
        checks.append({"case": "normal_relaunch_shows_existing_window", "pass": True, "pid": primary.pid, "hwnd": main_hwnd, "foreground": bool(foreground)})
        check(foreground, f"activated primary window did not become the foreground window (main={main_hwnd}, foreground={int(user32.GetForegroundWindow() or 0)})")

        # 4. 已可见时再次普通启动：仍复用同一进程与同一窗口。
        again = launch(exe, env)
        spare.append(again)
        expect_launcher_exits(again)
        spare.remove(again)
        check(primary.poll() is None, "primary exited after an already-visible relaunch")
        check(user32.IsWindow(main_hwnd) and visible(main_hwnd), "primary window disappeared after an already-visible relaunch")
        check(find_main(primary.pid, 1.0) == main_hwnd, "an already-visible relaunch created or selected another main window")
        checks.append({"case": "visible_relaunch_reuses_same_window", "pass": True, "pid": primary.pid, "hwnd": main_hwnd})

        # 5. 最小化到任务栏后普通启动：恢复原窗口。
        # 主窗口成为前台后，从后台探针进程调用 ShowWindow(SW_MINIMIZE) 可能受前台锁限制；
        # 改投递真实的系统菜单最小化命令（等价用户点击最小化按钮），必要时再退回 ShowWindow。
        user32.PostMessageW(main_hwnd, WM_SYSCOMMAND, SC_MINIMIZE, 0)
        if not wait_until(lambda: bool(user32.IsIconic(main_hwnd)), 1.0):
            user32.ShowWindow(main_hwnd, SW_MINIMIZE)
            wait_until(lambda: bool(user32.IsIconic(main_hwnd)), 1.0)
        check(bool(user32.IsIconic(main_hwnd)), "probe could not minimize the primary window for the restore case")
        restore = launch(exe, env)
        spare.append(restore)
        expect_launcher_exits(restore)
        spare.remove(restore)
        check(primary.poll() is None, "primary exited after relaunch while minimized")
        check(wait_until(lambda: visible(main_hwnd) and not user32.IsIconic(main_hwnd), 4.0), "existing primary window was not restored from minimized state")
        check(find_main(primary.pid, 1.0) == main_hwnd, "restore changed the primary window handle")
        foreground = wait_until(lambda: user32.GetForegroundWindow() == main_hwnd, 3.0)
        checks.append({"case": "minimized_relaunch_restores_existing_window", "pass": True, "pid": primary.pid, "hwnd": main_hwnd, "foreground": bool(foreground)})
        check(foreground, f"restored primary window did not become the foreground window (main={main_hwnd}, foreground={int(user32.GetForegroundWindow() or 0)})")

        # 正常收尾：预置 close_action=exit，关主窗口应走统一安全退出并释放单实例互斥体。
        user32.PostMessageW(main_hwnd, WM_CLOSE, 0, 0)
        try:
            rc = primary.wait(timeout=8.0)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("primary did not exit after WM_CLOSE with isolated close_action=exit")
        check(rc == 0, f"primary graceful exit rc={rc}, expected 0")
        main_hwnd = None
        checks.append({"case": "isolated_primary_graceful_exit", "pass": True})
        return {"ok": True, "exe": str(exe), "checks": checks}
    finally:
        for proc in spare:
            stop_process(proc)
        if primary is not None and primary.poll() is None:
            if main_hwnd and user32.IsWindow(main_hwnd):
                user32.PostMessageW(main_hwnd, WM_CLOSE, 0, 0)
                try:
                    primary.wait(timeout=5.0)
                except subprocess.TimeoutExpired:
                    pass
            stop_process(primary)
        force_rmtree(temp_root)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", default=str(DEFAULT_EXE), help="WinWebDAV.exe to probe (default: target/debug/WinWebDAV.exe)")
    parser.add_argument("--evidence-file", default=None, help="optionally also write the JSON result to this file")
    args = parser.parse_args()
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(json.dumps({"ok": False, "error": f"executable not found: {exe}"}, ensure_ascii=False))
        return 2
    try:
        result = run_probe(exe)
        rc = 0
    except Exception as error:
        result = {"ok": False, "exe": str(exe), "error": f"{type(error).__name__}: {error}"}
        if not isinstance(error, ProbeFailure):
            result["traceback"] = traceback.format_exc()
        rc = 1
    text = json.dumps(result, ensure_ascii=False, indent=2)
    print(text)
    if args.evidence_file:
        Path(args.evidence_file).write_text(text + "\n", encoding="utf-8")
    return rc


if __name__ == "__main__":
    sys.exit(main())
