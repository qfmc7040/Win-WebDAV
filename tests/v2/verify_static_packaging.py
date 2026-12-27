#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Independent static packaging/license audit for WinWebDAV v2 deliverables (tests/v2)."""
from __future__ import annotations
import hashlib, json, sys, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "tests" / "v2" / "evidence" / "static-packaging.json"
SENTENCE = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
URL = "https://github.com/winfsp/winfsp"


def sha(p: Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()


def text_signals(p: Path):
    t = p.read_text(encoding="utf-8", errors="replace")
    return {
        "path": str(p.relative_to(ROOT)).replace("\\", "/"),
        "bytes": p.stat().st_size,
        "sha256": sha(p),
        "has_winfsp_sentence": SENTENCE in t,
        "has_winfsp_url": URL in t,
        "has_LGPL_3_0_only": "LGPL-3.0-only" in t,
        "has_winfsp_sys": "winfsp-sys" in t or "winfsp_sys" in t,
        "has_msi_sha256": "36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19" in t,
        "has_winwebdav_a270_sha256": "a2704bd79c0a5fc93d021fe8452b8644f785e54993eed7ad7c4a2b7bc3b22039" in t,
        "has_winwebdav_f064_sha256": "f064eea7f5cdb63416005026c9e8b7d9b8827175c6cd50f6957b972274fc8716" in t,
        "has_setup_baf4_sha256": "baf4d56ac6280caabadb4c32607f8d16bed0b73b54b6f57c4b88e3d8b0e39fa6" in t,
    }


def main():
    lock = json.loads((ROOT / "installer" / "payload-lock.json").read_text(encoding="utf-8"))
    ev = {"harness": "tests/v2/verify_static_packaging.py", "time_local": time.strftime("%Y-%m-%d %H:%M:%S"), "dist": {}, "payload_lock_checks": [], "docs": {}, "method": "static read/hash only; official Setup not installed or executed by this script"}
    for name in ("WinWebDAV.exe", "winwebdav-cli.exe", "WinWebDAV-Setup.exe"):
        p = ROOT / "dist" / name
        ev["dist"][name] = {"bytes": p.stat().st_size, "sha256": sha(p), "mtime_local": time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(p.stat().st_mtime))}
    for item in lock["payloads"]:
        src = ROOT / item["source"]
        actual = {"bytes": src.stat().st_size, "sha256": sha(src)} if src.is_file() else None
        ev["payload_lock_checks"].append({"relativePath": item["relativePath"], "source": item["source"], "lock_size": item["size"], "lock_sha256": item["sha256"], "actual": actual, "matches_lock": actual is not None and actual["bytes"] == item["size"] and actual["sha256"] == item["sha256"]})
    msi = lock["officialWinFspMsi"]
    ev["official_msi"] = {"lock": msi, "vendor_actual": {"bytes": (ROOT / "vendor/winfsp/winfsp-2.2.26323.msi").stat().st_size, "sha256": sha(ROOT / "vendor/winfsp/winfsp-2.2.26323.msi")}}
    ev["docs"]["README.md"] = text_signals(ROOT / "README.md")
    ev["docs"]["README.md"]["note"] = "README content signals at this audit run; the original t9 snapshot is preserved separately as static-packaging-t9-original.json"
    for rel in ("installer/assets/INSTALL.md", "installer/assets/THIRD-PARTY-NOTICES.txt", "installer/assets/licenses/LGPL-3.0.txt", "installer/assets/licenses/MIT.txt", "vendor/winfsp/LICENSE.txt", "LICENSE"):
        ev["docs"][rel] = text_signals(ROOT / rel)
    # License text integrity (expected hashes recorded by t8 final regression)
    ev["vendor_winfsp_license_sha256"] = sha(ROOT / "vendor/winfsp/LICENSE.txt")
    ev["project_license_sha256"] = sha(ROOT / "LICENSE")
    ev["project_license_starts_MIT"] = (ROOT / "LICENSE").read_text(encoding="utf-8", errors="replace").lstrip().startswith("MIT License")
    # Sandbox regression produced by release-dev (implementer evidence, reviewed by verifier; not executed here)
    reg_rel = "target/t8-evidence/final-ui4-sandbox-regression.json"
    reg = ROOT / reg_rel
    if reg.is_file():
        r = json.loads(reg.read_text(encoding="utf-8"))
        ev["release_dev_final_regression_reviewed"] = {
            "path": reg_rel,
            "install1_exit": r.get("install1_exit"),
            "install1_checks": r.get("install1_checks"),
            "installed": r.get("installed"),
            "msi_byte_identical_vendor": r.get("msi_byte_identical_vendor"),
            "installed_gui_strings": r.get("installed_gui_strings"),
            "installed_cli": r.get("installed_cli"),
            "uninstall_default_exit": r.get("uninstall_default_exit"),
            "default_userdata_preserved_exact": r.get("default_userdata_preserved_exact"),
            "default_run_file_removed": r.get("default_run_file_removed"),
            "default_log": r.get("default_log"),
            "install2_exit": r.get("install2_exit"),
            "uninstall_clean_exit": r.get("uninstall_clean_exit"),
            "clean_removed_owned": r.get("clean_owned_removed"),
            "clean_unknown_retained": r.get("clean_unknown_retained"),
            "clean_secrets_dir_removed": r.get("clean_secrets_dir_removed"),
            "clean_run_other_preserved": r.get("clean_run_other_preserved"),
            "clean_log": r.get("clean_log"),
            "note": "Team evidence only: SANDBOX_TEST non-admin variant of same .iss, simulated msiexec path; NOT official dist Setup, NOT real admin msiexec install, not executed by verifier."
        }
    OUT.write_text(json.dumps(ev, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    # Console summary
    print("dist:")
    for k, v in ev["dist"].items():
        print(" ", k, v["bytes"], v["sha256"])
    print("payload lock matches:", sum(1 for x in ev["payload_lock_checks"] if x["matches_lock"]), "/", len(ev["payload_lock_checks"]))
    for x in ev["payload_lock_checks"]:
        if not x["matches_lock"]:
            print("  MISMATCH", x["relativePath"])
    print("MSI vendor size/sha:", ev["official_msi"]["vendor_actual"])
    for k, v in ev["docs"].items():
        print("doc", k, "bytes", v["bytes"], "sentence", v["has_winfsp_sentence"], "url", v["has_winfsp_url"], "LGPL-3.0-only", v["has_LGPL_3_0_only"], "winfsp-sys", v["has_winfsp_sys"], "msi_sha", v["has_msi_sha256"])
    print("project LICENSE starts MIT:", ev["project_license_starts_MIT"], ev["project_license_sha256"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
