#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV 本地 HTTPS WebDAV 夹具自检（t2 交付物，可重复运行）。

做什么：
  1. 用临时自签 localhost 证书启动 dav_fixture.py（随机合成密码只经环境变量传入）。
  2. 默认（--windows-trust skip）不触碰系统证书存储；显式 --windows-trust attempt 时才尝试把
     测试证书临时加入当前用户受信任根存储，若 certutil 被确认弹窗/UAC 阻塞则如实记录 BLOCKED，
     不绕过，最终回读确认无残留。队长决策后 L1 真实挂载改用授权真实服务，本地夹具只做 TLS 层回归。
  3. 用 Python 标准库客户端逐项验证认证正反例与 WebDAV 方法；
     再用 Windows 自带 curl.exe（Schannel，显式 --cacert 或系统信任）验证列目录、上传、下载。
  4. finally 中终止夹具进程、校验端口关闭、删除测试证书（若曾写入）、删除临时目录。

退出码：
  0  夹具功能检查无 FAIL 且清理验证 ok（可能存在 BLOCKED 环境项，结论行会明确标注）
  1  存在 FAIL 或清理未通过
  2  指定 --require-windows-trust（或 --windows-trust skip）时未获得 Windows 系统信任
"""
from __future__ import annotations

import argparse
import base64
import dataclasses
import email.utils
import hashlib
import http.client
import os
import re
import secrets
import ssl
import subprocess
import sys
import time
import urllib.parse
import xml.etree.ElementTree as ET
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import fixture_env as env  # noqa: E402

DAV = "{DAV:}"
REQUIRED_METHODS = ("OPTIONS", "PROPFIND", "GET", "PUT", "DELETE", "MKCOL", "MOVE", "COPY")
EXTRA_METHODS = ("HEAD", "LOCK", "UNLOCK", "PROPPATCH")

# 合成测试数据（非业务数据、非凭据）。
SEED_BYTES = b"seed-file-for-propfind\n"
PAYLOAD_V1 = ("WinWebDAV fixture payload v1\n" + "0123456789abcdef" * 24 + "\n").encode("utf-8")
PAYLOAD_V2 = ("WinWebDAV fixture payload v2 (overwritten)\r\n" + "ABCDEFGHIJKLMNOP" * 13 + "\n").encode("utf-8")
PAYLOAD_CURL = bytes(range(256)) * 8 + "curl-upload-固定尾部\n".encode("utf-8")
LOCKINFO_BODY = (
    '<?xml version="1.0" encoding="utf-8"?>'
    '<D:lockinfo xmlns:D="DAV:"><D:lockscope><D:exclusive/></D:lockscope>'
    "<D:locktype><D:write/></D:locktype><D:owner><D:href>fixture-selftest</D:href></D:owner></D:lockinfo>"
).encode("utf-8")


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def local_name(tag: str) -> str:
    return tag.rsplit("}", 1)[-1] if "}" in tag else tag


@dataclasses.dataclass
class Resp:
    status: int
    headers: dict
    body: bytes


class Reporter:
    def __init__(self, evidence_file: str | None) -> None:
        self.results: list[dict] = []
        self._handle = None
        if evidence_file:
            path = Path(evidence_file)
            path.parent.mkdir(parents=True, exist_ok=True)
            self._handle = open(path, "w", encoding="utf-8", newline="\n")

    def emit(self, line: str = "") -> None:
        print(line, flush=True)
        if self._handle is not None:
            self._handle.write(line + "\n")
            self._handle.flush()

    def record(self, check_id: str, status: str, title: str, evidence: str = "") -> bool:
        self.results.append({"id": check_id, "status": status, "title": title, "evidence": evidence})
        suffix = (" :: " + evidence) if evidence else ""
        self.emit(f"[{status}] {check_id} {title}{suffix}")
        return status == "PASS"

    def ok(self, check_id: str, title: str, condition: bool, evidence: str = "") -> bool:
        return self.record(check_id, "PASS" if condition else "FAIL", title, evidence)

    def blocked(self, check_id: str, title: str, evidence: str = "") -> None:
        self.record(check_id, "BLOCKED", title, evidence)

    def skipped(self, check_id: str, title: str, evidence: str = "") -> None:
        self.record(check_id, "SKIPPED", title, evidence)

    def count(self, status: str) -> int:
        return sum(1 for item in self.results if item["status"] == status)

    def close(self) -> None:
        if self._handle is not None:
            self._handle.close()
            self._handle = None


def request(
    fx: env.LocalFixture,
    context: ssl.SSLContext,
    method: str,
    path: str,
    *,
    body=None,
    headers: dict | None = None,
    auth="correct",
    host: str = "localhost",
    encode_chunked: bool = False,
) -> Resp:
    """向夹具发一个 HTTPS 请求。auth: correct | missing | 'bearer' | (username,password)。"""
    conn = http.client.HTTPSConnection(host, fx.port, context=context, timeout=15)
    send_headers = dict(headers or {})
    if auth == "correct":
        token = base64.b64encode((fx.username + ":" + fx.password).encode("utf-8")).decode("ascii")
        send_headers["Authorization"] = "Basic " + token
    elif isinstance(auth, tuple):
        username, password = auth
        token = base64.b64encode((username + ":" + password).encode("utf-8")).decode("ascii")
        send_headers["Authorization"] = "Basic " + token
    elif auth == "bearer":
        send_headers["Authorization"] = "Bearer " + secrets.token_urlsafe(12)
    elif auth == "missing":
        pass
    else:
        raise ValueError("unknown auth mode")
    try:
        conn.request(method, path, body=body, headers=send_headers, encode_chunked=encode_chunked)
        response = conn.getresponse()
        data = response.read()
        header_map = {name.lower(): value for name, value in response.getheaders()}
        return Resp(response.status, header_map, data)
    finally:
        conn.close()


def parse_multistatus(body: bytes) -> dict[str, dict[str, str]]:
    root = ET.fromstring(body)
    if local_name(root.tag) != "multistatus":
        raise ValueError("root is not DAV:multistatus")
    result: dict[str, dict[str, str]] = {}
    for response_el in root.findall(DAV + "response"):
        href = (response_el.findtext(DAV + "href") or "").strip()
        props: dict[str, str] = {}
        for propstat in response_el.findall(DAV + "propstat"):
            for prop_container in propstat.findall(DAV + "prop"):
                for prop in prop_container:
                    name = local_name(prop.tag)
                    if name == "resourcetype":
                        props[name] = ",".join(local_name(child.tag) for child in prop)
                    else:
                        props[name] = "".join(prop.itertext()).strip()
        result[href] = props
    return result


def wait_for_log(fx: env.LocalFixture, previous_count: int, timeout: float = 2.0) -> dict:
    """夹具在响应 flush 之后写访问日志；等待本次请求的日志行落盘后再读标签，避免竞态。"""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        entries = fx.request_log()
        if len(entries) > previous_count and entries[-1].get("event") != "ready":
            return entries[-1]
        time.sleep(0.02)
    entries = fx.request_log()
    return entries[-1] if entries else {}


def curl_text(data: bytes | None) -> str:
    return env._decode_console(data)


def curl_run(base_argv: list[str], extra: list[str], timeout: float = 25.0) -> tuple[int, str, str]:
    completed = subprocess.run(base_argv + extra, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout, check=False)
    return completed.returncode, curl_text(completed.stdout), curl_text(completed.stderr)


def first_header_status(headers_file: Path) -> str:
    try:
        text = headers_file.read_text(encoding="latin-1")
    except OSError:
        return ""
    return text.splitlines()[0].strip() if text.splitlines() else ""


# ---------------------------------------------------------------------------
# 自检主体
# ---------------------------------------------------------------------------

def run_checks(fx: env.LocalFixture, rep: Reporter, args: argparse.Namespace) -> None:
    assert fx.port is not None and fx.store_root is not None and fx.temp_dir is not None and fx.cert_path is not None
    context = ssl.create_default_context(cafile=str(fx.cert_path))
    wrong_password = secrets.token_urlsafe(14)
    unknown_user = "nobody-" + secrets.token_hex(4)

    # 预置一个文件用于“列目录看到预置文件”。
    (fx.store_root / "seed.txt").write_bytes(SEED_BYTES)

    # ---- 环境与证书 ----
    info = env.describe_certificate(fx.cert_path)
    compact_info = " | ".join(line.strip() for line in info.splitlines() if line.strip())
    san_ok = "DNS:localhost" in compact_info and "127.0.0.1" in compact_info
    rep.ok("ENV-01", "openssl 生成 localhost 自签测试证书（SAN/指纹可读）", san_ok, f"sha256={fx.cert_sha256} | " + compact_info[:260])
    try:
        free_letters = env.available_test_drive_letters()
        guard_ok = all(letter in ("W", "X", "Y") for letter in free_letters)
        rep.ok("ENV-02", "盘符守卫只读探查 W/X/Y，绝不返回 Z:", guard_ok, f"candidates=W/X/Y free={','.join(free_letters) or '(none)'}; 未创建任何映射")
    except Exception as exc:
        rep.ok("ENV-02", "盘符守卫只读探查 W/X/Y，绝不返回 Z:", False, f"{type(exc).__name__}: {exc}")
    rep.ok("ENV-03", "夹具子进程就绪且仅监听回环地址", fx.ready.get("ipv4") == "127.0.0.1" and fx.ready.get("ipv6") in ("::1", None), f"pid={fx.ready.get('pid')} port={fx.port} ipv4={fx.ready.get('ipv4')} ipv6={fx.ready.get('ipv6')} prefix={fx.ready.get('prefix')}")

    # ---- Windows 系统信任状态 ----
    if fx.trust_added and not fx.trust_block:
        rep.record("TRUST-01", "PASS", "测试证书已临时加入当前用户 Root（仅本次自检）", f"sha1={fx.thumbprint_sha1}")
    elif fx.trust_block:
        rep.blocked("TRUST-01", "当前用户受信任根存储临时信任测试证书", f"stage={fx.trust_block.get('stage')} timed_out={fx.trust_block.get('timed_out')} message={fx.trust_block.get('message')}")
    else:
        rep.skipped("TRUST-01", "当前用户受信任根存储临时信任测试证书", "--windows-trust skip；未尝试安装")

    # ---- Python 客户端：TLS/认证正反例 ----
    r = request(fx, context, "OPTIONS", "/dav/")
    rep.ok("TLS-01", "Python 客户端以夹具证书校验 TLS 并完成带认证 OPTIONS", r.status == 200, f"status={r.status} tls={fx.ready.get('tls')}")
    dav_header = r.headers.get("dav", "")
    allow = r.headers.get("allow", "")
    caps_ok = (
        r.status == 200
        and "1" in [part.strip() for part in dav_header.split(",")]
        and "2" in [part.strip() for part in dav_header.split(",")]
        and r.headers.get("ms-author-via", "").upper() == "DAV"
        and all(method in [part.strip() for part in allow.split(",")] for method in REQUIRED_METHODS + EXTRA_METHODS)
    )
    rep.ok("OPT-01", "OPTIONS 声明 DAV 1,2 / MS-Author-Via / 全部已实现方法", caps_ok, f"status={r.status} DAV={dav_header} MS-Author-Via={r.headers.get('ms-author-via')} Allow={allow}")

    r = request(fx, context, "PROPFIND", "/dav/", headers={"Depth": "1"}, auth="missing")
    rep.ok("AUTH-01", "未提供凭据的 PROPFIND 返回 401 且给出 Basic 质询", r.status == 401 and r.headers.get("www-authenticate", "").lower().startswith("basic"), f"status={r.status} WWW-Authenticate={r.headers.get('www-authenticate')}")
    before = len(fx.request_log())
    r = request(fx, context, "PROPFIND", "/dav/", headers={"Depth": "1"}, auth=(fx.username, wrong_password))
    rep.ok("AUTH-02", "错误密码（随机合成）返回 401", r.status == 401, f"status={r.status} auth_label={wait_for_log(fx, before).get('auth')}")
    before = len(fx.request_log())
    r = request(fx, context, "PROPFIND", "/dav/", headers={"Depth": "1"}, auth=(fx.username, ""))
    rep.ok("AUTH-03", "正确用户名但空密码返回 401（夹具要求非空密码）", r.status == 401, f"status={r.status} auth_label={wait_for_log(fx, before).get('auth')}")
    before = len(fx.request_log())
    r = request(fx, context, "PROPFIND", "/dav/", headers={"Depth": "1"}, auth=(unknown_user, fx.password))
    rep.ok("AUTH-04", "未知用户名返回 401", r.status == 401, f"status={r.status} auth_label={wait_for_log(fx, before).get('auth')}")
    before = len(fx.request_log())
    r = request(fx, context, "OPTIONS", "/dav/", auth="bearer")
    rep.ok("AUTH-05", "非 Basic 认证方案返回 401", r.status == 401, f"status={r.status} auth_label={wait_for_log(fx, before).get('auth')}")
    try:
        log_raw = fx.log_path.read_text(encoding="utf-8") if fx.log_path else ""
        basic_b64 = base64.b64encode((fx.username + ":" + fx.password).encode("utf-8")).decode("ascii")
        log_clean = fx.password not in log_raw and basic_b64 not in log_raw and "Authorization" not in log_raw and "Bearer" not in log_raw
        rep.ok("AUTH-06", "夹具请求日志已脱敏（不含密码明文、Basic 令牌或 Authorization 头）", log_clean, f"log_entries={len(fx.request_log())} contains_password={fx.password in log_raw}")
    except OSError as exc:
        rep.ok("AUTH-06", "夹具请求日志已脱敏", False, f"{type(exc).__name__}")

    # ---- PROPFIND 列目录（预置文件） ----
    r = request(fx, context, "PROPFIND", "/dav/", body=b"", headers={"Depth": "1"})
    try:
        entries = parse_multistatus(r.body)
        root_props = entries.get("/dav/", {})
        seed_props = entries.get("/dav/seed.txt", {})
        last_mod = seed_props.get("getlastmodified", "")
        try:
            parsed_dt = email.utils.parsedate_to_datetime(last_mod)
            date_ok = parsed_dt is not None
        except (TypeError, ValueError):
            date_ok = False
        propfind_ok = (
            r.status == 207
            and r.headers.get("content-type", "").startswith("application/xml")
            and "collection" in root_props.get("resourcetype", "")
            and seed_props.get("resourcetype") == ""
            and seed_props.get("getcontentlength") == str(len(SEED_BYTES))
            and bool(seed_props.get("getetag"))
            and date_ok
        )
        rep.ok("PF-01", "PROPFIND Depth:1 列目录看到预置文件及标准属性", propfind_ok, f"status={r.status} entries={sorted(entries)} seed_size={seed_props.get('getcontentlength')} lastmodified={last_mod}")
    except Exception as exc:
        rep.ok("PF-01", "PROPFIND Depth:1 列目录看到预置文件及标准属性", False, f"status={r.status} parse_error={type(exc).__name__}: {exc}")

    # ---- MKCOL ----
    cases_dir = fx.store_root / "cases"
    r = request(fx, context, "MKCOL", "/dav/cases/")
    rep.ok("MKCOL-01", "MKCOL 创建集合返回 201 且服务端目录出现", r.status == 201 and cases_dir.is_dir(), f"status={r.status} disk_exists={cases_dir.is_dir()}")
    r = request(fx, context, "MKCOL", "/dav/cases/")
    rep.ok("MKCOL-02", "对已存在集合重复 MKCOL 返回 405", r.status == 405, f"status={r.status}")

    # ---- PUT 新建 / GET / HEAD / PROPFIND / Range ----
    hello_url = "/dav/cases/hello.txt"
    r = request(fx, context, "PUT", hello_url, body=PAYLOAD_V1, headers={"Content-Type": "application/octet-stream"})
    disk_hello = cases_dir / "hello.txt"
    put1_ok = r.status == 201 and disk_hello.is_file() and disk_hello.read_bytes() == PAYLOAD_V1
    rep.ok("PUT-01", "PUT 新建文件返回 201，服务端字节与 SHA-256 一致", put1_ok, f"status={r.status} bytes={len(PAYLOAD_V1)} sha256={sha256_hex(PAYLOAD_V1)}")
    r = request(fx, context, "GET", hello_url)
    rep.ok("GET-01", "GET 下载内容逐字节一致", r.status == 200 and r.body == PAYLOAD_V1, f"status={r.status} bytes={len(r.body)} sha256={sha256_hex(r.body)}")
    r = request(fx, context, "HEAD", hello_url)
    head_ok = r.status == 200 and r.body == b"" and r.headers.get("content-length") == str(len(PAYLOAD_V1)) and r.headers.get("accept-ranges") == "bytes"
    rep.ok("HEAD-01", "HEAD 返回 200、正确 Content-Length 且无响应体", head_ok, f"status={r.status} body_bytes={len(r.body)} content-length={r.headers.get('content-length')} etag={r.headers.get('etag')}")
    r = request(fx, context, "PROPFIND", "/dav/cases/", body=b"", headers={"Depth": "1"})
    try:
        entries = parse_multistatus(r.body)
        dir_props = entries.get("/dav/cases/", {})
        file_props = entries.get("/dav/cases/hello.txt", {})
        pf_ok = r.status == 207 and "collection" in dir_props.get("resourcetype", "") and file_props.get("getcontentlength") == str(len(PAYLOAD_V1)) and file_props.get("resourcetype") == ""
        rep.ok("PF-02", "PROPFIND Depth:1 区分集合与文件并报告新建文件大小", pf_ok, f"status={r.status} hrefs={sorted(entries)} hello_size={file_props.get('getcontentlength')}")
    except Exception as exc:
        rep.ok("PF-02", "PROPFIND Depth:1 区分集合与文件并报告新建文件大小", False, f"status={r.status} parse_error={type(exc).__name__}: {exc}")
    r = request(fx, context, "GET", hello_url, headers={"Range": "bytes=0-15"})
    total = len(PAYLOAD_V1)
    rep.ok("GET-02", "单段 Range 下载返回 206 与正确 Content-Range/片段", r.status == 206 and r.headers.get("content-range") == f"bytes 0-15/{total}" and r.body == PAYLOAD_V1[:16], f"status={r.status} Content-Range={r.headers.get('content-range')} bytes={len(r.body)}")

    # ---- 覆盖写 ----
    r = request(fx, context, "PUT", hello_url, body=PAYLOAD_V2, headers={"Content-Type": "application/octet-stream"})
    g = request(fx, context, "GET", hello_url)
    overwrite_ok = r.status == 204 and g.status == 200 and g.body == PAYLOAD_V2 and disk_hello.read_bytes() == PAYLOAD_V2
    rep.ok("PUT-02", "覆盖 PUT 返回 204，下载与服务端字节更新为第二版", overwrite_ok, f"put_status={r.status} get_status={g.status} bytes={len(PAYLOAD_V2)} sha256={sha256_hex(PAYLOAD_V2)}")

    # ---- MOVE ----
    renamed_url = "/dav/cases/renamed.txt"
    r = request(fx, context, "MOVE", hello_url, headers={"Destination": fx.base_url + "cases/renamed.txt", "Overwrite": "T"})
    old = request(fx, context, "GET", hello_url)
    new = request(fx, context, "GET", renamed_url)
    move_ok = r.status == 201 and old.status == 404 and new.status == 200 and new.body == PAYLOAD_V2 and not disk_hello.exists() and (cases_dir / "renamed.txt").is_file()
    rep.ok("MOVE-01", "MOVE（绝对 URL Destination）重命名文件，旧路径 404、新路径内容一致", move_ok, f"move_status={r.status} old_get={old.status} new_get={new.status} new_sha256={sha256_hex(new.body)}")

    # ---- COPY ----
    copy_url = "/dav/cases/copy.txt"
    r = request(fx, context, "COPY", renamed_url, headers={"Destination": fx.canonical_url + "/cases/copy.txt", "Overwrite": "T"})
    c1 = request(fx, context, "GET", renamed_url)
    c2 = request(fx, context, "GET", copy_url)
    copy_ok = r.status == 201 and c1.status == 200 and c2.status == 200 and c1.body == c2.body == PAYLOAD_V2 and (cases_dir / "copy.txt").is_file() and (cases_dir / "renamed.txt").is_file()
    rep.ok("COPY-01", "COPY 生成独立副本，源与副本内容均保持一致", copy_ok, f"copy_status={r.status} source_get={c1.status} copy_get={c2.status} sha256={sha256_hex(c2.body)}")
    r = request(fx, context, "COPY", renamed_url, headers={"Destination": fx.canonical_url + "/cases/copy.txt", "Overwrite": "F"})
    rep.ok("COPY-02", "Overwrite:F 且目标存在时 COPY 返回 412 前置条件失败", r.status == 412, f"status={r.status}")

    # ---- 集合型 COPY/MOVE 与递归 DELETE ----
    setup_statuses = []
    setup_statuses.append(request(fx, context, "MKCOL", "/dav/tree/").status)
    setup_statuses.append(request(fx, context, "MKCOL", "/dav/tree/sub/").status)
    setup_statuses.append(request(fx, context, "PUT", "/dav/tree/sub/a.txt", body=b"nested-a\n").status)
    rep.ok("TREE-00", "集合型 COPY/MOVE 前置目录与嵌套文件创建成功", setup_statuses == [201, 201, 201], f"statuses={setup_statuses}")
    r = request(fx, context, "COPY", "/dav/tree/", headers={"Destination": fx.canonical_url + "/tree-copy/", "Depth": "infinity", "Overwrite": "T"})
    nested_copy = fx.store_root / "tree-copy" / "sub" / "a.txt"
    copy_tree_ok = r.status == 201 and nested_copy.is_file() and nested_copy.read_bytes() == b"nested-a\n"
    rep.ok("TREE-01", "集合 COPY Depth:infinity 递归复制子目录与文件", copy_tree_ok, f"status={r.status} nested_exists={nested_copy.is_file()}")
    r = request(fx, context, "MOVE", "/dav/tree-copy/", headers={"Destination": fx.canonical_url + "/tree-moved/", "Overwrite": "T"})
    nested_moved = fx.store_root / "tree-moved" / "sub" / "a.txt"
    move_tree_ok = r.status == 201 and nested_moved.is_file() and nested_moved.read_bytes() == b"nested-a\n" and not (fx.store_root / "tree-copy").exists()
    rep.ok("TREE-02", "集合 MOVE 移动整个目录树，旧目录消失新目录内容一致", move_tree_ok, f"status={r.status} moved_exists={nested_moved.is_file()} old_exists={(fx.store_root / 'tree-copy').exists()}")
    r = request(fx, context, "DELETE", "/dav/tree-moved/")
    rep.ok("TREE-03", "DELETE 集合递归删除（含子目录与文件）返回 204 且磁盘消失", r.status == 204 and not (fx.store_root / "tree-moved").exists(), f"status={r.status} disk_exists={(fx.store_root / 'tree-moved').exists()}")
    r = request(fx, context, "DELETE", "/dav/tree/")
    rep.ok("TREE-04", "DELETE 原始集合成功", r.status == 204 and not (fx.store_root / "tree").exists(), f"status={r.status}")

    # ---- LOCK / UNLOCK / PROPPATCH（WebClient 兼容辅助） ----
    lock_token = ""
    r = request(fx, context, "LOCK", copy_url, body=LOCKINFO_BODY, headers={"Depth": "0", "Timeout": "Second-3600", "Content-Type": 'application/xml; charset="utf-8"'})
    lock_header = r.headers.get("lock-token", "")
    lock_token = lock_header.strip("<>")
    lock_xml_token = ""
    try:
        lock_root = ET.fromstring(r.body)
        lock_xml_token = (lock_root.findtext(".//" + DAV + "locktoken/" + DAV + "href") or "").strip()
    except ET.ParseError:
        pass
    lock_ok = r.status == 200 and lock_token.startswith("urn:uuid:") and lock_xml_token == lock_token and r.headers.get("timeout", "").startswith("Second-")
    rep.ok("LOCK-01", "LOCK 返回 200、Lock-Token 头与 lockdiscovery XML 一致", lock_ok, f"status={r.status} token={lock_token} timeout={r.headers.get('timeout')}")
    r = request(fx, context, "PROPFIND", copy_url, body=b"", headers={"Depth": "0"})
    try:
        prop_entries = parse_multistatus(r.body)
        lock_visible = lock_token != "" and lock_token in prop_entries.get("/dav/cases/copy.txt", {}).get("lockdiscovery", "")
        rep.ok("LOCK-02", "PROPFIND 的 lockdiscovery 反映活动锁", r.status == 207 and lock_visible, f"status={r.status} active_token_visible={lock_visible}")
    except Exception as exc:
        rep.ok("LOCK-02", "PROPFIND 的 lockdiscovery 反映活动锁", False, f"status={r.status} parse_error={type(exc).__name__}")
    r = request(fx, context, "LOCK", copy_url, body=b"", headers={"If": "(" + lock_header + ")"} if lock_header else {"If": "(<" + lock_token + ">)"})
    try:
        refresh_root = ET.fromstring(r.body)
        refreshed_token = (refresh_root.findtext(".//" + DAV + "locktoken/" + DAV + "href") or "").strip()
    except ET.ParseError:
        refreshed_token = ""
    rep.ok("LOCK-03", "空请求体 + If 头刷新锁返回 200 且令牌不变", r.status == 200 and refreshed_token == lock_token and bool(lock_token), f"status={r.status} same_token={refreshed_token == lock_token}")
    r = request(fx, context, "UNLOCK", copy_url, headers={"Lock-Token": "<" + lock_token + ">"} if lock_token else {})
    rep.ok("UNLOCK-01", "UNLOCK 持有效令牌返回 204", r.status == 204 and bool(lock_token), f"status={r.status}")
    r = request(fx, context, "UNLOCK", copy_url, headers={"Lock-Token": "<urn:uuid:00000000-0000-0000-0000-000000000000>"})
    rep.ok("UNLOCK-02", "UNLOCK 未知令牌返回 409", r.status == 409, f"status={r.status}")
    proppatch_body = (
        '<?xml version="1.0" encoding="utf-8"?><D:propertyupdate xmlns:D="DAV:"><D:set><D:prop>'
        "<D:Win32LastModifiedTime>Fri, 26 Dec 2026 00:00:00 GMT</D:Win32LastModifiedTime>"
        "</D:prop></D:set></D:propertyupdate>"
    ).encode("utf-8")
    r = request(fx, context, "PROPPATCH", copy_url, body=proppatch_body, headers={"Content-Type": 'application/xml; charset="utf-8"'})
    try:
        pp_root = ET.fromstring(r.body)
        pp_statuses = [(node.text or "").strip() for node in pp_root.iter(DAV + "status")]
        pp_names = [local_name(node.tag) for node in pp_root.iter() if local_name(node.tag) == "Win32LastModifiedTime"]
        rep.ok("PROPPATCH-01", "PROPPATCH 返回 207 并回显属性 200 OK（兼容占位，不持久化属性）", r.status == 207 and "HTTP/1.1 200 OK" in pp_statuses and bool(pp_names), f"status={r.status} prop={pp_names} propstat={pp_statuses}")
    except Exception as exc:
        rep.ok("PROPPATCH-01", "PROPPATCH 返回 207 并回显属性 200 OK（兼容占位）", False, f"status={r.status} parse_error={type(exc).__name__}")

    # ---- chunked PUT 与 UTF-8 文件名 ----
    chunks = [PAYLOAD_CURL[:97], PAYLOAD_CURL[97:513], PAYLOAD_CURL[513:]]
    r = request(fx, context, "PUT", "/dav/cases/chunked.bin", body=chunks, encode_chunked=True)
    chunk_disk = cases_dir / "chunked.bin"
    g = request(fx, context, "GET", "/dav/cases/chunked.bin")
    rep.ok("PUT-03", "Transfer-Encoding: chunked 上传返回 201，服务端与下载字节一致", r.status == 201 and chunk_disk.is_file() and chunk_disk.read_bytes() == PAYLOAD_CURL and g.body == PAYLOAD_CURL, f"status={r.status} get={g.status} bytes={len(PAYLOAD_CURL)} sha256={sha256_hex(PAYLOAD_CURL)}")
    unicode_name = "测试-文件.txt"
    unicode_url = "/dav/cases/" + urllib.parse.quote(unicode_name, safe="")
    unicode_bytes = "中文内容-UTF-8\n".encode("utf-8")
    r = request(fx, context, "PUT", unicode_url, body=unicode_bytes)
    g = request(fx, context, "GET", unicode_url)
    expected_href = "/dav/cases/" + urllib.parse.quote(unicode_name, safe="")
    pf = request(fx, context, "PROPFIND", "/dav/cases/", body=b"", headers={"Depth": "1"})
    try:
        uni_entries = parse_multistatus(pf.body)
        uni_props = uni_entries.get(expected_href, {})
        unicode_ok = r.status == 201 and g.status == 200 and g.body == unicode_bytes and (cases_dir / unicode_name).is_file() and uni_props.get("displayname") == unicode_name and uni_props.get("getcontentlength") == str(len(unicode_bytes))
        rep.ok("UTF8-01", "UTF-8 文件名 PUT/GET/PROPFIND（百分号编码 href 与 displayname）", unicode_ok, f"put={r.status} get={g.status} href={expected_href} displayname={uni_props.get('displayname')}")
    except Exception as exc:
        rep.ok("UTF8-01", "UTF-8 文件名 PUT/GET/PROPFIND", False, f"put={r.status} get={g.status} parse_error={type(exc).__name__}")

    # ---- 路径越界防护 ----
    outside = fx.temp_dir / "outside-secret.txt"
    outside.write_bytes(b"OUTSIDE-MUST-NOT-LEAK\n")
    probes = ["/dav/%2e%2e/outside-secret.txt", "/dav/cases/%2e%2e/%2e%2e/outside-secret.txt", "/dav/..%5coutside-secret.txt", "/dav/cases/hello.txt::$DATA"]
    statuses = []
    leaked = False
    for probe in probes:
        rr = request(fx, context, "GET", probe)
        statuses.append(rr.status)
        if b"OUTSIDE-MUST-NOT-LEAK" in rr.body:
            leaked = True
    rep.ok("SAFE-01", "路径穿越/反斜杠/ADS 探测被拒绝，不泄露夹具根外文件", (not leaked) and all(code in (400, 403, 404) for code in statuses), f"statuses={dict(zip(probes, statuses))} leaked={leaked}")

    # ---- curl.exe（Windows Schannel）----
    curl = env.find_curl()
    curl_dir = fx.temp_dir / "curl-work"
    curl_dir.mkdir()
    netrc_path = curl_dir / "curl.netrc"
    netrc_path.write_text(f"machine localhost\nlogin {fx.username}\npassword {fx.password}\n", encoding="ascii")
    base = [curl, "--silent", "--show-error", "--netrc-file", str(netrc_path), "--connect-timeout", "5", "--max-time", "20"]
    cacert = ["--cacert", str(fx.cert_path)]

    # 先探测“不加 --cacert”的系统信任路径，避免受本次 curl --cacert 的内存证书影响（每次 curl 都是独立进程）。
    if args.windows_trust == "skip":
        rep.skipped("SCHANNEL-01", "curl.exe 仅凭 Windows 系统信任（不带 --cacert）完成 TLS", "--windows-trust skip；未探测")
    else:
        rc0, out0, err0 = curl_run(base, ["--request", "OPTIONS", "--output", os.devnull, "--write-out", "%{http_code}", fx.base_url])
        code0 = out0.strip()
        if fx.trust_ok:
            rep.ok("SCHANNEL-01", "curl.exe 仅凭 Windows 系统信任（不带 --cacert）完成 TLS", rc0 == 0 and code0 == "200", f"rc={rc0} http_code={code0} stderr={err0.strip()[:160]}")
        else:
            block_message = (fx.trust_block or {}).get("message", "证书未安装到当前用户 Root")
            rep.blocked("SCHANNEL-01", "curl.exe 仅凭 Windows 系统信任（不带 --cacert）完成 TLS", f"证书未写入系统存储；探测 rc={rc0} http_code={code0 or '000'}；{block_message}")

    # CURL-01：curl 上传
    curl_src = curl_dir / "curl-source.bin"
    curl_src.write_bytes(PAYLOAD_CURL)
    curl_upload_url = fx.base_url + "curl-upload.bin"
    rc, out, err = curl_run(base + cacert, ["--upload-file", str(curl_src), "--write-out", "%{http_code}", curl_upload_url])
    code = out.strip()
    disk_curl = fx.store_root / "curl-upload.bin"
    rep.ok("CURL-01", "curl.exe --cacert 上传新文件（PUT）返回 201，服务端字节一致", rc == 0 and code == "201" and disk_curl.is_file() and disk_curl.read_bytes() == PAYLOAD_CURL, f"rc={rc} http_code={code} bytes={len(PAYLOAD_CURL)} sha256={sha256_hex(PAYLOAD_CURL)} stderr={err.strip()[:120]}")

    # CURL-02：curl 列目录
    curl_propfind_body = '<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:allprop/></D:propfind>'
    pf_headers = curl_dir / "propfind.headers"
    pf_body_path = curl_dir / "propfind.xml"
    rc, out, err = curl_run(base + cacert, ["--request", "PROPFIND", "--header", "Depth: 1", "--header", 'Content-Type: application/xml; charset="utf-8"', "--data-binary", curl_propfind_body, "--dump-header", str(pf_headers), "--output", str(pf_body_path), fx.base_url])
    status_line = first_header_status(pf_headers)
    try:
        curl_entries = parse_multistatus(pf_body_path.read_bytes())
        curl_file_props = curl_entries.get("/dav/curl-upload.bin", {})
        curl_list_ok = rc == 0 and " 207 " in status_line and curl_file_props.get("getcontentlength") == str(len(PAYLOAD_CURL)) and curl_file_props.get("resourcetype") == ""
        rep.ok("CURL-02", "curl.exe --cacert PROPFIND Depth:1 列目录看到刚上传的文件与大小", curl_list_ok, f"rc={rc} status_line={status_line!r} entries={sorted(curl_entries)} size={curl_file_props.get('getcontentlength')}")
    except Exception as exc:
        rep.ok("CURL-02", "curl.exe --cacert PROPFIND Depth:1 列目录看到刚上传的文件与大小", False, f"rc={rc} status_line={status_line!r} parse_error={type(exc).__name__}: {exc}")

    # CURL-03：curl 下载
    curl_download = curl_dir / "curl-download.bin"
    rc, out, err = curl_run(base + cacert, ["--output", str(curl_download), "--write-out", "%{http_code}", curl_upload_url])
    code = out.strip()
    downloaded = curl_download.read_bytes() if curl_download.is_file() else b""
    rep.ok("CURL-03", "curl.exe --cacert 下载文件返回 200，字节与 SHA-256 和上传一致", rc == 0 and code == "200" and downloaded == PAYLOAD_CURL, f"rc={rc} http_code={code} bytes={len(downloaded)} sha256={sha256_hex(downloaded)} stderr={err.strip()[:120]}")

    # ---- DELETE ----
    r = request(fx, context, "DELETE", copy_url)
    g = request(fx, context, "GET", copy_url)
    rep.ok("DELETE-01", "DELETE 文件返回 204，随后 GET 404 且磁盘消失", r.status == 204 and g.status == 404 and not (cases_dir / "copy.txt").exists(), f"delete_status={r.status} get_after={g.status} disk_exists={(cases_dir / 'copy.txt').exists()}")
    r = request(fx, context, "DELETE", "/dav/curl-upload.bin")
    g = request(fx, context, "GET", "/dav/curl-upload.bin")
    rep.ok("DELETE-02", "DELETE curl 上传的夹具文件返回 204，随后 GET 404", r.status == 204 and g.status == 404 and not disk_curl.exists(), f"delete_status={r.status} get_after={g.status}")
    r = request(fx, context, "DELETE", "/dav/cases/never-existed.txt")
    rep.ok("DELETE-03", "DELETE 不存在的资源返回 404", r.status == 404, f"status={r.status}")

    # curl netrc 含合成密码，仅位于待清理的临时目录；此处不打印其内容。
    rep.ok("AUTH-07", "curl 凭据仅写入临时 netrc 文件，未进入 curl argv", fx.password not in " ".join(base + cacert), f"netrc_in_temp=True argv_contains_password={fx.password in ' '.join(base + cacert)}")


def check_cleanup(fx: env.LocalFixture, cleanup: dict, rep: Reporter) -> None:
    proc = cleanup.get("process", {})
    cert = cleanup.get("certificate", {})
    temp = cleanup.get("temp_dir", {})
    rep.ok("CLN-01", "夹具子进程已退出（无残留夹具进程）", proc.get("process_exited") is True, f"started={proc.get('process_started')} exit_code={proc.get('exit_code')} process_exited={proc.get('process_exited')}")
    rep.ok("CLN-02", "夹具监听端口已关闭（连接被拒绝）", proc.get("port_closed") is True, f"port={proc.get('port')} port_closed={proc.get('port_closed')}")
    if fx.trust_touched and fx.thumbprint_sha1:
        try:
            still_present = env.cert_in_current_user_root(fx.thumbprint_sha1)
        except Exception:
            still_present = None
        deleted = cert.get("delete_attempted")
        cert_ok = cert.get("present_after") is False and still_present is False and "error" not in cert
        if fx.trust_added:
            title = "临时测试证书已从当前用户 Root 删除并回读确认不存在"
        else:
            title = "当前用户 Root 无临时测试证书残留（安装未成功/被阻塞，回读确认不存在）"
        rep.ok("CLN-03", title, cert_ok, f"sha1={fx.thumbprint_sha1} delete_attempted={deleted} present_after={cert.get('present_after')} post_close_probe={still_present}")
    elif fx.trust_touched:
        rep.ok("CLN-03", "当前用户 Root 无临时测试证书残留", cert.get("present_after") is False, f"delete_attempted={cert.get('delete_attempted')} note={cert.get('note')}")
    else:
        rep.skipped("CLN-03", "当前用户 Root 证书清理", "本次未尝试安装证书")
    rep.ok("CLN-04", "夹具临时目录（含临时私钥、合成密码 netrc、测试数据）已删除", temp.get("removed") is True, f"removed={temp.get('removed')}")
    rep.ok("CLN-05", "清理报告总体 ok", cleanup.get("ok") is True, f"ok={cleanup.get('ok')}")


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="WinWebDAV 本地 HTTPS WebDAV 夹具自检")
    parser.add_argument("--windows-trust", choices=("attempt", "skip"), default="skip", help="skip=默认不触碰系统证书存储（队长决策：L1 真实挂载改用授权真实服务，本地夹具保持 --cacert/Python ssl 的 TLS 回归）；attempt=仅在有人值守可确认弹窗时显式尝试临时安装到当前用户 Root，超时记 BLOCKED")
    parser.add_argument("--require-windows-trust", action="store_true", help="要求 Windows 系统信任实际可用；若被阻塞或跳过则以退出码 2 结束")
    parser.add_argument("--evidence-file", default=None, help="可选：把自检输出同时写入该 UTF-8 文件（不得位于仓库跟踪的源码路径之外随意放置）")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace", newline="\n")  # type: ignore[attr-defined]
        except (AttributeError, ValueError, OSError):
            pass
    args = parse_args(sys.argv[1:] if argv is None else argv)
    rep = Reporter(args.evidence_file)
    rep.emit("WinWebDAV L1 fixture self-test (tests/e2e/run_fixture_selftest.py)")
    rep.emit(f"time_utc={time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())} python={sys.version.split()[0]} platform={sys.platform} windows_trust_mode={args.windows_trust}")
    fx = env.LocalFixture(trust_certificate=(args.windows_trust == "attempt"))
    cleanup: dict = {}
    try:
        fx.start()
        rep.emit(f"fixture_ready port={fx.port} url={fx.base_url} canonical_url={fx.canonical_url} ipv4={fx.ready.get('ipv4')} ipv6={fx.ready.get('ipv6')} tls={fx.ready.get('tls')}")
        rep.emit(f"certificate subject={fx.cert_path.name} sha256={fx.cert_sha256} via={env.find_openssl()}")
        rep.emit(f"curl={env.find_curl()}")
        run_checks(fx, rep, args)
    except Exception as exc:
        rep.record("HARNESS", "FAIL", "自检执行出现未预期异常", f"{type(exc).__name__}: {exc}")
    finally:
        try:
            cleanup = fx.close()
        except Exception as exc:  # close 设计上不抛出；极端情况下仍记录清理失败
            cleanup = {"ok": False, "error": f"{type(exc).__name__}: {exc}"}
        rep.emit("---- cleanup verification ----")
        if fx.temp_dir is not None or fx.proc is not None or fx.trust_touched:
            check_cleanup(fx, cleanup, rep)
        else:
            rep.record("CLN-00", "SKIPPED", "清理验证", "夹具未完成初始化，无进程/证书/临时目录需要清理")
    passed = rep.count("PASS")
    failed = rep.count("FAIL")
    blocked = rep.count("BLOCKED")
    skipped = rep.count("SKIPPED")
    cleanup_ok = bool(cleanup.get("ok"))
    if failed or not cleanup_ok:
        result = "FAIL"
        exit_code = 1
    elif args.require_windows_trust and (blocked or skipped or args.windows_trust == "skip"):
        result = "BLOCKED_REQUIRED_WINDOWS_TRUST"
        exit_code = 2
    elif blocked:
        result = "PASS_WITH_BLOCKED_ENV"
        exit_code = 0
    elif skipped:
        result = "PASS_WITH_SKIPPED_ENV"
        exit_code = 0
    else:
        result = "PASS"
        exit_code = 0
    rep.emit("---- summary ----")
    rep.emit(f"PASS={passed} FAIL={failed} BLOCKED={blocked} SKIPPED={skipped} cleanup_ok={cleanup_ok}")
    if result == "PASS":
        rep.emit("RESULT=PASS 夹具功能与清理全部通过。")
    elif result == "PASS_WITH_BLOCKED_ENV":
        rep.emit("RESULT=PASS_WITH_BLOCKED_ENV 夹具功能检查全部通过、清理验证通过；但当前用户证书存储临时信任被阻塞，未验证 Windows/WebClient 对夹具证书的系统信任（不绕过）。")
    elif result == "PASS_WITH_SKIPPED_ENV":
        rep.emit("RESULT=PASS_WITH_SKIPPED_ENV 夹具功能检查全部通过；按参数跳过 Windows 系统信任安装与探测，系统信任状态未验证。")
    elif result == "BLOCKED_REQUIRED_WINDOWS_TRUST":
        rep.emit("RESULT=BLOCKED_REQUIRED_WINDOWS_TRUST 夹具自身功能检查未失败，但调用方要求 Windows 系统信任而该条件未满足（被阻塞或跳过）。")
    else:
        rep.emit("RESULT=FAIL 存在失败检查或清理未通过，详见上方 [FAIL] 行。")
    rep.close()
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
