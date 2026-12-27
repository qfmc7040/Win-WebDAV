#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""WinWebDAV 本地 HTTPS WebDAV 夹具（仅 Python 标准库）。

用途：为 WinWebDAV 的 L1 本地端到端验证提供可重复、可清理的 HTTPS WebDAV 服务。
安全边界：
  * 只绑定回环地址（IPv4 127.0.0.1，可选同端口 IPv6 ::1），不监听外部网卡。
  * 只服务 --root 指定的临时目录；拒绝 ..、反斜杠、冒号（ADS/盘符）等路径。
  * HTTP Basic 认证，密码只从环境变量读取（--password-env），不出现在 argv。
  * 访问日志（若启用）只记录方法、原始路径、状态码与认证结果标签，绝不记录
    Authorization 头、密码或明文凭据。

支持的方法（v1 夹具范围，详细语义见 docs/test-plan.md）：
  OPTIONS / PROPFIND / PROPPATCH（仅回显成功、不持久化属性）
  GET / HEAD（含单段 Range）
  PUT / DELETE / MKCOL / MOVE / COPY
  LOCK / UNLOCK（进程内咨询锁，返回 lockdiscovery；写操作不强制校验锁令牌）
"""

from __future__ import annotations

import argparse
import base64
import binascii
import email.utils
import hmac
import json
import mimetypes
import os
import shutil
import signal
import socket
import ssl
import sys
import threading
import time
import traceback
import urllib.parse
import uuid
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from xml.sax.saxutils import escape as xml_escape

DAV_NS = "DAV:"
XML_DECL = '<?xml version="1.0" encoding="utf-8"?>'
MAX_BODY_BYTES = 128 * 1024 * 1024
ALLOWED_METHODS = (
    "OPTIONS",
    "PROPFIND",
    "PROPPATCH",
    "GET",
    "HEAD",
    "PUT",
    "DELETE",
    "MKCOL",
    "MOVE",
    "COPY",
    "LOCK",
    "UNLOCK",
)
ALLOW_HEADER = ", ".join(ALLOWED_METHODS)
AUTH_REALM = 'Basic realm="WinWebDAV Local Fixture", charset="UTF-8"'


class RequestProblem(Exception):
    """请求格式问题：转换为结构化 HTTP 错误响应。"""

    def __init__(self, status: int, message: str):
        super().__init__(message)
        self.status = status
        self.message = message


@dataclass
class Response:
    status: int
    headers: dict = field(default_factory=dict)
    body: bytes = b""
    content_type: str | None = None


def text_response(status: int, message: str, headers: dict | None = None) -> Response:
    return Response(
        status,
        dict(headers or {}),
        (message.rstrip("\n") + "\n").encode("utf-8"),
        "text/plain; charset=utf-8",
    )


def xml_response(status: int, text: str, headers: dict | None = None) -> Response:
    return Response(
        status,
        dict(headers or {}),
        text.encode("utf-8"),
        'application/xml; charset="utf-8"',
    )


def http_date(ts: float) -> str:
    return email.utils.formatdate(ts, usegmt=True)


def iso_utc(ts: float) -> str:
    return datetime.fromtimestamp(ts, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def etag_for(st: os.stat_result) -> str:
    return '"{:x}-{:x}"'.format(st.st_mtime_ns, st.st_size)


class FixtureState:
    def __init__(self, root: Path, username: str, password: str, prefix: str, log_path: str | None):
        self.root = root.resolve()
        self.username = username
        self.password = password
        self.prefix = prefix
        self.log_path = log_path
        self.lock = threading.RLock()
        self.locks: dict[str, dict] = {}
        self._log_lock = threading.Lock()
        self.errors: list[str] = []

    # ---- 认证（常量时间比较；不记录任何凭据） ----
    def credentials_ok(self, username: str, password: str) -> bool:
        u_ok = hmac.compare_digest(username.encode("utf-8"), self.username.encode("utf-8"))
        p_ok = hmac.compare_digest(password.encode("utf-8"), self.password.encode("utf-8"))
        return bool(u_ok and p_ok)

    # ---- 路径解析：URL 路径 -> 临时存储内的真实路径 ----
    def segments_of(self, decoded_path: str):
        prefix = self.prefix
        if decoded_path == prefix or decoded_path == prefix + "/":
            return []
        if not decoded_path.startswith(prefix + "/"):
            return None
        rest = decoded_path[len(prefix) + 1:]
        segments: list[str] = []
        for seg in rest.split("/"):
            if seg == "":
                continue
            if seg in (".", ".."):
                return None
            if "\x00" in seg or "\\" in seg or ":" in seg:
                return None
            segments.append(seg)
        return segments

    def resolve(self, raw_target: str):
        split = urllib.parse.urlsplit(raw_target)
        raw_path = split.path or "/"
        try:
            decoded = urllib.parse.unquote(raw_path, encoding="utf-8", errors="strict")
        except UnicodeDecodeError:
            return None
        if "\x00" in decoded:
            return None
        segments = self.segments_of(decoded)
        if segments is None:
            return None
        target = self.root.joinpath(*segments) if segments else self.root
        try:
            target.resolve(strict=False).relative_to(self.root)
        except ValueError:
            return None
        return target, segments

    def href_for(self, segments: list[str], is_dir: bool) -> str:
        if not segments:
            href = self.prefix + "/"
        else:
            href = self.prefix + "/" + "/".join(urllib.parse.quote(s, safe="") for s in segments)
        if is_dir and not href.endswith("/"):
            href += "/"
        return href

    # ---- 访问日志（脱敏） ----
    def log_event(self, method: str, target: str, status: int, auth: str, **extra) -> None:
        if not self.log_path:
            return
        safe_target = str(target).replace("\r", "").replace("\n", "").replace("\t", " ")[:512]
        record = {
            "ts": time.strftime("%Y-%m-%dT%H:%M:%S"),
            "method": method,
            "target": safe_target,
            "status": int(status),
            "auth": auth,
        }
        for key, value in extra.items():
            if key in ("bytes_in", "bytes_out") and isinstance(value, int):
                record[key] = value
        line = json.dumps(record, ensure_ascii=True, separators=(",", ":"))
        with self._log_lock:
            try:
                with open(self.log_path, "a", encoding="utf-8", newline="\n") as handle:
                    handle.write(line + "\n")
            except OSError:
                pass


# ---------------------------------------------------------------------------
# PROPFIND / LOCK 的 XML 生成
# ---------------------------------------------------------------------------

def activelock_xml(lock: dict) -> str:
    token = xml_escape(lock["token"])
    root_href = xml_escape(lock["root_href"])
    depth = xml_escape(lock["depth"])
    timeout = xml_escape(lock["timeout"])
    return (
        "<D:activelock>"
        "<D:locktype><D:write/></D:locktype>"
        "<D:lockscope><D:exclusive/></D:lockscope>"
        f"<D:depth>{depth}</D:depth>"
        "<D:owner><D:href>local-fixture</D:href></D:owner>"
        f"<D:timeout>{timeout}</D:timeout>"
        f"<D:locktoken><D:href>{token}</D:href></D:locktoken>"
        f"<D:lockroot><D:href>{root_href}</D:href></D:lockroot>"
        "</D:activelock>"
    )


def lockdiscovery_xml(lock: dict | None) -> str:
    if lock is None:
        return "<D:lockdiscovery/>"
    return "<D:lockdiscovery>" + activelock_xml(lock) + "</D:lockdiscovery>"


def supportedlock_xml() -> str:
    return (
        "<D:supportedlock>"
        "<D:lockentry><D:lockscope><D:exclusive/></D:lockscope>"
        "<D:locktype><D:write/></D:locktype></D:lockentry>"
        "</D:supportedlock>"
    )


def propfind_response_xml(entries: list[tuple[Path, list[str]]], state: FixtureState) -> str:
    root_name = state.prefix.strip("/") or "dav"
    parts = [XML_DECL, '<D:multistatus xmlns:D="DAV:">']
    for path, segments in entries:
        try:
            st = path.stat()
        except OSError:
            continue
        is_dir = path.is_dir()
        href = state.href_for(segments, is_dir)
        name = segments[-1] if segments else root_name
        props: list[str] = []
        props.append("<D:displayname>{}</D:displayname>".format(xml_escape(name)))
        if is_dir:
            props.append("<D:resourcetype><D:collection/></D:resourcetype>")
            ctype = "httpd/unix-directory"
        else:
            props.append("<D:resourcetype/>")
            ctype = mimetypes.guess_type(name)[0] or "application/octet-stream"
        props.append("<D:getlastmodified>{}</D:getlastmodified>".format(http_date(st.st_mtime)))
        props.append("<D:creationdate>{}</D:creationdate>".format(iso_utc(st.st_ctime)))
        props.append("<D:getcontenttype>{}</D:getcontenttype>".format(xml_escape(ctype)))
        if not is_dir:
            props.append("<D:getcontentlength>{}</D:getcontentlength>".format(st.st_size))
        props.append("<D:getetag>{}</D:getetag>".format(xml_escape(etag_for(st))))
        props.append(supportedlock_xml())
        props.append(lockdiscovery_xml(state.locks.get(href)))
        parts.append(
            "<D:response><D:href>{}</D:href><D:propstat><D:prop>{}</D:prop>"
            "<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>".format(
                xml_escape(href), "".join(props)
            )
        )
    parts.append("</D:multistatus>")
    return "".join(parts)


# ---------------------------------------------------------------------------
# HTTP 请求处理器
# ---------------------------------------------------------------------------

class DavHandlerMixin:
    """与具体服务器实例解耦的 WebDAV 处理器。"""

    protocol_version = "HTTP/1.1"
    server_version = "WinWebDAVFixture/1.0"
    sys_version = ""

    # 使用 self.server.state（由 Server 子类注入）
    @property
    def state(self) -> FixtureState:
        return self.server.state  # type: ignore[attr-defined]

    def log_message(self, format, *args):  # noqa: A002 - 覆盖基类签名
        return

    # ---- 入口 ----
    def do_OPTIONS(self):
        self._dispatch("OPTIONS")

    def do_PROPFIND(self):
        self._dispatch("PROPFIND")

    def do_PROPPATCH(self):
        self._dispatch("PROPPATCH")

    def do_GET(self):
        self._dispatch("GET")

    def do_HEAD(self):
        self._dispatch("HEAD")

    def do_PUT(self):
        self._dispatch("PUT")

    def do_DELETE(self):
        self._dispatch("DELETE")

    def do_MKCOL(self):
        self._dispatch("MKCOL")

    def do_MOVE(self):
        self._dispatch("MOVE")

    def do_COPY(self):
        self._dispatch("COPY")

    def do_LOCK(self):
        self._dispatch("LOCK")

    def do_UNLOCK(self):
        self._dispatch("UNLOCK")

    def _check_auth(self) -> str:
        header = self.headers.get("Authorization")
        if not header:
            return "missing"
        scheme, _, token = header.partition(" ")
        if scheme.lower() != "basic" or not token.strip():
            return "unsupported"
        try:
            raw = base64.b64decode(token.strip().encode("ascii"), validate=True)
            text = raw.decode("utf-8")
        except (binascii.Error, ValueError, UnicodeError):
            return "malformed"
        username, sep, password = text.partition(":")
        if not sep:
            return "malformed"
        if self.state.credentials_ok(username, password):
            return "ok"
        return "bad"

    def _dispatch(self, method: str) -> None:
        try:
            auth = self._check_auth()
        except Exception:
            auth = "malformed"
        if auth != "ok":
            # 未认证请求不读取请求体，直接关闭连接，避免残留体污染后续请求。
            resp = Response(
                401,
                {"WWW-Authenticate": AUTH_REALM, "Connection": "close"},
                b"Unauthorized\n",
                "text/plain; charset=utf-8",
            )
            try:
                self._respond(method, resp, auth)
            except OSError:
                pass
            return
        handler = getattr(self, "_do_" + method.lower())
        try:
            with self.state.lock:
                resp = handler()
        except RequestProblem as exc:
            self.close_connection = True
            resp = text_response(exc.status, exc.message, {"Connection": "close"})
        except (ConnectionError, TimeoutError, ssl.SSLError):
            self.close_connection = True
            return
        except Exception as exc:  # 不向客户端或日志泄露堆栈/请求头
            self.state.errors.append(type(exc).__name__)
            self.close_connection = True
            resp = text_response(500, "Fixture internal error", {"Connection": "close"})
        try:
            self._respond(method, resp, auth)
        except (ConnectionError, TimeoutError, ssl.SSLError, OSError):
            self.close_connection = True

    def _respond(self, method: str, resp: Response, auth: str) -> None:
        headers = dict(resp.headers)
        connection_close = str(headers.pop("Connection", "")).lower() == "close"
        no_body_status = resp.status in (204, 304)
        self.send_response(resp.status)
        if resp.content_type:
            self.send_header("Content-Type", resp.content_type)
        if not no_body_status:
            self.send_header("Content-Length", str(len(resp.body)))
        for key, value in headers.items():
            self.send_header(key, value)
        if connection_close:
            self.close_connection = True
            self.send_header("Connection", "close")
        self.end_headers()
        sent = 0
        if method != "HEAD" and not no_body_status and resp.body:
            try:
                self.wfile.write(resp.body)
                self.wfile.flush()
                sent = len(resp.body)
            finally:
                self.state.log_event(method, self.path, resp.status, auth, bytes_out=sent)
        else:
            self.state.log_event(method, self.path, resp.status, auth, bytes_out=0)

    # ---- 请求体读取：Content-Length 与 chunked ----
    def _read_body(self) -> bytes:
        te = (self.headers.get("Transfer-Encoding") or "").lower()
        if "chunked" in te:
            data = bytearray()
            while True:
                line = self.rfile.readline(65537)
                if not line:
                    raise RequestProblem(400, "Malformed chunked body")
                size_part = line.split(b";", 1)[0].strip()
                try:
                    size = int(size_part, 16)
                except ValueError:
                    raise RequestProblem(400, "Malformed chunk size")
                if size < 0 or len(data) + size > MAX_BODY_BYTES:
                    raise RequestProblem(413, "Request body too large")
                if size == 0:
                    while True:
                        trailer = self.rfile.readline(65537)
                        if trailer in (b"\r\n", b"\n", b""):
                            break
                    break
                chunk = self.rfile.read(size)
                if chunk is None or len(chunk) != size:
                    raise RequestProblem(400, "Incomplete chunked body")
                data.extend(chunk)
                crlf = self.rfile.read(2)
                if crlf != b"\r\n":
                    raise RequestProblem(400, "Malformed chunk terminator")
            return bytes(data)
        cl = self.headers.get("Content-Length")
        if cl is None:
            return b""
        try:
            length = int(cl.strip())
        except ValueError:
            raise RequestProblem(400, "Invalid Content-Length")
        if length < 0:
            raise RequestProblem(400, "Invalid Content-Length")
        if length > MAX_BODY_BYTES:
            raise RequestProblem(413, "Request body too large")
        if length == 0:
            return b""
        data = self.rfile.read(length)
        if data is None or len(data) != length:
            raise RequestProblem(400, "Incomplete request body")
        return data

    # ---- OPTIONS ----
    def _do_options(self) -> Response:
        return Response(
            200,
            {
                "DAV": "1, 2",
                "MS-Author-Via": "DAV",
                "Allow": ALLOW_HEADER,
                "Public": ALLOW_HEADER,
                "Accept-Ranges": "bytes",
            },
        )

    # ---- PROPFIND ----
    def _do_propfind(self) -> Response:
        self._read_body()
        depth = (self.headers.get("Depth") or "infinity").strip().lower()
        if depth not in ("0", "1", "infinity"):
            return text_response(400, "Unsupported Depth header")
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        if not target.exists():
            return text_response(404, "Not found")
        entries: list[tuple[Path, list[str]]] = [(target, segments)]
        if target.is_dir() and depth != "0":
            self._collect_children(target, segments, entries, recursive=(depth == "infinity"))
        return xml_response(207, propfind_response_xml(entries, self.state), {"DAV": "1, 2"})

    def _collect_children(self, directory: Path, segments: list[str], entries: list, recursive: bool) -> None:
        try:
            children = sorted(directory.iterdir(), key=lambda p: p.name)
        except OSError:
            return
        for child in children:
            if child.name.startswith(".winwebdav-put-") and child.name.endswith(".tmp"):
                continue
            child_segments = segments + [child.name]
            entries.append((child, child_segments))
            if recursive and child.is_dir():
                self._collect_children(child, child_segments, entries, recursive=True)

    # ---- GET / HEAD ----
    def _do_head(self) -> Response:
        return self._get_or_head()

    def _do_get(self) -> Response:
        return self._get_or_head()

    def _get_or_head(self) -> Response:
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, _segments = resolved
        if not target.exists():
            return text_response(404, "Not found")
        if target.is_dir():
            try:
                names = sorted(child.name + ("/" if child.is_dir() else "") for child in target.iterdir())
            except OSError:
                return text_response(500, "Cannot list directory")
            body = ("\n".join(names) + ("\n" if names else "")).encode("utf-8")
            return Response(200, {"Accept-Ranges": "none"}, body, "text/plain; charset=utf-8")
        try:
            data = target.read_bytes()
            st = target.stat()
        except OSError:
            return text_response(500, "Cannot read file")
        ctype = mimetypes.guess_type(target.name)[0] or "application/octet-stream"
        headers = {
            "Last-Modified": http_date(st.st_mtime),
            "ETag": etag_for(st),
            "Accept-Ranges": "bytes",
        }
        rng = self.headers.get("Range")
        if rng:
            parsed = parse_range_header(rng, len(data))
            if parsed is None:
                return Response(416, {"Content-Range": "bytes */{}".format(len(data))}, b"", None)
            if parsed != "ignore":
                start, end = parsed
                headers["Content-Range"] = "bytes {}-{}/{}".format(start, end, len(data))
                return Response(206, headers, data[start:end + 1], ctype)
        return Response(200, headers, data, ctype)

    # ---- PUT ----
    def _do_put(self) -> Response:
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        if not segments:
            return text_response(405, "Cannot PUT to collection root", {"Allow": ALLOW_HEADER})
        data = self._read_body()
        if target.exists() and target.is_dir():
            return text_response(405, "Target is a collection", {"Allow": ALLOW_HEADER})
        parent = target.parent
        if not parent.is_dir():
            return text_response(409, "Parent collection does not exist")
        existed = target.exists()
        temp = parent / (".winwebdav-put-" + uuid.uuid4().hex + ".tmp")
        try:
            with open(temp, "wb") as handle:
                handle.write(data)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(temp, target)
        except OSError:
            try:
                if temp.exists():
                    temp.unlink()
            except OSError:
                pass
            return text_response(500, "Cannot write file")
        return Response(204 if existed else 201, {"ETag": etag_for(target.stat())})

    # ---- DELETE ----
    def _do_delete(self) -> Response:
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        if not segments:
            return text_response(403, "Refusing to delete fixture root")
        if not target.exists():
            return text_response(404, "Not found")
        try:
            if target.is_dir():
                shutil.rmtree(target)
            else:
                os.unlink(target)
        except OSError:
            return text_response(500, "Cannot delete resource")
        return Response(204)

    # ---- MKCOL ----
    def _do_mkcol(self) -> Response:
        body = self._read_body()
        if body:
            return text_response(415, "MKCOL request body is not supported")
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        if not segments or target.exists():
            return text_response(405, "Collection already exists", {"Allow": ALLOW_HEADER})
        if not target.parent.is_dir():
            return text_response(409, "Parent collection does not exist")
        try:
            target.mkdir()
        except FileExistsError:
            return text_response(405, "Collection already exists", {"Allow": ALLOW_HEADER})
        except OSError:
            return text_response(500, "Cannot create collection")
        return Response(201)

    # ---- MOVE / COPY ----
    def _do_move(self) -> Response:
        return self._move_or_copy(move=True)

    def _do_copy(self) -> Response:
        return self._move_or_copy(move=False)

    def _move_or_copy(self, move: bool) -> Response:
        self._read_body()
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        source, source_segments = resolved
        if not source_segments:
            return text_response(403, "Refusing to move or copy fixture root")
        if not source.exists():
            return text_response(404, "Not found")
        destination_header = self.headers.get("Destination")
        if not destination_header:
            return text_response(400, "Destination header is required")
        dest_parts = urllib.parse.urlsplit(destination_header.strip())
        if dest_parts.scheme and dest_parts.scheme.lower() not in ("http", "https"):
            return text_response(400, "Unsupported Destination scheme")
        if dest_parts.query or dest_parts.fragment:
            return text_response(400, "Destination must not contain query or fragment")
        dest_resolved = self.state.resolve(dest_parts.path or "")
        if dest_resolved is None:
            return text_response(403, "Destination is outside the fixture namespace")
        destination, dest_segments = dest_resolved
        if not dest_segments:
            return text_response(403, "Refusing to overwrite fixture root")
        source_is_dir = source.is_dir()
        if destination == source or (source_is_dir and source in destination.parents):
            return text_response(403, "Source and destination overlap")
        if not destination.parent.is_dir():
            return text_response(409, "Destination parent collection does not exist")
        overwrite = (self.headers.get("Overwrite") or "T").strip().upper()
        existed = destination.exists()
        if existed and overwrite == "F":
            return text_response(412, "Destination exists and Overwrite is F")
        try:
            if existed:
                if destination.is_dir():
                    shutil.rmtree(destination)
                else:
                    os.unlink(destination)
            if move:
                shutil.move(str(source), str(destination))
            elif source_is_dir:
                shutil.copytree(source, destination, copy_function=shutil.copy2)
            else:
                shutil.copy2(source, destination)
        except OSError:
            return text_response(500, "Cannot move or copy resource")
        return Response(204 if existed else 201)

    # ---- LOCK / UNLOCK（咨询锁） ----
    def _do_lock(self) -> Response:
        body = self._read_body()
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        is_dir = target.is_dir()
        if not target.exists():
            if not target.parent.is_dir():
                return text_response(409, "Parent collection does not exist")
            is_dir = False
        href = self.state.href_for(segments, is_dir)
        if not body:
            token = extract_lock_token(self.headers.get("If") or "")
            if not token:
                token = extract_lock_token(self.headers.get("Lock-Token") or "")
            lock = None
            if token:
                lock = next((item for item in self.state.locks.values() if item["token"] == token), None)
            if lock is None:
                return text_response(412, "Lock refresh requires a valid lock token")
            lock["timeout"] = "Second-3600"
            return xml_response(200, lock_body_xml(lock), {"Timeout": "Second-3600"})
        depth = (self.headers.get("Depth") or "infinity").strip().lower()
        if depth not in ("0", "infinity"):
            depth = "0"
        if not is_dir:
            depth = "0"
        token = "urn:uuid:" + str(uuid.uuid4())
        lock = {
            "token": token,
            "root_href": href,
            "depth": depth,
            "timeout": "Second-3600",
            "owner": "local-fixture",
        }
        self.state.locks[href] = lock
        return xml_response(200, lock_body_xml(lock), {"Lock-Token": "<{}>".format(token), "Timeout": "Second-3600"})

    def _do_unlock(self) -> Response:
        self._read_body()
        token = extract_lock_token(self.headers.get("Lock-Token") or "")
        if not token:
            return text_response(400, "Lock-Token header is required")
        for key, lock in list(self.state.locks.items()):
            if lock["token"] == token:
                del self.state.locks[key]
                return Response(204)
        return text_response(409, "Unknown lock token")

    # ---- PROPPATCH（仅回显成功，不持久化属性） ----
    def _do_proppatch(self) -> Response:
        body = self._read_body()
        resolved = self.state.resolve(self.path)
        if resolved is None:
            return text_response(404, "Not found")
        target, segments = resolved
        if not target.exists():
            return text_response(404, "Not found")
        prop_elements: list[ET.Element] = []
        if body:
            try:
                request_root = ET.fromstring(body)
            except ET.ParseError:
                return text_response(400, "Malformed XML body")
            for prop in request_root.iter("{" + DAV_NS + "}prop"):
                prop_elements.extend(list(prop))
        ET.register_namespace("D", DAV_NS)
        multistatus = ET.Element("{" + DAV_NS + "}multistatus")
        response_el = ET.SubElement(multistatus, "{" + DAV_NS + "}response")
        href_el = ET.SubElement(response_el, "{" + DAV_NS + "}href")
        href_el.text = self.state.href_for(segments, target.is_dir())
        propstat = ET.SubElement(response_el, "{" + DAV_NS + "}propstat")
        prop_out = ET.SubElement(propstat, "{" + DAV_NS + "}prop")
        for element in prop_elements:
            ET.SubElement(prop_out, element.tag)
        status_el = ET.SubElement(propstat, "{" + DAV_NS + "}status")
        status_el.text = "HTTP/1.1 200 OK"
        xml_bytes = ET.tostring(multistatus, encoding="utf-8", xml_declaration=True)
        return Response(207, {"DAV": "1, 2"}, xml_bytes, 'application/xml; charset="utf-8"')


def lock_body_xml(lock: dict) -> str:
    return XML_DECL + '<D:prop xmlns:D="DAV:">' + lockdiscovery_xml(lock) + "</D:prop>"


def extract_lock_token(value: str) -> str | None:
    """从 Lock-Token 或 If 头提取第一个尖括号中的令牌。"""
    start = value.find("<")
    if start < 0:
        return None
    end = value.find(">", start + 1)
    if end < 0:
        return None
    token = value[start + 1:end].strip()
    if token.lower().startswith("urn:uuid:") or token.lower().startswith("opaquelocktoken:"):
        return token
    return None


def parse_range_header(value: str, size: int):
    """返回 (start,end)、None（不可满足）或 "ignore"（多段/非 bytes，按完整响应处理）。"""
    header = value.strip()
    if not header.lower().startswith("bytes="):
        return "ignore"
    spec = header[6:].strip()
    if "," in spec:
        return "ignore"
    if size <= 0:
        return None
    start_s, sep, end_s = spec.partition("-")
    if not sep:
        return None
    try:
        if start_s == "":
            suffix = int(end_s)
            if suffix <= 0:
                return None
            start = max(0, size - suffix)
            end = size - 1
        else:
            start = int(start_s)
            end = int(end_s) if end_s != "" else size - 1
            if start < 0 or end < start or start >= size:
                return None
            end = min(end, size - 1)
    except ValueError:
        return None
    return start, end


class DavHandler(DavHandlerMixin):
    """实际的 BaseHTTPRequestHandler 子类（延迟绑定以避免循环导入问题）。"""


# http.server 在类定义时不需要继承也可工作，但必须真正继承 BaseHTTPRequestHandler。
import http.server as _http_server  # noqa: E402


class DavHTTPHandler(DavHandlerMixin, _http_server.BaseHTTPRequestHandler):
    pass


class IPv4Server(_http_server.ThreadingHTTPServer):
    address_family = socket.AF_INET
    daemon_threads = True
    allow_reuse_address = True

    def handle_error(self, request, client_address):
        exc_type = sys.exc_info()[0]
        name = getattr(exc_type, "__name__", "error")
        try:
            sys.stderr.write("[fixture] connection error: " + name + "\n")
            sys.stderr.flush()
        except Exception:
            pass


class IPv6Server(IPv4Server):
    address_family = socket.AF_INET6

    def server_bind(self):
        self.socket.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        super().server_bind()


def build_servers(state: FixtureState, cert: str, key: str, port: int, ipv4_only: bool):
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    context.load_cert_chain(certfile=cert, keyfile=key)
    servers = []
    v4 = IPv4Server(("127.0.0.1", port), DavHTTPHandler)
    v4.state = state
    v4.socket = context.wrap_socket(v4.socket, server_side=True)
    servers.append(v4)
    actual_port = v4.server_address[1]
    ipv6_bound = False
    if not ipv4_only:
        try:
            v6 = IPv6Server(("::1", actual_port), DavHTTPHandler)
            v6.state = state
            v6.socket = context.wrap_socket(v6.socket, server_side=True)
            servers.append(v6)
            ipv6_bound = True
        except OSError:
            ipv6_bound = False
    return servers, actual_port, ipv6_bound


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="WinWebDAV local HTTPS WebDAV fixture")
    parser.add_argument("--root", required=True, help="fixture storage directory (temporary)")
    parser.add_argument("--cert", required=True, help="PEM certificate for localhost")
    parser.add_argument("--key", required=True, help="PEM private key")
    parser.add_argument("--username", required=True)
    parser.add_argument("--password-env", default="WINWEBDAV_FIXTURE_PASSWORD", help="environment variable holding the synthetic fixture password")
    parser.add_argument("--prefix", default="/dav", help="URL prefix, default /dav (must not be /)")
    parser.add_argument("--port", type=int, default=0, help="TCP port, 0 selects a free loopback port")
    parser.add_argument("--ipv4-only", action="store_true")
    parser.add_argument("--ready-file", default=None, help="write JSON readiness info atomically to this path")
    parser.add_argument("--log-file", default=None, help="sanitized JSONL access log path")
    args = parser.parse_args(argv)

    prefix = "/" + args.prefix.strip("/")
    if prefix == "/":
        sys.stderr.write("fixture: --prefix must not be the server root\n")
        return 2
    password = os.environ.get(args.password_env, "")
    if not args.username or not password:
        sys.stderr.write("fixture: --username and non-empty password environment variable are required\n")
        return 2
    root = Path(args.root)
    if not root.is_dir():
        sys.stderr.write("fixture: --root directory does not exist\n")
        return 2
    for label, path in (("--cert", args.cert), ("--key", args.key)):
        if not Path(path).is_file():
            sys.stderr.write("fixture: " + label + " file does not exist\n")
            return 2
    if args.port < 0 or args.port > 65535:
        sys.stderr.write("fixture: --port out of range\n")
        return 2

    state = FixtureState(root, args.username, password, prefix, args.log_file)
    try:
        servers, port, ipv6_bound = build_servers(state, args.cert, args.key, args.port, args.ipv4_only)
    except Exception as exc:
        sys.stderr.write("fixture: failed to start TLS server: " + type(exc).__name__ + "\n")
        return 1

    stop_event = threading.Event()

    def request_stop(signum, frame):
        stop_event.set()

    for sig_name in ("SIGINT", "SIGTERM"):
        sig = getattr(signal, sig_name, None)
        if sig is not None:
            try:
                signal.signal(sig, request_stop)
            except (ValueError, OSError):
                pass

    threads = []
    for server in servers:
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.1}, daemon=True)
        thread.start()
        threads.append(thread)

    info = {
        "event": "ready",
        "pid": os.getpid(),
        "port": port,
        "ipv4": "127.0.0.1",
        "ipv6": "::1" if ipv6_bound else None,
        "prefix": prefix,
        "url": "https://localhost:{}{}".format(port, prefix),
        "tls": ssl.OPENSSL_VERSION,
    }
    if args.ready_file:
        temp_ready = args.ready_file + ".tmp"
        with open(temp_ready, "w", encoding="utf-8") as handle:
            json.dump(info, handle)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temp_ready, args.ready_file)
    try:
        sys.stdout.write(json.dumps(info) + "\n")
        sys.stdout.flush()
    except OSError:
        pass

    try:
        while not stop_event.wait(0.2):
            pass
    except KeyboardInterrupt:
        pass
    finally:
        for server in servers:
            try:
                server.shutdown()
                server.server_close()
            except Exception:
                pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
