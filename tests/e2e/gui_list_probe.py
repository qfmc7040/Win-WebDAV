#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""t6 只读 GUI 探针（Python 标准库 + ctypes）：读取运行中的 WinWebDAV 窗口标题、
状态栏文本与 SysListView32 三列内容（盘符 / 远程名称 / 归属）。

只读：仅发送 LVM_GETITEMCOUNT / LVM_GETITEMTEXTW / WM_GETTEXT 查询，不发送键鼠输入、
不改变选择、不点击按钮、不写目标进程内存以外的任何内容（临时远程缓冲区仅用于读取字符串）。
"""
from __future__ import annotations

import argparse
import ctypes
import json
import subprocess
import sys
from ctypes import wintypes

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

WM_GETTEXT = 0x000D
WM_GETTEXTLENGTH = 0x000E
LVM_FIRST = 0x1000
LVM_GETITEMCOUNT = LVM_FIRST + 4
LVM_GETITEMTEXTW = LVM_FIRST + 115
LVIF_TEXT = 0x0001
PROCESS_VM_READ = 0x0010
PROCESS_VM_WRITE = 0x0020
PROCESS_VM_OPERATION = 0x0008
PROCESS_QUERY_INFORMATION = 0x0400
MEM_COMMIT = 0x1000
MEM_RESERVE = 0x2000
MEM_RELEASE = 0x8000
PAGE_READWRITE = 0x04


class LVITEMW(ctypes.Structure):
    _fields_ = [
        ("mask", ctypes.c_uint),
        ("iItem", ctypes.c_int),
        ("iSubItem", ctypes.c_int),
        ("state", ctypes.c_uint),
        ("stateMask", ctypes.c_uint),
        ("pszText", ctypes.c_void_p),
        ("cchTextMax", ctypes.c_int),
        ("iImage", ctypes.c_int),
        ("lParam", ctypes.c_ssize_t),
        ("iIndent", ctypes.c_int),
        ("iGroupId", ctypes.c_int),
        ("cColumns", ctypes.c_uint),
        ("puColumns", ctypes.c_void_p),
        ("piColFmt", ctypes.c_void_p),
        ("iGroup", ctypes.c_int),
    ]


user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.GetDlgItem.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetDlgItem.restype = wintypes.HWND
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.restype = ctypes.c_int
kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.VirtualAllocEx.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_size_t, wintypes.DWORD, wintypes.DWORD]
kernel32.VirtualAllocEx.restype = ctypes.c_void_p
kernel32.VirtualFreeEx.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_size_t, wintypes.DWORD]
kernel32.VirtualFreeEx.restype = wintypes.BOOL
kernel32.WriteProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
kernel32.WriteProcessMemory.restype = wintypes.BOOL
kernel32.ReadProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)]
kernel32.ReadProcessMemory.restype = wintypes.BOOL
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
kernel32.CloseHandle.restype = wintypes.BOOL


def _find_pid_by_name(name: str) -> int | None:
    out = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {name}", "/FO", "CSV", "/NH"], capture_output=True)
    text = out.stdout.decode("mbcs", errors="replace")
    for line in text.splitlines():
        cols = [c.strip().strip('"') for c in line.split('","')]
        if len(cols) >= 2 and cols[0].lower() == name.lower():
            try:
                return int(cols[1])
            except ValueError:
                pass
    return None


def _window_text(hwnd: int) -> str:
    buf = ctypes.create_unicode_buffer(8192)
    user32.GetWindowTextW(hwnd, buf, len(buf))
    return buf.value


def _send_text(hwnd: int, message: int, wparam: int, buf) -> int:
    return int(user32.SendMessageW(hwnd, message, wparam, ctypes.addressof(buf)))


def _read_listview(pid: int, list_hwnd: int) -> list[list[str]]:
    hproc = kernel32.OpenProcess(PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION | PROCESS_QUERY_INFORMATION, False, pid)
    if not hproc:
        raise OSError(f"OpenProcess failed win32={ctypes.get_last_error()}")
    remote = None
    try:
        remote = kernel32.VirtualAllocEx(hproc, None, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE)
        if not remote:
            raise OSError(f"VirtualAllocEx failed win32={ctypes.get_last_error()}")
        count = int(user32.SendMessageW(list_hwnd, LVM_GETITEMCOUNT, 0, 0))
        rows: list[list[str]] = []
        struct_addr = remote
        text_addr = remote + 512
        max_chars = 512
        for row in range(max(0, count)):
            cells: list[str] = []
            for col in range(3):
                item = LVITEMW()
                item.mask = LVIF_TEXT
                item.iItem = row
                item.iSubItem = col
                item.pszText = text_addr
                item.cchTextMax = max_chars
                written = ctypes.c_size_t(0)
                ok = kernel32.WriteProcessMemory(hproc, struct_addr, ctypes.byref(item), ctypes.sizeof(item), ctypes.byref(written))
                if not ok:
                    raise OSError(f"WriteProcessMemory failed win32={ctypes.get_last_error()}")
                # 先清空远程文本缓冲，避免上一列残留。
                zeros = ctypes.create_unicode_buffer(max_chars)
                kernel32.WriteProcessMemory(hproc, text_addr, zeros, ctypes.sizeof(zeros), ctypes.byref(written))
                copied = int(user32.SendMessageW(list_hwnd, LVM_GETITEMTEXTW, row, struct_addr))
                local = ctypes.create_unicode_buffer(max_chars)
                read = ctypes.c_size_t(0)
                ok = kernel32.ReadProcessMemory(hproc, text_addr, local, ctypes.sizeof(local), ctypes.byref(read))
                if not ok:
                    raise OSError(f"ReadProcessMemory failed win32={ctypes.get_last_error()}")
                cells.append(local.value[:max_chars])
            rows.append(cells)
        return rows
    finally:
        if remote:
            kernel32.VirtualFreeEx(hproc, remote, 0, MEM_RELEASE)
        kernel32.CloseHandle(hproc)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Read-only WinWebDAV GUI list/status probe")
    parser.add_argument("--pid", type=int, default=0)
    parser.add_argument("--process-name", default="WinWebDAV.exe")
    args = parser.parse_args(argv)
    pid = args.pid or _find_pid_by_name(args.process_name)
    if not pid:
        print("GUI_NOT_RUNNING")
        return 2
    hwnd = user32.FindWindowW("WinWebDAV.MainWindow", None)
    if not hwnd:
        # 回退：用主窗口标题匹配
        hwnd = user32.FindWindowW(None, "WinWebDAV v0.1.0 — WebDAV 网络驱动器")
    if not hwnd:
        print("GUI_WINDOW_NOT_FOUND")
        return 2
    owner_pid = wintypes.DWORD(0)
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner_pid))
    print(f"WINDOW pid={owner_pid.value} title={_window_text(hwnd)}")
    status = user32.GetDlgItem(hwnd, 1016)
    if status:
        buf = ctypes.create_unicode_buffer(8192)
        n = _send_text(status, WM_GETTEXT, len(buf), buf)
        print("STATUS " + buf.value[:n].replace("\r\n", " | ").replace("\n", " | "))
    list_hwnd = user32.GetDlgItem(hwnd, 1001)
    if list_hwnd:
        rows = _read_listview(owner_pid.value, list_hwnd)
        print(f"LISTVIEW count={len(rows)}")
        for i, cells in enumerate(rows):
            print(f"ROW {i} " + " | ".join(cells))
    for cid, label in ((1002, "刷新"), (1003, "断开所选"), (1004, "打开资源管理器"), (1014, "连接"), (1015, "保存配置"), (1007, "删除配置")):
        ctl = user32.GetDlgItem(hwnd, cid)
        if ctl:
            print(f"BUTTON id={cid} label={label} enabled={bool(user32.IsWindowEnabled(ctl))}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
