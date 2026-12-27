#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Verifier-only desktop contention helper for WindowFromPoint hit-test probes.

The interactive desktop may have unrelated topmost windows (e.g. a chat client)
covering the application under test. This helper watches for a top-level window
whose title starts with a given prefix and raises ONLY that window to topmost
(SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE) while the probe runs. It never sends
input, never clicks, never modifies another process's windows, and exits when
the target window disappears or the timeout expires.
"""
import ctypes
import sys
import time
from ctypes import wintypes

if len(sys.argv) < 3:
    print("usage: keep_winwebdav_topmost.py <title-prefix> <timeout-seconds>")
    raise SystemExit(2)
prefix = sys.argv[1]
timeout = float(sys.argv[2])
user32 = ctypes.WinDLL("user32", use_last_error=True)
EnumWindowsProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.EnumWindows.argtypes = [EnumWindowsProc, wintypes.LPARAM]
user32.GetWindowTextLengthW.argtypes = [wintypes.HWND]
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.IsWindow.argtypes = [wintypes.HWND]
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_uint]
user32.SetWindowPos.restype = wintypes.BOOL
HWND_TOPMOST = wintypes.HWND(-1)
SWP_NOSIZE, SWP_NOMOVE, SWP_NOACTIVATE, SWP_SHOWWINDOW = 0x0001, 0x0002, 0x0010, 0x0040


def find():
    found = []
    def cb(hwnd, _):
        if not user32.IsWindowVisible(hwnd):
            return True
        n = user32.GetWindowTextLengthW(hwnd)
        if n <= 0:
            return True
        buf = ctypes.create_unicode_buffer(n + 2)
        user32.GetWindowTextW(hwnd, buf, n + 2)
        if buf.value.startswith(prefix):
            found.append(hwnd)
        return True
    user32.EnumWindows(EnumWindowsProc(cb), 0)
    return found


deadline = time.time() + timeout
raised = set()
last_seen = time.time()
while time.time() < deadline:
    wins = find()
    if wins:
        last_seen = time.time()
        for hwnd in wins:
            ok = user32.SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)
            if ok and hwnd not in raised:
                raised.add(hwnd)
                print("raised target hwnd=%s" % hwnd, flush=True)
    elif raised and time.time() - last_seen > 1.0:
        break
    time.sleep(0.03)
print("helper done raised=%d" % len(raised), flush=True)
