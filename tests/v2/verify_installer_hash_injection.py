#!/usr/bin/env python3
"""Regression test: installer post-install hashes are injected, never hard-coded in WinWebDAV.iss."""
from __future__ import annotations
import hashlib
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ISS = ROOT / "installer" / "WinWebDAV.iss"
LOCK = ROOT / "installer" / "payload-lock.json"
BUILD = ROOT / "scripts" / "build-installer.ps1"
MANIFEST = ROOT / "target" / "t8-inno-build" / "payload-hashes.generated.iss"

# Contract shared with scripts/build-installer.ps1 ($roleHashMacros).
ROLE_MACROS = {
    "app-exe": "AppExeSha256",
    "cli-exe": "CliExeSha256",
    "official-winfsp-msi": "WinFspMsiSha256",
    "project-license": "ProjectLicenseSha256",
    "winfsp-license": "WinFspLicenseSha256",
    "lgpl-3.0-text": "Lgpl30LicenseSha256",
    "gpl-3.0-text": "Gpl30LicenseSha256",
    "mit-text": "MitLicenseSha256",
    "apache-2.0-text": "Apache20LicenseSha256",
    "unicode-3.0-text": "Unicode30LicenseSha256",
    "third-party-notices": "ThirdPartyNoticesSha256",
    "install-guide": "InstallGuideSha256",
}

checks: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: object = "") -> None:
    checks.append((name, bool(ok), str(detail)[:300]))


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def main() -> int:
    payloads = json.loads(LOCK.read_text(encoding="utf-8"))["payloads"]
    iss_text = ISS.read_text(encoding="utf-8-sig")
    build_text = BUILD.read_text(encoding="utf-8-sig")

    literals = re.findall(r"(?i)\b[0-9a-f]{64}\b", iss_text)
    check("iss_has_no_sha256_literals", not literals, literals[:3])
    check("iss_requires_injected_manifest", "#ifndef PAYLOAD_HASHES_INJECTED" in iss_text and "#error" in iss_text)

    roles = [p["role"] for p in payloads]
    check("role_map_covers_exactly_lock_roles", set(roles) == set(ROLE_MACROS), sorted(set(roles) ^ set(ROLE_MACROS)))
    check("role_map_is_one_to_one", len(set(ROLE_MACROS.values())) == len(ROLE_MACROS))
    for role, macro in ROLE_MACROS.items():
        pattern = r"""['"]""" + re.escape(role) + r"""['"]\s*=\s*['"]""" + re.escape(macro) + r"""['"]"""
        check(f"build_script_maps_{role}", re.search(pattern, build_text) is not None, macro)

    check("build_script_generates_manifest", "'payload-hashes.generated.iss'" in build_text and '#define {0} "{1}"' in build_text)
    check("build_script_injects_manifest", "$isccArgs.Add('--include=' + $payloadHashInclude)" in build_text)
    check("build_script_has_literal_guard", "Assert-InstallerUsesInjectedHashes" in build_text and "hard-coded SHA-256 literal" in build_text)
    check("build_script_no_longer_passes_exe_hashes_by_define", "--define=AppExeSha256" not in build_text and "--define=CliExeSha256" not in build_text)

    block = re.search(r"(?ms)^function VerifyInstalledPayload\b.*?^end;", iss_text)
    check("verify_function_found", block is not None)
    msi_name_match = re.search(r'(?m)^#define WinFspMsiName\s+"([^"]+)"', iss_text)
    check("winfsp_msi_name_define_found", msi_name_match is not None)
    found: dict[str, str] = {}
    if block and msi_name_match:
        msi_name = msi_name_match.group(1)
        for raw_path, arg in re.findall(r"ShaMatches\(App \+ '([^']+)', '([^']+)'\)", block.group(0)):
            rel = raw_path[1:] if raw_path.startswith("\\") else raw_path
            rel = rel.replace("{#WinFspMsiName}", msi_name).replace("\\", "/")
            ref = re.fullmatch(r"\{#([A-Za-z_][A-Za-z0-9_]*)\}", arg)
            check(f"verifies_{rel}_via_injected_macro", ref is not None, arg)
            if ref:
                found[rel] = ref.group(1)
    expected = {p["relativePath"]: ROLE_MACROS[p["role"]] for p in payloads}
    check(
        "verify_function_matches_lock_exactly",
        found == expected,
        {"missing": sorted(set(expected) - set(found)), "extra": sorted(set(found) - set(expected)), "wrong": [k for k in expected if k in found and found[k] != expected[k]]},
    )

    if MANIFEST.is_file():
        manifest = MANIFEST.read_text(encoding="utf-8-sig")
        defs = dict(re.findall(r'(?m)^#define\s+([A-Za-z_][A-Za-z0-9_]*)\s+"([0-9a-f]{64})"$', manifest))
        check("generated_manifest_has_sentinel", "#define PAYLOAD_HASHES_INJECTED" in manifest)
        check("generated_manifest_has_one_hash_per_locked_payload", set(defs) == set(ROLE_MACROS.values()), sorted(set(defs) ^ set(ROLE_MACROS.values())))
        for p in payloads:
            macro = ROLE_MACROS[p["role"]]
            actual = sha((ROOT / p["source"]).read_bytes())
            if p["role"] in ("app-exe", "cli-exe"):
                # Production uses frozen executables; prerelease snapshots use the rebuilt executables actually packaged.
                check(f"manifest_{macro}_is_validated_actual_exe", defs.get(macro) == actual, f"manifest={defs.get(macro)} actual={actual}")
            else:
                check(f"manifest_{macro}_equals_lock_and_source", defs.get(macro) == p["sha256"] == actual, f"manifest={defs.get(macro)} lock={p['sha256']} actual={actual}")
    else:
        print("NOTE generated manifest not present yet; static checks only (run scripts/build-installer.ps1 to produce it)")

    failed = [c for c in checks if not c[1]]
    for name, ok, detail in checks:
        if not ok:
            print(f"FAIL {name}: {detail}")
    print(f"installer hash injection: {len(checks) - len(failed)}/{len(checks)} checks passed; result={'PASS' if not failed else 'FAIL'}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
