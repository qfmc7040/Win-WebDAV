r"""本地 HTTPS WebDAV 夹具的 Windows 生命周期助手（仅 Python 标准库）。

职责：
  * 用 Git 自带 openssl.exe 生成临时 localhost 自签证书（RSA-2048 / SHA-256 / SAN）。
  * 仅把该证书临时加入“当前用户”的受信任根存储（CurrentUser\Root），绝不写 HKLM。
  * 以子进程启动 dav_fixture.py，用随机合成密码经环境变量传入，密码不进 argv。
  * close() 幂等清理：终止夹具进程、校验端口关闭、删除测试证书、删除临时目录。

安全边界：
  * 只允许使用 W:/X:/Y: 作为将来的挂载候选，绝不返回或操作 Z:。
  * 证书删除只用 certutil -user -delstore；若当前用户存储安装/删除被 UAC 或确认框阻塞，
    记录 TrustStoreBlocked 并交还调用方/队长，不切换到其它提权或绕过路径。
"""
from __future__ import annotations

import ctypes
import hashlib
import json
import os
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import time
from pathlib import Path

E2E_DIR = Path(__file__).resolve().parent
DAV_FIXTURE_SCRIPT = E2E_DIR / "dav_fixture.py"
DEFAULT_OPENSSL = Path(r"E:\GIT\Git\usr\bin\openssl.exe")
DEFAULT_USERNAME = "winwebdav-fixture"
PASSWORD_ENV = "WINWEBDAV_FIXTURE_PASSWORD"
TEST_DRIVE_CANDIDATES = ("W", "X", "Y")
CURL_TIMEOUT_SECONDS = 20.0
CERT_UTIL_TIMEOUT_SECONDS = 15.0


class FixtureEnvironmentError(RuntimeError):
    """夹具环境准备失败（非产品缺陷）。"""


class TrustStoreBlocked(FixtureEnvironmentError):
    """当前用户根证书存储的安装/删除未能完成，可能被 UAC/确认框或策略阻塞。"""

    def __init__(self, message: str, timed_out: bool = False, returncode: int | None = None):
        super().__init__(message)
        self.timed_out = timed_out
        self.returncode = returncode


def _decode_console(data: bytes | None) -> str:
    if not data:
        return ""
    for encoding in ("utf-8", "gbk", "cp936", "latin-1"):
        try:
            return data.decode(encoding)
        except UnicodeDecodeError:
            continue
    return data.decode("latin-1", errors="replace")


def _run_tool(argv: list[str], *, timeout: float, env: dict | None = None, cwd: str | None = None) -> subprocess.CompletedProcess:
    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    return subprocess.run(
        argv,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
        env=env,
        cwd=cwd,
        creationflags=creationflags,
        check=False,
    )


def _tail(text: str, limit: int = 600) -> str:
    text = text.strip()
    return text if len(text) <= limit else "..." + text[-limit:]


def find_openssl() -> str:
    override = os.environ.get("WINWEBDAV_OPENSSL")
    candidates = [override] if override else []
    candidates.append(str(DEFAULT_OPENSSL))
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return str(Path(candidate))
    found = shutil.which("openssl.exe") or shutil.which("openssl")
    if found:
        return found
    raise FixtureEnvironmentError(
        "未找到 openssl.exe：已确认路径 E:/GIT/Git/usr/bin/openssl.exe 不存在，可用 WINWEBDAV_OPENSSL 指定。"
    )


def find_curl() -> str:
    override = os.environ.get("WINWEBDAV_CURL")
    if override and Path(override).is_file():
        return str(Path(override))
    found = shutil.which("curl.exe") or shutil.which("curl")
    if found:
        return found
    system_root = os.environ.get("SystemRoot", r"C:\Windows")
    candidate = Path(system_root) / "System32" / "curl.exe"
    if candidate.is_file():
        return str(candidate)
    raise FixtureEnvironmentError("未找到 curl.exe（Windows 自带 curl 预期位于 System32）。")


