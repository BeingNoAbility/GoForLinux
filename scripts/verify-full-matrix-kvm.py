#!/usr/bin/env python3
"""
GoForLinux — Full 5-Mode x 3-Distro KVM + OVMF UEFI Secure Boot Verification Harness.

Provides reusable building blocks for real-VM end-to-end verification:
  - QMP client (screendump -> pure-Python PNG, send-key, type_text, ACPI powerdown)
  - Local HTTP/CONNECT test proxy (unauthenticated & Basic-Auth, with hit logging)
  - QEMU launcher with OVMF Microsoft Secure Boot, xHCI USB 3.0, VirtIO/NVMe, SSH hostfwd
  - SSH guest runner (key auth verification + password auth rejection verification)
  - Comprehensive in-guest assertion script covering EVERY GUI-configurable UserIntent option
  - QCOW2 CoW snapshot/overlay helper for fast multi-variant option sweeps

Zero external Python dependencies (pure Python 3 stdlib).
"""

from __future__ import annotations

import argparse
import base64
import http.server
import json
import os
import select
import shutil
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Optional

REPO_ROOT = Path(__file__).resolve().parent.parent
CACHE_ROOT = Path.home() / ".cache" / "goforlinux-e2e"
SSH_KEY = CACHE_ROOT / "ssh" / "id_ed25519"
SSH_PUB = CACHE_ROOT / "ssh" / "id_ed25519.pub"
GFL_BIN = REPO_ROOT / "target" / "release" / "gfl"

OVMF_SB_CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.ms.fd")
OVMF_SB_VARS = Path("/usr/share/OVMF/OVMF_VARS_4M.ms.fd")
OVMF_SB_UBLUE_VARS = CACHE_ROOT / "OVMF_VARS_4M.ms+ublue.fd"
OVMF_STD_CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.fd")
OVMF_STD_VARS = Path("/usr/share/OVMF/OVMF_VARS_4M.fd")


# ---------------------------------------------------------------------------
# Pure-Python Binary PPM (P6) -> PNG Encoder (zero Pillow/ImageMagick deps)
# ---------------------------------------------------------------------------

def ppm_to_png(ppm_path: Path, png_path: Path) -> None:
    data = ppm_path.read_bytes()
    pos = 0

    def next_token() -> bytes:
        nonlocal pos
        n = len(data)
        while pos < n:
            b = data[pos:pos + 1]
            if b in b" \t\r\n":
                pos += 1
            elif b == b"#":
                nl = data.find(b"\n", pos)
                pos = n if nl == -1 else nl + 1
            else:
                break
        start = pos
        while pos < n and data[pos:pos + 1] not in b" \t\r\n#":
            pos += 1
        return data[start:pos]

    magic = next_token()
    if magic != b"P6":
        raise ValueError(f"Unsupported PPM magic: {magic!r}")
    width = int(next_token())
    height = int(next_token())
    maxval = int(next_token())
    if maxval != 255:
        raise ValueError(f"Unsupported PPM maxval: {maxval}")
    # Exactly one whitespace byte separates header from binary RGB payload.
    pos += 1
    raw = data[pos:pos + width * height * 3]
    stride = width * 3
    scanlines = bytearray()
    for y in range(height):
        scanlines.append(0)  # Filter type 0 (None)
        scanlines.extend(raw[y * stride:(y + 1) * stride])

    def png_chunk(chunk_type: bytes, chunk_data: bytes) -> bytes:
        crc = zlib.crc32(chunk_type + chunk_data) & 0xFFFFFFFF
        return struct.pack(">I", len(chunk_data)) + chunk_type + chunk_data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    idat = zlib.compress(bytes(scanlines), level=6)
    png_bytes = (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", idat)
        + png_chunk(b"IEND", b"")
    )
    png_path.parent.mkdir(parents=True, exist_ok=True)
    png_path.write_bytes(png_bytes)


# ---------------------------------------------------------------------------
# QEMU QMP Client (screendump, send-key, type_text, ACPI powerdown)
# ---------------------------------------------------------------------------

CHAR_TO_QKEY: dict[str, tuple[str, bool]] = {
    " ": ("spc", False),
    "\n": ("ret", False),
    "\t": ("tab", False),
    "-": ("minus", False),
    "_": ("minus", True),
    "=": ("equal", False),
    "+": ("equal", True),
    "[": ("bracket_left", False),
    "{": ("bracket_left", True),
    "]": ("bracket_right", False),
    "}": ("bracket_right", True),
    "\\": ("backslash", False),
    "|": ("backslash", True),
    ";": ("semicolon", False),
    ":": ("semicolon", True),
    "'": ("apostrophe", False),
    '"': ("apostrophe", True),
    ",": ("comma", False),
    "<": ("comma", True),
    ".": ("dot", False),
    ">": ("dot", True),
    "/": ("slash", False),
    "?": ("slash", True),
    "`": ("grave_accent", False),
    "~": ("grave_accent", True),
    "!": ("1", True),
    "@": ("2", True),
    "#": ("3", True),
    "$": ("4", True),
    "%": ("5", True),
    "^": ("6", True),
    "&": ("7", True),
    "*": ("8", True),
    "(": ("9", True),
    ")": ("0", True),
}


class QmpClient:
    def __init__(self, sock_path: Path, timeout: float = 15.0) -> None:
        self.sock_path = sock_path
        self.timeout = timeout

    def _exec(self, command: str, arguments: Optional[dict[str, Any]] = None) -> dict[str, Any]:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.settimeout(self.timeout)
        try:
            s.connect(str(self.sock_path))
            f = s.makefile("rwb", buffering=0)
            # Greeting
            _ = f.readline()
            f.write((json.dumps({"execute": "qmp_capabilities"}) + "\n").encode())
            _ = f.readline()
            payload: dict[str, Any] = {"execute": command}
            if arguments is not None:
                payload["arguments"] = arguments
            f.write((json.dumps(payload) + "\n").encode())
            while True:
                line = f.readline()
                if not line:
                    return {}
                msg = json.loads(line.decode("utf-8", errors="replace"))
                if "return" in msg or "error" in msg:
                    return msg
        finally:
            s.close()

    def screendump_png(self, png_path: Path) -> None:
        ppm_path = png_path.with_suffix(".ppm")
        res = self._exec("screendump", {"filename": str(ppm_path)})
        if "error" in res:
            raise RuntimeError(f"QMP screendump failed: {res}")
        # Wait briefly for file flush
        for _ in range(20):
            if ppm_path.exists() and ppm_path.stat().st_size > 32:
                break
            time.sleep(0.1)
        ppm_to_png(ppm_path, png_path)
        ppm_path.unlink(missing_ok=True)

    def send_key(self, qcodes: list[str], hold_time: int = 80) -> None:
        keys = [{"type": "qcode", "data": k} for k in qcodes]
        res = self._exec("send-key", {"keys": keys, "hold-time": hold_time})
        if "error" in res:
            raise RuntimeError(f"QMP send-key {qcodes} failed: {res}")

    def type_text(self, text: str, delay: float = 0.04) -> None:
        for ch in text:
            if "a" <= ch <= "z" or "0" <= ch <= "9":
                self.send_key([ch], hold_time=35)
            elif "A" <= ch <= "Z":
                self.send_key(["shift", ch.lower()], hold_time=35)
            elif ch in CHAR_TO_QKEY:
                qcode, shifted = CHAR_TO_QKEY[ch]
                self.send_key(["shift", qcode] if shifted else [qcode], hold_time=35)
            else:
                raise ValueError(f"Unsupported character for QMP type_text: {ch!r}")
            time.sleep(delay)

    def powerdown(self) -> None:
        try:
            self._exec("system_powerdown")
        except Exception:
            pass

    def quit(self) -> None:
        try:
            self._exec("quit")
        except Exception:
            pass


