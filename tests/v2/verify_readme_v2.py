#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Read-only documentation audit for t10 README v2 against t9 report/artifacts (tests/v2)."""
from __future__ import annotations
import hashlib, json, re, sys, time
from pathlib import Path
from collections import Counter

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OUT = HERE / "evidence" / "readme-v2-audit.json"
README = ROOT / "README.md"
REPORT = ROOT / "docs" / "verification-v2.md"
text = README.read_text(encoding="utf-8")
report = REPORT.read_text(encoding="utf-8")
lines = text.splitlines()
ev = {"harness": "tests/v2/verify_readme_v2.py", "time_local": time.strftime("%Y-%m-%d %H:%M:%S"), "readme": {"bytes": README.stat().st_size, "sha256": hashlib.sha256(README.read_bytes()).hexdigest(), "line_count_splitlines": len(lines)}, "checks": []}

def check(name, ok, detail=""):
    ev["checks"].append({"name": name, "ok": bool(ok), "detail": str(detail)[:900]})

# 1. identity + required visible license/doc phrases
exp_hash = "811fb71cb950ae793e170d4f5f4a98956adb802f47106a984d8221073a5b3570"
check("readme_hash_matches_t10_reported", ev["readme"]["sha256"] == exp_hash, ev["readme"])
check("readme_bytes_123742", ev["readme"]["bytes"] == 123742, ev["readme"]["bytes"])
check("readme_lines_822", len(lines) == 822, len(lines))
SENT = "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"
URL = "https://github.com/winfsp/winfsp"
for label, needle in [
    ("winfsp_full_copyright_sentence", SENT), ("winfsp_repo_url", URL), ("not_all_mit_statement", "许可证不是“全部 MIT”"),
    ("winfsp_gplv3_floss", "GPLv3 + FLOSS 例外"), ("winfsp_crate_lgpl3_only", "LGPL-3.0-only"), ("winfsp_sys", "winfsp-sys"),
    ("winfsp_upstream", "SnowflakePowered/winfsp-rs"), ("winfsp_archive_sha", "ab763d812d25be5ff6538bb8fa54339b5a210f5f2c26dfb589760563ee77d1d6"),
    ("winfsp_sys_archive_sha", "ccbd5e0f3ca3a2e672a38993120c825247360be56d5592e122f02dbe17595f3a"),
    ("project_mit", "本项目 WinWebDAV（MIT）"), ("lgpl_source_obligation_risk", "LGPL 静态链接要求"), ("legal_not_legal_advice", "不构成法律意见"),
]:
    n = text.count(needle)
    check("contains_" + label, n >= 1, {"occurrences": n})

# 2. required sections / topics per AC-V2-33
headings = [(i + 1, l) for i, l in enumerate(lines) if re.match(r"^#{1,3} ", l)]
ev["headings"] = [h[1] for h in headings]
for label, kw in [
    ("sec1_v2_features", "## 1. 项目简介与 v2 功能"), ("sec2_requirements", "## 2. 系统要求与运行前提"), ("sec3_hashes", "## 3. 交付产物与冻结哈希"),
    ("sec4_install", "## 4. 安装、升级与卸载"), ("sec5_gui", "## 5. GUI 快速开始"), ("sec6_modes", "## 6. 挂载模式"),
    ("sec7_capacity", "## 7. 容量策略 2A"), ("sec8_tray_close", "## 8. 托盘、关闭弹窗"), ("sec9_autostart_5c", "## 9. 开机自启与 5C 自动重挂"),
    ("sec10_cli", "## 10. CLI v2 用法"), ("sec11_build_tests", "## 11. 从源码构建与测试"), ("sec12_state_security", "## 12. 本地状态文件与安全边界"),
    ("sec13_limits_unverified", "## 13. 已知限制与未验证项"), ("sec14_troubleshooting", "## 14. 故障排查"), ("sec15_license", "## 15. 许可与第三方声明"),
    ("sec16_evidence", "## 16. 验证证据、复现与目录结构"), ("sec17_v1_history", "## 17. 历史 v1 文档与契约索引"),
]:
    check("section_" + label, kw in text)

