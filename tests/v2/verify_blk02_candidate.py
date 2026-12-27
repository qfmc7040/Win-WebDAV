#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent read-only verification of the BLK-02 CLI candidate (tests/v2).

Candidate is NOT the frozen dist deliverable; this audit records candidate
license/behavior/PE facts only. No product, dist, registry or network state is modified.
"""
from __future__ import annotations
import hashlib, json, os, shutil, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "lib"))
import pe_audit  # noqa: E402
import winenv  # noqa: E402

CAND = ROOT / "target" / "blk02-cli-evidence-final" / "winwebdav-cli.exe"
REL = ROOT / "target" / "release" / "winwebdav-cli.exe"
DIST = ROOT / "dist" / "winwebdav-cli.exe"
OUTDIR = HERE / "evidence" / "blk02-candidate"
OUT = OUTDIR / "audit.json"
SENT = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
URL_LINE = "WinFsp 仓库：https://github.com/winfsp/winfsp"
EXPECT = {
    "--version": (2, "201bc4a09917e44cffe8c801193476d4320cf81388a8d3d465b01b7a96e25674", 651),
    "-V": (0, "201bc4a09917e44cffe8c801193476d4320cf81388a8d3d465b01b7a96e25674", 651),
    "--help": (0, "f3289489e404cf61c3f3d8db18a44ce858f6905f6a5c7534571ce6429adf1bd3", 8593),
    "-h": (0, "f3289489e404cf61c3f3d8db18a44ce858f6905f6a5c7534571ce6429adf1bd3", 8593),
    "mount --help": (0, "f3289489e404cf61c3f3d8db18a44ce858f6905f6a5c7534571ce6429adf1bd3", 8593),
}

def sha(b): return hashlib.sha256(b).hexdigest()

def run(args, env=None, timeout=30):
    t = time.time()
    p = subprocess.run([str(CAND)] + args, env=env, capture_output=True, timeout=timeout, creationflags=0x08000000)
    return p.returncode, p.stdout, p.stderr, round(time.time() - t, 3)

def main():
    OUTDIR.mkdir(parents=True, exist_ok=True)
    checks = []
    def check(name, ok, detail=""):
        checks.append({"name": name, "ok": bool(ok), "detail": str(detail)[:800]})
        print(("PASS " if ok else "FAIL ") + name + ((" :: " + str(detail)[:200]) if detail else ""))
    ev = {"harness": "tests/v2/verify_blk02_candidate.py", "time_local": time.strftime("%Y-%m-%d %H:%M:%S"), "candidate": str(CAND.relative_to(ROOT)), "checks": []}
    raw = CAND.read_bytes()
    ev["identity"] = {"bytes": len(raw), "sha256": sha(raw), "target_release_sha256": sha(REL.read_bytes()), "dist_cli_sha256": sha(DIST.read_bytes()), "dist_cli_bytes": DIST.stat().st_size, "dist_is_candidate": DIST.read_bytes() == raw}
    check("candidate_size_2791424", len(raw) == 2791424, len(raw))
    check("candidate_sha_f064eea7", sha(raw) == "f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716", sha(raw))
    check("candidate_equals_target_release", raw == REL.read_bytes())
    check("dist_cli_still_old_d33_not_candidate", sha(DIST.read_bytes()).startswith("d33a1743") and DIST.read_bytes() != raw, sha(DIST.read_bytes()))
    print("candidate", ev["identity"])
    # PE audit (same parser as t9 report)
    pe = pe_audit.audit(CAND)
    ev["pe"] = {k: pe[k] for k in ("bytes", "sha256", "machine", "is_x64", "is_pe32plus", "subsystem", "subsystem_name", "regular_imports", "delay_imports", "winfsp_in_regular_imports", "winfsp_in_delay_imports", "dynamic_crt_imports")}
    check("pe_x64_pe32plus_cui", pe["is_x64"] and pe["is_pe32plus"] and pe["subsystem_name"] == "WINDOWS_CUI", {"machine": pe["machine"], "subsystem": pe["subsystem_name"]})
    check("pe_winfsp_only_delayload", not pe["winfsp_in_regular_imports"] and pe["winfsp_in_delay_imports"] and pe["delay_imports"] == ["winfsp-x64.dll"], pe["delay_imports"])
    check("pe_no_dynamic_crt", pe["dynamic_crt_imports"] == [], pe["dynamic_crt_imports"])
    # Raw binary literals (UTF-8)
    literals = [
        "许可与第三方声明：", "WinWebDAV 自身源码采用 MIT 许可证；发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）。",
        SENT, "WinFsp 仓库：", "https://github.com/winfsp/winfsp",
        "WinFsp 是独立的第三方组件（GPLv3 + FLOSS 例外）；本程序运行时延迟加载已安装的官方 WinFsp 2.2。",
        "不能将整个二进制描述为仅 MIT",
    ]
    ev["raw_literal_counts"] = {s: raw.count(s.encode("utf-8")) for s in literals}
    for i, s in enumerate(literals):
        check("binary_utf8_literal_%d" % i, raw.count(s.encode("utf-8")) >= 1, {"count": raw.count(s.encode("utf-8")), "text_prefix": s[:40]})
    # Version/help outputs
    outs = {}
    for args in ("--version", "-V", "--help", "-h", "mount --help"):
        rc, out, err, secs = run(args.split())
        rec = {"exit": rc, "stdout_bytes": len(out), "stdout_sha256": sha(out), "stderr_bytes": len(err), "stderr_sha256": sha(err), "seconds": secs}
        outs[args] = (out, err)
        ev["runs"] = ev.get("runs", {}); ev["runs"][args] = rec
        check("run_%s_exit0" % args.replace(" ", "_"), rc == 0, rc)
        check("run_%s_stderr_empty" % args.replace(" ", "_"), err == b"", err[:80])
        check("run_%s_stdout_len_hash" % args.replace(" ", "_"), len(out) == EXPECT[args][2] and sha(out) == EXPECT[args][1] and (rc == 0 or args != "--version"), rec)
    vout, verr = outs["--version"]
    vtext = vout.decode("utf-8")
    vlines = vtext.split("\n")
    if vlines and vlines[-1] == "": vlines = vlines[:-1]
    ev["version_text_lines"] = vlines
    ev["version_line_count_excluding_final_newline"] = len(vlines)
    check("version_first_line_exact", vlines[0] == "winwebdav-cli 0.2.0", vlines[:2])
    check("version_second_line_blank", len(vlines) > 1 and vlines[1] == "", vlines[:3])
    check("version_copyright_exact_single_line_once", vlines.count(SENT) == 1 and vlines.count(URL_LINE) == 1 and SENT != URL_LINE, {"sentence_count": vlines.count(SENT), "url_line_count": vlines.count(URL_LINE)})
    check("version_copyright_line_exact", SENT in vlines)
    check("version_url_line_exact", URL_LINE in vlines)
    block = ("\n".join(vlines[2:]) + "\n").encode("utf-8")
    ev["license_block"] = {"bytes": len(block), "sha256": sha(block), "lines": vlines[2:]}
    check("version_license_block_630_bytes", len(block) == 630, len(block))
    check("version_raw_utf8_no_crlf_no_ansi", b"\r" not in vout and b"\x1b" not in vout and vtext.startswith("winwebdav-cli 0.2.0\n\n许可与第三方声明：\n"))
    # Help identical across entries and ends with same notice block
    houts = [outs[k][0] for k in ("--help", "-h", "mount --help")]
    check("three_help_outputs_byte_identical", houts[0] == houts[1] == houts[2])
    check("help_ends_with_same_license_block", all(h.endswith(block) for h in houts))
    htext = houts[0].decode("utf-8")
    check("help_retains_old_contract_needles", all(s in htext for s in ["winwebdav-cli --help | -h", "--mode <MODE>", "winwebdav-cli unmount <DRIVE>", "WinFsp 2.2 不可用返回 WINFS_UNAVAILABLE"]))
    check("help_copyright_and_url_each_once", htext.count(SENT) == 1 and htext.count(URL_LINE) == 1, {"sentence": htext.count(SENT), "url": htext.count(URL_LINE)})
    # Semantically distinct license statements (no "only MIT" claim; LGPL binary warning)
    blocktext = block.decode("utf-8")
    check("notice_distinguishes_source_MIT_from_binary_LGPL", "自身源码采用 MIT" in blocktext and "发行二进制还包含 LGPL-3.0-only 组件（winfsp 与 winfsp-sys）" in blocktext and "不能将整个二进制描述为仅 MIT" in blocktext)
    check("notice_states_winfsp_gplv3_floss_independent", "WinFsp 是独立的第三方组件（GPLv3 + FLOSS 例外）" in blocktext)
    check("notice_states_official_delayed_22_static_lgpl", "运行时延迟加载已安装的官方 WinFsp 2.2" in blocktext and "静态链接了上述 LGPL-3.0-only 组件" in blocktext)
    # version extra
    rc, out, err, secs = run(["--version", "extra"])
    rec = {"exit": rc, "stdout_bytes": len(out), "stderr_bytes": len(err), "stderr_sha256": sha(err), "stderr_text": err.decode("utf-8", "replace"), "seconds": secs}
    ev["runs"]["--version extra"] = rec
    elines = [x for x in err.decode("utf-8", "replace").splitlines() if x]
    check("version_extra_exit2_stdout_empty_stderr_single_USAGE", rc == 2 and out == b"" and len(err) == 47 and len(elines) == 1 and elines[0].startswith("ERROR\tUSAGE\t") and "winwebdav-cli 0.2.0" not in rec["stderr_text"] and SENT not in rec["stderr_text"], rec)
    # status isolated and zero writes
    temp = Path(tempfile.mkdtemp(prefix="winwebdav-v2-blk02-status-"))
    try:
        env = os.environ.copy(); env["APPDATA"] = str(temp)
        rc, out, err, secs = run(["status"], env=env)
        files = sorted(p.relative_to(temp).as_posix() for p in temp.rglob("*"))
        ev["runs"]["status isolated"] = {"exit": rc, "stdout_text": out.decode("utf-8", "replace"), "stdout_sha256": sha(out), "stderr_bytes": len(err), "isolated_files": files, "seconds": secs}
        check("status_exit0_exact_machine_line_no_notice", rc == 0 and out == b"WINFS\tavailable\t2.2\n" and err == b"", ev["runs"]["status isolated"])
        check("status_isolated_appdata_zero_writes", files == [], files)
    finally:
        shutil.rmtree(temp, ignore_errors=True)
    ev["temp_status_dir_removed"] = not temp.exists()
    check("temp_status_dir_removed", not temp.exists())
    # No residue / registry expectation unchanged
    ev["residue"] = {"app_processes": winenv.snapshot_app_processes(), "hkcu_run": winenv.run_values()}
    check("no_app_process_residue", ev["residue"]["app_processes"] == [], ev["residue"]["app_processes"])
    check("hkcu_run_still_no_winwebdav", ev["residue"]["hkcu_run"]["has_winwebdav"] is False, ev["residue"]["hkcu_run"])
    ev["checks"] = checks
    ev["failed"] = [c for c in checks if not c["ok"]]
    ev["result"] = "PASS" if not ev["failed"] else "FAIL"
    OUT.write_text(json.dumps(ev, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("RESULT=%s checks=%d failed=%d evidence=%s" % (ev["result"], len(checks), len(ev["failed"]), OUT.relative_to(ROOT).as_posix()))
    return 0 if not ev["failed"] else 1

if __name__ == "__main__":
    raise SystemExit(main())