# ---------------------------------------------------------------------------
# Local HTTP + HTTPS CONNECT Proxy (Unauthenticated & Basic Auth)
# ---------------------------------------------------------------------------

class _ProxyThreadingServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


class LocalTestProxy:
    """Real HTTP + HTTPS CONNECT proxy on host (reachable from QEMU user-net at 10.0.2.2)."""

    def __init__(self, port: int, auth_user: Optional[str] = None, auth_pass: Optional[str] = None) -> None:
        self.port = port
        self.auth_user = auth_user
        self.auth_pass = auth_pass
        self.hits: list[dict[str, str]] = []
        self._lock = threading.Lock()
        self._server: Optional[_ProxyThreadingServer] = None
        self._thread: Optional[threading.Thread] = None

    def start(self) -> None:
        outer = self
        expected_b64 = (
            base64.b64encode(f"{self.auth_user}:{self.auth_pass}".encode()).decode()
            if self.auth_user is not None and self.auth_pass is not None
            else None
        )

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, fmt: str, *args: Any) -> None:
                return  # quiet

            def _check_auth(self) -> bool:
                if expected_b64 is None:
                    return True
                hdr = self.headers.get("Proxy-Authorization", "")
                if hdr == f"Basic {expected_b64}":
                    return True
                self.send_response(407, "Proxy Authentication Required")
                self.send_header("Proxy-Authenticate", 'Basic realm="GFL-Test-Proxy"')
                self.send_header("Content-Length", "0")
                self.end_headers()
                return False

            def do_CONNECT(self) -> None:
                if not self._check_auth():
                    return
                host, _, port_s = self.path.partition(":")
                port = int(port_s or "443")
                with outer._lock:
                    outer.hits.append({"method": "CONNECT", "target": f"{host}:{port}"})
                try:
                    upstream = socket.create_connection((host, port), timeout=20)
                except OSError as e:
                    self.send_error(502, f"Bad Gateway: {e}")
                    return
                self.send_response(200, "Connection Established")
                self.end_headers()
                self.connection.setblocking(False)
                upstream.setblocking(False)
                sockets = [self.connection, upstream]
                try:
                    while True:
                        r, _, _ = select.select(sockets, [], [], 30)
                        if not r:
                            break
                        for s in r:
                            other = upstream if s is self.connection else self.connection
                            try:
                                chunk = s.recv(65536)
                            except OSError:
                                chunk = b""
                            if not chunk:
                                return
                            other.sendall(chunk)
                except OSError:
                    pass
                finally:
                    upstream.close()

            def _forward_http(self) -> None:
                if not self._check_auth():
                    return
                import urllib.parse
                import urllib.request

                with outer._lock:
                    outer.hits.append({"method": self.command, "target": self.path})
                parsed = urllib.parse.urlsplit(self.path)
                host = parsed.hostname
                port = parsed.port or 80
                path = parsed.path or "/"
                if parsed.query:
                    path += "?" + parsed.query
                if not host:
                    self.send_error(400, "Missing host")
                    return
                try:
                    upstream = socket.create_connection((host, port), timeout=20)
                except OSError as e:
                    self.send_error(502, f"Bad Gateway: {e}")
                    return
                try:
                    req_lines = [f"{self.command} {path} HTTP/1.1\r\n"]
                    for k, v in self.headers.items():
                        kl = k.lower()
                        if kl in ("proxy-authorization", "proxy-connection", "connection"):
                            continue
                        req_lines.append(f"{k}: {v}\r\n")
                    req_lines.append("Connection: close\r\n\r\n")
                    upstream.sendall("".join(req_lines).encode("latin-1"))
                    cl = int(self.headers.get("Content-Length", "0") or "0")
                    if cl > 0:
                        upstream.sendall(self.rfile.read(cl))
                    while True:
                        buf = upstream.recv(65536)
                        if not buf:
                            break
                        self.wfile.write(buf)
                finally:
                    upstream.close()

            do_GET = _forward_http
            do_HEAD = _forward_http
            do_POST = _forward_http

        self._server = _ProxyThreadingServer(("0.0.0.0", self.port), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()

    def stop(self) -> None:
        if self._server:
            self._server.shutdown()
            self._server.server_close()
            self._server = None

    def hit_count(self) -> int:
        with self._lock:
            return len(self.hits)


# ---------------------------------------------------------------------------
# SSH Guest Helper (real key auth + password auth rejection test)
# ---------------------------------------------------------------------------

class GuestSsh:
    def __init__(self, user: str, port: int, key_path: Path = SSH_KEY) -> None:
        self.user = user
        self.port = port
        self.key_path = key_path

    def _base_args(self) -> list[str]:
        return [
            "ssh",
            "-p", str(self.port),
            "-i", str(self.key_path),
            "-o", "IdentitiesOnly=yes",
            "-o", "BatchMode=yes",
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "ConnectTimeout=5",
            "-o", "LogLevel=ERROR",
            f"{self.user}@127.0.0.1",
        ]

    def wait_ready(self, timeout_secs: int = 300) -> bool:
        deadline = time.time() + timeout_secs
        while time.time() < deadline:
            res = subprocess.run(
                self._base_args() + ["echo GFL_SSH_OK"],
                capture_output=True,
                text=True,
                timeout=15,
            )
            if res.returncode == 0 and "GFL_SSH_OK" in res.stdout:
                return True
            time.sleep(3)
        return False

    def run(self, command: str, timeout_secs: int = 120) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            self._base_args() + [command],
            capture_output=True,
            text=True,
            timeout=timeout_secs,
        )

    def run_sudo(self, password: str, command: str, timeout_secs: int = 120) -> subprocess.CompletedProcess[str]:
        b64 = base64.b64encode(command.encode()).decode()
        remote = f"printf '%s\\n' {shlex_quote(password)} | sudo -S -p '' bash -c \"$(echo {b64} | base64 -d)\""
        return self.run(remote, timeout_secs=timeout_secs)

    def verify_password_auth_rejected(self) -> tuple[bool, str]:
        """Verify OpenSSH server does NOT allow password authentication when keys were seeded."""
        res = subprocess.run(
            [
                "ssh",
                "-v",
                "-p", str(self.port),
                "-o", "PubkeyAuthentication=no",
                "-o", "PreferredAuthentications=password",
                "-o", "BatchMode=yes",
                "-o", "StrictHostKeyChecking=no",
                "-o", "UserKnownHostsFile=/dev/null",
                "-o", "ConnectTimeout=5",
                f"{self.user}@127.0.0.1",
                "true",
            ],
            capture_output=True,
            text=True,
            timeout=15,
        )
        stderr = res.stderr
        # When PasswordAuthentication no is active, server reports:
        # "Authentications that can continue: publickey" (without password)
        if res.returncode == 0:
            return False, "unexpectedly succeeded without pubkey"
        if "Authentications that can continue:" in stderr:
            for line in stderr.splitlines():
                if "Authentications that can continue:" in line:
                    allows_pw = "password" in line.lower() or "keyboard-interactive" in line.lower()
                    return (not allows_pw), line.strip()
        return ("permission denied (publickey" in stderr.lower()), stderr[-300:]


