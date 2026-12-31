#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Generate a deterministic Chinese changelog from Git commits for CI releases.

Only the Python standard library and a local Git checkout are required.
Documents-only commits never start the workflow, but if such commits sit between
two builds they are still listed under "文档" in the next release notes.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path


CATEGORY_ORDER = [
    ("breaking", "破坏性变更"),
    ("feat", "新增功能"),
    ("fix", "问题修复"),
    ("perf", "性能优化"),
    ("refactor", "重构"),
    ("docs", "文档"),
    ("test", "测试"),
    ("build", "构建与发布"),
    ("ci", "持续集成"),
    ("style", "代码样式"),
    ("chore", "维护杂项"),
    ("revert", "回退"),
    ("other", "其他变更"),
]

TYPE_TO_CATEGORY = {
    "feat": "feat",
    "fix": "fix",
    "perf": "perf",
    "refactor": "refactor",
    "docs": "docs",
    "doc": "docs",
    "test": "test",
    "tests": "test",
    "build": "build",
    "ci": "ci",
    "style": "style",
    "chore": "chore",
    "revert": "revert",
}

CONVENTIONAL = re.compile(
    r"^(?P<type>[A-Za-z]+)(?:\((?P<scope>[^)\r\n]+)\))?(?P<bang>!)?:\s*(?P<desc>.+)$"
)
BREAKING_FOOTER = re.compile(r"(?im)^BREAKING[ -]CHANGE:\s*(.+)$")
DOCS_WORD = re.compile(r"\b(readme|docs?|documentation|changelog)\b", re.IGNORECASE)
DOCS_VERB = re.compile(r"^(update|add|fix|improve|revise|rewrite|clarify|edit)\b", re.IGNORECASE)


def classify(subject: str, body: str = "") -> tuple[str, str, str]:
    """Return (category, scope, description) for a commit.

    Supports Conventional Commits such as "feat(tray): ...!" and the older
    free-form history (README updates, release commits, initial import).
    """
    subject = subject.strip()
    match = CONVENTIONAL.match(subject)
    category = ""
    scope = ""
    desc = subject
    breaking = bool(BREAKING_FOOTER.search(body))
    if match:
        kind = match.group("type").lower()
        scope = (match.group("scope") or "").strip()
        desc = match.group("desc").strip()
        category = TYPE_TO_CATEGORY.get(kind, "other")
        if match.group("bang"):
            breaking = True
        if breaking:
            desc = desc.rstrip("。.!！ ") + "（破坏性变更）"
    elif subject.lower().startswith('revert "'):
        category = "revert"
    elif DOCS_WORD.search(subject) and DOCS_VERB.match(subject):
        category = "docs"
    elif re.match(r"^(release|publish)\b", subject, re.IGNORECASE) or subject.lower().startswith("bump version"):
        category = "build"

    if breaking:
        category = "breaking"
    if not category:
        category = "other"
    return category, scope, desc


def escape_markdown(text: str) -> str:
    """Escape inline Markdown metacharacters in untrusted commit subjects."""
    out = []
    for ch in text:
        if ch in "\\`*_{}[]<>#|":
            out.append("\\" + ch)
        else:
            out.append(ch)
    return "".join(out)


