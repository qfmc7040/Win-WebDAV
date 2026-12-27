#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""t6 可选补充：仅回环、无认证的明文 HTTP WebDAV 最小端点（测试资产，不是产品路径）。

复用 dav_fixture.py 的 WebDAV 语义，仅用于：
  * 以 Windows 原生 net use / WNet 在专用盘符（X:/Y:/V:）建立无凭据的“外部对照映射”；
  * 在系统允许明文 HTTP 时，有限验证 CLI --allow-http 警告与 HTTP 挂载补充路径。
绝不监听非回环地址，不记录任何凭据（本端点不要求认证，仅用于合成测试数据）。
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import dav_fixture as df  # noqa: E402


class NoAuthDavHandler(df.DavHTTPHandler):
    def _check_auth(self) -> str:
        return "ok"


class PlainServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def handle_error(self, request, client_address):
        exc_type = sys.exc_info()[0]
        try:
            sys.stderr.write("[plain-http-fixture] connection error: " + getattr(exc_type, "__name__", "error") + "\n")
            sys.stderr.flush()
        except Exception:
            pass


def start_plain_fixture(root: Path, prefix: str = "/dav", port: int = 0, log_path: str | None = None):
    """在当前进程后台线程启动端点；返回 (server, thread, port, state)。调用方负责 shutdown/server_close。"""
    root.mkdir(parents=True, exist_ok=True)
    prefix = "/" + prefix.strip("/")
    if prefix == "/":
        raise ValueError("prefix must not be root")
    state = df.FixtureState(root, "anonymous-fixture", "unused", prefix, log_path)
    server = PlainServer(("127.0.0.1", int(port)), NoAuthDavHandler)
    server.state = state
    actual_port = int(server.server_address[1])
    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.1}, name="plain-http-fixture", daemon=True)
    thread.start()
    return server, thread, actual_port, state


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Loopback-only unauthenticated plain HTTP WebDAV test endpoint")
    parser.add_argument("--root", required=True)
    parser.add_argument("--prefix", default="/dav")
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--ready-file", default=None)
    args = parser.parse_args(argv)
    server, thread, port, _state = start_plain_fixture(Path(args.root), args.prefix, args.port, None)
    info = {"event": "ready", "port": port, "url": f"http://127.0.0.1:{port}/{args.prefix.strip('/')}/", "auth": "none", "scheme": "http"}
    if args.ready_file:
        tmp = args.ready_file + ".tmp"
        with open(tmp, "w", encoding="utf-8") as handle:
            json.dump(info, handle)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp, args.ready_file)
    print(json.dumps(info), flush=True)
    try:
        while True:
            time.sleep(0.25)
    except KeyboardInterrupt:
        pass
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2.0)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
