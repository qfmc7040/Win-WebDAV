#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV v2 t8 许可补齐探针：读取真实主窗口常显许可栏文本（Win32 WM_GETTEXT + 只读 UIA）。

检查：
  * id=1117 完整精确 WinFsp 版权句、id=1118 官方 https 仓库 URL、id=1119 说明“自身源码 MIT / 发行二进制还包含 LGPL-3.0-only 组件 winfsp 与 winfsp-sys”、id=1120 说明“WinFsp 独立第三方 / 完整许可证与第三方声明见安装目录”；
  * 四者为主窗口直接子控件 STATIC、WS_VISIBLE、可用、无 WS_TABSTOP、实际文本逐字符一致；
  * 位于客户区内且在状态区下方；UIA 树中存在同名 Text 元素、未离屏、当前不持有键盘焦点；
  * 关于页只展示摘要；真实点击「查看开源许可与第三方声明…」(id=1239) 打开二级视图 (id=1223) 全文，
    验证完整声明可读、返回按钮 (id=1240) 可返回摘要；
  * 仅验证 URL 的 SS_NOTIFY 样式可点击，绝不发送点击/WM_COMMAND，不调用 ShellExecuteW，不打开浏览器或联网；
  * 隔离临时 APPDATA，正常关闭，不写真实 HKCU Run/APPDATA。
