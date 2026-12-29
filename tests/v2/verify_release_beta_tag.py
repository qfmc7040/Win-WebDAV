#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Regression test: Auto Release uses incrementing v<version>-beta<N> tags and clears old releases first."""
from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / '.github' / 'workflows' / 'release.yml'
META_STEP = 'Resolve version and release tag from commit'
PUBLISH_STEP = 'Clear old releases and publish new prerelease'
SHA = '670475af34aebc83ecddc3a6213ef49106d9bcc3'
REPO = 'qfmc7040/Win-WebDAV'

checks: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: object = '') -> None:
    checks.append((name, bool(ok), str(detail)[:500]))


def extract_step_script(step_name: str) -> str:
    lines = WORKFLOW.read_text(encoding='utf-8').splitlines()
    marker = f'      - name: {step_name}'
    try:
        start = lines.index(marker)
    except ValueError:
        return ''
    run_index = None
    end = len(lines)
    for index in range(start + 1, len(lines)):
        line = lines[index]
        if re.match(r'^      - (name|uses):', line):
            end = index
            break
        if line.strip() == 'run: |' and run_index is None:
            run_index = index
    if run_index is None:
        return ''
    body: list[str] = []
    for line in lines[run_index + 1:end]:
        if not line.strip():
            body.append('')
        elif line.startswith('          '):
            body.append(line[10:])
        else:
            return ''
    return '\n'.join(body).rstrip() + '\n'


def find_shell() -> str | None:
    if os.name != 'nt':
        return None
    for name in ('pwsh', 'powershell'):
        path = shutil.which(name)
        if path:
            return path
    return None


def write_fake_gh(fake_dir: Path, releases: list[str], tags: list[str]) -> None:
    fake_dir.mkdir(parents=True, exist_ok=True)
    (fake_dir / 'releases.json').write_text(json.dumps([{'tagName': tag} for tag in releases]), encoding='utf-8')
    (fake_dir / 'release-tags.txt').write_text('\n'.join(releases) + ('\n' if releases else ''), encoding='utf-8')
    (fake_dir / 'tags.txt').write_text('\n'.join(tags) + ('\n' if tags else ''), encoding='utf-8')
    stub = [
        '@echo off',
        'setlocal EnableExtensions DisableDelayedExpansion',
        'echo %*>>"%FAKE_GH_DIR%\\calls.log"',
        'if "%~1"=="release" goto release',
        'if "%~1"=="api" goto api',
        'exit /b 2',
        ':release',
        'if "%~2"=="list" (',
        '  type "%FAKE_GH_DIR%\\release-tags.txt"',
        '  exit /b 0',
        ')',
        'if "%~2"=="delete" exit /b 0',
        'if "%~2"=="create" exit /b 0',
        'if "%~2"=="view" (',
        '  echo {"tagName":"%RELEASE_TAG%","url":"https://example.invalid/releases/tag/%RELEASE_TAG%","isPrerelease":true}',
        '  exit /b 0',
        ')',
        'exit /b 3',
        ':api',
        'type "%FAKE_GH_DIR%\\tags.txt"',
        'exit /b 0',
    ]
    (fake_dir / 'gh.cmd').write_text('\r\n'.join(stub) + '\r\n', encoding='ascii')


def run_step(shell: str, script_text: str, work_dir: Path, fake_dir: Path, extra_env: dict[str, str]) -> subprocess.CompletedProcess[bytes]:
    script_path = work_dir / 'step.ps1'
    script_path.write_text(script_text, encoding='utf-8-sig', newline='\r\n')
    env = os.environ.copy()
    env.update(extra_env)
    env['FAKE_GH_DIR'] = str(fake_dir)
    env['PATH'] = str(fake_dir) + os.pathsep + env.get('PATH', '')
    env['PATHEXT'] = '.CMD;.COM;.EXE;.BAT;' + env.get('PATHEXT', '')
    command = [shell, '-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', str(script_path)]
    return subprocess.run(command, cwd=str(work_dir), env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60, check=False)


def parse_outputs(path: Path) -> dict[str, str]:
    outputs: dict[str, str] = {}
    if not path.is_file():
        return outputs
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        if '=' in line:
            key, value = line.split('=', 1)
            outputs[key.strip()] = value.strip()
    return outputs


