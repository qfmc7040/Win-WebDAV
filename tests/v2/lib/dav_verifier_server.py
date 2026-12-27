#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Verifier-owned loopback WebDAV fixture (tests/v2, not product code).

Used only to independently exercise WinWebDAV v2's default WinFsp mode and the
2A capacity policy. Binds 127.0.0.1 on an ephemeral port, requires Basic auth
with synthetic credentials held only in memory, stores data only under a
caller-provided temporary root, and never writes credential material to disk
or logs. Quota advertising is configurable per fixture instance.

Supported: OPTIONS, PROPFIND (Depth 0/1), GET/HEAD (single Range), PUT,
MKCOL, DELETE, MOVE (Overwrite F/T), PROPPATCH (minimal success reply).
"""
from __future__ import annotations

import base64
import email.utils
import hmac
import os
import shutil
import threading
import time
import urllib.parse
import xml.sax.saxutils as sax
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

# Quota advertisement modes for RFC 4331 properties on the root collection.
QUOTA_MODES = ("known", "empty", "absent", "partial_used", "partial_available",
               "invalid_text", "zero_total", "overflow")


class FixtureState:
    def __init__(self, root: Path, username: str, password: str, prefix: str = "/dav",
                 quota_mode: str = "absent", quota_used: int = 268435456,
                 quota_available: int = 805306368):
        if quota_mode not in QUOTA_MODES:
            raise ValueError("unknown quota mode")
        self.root = root.resolve()
        self.username = username
        self.password = password
        self.prefix = "/" + prefix.strip("/")
        self.quota_mode = quota_mode
        self.quota_used = int(quota_used)
        self.quota_available = int(quota_available)
        self.lock = threading.RLock()
        self.started = time.time()
        self.methods: dict[str, int] = {}
        self.statuses: dict[str, int] = {}
        self.put_requests = 0
        self.put_bytes = 0
        self.get_bytes = 0
        self.range_requests = 0
        self.propfind_depths: dict[str, int] = {}
        self.slice_hits = 0
        self.errors: list[str] = []

    def note(self, method: str, status: int):
        with self.lock:
            self.methods[method] = self.methods.get(method, 0) + 1
            key = "%s:%d" % (method, status)
            self.statuses[key] = self.statuses.get(key, 0) + 1

    def snapshot(self):
        with self.lock:
            return {
                "methods": dict(sorted(self.methods.items())),
                "statuses": dict(sorted(self.statuses.items())),
                "put_requests": self.put_requests,
                "put_bytes": self.put_bytes,
                "get_bytes": self.get_bytes,
                "range_requests": self.range_requests,
                "slice_hits": self.slice_hits,
                "propfind_depths": dict(self.propfind_depths),
                "quota_mode": self.quota_mode,
            }

    # -------- mapping between URL paths and the temporary storage root --------
    def parse_url_path(self, raw_path: str):
        path = urllib.parse.urlsplit(raw_path).path
        prefix = self.prefix
        if path == prefix or path == prefix + "/":
            return []
        if not path.startswith(prefix + "/"):
            return None
        tail = path[len(prefix) + 1:]
        try:
            decoded = urllib.parse.unquote(tail, encoding="utf-8", errors="strict")
        except UnicodeDecodeError:
            return None
        if "\x00" in decoded or "\\" in decoded:
            return None
        segs = []
        for seg in decoded.split("/"):
            if seg in ("", "."):
                continue
            if seg == ".." or ":" in seg:
                return None
            segs.append(seg)
        return segs

    def local(self, segs):
        p = self.root.joinpath(*segs) if segs else self.root
        # Defence in depth: resolved path must stay beneath the fixture root.
        rp = p.resolve()
        if rp != self.root and self.root not in rp.parents:
            raise ValueError("escaped fixture root")
        return p

    def href(self, segs, is_dir: bool) -> str:
        if not segs:
            return self.prefix + "/"
        quoted = "/".join(urllib.parse.quote(s, safe="") for s in segs)
        return self.prefix + "/" + quoted + ("/" if is_dir else "")

    def quota_xml(self) -> str:
        m = self.quota_mode
        if m == "known":
            return ("<d:quota-used-bytes>%d</d:quota-used-bytes>"
                    "<d:quota-available-bytes>%d</d:quota-available-bytes>"
                    % (self.quota_used, self.quota_available))
        if m == "empty":
            return "<d:quota-used-bytes></d:quota-used-bytes><d:quota-available-bytes></d:quota-available-bytes>"
        if m == "absent":
            return ""
        if m == "partial_used":
            return "<d:quota-used-bytes>%d</d:quota-used-bytes>" % self.quota_used
        if m == "partial_available":
            return "<d:quota-available-bytes>%d</d:quota-available-bytes>" % self.quota_available
        if m == "invalid_text":
            return "<d:quota-used-bytes>not-a-number</d:quota-used-bytes><d:quota-available-bytes>%d</d:quota-available-bytes>" % self.quota_available
        if m == "zero_total":
            return "<d:quota-used-bytes>0</d:quota-used-bytes><d:quota-available-bytes>0</d:quota-available-bytes>"
        if m == "overflow":
            return "<d:quota-used-bytes>18446744073709551615</d:quota-used-bytes><d:quota-available-bytes>1</d:quota-available-bytes>"
        return ""


class _Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "WinWebDAVVerifierFixture/1.0"

    # Silence default request logging (it includes raw paths and peer ports).
    def log_message(self, fmt, *args):
        return

    # ---- response helpers ----
    def _send(self, status: int, body: bytes = b"", headers: dict | None = None, content_type: str | None = None):
        self.send_response(status)
        if content_type:
            self.send_header("Content-Type", content_type)
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        if status not in (204, 304):
            self.send_header("Content-Length", str(len(body if self.command != "HEAD" else b"")))
            if self.command == "HEAD":
                # For HEAD advertise the real representation length.
                self.send_header("Content-Length", str((headers or {}).get("X-Body-Len", len(body))))
        else:
            self.send_header("Content-Length", "0")
        self.send_header("Connection", "close")
        self.end_headers()
        if status not in (204, 304) and self.command != "HEAD" and body:
            try:
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                pass

    def _text(self, status: int, text: str, headers: dict | None = None):
        self._send(status, text.encode("utf-8"), headers, "text/plain; charset=utf-8")

    def _read_body(self) -> bytes:
        te = (self.headers.get("Transfer-Encoding") or "").lower()
        if "chunked" in te:
            out = bytearray()
            while True:
                line = self.rfile.readline(65536).strip()
                if not line:
                    break
                size = int(line.split(b";", 1)[0], 16)
                if size == 0:
                    while True:
                        trailer = self.rfile.readline(65536)
                        if trailer in (b"\r\n", b"\n", b""):
                            break
                    break
                out += self.rfile.read(size)
                self.rfile.read(2)
            return bytes(out)
        try:
            length = int(self.headers.get("Content-Length") or "0")
        except ValueError:
            length = 0
        return self.rfile.read(length) if length > 0 else b""

    def _auth_ok(self) -> bool:
        st = self.server.state
        h = self.headers.get("Authorization") or ""
        if not h.startswith("Basic "):
            return False
        try:
            raw = base64.b64decode(h[6:].strip()).decode("utf-8")
        except Exception:
            return False
        if ":" not in raw:
            return False
        user, pw = raw.split(":", 1)
        return hmac.compare_digest(user.encode(), st.username.encode()) and hmac.compare_digest(pw.encode(), st.password.encode())

    def _require_auth(self) -> bool:
        if self._auth_ok():
            return True
        self._read_body()
        self._send(401, b"Unauthorized", {"WWW-Authenticate": 'Basic realm="winwebdav-verifier-fixture"'}, "text/plain")
        return False

    def _segs(self):
        return self.server.state.parse_url_path(self.path)

    # ---- HTTP methods ----
    def do_OPTIONS(self):
        st = self.server.state
        st.note("OPTIONS", 200)
        self._send(200, b"", {
            "DAV": "1, 2",
            "MS-Author-Via": "DAV",
            "Allow": "OPTIONS, PROPFIND, GET, HEAD, PUT, DELETE, MKCOL, MOVE, PROPPATCH",
        })

    def do_PROPFIND(self):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note("PROPFIND", 401)
            return
        body = self._read_body()
        depth = (self.headers.get("Depth") or "infinity").strip().lower()
        with st.lock:
            st.propfind_depths[depth] = st.propfind_depths.get(depth, 0) + 1
        if segs is None:
            st.note("PROPFIND", 403); self._text(403, "forbidden path"); return
        if depth not in ("0", "1", "infinity"):
            st.note("PROPFIND", 400); self._text(400, "bad depth"); return
        p = st.local(segs)
        if not p.exists():
            st.note("PROPFIND", 404); self._text(404, "not found"); return
        items = [(segs, p)]
        if p.is_dir() and depth != "0":
            try:
                children = sorted(p.iterdir(), key=lambda c: c.name)
            except OSError:
                st.note("PROPFIND", 500); self._text(500, "list failed"); return
            for c in children:
                items.append((segs + [c.name], c))
        parts = ['<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">']
        for isegs, ip in items:
            is_dir = ip.is_dir()
            name = ip.name if isegs else st.prefix.rsplit("/", 1)[-1]
            try:
                mtime = ip.stat().st_mtime
            except OSError:
                mtime = time.time()
            modified = email.utils.formatdate(mtime, usegmt=True)
            href = st.href(isegs, is_dir)
            parts.append("<d:response><d:href>%s</d:href><d:propstat><d:prop>" % sax.escape(href))
            parts.append("<d:displayname>%s</d:displayname>" % sax.escape(name))
            if is_dir:
                parts.append("<d:resourcetype><d:collection/></d:resourcetype>")
                if not isegs:
                    parts.append(st.quota_xml())
            else:
                parts.append("<d:resourcetype/>")
                try:
                    parts.append("<d:getcontentlength>%d</d:getcontentlength>" % ip.stat().st_size)
                except OSError:
                    parts.append("<d:getcontentlength>0</d:getcontentlength>")
            parts.append("<d:getlastmodified>%s</d:getlastmodified>" % modified)
            parts.append("</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>")
        parts.append("</d:multistatus>")
        xml = "".join(parts).encode("utf-8")
        st.note("PROPFIND", 207)
        self._send(207, xml, {}, "application/xml; charset=utf-8")

    def do_GET(self):
        self._get_or_head(with_body=True)

    def do_HEAD(self):
        self._get_or_head(with_body=False)

    def _get_or_head(self, with_body: bool):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note(self.command, 401); return
        if segs is None:
            st.note(self.command, 403); self._text(403, "forbidden path"); return
        p = st.local(segs)
        if not p.is_file():
            st.note(self.command, 404); self._text(404, "not found"); return
        data = p.read_bytes()
        total = len(data)
        rng = self.headers.get("Range")
        status = 200
        hdrs = {"Accept-Ranges": "bytes"}
        if rng and rng.startswith("bytes=") and "," not in rng and rng.endswith("-") is False:
            with st.lock:
                st.range_requests += 1
            spec = rng[6:].strip()
            try:
                a, b = spec.split("-", 1)
                if a == "":
                    # suffix range
                    n = int(b)
                    start = max(0, total - n); end = total - 1
                else:
                    start = int(a); end = int(b) if b else total - 1
                if start < 0 or start >= total or end < start:
                    raise ValueError
                end = min(end, total - 1)
            except (ValueError, TypeError):
                st.note(self.command, 416)
                self._send(416, b"", {"Content-Range": "bytes */%d" % total})
                return
            data = data[start:end + 1]
            status = 206
            hdrs["Content-Range"] = "bytes %d-%d/%d" % (start, end, total)
            with st.lock:
                st.slice_hits += 1
        with st.lock:
            st.get_bytes += len(data) if with_body else 0
        st.note(self.command, status)
        if with_body:
            self._send(status, data, hdrs, "application/octet-stream")
        else:
            # HEAD: send headers with real representation length, no body.
            self.send_response(status)
            self.send_header("Content-Type", "application/octet-stream")
            for k, v in hdrs.items():
                self.send_header(k, v)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Connection", "close")
            self.end_headers()

    def do_PUT(self):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note("PUT", 401); return
        data = self._read_body()
        if segs is None:
            st.note("PUT", 403); self._text(403, "forbidden path"); return
        p = st.local(segs)
        if p.is_dir():
            st.note("PUT", 405); self._text(405, "target is collection"); return
        if not p.parent.is_dir():
            st.note("PUT", 409); self._text(409, "parent missing"); return
        existed = p.exists()
        try:
            tmp = p.with_name(".verifier-upload-%d-%d.tmp" % (os.getpid(), threading.get_ident()))
            tmp.write_bytes(data)
            os.replace(tmp, p)
        except OSError:
            st.note("PUT", 500); self._text(500, "write failed"); return
        with st.lock:
            st.put_requests += 1
            st.put_bytes += len(data)
        st.note("PUT", 204 if existed else 201)
        self._send(204 if existed else 201)

    def do_MKCOL(self):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note("MKCOL", 401); return
        self._read_body()
        if not segs or segs is None:
            st.note("MKCOL", 405); self._text(405, "bad target"); return
        p = st.local(segs)
        if p.exists():
            st.note("MKCOL", 405); self._text(405, "exists"); return
        if not p.parent.is_dir():
            st.note("MKCOL", 409); self._text(409, "parent missing"); return
        try:
            p.mkdir()
        except OSError:
            st.note("MKCOL", 500); self._text(500, "mkdir failed"); return
        st.note("MKCOL", 201); self._send(201)

    def do_DELETE(self):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note("DELETE", 401); return
        self._read_body()
        if not segs or segs is None:
            st.note("DELETE", 403); self._text(403, "bad target"); return
        p = st.local(segs)
        if not p.exists():
            st.note("DELETE", 404); self._text(404, "not found"); return
        try:
            if p.is_dir():
                if any(p.iterdir()):
                    st.note("DELETE", 409); self._text(409, "collection not empty"); return
                p.rmdir()
            else:
                p.unlink()
        except OSError:
            st.note("DELETE", 500); self._text(500, "delete failed"); return
        st.note("DELETE", 204); self._send(204)

    def do_MOVE(self):
        st = self.server.state
        segs = self._segs()
        if not self._require_auth():
            st.note("MOVE", 401); return
        self._read_body()
        if not segs or segs is None:
            st.note("MOVE", 403); self._text(403, "bad source"); return
        dest_hdr = self.headers.get("Destination") or ""
        du = urllib.parse.urlsplit(dest_hdr)
        host = self.headers.get("Host") or ""
        if du.scheme not in ("http", "https") or du.netloc.lower() != host.lower():
            st.note("MOVE", 502); self._text(502, "bad destination"); return
        dsegs = st.parse_url_path(du.path)
        if not dsegs:
            st.note("MOVE", 403); self._text(403, "bad destination path"); return
        src = st.local(segs); dst = st.local(dsegs)
        if not src.exists():
            st.note("MOVE", 404); self._text(404, "not found"); return
        if not dst.parent.is_dir():
            st.note("MOVE", 409); self._text(409, "destination parent missing"); return
        overwrite = (self.headers.get("Overwrite") or "T").strip().upper() == "T"
        existed = dst.exists()
        if existed:
            if not overwrite:
                st.note("MOVE", 412); self._text(412, "destination exists"); return
            if dst.is_dir():
                if any(dst.iterdir()):
                    st.note("MOVE", 409); self._text(409, "destination collection not empty"); return
                dst.rmdir()
            else:
                dst.unlink()
        try:
            os.replace(src, dst) if src.is_file() else os.rename(src, dst)
        except OSError:
            st.note("MOVE", 500); self._text(500, "move failed"); return
        st.note("MOVE", 204 if existed else 201)
        self._send(204 if existed else 201)

    def do_PROPPATCH(self):
        st = self.server.state
        if not self._require_auth():
            st.note("PROPPATCH", 401); return
        self._read_body()
        st.note("PROPPATCH", 207)
        xml = ('<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>%s</d:href>'
               '<d:propstat><d:prop/><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>'
               % sax.escape(self.path)).encode("utf-8")
        self._send(207, xml, {}, "application/xml; charset=utf-8")

    def do_LOCK(self):
        self.server.state.note("LOCK", 405); self._read_body(); self._text(405, "locks unsupported")

    def do_UNLOCK(self):
        self.server.state.note("UNLOCK", 405); self._read_body(); self._text(405, "locks unsupported")

    # Any other method gets a logged 405 rather than the BaseHTTPRequestHandler 501 page.
    def __getattr__(self, name):
        if name.startswith("do_"):
            def _unsupported():
                self.server.state.note(name[3:], 405)
                try:
                    self._read_body()
                except Exception:
                    pass
                self._text(405, "unsupported")
            return _unsupported
        raise AttributeError(name)


class _Server(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class RunningFixture:
    def __init__(self, root: Path, username: str, password: str, prefix: str = "/dav",
                 quota_mode: str = "absent", quota_used: int = 268435456,
                 quota_available: int = 805306368):
        self.state = FixtureState(root, username, password, prefix, quota_mode, quota_used, quota_available)
        self.server = _Server(("127.0.0.1", 0), _Handler)
        self.server.state = self.state
        self.port = int(self.server.server_address[1])
        self.thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
        self.thread.start()

    @property
    def base_url(self):
        return "http://127.0.0.1:%d%s/" % (self.port, self.state.prefix)

    def stop(self):
        try:
            self.server.shutdown()
        finally:
            self.server.server_close()
            self.thread.join(timeout=3)