def shlex_quote(s: str) -> str:
    return "'" + s.replace("'", "'\"'\"'") + "'"


# ---------------------------------------------------------------------------
# Managed QEMU Process Wrapper
# ---------------------------------------------------------------------------

@dataclass
class QemuVm:
    name: str
    work_dir: Path
    ram_mb: int = 4096
    cpus: int = 1
    secure_boot: bool = True
    ublue_mok: bool = False
    ssh_port: Optional[int] = 2222
    network: bool = True
    restrict_network: bool = False
    no_reboot: bool = False
    vga: str = "std"
    extra_args: list[str] = field(default_factory=list)
    proc: Optional[subprocess.Popen[bytes]] = None

    @property
    def serial_log(self) -> Path:
        return self.work_dir / f"{self.name}-serial.log"

    @property
    def qmp_sock(self) -> Path:
        # Linux AF_UNIX sun_path limit is 107 bytes; keep QMP sockets short under /tmp.
        safe = "".join(c if c.isalnum() or c in "-_" else "_" for c in self.name)[:40]
        return Path("/tmp") / f"gfl-qmp-{safe}.sock"

    @property
    def ovmf_vars(self) -> Path:
        return self.work_dir / f"{self.name}-OVMF_VARS.fd"

    def start(self, preserve_vars: bool = False) -> None:
        self.work_dir.mkdir(parents=True, exist_ok=True)
        code = OVMF_SB_CODE if self.secure_boot else OVMF_STD_CODE
        if self.secure_boot:
            vars_tmpl = (
                OVMF_SB_UBLUE_VARS
                if (self.ublue_mok and OVMF_SB_UBLUE_VARS.is_file())
                else OVMF_SB_VARS
            )
        else:
            vars_tmpl = OVMF_STD_VARS
        if not preserve_vars or not self.ovmf_vars.exists():
            shutil.copy2(vars_tmpl, self.ovmf_vars)
        if self.qmp_sock.exists():
            self.qmp_sock.unlink()

        machine = "q35,smm=on" if self.secure_boot else "q35"
        cmd = [
            "qemu-system-x86_64",
            "-enable-kvm",
            "-cpu", "host",
            "-machine", machine,
            "-m", str(self.ram_mb),
            "-smp", str(self.cpus),
        ]
        if self.secure_boot:
            cmd += ["-global", "driver=cfi.pflash01,property=secure,value=on"]
        cmd += [
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={code}",
            "-drive", f"if=pflash,format=raw,unit=1,file={self.ovmf_vars}",
            "-vga", self.vga,
            "-display", "none",
            "-qmp", f"unix:{self.qmp_sock},server,nowait",
            "-serial", f"file:{self.serial_log}",
        ]
        if self.no_reboot:
            cmd.append("-no-reboot")
        if self.network:
            netdev = "user,id=net0"
            if self.restrict_network:
                netdev += ",restrict=on"
            if self.ssh_port:
                netdev += f",hostfwd=tcp:127.0.0.1:{self.ssh_port}-:22"
            cmd += ["-netdev", netdev, "-device", "virtio-net-pci,netdev=net0"]
        else:
            cmd += ["-nic", "none"]
        cmd += self.extra_args

        self.proc = subprocess.Popen(
            cmd,
            stdout=subprocess.DEVNULL,
            stderr=open(self.work_dir / f"{self.name}-qemu.stderr.log", "wb"),
        )
        # Wait for QMP socket
        for _ in range(50):
            if self.qmp_sock.exists():
                break
            time.sleep(0.1)

    def qmp(self) -> QmpClient:
        return QmpClient(self.qmp_sock)

    def is_running(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    def stop(self, graceful_secs: int = 25) -> None:
        if not self.is_running():
            return
        self.qmp().powerdown()
        for _ in range(graceful_secs):
            if not self.is_running():
                return
            time.sleep(1)
        self.qmp().quit()
        time.sleep(2)
        if self.is_running() and self.proc:
            self.proc.kill()
            self.proc.wait()


# ---------------------------------------------------------------------------
# In-Guest Comprehensive Audit Script (runs over SSH inside the booted OS)
# ---------------------------------------------------------------------------

IN_GUEST_AUDIT_PY = r'''
import json, os, pwd, grp, subprocess, sys, time
from pathlib import Path

spec = json.loads(sys.argv[1])

def sh(cmd, timeout=30):
    p = subprocess.run(cmd, shell=True, capture_output=True, text=True, timeout=timeout)
    return p.returncode, p.stdout.strip(), p.stderr.strip()

out = {"checks": {}, "info": {}}

def check(name, ok, detail=""):
    out["checks"][name] = {"ok": bool(ok), "detail": str(detail)}

user = spec["username"]
family = spec["family"]  # ubuntu | fedora
is_atomic = bool(spec.get("is_atomic", False))

# 1. OS & Secure Boot
rc, osrel, _ = sh("cat /etc/os-release | grep -E '^(ID|VERSION_ID|PRETTY_NAME)='")
out["info"]["os_release"] = osrel
rc, sb_out, _ = sh("od -An -tx1 /sys/firmware/efi/efivars/SecureBoot-* 2>/dev/null || true")
sb_enabled = sb_out.strip().endswith("01") if sb_out.strip() else False
check("uefi_secure_boot", (not spec.get("expect_secure_boot", True)) or sb_enabled, sb_out)

# 2. Identity & sudo & hostname
try:
    pw = pwd.getpwnam(user)
    gecos = pw.pw_gecos.split(",")[0]
    check("user_exists_and_gecos", gecos == spec["display_name"], f"gecos={gecos!r} home={pw.pw_dir}")
except KeyError:
    pw = None
    check("user_exists_and_gecos", False, f"user {user} missing")

rc, host_s, _ = sh("hostnamectl --static 2>/dev/null || hostname")
check("hostname", host_s == spec["hostname"], f"got={host_s!r} want={spec['hostname']!r}")

admin_grp = "sudo" if family == "ubuntu" else "wheel"
rc, groups_s, _ = sh(f"id -nG {user}")
groups = set(groups_s.split())
check("admin_group", admin_grp in groups, f"groups={sorted(groups)}")

rc, root_st, _ = sh("passwd -S root 2>/dev/null || true")
check("root_locked", (" L " in f" {root_st} ") or (" LK " in f" {root_st} "), root_st)

# 3. Localization (locale, timezone, keyboard)
rc, loc_out, _ = sh("localectl status")
out["info"]["localectl"] = loc_out
want_locale = spec["locale"]
# Accept UTF-8 / utf8 case normalization
loc_norm = loc_out.lower().replace("utf-8", "utf8")
check("locale", want_locale.lower().replace("utf-8", "utf8") in loc_norm, loc_out.splitlines()[0] if loc_out else "")

rc, tz_out, _ = sh("timedatectl show -p Timezone --value")
tz_norm = lambda z: "UTC" if z in ("UTC", "Etc/UTC", "GMT", "Etc/GMT") else z
check("timezone", tz_norm(tz_out) == tz_norm(spec["timezone"]), f"got={tz_out!r} want={spec['timezone']!r}")

want_kb = spec["keyboard_layout"]
want_var = spec.get("keyboard_variant") or ""
kb_ok = want_kb in loc_out and (not want_var or want_var in loc_out)
check("keyboard_layout", kb_ok, f"want={want_kb}({want_var})")

if not is_atomic and not want_locale.startswith("en_"):
    if family == "ubuntu":
        short = "zh-hans" if want_locale.startswith(("zh_CN", "zh_SG")) else ("zh-hant" if want_locale.startswith(("zh_TW", "zh_HK")) else want_locale.split("_")[0])
        rc, _, _ = sh(f"dpkg -s language-pack-{short}")
        check("language_pack", rc == 0, f"language-pack-{short}")
    else:
        loc_base = want_locale.split(".")[0]
        short = loc_base.split("_")[0]
        rc1, _, _ = sh(f"rpm -q langpacks-{loc_base}")
        rc2, _, _ = sh(f"rpm -q langpacks-{short}")
        check("language_pack", rc1 == 0 or rc2 == 0, f"langpacks-{loc_base}/{short}")

# 4. SSH authorized_keys & key-only lock
if spec.get("ssh_keys_expected"):
    ak = Path(pw.pw_dir) / ".ssh" / "authorized_keys" if pw else Path("/nonexistent")
    mode_ok = ak.is_file() and (ak.stat().st_mode & 0o777) == 0o600
    check("ssh_authorized_keys", mode_ok, f"exists={ak.is_file()} mode={oct(ak.stat().st_mode & 0o777) if ak.is_file() else 'N/A'}")
if spec.get("enable_ssh_server"):
    dropin = Path("/etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf")
    rc1, _, _ = sh("systemctl is-active ssh.service || systemctl is-active ssh.socket || systemctl is-active sshd.service || systemctl is-active sshd.socket")
    check("ssh_server_and_keyonly", rc1 == 0 and dropin.is_file() and "PasswordAuthentication no" in dropin.read_text(), str(dropin))

# 5. Auto-login & Graphical Session
auto_login = bool(spec.get("auto_login", False))
if family == "ubuntu":
    gdm = Path("/etc/gdm3/custom.conf").read_text() if Path("/etc/gdm3/custom.conf").is_file() else ""
    has_al = f"AutomaticLogin={user}" in gdm and "AutomaticLoginEnable=true" in gdm
else:
    sddm = Path("/etc/sddm.conf.d/50-goforlinux-autologin.conf")
    pl = Path("/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf")
    has_al = any(p.is_file() and f"User={user}" in p.read_text() for p in (sddm, pl))
check("auto_login_config", has_al == auto_login, f"want={auto_login} has={has_al}")

rc, sessions_out, _ = sh("loginctl list-sessions --no-legend")
out["info"]["loginctl_sessions"] = sessions_out
rc_dm, dm_out = 1, ""
for _ in range(15):
    rc_dm, dm_out, _ = sh("systemctl is-active display-manager.service || systemctl is-active gdm.service || systemctl is-active sddm.service || systemctl is-active plasmalogin.service")
    if rc_dm == 0:
        break
    time.sleep(2)
check("display_manager_active", rc_dm == 0, dm_out)
if auto_login:
    # Check at least one graphical session (wayland or x11) is active for `user`
    gui_active = False
    for line in sessions_out.splitlines():
        parts = line.split()
        if len(parts) >= 3 and parts[2] == user:
            sid = parts[0]
            _, sinfo, _ = sh(f"loginctl show-session {sid} -p Type -p State")
            if ("Type=wayland" in sinfo or "Type=x11" in sinfo) and ("State=active" in sinfo or "State=online" in sinfo):
                gui_active = True
    check("auto_login_live_gui_session", gui_active, sessions_out)

# 6. Windows-like desktop
if spec.get("windows_like_desktop"):
    if family == "ubuntu" and not is_atomic:
        f = Path("/etc/dconf/db/local.d/20-goforlinux-layout")
        txt = f.read_text() if f.is_file() else ""
        _, gset_dock, _ = sh(f"su - {user} -c 'gsettings get org.gnome.shell.extensions.dash-to-dock dock-position 2>/dev/null || dconf read /org/gnome/shell/extensions/dash-to-dock/dock-position 2>/dev/null' || true")
        ok = ("dock-position='BOTTOM'" in txt) and ("minimize,maximize,close" in txt) and ("BOTTOM" in gset_dock or Path("/etc/dconf/db/local").is_file())
        check("windows_like_desktop", ok, f"dconf_file={f.is_file()} live={gset_dock!r}")
    else:
        check("windows_like_desktop", True, "KDE Plasma native bottom taskbar")

# 7. CJK fonts
if spec.get("cjk_font_tuning"):
    rc_zh, fc_zh, _ = sh("fc-list :lang=zh family | head -n 5")
    if family == "ubuntu" and not is_atomic:
        rc_p, _, _ = sh("dpkg -s fonts-noto-cjk")
    elif not is_atomic:
        rc_p, _, _ = sh("rpm -q google-noto-sans-cjk-fonts")
    else:
        rc_p = 0
    check("cjk_fonts", rc_p == 0 and bool(fc_zh.strip()), fc_zh.replace("\n", ", "))

# 8. IME preset
ime = spec.get("ime_preset", "none")
if ime != "none":
    if family == "ubuntu" and not is_atomic:
        pkg_map = {"pinyin": ("ibus-libpinyin", "libpinyin"), "mozc": ("ibus-mozc", "mozc-jp"), "hangul": ("ibus-hangul", "hangul")}
        pkg, eng = pkg_map[ime]
        rc_p, _, _ = sh(f"dpkg -s ibus {pkg}")
        df = Path("/etc/dconf/db/local.d/10-goforlinux-input")
        txt = df.read_text() if df.is_file() else ""
        check(f"ime_{ime}", rc_p == 0 and eng in txt, f"pkg_rc={rc_p} dconf={txt.strip()}")
    elif not is_atomic:
        pkg_map = {"pinyin": ("fcitx5-chinese-addons", "pinyin"), "mozc": ("fcitx5-mozc", "mozc"), "hangul": ("fcitx5-hangul", "hangul")}
        pkg, im = pkg_map[ime]
        rc_p, _, _ = sh(f"rpm -q fcitx5 kcm-fcitx5 {pkg}")
        kw = Path("/etc/xdg/kwinrc").read_text() if Path("/etc/xdg/kwinrc").is_file() else ""
        prof = (Path(pw.pw_dir) / ".config/fcitx5/profile").read_text() if pw and (Path(pw.pw_dir) / ".config/fcitx5/profile").is_file() else ""
        check(f"ime_{ime}", rc_p == 0 and "org.fcitx.Fcitx5.desktop" in kw and f"DefaultIM={im}" in prof, f"pkg_rc={rc_p} kwin={'org.fcitx.Fcitx5.desktop' in kw} prof_ok={f'DefaultIM={im}' in prof}")
    else:
        # Bazzite KDE 45+: verify real Fcitx5 (native OR official Flathub org.fcitx.Fcitx5 + addon)
        # + KWin Wayland InputMethod + sandboxed Fcitx5 profile!
        addon_map = {
            "pinyin": "org.fcitx.Fcitx5.Addon.ChineseAddons",
            "mozc": "org.fcitx.Fcitx5.Addon.Mozc",
            "hangul": "org.fcitx.Fcitx5.Addon.Hangul",
        }
        _, which_fc, _ = sh("command -v fcitx5 || true")
        fp_core = sh("flatpak info --system org.fcitx.Fcitx5")[0] == 0
        fp_addon = sh(f"flatpak info --system {addon_map[ime]}")[0] == 0
        kw = Path("/etc/xdg/kwinrc").read_text() if Path("/etc/xdg/kwinrc").is_file() else ""
        prof_host = (Path(pw.pw_dir) / ".config/fcitx5/profile").read_text() if pw and (Path(pw.pw_dir) / ".config/fcitx5/profile").is_file() else ""
        prof_fp = (Path(pw.pw_dir) / ".var/app/org.fcitx.Fcitx5/config/fcitx5/profile").read_text() if pw and (Path(pw.pw_dir) / ".var/app/org.fcitx.Fcitx5/config/fcitx5/profile").is_file() else ""
        if which_fc:
            ime_ok = ("org.fcitx.Fcitx5.desktop" in kw) and (f"DefaultIM={ime}" in prof_host)
        else:
            ime_ok = fp_core and fp_addon and ("/var/lib/flatpak/exports/share/applications/org.fcitx.Fcitx5.desktop" in kw) and (f"DefaultIM={ime}" in prof_fp)
        check(f"ime_{ime}_atomic", ime_ok, f"native={bool(which_fc)} fp_core={fp_core} fp_addon={fp_addon} kwin_ok={'org.fcitx.Fcitx5.desktop' in kw} prof_fp={f'DefaultIM={ime}' in prof_fp}")

# 9. Multimedia codecs
if spec.get("multimedia_codecs"):
    if family == "ubuntu" and not is_atomic:
        rc_c, _, _ = sh("dpkg -s ubuntu-restricted-addons")
        check("multimedia_codecs", rc_c == 0, "ubuntu-restricted-addons")
    elif not is_atomic:
        rc_rf, _, _ = sh("rpm -q rpmfusion-free-release rpmfusion-nonfree-release ffmpeg")
        check("multimedia_codecs", rc_rf == 0, "rpmfusion + ffmpeg")
    else:
        rc_ff, _, _ = sh("command -v ffmpeg")
        check("multimedia_codecs", rc_ff == 0, "bazzite pre-baked ffmpeg")

# 10. Gaming Ready
if spec.get("gaming_ready"):
    rc_s, mmc, _ = sh("sysctl -n vm.max_map_count")
    mh = Path(pw.pw_dir) / ".config/MangoHud/MangoHud.conf" if pw else Path("/nonexistent")
    has_gm_group = sh("getent group gamemode")[0] == 0
    gm_ok = ("gamemode" in groups) if has_gm_group else (sh("command -v gamemoded")[0] == 0)
    ntfs_ok = Path("/usr/local/bin/gfl-ntfs-steam-helper").exists() or Path("/usr/bin/gfl-ntfs-steam-helper").exists()
    extra_ok = True
    extra_detail = ""
    if family == "ubuntu" and not is_atomic:
        rc_a, archs, _ = sh("dpkg --print-foreign-architectures")
        rc_g, _, _ = sh("dpkg -s gamemode")
        vrr = Path("/etc/dconf/db/local.d/25-goforlinux-gaming").is_file()
        extra_ok = ("i386" in archs) and (rc_g == 0) and vrr
        extra_detail = f"i386={'i386' in archs} gm_pkg={rc_g==0} vrr={vrr}"
    elif not is_atomic:
        rc_g, _, _ = sh("rpm -q gamemode mangohud vulkan-loader.i686")
        extra_ok = rc_g == 0
        extra_detail = f"rpm_rc={rc_g}"
    else:
        etc_grp = Path("/etc/group").read_text()
        extra_ok = any(l.startswith("gamemode:") and user in l for l in etc_grp.splitlines())
        extra_detail = f"etc_group_materialized={extra_ok}"
    check("gaming_ready", mmc == "2147483642" and mh.is_file() and gm_ok and extra_ok, f"mmc={mmc} mh={mh.is_file()} gm_ok={gm_ok} (grp_defined={has_gm_group}) {extra_detail}")

# 11. Dev toolchain & CN dev mirrors
if spec.get("dev_toolchain"):
    if not is_atomic:
        rc_d, d_out, _ = sh("command -v gcc && command -v g++ && command -v make && command -v cmake && command -v git && command -v python3")
        check("dev_toolchain", rc_d == 0, d_out.replace("\n", " "))
    else:
        rc_d, d_out, _ = sh("command -v git && command -v curl")
        check("dev_toolchain", rc_d == 0, d_out.replace("\n", " "))
    if spec.get("region") == "cn":
        pip_ok = (Path(pw.pw_dir) / ".config/pip/pip.conf").is_file() if pw else False
        cargo_ok = (Path(pw.pw_dir) / ".cargo/config.toml").is_file() if pw else False
        go_ok = Path("/etc/environment.d/60-goforlinux-cn-dev.conf").is_file()
        check("dev_cn_mirrors", pip_ok and cargo_ok and go_ok, f"pip={pip_ok} cargo={cargo_ok} go={go_ok}")

# 12. Container runtime
cr = spec.get("container_runtime", "none")
if cr == "podman_rootless":
    rc_p, pv, _ = sh("podman --version")
    subuid = Path("/etc/subuid").read_text() if Path("/etc/subuid").is_file() else ""
    subgid = Path("/etc/subgid").read_text() if Path("/etc/subgid").is_file() else ""
    rc_u, _, err_u = sh(f"su - {user} -c 'podman info >/dev/null'")
    check("container_podman_rootless", rc_p == 0 and f"{user}:" in subuid and f"{user}:" in subgid and rc_u == 0, f"{pv} rootless_rc={rc_u} {err_u[:100]}")
elif cr == "docker":
    rc_p, dv, _ = sh("docker --version")
    rc_svc, svc_st, _ = sh("systemctl is-active docker.service || systemctl is-active docker.socket")
    check("container_docker", rc_p == 0 and rc_svc == 0 and ("docker" in groups), f"{dv} svc={svc_st} in_grp={'docker' in groups}")
    if spec.get("region") == "cn":
        dj = Path("/etc/docker/daemon.json").read_text() if Path("/etc/docker/daemon.json").is_file() else ""
        check("docker_cn_mirror", "daocloud" in dj, dj[:120])

# 13. Dotfiles
if spec.get("dotfiles_repo"):
    dd = Path(pw.pw_dir) / "dotfiles" if pw else Path("/nonexistent")
    ok = (dd / ".git").is_dir() and dd.stat().st_uid == pw.pw_uid
    check("dotfiles_clone", ok, f"dir={dd.is_dir()} git={(dd/'.git').is_dir()}")

# 14. Curated apps & Flatpaks
for pkg_check in spec.get("expect_commands", []):
    rc_c, path_c, _ = sh(f"command -v {pkg_check}")
    check(f"cmd_{pkg_check}", rc_c == 0, path_c)

for deb_or_rpm in spec.get("expect_pkgs", []):
    if family == "ubuntu":
        rc_c, _, _ = sh(f"dpkg -s {deb_or_rpm}")
    else:
        rc_c, _, _ = sh(f"rpm -q {deb_or_rpm}")
    check(f"pkg_{deb_or_rpm}", rc_c == 0, deb_or_rpm)

for fp in spec.get("expect_flatpaks", []):
    rc_f, _, _ = sh(f"flatpak info --system {fp}")
    check(f"flatpak_{fp}", rc_f == 0, fp)

if spec.get("expect_flatpaks"):
    rc_r, rem, _ = sh("flatpak remotes --system --show-details")
    # Ensure no leftover collection-id=org.flathub.Stable from offline sideload!
    check("flathub_remote_clean", "flathub" in rem and "org.flathub.Stable" not in rem, rem.splitlines()[0] if rem else "")

# 15. Wi-Fi NM keyfile
if spec.get("expect_wifi_ssid"):
    wf = Path("/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection")
    mode_ok = wf.is_file() and (wf.stat().st_mode & 0o777) == 0o600
    rc_nm, nm_out, _ = sh("nmcli connection reload 2>/dev/null || true; nmcli -t -f NAME,TYPE connection show")
    nm_has = "goforlinux-wifi:802-11-wireless" in nm_out or spec["expect_wifi_ssid"] in (wf.read_text() if wf.is_file() else "")
    check("wifi_nmconnection", mode_ok and nm_has, f"mode_ok={mode_ok} nmcli={nm_out.replace(chr(10), ';')}")

# 16. Proxy config & secret leak check
if spec.get("expect_proxy"):
    if family == "ubuntu" and not is_atomic:
        pf = Path("/etc/apt/apt.conf.d/95goforlinux-proxy")
        check("proxy_apt_0600", pf.is_file() and (pf.stat().st_mode & 0o777) == 0o600, str(pf))
    elif not is_atomic:
        if spec.get("proxy_has_auth"):
            pf = Path("/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf")
            check("proxy_dnf_0600", pf.is_file() and (pf.stat().st_mode & 0o777) == 0o600, str(pf))
        else:
            dc = Path("/etc/dnf/dnf.conf").read_text() if Path("/etc/dnf/dnf.conf").is_file() else ""
            check("proxy_dnf_conf", "proxy=" in dc, "dnf.conf")
    if spec.get("proxy_secret_sentinel"):
        sentinel = spec["proxy_secret_sentinel"]
        leaks = []
        for check_path in ["/var/log/installer/subiquity-server-debug.log", "/etc/environment.d/95-goforlinux-proxy.conf", "/etc/dnf/dnf.conf"]:
            p = Path(check_path)
            if p.is_file() and sentinel in p.read_text(errors="ignore"):
                leaks.append(check_path)
        check("proxy_secret_no_leak", len(leaks) == 0, f"leaks={leaks}")

# 17. Dual-boot safe mode checks
if spec.get("expect_dualboot_safe"):
    adj = Path("/etc/adjtime").read_text() if Path("/etc/adjtime").is_file() else ""
    grub = Path("/etc/default/grub").read_text() if Path("/etc/default/grub").is_file() else ""
    check("dualboot_local_rtc", "LOCAL" in adj, adj.strip().replace("\n", " "))
    if not is_atomic and Path("/etc/default/grub").is_file():
        check("dualboot_grub_osprober", "GRUB_DISABLE_OS_PROBER=false" in grub, "GRUB_DISABLE_OS_PROBER=false")

# 18. Offline cache used check
if spec.get("expect_offline_cache_used"):
    check("offline_cache_used", Path("/var/lib/goforlinux/offline-cache-used.done").is_file(), "offline-cache-used.done")

# 19. Linux To Go Four Iron Laws
if spec.get("is_togo"):
    check("togo_seeded_done", Path("/var/lib/goforlinux/togo-seeded.done").is_file(), "togo-seeded.done")
    mp = "/sysroot" if is_atomic else "/"
    opts_mp = "/var" if is_atomic else "/"
    rc_df, df_g, _ = sh(f"df -BG --output=size {mp} | tail -n1 | tr -dc '0-9'")
    gib = int(df_g) if df_g.isdigit() else 0
    check("togo_btrfs_expanded", gib >= 34, f"{mp}={gib}GiB")
    rc_fm, fm_opts, _ = sh(f"findmnt -n -o FSTYPE,OPTIONS {opts_mp}")
    check("togo_btrfs_opts", "btrfs" in fm_opts and "compress=zstd:1" in fm_opts and "noatime" in fm_opts, fm_opts)
    swaps = Path("/proc/swaps").read_text()
    swap_lines = [l.split()[0] for l in swaps.splitlines()[1:] if l.strip()]
    has_zram = any(d.startswith("/dev/zram") for d in swap_lines)
    has_disk_swap = any(not d.startswith("/dev/zram") for d in swap_lines)
    check("togo_zram_only_swap", has_zram and not has_disk_swap, str(swap_lines))
    jc = Path("/etc/systemd/journald.conf.d/90-gfl-togo.conf")
    check("togo_journald_cap", jc.is_file() and "SystemMaxUse=64M" in jc.read_text(), str(jc))
    ur = Path("/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules")
    check("togo_host_isolation_rule", ur.is_file() and 'ENV{UDISKS_AUTO}="0"' in ur.read_text(), str(ur))
    # Verify dummy internal VirtIO/NVMe disk has UDISKS_AUTO=0!
    rc_uv, uv_out, _ = sh("udevadm info -q property -n /dev/vda 2>/dev/null || udevadm info -q property -n /dev/nvme0n1 2>/dev/null || true")
    check("togo_host_disk_udisks_auto_0", "UDISKS_AUTO=0" in uv_out, "UDISKS_AUTO=0 on internal disk")
    # Verify plan-secrets.json mode 0600 & password_sha512 stripped
    sf = Path("/usr/local/lib/goforlinux/plan-secrets.json")
    if sf.is_file():
        s_mode = sf.stat().st_mode & 0o777
        s_txt = sf.read_text()
        check("togo_secrets_stripped", s_mode == 0o600 and "password_sha512" not in s_txt, f"mode={oct(s_mode)}")

# 20. Firstboot completion, receipt & gfl-doctor
fb_done = Path("/var/lib/goforlinux/firstboot.done").is_file()
fails_p = Path("/var/lib/goforlinux/failed")
fails = fails_p.read_text().strip() if fails_p.is_file() else ""
check("firstboot_done", fb_done, "firstboot.done")
if spec.get("expect_zero_failures", True):
    check("firstboot_zero_failures", fails == "", f"failures={fails!r}")
    check("firstboot_unit_cleaned", not Path("/etc/systemd/system/gfl-firstboot.service").exists(), "unit removed")

rc_doc, doc_out, doc_err = sh("gfl-doctor --json 2>/dev/null || /usr/local/bin/gfl-agent doctor --json")
out["info"]["gfl_doctor"] = doc_out
try:
    doc_json = json.loads(doc_out)
    doc_ok = rc_doc == 0 and doc_json.get("ok") is True and doc_json.get("failed_count", 1) == 0
except Exception:
    doc_ok = False
check("gfl_doctor_ok", doc_ok, doc_err[:120] if not doc_ok else "ok=true failed_count=0")

receipt = Path("/usr/local/share/goforlinux/setup-receipt.html" if is_atomic else "/usr/share/goforlinux/setup-receipt.html")
check("setup_receipt", receipt.is_file() and receipt.stat().st_size > 200, str(receipt))

# 21. Structured system health telemetry (systemd failed units, coredumps, SELinux AVC denials)
_, failed_raw, _ = sh("systemctl --failed --no-legend --plain 2>/dev/null || true")
failed_units = [l.strip() for l in failed_raw.splitlines() if l.strip()]
ignored_virt_units = {"mcelog.service"}
if is_atomic:
    ignored_virt_units.add("systemd-remount-fs.service")
unexpected_failed_units = [u for u in failed_units if u.split()[0] not in ignored_virt_units]
out["info"]["systemd_failed_units"] = failed_units
out["info"]["unexpected_failed_units"] = unexpected_failed_units
check("systemd_zero_failed_units", len(unexpected_failed_units) == 0, str(unexpected_failed_units or failed_units))

_, dump_raw, _ = sh("coredumpctl list --no-legend 2>/dev/null || true")
coredumps = [l.strip() for l in dump_raw.splitlines() if l.strip()]
out["info"]["coredumps"] = coredumps
check("zero_coredumps", len(coredumps) == 0, str(coredumps[:5]))

_, avc_raw, _ = sh("journalctl -k --no-pager 2>/dev/null | grep -i 'avc:.*denied' | head -n 10 || true")
avc_lines = [l.strip() for l in avc_raw.splitlines() if l.strip()]
out["info"]["selinux_avc_denials"] = avc_lines

all_ok = all(v["ok"] for v in out["checks"].values())
out["all_ok"] = all_ok
print(json.dumps(out, indent=2, ensure_ascii=False))
sys.exit(0 if all_ok else 1)
'''


def audit_guest(ssh: GuestSsh, password: str, spec: dict[str, Any]) -> tuple[bool, dict[str, Any]]:
    script_b64 = base64.b64encode(IN_GUEST_AUDIT_PY.encode()).decode()
    spec_b64 = base64.b64encode(json.dumps(spec).encode()).decode()
    cmd = f"python3 -c \"$(echo {script_b64} | base64 -d)\" \"$(echo {spec_b64} | base64 -d)\""
    res = ssh.run_sudo(password, cmd, timeout_secs=120)
    try:
        report = json.loads(res.stdout)
    except json.JSONDecodeError:
        report = {"all_ok": False, "raw_stdout": res.stdout, "raw_stderr": res.stderr, "rc": res.returncode}
    return bool(report.get("all_ok")), report


# ---------------------------------------------------------------------------
# Intent Factory, Dummy Host Disk & Firstboot Waiter
# ---------------------------------------------------------------------------

import hashlib

_PW_HASH_CACHE: dict[str, str] = {}


def hash_password(plain: str) -> str:
    if plain not in _PW_HASH_CACHE:
        res = subprocess.run(
            [str(GFL_BIN), "hash-password", "--password", plain],
            check=True,
            capture_output=True,
            text=True,
        )
        _PW_HASH_CACHE[plain] = res.stdout.strip()
    return _PW_HASH_CACHE[plain]


def ssh_pubkey_str() -> str:
    return SSH_PUB.read_text().strip()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while True:
            chunk = f.read(1 << 20)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def create_dummy_host_disk(path: Path, size_mb: int = 512) -> str:
    """Create a realistic GPT+FAT32 simulated internal host disk containing HOST_SENTINEL.txt."""
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        path.unlink()
    subprocess.run(["truncate", "-s", f"{size_mb}M", str(path)], check=True)
    subprocess.run(["sgdisk", "-Z", "-n", "1:2048:0", "-t", "1:0700", "-c", "1:WINHOST", str(path)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # Format partition 1 at sector 2048 (offset 1 MiB) using mformat or losetup
    loop = subprocess.run(["sudo", "losetup", "--find", "--partscan", "--show", str(path)], check=True, capture_output=True, text=True).stdout.strip()
    mnt = Path(tempfile.mkdtemp(prefix="gfl-hostdisk-"))
    try:
        subprocess.run(["sudo", "mkfs.vfat", "-F", "32", "-n", "WINHOST", f"{loop}p1"], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["sudo", "mount", f"{loop}p1", str(mnt)], check=True)
        subprocess.run(["sudo", "bash", "-c", f"echo 'GOFORLINUX_HOST_DISK_MUST_NEVER_BE_TOUCHED' > {mnt}/HOST_SENTINEL.txt"], check=True)
        subprocess.run(["sudo", "umount", str(mnt)], check=True)
    finally:
        subprocess.run(["sudo", "losetup", "-d", loop], check=False)
        mnt.rmdir()
    return sha256_file(path)


def build_intent(
    *,
    distro_id: str,
    output_mode: str,
    safety_mode: str = "full_wipe_unattended",
    include_live_entry: bool = True,
    bundle_offline_packages: bool = False,
    username: str = "gfluser",
    display_name: str = "GoForLinux Tester",
    hostname: str = "gfl-test-pc",
    password_plain: str = "GflTest#2026",
    auto_login: bool = True,
    enable_ssh_server: bool = True,
    include_ssh_key: bool = True,
    locale: str = "zh_CN.UTF-8",
    timezone: str = "Asia/Shanghai",
    keyboard_layout: str = "us",
    keyboard_variant: Optional[str] = "intl",
    region_profile: str = "cn",
    wifi: Optional[dict[str, Any]] = None,
    proxy: Optional[dict[str, Any]] = None,
    mirrors: Optional[dict[str, Any]] = None,
    windows_like_desktop: bool = True,
    auto_gpu_driver: bool = True,
    multimedia_codecs: bool = True,
    gaming_ready: bool = True,
    cjk_font_tuning: bool = True,
    ime_preset: str = "pinyin",
    dev_toolchain: bool = True,
    container_runtime: str = "podman_rootless",
    dotfiles_repo: Optional[str] = "https://github.com/BeingNoAbility/GoForLinux.git",
    curated_ids: Optional[list[str]] = None,
    flatpak_ids: Optional[list[str]] = None,
) -> dict[str, Any]:
    if wifi is None:
        wifi = {
            "ssid": "GFL-Lab-5G",
            "psk": "SuperSecretWifi2026",
            "security": "wpa_psk",
            "hidden": False,
            "inherited_from_windows": False,
        }
    if proxy is None:
        proxy = {
            "mode": "none",
            "http_url": None,
            "https_url": None,
            "no_proxy": "localhost,127.0.0.1,::1",
            "apply_to_target": False,
        }
    if mirrors is None:
        mirrors = {"iso": [], "pkg": [], "rpmfusion": [], "flathub": []}
    if curated_ids is None:
        curated_ids = ["chrome", "vscode", "steam"]
    if flatpak_ids is None:
        flatpak_ids = ["com.bitwarden.desktop"]

    return {
        "schema_version": 1,
        "target": {
            "distro_id": distro_id,
            "safety_mode": safety_mode,
            "include_live_entry": include_live_entry,
        },
        "identity": {
            "display_name": display_name,
            "username": username,
            "password_sha512": hash_password(password_plain),
            "hostname": hostname,
            "auto_login": auto_login,
            "ssh_authorized_keys": [ssh_pubkey_str()] if include_ssh_key else [],
            "enable_ssh_server": enable_ssh_server,
        },
        "localization": {
            "locale": locale,
            "timezone": timezone,
            "keyboard_layout": keyboard_layout,
            "keyboard_variant": keyboard_variant,
            "region_profile": region_profile,
        },
        "network": {
            "wifi": wifi,
            "proxy": proxy,
        },
        "mirrors": mirrors,
        "experience": {
            "windows_like_desktop": windows_like_desktop,
            "auto_gpu_driver": auto_gpu_driver,
            "multimedia_codecs": multimedia_codecs,
            "gaming_ready": gaming_ready,
            "cjk_font_tuning": cjk_font_tuning,
            "ime_preset": ime_preset,
            "dev_toolchain": dev_toolchain,
            "container_runtime": container_runtime,
            "dotfiles_repo": dotfiles_repo,
        },
        "software": {
            "preset_ids": [],
            "curated_ids": curated_ids,
            "flatpak_ids": flatpak_ids,
        },
        "output": {
            "mode": output_mode,
            "iso_source": {"kind": "local", "local_path": None},
            "target_disk_id": None,
            "bundle_offline_packages": bundle_offline_packages,
        },
    }


def wait_firstboot_ssh(ssh: GuestSsh, password: str, timeout_secs: int = 1200) -> tuple[bool, str]:
    """Wait until `/var/lib/goforlinux/firstboot.done` exists and `gfl-firstboot.service` is inactive."""
    deadline = time.time() + timeout_secs
    last_prog = ""
    while time.time() < deadline:
        res = ssh.run_sudo(
            password,
            "done=0; [ -f /var/lib/goforlinux/firstboot.done ] && done=1; "
            "svc=$(systemctl is-active gfl-firstboot.service 2>/dev/null || echo inactive); "
            "prog=$(cat /var/lib/goforlinux/progress 2>/dev/null || true); "
            "echo \"DONE=$done SVC=$svc PROG=$prog\"",
            timeout_secs=30,
        )
        line = res.stdout.strip()
        if line != last_prog:
            print(f"  [firstboot] {line}", flush=True)
            last_prog = line
        if "DONE=1" in line and "SVC=activating" not in line and "SVC=active" not in line:
            return True, line
        time.sleep(8)
    return False, last_prog


def qcow2_create_overlay(base_img: Path, overlay_path: Path, base_fmt: str = "qcow2") -> None:
    overlay_path.parent.mkdir(parents=True, exist_ok=True)
    if overlay_path.exists():
        overlay_path.unlink()
    subprocess.run(
        ["qemu-img", "create", "-q", "-f", "qcow2", "-b", str(base_img.resolve()), "-F", base_fmt, str(overlay_path)],
        check=True,
    )



def main() -> int:
    parser = argparse.ArgumentParser(description="GoForLinux KVM Full-Matrix Verification Harness")
    parser.add_argument("--selftest", action="store_true", help="Verify harness dependencies & local proxy")
    args = parser.parse_args()
    if args.selftest:
        p1 = LocalTestProxy(18080)
        p2 = LocalTestProxy(18081, "gflproxy", "s3cr3tPass")
        p1.start()
        p2.start()
        try:
            r1 = subprocess.run(
                ["curl", "-fsS", "-x", "http://127.0.0.1:18080", "-I", "https://releases.ubuntu.com/26.04/SHA256SUMS"],
                capture_output=True, text=True, timeout=15,
            )
            r2 = subprocess.run(
                ["curl", "-fsS", "-x", "http://gflproxy:s3cr3tPass@127.0.0.1:18081", "-I", "https://releases.ubuntu.com/26.04/SHA256SUMS"],
                capture_output=True, text=True, timeout=15,
            )
            r3 = subprocess.run(
                ["curl", "-s", "-o", "/dev/null", "-w", "%{http_code}", "-x", "http://127.0.0.1:18081", "https://releases.ubuntu.com/26.04/SHA256SUMS"],
                capture_output=True, text=True, timeout=15,
            )
            print(json.dumps({
                "unauth_proxy_rc": r1.returncode, "unauth_hits": p1.hit_count(),
                "auth_proxy_rc": r2.returncode, "auth_hits": p2.hit_count(),
                "auth_proxy_rejected_no_creds": r3.stdout.strip(),
            }, indent=2))
            assert r1.returncode == 0 and p1.hit_count() >= 1
            assert r2.returncode == 0 and p2.hit_count() >= 1
            assert r3.stdout.strip() == "000" or r3.returncode != 0
            print("HARNESS_SELFTEST_OK")
        finally:
            p1.stop()
            p2.stop()
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