def _certutil_path() -> str:
    system_root = os.environ.get("SystemRoot", r"C:\Windows")
    candidate = Path(system_root) / "System32" / "certutil.exe"
    if candidate.is_file():
        return str(candidate)
    found = shutil.which("certutil.exe") or shutil.which("certutil")
    if found:
        return found
    raise FixtureEnvironmentError("未找到 certutil.exe。")


# ---------------------------------------------------------------------------
# 证书生成与只读解析
# ---------------------------------------------------------------------------

def generate_self_signed_cert(out_dir: str | os.PathLike, *, validity_days: int = 2) -> dict:
    """生成仅用于本机测试的临时自签证书，返回路径与指纹（不接触系统存储）。"""
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    cert_path = out / "fixture-cert.pem"
    key_path = out / "fixture-key.pem"
    openssl = find_openssl()
    argv = [
        openssl, "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-nodes",
        "-keyout", str(key_path), "-out", str(cert_path), "-days", str(int(validity_days)),
        "-subj", "/CN=WinWebDAV Local Fixture",
        "-addext", "basicConstraints=critical,CA:TRUE",
        "-addext", "keyUsage=critical,digitalSignature,keyEncipherment,keyCertSign",
        "-addext", "extendedKeyUsage=serverAuth",
        "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1,IP:::1",
    ]
    try:
        completed = _run_tool(argv, timeout=40.0)
    except subprocess.TimeoutExpired as exc:
        raise FixtureEnvironmentError("openssl 生成证书超时（40 秒）。") from exc
    if completed.returncode != 0 or not cert_path.is_file() or not key_path.is_file():
        detail = _tail(_decode_console(completed.stderr) + "\n" + _decode_console(completed.stdout))
        raise FixtureEnvironmentError(f"openssl 生成证书失败 rc={completed.returncode}: {detail}")
    pem = cert_path.read_text(encoding="ascii")
    der = ssl.PEM_cert_to_DER_cert(pem)
    return {
        "cert_path": cert_path,
        "key_path": key_path,
        "der": der,
        "sha1": hashlib.sha1(der).hexdigest().upper(),
        "sha256": hashlib.sha256(der).hexdigest().upper(),
        "validity_days": int(validity_days),
        "subject": "CN=WinWebDAV Local Fixture",
        "san": "DNS:localhost, IP:127.0.0.1, IP:::1",
    }


def describe_certificate(cert_path: str | os.PathLike) -> str:
    """只读调用 openssl x509 输出主题、有效期、SAN 等证据文本。"""
    openssl = find_openssl()
    completed = _run_tool(
        [openssl, "x509", "-in", str(cert_path), "-noout", "-subject", "-issuer", "-dates", "-fingerprint", "-sha256", "-ext", "subjectAltName"],
        timeout=20.0,
    )
    return (_decode_console(completed.stdout) + _decode_console(completed.stderr)).strip()


# ---------------------------------------------------------------------------
# 当前用户根证书存储：只读枚举用 crypt32；增删只用 certutil -user
# ---------------------------------------------------------------------------