退出码 0=PASS，1=FAIL，2=无法启动/缺参数。
"""
from __future__ import annotations

import argparse
import ctypes
import json
import sys
import time
from ctypes import wintypes
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gui_tray_close_probe as base  # noqa: E402

DEFAULT_EXE = base.DEFAULT_EXE
COPYRIGHT = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
URL = "https://github.com/winfsp/winfsp"
NOTE = "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。"
THIRD_PARTY_NOTE = "WinFsp 是独立的第三方组件；完整许可证与第三方声明见安装目录。"
EXPECTED = {1117: COPYRIGHT, 1118: URL, 1119: NOTE, 1120: THIRD_PARTY_NOTE}
WS_VISIBLE = 0x10000000
WS_TABSTOP = 0x00010000
SS_NOTIFY = 0x00000100
GWL_STYLE = -16
WM_GETFONT = 0x0031

gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
user32 = base.user32
user32.GetDC.argtypes = [wintypes.HWND]
user32.GetDC.restype = wintypes.HDC
user32.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
user32.ReleaseDC.restype = ctypes.c_int
gdi32.SelectObject.argtypes = [wintypes.HDC, wintypes.HGDIOBJ]
gdi32.SelectObject.restype = wintypes.HGDIOBJ
gdi32.GetTextExtentPoint32W.argtypes = [wintypes.HDC, wintypes.LPCWSTR, ctypes.c_int, ctypes.POINTER(wintypes.SIZE)]
gdi32.GetTextExtentPoint32W.restype = wintypes.BOOL


def measure_text(hwnd, text):
    # 用控件实际字体测单行像素宽高；仅读取 GDI 度量，不绘制、不改变控件。
    font = int(base.user32.SendMessageW(hwnd, WM_GETFONT, 0, 0))
    dc = user32.GetDC(hwnd)
    check(bool(dc), "GetDC failed for license text measurement")
    old = None
    try:
        if font:
            old = gdi32.SelectObject(dc, font)
        size = wintypes.SIZE()
        ok = gdi32.GetTextExtentPoint32W(dc, text, len(text), ctypes.byref(size))
        check(bool(ok), "GetTextExtentPoint32W failed")
        return int(size.cx), int(size.cy), bool(font)
    finally:
        if old:
            gdi32.SelectObject(dc, old)
        user32.ReleaseDC(hwnd, dc)


class ProbeFailure(Exception):
    pass


def check(condition, message):
    if not condition:
        raise ProbeFailure(message)


def rel_rect(hwnd, main):
    rect = wintypes.RECT()
    base.user32.GetWindowRect(hwnd, ctypes.byref(rect))
    point = wintypes.POINT(rect.left, rect.top)
    base.user32.MapWindowPoints(0, main, ctypes.byref(point), 1)
    return {"x": point.x, "y": point.y, "w": rect.right - rect.left, "h": rect.bottom - rect.top}


def run(exe):
    import tempfile
    base.user32.MapWindowPoints.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.POINTER(wintypes.POINT), ctypes.c_uint]
    appdata = Path(tempfile.mkdtemp(prefix="winwebdav-license-probe-"))
    proc = base.launch(exe, appdata)
    try:
        main = base.find_main(proc)
        status = base.wait_refresh_settled(main)
        check("已刷新" in status and proc.poll() is None and base.visible(main), f"main window not ready: {status[:160]!r}")
        client = wintypes.RECT()
        base.user32.GetClientRect(main, ctypes.byref(client))
        cw, ch = client.right, client.bottom
        status_hwnd = int(base.user32.GetDlgItem(main, 1016) or 0)
        check(status_hwnd != 0, "status edit id=1016 missing")
        status_rect = rel_rect(status_hwnd, main)
        status_bottom = status_rect["y"] + status_rect["h"]
        check(status_rect["h"] <= 28, f"global status bar must be a single line (<=28px at 96 DPI): {status_rect}")
        check(status_rect["y"] + status_rect["h"] <= ch, f"global status bar outside client: {status_rect}")
        # 四页改版：许可声明只在“关于”页可见。真实点击导航“关于”（id=1204），不点击任何链接。
        nav_about = int(base.user32.GetDlgItem(main, 1204) or 0)
        check(nav_about != 0, "nav About button id=1204 missing")
        base.user32.SendMessageW(nav_about, base.BM_CLICK, 0, 0)
        check(base.wait_until(lambda: bool(base.user32.IsWindowVisible(base.user32.GetDlgItem(main, 1117))), 2.0), "About page did not become visible after real nav click")
        win32 = {}
        for cid, expected in EXPECTED.items():
            hwnd = int(base.user32.GetDlgItem(main, cid) or 0)
            check(hwnd != 0, f"license control id={cid} missing")
            klass = base.class_name(hwnd)
            check(klass == "Static", f"id={cid} expected native Static, got {klass!r}")
            style = int(base.user32.GetWindowLongPtrW(hwnd, GWL_STYLE)) & 0xFFFFFFFF
            check(bool(base.user32.IsWindowVisible(hwnd)), f"id={cid} not visible")
            check(bool(base.user32.IsWindowEnabled(hwnd)), f"id={cid} not enabled for reading")
            check((style & WS_VISIBLE) != 0, f"id={cid} missing WS_VISIBLE")
            check((style & WS_TABSTOP) == 0, f"id={cid} must not have WS_TABSTOP / alter Tab order")
            if cid == 1118:
                check((style & SS_NOTIFY) != 0, "license URL must have SS_NOTIFY to be clickable")
            actual = base.ctrl_text(hwnd, 2048)
            check(actual == expected, f"id={cid} real window text mismatch: got {actual!r}, expected {expected!r}")
            rect = rel_rect(hwnd, main)
            check(rect["w"] > 0 and rect["h"] > 0, f"id={cid} empty rect")
            check(rect["x"] >= 0 and rect["y"] >= 0 and rect["x"] + rect["w"] <= cw and rect["y"] + rect["h"] <= ch, f"id={cid} not inside client: rect={rect}, client={cw}x{ch}")
            check(rect["y"] + rect["h"] <= status_rect["y"], f"id={cid} must stay above global status bar on About page: rect={rect}, status={status_rect}")
            text_w, text_h, has_font = measure_text(hwnd, actual)
            check(has_font, f"id={cid} control has no UI font assigned")
            check(text_w <= rect["w"] and text_h <= rect["h"], f"id={cid} text would be clipped/overflow: measured={text_w}x{text_h}, control={rect['w']}x{rect['h']}")
            win32[str(cid)] = {"class": klass, "text": actual, "visible": True, "enabled": True, "style": hex(style), "ws_tabstop": False, "ss_notify": bool(style & SS_NOTIFY), "rect": rect, "measured_text_px": [text_w, text_h], "fits_without_clipping": True}
        check(win32["1117"]["text"] == COPYRIGHT and win32["1118"]["text"] == URL and win32["1119"]["text"] == NOTE and win32["1120"]["text"] == THIRD_PARTY_NOTE, "license oracle mismatch")
        evidence = {"client": [cw, ch], "status_bottom": status_bottom, "navigated_to_about_via_real_click": True, "win32_static": win32, "browser_or_shellexecute_invoked": False}

        # 二级视图：完整开源许可与第三方声明只在点击「查看开源许可与第三方声明…」后显示。
        license_btn = int(base.user32.GetDlgItem(main, 1239) or 0)
        check(license_btn != 0 and bool(base.user32.IsWindowVisible(license_btn)), "About summary license button id=1239 missing/hidden")
        back_btn = int(base.user32.GetDlgItem(main, 1240) or 0)
        detail_hwnd = int(base.user32.GetDlgItem(main, 1223) or 0)
        check(back_btn != 0 and detail_hwnd != 0, "license secondary view controls (1223/1240) missing")
        check(not bool(base.user32.IsWindowVisible(detail_hwnd)), "license full text must be hidden on About summary")
        base.user32.SendMessageW(license_btn, base.BM_CLICK, 0, 0)
        check(base.wait_until(lambda: bool(base.user32.IsWindowVisible(detail_hwnd)) and bool(base.user32.IsWindowVisible(back_btn)), 2.0), "real click on license button did not open secondary view")
        check(not bool(base.user32.IsWindowVisible(license_btn)), "summary license button must hide in secondary view")
        check(not bool(base.user32.IsWindowVisible(int(base.user32.GetDlgItem(main, 1117) or 0))), "summary copyright label must hide in secondary view")
        detail_text = base.ctrl_text(detail_hwnd, 65536)
        check(len(detail_text) > 2000, f"license full text unexpectedly short: {len(detail_text)}")
        for needle in ("THIRD-PARTY-NOTICES", "WinFsp", "LGPL-3.0-only", "MIT"):
            check(needle in detail_text, f"license full text missing marker {needle!r}")
        detail_rect = rel_rect(detail_hwnd, main)
        back_rect = rel_rect(back_btn, main)
        check(detail_rect["x"] >= 0 and detail_rect["y"] >= 0 and detail_rect["x"] + detail_rect["w"] <= cw and detail_rect["y"] + detail_rect["h"] <= ch, f"license detail outside client: {detail_rect}")
        check(back_rect["y"] >= detail_rect["y"] + detail_rect["h"] and back_rect["y"] + back_rect["h"] <= ch, f"back button must sit below detail inside client: detail={detail_rect}, back={back_rect}")
        check(detail_rect["y"] + detail_rect["h"] <= status_rect["y"] and back_rect["y"] + back_rect["h"] <= status_rect["y"], "license view must stay above global status bar")
        base.user32.SendMessageW(back_btn, base.BM_CLICK, 0, 0)
        check(base.wait_until(lambda: bool(base.user32.IsWindowVisible(license_btn)) and bool(base.user32.IsWindowVisible(int(base.user32.GetDlgItem(main, 1117) or 0))) and not bool(base.user32.IsWindowVisible(detail_hwnd)), 2.0), "back button did not return to About summary")
        evidence["license_secondary_view"] = {"detail_chars": len(detail_text), "detail_rect": detail_rect, "back_rect": back_rect, "opened_and_returned": True}

        # 只读 UIA：主窗口真实无障碍树中必须有完整版权句/URL/说明，且未离屏、不持有焦点。
        snapshot = base.uia_snapshot(main)
        evidence["uia_element_count"] = len(snapshot)
        uia = {}
        for label, cid, expected in (("copyright", 1117, COPYRIGHT), ("url", 1118, URL), ("note", 1119, NOTE), ("third_party", 1120, THIRD_PARTY_NOTE)):
            matches = [e for e in snapshot if e.get("name") == expected]
            check(len(matches) == 1, f"UIA expected exactly one {label} element with exact name; got {len(matches)} matches among {len(snapshot)} elements")
            element = matches[0]
            # 本机 Windows 11 UIA 客户端把原生 STATIC 暴露为 Pane（ClassName=Static、AutomationId=控件 ID）；
            # 仅接受 Pane/Text，并同时核对真实类名与 ID，避免仅凭同名偶然匹配。
            check(element.get("type") in ("ControlType.Text", "ControlType.Pane"), f"UIA {label} unexpected control type {element.get('type')}")
            check(element.get("cls") == "Static" and element.get("id") == str(cid), f"UIA {label} not native Static id={cid}: cls={element.get('cls')!r} id={element.get('id')!r}")
            check(element.get("enabled") is True, f"UIA {label} disabled")
            check(element.get("offscreen") is False, f"UIA {label} reported offscreen")
            check(element.get("focused") is False, f"UIA {label} unexpectedly holds keyboard focus")
            uia[label] = {k: element.get(k) for k in ("type", "name", "id", "cls", "enabled", "focusable", "focused", "offscreen")}
        # 版权句与两条说明是普通静态文本；URL 可通过鼠标点击但不进入 Tab 停靠顺序，且加载后焦点仍不在许可栏。
        check(uia["copyright"]["focusable"] is False and uia["note"]["focusable"] is False and uia["third_party"]["focusable"] is False, f"plain license labels must not be keyboard focusable: {uia}")
        check(not any(e.get("focused") for e in snapshot if e.get("name") in (COPYRIGHT, URL, NOTE, THIRD_PARTY_NOTE)), "license controls must not hold focus after startup")
        evidence["uia_readonly"] = uia

        # 正常关闭：沿用既有 ask 对话框直接关闭；隔离 APPDATA 必须零残留。
        base.user32.PostMessageW(main, base.WM_CLOSE, 0, 0)
        dialog = base.wait_dialog(proc.pid, proc)
        check(dialog is not None, "close dialog missing")
        _, buttons = base.assert_dialog_default(dialog, base.uia_snapshot(dialog), "Off")
        base.click_button(buttons, "直接关闭")
        rc = proc.wait(timeout=6)
        check(rc == 0, f"clean exit expected 0 got {rc}")
        check(base.wait_until(lambda: not base.tray_present(main), 3.0), "tray icon not removed after clean exit")
        residual = base.list_appdata_files(appdata)
        # 探针启动前在隔离数据目录预置了 silent_start=false 的基线 ui.json；关闭操作不得改写它。
        check(residual == ["WinWebDAV/ui.json"], f"license probe left unexpected APPDATA state: {residual}")
        check(base.seeded_ui_unchanged(appdata), "license probe modified the seeded ui.json")
        evidence["exit_code"] = rc
        evidence["appdata_residual"] = residual
        return evidence
    finally:
        base.stop_process(proc)
        base.force_rmtree(appdata)


def main(argv):
    parser = argparse.ArgumentParser(description="WinWebDAV visible WinFsp license notice probe (read-only, never clicks link)")
    parser.add_argument("--exe", default=str(DEFAULT_EXE))
    parser.add_argument("--debug", action="store_true")
    args = parser.parse_args(argv)
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(json.dumps({"probe": "gui-license-visible", "result": "FAIL", "error": f"missing executable: {exe}"}, ensure_ascii=False))
        return 2
    try:
        evidence = run(exe)
        report = {"probe": "gui-license-visible", "exe": str(exe), "oracle": {"copyright": COPYRIGHT, "url": URL, "note": NOTE, "third_party": THIRD_PARTY_NOTE}, "result": "PASS", "fingerprint": {"size": exe.stat().st_size, "sha256": __import__("hashlib").sha256(exe.read_bytes()).hexdigest()}, "evidence": evidence}
        code = 0
    except ProbeFailure as exc:
        report = {"probe": "gui-license-visible", "exe": str(exe), "result": "FAIL", "error": str(exc)}
        code = 1
    except Exception as exc:  # noqa: BLE001
        import traceback
        report = {"probe": "gui-license-visible", "exe": str(exe), "result": "FAIL", "error": f"{type(exc).__name__}: {exc}"}
        if args.debug:
            report["traceback"] = traceback.format_exc()
        code = 1
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