def meta_case(shell: str, name: str, version: str, releases: list[str], tags: list[str], expected: str) -> None:
    with tempfile.TemporaryDirectory(prefix='release-beta-') as temp:
        root = Path(temp)
        work_dir = root / 'work'
        fake_dir = root / 'fake'
        work_dir.mkdir()
        (work_dir / 'Cargo.toml').write_text(f'[workspace.package]\nversion = "{version}"\n', encoding='utf-8')
        write_fake_gh(fake_dir, releases, tags)
        output_path = root / 'github-output.txt'
        output_path.write_text('', encoding='utf-8')
        proc = run_step(shell, META_SCRIPTS['meta'], work_dir, fake_dir, {
            'GITHUB_SHA': SHA,
            'GITHUB_REPOSITORY': REPO,
            'GITHUB_OUTPUT': str(output_path),
            'GH_TOKEN': 'fake-token',
        })
        outputs = parse_outputs(output_path)
        expected_title = 'WinWebDAV ' + expected
        check(f'meta_{name}_succeeds', proc.returncode == 0, proc.stdout.decode('utf-8', 'replace')[-400:])
        check(f'meta_{name}_tag', outputs.get('tag') == expected, outputs)
        check(f'meta_{name}_title', outputs.get('title') == expected_title, outputs)
        check(f'meta_{name}_version', outputs.get('version') == version, outputs)
        calls = (fake_dir / 'calls.log').read_text(encoding='utf-8', errors='replace').splitlines() if (fake_dir / 'calls.log').exists() else []
        check(f'meta_{name}_reads_remote_releases', any(call.startswith('release list ') for call in calls), calls)
        check(f'meta_{name}_reads_remote_tags', any(call.startswith('api --paginate ') for call in calls), calls)


def publish_case(shell: str) -> None:
    old_releases = ['v0.2.0-beta3', 'v0.2.0-build.670475a', 'v0.2.0']
    new_tag = 'v0.2.0-beta4'
    with tempfile.TemporaryDirectory(prefix='release-publish-') as temp:
        root = Path(temp)
        work_dir = root / 'work'
        fake_dir = root / 'fake'
        (work_dir / 'release-meta').mkdir(parents=True)
        (work_dir / 'release-assets').mkdir()
        (work_dir / 'release-meta' / 'release-notes.md').write_text('# notes\n', encoding='utf-8')
        for asset in ('WinWebDAV-v0.2.0-beta4-win-x64.zip', 'WinWebDAV.exe', 'WinWebDAV-Setup.exe', 'SHA256SUMS.txt'):
            (work_dir / 'release-assets' / asset).write_bytes(b'asset')
        write_fake_gh(fake_dir, old_releases, old_releases)
        proc = run_step(shell, PUBLISH_SCRIPTS['publish'], work_dir, fake_dir, {
            'GH_TOKEN': 'fake-token',
            'GITHUB_REPOSITORY': REPO,
            'RELEASE_TAG': new_tag,
            'RELEASE_TITLE': 'WinWebDAV ' + new_tag,
            'RELEASE_TARGET': SHA,
        })
        output = proc.stdout.decode('utf-8', 'replace')
        calls = (fake_dir / 'calls.log').read_text(encoding='utf-8', errors='replace').splitlines() if (fake_dir / 'calls.log').exists() else []
        check('publish_succeeds', proc.returncode == 0, output[-500:])
        check('publish_lists_releases_once_first', bool(calls) and calls[0].startswith('release list '), calls)
        delete_calls = [call for call in calls if call.startswith('release delete ')]
        create_calls = [call for call in calls if call.startswith('release create ')]
        check('publish_deletes_every_old_release', len(delete_calls) == len(old_releases), calls)
        for index, old_tag in enumerate(old_releases):
            prefix = f'release delete {old_tag} '
            actual = delete_calls[index] if index < len(delete_calls) else ''
            check(f'publish_deletes_{old_tag}', actual.startswith(prefix) and ' --yes' in actual and '--cleanup-tag' not in actual, actual or calls)
        check('publish_creates_once_after_all_deletes', len(create_calls) == 1 and all(call.startswith('release delete ') for call in calls[1:calls.index(create_calls[0])]), calls)
        if create_calls:
            create = create_calls[0]
            check('publish_create_uses_new_tag', f'release create {new_tag} ' in create, create)
            check('publish_create_targets_commit', f'--target {SHA}' in create, create)
            check('publish_create_sets_title', f'--title WinWebDAV {new_tag}' in create.replace('"', ''), create)
            check('publish_create_is_prerelease', ' --prerelease' in create, create)
            check('publish_create_uploads_every_asset', all(asset in create for asset in ('WinWebDAV-v0.2.0-beta4-win-x64.zip', 'WinWebDAV.exe', 'WinWebDAV-Setup.exe', 'SHA256SUMS.txt')), create)
        check('publish_has_no_edit_upload_or_tag_cleanup', not any(token in call for call in calls for token in ('release edit', 'release upload', '--cleanup-tag')), calls)
        last_call = calls[-1] if calls else ''
        check('publish_verifies_new_release', last_call.startswith(f'release view {new_tag} '), last_call)


META_SCRIPTS = {'meta': ''}
PUBLISH_SCRIPTS = {'publish': ''}


