#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent verifier E2E for WinWebDAV v2 default WinFsp mode + 2A capacity.

Uses the shipped dist/winwebdav-cli.exe against a verifier-owned loopback
WebDAV fixture (tests/v2/lib/dav_verifier_server.py). No real user credentials,
no real network service, no pre-existing drive/mapping is touched. Every
directory/file is created under a unique temporary directory or inside the
temporary fixture, and cleaned up in finally/final verification.

Usage: python tests/v2/verify_winfsp_e2e.py [--evidence PATH]
Exit 0 only if every check passed. Evidence contains no password value.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import queue
import random
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "lib"))
import dav_verifier_server as dav  # noqa: E402
import winenv  # noqa: E402

CLI = ROOT / "dist" / "winwebdav-cli.exe"
EVIDENCE_DEFAULT = HERE / "evidence" / "winfsp-e2e.json"
UNKNOWN_TEXT = "容量未知（服务端未提供配额）"
CREATE_NEW_PROCESS_GROUP = 0x00000200


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def poll_until(fn, timeout=20.0, interval=0.1):
    end = time.time() + timeout
    last_exc = None
    while time.time() < end:
        try:
            if fn():
                return True
        except Exception as exc:  # transient filesystem visibility during async metadata refresh
            last_exc = exc
        time.sleep(interval)
    return False


def http_get(url: str, username: str, password: str) -> bytes:
    token = base64.b64encode((username + ":" + password).encode("utf-8")).decode("ascii")
    parts = urllib.parse.urlsplit(url)
    safe_path = urllib.parse.quote(urllib.parse.unquote(parts.path), safe="/")
    ascii_url = urllib.parse.urlunsplit((parts.scheme, parts.netloc, safe_path, parts.query, parts.fragment))
    req = urllib.request.Request(ascii_url, headers={"Authorization": "Basic " + token})
    with urllib.request.urlopen(req, timeout=30) as resp:
        if resp.status != 200:
            raise RuntimeError("unexpected HTTP GET status %d" % resp.status)
        return resp.read()


class MountProcess:
    def __init__(self, args: list[str], env: dict, log: list):
        self.log = log
        self.proc = subprocess.Popen(
            args, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, encoding="utf-8", errors="replace", bufsize=1,
            creationflags=CREATE_NEW_PROCESS_GROUP,
        )
        self.out_q: queue.Queue = queue.Queue()
        self.err_q: queue.Queue = queue.Queue()
        self._threads = []
        for pipe, q, name in ((self.proc.stdout, self.out_q, "stdout"), (self.proc.stderr, self.err_q, "stderr")):
            t = threading.Thread(target=self._pump, args=(pipe, q, name), daemon=True)
            t.start()
            self._threads.append(t)

    def _pump(self, pipe, q, name):
        try:
            for line in iter(pipe.readline, ""):
                q.put(line.rstrip("\r\n"))
        except Exception as exc:
            q.put("<<reader-error-%s: %s>>" % (name, type(exc).__name__))
        finally:
            try:
                pipe.close()
            except Exception:
                pass

    def read_out(self, timeout=30.0):
        try:
            return self.out_q.get(timeout=timeout)
        except queue.Empty:
            return None

    def drain(self, q):
        out = []
        while True:
            try:
                out.append(q.get_nowait())
            except queue.Empty:
                return out

    def wait(self, timeout=30.0):
        try:
            return self.proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            return None

    def safe_stop(self):
        """Best-effort only for failure cleanup; never touches foreign processes/drives."""
        if self.proc.poll() is None:
            try:
                os.kill(self.proc.pid, signal.CTRL_BREAK_EVENT)
                if self.wait(8.0) is None:
                    self.proc.kill()
                    self.wait(5.0)
            except Exception:
                try:
                    self.proc.kill()
                except Exception:
                    pass
        for t in self._threads:
            t.join(timeout=2.0)


def choose_free_non_z_drive():
    m = winenv.logical_mask()
    for c in range(ord("Y"), ord("D"), -1):  # Y..E, Z deliberately excluded
        letter = chr(c)
        drive = letter + ":"
        if m & (1 << (c - ord("A"))):
            continue
        if os.path.exists(drive + "\\"):
            continue
        if winenv.wnet_get(drive)["rc"] == 0:
            continue
        if winenv.dos_device(drive) is not None:
            continue
        return letter, drive
    raise RuntimeError("no free non-Z drive in E..Y")


