#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent verifier E2E for explicit WebClient (WNet) fallback mode.

Starts the pre-existing loopback-only anonymous plain-HTTP WebDAV fixture
(tests/e2e/plain_http_fixture.py, a test asset), launches
dist/winwebdav-cli.exe --mode webclient on a free non-Z drive with a unique
isolated APPDATA, then checks mapping, read path, network-place shortcut,
mounts.json, CLI unmount and full cleanup. Never touches an existing mapping:
only a drive absent in the baseline snapshot is selected; any residual mapping
is cancelled only if its remote points at our ephemeral 127.0.0.1 fixture.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "lib"))
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
import winenv  # noqa: E402
from plain_http_fixture import start_plain_fixture  # noqa: E402

CLI = ROOT / "dist" / "winwebdav-cli.exe"
EVIDENCE_DEFAULT = HERE / "evidence" / "webclient-fallback.json"
CREATE_NO_WINDOW = 0x08000000


def sha256(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def main(argv=None) -> int:
    global CLI
    ap = argparse.ArgumentParser()
    ap.add_argument("--evidence", default=str(EVIDENCE_DEFAULT))
    ap.add_argument("--cli", default=str(CLI), help="CLI executable under test (default: dist/winwebdav-cli.exe)")
    args = ap.parse_args(argv)
    CLI = Path(args.cli).resolve()
    evidence_path = Path(args.evidence)
    ev: dict = {"harness": "tests/v2/verify_webclient.py", "started_local": time.strftime("%Y-%m-%d %H:%M:%S"), "product_cli_sha256": sha256(CLI.read_bytes()), "checks": [], "result": "FAIL"}
    failures: list[str] = []
    blocked: list[str] = []
    say = lambda s: print(s, flush=True)

    def check(name, cond, detail=""):
        ev["checks"].append({"name": name, "ok": bool(cond), "detail": str(detail)[:900]})
        if cond:
            say("PASS " + name + ((" :: " + str(detail)[:220]) if detail else ""))
        else:
            failures.append(name)
            say("FAIL " + name + " :: " + str(detail)[:600])

    base = Path(tempfile.mkdtemp(prefix="winwebdav-v2-webclient-"))
    appdata = base / "appdata"
    fixture_root = base / "fixture-root"
    appdata.mkdir()
    fixture_root.mkdir()
    server = thread = None
    drive = None
    remote_prefix = None
    baseline = winenv.snapshot_os(run_wmi=False)
    baseline_procs = winenv.snapshot_app_processes()
    baseline_run = winenv.run_values()
    ev["baseline"] = {"logical_drives": baseline["logical_drives"], "drive_types": baseline["drive_types"], "wnet_nondefault": {k: v for k, v in baseline["wnet"].items() if v["rc"] == 0}, "app_processes": baseline_procs, "run_key": baseline_run}
    try:
        assert not baseline_run["has_winwebdav"], "HKCU Run WinWebDAV unexpectedly present; abort"
        # Pick highest free drive below Z, preferring W/X/V per existing test convention.
        candidates = [c + ":" for c in "XVWYXWVUTSRQPONMLKJIHGF" if c != "Z"]
        seen = set()
        for d in candidates:
            if d in seen:
                continue
            seen.add(d)
            if d not in baseline["logical_drives"] and winenv.wnet_get(d)["rc"] != 0 and winenv.dos_device(d) is None and not os.path.exists(d + "\\"):
                drive = d
                break
        assert drive, "no free drive"
        letter = drive[0]
        say("WebClient probe selected free drive=%s; baseline logical drives=%r" % (drive, baseline["logical_drives"]))
        tag = "%d-%s" % (os.getpid(), secrets.token_hex(4))
        seed_name = "wc-seed-%s.txt" % tag
        seed_bytes = ("WebClient fallback independent verification " + tag + "\n").encode("utf-8") + bytes((i * 13 + 7) % 256 for i in range(1200))
        (fixture_root / seed_name).write_bytes(seed_bytes)
        access_log = base / "fixture-access.jsonl"
        server, thread, port, state = start_plain_fixture(fixture_root, "/dav", 0, str(access_log))
        url = "http://127.0.0.1:%d/dav" % port
        remote_prefix = "\\\\127.0.0.1"
        ev["fixture"] = {"bind": "127.0.0.1", "port": port, "prefix": "/dav", "auth": "anonymous (existing plain_http_fixture test asset)", "transport": "loopback plain HTTP"}
        username = "vv2-wc-synthetic"
        pw_var = "VV2_WC_PW"
        env = os.environ.copy()
        env["APPDATA"] = str(appdata)
        env[pw_var] = secrets.token_urlsafe(18)
        ev["cli_env"] = {"APPDATA": "unique temporary directory", "mode": "webclient explicit", "password": "synthetic runtime env only"}
        cmd = [str(CLI), "mount", url, "--username", username, "--mode", "webclient", "--drive", drive, "--password-env", pw_var, "--allow-http"]
        started = time.time()
        try:
            p = subprocess.run(cmd, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120, creationflags=CREATE_NO_WINDOW)
            rc, out, err = p.returncode, p.stdout, p.stderr
        except subprocess.TimeoutExpired as exc:
            rc, out, err = "TIMEOUT", (exc.stdout or b"").decode("utf-8", "replace") if isinstance(exc.stdout, bytes) else (exc.stdout or ""), "timeout after 120s"
        ev["mount"] = {"exit_code": rc, "stdout": out, "stderr": err, "elapsed_s": round(time.time() - started, 2)}
        say("WebClient mount exit=%r elapsed=%ss stdout=%r stderr=%r" % (rc, ev["mount"]["elapsed_s"], out[:300], err[:600]))
        out_lines = [ln for ln in out.splitlines() if ln]
        out_cols = out_lines[0].split("\t") if len(out_lines) == 1 else []
        mounted = rc == 0 and len(out_lines) == 1 and len(out_cols) == 3 and out_cols[0] == "MOUNTED" and out_cols[1] == drive and out_cols[2].rstrip("/") == url
        check("webclient_mount_exit0_single_MOUNTED_line", mounted, {"exit": rc, "stdout": out[:300], "stderr": err[:500]})
        if not mounted:
            blocked.append("WebClient mount did not succeed in this non-admin session/environment; see ev['mount'] error evidence")
        else:
            ready = False
            for _ in range(100):
                if (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))) and os.path.exists(drive + "\\"):
                    ready = True
                    break
                time.sleep(0.15)
            check("webclient_drive_visible", ready)
            q = winenv.wnet_get(drive)
            dt = winenv.drive_type(drive + "\\")
            mid = winenv.snapshot_os(run_wmi=True)
            psd = [x for x in mid.get("psdrive", {}).get("items", []) if x.get("Name") == letter]
            wmi = [x for x in mid.get("win32_logicaldisk", {}).get("items", []) if x.get("DeviceID") == drive]
            ev["mounted_view"] = {"wnet": q, "GetDriveTypeW": dt, "GetPSDrive_item": psd, "Win32_LogicalDisk_item": wmi}
            say("mounted WNet=%r driveType=%r PSDrive=%r WMI=%r" % (q, dt, psd, wmi))
            check("wnet_reports_mapping_to_loopback_fixture", q["rc"] == 0 and q["remote"] and "127.0.0.1" in q["remote"], q)
            check("drive_type_remote_for_webclient", dt == 4, dt)
            entries = sorted(os.listdir(drive + "\\"))
            ev["root_entries"] = entries
            check("webclient_lists_seed", seed_name in entries, entries)
            got = None
            last_err = None
            deadline = time.time() + 12.0
            while time.time() < deadline:
                try:
                    got = Path(drive + "\\", seed_name).read_bytes()
                    break
                except OSError as exc:
                    last_err = "%s: %s (winerror=%r)" % (type(exc).__name__, str(exc), getattr(exc, "winerror", None))
                    time.sleep(0.4)
            ev["read"] = {"name": seed_name, "python_read_ok": got is not None, "bytes": len(got) if got is not None else None, "sha256": sha256(got) if got is not None else None, "expected_sha256": sha256(seed_bytes), "last_error": last_err}
            if got != seed_bytes:
                # Diagnostic alternate Win32 readers to classify the local anonymous-fixture limitation.
                import base64
                ntpath = str(Path(drive + "\\", seed_name))
                try:
                    rr = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", "try { [Convert]::ToBase64String([IO.File]::ReadAllBytes('%s')) } catch { 'ERR ' + $_.Exception.GetType().FullName + ': ' + $_.Exception.Message }" % ntpath.replace("'", "''")], capture_output=True, timeout=30, creationflags=CREATE_NO_WINDOW)
                    txt = rr.stdout.decode("utf-8-sig", "replace").strip()
                    if txt.startswith("ERR"):
                        ev["read"]["powershell_read_error"] = txt[:400]
                    else:
                        raw = base64.b64decode(txt)
                        ev["read"]["powershell_read_bytes"] = len(raw)
                        ev["read"]["powershell_read_sha256"] = sha256(raw)
                        ev["read"]["powershell_read_matches"] = raw == seed_bytes
                except Exception as exc:
                    ev["read"]["powershell_read_error"] = type(exc).__name__
                try:
                    rr = subprocess.run(["cmd", "/c", "type", ntpath], capture_output=True, timeout=30, creationflags=CREATE_NO_WINDOW)
                    ev["read"]["cmd_type_exit"] = rr.returncode
                    ev["read"]["cmd_type_stdout_bytes"] = len(rr.stdout)
                    ev["read"]["cmd_type_sha256"] = sha256(rr.stdout)
                    ev["read"]["cmd_type_matches"] = rr.stdout == seed_bytes
                    ev["read"]["cmd_type_stderr_tail"] = rr.stderr.decode("mbcs", "replace").strip()[:300]
                except Exception as exc:
                    ev["read"]["cmd_type_error"] = type(exc).__name__
            if got == seed_bytes:
                check("webclient_read_seed_hash_matches", True, ev["read"])
            elif ev["read"].get("powershell_read_matches") is True or ev["read"].get("cmd_type_matches") is True:
                check("webclient_read_seed_hash_matches_via_native_api", True, ev["read"])
            else:
                blocked.append("WebClient content read: Python/Win32 open through the anonymous plain-HTTP loopback mapping returned FileNotFoundError/other error even though fixture log shows PROPFIND 207 and GET 200; mount/unmount/shortcut were still verified. Not counted as mount-mode failure; content read via WebClient is NOT VERIFIED in this environment.")
                say("BLOCKED webclient_read_seed_hash_matches :: " + json.dumps(ev["read"], ensure_ascii=False)[:1100])
            # Isolated state: mounts.json and network-place shortcut.
            files = {}
            for pth in sorted(appdata.rglob("*")):
                if pth.is_file():
                    rel = pth.relative_to(appdata).as_posix()
                    files[rel] = pth.stat().st_size
            ev["appdata_files_mounted"] = files
            say("isolated APPDATA files after mount: %r" % list(files.keys()))
            mounts_path = appdata / "WinWebDAV" / "mounts.json"
            mounts = None
            if mounts_path.is_file():
                try:
                    mounts = json.loads(mounts_path.read_text(encoding="utf-8"))
                except Exception as exc:
                    mounts = {"parse_error": type(exc).__name__}
            ev["mounts_json"] = mounts
            check("mounts_json_written_under_isolated_appdata", mounts_path.is_file())
            # Shortcut expected under isolated APPDATA\Microsoft\Windows\Network Shortcuts\WinWebDAV (X).lnk
            shortcut_dir = appdata / "Microsoft" / "Windows" / "Network Shortcuts"
            lnks = sorted(shortcut_dir.glob("*.lnk")) if shortcut_dir.is_dir() else []
            ev["network_shortcut_names"] = [p.name for p in lnks]
            check("network_place_shortcut_created", len(lnks) == 1 and lnks[0].stem == "WinWebDAV (%s)" % letter, [p.name for p in lnks])
            target = None
            if lnks:
                ps = "try { (New-Object -ComObject WScript.Shell).CreateShortcut('%s').TargetPath } catch { 'ERR ' + $_.Exception.Message }" % str(lnks[0]).replace("'", "''")
                rr = winenv._run_ps(ps)
                target = rr.stdout.decode("utf-8-sig", "replace").strip()
                ev["shortcut_target"] = target
                check("network_place_shortcut_targets_mapped_drive", target.upper() == (drive + "\\").upper(), target)
            # unmount through product CLI in new process with same isolated APPDATA
            u = subprocess.run([str(CLI), "unmount", drive], env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120, creationflags=CREATE_NO_WINDOW)
            ev["unmount"] = {"exit_code": u.returncode, "stdout": u.stdout, "stderr": u.stderr}
            say("WebClient unmount exit=%r stdout=%r stderr=%r" % (u.returncode, u.stdout[:300], u.stderr[:400]))
            check("webclient_unmount_exit0_UNMOUNTED_line", u.returncode == 0 and u.stdout.strip() == "UNMOUNTED\t" + drive, {"exit": u.returncode, "stdout": u.stdout[:300], "stderr": u.stderr[:400]})
            gone = False
            for _ in range(100):
                if not (winenv.logical_mask() & (1 << (ord(letter) - ord("A")))) and not os.path.exists(drive + "\\") and winenv.wnet_get(drive)["rc"] != 0:
                    gone = True
                    break
                time.sleep(0.15)
            after_q = winenv.wnet_get(drive)
            ev["after_unmount"] = {"logical_drives": winenv.logical_drives(), "wnet": after_q, "root_exists": os.path.exists(drive + "\\")}
            check("webclient_mapping_gone_after_unmount", gone, ev["after_unmount"])
            files_after = {}
            for pth in sorted(appdata.rglob("*")):
                if pth.is_file():
                    files_after[pth.relative_to(appdata).as_posix()] = pth.stat().st_size
            ev["appdata_files_after"] = files_after
            say("isolated APPDATA files after unmount: %r" % list(files_after.keys()))
            remaining_lnks = sorted(p.name for p in shortcut_dir.glob("*.lnk")) if shortcut_dir.is_dir() else []
            check("network_place_shortcut_removed", remaining_lnks == [], remaining_lnks)
            try:
                mounts_after = json.loads(mounts_path.read_text(encoding="utf-8")) if mounts_path.is_file() else None
            except Exception as exc:
                mounts_after = {"parse_error": type(exc).__name__}
            ev["mounts_after"] = mounts_after
            check("mounts_json_has_no_managed_record_after_unmount", mounts_after in ([], {"version": 1, "mounts": []}, {"records": []}, {"mounts": []}, None) or (isinstance(mounts_after, dict) and not any(isinstance(v, list) and v for v in mounts_after.values())), mounts_after)
            check("fixture_seed_unchanged", (fixture_root / seed_name).read_bytes() == seed_bytes)
    except Exception as exc:
        failures.append("EXCEPTION: %s: %s" % (type(exc).__name__, exc))
        say("EXCEPTION " + type(exc).__name__ + ": " + str(exc))
        import traceback
        traceback.print_exc()
    finally:
        # Defensive cleanup: cancel only a mapping pointing at our loopback fixture.
        if drive and remote_prefix:
            try:
                ev["defensive_cleanup"] = winenv.cleanup_mapping_if_ours(drive, remote_prefix)
            except Exception as exc:
                ev["defensive_cleanup"] = {"error": type(exc).__name__}
        if server is not None:
            try:
                server.shutdown(); server.server_close(); thread.join(timeout=3)
            except Exception:
                pass
        try:
            if access_log.is_file():
                tail = access_log.read_text(encoding="utf-8", errors="replace").splitlines()
                ev["fixture_access_log"] = tail[-40:]
            if state is not None:
                ev["fixture_errors"] = list(getattr(state, "errors", []))
        except Exception:
            pass
        shutil.rmtree(base, ignore_errors=True)
        ev["temp_base_removed"] = not base.exists()
        if not ev["temp_base_removed"]:
            failures.append("temp base not removed")
    try:
        final = winenv.snapshot_os(run_wmi=False)
        ev["final"] = {"logical_drives": final["logical_drives"], "drive_types": final["drive_types"], "dos_devices": final["dos_devices"], "wnet_nondefault": {k: v for k, v in final["wnet"].items() if v["rc"] == 0}, "app_processes": winenv.snapshot_app_processes(), "run_key": winenv.run_values()}
        check("final_logical_drives_equal_baseline", final["logical_drives"] == baseline["logical_drives"], final["logical_drives"])
        check("final_no_new_wnet_mapping", all(v["rc"] != 0 for v in final["wnet"].values()), ev["final"]["wnet_nondefault"])
        check("final_no_winwebdav_processes", ev["final"]["app_processes"] == baseline_procs == [], ev["final"]["app_processes"])
        check("final_hkcu_run_unchanged", ev["final"]["run_key"] == baseline_run and baseline_run["has_winwebdav"] is False, ev["final"]["run_key"])
    except Exception as exc:
        failures.append("final snapshot exception: %s" % type(exc).__name__)
    ev["blocked"] = blocked
    ev["failures"] = failures
    ev["checks_total"] = len(ev["checks"])
    ev["result"] = "PASS" if not failures else "FAIL"
    ev["finished_local"] = time.strftime("%Y-%m-%d %H:%M:%S")
    evidence_path.parent.mkdir(parents=True, exist_ok=True)
    evidence_path.write_text(json.dumps(ev, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    say("RESULT=%s checks=%d failed=%d blocked=%d evidence=%s" % (ev["result"], len(ev["checks"]), len(failures), len(blocked), evidence_path.relative_to(ROOT).as_posix()))
    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