def run_git(root: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", *args],
        cwd=str(root),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if proc.returncode != 0:
        message = proc.stderr.decode("utf-8", "replace").strip()
        raise RuntimeError(f"git {' '.join(args)} failed: {message}")
    return proc.stdout.decode("utf-8", "replace")


def normalize_repo(root: Path, explicit: str) -> str:
    repo = explicit.strip() or os.environ.get("GITHUB_REPOSITORY", "").strip()
    if repo:
        return repo
    try:
        remote = run_git(root, "remote", "get-url", "origin").strip()
    except RuntimeError:
        return ""
    # https://github.com/owner/repo(.git) / git@github.com:owner/repo(.git)
    match = re.search(r"github\.com[/:]([^/]+/[^/]+?)(?:\.git)?$", remote)
    return match.group(1) if match else ""


def rev_parse(root: Path, rev: str) -> str:
    return run_git(root, "rev-parse", "--verify", f"{rev}^{{commit}}").strip()


def resolve_previous_tag(root: Path, to: str) -> str:
    """Find the nearest reachable tag before the released commit (HEAD^)."""
    line = run_git(root, "rev-list", "--parents", "-n", "1", to).strip()
    parts = line.split()
    if len(parts) < 2:
        return ""
    parent = parts[1]
    proc = subprocess.run(
        ["git", "describe", "--tags", "--abbrev=0", parent],
        cwd=str(root),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if proc.returncode != 0:
        return ""
    return proc.stdout.decode("utf-8", "replace").strip()


def collect_commits(root: Path, to: str, previous_tag: str) -> list[dict[str, str]]:
    revision = f"{previous_tag}..{to}" if previous_tag else to
    sep_record, sep_field = "\x1e", "\x1f"
    raw = run_git(
        root,
        "log",
        "--no-merges",
        f"--format=%H{sep_field}%s{sep_field}%b{sep_record}",
        revision,
    )
    commits = []
    for record in raw.split(sep_record):
        record = record.lstrip("\r\n")
        if not record.strip():
            continue
        parts = record.split(sep_field)
        if len(parts) < 2:
            continue
        sha, subject = parts[0].strip(), parts[1].strip()
        body = parts[2].strip() if len(parts) > 2 else ""
        category, scope, desc = classify(subject, body)
        commits.append(
            {
                "sha": sha,
                "subject": subject,
                "category": category,
                "scope": scope,
                "desc": desc,
            }
        )
    return commits


def render_notes(
    *,
    commits: list[dict[str, str]],
    version: str,
    tag: str,
    to_sha: str,
    previous_tag: str,
    repo: str,
    server: str = "https://github.com",
    run_url: str = "",
) -> str:
    base = f"{server.rstrip('/')}/{repo}" if repo else ""
    short = to_sha[:7]

    def commit_link(sha: str) -> str:
        if base:
            return f"[{sha[:7]}]({base}/commit/{sha})"
        return f"{sha[:7]}"

    lines: list[str] = ["## 本次更新", ""]
    grouped: dict[str, list[dict[str, str]]] = {key: [] for key, _ in CATEGORY_ORDER}
    for commit in commits:
        grouped[commit["category"]].append(commit)

    wrote_any = False
    for key, title in CATEGORY_ORDER:
        entries = grouped[key]
        if not entries:
            continue
        wrote_any = True
        lines.extend([f"### {title}", ""])
        for commit in entries:
            desc = escape_markdown(commit["desc"])
            if commit["scope"]:
                desc = f"**{escape_markdown(commit['scope'])}**：{desc}"
            lines.append(f"- {desc}（{commit_link(commit['sha'])}）")
        lines.append("")
    if not wrote_any:
        lines.extend(["本次发布没有新的非合并提交。", ""])

    lines.extend(["### 构建信息", ""])
    lines.append(f"- 版本：{escape_markdown(version)}")
    lines.append(f"- 自动发布标签：{escape_markdown(tag)}")
    lines.append(f"- 提交：{commit_link(to_sha)}")
    if previous_tag:
        safe_prev = escape_markdown(previous_tag)
        if base:
            compare = f"{base}/compare/{previous_tag}...{to_sha}"
            lines.append(f"- 提交范围：{safe_prev}...{short}（[查看完整对比]({compare})）")
        else:
            lines.append(f"- 提交范围：{safe_prev}...{short}")
    else:
        lines.append("- 提交范围：未找到更早的标签，本次包含当前分支的全部历史提交。")
    if run_url:
        lines.append(f"- 构建日志：[GitHub Actions]({run_url})")
    lines.extend(
        [
            "",
            "> 本更新日志由工作流根据 Git 提交记录自动生成。构建产物为 Windows x64 便携包，未签名；正式安装器仍按仓库发布流程单独构建。",
            "",
        ]
    )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="workspace version, e.g. 0.2.1")
    parser.add_argument("--tag", required=True, help="release tag being published")
    parser.add_argument("--to", default="HEAD", help="released commit (default HEAD)")
    parser.add_argument("--from-tag", default="", help="override the previous tag/commit range start")
    parser.add_argument("--output", required=True, help="UTF-8 Markdown file to write")
    parser.add_argument("--repo", default="", help="owner/repo; defaults to GITHUB_REPOSITORY or origin")
    parser.add_argument("--server", default=os.environ.get("GITHUB_SERVER_URL", "https://github.com"))
    args = parser.parse_args(argv)

    root = Path(__file__).resolve().parent.parent
    try:
        to_sha = rev_parse(root, args.to)
        previous = args.from_tag.strip() or resolve_previous_tag(root, to_sha)
        if previous:
            rev_parse(root, previous)  # validate before asking git log for a range
        repo = normalize_repo(root, args.repo)
        run_url = ""
        if os.environ.get("GITHUB_RUN_ID") and repo:
            run_url = f"{args.server.rstrip('/')}/{repo}/actions/runs/{os.environ['GITHUB_RUN_ID']}"
            if os.environ.get("GITHUB_RUN_ATTEMPT"):
                run_url += f"/attempts/{os.environ['GITHUB_RUN_ATTEMPT']}"
        commits = collect_commits(root, to_sha, previous)
        notes = render_notes(
            commits=commits,
            version=args.version,
            tag=args.tag,
            to_sha=to_sha,
            previous_tag=previous,
            repo=repo,
            server=args.server,
            run_url=run_url,
        )
    except RuntimeError as error:
        print(f"generate-release-notes: {error}", file=sys.stderr)
        return 1

    output = Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(notes, encoding="utf-8", newline="\n")
    print(f"release notes written: {output} ({len(commits)} commits, previous tag: {previous or 'none'})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