def main() -> int:
    workflow = WORKFLOW.read_text(encoding='utf-8')
    META_SCRIPTS['meta'] = extract_step_script(META_STEP)
    PUBLISH_SCRIPTS['publish'] = extract_step_script(PUBLISH_STEP)
    meta = META_SCRIPTS['meta']
    publish = PUBLISH_SCRIPTS['publish']

    check('meta_script_extracted', bool(meta.strip()), len(meta))
    check('publish_script_extracted', bool(publish.strip()), len(publish))
    check('workflow_is_serialized_globally', re.search(r'(?ms)^concurrency:\n  group: auto-release\n  cancel-in-progress: false$', workflow) is not None)
    check('workflow_no_longer_uses_sha_concurrency', 'auto-release-${{ github.sha }}' not in workflow)
    check('workflow_has_no_legacy_build_tag', 'v$version-build' not in workflow and '-build.$short' not in workflow)
    check('meta_builds_beta_tag', '$tag = "v$version-beta$nextBeta"' in meta)
    check('meta_increments_by_one', '$nextBeta = $lastBeta + 1' in meta)
    check('meta_reads_authenticated_gh', 'GH_TOKEN: ${{ github.token }}' in workflow.split(META_STEP, 1)[1].split('Run workspace tests', 1)[0])
    check('meta_uses_numeric_max_not_lexical', '[long]::TryParse($Matches[1], [ref]$number)' in meta and '$number -gt $lastBeta' in meta)
    check('meta_escapes_version_in_pattern', "'^v' + [regex]::Escape($version) + '-beta([0-9]+)$'" in meta)
    check('meta_paginates_tags_and_limits_releases', '--paginate' in meta and '--limit 1000' in meta)
    check('meta_uses_line_output_for_tags', "--json tagName --jq '.[].tagName'" in meta and 'ConvertFrom-Json' not in meta)
    check('meta_matches_tag_suffix_case_sensitively', '-cmatch $pattern' in meta)
    check('publish_uses_line_output_for_releases', "--json tagName --jq '.[].tagName'" in publish and 'ConvertFrom-Json' not in publish)
    check('publish_deletes_with_yes', '& gh release delete $oldTag --repo $env:GITHUB_REPOSITORY --yes' in publish)
    check('publish_does_not_cleanup_git_tags', '--cleanup-tag' not in publish)
    delete_index = publish.find('gh release delete')
    create_index = publish.find('gh release create')
    check('publish_removes_old_before_creating_new', 0 <= delete_index < create_index, (delete_index, create_index))
    check('publish_removed_refresh_only_branch', 'gh release edit' not in publish and 'gh release upload' not in publish)
    for doc in ('README.md', 'README.en.md'):
        text = (ROOT / doc).read_text(encoding='utf-8')
        check(f'{doc}_documents_beta_tags', 'v0.2.0-beta1' in text and 'beta&lt;N&gt;' in text)
        check(f'{doc}_no_longer_claims_stable_release_preserved', '不替换正式 <code>v0.2.0</code> Release' not in text and 'does not replace the stable <code>v0.2.0</code> Release' not in text)

    shell = find_shell()
    if shell:
        if meta.strip() and publish.strip():
            meta_case(shell, 'fresh_repo_skips_legacy_tags', '0.2.0', ['v0.2.0-build.670475a', 'v0.2.0-build.f62e3da'], ['v0.2.0', 'v0.2.0-build.670475a', 'v0.2.0-build.f62e3da'], 'v0.2.0-beta1')
            meta_case(shell, 'increments_existing_release', '0.2.0', ['v0.2.0-beta1'], ['v0.2.0-beta1', 'v0.2.0'], 'v0.2.0-beta2')
            meta_case(shell, 'handles_multiple_release_tags', '0.2.0', ['v0.2.0-beta3', 'v0.2.0-beta12', 'v0.2.0-beta2', 'v0.2.0-beta1'], ['v0.2.0'], 'v0.2.0-beta13')
            meta_case(shell, 'empty_release_and_tag_lists', '0.2.0', [], [], 'v0.2.0-beta1')
            meta_case(shell, 'numeric_max_across_digits', '0.2.0', ['v0.2.0-beta9'], ['v0.2.0-beta9', 'v0.2.0-beta10'], 'v0.2.0-beta11')
            meta_case(shell, 'version_bump_restarts_beta', '0.2.1', ['v0.2.0-beta11'], ['v0.2.0-beta11', 'v0.2.0-beta10'], 'v0.2.1-beta1')
            meta_case(shell, 'new_version_uses_own_sequence', '0.2.1', ['v0.2.1-beta2', 'v0.2.0-beta11'], ['v0.2.1-beta2', 'v0.2.0-beta11'], 'v0.2.1-beta3')
            meta_case(shell, 'ignores_non_matching_tags', '0.2.0', ['v0.2.0-beta2-extra', 'v0.2.00-beta99', 'v0.2.0-BETA5', 'v0.2.0'], ['v0.2.0-beta2-extra', 'v0.2.00-beta99', 'v0.2.0-BETA5', 'v0.2.0'], 'v0.2.0-beta1')
            publish_case(shell)
    else:
        print('NOTE PowerShell not found; dynamic workflow checks skipped')

    failed = [c for c in checks if not c[1]]
    for name, ok, detail in checks:
        if not ok:
            print(f'FAIL {name}: {detail}')
    print(f'release beta tag: {len(checks) - len(failed)}/{len(checks)} checks passed; result={"PASS" if not failed else "FAIL"}')
    return 0 if not failed else 1


if __name__ == '__main__':
    sys.exit(main())
