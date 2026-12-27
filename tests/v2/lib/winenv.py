#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Small read-only Windows environment probes for tests/v2 independent verification."""
from __future__ import annotations

import ctypes
import json
import os
import subprocess
import winreg
from ctypes import wintypes

CREATE_NO_WINDOW = 0x08000000
RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"

_k32 = ctypes.WinDLL("kernel32", use_last_error=True)
_k32.GetLogicalDrives.restype = wintypes.DWORD
_k32.GetDriveTypeW.argtypes = [wintypes.LPCWSTR]
_k32.GetDriveTypeW.restype = wintypes.UINT
_k32.GetDiskFreeSpaceExW.argtypes = [wintypes.LPCWSTR, ctypes.POINTER(ctypes.c_ulonglong), ctypes.POINTER(ctypes.c_ulonglong), ctypes.POINTER(ctypes.c_ulonglong)]
_k32.GetDiskFreeSpaceExW.restype = wintypes.BOOL
_k32.QueryDosDeviceW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD]
_k32.QueryDosDeviceW.restype = wintypes.DWORD
_mpr = ctypes.WinDLL("mpr", use_last_error=True)
_mpr.WNetGetConnectionW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
_mpr.WNetGetConnectionW.restype = wintypes.DWORD
_mpr.WNetCancelConnection2W.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.BOOL]
_mpr.WNetCancelConnection2W.restype = wintypes.DWORD

DRIVE_TYPE_NAMES = {0: "unknown", 1: "no_root_dir", 2: "removable", 3: "fixed", 4: "remote", 5: "cdrom", 6: "ramdisk"}


def logical_mask() -> int:
    return int(_k32.GetLogicalDrives()) & 0xFFFFFFFF


def logical_drives() -> list[str]:
    m = logical_mask()
    return [chr(ord("A") + i) + ":" for i in range(26) if m & (1 << i)]


def drive_type(root: str) -> int:
    return int(_k32.GetDriveTypeW(root))


def disk_free(root: str) -> dict:
    avail = ctypes.c_ulonglong()
    total = ctypes.c_ulonglong()
    freeb = ctypes.c_ulonglong()
    ok = bool(_k32.GetDiskFreeSpaceExW(root, ctypes.byref(avail), ctypes.byref(total), ctypes.byref(freeb)))
    return {"ok": ok, "total": total.value, "free": freeb.value, "available": avail.value, "win32_error": ctypes.get_last_error() if not ok else 0}


def dos_device(drive: str) -> str | None:
    buf = ctypes.create_unicode_buffer(1024)
    n = _k32.QueryDosDeviceW(drive, buf, 1024)
    if n == 0:
        return None
    return buf.value


def wnet_get(drive: str) -> dict:
    buf = ctypes.create_unicode_buffer(4096)
    size = wintypes.DWORD(4096)
    rc = int(_mpr.WNetGetConnectionW(drive, buf, ctypes.byref(size)))
    return {"rc": rc, "remote": buf.value if rc == 0 else None}


def wnet_cancel(drive: str) -> int:
    return int(_mpr.WNetCancelConnection2W(drive, 0, True))


def wnet_snapshot() -> dict:
    return {letter + ":": wnet_get(letter + ":") for letter in "DEFGHIJKLMNOPQRSTUVWXYZ"}


def _run_ps(script: str, timeout: int = 90):
    wrapper = "$ErrorActionPreference='Continue'; [Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $OutputEncoding=[System.Text.Encoding]::UTF8; " + script
    return subprocess.run(
        ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", wrapper],
        capture_output=True, timeout=timeout, creationflags=CREATE_NO_WINDOW,
    )


def ps_json(script: str, timeout: int = 90):
    p = _run_ps(script, timeout)
    text = p.stdout.decode("utf-8-sig", "replace").strip()
    if not text:
        return {"_powerShellExit": p.returncode, "_stderr": p.stderr.decode("utf-8", "replace").strip()[:800]}
    try:
        data = json.loads(text)
    except Exception:
        return {"_parseError": True, "_powerShellExit": p.returncode, "_raw": text[:1200], "_stderr": p.stderr.decode("utf-8", "replace").strip()[:800]}
    if isinstance(data, dict):
        data = [data]
    if isinstance(data, list):
        return {"_powerShellExit": p.returncode, "items": data}
    return {"_powerShellExit": p.returncode, "items": [data]}


def snapshot_os(run_wmi: bool = True) -> dict:
    out = {
        "logical_drives": logical_drives(),
        "drive_types": {d: DRIVE_TYPE_NAMES.get(drive_type(d + "\\"), str(drive_type(d + "\\"))) for d in logical_drives()},
        "dos_devices": {d: dos_device(d) for d in logical_drives()},
        "wnet": wnet_snapshot(),
        "psdrive": ps_json("Get-PSDrive -PSProvider FileSystem | Select-Object Name,Root,DisplayRoot,Used,Free | ConvertTo-Json -Compress"),
    }
    if run_wmi:
        out["get_volume"] = ps_json("Get-Volume | Select-Object DriveLetter,FileSystemLabel,FileSystem,DriveType,HealthStatus,Size,SizeRemaining | ConvertTo-Json -Compress")
        out["win32_logicaldisk"] = ps_json("Get-CimInstance Win32_LogicalDisk | Select-Object DeviceID,DriveType,ProviderName,VolumeName,FileSystem,Description,Size,FreeSpace | ConvertTo-Json -Compress")
        out["shell_this_pc"] = ps_json("try { (New-Object -ComObject Shell.Application).Namespace(17).Items() | ForEach-Object { [pscustomobject]@{Name=$_.Name; Path=$_.Path; Type=$_.Type} } | ConvertTo-Json -Compress } catch { Write-Output ('SHELL_ERROR ' + $_.Exception.Message) }")
    return out


def snapshot_app_processes() -> list[dict]:
    r = ps_json("Get-Process -Name winwebdav-cli,WinWebDAV,winwebdav-vdisk -ErrorAction SilentlyContinue | Select-Object Id,ProcessName | ConvertTo-Json -Compress")
    if "items" not in r:
        return []
    return [{"pid": int(x["Id"]), "name": x["ProcessName"]} for x in r["items"]]


def run_values() -> dict:
    """Names under HKCU Run only; never returns other values' data."""
    names = []
    target = None
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_READ) as k:
            i = 0
            while True:
                try:
                    n, v, t = winreg.EnumValue(k, i)
                except OSError:
                    break
                names.append(n)
                if n.lower() == "winwebdav":
                    target = {"name": n, "type": t}
                i += 1
    except FileNotFoundError:
        pass
    # Do not echo the user's other Run value names into evidence; only presence of ours matters.
    return {"run_value_count": len(names), "has_winwebdav": target is not None, "winwebdav_type": target["type"] if target else None}


def read_run_value(name: str):
    """Read one named value for verification (returns bytes/str); only our own value name."""
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_READ) as k:
            v, t = winreg.QueryValueEx(k, name)
            return {"exists": True, "type": t, "data": v}
    except FileNotFoundError:
        return {"exists": False}


def cleanup_mapping_if_ours(drive: str, remote_prefix: str) -> dict:
    """Defensive cleanup: only cancel a mapping whose remote starts with our fixture prefix."""
    q = wnet_get(drive)
    if q["rc"] == 0 and q["remote"] and q["remote"].startswith(remote_prefix):
        rc = wnet_cancel(drive)
        return {"cancelled": True, "rc": rc, "after": wnet_get(drive)}
    return {"cancelled": False, "observed": q}
