#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Build a deterministic CANDIDATE/formal corresponding-source offer archive for WinWebDAV 0.2.1.

Scope: only source, build/install scripts, licenses/notices and pinned upstream LGPL crate archives.
Never includes target/, .git/, .agent-teams/, dist binaries, runtime evidence, caches or user data.
The archive is a packaging artifact only: publishing it and confirming it satisfies LGPLv3 obligations
requires the release owner's authorization and legal/reviewer confirmation.
"""
import argparse
import hashlib
import json
import os
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
PRODUCT = 'WinWebDAV'
VERSION = '0.2.1'
ZIP_PREFIX = PRODUCT + '-' + VERSION + '-corresponding-source'
ROOT_FILES = ['.gitignore', 'Cargo.lock', 'Cargo.toml', 'LICENSE', 'README.md', 'rust-toolchain.toml']
SOURCE_DIRS = ['.cargo', 'crates', 'docs', 'installer', 'scripts', 'tests', 'vendor']
SKIP_PARTS = {'target', '.git', '.agent-teams', '__pycache__', '.pytest_cache', 'node_modules', '.idea', '.vscode'}
SKIP_PREFIXES = ('tests/v2/evidence/', 'tests/e2e/evidence/', 'tests/v2/__pycache__/')
SKIP_SUFFIXES = ('.pyc', '.pyo', '.log', '.tmp', '.pdb', '.rlib', '.rmeta', '.obj', '.o')
SKIP_NAMES = {'.DS_Store', 'Thumbs.db'}
DENY_NAME_PATTERNS = [re.compile(p, re.I) for p in [r'^\.env($|\.)', r'\.secret$', r'\.dpapi$', r'\.pem$', r'\.key$', r'\.pfx$', r'\.p12$', r'^id_rsa', r'^id_ed25519']]
PRIVATE_KEY_MARKER = re.compile(rb'-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----')
UPSTREAM_LGPL = [
    {'name': 'winfsp', 'version': '0.13.3+winfsp-2.1', 'sha256': 'ab763d812d25be5ff6538bb8fa54339b5a210f5f2c26dfb589760563ee77d1d6', 'license': 'LGPL-3.0-only', 'note': 'Unmodified upstream crate; checksum equals Cargo.lock.'},
    {'name': 'winfsp-sys', 'version': '0.12.2+winfsp-2.1', 'sha256': 'ccbd5e0f3ca3a2e672a38993120c825247360be56d5592e122f02dbe17595f3a', 'license': 'LGPL-3.0-only', 'note': 'Upstream archive before project vendor/winfsp-sys modifications; lock is patched to local path.'},
]


def sha256_bytes(data):
    return hashlib.sha256(data).hexdigest()


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def skip_rel(rel):
    p = PurePosixPath(rel)
    if any(part in SKIP_PARTS for part in p.parts):
        return True
    if any(rel.startswith(pre) for pre in SKIP_PREFIXES):
        return True
    if p.name in SKIP_NAMES or p.suffix.lower() in SKIP_SUFFIXES:
        return True
    if any(rx.search(p.name) for rx in DENY_NAME_PATTERNS):
        return True
    return False


def collect_worktree_files():
    files = []
    for rel in ROOT_FILES:
        path = ROOT / rel
        if not path.is_file() or path.is_symlink():
            raise SystemExit('ERROR: required root source file missing or symlink: ' + rel)
        files.append(rel)
    ignored = []
    for top in SOURCE_DIRS:
        base = ROOT / top
        if not base.is_dir():
            raise SystemExit('ERROR: required source directory missing: ' + top)
        for dirpath, dirnames, filenames in os.walk(base, followlinks=False):
            rel_dir = Path(dirpath).relative_to(ROOT).as_posix()
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_PARTS and not skip_rel((rel_dir + '/' + d).lstrip('./')))
            for name in sorted(filenames):
                full = Path(dirpath) / name
                rel = full.relative_to(ROOT).as_posix()
                if full.is_symlink():
                    raise SystemExit('ERROR: refusing symlink in source offer tree: ' + rel)
                if skip_rel(rel):
                    ignored.append(rel)
                    continue
                if not full.is_file():
                    continue
                files.append(rel)
    return sorted(set(files)), sorted(set(ignored))


def find_crate(cache_dir, name, version, expected):
    version_dir = str(version).replace('+', '+')
    pattern = name + '-' + version + '.crate'
    candidates = sorted(cache_dir.glob('*/' + pattern))
    matches = []
    for c in candidates:
        if c.is_file() and sha256_file(c).lower() == expected.lower():
            matches.append(c)
    if not matches:
        return None, []
    return matches[0], [str(c) for c in candidates]


def main():
    ap = argparse.ArgumentParser(description='Build deterministic WinWebDAV corresponding-source CANDIDATE/formal zip')
    ap.add_argument('--output', required=True, help='zip path (use target/... for candidates; never dist)')
    ap.add_argument('--candidate', action='store_true', help='mark as CANDIDATE/NOT FOR PUBLICATION; allow payload-lock mismatches')
    ap.add_argument('--with-all-dependency-crates', action='store_true', help='also bundle every cached .crate in the Windows x64 dependency snapshot')
    ap.add_argument('--cache-dir', default='', help='override Cargo registry cache dir (default: $CARGO_HOME or ~/.cargo/registry/cache)')
    ap.add_argument('--source-date-epoch', type=int, default=1798329600, help='fixed ZIP timestamp/date (default 2026-12-27T00:00:00Z)')
    args = ap.parse_args()
    out = Path(args.output)
    if not out.is_absolute():
        out = (Path.cwd() / out).resolve()
    try:
        out.relative_to(ROOT / 'dist')
        raise SystemExit('ERROR: refusing to write a source archive into dist')
    except ValueError:
        pass
    cache_root = Path(args.cache_dir) if args.cache_dir else Path(os.environ.get('CARGO_HOME') or (Path.home() / '.cargo')) / 'registry' / 'cache'
    if not cache_root.is_dir():
        raise SystemExit('ERROR: Cargo registry cache dir not found: ' + str(cache_root))

    lock = json.loads((ROOT / 'installer' / 'payload-lock.json').read_text(encoding='utf-8'))
    lock_status = []
    mismatches = []
    for p in lock['payloads']:
        src = ROOT / p['source']
        actual = sha256_file(src) if src.is_file() else None
        size = src.stat().st_size if src.is_file() else None
        ok = actual == p['sha256'] and size == p['size']
        lock_status.append({'role': p['role'], 'source': p['source'], 'expectedSha256': p['sha256'], 'actualSha256': actual, 'expectedSize': p['size'], 'actualSize': size, 'matches': ok})
        if not ok:
            mismatches.append(p['source'])
    if mismatches and not args.candidate:
        raise SystemExit('ERROR: worktree does not match installer/payload-lock.json: ' + ', '.join(mismatches) + ' ; update lock/.iss and rebuild before creating a formal archive, or use --candidate.')

    files, ignored = collect_worktree_files()
    worktree_entries = []
    for rel in files:
        full = ROOT / rel
        data = full.read_bytes()
        if PRIVATE_KEY_MARKER.search(data):
            raise SystemExit('ERROR: private-key marker found in file refused for archive: ' + rel)
        worktree_entries.append({'path': rel, 'size': len(data), 'sha256': sha256_bytes(data)})

    upstream_entries = []
    upstream_missing = []
    for meta in UPSTREAM_LGPL:
        path, candidates = find_crate(cache_root, meta['name'], meta['version'], meta['sha256'])
        if path is None:
            upstream_missing.append(meta['name'] + ' ' + meta['version'])
            continue
        upstream_entries.append({'name': meta['name'], 'version': meta['version'], 'license': meta['license'], 'sha256': meta['sha256'], 'archivePath': str(path), 'archiveName': path.name, 'archiveBytes': path.stat().st_size, 'note': meta['note']})
    if upstream_missing:
        raise SystemExit('ERROR: required upstream LGPL crate archive(s) missing/unverified in Cargo cache: ' + ', '.join(upstream_missing))

    dep_entries = []
    if args.with_all_dependency_crates:
        snapshot = json.loads((ROOT / 'installer' / 'deps-license-snapshot.json').read_text(encoding='utf-8'))
        for p in snapshot['packages']:
            if p['name'] == 'winfsp':
                continue
            path, candidates = find_crate(cache_root, p['name'], p['version'], p['checksum'])
            if path is None:
                raise SystemExit('ERROR: cached archive missing/unverified: %s %s expected %s' % (p['name'], p['version'], p['checksum']))
            dep_entries.append({'name': p['name'], 'version': p['version'], 'sha256': p['checksum'], 'archiveName': path.name, 'archiveBytes': path.stat().st_size})

    artifacts = {}
    for name in ['WinWebDAV.exe', 'winwebdav-cli.exe', 'WinWebDAV-Setup.exe']:
        p = ROOT / 'dist' / name
        if p.is_file():
            artifacts[name] = {'size': p.stat().st_size, 'sha256': sha256_file(p)}
    generated = '2026-12-27T00:00:00Z'
    manifest = {
        'schema': 'winwebdav-corresponding-source-manifest/1',
        'product': PRODUCT, 'version': VERSION, 'kind': 'CANDIDATE-NOT-FOR-PUBLICATION' if args.candidate else 'formal-candidate',
        'generatedDateUtc': generated,
        'releaseArtifactsObservedAtGeneration': artifacts,
        'payloadLockStatus': lock_status,
        'payloadLockMatchesWorktree': len(mismatches) == 0,
        'worktreeFileCount': len(worktree_entries), 'worktreeFiles': worktree_entries,
        'upstreamLgplCrates': upstream_entries,
        'optionalDependencyCrates': dep_entries,
        'excludedDirectoryNames': sorted(SKIP_PARTS),
        'statusNotes': [
            'Archive contains source/build materials only, not dist binaries.',
            'Legal compliance is not determined by this script; publishing and LGPLv3 §4 sufficiency require release-owner authorization and legal/reviewer confirmation.',
            'winfsp/winfsp-sys upstream archives are read from local Cargo cache and verified against pinned SHA-256; recipient-facing redistribution should be confirmed by release owner.',
        ],
    }
    if args.candidate and mismatches:
        manifest['statusNotes'].append('CANDIDATE: payload-lock/.iss not yet synchronized with updated notices/INSTALL or new frozen binaries: ' + ', '.join(mismatches))
    readme = []
    readme += ['WinWebDAV 0.2.1 — 对应源码/重链接材料候选归档说明', '=' * 72]
    if args.candidate:
        readme += ['*** CANDIDATE / NOT FOR PUBLICATION ***', 'This archive was generated from a work-in-progress tree. It is not a published source offer and does not by itself discharge LGPLv3 obligations.']
    readme += ['', '一、归档绑定（生成时根 dist 实际哈希）']
    for n in ['WinWebDAV.exe', 'winwebdav-cli.exe', 'WinWebDAV-Setup.exe']:
        if n in artifacts:
            readme.append('  %s  %d bytes  SHA-256 %s' % (n, artifacts[n]['size'], artifacts[n]['sha256']))
    readme += ['  payload-lock matches worktree: ' + str(len(mismatches) == 0) + ('; mismatches: ' + ', '.join(mismatches) if mismatches else ''),
        '', '二、内容',
        '  * 工作树源码/构建/安装/文档/测试：%d 个文件（见 SOURCE-ARCHIVE-MANIFEST.json 的 worktreeFiles 大小与 SHA-256）。' % len(worktree_entries),
        '    含 crates/**（按工作树原样，不生成）、vendor/winfsp-sys 完整本地修改源码、vendor/winfsp 原件、Cargo.lock/toml、rust-toolchain.toml、.cargo/config.toml、LICENSE、README、docs、scripts/build*.ps1、installer/**、tests/**。',
        '  * upstream-crates/：winfsp 0.13.3+winfsp-2.1（未修改，与 Cargo.lock checksum ab763d… 相同）与 winfsp-sys 0.12.2+winfsp-2.1 上游原始 .crate（ccbd5e…，用于与 vendor 修改版比对）。',
        '  * 明确排除：target/**（含 crates/winwebdav-fs/target 旧构建物）、.git、.agent-teams、dist 二进制、运行时 evidence/日志/缓存/__pycache__、真实用户 APPDATA/凭据/密钥文件。']
    if dep_entries:
        readme.append('  * dependency-crates/：额外收录 Windows x64 构建图其余 %d 个注册表 .crate 归档（原始缓存归档，未解包为 cargo vendor 目录）。' % len(dep_entries))
    else:
        readme.append('  * 未收录其余 Rust 依赖的 .crate（可由 Cargo.lock 版本/校验和从 crates.io 获取；可用 --with-all-dependency-crates 生成离线材料更全的候选）。')
    readme += ['', '三、重建/重链接方法（需 Windows 10/11 x64 + rustup + MSVC Rust 1.101.0 + 网络或依赖缓存；安装器另需 Inno Setup 7.2.0-preview-1）',
        '  cargo build --workspace --release --locked         # 或按 docs/ADR/README 的离线命令预热缓存后 --offline',
        '  # 重链接变体：修改 vendor/winfsp-sys/**（Cargo.toml 已 patch.crates-io 到该目录）或把 winfsp 改为本地 path patch，重新 cargo build；',
        '  # .cargo/config.toml 保留静态 CRT 与 winfsp-x64.dll delay-load；构建后的 exe 未签名，仅供验证，不是官方冻结哈希。',
        '  powershell -ExecutionPolicy Bypass -File scripts/build-installer.ps1    # 重新生成 Setup（需真实 ISCC）',
        '  源码归档不含原 dist 二进制；release provenance 只认根 dist 的冻结哈希。',
        '', '四、交付前仍需完成（本脚本不会自动完成）',
        '  1) 更新 payload-lock/.iss 内嵌 notices/INSTALL/新 GUI/CLI 哈希并重编正式 Setup，正式归档不得为 CANDIDATE；',
        '  2) 由发布负责人/用户授权提交、打版本标签并以匿名可访问方式发布对应 commit 或上传本归档到受控发布渠道；当前未提交/未推送/未发布；',
        '  3) 法务/评审确认 LGPLv3 §4 的“源码形式足以重链接”或另附目标/对象文件与链接步骤；本归档提供完整源码与构建脚本，不包含预编译目标/签名；',
        '  4) 归档与 sidecar SHA-256 不是数字签名，发布签名/校验渠道由发布负责人决定。',
        '', '五、可复现命令',
        '  python scripts/build-source-archive.py --output target/source-offer/WinWebDAV-0.2.1-corresponding-source-CANDIDATE.zip --candidate',
        '  （全部依赖缓存候选：加 --with-all-dependency-crates；固定时间戳默认 %d）' % args.source_date_epoch,
    ]
    readme_bytes = ('\n'.join(readme) + '\n').encode('utf-8')
    manifest_bytes = (json.dumps(manifest, ensure_ascii=False, indent=1) + '\n').encode('utf-8')
    candidate_marker = ('CANDIDATE — NOT FOR PUBLICATION — payload-lock matches=%s; mismatches=%s\n' % (len(mismatches) == 0, ', '.join(mismatches) or 'none')).encode('utf-8')

    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + '.building.tmp')
    if tmp.exists(): tmp.unlink()
    date_time = __import__('time').gmtime(max(args.source_date_epoch, 315532800))[:6]
    entries = []
    for rel in files:
        entries.append((ZIP_PREFIX + '/' + rel, (ROOT / rel).read_bytes()))
    for up in upstream_entries:
        entries.append((ZIP_PREFIX + '/upstream-crates/' + up['archiveName'], Path(up['archivePath']).read_bytes()))
    for dep in dep_entries:
        path, _ = find_crate(cache_root, dep['name'], dep['version'], dep['sha256'])
        entries.append((ZIP_PREFIX + '/dependency-crates/' + dep['archiveName'], path.read_bytes()))
    entries.append((ZIP_PREFIX + '/SOURCE-ARCHIVE-README.txt', readme_bytes))
    entries.append((ZIP_PREFIX + '/SOURCE-ARCHIVE-MANIFEST.json', manifest_bytes))
    if args.candidate:
        entries.append((ZIP_PREFIX + '/CANDIDATE-NOT-FOR-PUBLICATION.txt', candidate_marker))
    entries.sort(key=lambda kv: kv[0])
    with zipfile.ZipFile(tmp, 'w', compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for arcname, data in entries:
            zi = zipfile.ZipInfo(arcname, date_time=date_time)
            zi.compress_type = zipfile.ZIP_DEFLATED
            zi.external_attr = (0o100644 & 0xFFFF) << 16
            zi.create_system = 3
            zf.writestr(zi, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    os.replace(tmp, out)
    digest = sha256_file(out)
    out.with_name(out.name + '.sha256').write_text('%s  %s\n' % (digest, out.name), encoding='utf-8', newline='\n')
    out.with_name(out.name + '.manifest.json').write_bytes(manifest_bytes)
    summary = {'archive': str(out), 'bytes': out.stat().st_size, 'sha256': digest, 'worktreeFiles': len(worktree_entries), 'upstreamLgplCrates': [(u['name'], u['version'], u['archiveBytes']) for u in upstream_entries], 'optionalDependencyCrates': len(dep_entries), 'payloadLockMatches': len(mismatches) == 0, 'payloadLockMismatches': mismatches, 'candidate': bool(args.candidate), 'ignoredFilesCount': len(ignored)}
    print(json.dumps(summary, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
