#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Post-verification residue snapshot + deliverable credential-pattern scan (tests/v2).

Read-only. The secret scan is structural: the independent verifier never
received the real service password, so an exact-value match against it is not
possible here and is explicitly left to the captain/reviewer. Literal values of
suspected passwords are never printed or stored, only synthetic-vs-unclassified
counts and locations.
"""
from __future__ import annotations
import json, os, re, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE / "lib"))
import winenv  # noqa: E402
OUT = HERE / "evidence" / "cleanup-hygiene.json"

TEMP_PREFIXES = ("winwebdav-v2-", "winwebdav-gui-visibility-", "winwebdav-tray-close-probe-", "winwebdav-t6-probe-", "winwebdav-gui-autostart-")
SKIP_DIRS = {".git", ".agent-teams", "target", "dist", "__pycache__", ".dsh-ops", ".idea", ".vscode"}
TEXT_EXT = {".rs", ".md", ".txt", ".py", ".ps1", ".psm1", ".toml", ".json", ".jsonl", ".iss", ".yml", ".yaml", ".cfg", ".sh", ".bat", ".cmd", ".in", ".xml", ".manifest", ".rc", ".html", ".css", ".js", ".ts", ".c", ".h", ".props", ".lock"}
SYNTH_WORDS = ("fixture", "sentinel", "dummy", "not-real", "not_real", "synthetic", "placeholder", "example", "test-only", "testonly", "fake", "redacted", "changeme", "wrong", "badpass", "s3cret", "hunter2", "secret-for", "密码", "测试", "<redacted>", "<password>", "your-", "user-pass", "pw-", "pass-", "abc123", "correct horse", "mock-", "sample")

PATTERNS = {
    "authorization_basic_literal": re.compile(r"(?i)authorization\s*[:=]\s*[\"']?\s*basic\s+[A-Za-z0-9+/]{12,}={0,2}"),
    "url_with_userinfo": re.compile(r"[a-zA-Z][a-zA-Z0-9+.-]*://[^/\s:@\"']+:[^/\s@\"']+@[^\s/\"']+"),
    "private_key_block": re.compile(r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |ENCRYPTED )?PRIVATE KEY-----"),
    "github_token": re.compile(r"\b(?:ghp|gho|ghu|ghs|ghr|github_pat)_[A-Za-z0-9_]{20,}\b"),
    "aws_access_key": re.compile(r"\bAKIA[0-9A-Z]{16}\b"),
    "literal_password_assignment": re.compile(r"(?i)\b(?:password|passwd|pwd|passphrase)\b\s*[:=]\s*([\"'])([^\"'\r\n]{4,200})\1"),
    "cli_password_flag": re.compile(r"(?i)\s--(?:password|passwd|pass|pwd)(?:\s+|=)([^\s\"']+)"),
}


def scan_files():
    files = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for fn in filenames:
            p = Path(dirpath) / fn
            if p.suffix.lower() not in TEXT_EXT and fn not in ("LICENSE", "NOTICE", "Makefile", "Dockerfile"):
                continue
            if p.suffix.lower() in {".lock"} and p.name != "Cargo.lock":
                continue
            try:
                if p.stat().st_size > 8 * 1024 * 1024:
                    continue
                b = p.read_bytes()
            except OSError:
                continue
            if b"\x00" in b[:4096]:
                continue
            try:
                t = b.decode("utf-8")
            except UnicodeDecodeError:
                t = b.decode("utf-8", "replace")
            files.append((p, t))
    return files


def main():
    temp_root = Path(tempfile.gettempdir())
    leftovers = []
    for p in sorted(temp_root.iterdir()):
        try:
            if p.name.startswith(TEMP_PREFIXES):
                leftovers.append({"name_prefix": p.name.split("-")[0] + "-" + p.name.split("-")[1] if "-" in p.name else p.name, "is_dir": p.is_dir()})
        except OSError:
            pass
    ev = {"harness": "tests/v2/verify_hygiene.py", "time_local": time.strftime("%Y-%m-%d %H:%M:%S")}
    ev["environment_after"] = {"logical_drives": winenv.logical_drives(), "drive_types": {d: winenv.DRIVE_TYPE_NAMES.get(winenv.drive_type(d + "\\"), "?") for d in winenv.logical_drives()}, "wnet_nondefault": {k: v for k, v in winenv.wnet_snapshot().items() if v["rc"] == 0}, "app_processes": winenv.snapshot_app_processes(), "hkcu_run": winenv.run_values(), "temp_dirs_with_test_prefixes": leftovers}
    files = scan_files()
    ev["scan"] = {"root": "<workspace>", "excluded_dirs": sorted(SKIP_DIRS), "text_files_scanned": len(files), "note": "Real service credential values were never exposed to the verifier runtime; exact-value matching is not possible here. Synthetic runtime-only secrets and placeholders in tests are expected and not stored in outputs."}
    hits = []
    host_hits = []
    for p, t in files:
        rel = p.relative_to(ROOT).as_posix()
        for name, rx in PATTERNS.items():
            for m in rx.finditer(t):
                line = t.count("\n", 0, m.start()) + 1
                entry = {"file": rel, "line": line, "pattern": name}
                if name == "literal_password_assignment":
                    val = m.group(2)
                    low = val.lower()
                    synthetic = any(w in low for w in SYNTH_WORDS) or len(val) <= 4
                    entry["classification"] = "synthetic_or_placeholder" if synthetic else "UNCLASSIFIED"
                elif name == "cli_password_flag":
                    val = m.group(1)
                    low = val.lower()
                    synthetic = any(w in low for w in SYNTH_WORDS) or val.startswith(("-", "$", "<", "=", "{")) or len(val) <= 4
                    entry["classification"] = "synthetic_or_placeholder" if synthetic else "UNCLASSIFIED"
                else:
                    entry["classification"] = "REVIEW"
                hits.append(entry)
        for m in re.finditer(r"webdav\.123pan\.cn", t, re.I):
            host_hits.append({"file": rel, "line": t.count("\n", 0, m.start()) + 1})
    ev["scan"]["pattern_hits"] = hits
    ev["scan"]["unclassified_hits"] = [h for h in hits if h["classification"] == "UNCLASSIFIED"]
    ev["scan"]["review_hits"] = [h for h in hits if h["classification"] == "REVIEW"]
    ev["scan"]["synthetic_hits_count"] = sum(1 for h in hits if h["classification"] == "synthetic_or_placeholder")
    ev["scan"]["real_host_mentions"] = host_hits
    ev["scan"]["tests_v2_and_report_files_scanned"] = sorted(p.relative_to(ROOT).as_posix() for p, _ in files if p.relative_to(ROOT).as_posix().startswith("tests/v2/"))
    OUT.write_text(json.dumps(ev, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in ev["environment_after"].items()}, ensure_ascii=False))
    print("text_files_scanned", len(files), "unclassified", len(ev["scan"]["unclassified_hits"]), "review", len(ev["scan"]["review_hits"]), "synthetic_hits", ev["scan"]["synthetic_hits_count"], "real_host_mentions", len(host_hits))
    for h in ev["scan"]["unclassified_hits"][:20]:
        print(" UNCLASSIFIED", h)
    for h in ev["scan"]["review_hits"][:20]:
        print(" REVIEW", h)
    print("host mention files:", sorted({h["file"] for h in host_hits}))
    # compact synthetic hit file counts
    from collections import Counter
    c = Counter(h["file"] for h in hits if h["classification"] == "synthetic_or_placeholder")
    for k, v in sorted(c.items()):
        print("  synthetic", v, k)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