def _crypt32_enum_root_sha1() -> list[str]:
    if os.name != "nt":
        raise FixtureEnvironmentError("证书存储检查仅支持 Windows。")
    from ctypes import wintypes

    crypt32 = ctypes.WinDLL("crypt32", use_last_error=True)

    class CERT_CONTEXT(ctypes.Structure):
        _fields_ = [
            ("dwCertEncodingType", wintypes.DWORD),
            ("pbCertEncoded", ctypes.POINTER(ctypes.c_ubyte)),
            ("cbCertEncoded", wintypes.DWORD),
            ("pCertInfo", ctypes.c_void_p),
            ("hCertStore", ctypes.c_void_p),
        ]

    CERT_STORE_PROV_SYSTEM_W = ctypes.c_void_p(10)
    CERT_SYSTEM_STORE_CURRENT_USER = 0x00010000
    crypt32.CertOpenStore.argtypes = [ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD, ctypes.c_wchar_p]
    crypt32.CertOpenStore.restype = ctypes.c_void_p
    crypt32.CertEnumCertificatesInStore.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    crypt32.CertEnumCertificatesInStore.restype = ctypes.POINTER(CERT_CONTEXT)
    crypt32.CertFreeCertificateContext.argtypes = [ctypes.c_void_p]
    crypt32.CertFreeCertificateContext.restype = wintypes.BOOL
    crypt32.CertCloseStore.argtypes = [ctypes.c_void_p, wintypes.DWORD]
    crypt32.CertCloseStore.restype = wintypes.BOOL

    store = crypt32.CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, None, CERT_SYSTEM_STORE_CURRENT_USER, "ROOT")
    if not store:
        raise FixtureEnvironmentError(f"CertOpenStore(CurrentUser\\Root) 失败，Win32={ctypes.get_last_error()}")
    digests: list[str] = []
    try:
        ctx = crypt32.CertEnumCertificatesInStore(store, None)
        while ctx:
            try:
                item = ctx.contents
                raw = ctypes.string_at(item.pbCertEncoded, item.cbCertEncoded)
                digests.append(hashlib.sha1(raw).hexdigest().upper())
            finally:
                # CertEnumCertificatesInStore 传入非空上下文时会释放上一个上下文；
                # 这里在每次取下一个前手工释放当前上下文，循环结束不再访问 ctx。
                pass
            nxt = crypt32.CertEnumCertificatesInStore(store, ctx)
            # 传入 ctx 后 crypt32 已释放它；不能再次 CertFreeCertificateContext(ctx)。
            ctx = nxt
    finally:
        crypt32.CertCloseStore(store, 0)
    return digests


def cert_in_current_user_root(thumbprint_sha1: str) -> bool:
    """只读查询当前用户 Root 存储中是否存在指定 SHA-1 指纹的证书。"""
    return thumbprint_sha1.upper() in _crypt32_enum_root_sha1()