# 3. artifact hashes/checks in README equal on-disk + report
for rel, expected in [
    ("dist/WinWebDAV.exe", "f914478fd1f9d964435f2817df29cf4c29652650dcd006bf1ae6e1d0e899355e"),
    ("dist/winwebdav-cli.exe", "d33a174317ab9f5c42fbeeb45eb91475dc2df4148e8fa805ddf9f4e3ac63f29c"),
    ("dist/WinWebDAV-Setup.exe", "2876a9939412e93a716b193f1cd60a3576c086b13288430cdf4d1cb68a2e86f1"),
    ("vendor/winfsp/winfsp-2.2.26323.msi", "36ce01f9eedbbe6842b7fb4bedc79d7d4f71983e8aceb6877b46a07b331c7e19"),
    ("vendor/winfsp/LICENSE.txt", "68ae2fa9d8e6110ebdc9a236beecf118e279f8a26530daf09c9e682c231f7879"),
    ("LICENSE", "a48be30e353c5f93fb1bd21c0b3f4dc7499e9875b78c61f5d02c011e00781436"),
]:
    actual = hashlib.sha256((ROOT / rel).read_bytes()).hexdigest()
    check("artifact_disk_hash_" + rel, actual == expected and expected in text, {"disk": actual[:16], "in_readme": expected in text, "in_report": expected in report})
for phrase in ["3,049,472", "2,782,720", "4,590,296", "2,220,032", "36,658", "1,086"]:
    check("size_listed_" + phrase.replace(",", ""), phrase in text)

# 4. counts: report table vs README statement
# Original §10 matrix only; the appended §13 supplement has supplementary per-AC rows in a different format.
original_report_part = report.split("## 11. ", 1)[0]
rows = re.findall(r"^\| (AC-V2-\d+) \| ([^|]+?) \|", original_report_part, re.M)
cnt = Counter(s.strip() for _, s in rows)
pure = sum(1 for _, s in rows if s.strip() == "PASS")
limited = sum(1 for _, s in rows if s.strip().startswith("PASS（受限"))
unv = sum(1 for _, s in rows if s.strip().startswith("未验证"))
fail = sum(1 for _, s in rows if s.strip() == "FAIL")
declared = "PASS 14 条、PASS（受限）13 条、未验证 4 条、FAIL 2 条"
check("report_has_33_ac_rows", len(rows) == 33, len(rows))
check("readme_declared_counts_equal_report_original", declared in text and pure == 14 and limited == 13 and unv == 4 and fail == 2, {"report": {"pure": pure, "limited": limited, "unverified": unv, "fail": fail}, "declared_phrase": declared})
check("ac14_is_pure_pass_in_original_report", dict(rows).get("AC-V2-14") == "PASS", dict(rows).get("AC-V2-14"))
for ac in ["AC-V2-16", "AC-V2-20", "AC-V2-27", "AC-V2-29"]:
    check("readme_lists_unverified_" + ac, ac in text and ac in report)
for token in ["230 passed / 0 failed", "app 103", "cli 23", "core 78", "fs 26", "226 passed", "PASS 14", "PASS（受限）13", "未验证 4", "FAIL 2"]:
    check("count_or_history_token_" + token, token in text, token)