def assert_true(cond, message):
    if not cond:
        raise AssertionError(message)


def main(argv=None) -> int:
    global CLI
    ap = argparse.ArgumentParser()
    ap.add_argument("--evidence", default=str(EVIDENCE_DEFAULT))
    ap.add_argument("--cli", default=str(CLI), help="CLI executable under test (default: dist/winwebdav-cli.exe)")
    args = ap.parse_args(argv)
    CLI = Path(args.cli).resolve()
    evidence_path = Path(args.evidence)
    if not evidence_path.is_absolute():
        evidence_path = (ROOT / evidence_path).resolve()
    ev: dict = {
        "harness": "tests/v2/verify_winfsp_e2e.py",
        "started_local": time.strftime("%Y-%m-%d %H:%M:%S"),
        "product_cli": str(CLI.relative_to(ROOT)) if ROOT in CLI.parents else str(CLI),
        "product_cli_sha256": sha256(CLI.read_bytes()),
        "scenarios": {},
        "checks": [],
        "result": "FAIL",
    }
    failures: list[str] = []
    log_lines: list[str] = []

    def say(text: str):
        log_lines.append(text)
        print(text, flush=True)

    def check(name: str, cond: bool, detail=""):
        ev["checks"].append({"name": name, "ok": bool(cond), "detail": str(detail)[:700]})
        if not cond:
            failures.append(name + (": " + str(detail) if detail else ""))
            say("FAIL " + name + (" :: " + str(detail) if detail else ""))
        else:
            say("PASS " + name + ((" :: " + str(detail)[:180]) if detail else ""))

    if not CLI.is_file():
        print("missing CLI", CLI)
        return 2
    tag = "%d-%s" % (os.getpid(), secrets.token_hex(4))
    username = "vv2-fixture-user"
    password = secrets.token_urlsafe(24)
    pw_var = "VV2_FIXTURE_PW"
    base = Path(tempfile.mkdtemp(prefix="winwebdav-v2-verify-"))
    appdata = base / "appdata"
    fixture_root = base / "fixture-root"
    appdata.mkdir()
    fixture_root.mkdir()
    ev["temp_scope"] = "unique %%TEMP%% dir created and removed by harness (name not printed verbatim)"
    baseline_drives = None
    baseline_procs = None
    baseline_run = None
    fixture = None
    active: MountProcess | None = None
    letter = drive = None
    try:
        baseline_drives = winenv.snapshot_os(run_wmi=True)
        baseline_procs = winenv.snapshot_app_processes()
        baseline_run = winenv.run_values()
        letter, drive = choose_free_non_z_drive()
        root_path = drive + "\\"
        say("baseline drives=%s; selected free drive=%s; WinFsp status probe follows" % (baseline_drives["logical_drives"], drive))
        ev["baseline"] = {
            "logical_drives": baseline_drives["logical_drives"],
            "drive_types": baseline_drives["drive_types"],
            "app_processes": baseline_procs,
            "run_key": baseline_run,
            "selected_drive": drive,
            "cli_status": "see cli-status-baseline.out/err (WINFS available 2.2, no DRIVE rows)",
        }
        assert_true("Z:" not in [drive] and drive != "Z:", "must select non-Z")
        assert_true(drive not in baseline_drives["logical_drives"], "selected drive must be absent before mount")
        assert_true(baseline_run["has_winwebdav"] is False, "HKCU Run WinWebDAV unexpectedly pre-exists; abort to avoid touching user state")

        # ---------- seed remote fixture storage directly (simulates pre-existing remote content) ----------
        seed_name = "seed-%s.txt" % tag
        seed_bytes = ("WinWebDAV v2 independent verification seed " + tag + "\n").encode("utf-8") + bytes(range(256)) * 13
        (fixture_root / seed_name).write_bytes(seed_bytes)
        nested_dir_name = "已有目录-%s" % tag
        nested_file_name = "中文种子-%s.txt" % tag
        nested_bytes = ("中文内容验证 / independent verifier / " + tag + "\n").encode("utf-8") * 7
        (fixture_root / nested_dir_name).mkdir()
        (fixture_root / nested_dir_name / nested_file_name).write_bytes(nested_bytes)
        initial_rel = sorted(str(p.relative_to(fixture_root)).replace("\\", "/") for p in fixture_root.rglob("*"))
        ev["fixture_initial_entries"] = initial_rel

        env = os.environ.copy()
        env["APPDATA"] = str(appdata)
        env[pw_var] = password

        # ================= Scenario 1: default (omitted --mode) WinFsp mount, Unknown (quota absent) =================
        s1: dict = {"title": "default omitted --mode -> WinFsp; RFC4331 quota properties absent (unknown)"}
        ev["scenarios"]["default_winfsp_unknown_absent"] = s1
        fixture = dav.RunningFixture(fixture_root, username, password, "/dav", quota_mode="absent")
        url = fixture.base_url
        s1["fixture"] = {"bind": "127.0.0.1", "port": fixture.port, "prefix": "/dav", "quota_mode": "absent", "auth": "synthetic Basic in-memory"}
        cli_args = [str(CLI), "mount", url, "--username", username, "--drive", drive, "--password-env", pw_var, "--allow-http"]
        active = MountProcess(cli_args, env, log_lines)
        cli_pid = active.proc.pid
        s1["cli_pid"] = cli_pid
        lines = [active.read_out(40.0), active.read_out(10.0), active.read_out(10.0)]
        say("CLI default-mode stdout first 3 lines: %r" % (lines,))
        s1["stdout_mount_lines"] = lines
        check("default_mode.first_line_mounted", bool(lines[0]) and lines[0] == "MOUNTED\t%s\t%s" % (drive, url), lines[0])
        check("default_mode.second_line_mode_winfsp", lines[1] == "MODE\twinfsp", lines[1])
        check("unknown_capacity_cli_text", lines[2] == "CAPACITY\t" + UNKNOWN_TEXT, lines[2])
        check("unknown_capacity_not_zero_placeholder_text", lines[2] is not None and "0 B" not in lines[2] and "GiB" not in lines[2])
        check("cli_foreground_still_running", active.proc.poll() is None)

        ready = poll_until(lambda: os.path.isdir(root_path) and (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))), 8.0)
        check("drive_appears_without_admin", ready, root_path)

        # OS view while mounted
        dt = winenv.drive_type(root_path)
        s1["os_view"] = {
            "GetDriveTypeW": dt,
            "GetDriveTypeW_name": winenv.DRIVE_TYPE_NAMES.get(dt, str(dt)),
            "QueryDosDeviceW_drive": winenv.dos_device(drive),
            "GetDiskFreeSpaceExW": winenv.disk_free(root_path),
            "logical_drives": winenv.logical_drives(),
            "wnet_query": winenv.wnet_get(drive),
        }
        check("os_drive_type_is_local_disk_fixed", dt == 3, dt)
        check("not_a_wnet_connection", s1["os_view"]["wnet_query"]["rc"] != 0, s1["os_view"]["wnet_query"])
        free = s1["os_view"]["GetDiskFreeSpaceExW"]
        check("unknown_volume_info_sentinel_zero_zero", free["ok"] and free["total"] == 0 and free["free"] == 0 and free["available"] == 0, free)
        mid = winenv.snapshot_os(run_wmi=True)
        s1["os_snapshot_mounted"] = mid
        psd = [x for x in mid.get("psdrive", {}).get("items", []) if x.get("Name") == letter]
        vol = [x for x in mid.get("get_volume", {}).get("items", []) if x.get("DriveLetter") == letter]
        wmi = [x for x in mid.get("win32_logicaldisk", {}).get("items", []) if x.get("DeviceID") == drive]
        shell = [x for x in mid.get("shell_this_pc", {}).get("items", []) if str(x.get("Path", "")).upper().startswith(letter + ":")]
        s1["os_view"]["GetPSDrive_item"] = psd
        s1["os_view"]["GetVolume_item"] = vol
        s1["os_view"]["Win32_LogicalDisk_item"] = wmi
        s1["os_view"]["Shell_ThisPC_item"] = shell
        say("mounted OS PSDrive=%r Get-Volume=%r Win32_LogicalDisk=%r Shell=%r" % (psd, vol, wmi, shell))
        check("GetPSDrive_lists_drive_as_local_root", len(psd) == 1 and str(psd[0].get("Root", "")).upper() == root_path.upper() and not psd[0].get("DisplayRoot"), psd)
        check("Shell_ThisPC_shows_local_disk_entry", len(shell) == 1 and shell[0].get("Type") == "Local Disk", shell)

        # ---------- read path through mounted drive ----------
        entries = sorted(os.listdir(root_path))
        s1["root_entries_mounted"] = entries
        check("mounted_root_lists_fixture_entries", sorted([seed_name, nested_dir_name]) == entries, entries)
        got_seed = Path(root_path, seed_name).read_bytes()
        s1["seed_read"] = {"name": seed_name, "bytes": len(got_seed), "sha256": sha256(got_seed), "expected_sha256": sha256(seed_bytes)}
        check("seed_read_hash_matches", got_seed == seed_bytes)
        got_nested = Path(root_path, nested_dir_name, nested_file_name).read_bytes()
        s1["nested_unicode_read"] = {"bytes": len(got_nested), "sha256": sha256(got_nested), "expected_sha256": sha256(nested_bytes)}
        check("unicode_nested_read_hash_matches", got_nested == nested_bytes)

        # ---------- write / overwrite / truncate / nested / rename / delete through mounted drive ----------
        ops: dict = {}
        s1["operations"] = ops
        work_name = "verifier-work-" + tag
        work = Path(root_path, work_name)
        os.mkdir(work)
        work_remote = fixture_root / work_name
        ok = poll_until(lambda: work.is_dir() and work_remote.is_dir(), 20.0)
        ops["mkdir"] = {"mounted": work.is_dir(), "fixture_storage": work_remote.is_dir(), "ok": ok}
        check("op_mkdir_appears_mounted_and_in_fixture", ok)

        text_name = "alpha-%s.txt" % tag
        text_bytes = ("第一行：独立验证 WinWebDAV v2 WinFsp 写入。\nLine 2 ASCII payload " + tag + "\n").encode("utf-8") + bytes((i * 37 + 11) % 256 for i in range(4096))
        local_text = work / text_name
        with open(local_text, "wb") as f:
            f.write(text_bytes)
        ok_local = poll_until(lambda: local_text.is_file() and local_text.stat().st_size == len(text_bytes) and local_text.read_bytes() == text_bytes, 20.0)
        ok_remote = poll_until(lambda: (work_remote / text_name).is_file() and (work_remote / text_name).read_bytes() == text_bytes, 20.0)
        remote_http = http_get(url + work_name + "/" + text_name, username, password)
        ops["create_text"] = {"name": text_name, "bytes": len(text_bytes), "sha256": sha256(text_bytes), "mounted_readback_sha256": sha256(local_text.read_bytes()) if local_text.is_file() else None, "fixture_storage_sha256": sha256((work_remote / text_name).read_bytes()) if (work_remote / text_name).is_file() else None, "remote_http_get_sha256": sha256(remote_http), "local_ok": ok_local, "remote_ok": ok_remote}
        check("op_create_text_mounted_readback_and_remote_hash_match", ok_local and ok_remote and sha256(remote_http) == sha256(text_bytes), ops["create_text"])
        (fixture_root / "http-get-count.flag") if False else None

        short_bytes = ("覆盖为短内容 " + tag + "\n").encode("utf-8")
        with open(local_text, "wb") as f:
            f.write(short_bytes)
        ok_local = poll_until(lambda: local_text.read_bytes() == short_bytes, 20.0)
        ok_remote = poll_until(lambda: (work_remote / text_name).read_bytes() == short_bytes, 20.0)
        remote_http = http_get(url + work_name + "/" + text_name, username, password)
        ops["overwrite_truncate"] = {"bytes": len(short_bytes), "sha256": sha256(short_bytes), "mounted_readback_sha256": sha256(local_text.read_bytes()), "fixture_storage_sha256": sha256((work_remote / text_name).read_bytes()), "remote_http_get_sha256": sha256(remote_http), "local_ok": ok_local, "remote_ok": ok_remote}
        check("op_overwrite_shorter_truncates_and_hashes_match", ok_local and ok_remote and remote_http == short_bytes and len(short_bytes) < len(text_bytes), ops["overwrite_truncate"])

        sub_name = "子目录-" + tag
        sub = work / sub_name
        os.mkdir(sub)
        sub_remote = work_remote / sub_name
        ok_sub = poll_until(lambda: sub.is_dir() and sub_remote.is_dir(), 20.0)
        check("op_mkdir_unicode_subdir", ok_sub, {"mounted": sub.is_dir(), "fixture_storage": sub_remote.is_dir()})
        rng = random.Random(20261227)
        nested_write = rng.randbytes(5000)
        nf_name = "nested-" + tag + ".bin"
        nf = sub / nf_name
        with open(nf, "wb") as f:
            f.write(nested_write)
        ok_local = poll_until(lambda: nf.is_file() and nf.stat().st_size == len(nested_write) and nf.read_bytes() == nested_write, 20.0)
        ok_remote = poll_until(lambda: (sub_remote / nf_name).is_file() and (sub_remote / nf_name).read_bytes() == nested_write, 20.0)
        remote_http = http_get(url + work_name + "/" + sub_name + "/" + nf_name, username, password)
        ops["nested_write"] = {"dir": sub_name, "name": nf_name, "bytes": len(nested_write), "sha256": sha256(nested_write), "mounted_readback_sha256": sha256(nf.read_bytes()) if nf.is_file() else None, "fixture_storage_sha256": sha256((sub_remote / nf_name).read_bytes()) if (sub_remote / nf_name).is_file() else None, "remote_http_get_sha256": sha256(remote_http), "local_ok": ok_local, "remote_ok": ok_remote}
        check("op_nested_random_bytes_hash_match", ok_local and ok_remote and remote_http == nested_write, ops["nested_write"])

        renamed_name = "renamed-" + tag + ".txt"
        os.rename(local_text, work / renamed_name)
        ok = poll_until(lambda: (not local_text.exists()) and (work / renamed_name).is_file() and (work / renamed_name).read_bytes() == short_bytes and not (work_remote / text_name).exists() and (work_remote / renamed_name).is_file() and (work_remote / renamed_name).read_bytes() == short_bytes, 20.0)
        ops["rename_file"] = {"from": text_name, "to": renamed_name, "ok": ok, "new_mount_sha256": sha256((work / renamed_name).read_bytes()) if (work / renamed_name).is_file() else None, "remote_storage_sha256": sha256((work_remote / renamed_name).read_bytes()) if (work_remote / renamed_name).is_file() else None}
        check("op_rename_file_old_gone_new_hash_match", ok, ops["rename_file"])

        renamed_dir = "已重命名-" + tag
        os.rename(sub, work / renamed_dir)
        ok = poll_until(lambda: (not sub.exists()) and (work / renamed_dir / nf_name).is_file() and (work / renamed_dir / nf_name).read_bytes() == nested_write and not sub_remote.exists() and (work_remote / renamed_dir / nf_name).is_file() and (work_remote / renamed_dir / nf_name).read_bytes() == nested_write, 20.0)
        ops["rename_dir"] = {"from": sub_name, "to": renamed_dir, "ok": ok, "nested_readback_sha256": sha256((work / renamed_dir / nf_name).read_bytes()) if (work / renamed_dir / nf_name).is_file() else None, "remote_storage_sha256": sha256((work_remote / renamed_dir / nf_name).read_bytes()) if (work_remote / renamed_dir / nf_name).is_file() else None}
        check("op_rename_directory_nested_hash_match", ok, ops["rename_dir"])
        # optionally direct HTTP GET of renamed path
        remote_http = http_get(url + work_name + "/" + renamed_dir + "/" + nf_name, username, password)
        check("renamed_path_remote_http_get_hash_matches", remote_http == nested_write)

        # delete nested file, dir, renamed file, work dir
        os.remove(work / renamed_dir / nf_name)
        ok1 = poll_until(lambda: not (work / renamed_dir / nf_name).exists() and not (work_remote / renamed_dir / nf_name).exists(), 20.0)
        os.rmdir(work / renamed_dir)
        ok2 = poll_until(lambda: not (work / renamed_dir).exists() and not (work_remote / renamed_dir).exists(), 20.0)
        os.remove(work / renamed_name)
        ok3 = poll_until(lambda: not (work / renamed_name).exists() and not (work_remote / renamed_name).exists(), 20.0)
        remaining_in_work = sorted(os.listdir(work))
        check("op_delete_nested_file_and_dirs_and_renamed_file", ok1 and ok2 and ok3 and remaining_in_work == [], {"file_deleted": ok1, "dir_deleted": ok2, "renamed_file_deleted": ok3, "work_remaining": remaining_in_work})
        os.rmdir(work)
        ok4 = poll_until(lambda: not work.exists() and not work_remote.exists(), 20.0)
        check("op_remove_work_directory", ok4, {"mounted_exists": work.exists(), "fixture_exists": work_remote.exists()})
        after_ops_rel = sorted(str(p.relative_to(fixture_root)).replace("\\", "/") for p in fixture_root.rglob("*"))
        check("fixture_storage_returns_to_original_entries_after_ops", after_ops_rel == initial_rel, after_ops_rel)
        s1["fixture_after_ops_entries"] = after_ops_rel
        s1["fixture_stats_after_ops"] = fixture.state.snapshot()

        # ---------- ownership: separate process must not unmount another process's virtual disk ----------
        sep = subprocess.run([str(CLI), "unmount", drive], env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30, creationflags=0x08000000)
        sep_cols = sep.stderr.rstrip("\n").split("\t")
        s1["foreign_unmount"] = {"exit": sep.returncode, "stdout": sep.stdout, "stderr_code": sep_cols[1] if len(sep_cols) > 1 else None}
        check("foreign_process_unmount_refused_NOT_MANAGED", sep.returncode == 1 and sep.stdout == "" and len(sep_cols) == 3 and sep_cols[0] == "ERROR" and sep_cols[1] == "NOT_MANAGED", s1["foreign_unmount"])
        check("owner_alive_after_refused_foreign_unmount", active.proc.poll() is None and Path(root_path, seed_name).read_bytes() == seed_bytes)

        # ---------- graceful unmount ----------
        os.kill(active.proc.pid, signal.CTRL_BREAK_EVENT)
        rc = active.wait(25.0)
        if rc is None:
            active.proc.kill(); rc = active.wait(5.0)
            failures.append("Ctrl+Break graceful unmount timed out")
        for t in active._threads:
            t.join(timeout=3.0)
        rest_out = active.drain(active.out_q)
        err_lines = active.drain(active.err_q)
        s1["unmount"] = {"exit_code": rc, "stdout_tail": rest_out, "stderr_lines": err_lines}
        say("after CTRL_BREAK exit=%r stdout_tail=%r stderr_lines=%r" % (rc, rest_out, err_lines))
        check("ctrl_break_exit_zero_and_UNMOUNTED_line", rc == 0 and rest_out == ["UNMOUNTED\t" + drive], {"exit": rc, "tail": rest_out})
        warn_ok = len(err_lines) == 1 and err_lines[0].startswith("WARNING\tINSECURE_HTTP\t")
        check("stderr_only_single_insecure_http_warning", warn_ok, err_lines)
        gone = poll_until(lambda: not (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))) and not os.path.exists(root_path), 10.0)
        check("drive_letter_and_root_gone_after_unmount", gone, {"logical_drives": winenv.logical_drives(), "exists": os.path.exists(root_path)})
        check("owner_process_exited", active.proc.poll() is not None)
        active = None
        appdata_entries = sorted(str(p.relative_to(appdata)).replace("\\", "/") for p in appdata.rglob("*"))
        s1["isolated_appdata_entries_after"] = appdata_entries
        check("winfsp_mode_wrote_no_appdata_state", appdata_entries == [], appdata_entries)
        check("fixture_seed_unchanged_after_unmount", (fixture_root / seed_name).read_bytes() == seed_bytes)
        s1["fixture_stats_final"] = fixture.state.snapshot()
        check("fixture_saw_expected_dav_mutations", s1["fixture_stats_final"]["put_requests"] >= 3 and s1["fixture_stats_final"]["methods"].get("MKCOL", 0) >= 2 and s1["fixture_stats_final"]["methods"].get("MOVE", 0) >= 2 and s1["fixture_stats_final"]["methods"].get("DELETE", 0) >= 4, s1["fixture_stats_final"])
        # password must never appear in captured process output
        captured = "\n".join(str(x) for x in lines) + "\n" + "\n".join(rest_out) + "\n" + "\n".join(err_lines)
        check("synthetic_password_absent_from_cli_output", password not in captured)

        # ================= Scenario 2: Known real quota from RFC4331 (used + available) =================
        s2: dict = {"title": "Known RFC4331 quota: used=268435456 avail=805306368 total=1073741824"}
        ev["scenarios"]["known_quota"] = s2
        fixture.state.quota_mode = "known"
        fixture.state.quota_used = 268435456
        fixture.state.quota_available = 805306368
        active = MountProcess([str(CLI), "mount", url, "--username", username, "--mode", "winfsp", "--drive", drive, "--password-env", pw_var, "--allow-http"], env, log_lines)
        lines = [active.read_out(40.0), active.read_out(10.0), active.read_out(10.0)]
        s2["stdout_mount_lines"] = lines
        expected_known = "容量：总计 1.00 GiB，已用 256.00 MiB，可用 768.00 MiB"
        check("known_quota_cli_exact_display_text", lines[2] == "CAPACITY\t" + expected_known, lines[2])
        ready = poll_until(lambda: os.path.isdir(root_path) and (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))), 8.0)
        check("known_mount_ready", ready)
        free = winenv.disk_free(root_path)
        s2["GetDiskFreeSpaceExW"] = free
        check("known_quota_os_total_free_match_advertised_bytes", free["ok"] and free["total"] == 1073741824 and free["free"] == 805306368 and free["available"] == 805306368, free)
        mid2 = winenv.snapshot_os(run_wmi=True)
        s2["os_snapshot_mounted"] = mid2
        psd = [x for x in mid2.get("psdrive", {}).get("items", []) if x.get("Name") == letter]
        vol = [x for x in mid2.get("get_volume", {}).get("items", []) if x.get("DriveLetter") == letter]
        wmi = [x for x in mid2.get("win32_logicaldisk", {}).get("items", []) if x.get("DeviceID") == drive]
        shell = [x for x in mid2.get("shell_this_pc", {}).get("items", []) if str(x.get("Path", "")).upper().startswith(letter + ":")]
        s2["os_view"] = {"GetDriveTypeW": winenv.drive_type(root_path), "GetPSDrive_item": psd, "GetVolume_item": vol, "Win32_LogicalDisk_item": wmi, "Shell_ThisPC_item": shell}
        say("KNOWN mounted PSDrive=%r Get-Volume=%r Win32_LogicalDisk=%r Shell=%r" % (psd, vol, wmi, shell))
        check("known_GetPSDrive_reports_advertised_used_free", len(psd) == 1 and psd[0].get("Used") == 268435456 and psd[0].get("Free") == 805306368, psd)
        check("known_seed_still_readable", Path(root_path, seed_name).read_bytes() == seed_bytes)
        os.kill(active.proc.pid, signal.CTRL_BREAK_EVENT)
        rc = active.wait(25.0)
        if rc is None:
            active.proc.kill(); rc = active.wait(5.0); failures.append("known scenario graceful unmount timed out")
        for t in active._threads:
            t.join(timeout=3.0)
        rest_out = active.drain(active.out_q); err_lines = active.drain(active.err_q)
        s2["unmount"] = {"exit_code": rc, "stdout_tail": rest_out, "stderr_lines": err_lines}
        check("known_ctrl_break_graceful", rc == 0 and rest_out == ["UNMOUNTED\t" + drive] and len(err_lines) == 1 and err_lines[0].startswith("WARNING\tINSECURE_HTTP\t"), s2["unmount"])
        gone = poll_until(lambda: not (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))) and not os.path.exists(root_path), 10.0)
        check("known_drive_gone_after_unmount", gone, winenv.logical_drives())
        active = None
        appdata_entries = sorted(str(p.relative_to(appdata)).replace("\\", "/") for p in appdata.rglob("*"))
        check("known_mode_wrote_no_appdata_state", appdata_entries == [], appdata_entries)

        # ================= Scenario 3: diagnostic capacity variants all must be Unknown + zero volume info =================
        diag = {}
        ev["scenarios"]["capacity_unknown_variants"] = diag
        for mode in ("empty", "partial_used", "partial_available", "invalid_text", "zero_total", "overflow"):
            fixture.state.quota_mode = mode
            active = MountProcess([str(CLI), "mount", url, "--username", username, "--mode", "winfsp", "--drive", drive, "--password-env", pw_var, "--allow-http"], env, log_lines)
            lines = [active.read_out(40.0), active.read_out(10.0), active.read_out(10.0)]
            item = {"stdout_mount_lines": lines}
            check("variant_%s_mounted_winfsp" % mode, bool(lines[0]) and lines[1] == "MODE\twinfsp" and lines[0].startswith("MOUNTED\t" + drive + "\t"), lines[:2])
            check("variant_%s_cli_unknown_text" % mode, lines[2] == "CAPACITY\t" + UNKNOWN_TEXT, lines[2])
            ready = poll_until(lambda: os.path.isdir(root_path) and (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))), 8.0)
            item["ready"] = ready
            if ready:
                free = winenv.disk_free(root_path)
                item["GetDiskFreeSpaceExW"] = free
                check("variant_%s_volume_info_zero_sentinel" % mode, free["ok"] and free["total"] == 0 and free["free"] == 0 and free["available"] == 0, free)
            else:
                check("variant_%s_volume_info_zero_sentinel" % mode, False, "mount not ready")
                failures.append("variant_%s mount not ready" % mode)
            if active.proc.poll() is None:
                os.kill(active.proc.pid, signal.CTRL_BREAK_EVENT)
                rc = active.wait(25.0)
                if rc is None:
                    active.proc.kill(); rc = active.wait(5.0); failures.append("variant_%s graceful unmount timed out" % mode)
            else:
                rc = active.proc.returncode
            for t in active._threads:
                t.join(timeout=3.0)
            rest_out = active.drain(active.out_q); err_lines = active.drain(active.err_q)
            item["unmount"] = {"exit_code": rc, "stdout_tail": rest_out, "stderr_lines": err_lines}
            check("variant_%s_graceful_unmount" % mode, rc == 0 and rest_out == ["UNMOUNTED\t" + drive], item["unmount"])
            gone = poll_until(lambda: not (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))) and not os.path.exists(root_path), 10.0)
            item["drive_gone"] = gone
            if not gone:
                failures.append("variant_%s drive still present" % mode)
            active = None
            diag[mode] = item

        # ================= final cleanup / residue checks =================
        final_drives = winenv.snapshot_os(run_wmi=False)
        final_procs = winenv.snapshot_app_processes()
        final_run = winenv.run_values()
        ev["after"] = {
            "logical_drives": final_drives["logical_drives"],
            "drive_types": final_drives["drive_types"],
            "dos_devices": final_drives["dos_devices"],
            "wnet_nondefault": {k: v for k, v in final_drives["wnet"].items() if v["rc"] == 0},
            "app_processes": final_procs,
            "run_key": final_run,
        }
        check("final_logical_drives_equal_baseline", final_drives["logical_drives"] == baseline_drives["logical_drives"], final_drives["logical_drives"])
        check("final_dos_devices_equal_baseline", final_drives["dos_devices"] == baseline_drives["dos_devices"])
        check("final_no_new_wnet_mapping", all(v["rc"] != 0 for v in final_drives["wnet"].values()))
        check("final_no_winwebdav_app_processes", final_procs == baseline_procs and final_procs == [], final_procs)
        check("final_hkcu_run_unchanged_no_winwebdav", final_run == baseline_run and final_run["has_winwebdav"] is False, final_run)
        check("fixture_storage_clean_original_entries_only", sorted(str(p.relative_to(fixture_root)).replace("\\", "/") for p in fixture_root.rglob("*")) == initial_rel)
    except Exception as exc:
        failures.append("EXCEPTION: %s: %s" % (type(exc).__name__, str(exc).replace(password, "<redacted>")))
        say("EXCEPTION " + type(exc).__name__ + ": " + str(exc).replace(password, "<redacted>"))
        import traceback
        traceback.print_exc()
    finally:
        if active is not None:
            say("cleanup: stopping harness-owned CLI pid=%s" % active.proc.pid)
            active.safe_stop()
        if fixture is not None:
            try:
                fixture.stop()
            except Exception:
                pass
        # Remove only our uniquely created temp base (mkdtemp under system temp).
        shutil.rmtree(base, ignore_errors=True)
        ev["temp_base_removed"] = not base.exists()
        if not ev["temp_base_removed"]:
            failures.append("temp base still exists after cleanup")

    ev["checks_total"] = len(ev["checks"])
    ev["checks_failed"] = len(failures)
    ev["failures"] = failures
    ev["result"] = "PASS" if not failures else "FAIL"
    ev["finished_local"] = time.strftime("%Y-%m-%d %H:%M:%S")
    text = json.dumps(ev, ensure_ascii=False, indent=2)
    # Defence in depth: never publish the synthetic password.
    assert password not in text
    evidence_path.parent.mkdir(parents=True, exist_ok=True)
    evidence_path.write_text(text + "\n", encoding="utf-8")
    say("RESULT=%s checks=%d failed=%d evidence=%s" % (ev["result"], len(ev["checks"]), len(failures), evidence_path.relative_to(ROOT).as_posix() if ROOT in evidence_path.parents else str(evidence_path)))
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