def install_cert_current_user_root(cert_path: str | os.PathLike, thumbprint_sha1: str) -> None:
    """把临时证书加入当前用户 Root；失败或超时抛出 TrustStoreBlocked，不绕过。"""
    argv = [_certutil_path(), "-user", "-addstore", "Root", str(cert_path)]
    try:
        completed = _run_tool(argv, timeout=CERT_UTIL_TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired as exc:
        raise TrustStoreBlocked(
            f"certutil -user -addstore Root 在 {CERT_UTIL_TIMEOUT_SECONDS:.0f} 秒内未返回（可能被 UAC/确认弹窗阻塞）。",
            timed_out=True,
        ) from exc
    output = _decode_console(completed.stdout) + _decode_console(completed.stderr)
    if completed.returncode != 0:
        raise TrustStoreBlocked(
            f"certutil -user -addstore Root 失败 rc={completed.returncode}: {_tail(output)}",
            returncode=completed.returncode,
        )
    if not cert_in_current_user_root(thumbprint_sha1):
        raise TrustStoreBlocked(
            f"certutil 报告成功但当前用户 Root 中未发现指纹 {thumbprint_sha1}。输出: {_tail(output)}",
            returncode=completed.returncode,
        )


def delete_cert_current_user_root(thumbprint_sha1: str) -> dict:
    """仅删除当前用户 Root 中指定指纹的测试证书，并回读确认。阻塞时抛 TrustStoreBlocked。"""
    argv = [_certutil_path(), "-user", "-delstore", "Root", thumbprint_sha1]
    try:
        completed = _run_tool(argv, timeout=CERT_UTIL_TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired as exc:
        still = cert_in_current_user_root(thumbprint_sha1)
        raise TrustStoreBlocked(
            f"certutil -user -delstore Root 在 {CERT_UTIL_TIMEOUT_SECONDS:.0f} 秒内未返回（可能被确认弹窗阻塞）；回读仍存在={still}。",
            timed_out=True,
        ) from exc
    still = cert_in_current_user_root(thumbprint_sha1)
    return {
        "returncode": completed.returncode,
        "output_tail": _tail(_decode_console(completed.stdout) + _decode_console(completed.stderr)),
        "present_after": still,
    }


# ---------------------------------------------------------------------------
# 只读盘符守卫：只允许 W:/X:/Y:
# ---------------------------------------------------------------------------

def available_test_drive_letters() -> list[str]:
    """返回候选 W/X/Y 中当前未被任何逻辑驱动器占用的盘符（只读位掩码，不涉及 Z:）。"""
    if os.name != "nt":
        raise FixtureEnvironmentError("盘符守卫仅支持 Windows。")
    mask = ctypes.WinDLL("kernel32", use_last_error=True).GetLogicalDrives()
    if mask == 0:
        raise FixtureEnvironmentError(f"GetLogicalDrives 失败，Win32={ctypes.get_last_error()}")
    return [letter for letter in TEST_DRIVE_CANDIDATES if not (mask & (1 << (ord(letter) - ord("A"))))]


def pick_free_test_drive() -> str:
    """选取 W/X/Y 中第一个空闲盘符（附冒号，如 'W:'）；无空闲则抛 FixtureEnvironmentError。绝不返回 Z:。"""
    free = available_test_drive_letters()
    if not free:
        raise FixtureEnvironmentError("W:/X:/Y: 均已被占用，没有可用的 E2E 测试盘符；不会使用 Z: 或其他盘符。")
    return free[0] + ":"


# ---------------------------------------------------------------------------
# 夹具进程生命周期
# ---------------------------------------------------------------------------

class LocalFixture:
    """进程内编排：临时证书 -> 临时信任 -> 启动 HTTPS WebDAV 子进程 -> finally 清理。"""

    def __init__(
        self,
        *,
        trust_certificate: bool = True,
        username: str = DEFAULT_USERNAME,
        password: str | None = None,
        ipv4_only: bool = False,
        start_timeout: float = 20.0,
        validity_days: int = 2,
    ) -> None:
        self.username = username
        self._password = password if password is not None else secrets.token_urlsafe(24)
        self.trust_certificate = trust_certificate
        self.ipv4_only = ipv4_only
        self.start_timeout = start_timeout
        self.validity_days = validity_days
        self.temp_dir: Path | None = None
        self.store_root: Path | None = None
        self.cert_path: Path | None = None
        self.key_path: Path | None = None
        self.log_path: Path | None = None
        self.ready_path: Path | None = None
        self.stderr_log: Path | None = None
        self.thumbprint_sha1: str | None = None
        self.cert_sha256: str | None = None
        self.thumbprint_preexisting: bool | None = None
        self.trust_touched = False
        self.trust_added = False
        self.trust_block: dict | None = None
        self.proc: subprocess.Popen | None = None
        self.ready: dict | None = None
        self.port: int | None = None
        self._closed = False
        self._closed_report: dict | None = None

    # -- 只读属性 ---------------------------------------------------------
    @property
    def password(self) -> str:
        return self._password

    @property
    def trust_ok(self) -> bool:
        return bool(self.trust_added and not self.trust_block)

    @property
    def canonical_url(self) -> str:
        """与 ADR §8.4 规范化一致的 URL：非根路径无尾斜杠。"""
        return f"https://localhost:{self.port}/dav"

    @property
    def base_url(self) -> str:
        """带尾斜杠的集合 URL，供 PROPFIND/curl 列目录使用。"""
        return f"https://localhost:{self.port}/dav/"

    @property
    def ipv4_url(self) -> str:
        return f"https://127.0.0.1:{self.port}/dav/"

    def request_log(self) -> list[dict]:
        if not self.log_path or not self.log_path.is_file():
            return []
        entries: list[dict] = []
        for line in self.log_path.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                entries.append(json.loads(line))
            except json.JSONDecodeError:
                entries.append({"raw": line})
        return entries

    def child_output_tail(self, limit: int = 1200) -> str:
        text = ""
        if self.stderr_log and self.stderr_log.is_file():
            text = self.stderr_log.read_text(encoding="utf-8", errors="replace")
        return _tail(text, limit)

    # -- 启动 -------------------------------------------------------------
    def start(self) -> "LocalFixture":
        if self.proc is not None:
            raise FixtureEnvironmentError("夹具实例已启动；请创建新实例。")
        try:
            self.temp_dir = Path(tempfile.mkdtemp(prefix="winwebdav-fixture-"))
            self.store_root = self.temp_dir / "store"
            self.store_root.mkdir()
            self.log_path = self.temp_dir / "fixture-requests.jsonl"
            self.ready_path = self.temp_dir / "fixture-ready.json"
            self.stderr_log = self.temp_dir / "fixture-stderr.log"
            info = generate_self_signed_cert(self.temp_dir / "cert", validity_days=self.validity_days)
            self.cert_path = info["cert_path"]
            self.key_path = info["key_path"]
            self.thumbprint_sha1 = info["sha1"]
            self.cert_sha256 = info["sha256"]

            if self.trust_certificate:
                try:
                    self.thumbprint_preexisting = cert_in_current_user_root(self.thumbprint_sha1)
                except Exception as exc:  # 只读查询失败也不绕过
                    self.trust_block = {"stage": "query_before", "message": str(exc), "timed_out": False}
                    self.thumbprint_preexisting = None
                if self.trust_block is None:
                    if self.thumbprint_preexisting:
                        self.trust_block = {
                            "stage": "add",
                            "message": "随机生成的测试证书指纹竟然已存在于当前用户 Root；为避免删除既有证书，拒绝继续并中止信任安装。",
                            "timed_out": False,
                        }
                    else:
                        try:
                            # 指纹此前确认不存在，从此刻起清理阶段必须确认它已消失。
                            self.trust_touched = True
                            install_cert_current_user_root(self.cert_path, self.thumbprint_sha1)
                            self.trust_added = True
                        except TrustStoreBlocked as exc:
                            self.trust_block = {
                                "stage": "add",
                                "message": str(exc),
                                "timed_out": exc.timed_out,
                                "returncode": exc.returncode,
                            }
                        except Exception as exc:
                            self.trust_block = {"stage": "add", "message": str(exc), "timed_out": False}

            self._spawn()
            return self
        except BaseException:
            self.close()
            raise

    def _spawn(self) -> None:
        assert self.temp_dir is not None and self.cert_path is not None and self.key_path is not None
        assert self.store_root is not None and self.ready_path is not None and self.log_path is not None
        stdout_log = self.temp_dir / "fixture-stdout.log"
        env = os.environ.copy()
        env[PASSWORD_ENV] = self._password
        env["PYTHONDONTWRITEBYTECODE"] = "1"
        env["PYTHONIOENCODING"] = "utf-8"
        env["PYTHONUTF8"] = "1"
        argv = [
            sys.executable, "-B", str(DAV_FIXTURE_SCRIPT),
            "--root", str(self.store_root),
            "--cert", str(self.cert_path),
            "--key", str(self.key_path),
            "--username", self.username,
            "--password-env", PASSWORD_ENV,
            "--ready-file", str(self.ready_path),
            "--log-file", str(self.log_path),
        ]
        if self.ipv4_only:
            argv.append("--ipv4-only")
        creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        with open(stdout_log, "wb") as out_handle, open(self.stderr_log, "wb") as err_handle:
            self.proc = subprocess.Popen(
                argv,
                stdin=subprocess.DEVNULL,
                stdout=out_handle,
                stderr=err_handle,
                env=env,
                cwd=str(E2E_DIR),
                creationflags=creationflags,
                close_fds=True,
            )
        deadline = time.monotonic() + self.start_timeout
        while time.monotonic() < deadline:
            if self.ready_path.is_file():
                try:
                    data = json.loads(self.ready_path.read_text(encoding="utf-8"))
                except (OSError, json.JSONDecodeError):
                    data = None
                if data and isinstance(data.get("port"), int):
                    self.ready = data
                    self.port = int(data["port"])
                    return
            rc = self.proc.poll()
            if rc is not None:
                raise FixtureEnvironmentError(f"夹具进程提前退出 rc={rc}: {self.child_output_tail()}")
            time.sleep(0.05)
        raise FixtureEnvironmentError(f"等待夹具就绪超时（{self.start_timeout:.1f} 秒）: {self.child_output_tail()}")

    # -- 清理 -------------------------------------------------------------
    def stop_process(self) -> dict:
        report: dict = {"process_started": self.proc is not None}
        proc = self.proc
        if proc is not None:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=8.0)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    try:
                        proc.wait(timeout=5.0)
                    except subprocess.TimeoutExpired:
                        pass
            report["exit_code"] = proc.returncode
            report["process_exited"] = proc.poll() is not None
            if proc.poll() is None:
                report["error"] = "夹具子进程在 terminate+kill 后仍未退出"
        else:
            report["process_exited"] = True
        # 端口应不再接受连接（进程退出后 TIME_WAIT 不会监听）。
        port = self.port or (self.ready or {}).get("port")
        if port:
            closed = False
            last_error = ""
            for _ in range(20):
                sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                sock.settimeout(0.3)
                try:
                    sock.connect(("127.0.0.1", int(port)))
                    last_error = "连接仍成功"
                except OSError as exc:
                    closed = True
                    last_error = type(exc).__name__
                finally:
                    sock.close()
                if closed:
                    break
                time.sleep(0.1)
            report["port"] = int(port)
            report["port_closed"] = closed
            if not closed:
                report["port_error"] = last_error
        return report

    def close(self) -> dict:
        """幂等清理；永不抛出，返回可直接展示的清理证据。"""
        if self._closed and self._closed_report is not None:
            return self._closed_report
        report: dict = {}
        try:
            report["process"] = self.stop_process()
        except Exception as exc:
            report["process"] = {"process_exited": False, "error": f"{type(exc).__name__}: {exc}"}

        cert_report: dict = {"touched": self.trust_touched}
        if self.thumbprint_sha1:
            cert_report["thumbprint_sha1"] = self.thumbprint_sha1
        if self.trust_touched and self.thumbprint_sha1:
            try:
                if self.trust_added or cert_in_current_user_root(self.thumbprint_sha1):
                    result = delete_cert_current_user_root(self.thumbprint_sha1)
                    cert_report.update(result)
                    cert_report["delete_attempted"] = True
                else:
                    # 之前尝试过安装但从未观察到证书存在，仍再回读一次。
                    cert_report["present_after"] = cert_in_current_user_root(self.thumbprint_sha1)
                    cert_report["delete_attempted"] = False
                    cert_report["note"] = "安装未成功且回读不存在，无需删除。"
            except Exception as exc:
                cert_report["delete_attempted"] = True
                cert_report["error"] = f"{type(exc).__name__}: {exc}"
                try:
                    cert_report["present_after"] = cert_in_current_user_root(self.thumbprint_sha1)
                except Exception as exc2:
                    cert_report["present_after"] = None
                    cert_report["verify_error"] = f"{type(exc2).__name__}: {exc2}"
        elif self.trust_touched:
            cert_report["present_after"] = None
        else:
            cert_report["present_after"] = False
            cert_report["note"] = "本次未尝试安装证书。"
        if self.trust_block:
            cert_report["trust_block"] = self.trust_block
        report["certificate"] = cert_report

        temp_report: dict = {}
        if self.temp_dir is not None:
            temp_report["path"] = str(self.temp_dir)
            removed = False
            last_exc = ""
            for _ in range(10):
                try:
                    if self.temp_dir.exists():
                        shutil.rmtree(self.temp_dir)
                    if not self.temp_dir.exists():
                        removed = True
                        break
                except OSError as exc:
                    last_exc = f"{type(exc).__name__}: {exc}"
                time.sleep(0.15)
            temp_report["removed"] = removed
            if not removed:
                temp_report["error"] = last_exc or "临时目录仍存在"
        report["temp_dir"] = temp_report

        proc_report = report.get("process", {})
        cert_ok = cert_report.get("present_after") is False and "error" not in cert_report
        ok = bool(proc_report.get("process_exited")) and bool(proc_report.get("port_closed", True)) and cert_ok and bool(temp_report.get("removed", True))
        report["ok"] = ok
        self._closed = True
        self._closed_report = report
        return report
