#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""t6 验证辅助：完全独立于 WinWebDAV 的 Windows 原生 WNet 映射操作（仅测试资产）。

用途：
  * add <DRIVE> <REMOTE>：用 mpr.WNetAddConnection2W 建立“外部对照映射”（非持久），
    凭据只从环境变量 WINWEBDAV_E2E_USER / WINWEBDAV_E2E_PASSWORD 读取，绝不进入 argv 或输出。
  * query <DRIVE>：只读 WNetGetConnectionW。
  * cancel <DRIVE>：仅用于清理本脚本/测试创建的外部对照映射。

安全边界：只允许 X:/Y:/V:（外部对照/备用），永不接受或操作 Z:；add 也拒绝 W:（W: 专用于被测应用）。
本脚本不读写 WinWebDAV 状态目录，不调用被测程序。
"""
from __future__ import annotations

import ctypes
import os
import sys
from ctypes import wintypes

ALLOWED_EXTERNAL = ("X:", "Y:", "V:")
RESOURCETYPE_DISK = 1


class NETRESOURCEW(ctypes.Structure):
    _fields_ = [
        ("dwScope", wintypes.DWORD),
        ("dwType", wintypes.DWORD),
        ("dwDisplayType", wintypes.DWORD),
        ("dwUsage", wintypes.DWORD),
        ("lpLocalName", wintypes.LPWSTR),
        ("lpRemoteName", wintypes.LPWSTR),
        ("lpComment", wintypes.LPWSTR),
        ("lpProvider", wintypes.LPWSTR),
    ]


def _mpr():
    mpr = ctypes.WinDLL("mpr", use_last_error=True)
    mpr.WNetAddConnection2W.argtypes = [ctypes.POINTER(NETRESOURCEW), wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD]
    mpr.WNetAddConnection2W.restype = wintypes.DWORD
    mpr.WNetGetConnectionW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    mpr.WNetGetConnectionW.restype = wintypes.DWORD
    mpr.WNetCancelConnection2W.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.BOOL]
    mpr.WNetCancelConnection2W.restype = wintypes.DWORD
    return mpr


def _norm_drive(text: str) -> str:
    drive = text.strip().upper()
    if len(drive) == 1:
        drive += ":"
    if not drive.endswith(":"):
        drive += ":"
    if drive not in ALLOWED_EXTERNAL:
        raise SystemExit("native_mapping: 仅允许外部对照盘符 " + "/".join(ALLOWED_EXTERNAL) + "；拒绝 " + drive)
    return drive


def query(drive: str) -> tuple[int, str | None]:
    mpr = _mpr()
    size = wintypes.DWORD(2048)
    buf = ctypes.create_unicode_buffer(2048)
    rc = mpr.WNetGetConnectionW(drive, buf, ctypes.byref(size))
    return int(rc), (buf.value if rc == 0 else None)


def add(drive: str, remote: str) -> int:
    user = os.environ.get("WINWEBDAV_E2E_USER")
    password = os.environ.get("WINWEBDAV_E2E_PASSWORD")
    if not user or not password:
        print("native_mapping: 缺少 WINWEBDAV_E2E_USER / WINWEBDAV_E2E_PASSWORD 环境变量")
        return 2
    nr = NETRESOURCEW()
    nr.dwType = RESOURCETYPE_DISK
    nr.dwScope = 0
    nr.dwDisplayType = 0
    nr.dwUsage = 0
    nr.lpLocalName = drive
    nr.lpRemoteName = remote
    nr.lpProvider = None
    rc = int(_mpr().WNetAddConnection2W(ctypes.byref(nr), user, password, 0))
    print("WNetAddConnection2W", drive, "rc", rc, "last_error", ctypes.get_last_error())
    return rc


def cancel(drive: str) -> int:
    rc = int(_mpr().WNetCancelConnection2W(drive, 0, True))
    print("WNetCancelConnection2W", drive, "rc", rc, "last_error", ctypes.get_last_error())
    return rc


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2
    action = argv[0]
    if action == "add" and len(argv) == 3:
        drive = _norm_drive(argv[1])
        rc = add(drive, argv[2])
    elif action == "query" and len(argv) == 2:
        drive = _norm_drive(argv[1])
        rc, remote = query(drive)
        print("WNetGetConnectionW", drive, "rc", rc, "remote", remote)
        return 0 if rc == 0 else 1
    elif action == "cancel" and len(argv) == 2:
        drive = _norm_drive(argv[1])
        rc = cancel(drive)
    else:
        print(__doc__)
        return 2
    rc_q, remote = query(drive)
    print("WNetGetConnectionW", drive, "rc", rc_q, "remote", remote)
    return 0 if rc == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
