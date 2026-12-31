#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV v2 t6 探针：--minimized-to-tray、自启复选框只读回显、5C 资格与记录清理。

安全边界（队长 t6 裁决④）：
  * 不写当前用户真实 HKCU Run：仅用 winreg.KEY_READ 读取一次真实值用于核对复选框回显与前后不变；
    从不点击自启复选框，真实 Reg* 写/删只由正式 UI 动作触发，由 Rust 单测的内存假实现与自建私有测试子键验证。
  * 每个场景使用唯一随机临时 APPDATA；DPAPI 夹具只用明文哑密码 "fixture-only-not-real-credential"，
    仅加密到隔离临时目录，不涉及真实账号/真实服务/真实网络映射；结束删除自己创建的全部内容。
  * 5C 自动阶段只放入：缺失配置、无保存密码配置、明文 HTTP 配置、以及 mode=winfsp 的合格配置。
    前三种在挂载前被拒绝/清理；mode=winfsp 在过渡版本只报告未接线，绝不调用 WebClient。因此本探针不触发任何真实挂载调用。
"""
from __future__ import annotations

import ctypes
import json
import os
import subprocess
import sys
import time
import winreg
from ctypes import wintypes
from pathlib import Path

sys.dont_write_bytecode = True  # 不在 tools/ 留下 __pycache__
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gui_tray_close_probe as base  # noqa: E402

ROOT = base.ROOT
DEFAULT_EXE = base.DEFAULT_EXE
RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
RUN_VALUE = "WinWebDAV"
CHECK_ID = 1017
CHECK_LABEL = "登录 Windows 后自动启动"
BM_GETCHECK = 0x00F0
BST_CHECKED = 1
GWL_STYLE = -16
WS_VISIBLE = 0x10000000
AUTO_MARKERS = ("自动重挂结束", "自动重挂完成", "自动重挂：没有")
FAKE_PASSWORD = b"fixture-only-not-real-credential"


class ProbeFailure(Exception):
    pass


def check(condition, message):
    if not condition:
        raise ProbeFailure(message)


def read_run_value_readonly():
    """只读当前用户真实 Run 的 WinWebDAV 值；返回 (type, data) 或 None。绝不写。"""
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_READ) as key:
            try:
                value_type, data = winreg.QueryValueEx(key, RUN_VALUE)
                return (value_type, data)
            except FileNotFoundError:
                return None
    except FileNotFoundError:
        return None


def run_state(exe, observed):
    if observed is None:
        return "absent"
    value_type, data = observed
    expected_exe = str(exe)
    if value_type == winreg.REG_SZ and isinstance(data, str) and data.startswith('"'):
        rest = data[1:]
        if '"' in rest:
            path, args = rest.split('"', 1)
            if args == " --minimized-to-tray" and path.lower() == expected_exe.lower():
                return "matches_current_exe"
    return "other_present"


def launch(exe, appdata, args):
    env = dict(os.environ)
    if appdata is None:
        env.pop("APPDATA", None)
        env.pop("WINWEBDAV_DATA_DIR", None)
    else:
        env["APPDATA"] = str(appdata)
        # 隔离数据目录，避免读写真实安装目录 data/ 或真实 %APPDATA%；也不生成 storage.json 定位文件。
        env["WINWEBDAV_DATA_DIR"] = str(Path(appdata) / "WinWebDAV")
        # 当前产品默认关闭静默启动（silent_start 缺省 false），手动启动显示主窗口。
        # 仍为需要显示窗口的场景预置显式基线设置；各场景自行写入的 ui.json（损坏/夹具/自动重挂）已存在时不会被覆盖。
        base.seed_visible_settings(appdata)
    return subprocess.Popen([str(exe), *args], env=env, cwd=str(ROOT))


def fresh(tag):
    return Path(base.tempfile.mkdtemp(prefix=f"winwebdav-t6-probe-{tag}-"))


def wait_settled(main, timeout=10.0):
    markers = base.FINAL_STATUS_MARKERS + AUTO_MARKERS
    base.wait_until(lambda: any(marker in base.status_text(main) for marker in markers), timeout)
    return base.status_text(main)


def checkbox_info(main):
    hwnd = int(base.user32.GetDlgItem(main, CHECK_ID) or 0)
    check(hwnd != 0, "autostart checkbox control id=1017 missing")
    style = int(base.user32.GetWindowLongPtrW(hwnd, GWL_STYLE)) & 0xFFFFFFFF
    checked = int(base.user32.SendMessageW(hwnd, BM_GETCHECK, 0, 0)) == BST_CHECKED
    return {
        "hwnd": hwnd,
        "text": base.ctrl_text(hwnd),
        "visible": base.visible(hwnd),
        "enabled": base.enabled(hwnd),
        "style": hex(style),
        "checked": checked,
        "tabstop": bool(style & 0x00010000),
        "auto_checkbox": (style & 0x0F) == 0x03,
    }


def message_loop_responsive(hwnd):
    result = ctypes.c_size_t(0)
    return bool(base.user32.SendMessageTimeoutW(hwnd, base.WM_NULL, 0, 0, base.SMTO_ABORTIFHUNG, 1500, ctypes.byref(result)))


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def read_ui(appdata):
    path = Path(appdata) / "WinWebDAV" / "ui.json"
    return json.loads(path.read_text(encoding="utf-8")), path.read_bytes()


class DATA_BLOB(ctypes.Structure):
    _fields_ = [("cbData", wintypes.DWORD), ("pbData", ctypes.POINTER(ctypes.c_ubyte))]


crypt32 = ctypes.WinDLL("crypt32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
crypt32.CryptProtectData.argtypes = [ctypes.POINTER(DATA_BLOB), wintypes.LPCWSTR, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(DATA_BLOB)]
crypt32.CryptProtectData.restype = wintypes.BOOL
kernel32.LocalFree.argtypes = [ctypes.c_void_p]
kernel32.LocalFree.restype = ctypes.c_void_p


def dpapi_protect_current_user(data: bytes) -> bytes:
    """仅用当前用户 DPAPI 加密探针自造的哑密码，供隔离 APPDATA 中的假配置使用。"""
    buffer = (ctypes.c_ubyte * len(data)).from_buffer_copy(data)
    source = DATA_BLOB(len(data), ctypes.cast(buffer, ctypes.POINTER(ctypes.c_ubyte)))
    target = DATA_BLOB(0, None)
    ok = crypt32.CryptProtectData(ctypes.byref(source), None, None, None, None, 0x01, ctypes.byref(target))
    check(bool(ok), f"CryptProtectData failed win32={ctypes.get_last_error()}")
    try:
        return ctypes.string_at(target.pbData, target.cbData)
    finally:
        if target.pbData:
            kernel32.LocalFree(ctypes.cast(target.pbData, ctypes.c_void_p))


ID_WINFSP = "p_0000000000000001"
ID_OK_BUT_NOT_LISTED = "p_0000000000000002"
ID_MISSING = "p_0000000000000009"
ID_NOSAVED = "p_0000000000000003"
ID_HTTP = "p_0000000000000004"


def install_fixture(appdata):
    """写入隔离的假配置：只有哑用户名/哑密码的 DPAPI 夹具与 .invalid 域名，不触网。"""
    data_dir = Path(appdata) / "WinWebDAV"
    secrets = data_dir / "secrets"
    secrets.mkdir(parents=True, exist_ok=True)
    profiles = [
        {"id": ID_WINFSP, "name": "虚拟盘夹具", "url": "https://dav.invalid/winfsp", "drive": "auto", "username": "fixture-user"},
        {"id": ID_OK_BUT_NOT_LISTED, "name": "未列入自动重挂", "url": "https://dav.invalid/not-listed", "drive": "auto", "username": "fixture-user"},
        {"id": ID_NOSAVED, "name": "未保存密码夹具", "url": "https://dav.invalid/nosaved", "drive": "auto", "username": "fixture-user"},
        {"id": ID_HTTP, "name": "明文夹具", "url": "http://dav.invalid/plain", "drive": "auto", "username": "fixture-user"},
    ]
    config_bytes = (json.dumps({"schema_version": 1, "profiles": profiles}, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    (data_dir / "config.json").write_bytes(config_bytes)
    blob = dpapi_protect_current_user(FAKE_PASSWORD)
    (secrets / f"{ID_WINFSP}.dpapi").write_bytes(blob)
    (secrets / f"{ID_HTTP}.dpapi").write_bytes(blob)
    return config_bytes, blob


def scenario_normal_checkbox_readonly(exe, registry_before):
    appdata = fresh("normal")
    proc = launch(exe, appdata, [])
    try:
        main = base.find_main(proc)
        status = wait_settled(main)
        check(proc.poll() is None and base.visible(main) and base.enabled(main), "normal startup should show enabled main window")
        check("已刷新" in status, f"normal refresh did not settle: {status[:200]!r}")
        check("自动重挂" not in status, f"normal startup must not trigger 5C: {status[:200]!r}")
        # 四页改版：自启复选框只位于“设置”页。先确认首页隐藏它，再真实点击导航“设置”(1203) 后验证原断言。
        check(not checkbox_info(main)["visible"], "autostart checkbox must be hidden on Home page")
        nav_settings = int(base.user32.GetDlgItem(main, 1203) or 0)
        check(nav_settings != 0, "nav Settings button id=1203 missing")
        base.user32.SendMessageW(nav_settings, base.BM_CLICK, 0, 0)
        check(base.wait_until(lambda: checkbox_info(main)["visible"], 2.0), "autostart checkbox did not become visible after real Settings nav click")
        info = checkbox_info(main)
        check(info["text"] == CHECK_LABEL, f"autostart checkbox label mismatch: {info['text']!r}")
        check(info["visible"] and info["enabled"] and info["tabstop"] and info["auto_checkbox"], f"autostart checkbox style/state unexpected: {info}")
        expected = run_state(exe, registry_before) == "matches_current_exe"
        state = run_state(exe, registry_before)
        if state == "absent":
            check(not info["checked"], "default autostart checkbox must be unchecked when Run value is absent")
        else:
            check(info["checked"] == expected, f"checkbox should reflect exact current Run value (state={state})")
        evidence = {"checkbox": {k: info[k] for k in ("text", "visible", "enabled", "tabstop", "auto_checkbox", "checked", "style")}, "real_run_observed": state, "status": status}
        check(read_run_value_readonly() == registry_before, "normal startup/refresh must not write real HKCU Run")
        check(base.seeded_ui_unchanged(appdata), "normal read-only startup must not modify the seeded ui.json")
        check(base.list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"normal startup wrote unexpected files: {base.list_appdata_files(appdata)}")
        evidence["appdata_files_before_exit"] = ["WinWebDAV/ui.json"]
        # 收尾：默认 ask 对话框直接关闭，不写 ui.json/Run。
        base.user32.PostMessageW(main, base.WM_CLOSE, 0, 0)
        dialog = base.wait_dialog(proc.pid, proc)
        check(dialog is not None, "close dialog missing on normal startup")
        _, buttons = base.assert_dialog_default(dialog, base.uia_snapshot(dialog), "Off")
        base.click_button(buttons, "直接关闭")
        rc = proc.wait(timeout=6)
        check(rc == 0, f"normal cleanup exit expected 0 got {rc}")
        evidence["exit_code"] = rc
        evidence["appdata_files_after_exit"] = base.list_appdata_files(appdata)
        check(evidence["appdata_files_after_exit"] == ["WinWebDAV/ui.json"] and base.seeded_ui_unchanged(appdata), "normal exit without auto records must not modify ui.json")
        check(read_run_value_readonly() == registry_before, "normal UI close must not write real HKCU Run")
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def scenario_minimized_hidden_restore(exe, registry_before):
    appdata = fresh("minimized")
    proc = launch(exe, appdata, ["--minimized-to-tray"])
    try:
        main = base.find_main(proc)
        status = wait_settled(main)
        check("已刷新" in status, f"minimized start without auto records should refresh: {status[:200]!r}")
        check(proc.poll() is None and bool(base.user32.IsWindow(main)), "minimized process/window must stay alive")
        check(not base.visible(main), "main window must not be visible with --minimized-to-tray")
        style = int(base.user32.GetWindowLongPtrW(main, GWL_STYLE)) & 0xFFFFFFFF
        check((style & WS_VISIBLE) == 0, "hidden start must not have WS_VISIBLE")
        check(base.tray_present(main), "tray icon must be registered for hidden start")
        base.user32.GetForegroundWindow.restype = wintypes.HWND
        check(int(base.user32.GetForegroundWindow() or 0) != main, "hidden-start main window must not be activated to foreground")
        check(message_loop_responsive(main), "hidden start message loop not responsive")
        check(not base.visible_dialogs(proc.pid), "hidden start must not show blocking dialogs")
        check(base.list_appdata_files(appdata) == ["WinWebDAV/ui.json"] and base.seeded_ui_unchanged(appdata), f"hidden start without records wrote unexpected files: {base.list_appdata_files(appdata)}")
        check("自动重挂" not in status, "empty records should not start 5C")
        evidence = {"hidden": True, "ws_visible": False, "tray_icon_present": True, "responsive": True, "status": status}
        # 双击托盘回调恢复（定向投递到主窗口的托盘回调消息）。
        base.user32.PostMessageW(main, base.WM_APP_TRAY, 1, base.WM_LBUTTONDBLCLK)
        check(base.wait_until(lambda: base.visible(main) and base.enabled(main), 2.5), "tray double-click did not restore minimized start")
        check(proc.poll() is None, "restored process must stay alive")
        evidence["restored_visible"] = True
        # 恢复后仍按原 close_action=ask 弹原生对话框；取消保持窗口。
        base.user32.PostMessageW(main, base.WM_CLOSE, 0, 0)
        dialog = base.wait_dialog(proc.pid, proc)
        check(dialog is not None, "--minimized-to-tray must not change close_action=ask behavior after restore")
        summary, buttons = base.assert_dialog_default(dialog, base.uia_snapshot(dialog), "Off")
        base.click_button(buttons, "取消")
        check(base.wait_until(lambda: not base.visible_dialogs(proc.pid) and base.enabled(main), 2.5), "cancel after hidden-start restore failed")
        check(proc.poll() is None and base.visible(main), "cancel should keep restored window alive")
        evidence["close_dialog_after_restore"] = summary
        # 托盘菜单退出：统一安全退出 0；没有记录不写 ui.json。
        rc = base.menu_choose_exit(proc, main)
        check(rc == 0, f"tray menu exit after minimized start expected 0 got {rc}")
        check(base.wait_until(lambda: not base.tray_present(main), 3.0), "tray icon not removed after hidden-start exit")
        check(base.list_appdata_files(appdata) == ["WinWebDAV/ui.json"] and base.seeded_ui_unchanged(appdata), "hidden-start clean exit without records must not modify ui.json")
        check(read_run_value_readonly() == registry_before, "--minimized-to-tray must not write real HKCU Run")
        evidence["tray_exit_code"] = rc
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def scenario_normal_start_no_5c_then_exit_clears(exe, registry_before):
    appdata = fresh("normal-records")
    original_settings = {
        "schema_version": 1,
        "close_action": "ask",
        "default_mount_mode": "webclient",
        "language": "zh-CN",
        "auto_connect": False,
        "silent_start": False,
        "auto_remount": [
            {"profile_id": ID_OK_BUT_NOT_LISTED, "mode": "webclient"},
            {"profile_id": ID_WINFSP, "mode": "winfsp"},
        ],
    }
    write_json(Path(appdata) / "WinWebDAV" / "ui.json", original_settings)
    original_bytes = (Path(appdata) / "WinWebDAV" / "ui.json").read_bytes()
    proc = launch(exe, appdata, [])
    try:
        main = base.find_main(proc)
        status = wait_settled(main)
        check(base.visible(main) and proc.poll() is None, "normal startup with saved records should show main window")
        check("已刷新" in status and "自动重挂" not in status, f"normal startup with records must not run 5C: {status[:200]!r}")
        time.sleep(0.4)
        check((Path(appdata) / "WinWebDAV" / "ui.json").read_bytes() == original_bytes, "normal startup must not clear or rewrite auto_remount before explicit exit")
        check(not (Path(appdata) / "WinWebDAV" / "mounts.json").exists(), "normal startup must not mount anything")
        evidence = {"status": status, "records_unchanged_after_startup": True, "mounts_json_created": False}
        # 显式直接关闭（不记住）：clean exit 后清空全部 auto_remount，保留其它字段。
        base.user32.PostMessageW(main, base.WM_CLOSE, 0, 0)
        dialog = base.wait_dialog(proc.pid, proc)
        check(dialog is not None, "close dialog missing for explicit exit record cleanup")
        _, buttons = base.assert_dialog_default(dialog, base.uia_snapshot(dialog), "Off")
        base.click_button(buttons, "直接关闭")
        rc = proc.wait(timeout=6)
        check(rc == 0, f"explicit exit expected 0 got {rc}")
        saved, raw = read_ui(appdata)
        check(saved["auto_remount"] == [], f"clean explicit exit must clear auto_remount: {saved}")
        check(saved["close_action"] == "ask" and saved["default_mount_mode"] == "webclient" and saved["schema_version"] == 1, f"exit cleanup must preserve other ui.json fields: {saved}")
        check(list((Path(appdata) / "WinWebDAV").iterdir()) == [Path(appdata) / "WinWebDAV" / "ui.json"], "unexpected temp/state files after exit cleanup")
        check(base.list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"unexpected APPDATA files: {base.list_appdata_files(appdata)}")
        check(read_run_value_readonly() == registry_before, "explicit normal exit must not write real HKCU Run")
        evidence["after_clean_exit"] = {"exit_code": rc, "auto_remount": saved["auto_remount"], "close_action": saved["close_action"], "default_mount_mode": saved["default_mount_mode"], "ui_json_rewritten_without_temp_leftovers": True}
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def scenario_minimized_5c_qualification_winfsp_retained(exe, registry_before):
    appdata = fresh("auto-qualify")
    config_bytes, dpapi_blob = install_fixture(appdata)
    original_settings = {
        "schema_version": 1,
        "close_action": "ask",
        "default_mount_mode": "winfsp",
        "language": "zh-CN",
        # 当前产品仅在 auto_connect=true 时启动 5C 自动重挂；这里显式开启 silent_start 以验证隐藏启动下的重挂。
        "auto_connect": True,
        "silent_start": True,
        "auto_remount": [
            {"profile_id": ID_WINFSP, "mode": "winfsp"},
            {"profile_id": ID_MISSING, "mode": "webclient"},
            {"profile_id": ID_NOSAVED, "mode": "webclient"},
            {"profile_id": ID_HTTP, "mode": "winfsp"},
        ],
    }
    ui_path = Path(appdata) / "WinWebDAV" / "ui.json"
    write_json(ui_path, original_settings)
    proc = launch(exe, appdata, ["--minimized-to-tray"])
    try:
        main = base.find_main(proc)
        status = wait_settled(main, 12.0)
        check("自动重挂结束" in status, f"5C background phase did not report: {status[:400]!r}")
        check(proc.poll() is None and not base.visible(main), "after 5C failure process must stay alive hidden in tray")
        check(base.tray_present(main) and message_loop_responsive(main), "tray/message loop must remain available after 5C failures")
        check(not base.visible_dialogs(proc.pid), "5C failures must not open blocking dialogs")
        for needle in [
            "成功 0 个",
            "跳过并清理 3 个",
            "失败 1 个",
            # t7：WinFsp 条目已真实调用 core mount_v2，不再有“尚未接入”文案；
            # 夹具 URL dav.invalid 的真实预检失败按稳定错误码非阻塞报告并保留记录，绝不回退 WebClient。
            "自动重挂“虚拟盘夹具”失败（WinFsp）：挂载失败：",
            "记录已保留",
            "配置已不存在",
            "未保存密码，不会自动重挂",
            "明文 HTTP 配置不会自动重挂，请手动连接并确认风险",
        ]:
            check(needle in status, f"5C status missing {needle!r}: {status}")
        check("尚未接入" not in status, f"obsolete not-wired text must be gone: {status}")
        check("已自动重挂" not in status, "fixture must not report any successful mount")
        check(
            any(code in status for code in ("（NETWORK_ERROR）", "（MOUNT_FAILED）", "（WINFS_UNAVAILABLE）")),
            f"WinFsp auto-remount failure must carry a stable real error code: {status[:500]!r}",
        )
        saved, raw_after = read_ui(appdata)
        check(saved["auto_remount"] == [{"profile_id": ID_WINFSP, "mode": "winfsp"}], f"only eligible-but-failed winfsp record must remain: {saved['auto_remount']}")
        check(saved["close_action"] == "ask" and saved["default_mount_mode"] == "winfsp" and saved["schema_version"] == 1, f"5C cleanup must preserve other ui.json fields: {saved}")
        check(sorted(base.list_appdata_files(appdata)) == ["WinWebDAV/config.json", "WinWebDAV/secrets/p_0000000000000001.dpapi", "WinWebDAV/secrets/p_0000000000000004.dpapi", "WinWebDAV/ui.json"], f"unexpected files after auto phase: {base.list_appdata_files(appdata)}")
        check(not (Path(appdata) / "WinWebDAV" / "mounts.json").exists(), "failed WinFsp auto attempt, removed HTTP/missing entries must not create mounts.json or mount anything")
        check((Path(appdata) / "WinWebDAV" / "config.json").read_bytes() == config_bytes, "5C must not modify config.json")
        evidence = {"status": status, "remaining_auto_remount": saved["auto_remount"], "hidden_alive": True, "tray_icon_present": True, "no_blocking_dialog": True, "mounts_json_created": False, "config_unchanged": True}

        # 托盘菜单退出：auto_connect=true 时 clean exit 保留剩余重挂记录供下次启动使用，退出 0。
        rc = base.menu_choose_exit(proc, main)
        check(rc == 0, f"tray exit after failed auto phase expected 0 got {rc}")
        check(base.wait_until(lambda: not base.tray_present(main), 3.0), "tray icon not removed after tray exit with auto records")
        final_settings, _ = read_ui(appdata)
        check(final_settings["auto_remount"] == [{"profile_id": ID_WINFSP, "mode": "winfsp"}], f"auto_connect=true must retain remaining auto record on clean exit: {final_settings}")
        check(final_settings["close_action"] == "ask" and final_settings["default_mount_mode"] == "winfsp" and final_settings["auto_connect"] is True, "tray exit cleanup must preserve close_action/default_mount_mode/auto_connect")
        temp_files = [p.name for p in (Path(appdata) / "WinWebDAV").iterdir() if p.name.startswith(".ui.json.tmp")]
        check(temp_files == [], f"temporary ui.json files left behind: {temp_files}")
        check(read_run_value_readonly() == registry_before, "5C/exit must not write real HKCU Run")
        evidence["after_tray_exit"] = {"exit_code": rc, "auto_remount": final_settings["auto_remount"], "close_action": final_settings["close_action"], "default_mount_mode": final_settings["default_mount_mode"]}
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def scenario_minimized_invalid_settings_no_auto(exe, registry_before):
    appdata = fresh("invalid-min")
    ui_path = Path(appdata) / "WinWebDAV" / "ui.json"
    ui_path.parent.mkdir(parents=True, exist_ok=True)
    corrupt = b'{"schema_version":1,"close_action":"exit","auto_remount":[{"profile_id":"p_0000000000000001","mode":"winfsp"},BROKEN'
    ui_path.write_bytes(corrupt)
    proc = launch(exe, appdata, ["--minimized-to-tray"])
    try:
        main = base.find_main(proc)
        status = wait_settled(main)
        check("ui.json 无效" in status and "已刷新" in status, f"invalid settings notice missing on minimized start: {status[:300]!r}")
        check(not any(marker in status for marker in AUTO_MARKERS), f"invalid ui.json must not run 5C: {status[:300]!r}")
        check("不自动重挂任何盘符" in status, f"invalid ui.json notice should explain auto_remount defaults: {status[:300]!r}")
        check(proc.poll() is None and not base.visible(main) and base.tray_present(main), "invalid settings should still leave tray-only process alive")
        check(ui_path.read_bytes() == corrupt, "invalid ui.json must not be rewritten by minimized load/auto decision")
        check(base.list_appdata_files(appdata) == ["WinWebDAV/ui.json"], f"unexpected files: {base.list_appdata_files(appdata)}")
        check(read_run_value_readonly() == registry_before, "invalid settings start must not write real HKCU Run")
        evidence = {"status": status, "hidden_alive": True, "tray_icon_present": True, "auto_phase_not_started": True, "corrupt_ui_json_unchanged": True}
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def scenario_session_end_preserves_records(exe, registry_before):
    appdata = fresh("session-end")
    original_settings = {
        "schema_version": 1,
        "close_action": "ask",
        "default_mount_mode": "winfsp",
        "language": "zh-CN",
        "auto_connect": False,
        "silent_start": False,
        "auto_remount": [
            {"profile_id": ID_OK_BUT_NOT_LISTED, "mode": "webclient"},
            {"profile_id": ID_WINFSP, "mode": "winfsp"},
        ],
    }
    ui_path = Path(appdata) / "WinWebDAV" / "ui.json"
    write_json(ui_path, original_settings)
    original_bytes = ui_path.read_bytes()
    proc = launch(exe, appdata, [])
    try:
        main = base.find_main(proc)
        status = wait_settled(main)
        check(base.visible(main) and proc.poll() is None, "session-end fixture should start visible")
        check("已刷新" in status and "自动重挂" not in status, "normal fixture should only refresh")
        result = ctypes.c_size_t(0)
        # WM_QUERYENDSESSION：不弹关闭选择、不阻止会话结束（返回 TRUE），不触碰记录。
        ok = bool(base.user32.SendMessageTimeoutW(main, 0x0011, 0, 0, base.SMTO_ABORTIFHUNG, 2000, ctypes.byref(result)))
        check(ok and int(result.value) != 0, f"WM_QUERYENDSESSION should return TRUE (ok={ok}, result={result.value})")
        time.sleep(0.35)
        check(proc.poll() is None and base.visible(main) and base.enabled(main), "WM_QUERYENDSESSION must not close/prompt/hide main window")
        check(not base.visible_dialogs(proc.pid), "WM_QUERYENDSESSION must not open close-choice dialog")
        check(ui_path.read_bytes() == original_bytes, "WM_QUERYENDSESSION must not modify ui.json")
        # WM_ENDSESSION(TRUE)：不写 auto_remount 清理/close_action；尽力移除托盘并让进程结束。
        base.user32.PostMessageW(main, 0x0016, 1, 0)
        try:
            rc = proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            raise ProbeFailure("WM_ENDSESSION(TRUE) did not let the process end")
        check(rc == 0, f"WM_ENDSESSION end exit code expected 0 got {rc}")
        check(base.wait_until(lambda: not base.tray_present(main), 3.0), "WM_ENDSESSION should best-effort remove tray icon")
        saved, raw_after = read_ui(appdata)
        check(raw_after == original_bytes, "WM_ENDSESSION must preserve auto_remount bytes for next login 5C")
        check(saved["auto_remount"] == original_settings["auto_remount"] and saved["close_action"] == "ask" and saved["default_mount_mode"] == "winfsp", "session end must not clear records or change close policy")
        check(not base.visible_dialogs(proc.pid), "WM_ENDSESSION must not leave blocking dialogs")
        check(read_run_value_readonly() == registry_before, "session end handler must not write real HKCU Run")
        return {"query_end_session_return_true": True, "no_dialog_or_record_change": True, "end_session_exit_code": rc, "tray_removed_best_effort": True, "auto_remount_preserved": saved["auto_remount"]}
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


SCENARIOS = [
    ("normal_startup_checkbox_readonly", scenario_normal_checkbox_readonly),
    ("minimized_hidden_tray_restore_exit", scenario_minimized_hidden_restore),
    ("normal_startup_no_5c_but_clean_exit_clears", scenario_normal_start_no_5c_then_exit_clears),
    ("minimized_5c_qualification_winfsp_retained", scenario_minimized_5c_qualification_winfsp_retained),
    ("minimized_invalid_settings_no_auto", scenario_minimized_invalid_settings_no_auto),
    ("session_end_preserves_records", scenario_session_end_preserves_records),
]


def main(argv):
    import argparse
    parser = argparse.ArgumentParser(description="WinWebDAV v2 t6 autostart/minimized-to-tray/5C probe")
    parser.add_argument("--exe", default=str(DEFAULT_EXE))
    parser.add_argument("--only", default="")
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args(argv)
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(json.dumps({"probe": "gui-autostart-5c", "result": "FAIL", "error": f"missing executable: {exe}"}, ensure_ascii=False))
        return 2
    registry_before = read_run_value_readonly()
    state = run_state(exe, registry_before)
    selected = [(n, fn) for n, fn in SCENARIOS if not args.only or any(tok and tok in n for tok in args.only.split(","))]
    results = []
    for name, fn in selected:
        started = time.monotonic()
        try:
            evidence = fn(exe, registry_before)
            results.append({"scenario": name, "status": "passed", "seconds": round(time.monotonic() - started, 2), "evidence": evidence})
        except ProbeFailure as exc:
            results.append({"scenario": name, "status": "failed", "seconds": round(time.monotonic() - started, 2), "error": str(exc)})
        except Exception as exc:  # noqa: BLE001
            detail = f"{type(exc).__name__}: {exc}"
            if args.debug:
                import traceback
                detail += "\n" + traceback.format_exc()
            results.append({"scenario": name, "status": "failed", "seconds": round(time.monotonic() - started, 2), "error": detail})
    registry_after = read_run_value_readonly()
    registry_unchanged = registry_after == registry_before
    passed = sum(1 for r in results if r["status"] == "passed")
    ok = passed == len(results) and bool(results) and registry_unchanged
    report = {
        "probe": "gui-autostart-tray-5c",
        "exe": str(exe),
        "isolation": "unique random temporary APPDATA per scenario; fake DPAPI fixture uses dummy credential only; no real services/network mappings; temporary dirs removed",
        "real_hkcu_run": {"observed_state": state, "only_read_with_KEY_READ": True, "checkbox_not_clicked_by_probe": True, "unchanged_before_after": registry_unchanged},
        "total": len(results),
        "passed": passed,
        "failed": len(results) - passed,
        "result": "PASS" if ok else "FAIL",
        "scenarios": results,
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