# 5. risk/limitation disclosures supported by t9 evidence
for label, kw in [
    ("real_123pan_not_independent", "AC-V2-16 真实 123pan 独立复现"), ("real_hkcu_not_run_auto_review", "被工具自动审查拒绝"),
    ("webclient_read_blocked", "经 WebClient 盘符读写内容、真实授权服务 WebClient 读写未验证"), ("admin_install_not_run", "正式管理员安装、真实"), ("real_dll_missing_not_run", "真实 DLL 缺失/2.1 运行态"),
    ("tray_o3_transient", "O3"), ("rebuild_o4_24bytes", "24 字节"), ("get_volume_not_listed", "Get-Volume"),
    ("explorer_no_capacity_screenshot", "未对 Explorer 图形容量条截图"), ("known_only_fixture", "Known 仅合成受控夹具/单测验证"),
    ("fivec_real_remount_unverified", "真实 WinFsp 成功自动重挂端到端"), ("code_signing_absent", "未做 Authenticode 代码签名"),
    ("lgpl_source_risk", "存在 GPL/LGPL 义务未完成的发布风险"), ("final_review_t11_pending", "最终发布结论由谁给出"),
    ("do_not_treat_readme_as_all_pass", "当作“全部 AC 通过”的证明"),
    ("verifier_no_real_credentials_scan_limit", "无法做真实值字面匹配"), ("get-volume not infer failure", "无条目就推断挂载失败"),
]:
    check("risk_disclosure_" + label, kw in text, kw)

# 6. fenced blocks balanced and markdown relative links resolve
fences = [i + 1 for i, l in enumerate(lines) if l.startswith("~~~")]
check("tilde_fences_even", len(fences) % 2 == 0, {"count": len(fences)})
link_rx = re.compile(r"\[([^\]]+)\]\(([^)\s]+)\)")
links = []
broken = []
for m in link_rx.finditer(text):
    target = m.group(2)
    if target.startswith(("http://", "https://", "#", "mailto:")):
        continue
    path_part = target.split("#", 1)[0]
    if not path_part:
        continue
    links.append(target)
    if not (ROOT / path_part).exists():
        broken.append({"line": text.count("\n", 0, m.start()) + 1, "target": target})
check("all_relative_markdown_links_exist", not broken, {"relative_links": len(links), "broken": broken})
check("local_evidence_paths_referenced_exist", all((ROOT / p).exists() for p in ["tests/v2/evidence/pe-audit-dist-final.json", "docs/verification-v2.md", "installer/assets/INSTALL.md", "installer/assets/THIRD-PARTY-NOTICES.txt", "installer/payload-lock.json"]))
# scripts listed in README exist
for rel in ["tests/v2/verify_winfsp_e2e.py", "tests/v2/verify_webclient.py", "tests/v2/verify_static_packaging.py", "tests/v2/verify_hygiene.py", "tests/v2/lib/keep_winwebdav_topmost.py", "scripts/build-installer.ps1", "scripts/build.ps1", "installer/tools/generate_notices.py"]:
    check("listed_tool_exists_" + rel, (ROOT / rel).is_file())

# 7. historical-only tokens context counts (manual review aid)
ev["context_counts"] = {}
for token in ["e845", "cd3e", "226", "0.1.0", "GNU", "未验证", "全部通过", "不是“全部"]:
    ev["context_counts"][token] = text.count(token)
ev["pass_lines"] = [{"line": i + 1, "text": l[:220]} for i, l in enumerate(lines) if "全部通过" in l or "全绿" in l]

ev["report_sha256_before_supplement"] = hashlib.sha256(REPORT.read_bytes()).hexdigest()
ev["failed_checks"] = [c for c in ev["checks"] if not c["ok"]]
ev["checks_total"] = len(ev["checks"])
ev["result"] = "PASS" if not ev["failed_checks"] else "FAIL"
OUT.write_text(json.dumps(ev, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print("README", ev["readme"])
print("checks", ev["checks_total"], "failed", len(ev["failed_checks"]))
for c in ev["failed_checks"]:
    print(" FAIL", c)
print("report counts original", {"pure": pure, "limited": limited, "unverified": unv, "fail": fail})
print("relative links", len(links), "broken", broken)
print("context counts", ev["context_counts"])
for x in ev["pass_lines"]:
    print(" ctx", x["line"], x["text"])
print("RESULT", ev["result"])
