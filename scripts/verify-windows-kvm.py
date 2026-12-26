#!/usr/bin/env python3
"""
GoForLinux Offline Windows 10 22H2 KVM Verification Harness (W1-W7).

Hard invariants:
  1. STRICTLY OFFLINE VM: Every Windows QEMU launch passes
     `-netdev user,id=net0,restrict=on,hostfwd=tcp:127.0.0.1:<port>-:22`.
     Windows has ZERO external internet connectivity; host<->VM transfer runs
     strictly over localhost SSH + SSH reverse tunnel (`-R 127.0.0.1:18080:...`).
  2. ZERO WINDOWS UPDATES: `autounattend.xml` (specialize) and `setup-gfl-vm.ps1`
     permanently disable `wuauserv`, `UsoSvc`, `WaaSMedicSvc`, `DoSvc`, `BITS`,
     Windows Update policies (`NoAutoUpdate=1`), and update scheduled tasks.
  3. REAL TARGET ARTIFACTS: Dynamically parses `sources/install.wim` inside the
     provided Windows ISO to locate `EDITIONID == Professional` (no hardcoded
     WIM index), uses real OVMF UEFI + TPM 2.0 (`swtpm`), and keeps default UAC
     enabled (`EnableLUA=1`) so Medium-IL vs Elevated behavior is authentic.
  4. LIGHTWEIGHT HOST FOOTPRINT: Defaults to 2 vCPU / 2048 MiB RAM (2C2G) so
     hosts with limited RAM avoid swap thrashing while still testing real
     Windows 10 22H2 desktop, Win32 APIs, and dual-VM OVMF Secure Boot handoff.

Subcommands:
  provision --iso <win10.iso> [--force]
      Unattended Windows 10 Pro installation into ~/.cache/goforlinux-e2e/win10/
      with offline Win32-OpenSSH and zero Windows Updates, sealed as a clean
      read-only backing image (`win10-base.qcow2`).

  test --suite all|w1,w2,w3,w4,w5,w6,w7 [--installer <nsis.exe>] [--desktop-exe <exe>]
       [--webview2-installer <exe>] [--out-dir <dir>] [--json-out <file>]
      Boots an ephemeral qcow2 overlay backed by `win10-base.qcow2` with virtual
      USB devices and runs the requested W1-W7 matrix, including dual-VM OVMF
      Secure Boot verification of Windows-flashed Fedora USB (W5) and Bazzite
      To-Go SSD (W6).

Pure Python 3 stdlib (zero external pip dependencies, zero sudo required).
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import http.server
import importlib.util
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET
import zlib
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
CACHE_ROOT = Path.home() / ".cache" / "goforlinux-e2e"
WIN_TOOLS_ROOT = CACHE_ROOT / "win-tools"
WIN_ROOT = CACHE_ROOT / "win10"
UNATTEND_TMPL = REPO_ROOT / "scripts" / "windows-unattend" / "autounattend.xml.tmpl"
OVMF_CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.fd")
OVMF_VARS = Path("/usr/share/OVMF/OVMF_VARS_4M.fd")
OVMF_SB_CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.ms.fd")
OVMF_SB_VARS = Path("/usr/share/OVMF/OVMF_VARS_4M.ms.fd")
DEFAULT_ADMIN_PW = "GflWinTest2026!"
DEFAULT_COMPUTER_NAME = "GFL-WIN10-TEST"
TUNNEL_REMOTE_PORT = 18080


def log(msg: str) -> None:
    ts = time.strftime("%H:%M:%S")
    print(f"[{ts}] {msg}", flush=True)


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def ppm_to_png(ppm_path: Path, png_path: Path) -> None:
    """Pure-Python P6 PPM -> RGB PNG converter (zero Pillow dependency)."""
    data = ppm_path.read_bytes()
    idx = 0
    tokens: list[bytes] = []
    n = len(data)
    while len(tokens) < 4 and idx < n:
        while idx < n and data[idx] in b" \t\r\n":
            idx += 1
        if idx < n and data[idx] == ord("#"):
            while idx < n and data[idx] != ord("\n"):
                idx += 1
            continue
        start = idx
        while idx < n and data[idx] not in b" \t\r\n":
            idx += 1
        tokens.append(data[start:idx])
    if len(tokens) < 4 or tokens[0] != b"P6":
        raise ValueError(f"Unsupported PPM format in {ppm_path}: {tokens[:1]}")
    width = int(tokens[1])
    height = int(tokens[2])
    maxval = int(tokens[3])
    if maxval != 255:
        raise ValueError(f"Unsupported PPM maxval {maxval}")
    idx += 1  # single whitespace byte after maxval
    raw = data[idx : idx + width * height * 3]
    stride = width * 3
    scanlines = bytearray()
    for y in range(height):
        scanlines.append(0)  # filter type None
        row = raw[y * stride : (y + 1) * stride]
        if len(row) < stride:
            row = row + b"\x00" * (stride - len(row))
        scanlines.extend(row)

    def png_chunk(chunk_type: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(chunk_type + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + chunk_type + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    idat = zlib.compress(bytes(scanlines), level=6)
    png = b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", idat) + png_chunk(b"IEND", b"")
    png_path.parent.mkdir(parents=True, exist_ok=True)
    png_path.write_bytes(png)


class QmpClient:
    def __init__(self, sock_path: Path) -> None:
        self.sock_path = sock_path
        self.sock: socket.socket | None = None
        self.buf = b""

    def connect(self, timeout: float = 15.0) -> bool:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.sock_path.exists():
                try:
                    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                    s.settimeout(5.0)
                    s.connect(str(self.sock_path))
                    self.sock = s
                    self._read_msg()  # greeting
                    self.cmd("qmp_capabilities")
                    return True
                except OSError:
                    if self.sock:
                        self.sock.close()
                        self.sock = None
            time.sleep(0.25)
        return False

    def _read_msg(self) -> dict[str, Any]:
        assert self.sock is not None
        while b"\n" not in self.buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise EOFError("QMP closed")
            self.buf += chunk
        line, self.buf = self.buf.split(b"\n", 1)
        return json.loads(line.decode("utf-8"))

    def cmd(self, execute: str, arguments: dict[str, Any] | None = None) -> dict[str, Any]:
        assert self.sock is not None
        payload: dict[str, Any] = {"execute": execute}
        if arguments is not None:
            payload["arguments"] = arguments
        self.sock.sendall((json.dumps(payload) + "\n").encode("utf-8"))
        while True:
            msg = self._read_msg()
            if "return" in msg or "error" in msg:
                return msg

    def send_key(self, qcode: str) -> dict[str, Any]:
        return self.cmd("send-key", {"keys": [{"type": "qcode", "data": qcode}]})

    def send_keys(self, qcodes: list[str], hold_time: int = 120) -> dict[str, Any]:
        return self.cmd(
            "send-key",
            {
                "keys": [{"type": "qcode", "data": qc} for qc in qcodes],
                "hold-time": hold_time,
            },
        )

    def click_abs(self, x: int, y: int, screen_w: int = 1280, screen_h: int = 800) -> dict[str, Any]:
        """Move QEMU usb-tablet absolute pointer to (x, y) and perform a hardware left click."""
        abs_x = max(0, min(32767, int(round(x * 32767 / max(1, screen_w - 1)))))
        abs_y = max(0, min(32767, int(round(y * 32767 / max(1, screen_h - 1)))))
        r1 = self.cmd(
            "input-send-event",
            {
                "events": [
                    {"type": "abs", "data": {"axis": "x", "value": abs_x}},
                    {"type": "abs", "data": {"axis": "y", "value": abs_y}},
                ]
            },
        )
        time.sleep(0.18)
        r2 = self.cmd(
            "input-send-event",
            {"events": [{"type": "btn", "data": {"down": True, "button": "left"}}]},
        )
        time.sleep(0.12)
        r3 = self.cmd(
            "input-send-event",
            {"events": [{"type": "btn", "data": {"down": False, "button": "left"}}]},
        )
        for r in (r1, r2, r3):
            if isinstance(r, dict) and "error" in r:
                return r
        return r3

    def screendump_png(self, png_path: Path) -> bool:
        ppm_path = png_path.with_suffix(".ppm")
        try:
            res = self.cmd("screendump", {"filename": str(ppm_path)})
            if "error" in res:
                return False
            for _ in range(20):
                if ppm_path.is_file() and ppm_path.stat().st_size > 32:
                    break
                time.sleep(0.1)
            if not ppm_path.is_file():
                return False
            ppm_to_png(ppm_path, png_path)
            return True
        except Exception:
            return False
        finally:
            ppm_path.unlink(missing_ok=True)

    def close(self) -> None:
        if self.sock:
            try:
                self.sock.close()
            except OSError:
                pass
            self.sock = None


def resolve_swtpm() -> tuple[str, dict[str, str]]:
    env = os.environ.copy()
    sys_bin = shutil.which("swtpm")
    if sys_bin:
        return sys_bin, env
    for local_root in (WIN_TOOLS_ROOT / "swtpm-root", WIN_ROOT / "swtpm-root"):
        local_bin = local_root / "usr" / "bin" / "swtpm"
        if local_bin.is_file():
            lib_dirs = [
                str(local_root / "usr" / "lib" / "x86_64-linux-gnu"),
                str(local_root / "usr" / "lib" / "x86_64-linux-gnu" / "swtpm"),
            ]
            prev = env.get("LD_LIBRARY_PATH", "")
            env["LD_LIBRARY_PATH"] = ":".join(lib_dirs + ([prev] if prev else []))
            return str(local_bin), env
    raise FileNotFoundError(
        "swtpm not found in PATH or ~/.cache/goforlinux-e2e/win-tools/swtpm-root/usr/bin/swtpm"
    )


def start_swtpm(state_dir: Path, sock_path: Path) -> subprocess.Popen[bytes]:
    swtpm_bin, env = resolve_swtpm()
    state_dir.mkdir(parents=True, exist_ok=True)
    sock_path.unlink(missing_ok=True)
    proc = subprocess.Popen(
        [
            swtpm_bin,
            "socket",
            "--tpmstate", f"dir={state_dir}",
            "--ctrl", f"type=unixio,path={sock_path}",
            "--tpm2",
            "--log", "level=0",
        ],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
    )
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        if sock_path.exists():
            return proc
        if proc.poll() is not None:
            err = proc.stderr.read().decode("utf-8", "replace") if proc.stderr else ""
            raise RuntimeError(f"swtpm exited early ({proc.returncode}): {err}")
        time.sleep(0.1)
    proc.terminate()
    raise TimeoutError(f"swtpm socket {sock_path} did not appear")


def find_pro_wim_index(iso_path: Path) -> tuple[int, str, str]:
    """
    Dynamically scan real Windows ISO for `sources/install.wim` MSWIM header,
    parse its UTF-16LE XML metadata, and return `(index, edition_id, name)` for
    Windows Pro (`EDITIONID == Professional`).
    """
    magic = b"MSWIM\x00\x00\x00"
    iso_size = iso_path.stat().st_size
    chunk_size = 8 * 1024 * 1024
    with iso_path.open("rb") as f:
        pos = 0
        while pos < iso_size:
            f.seek(pos)
            buf = f.read(chunk_size + 16)
            if not buf:
                break
            search_from = 0
            while True:
                hit = buf.find(magic, search_from)
                if hit < 0:
                    break
                search_from = hit + 8
                wim_off = pos + hit
                if wim_off % 2048 != 0:
                    continue
                f.seek(wim_off)
                hdr = f.read(208)
                if len(hdr) < 208:
                    continue
                cb_size, _ver, _flags, _comp = struct.unpack_from("<IIII", hdr, 8)
                if cb_size != 208:
                    continue
                xml_size_flags, xml_rel_off, _xml_orig = struct.unpack_from("<QQQ", hdr, 72)
                xml_size = xml_size_flags & 0x00FFFFFFFFFFFFFF
                if xml_size == 0 or xml_size > 4 * 1024 * 1024:
                    continue
                f.seek(wim_off + xml_rel_off)
                xml_raw = f.read(xml_size)
                try:
                    xml_text = xml_raw.decode("utf-16-le").lstrip("\ufeff")
                    root = ET.fromstring(xml_text)
                except Exception:
                    continue
                for img in root.findall("IMAGE"):
                    idx_s = img.attrib.get("INDEX", "")
                    win = img.find("WINDOWS")
                    ed = win.findtext("EDITIONID", "") if win is not None else ""
                    name = img.findtext("NAME", "")
                    if ed.strip().lower() == "professional" and idx_s.isdigit():
                        return int(idx_s), ed.strip(), name.strip()
            pos += chunk_size
    raise RuntimeError(f"Could not locate EDITIONID=Professional inside {iso_path}")


def ensure_ssh_keypair() -> tuple[Path, str]:
    WIN_ROOT.mkdir(parents=True, exist_ok=True)
    key = WIN_ROOT / "id_ed25519"
    pub = WIN_ROOT / "id_ed25519.pub"
    if not key.is_file() or not pub.is_file():
        subprocess.run(
            ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "gfl-win10-kvm", "-f", str(key)],
            check=True,
        )
    os.chmod(key, 0o600)
    return key, pub.read_text(encoding="utf-8").strip()


def build_setup_ps1() -> str:
    return r"""$ErrorActionPreference = 'Continue'
Start-Transcript -Path 'C:\setup-gfl-vm.log' -Force
Write-Host '=== GoForLinux Offline Windows 10 VM Setup ==='

# 1. Hard-disable Windows Update policies, services, and scheduled tasks
$regPolicies = @(
  @{ Path = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU'; Name = 'NoAutoUpdate'; Value = 1 },
  @{ Path = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU'; Name = 'AUOptions'; Value = 1 },
  @{ Path = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate'; Name = 'DoNotConnectToWindowsUpdateInternetLocations'; Value = 1 },
  @{ Path = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate'; Name = 'DisableWindowsUpdateAccess'; Value = 1 },
  @{ Path = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization'; Name = 'DODownloadMode'; Value = 0 }
)
foreach ($rp in $regPolicies) {
  if (-not (Test-Path $rp.Path)) { New-Item -Path $rp.Path -Force | Out-Null }
  Set-ItemProperty -Path $rp.Path -Name $rp.Name -Type DWord -Value $rp.Value -Force
}

foreach ($svc in @('wuauserv', 'UsoSvc', 'DoSvc', 'BITS', 'WaaSMedicSvc', 'SysMain', 'WSearch')) {
  try { Stop-Service -Name $svc -Force -ErrorAction SilentlyContinue } catch {}
  try { Set-Service -Name $svc -StartupType Disabled -ErrorAction SilentlyContinue } catch {}
  try { Set-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$svc" -Name Start -Type DWord -Value 4 -Force -ErrorAction SilentlyContinue } catch {}
}

foreach ($taskPath in @('\Microsoft\Windows\WindowsUpdate\', '\Microsoft\Windows\UpdateOrchestrator\')) {
  try {
    Get-ScheduledTask -TaskPath $taskPath -ErrorAction SilentlyContinue | ForEach-Object {
      Disable-ScheduledTask -TaskName $_.TaskName -TaskPath $_.TaskPath -ErrorAction SilentlyContinue | Out-Null
    }
  } catch {}
}

# 2. Keep display/power awake & confirm default UAC remains enabled
powercfg /change standby-timeout-ac 0 | Out-Null
powercfg /change monitor-timeout-ac 0 | Out-Null
powercfg /change hibernate-timeout-ac 0 | Out-Null
powercfg /h off | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name EnableLUA -Type DWord -Value 1 -Force
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name ConsentPromptBehaviorAdmin -Type DWord -Value 5 -Force

# 3. Install offline Win32-OpenSSH from the same unattend CD-ROM
$srcDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$zipPath = Join-Path $srcDir 'openssh-win64.zip'
$authSrc = Join-Path $srcDir 'authorized_keys'
$stageDir = 'C:\Windows\Temp\openssh-extract'
$sshDir = 'C:\Program Files\OpenSSH'

if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
Expand-Archive -Path $zipPath -DestinationPath $stageDir -Force
$sshdFound = Get-ChildItem -Path $stageDir -Filter 'sshd.exe' -Recurse | Select-Object -First 1
if (-not $sshdFound) { throw 'sshd.exe not found in openssh-win64.zip' }
$extractedRoot = $sshdFound.DirectoryName
if (Test-Path $sshDir) { Remove-Item -Recurse -Force $sshDir }
Copy-Item -Path $extractedRoot -Destination $sshDir -Recurse -Force

& "$sshDir\install-sshd.ps1"

# Default SSH shell -> PowerShell
New-Item -Path 'HKLM:\SOFTWARE\OpenSSH' -Force | Out-Null
New-ItemProperty -Path 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -Value 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -PropertyType String -Force | Out-Null

# Ensure sshd_config allows key-only auth + localhost TCP forwarding (for reverse tunnel)
$sshData = 'C:\ProgramData\ssh'
New-Item -ItemType Directory -Force -Path $sshData | Out-Null
$sshdCfg = @"
Port 22
AddressFamily any
ListenAddress 0.0.0.0
PubkeyAuthentication yes
PasswordAuthentication no
AllowTcpForwarding yes
GatewayPorts no
AuthorizedKeysFile .ssh/authorized_keys
Subsystem sftp sftp-server.exe

Match Group administrators
       AuthorizedKeysFile __PROGRAMDATA__/ssh/administrators_authorized_keys
"@
[System.IO.File]::WriteAllText((Join-Path $sshData 'sshd_config'), $sshdCfg, [System.Text.UTF8Encoding]::new($false))

# Install authorized_keys (UTF-8 no BOM) with locale-independent SID ACLs
$pubKey = ([System.IO.File]::ReadAllText($authSrc)).Trim() + "`n"
$adminAuth = Join-Path $sshData 'administrators_authorized_keys'
[System.IO.File]::WriteAllText($adminAuth, $pubKey, [System.Text.UTF8Encoding]::new($false))
& icacls.exe $adminAuth /inheritance:r /grant '*S-1-5-32-544:F' /grant '*S-1-5-18:F' | Out-Null

$userSshDir = 'C:\Users\gfltest\.ssh'
New-Item -ItemType Directory -Force -Path $userSshDir | Out-Null
$userAuth = Join-Path $userSshDir 'authorized_keys'
[System.IO.File]::WriteAllText($userAuth, $pubKey, [System.Text.UTF8Encoding]::new($false))
& icacls.exe $userAuth /inheritance:r /grant 'gfltest:F' /grant '*S-1-5-18:F' /grant '*S-1-5-32-544:F' | Out-Null

# Open inbound TCP 22 firewall rule
if (-not (Get-NetFirewallRule -Name 'GoForLinux-SSH-In' -ErrorAction SilentlyContinue)) {
  New-NetFirewallRule -Name 'GoForLinux-SSH-In' -DisplayName 'GoForLinux OpenSSH Server' -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22 -Profile Any | Out-Null
}

Set-Service -Name sshd -StartupType Automatic
Start-Service -Name sshd

# 4. Prepare CJK test path & marker (including OS/RAM/WebView2 probe)
New-Item -ItemType Directory -Force -Path 'C:\测试用户\下载' | Out-Null
New-Item -ItemType Directory -Force -Path 'C:\gfl-test' | Out-Null
$os = Get-CimInstance Win32_OperatingSystem
$wv2 = @(
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
  'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
  'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
) | ForEach-Object { (Get-ItemProperty -Path $_ -Name pv -ErrorAction SilentlyContinue).pv } | Where-Object { $_ } | Select-Object -First 1
$readyText = "READY $(Get-Date -Format o)`nCaption=$($os.Caption)`nBuild=$($os.BuildNumber)`nTotalMemKB=$($os.TotalVisibleMemorySize)`nFreeMemKB=$($os.FreePhysicalMemory)`nWebView2=$wv2`n"
[System.IO.File]::WriteAllText('C:\gfl-vm-ready.txt', $readyText, [System.Text.UTF8Encoding]::new($false))
Write-Host '=== GoForLinux Offline Windows 10 VM Ready ==='
Stop-Transcript
"""


def find_openssh_zip() -> Path:
    for cand in (WIN_TOOLS_ROOT / "openssh-win64.zip", WIN_ROOT / "openssh-win64.zip"):
        if cand.is_file():
            return cand
    raise FileNotFoundError(
        f"Offline Win32-OpenSSH zip missing in {WIN_TOOLS_ROOT} or {WIN_ROOT}"
    )


def build_unattend_iso(out_iso: Path, wim_index: int, pub_key: str, computer_name: str = DEFAULT_COMPUTER_NAME) -> None:
    openssh_zip = find_openssh_zip()
    tmpl = UNATTEND_TMPL.read_text(encoding="utf-8")
    xml_out = (
        tmpl.replace("{{WIM_INDEX}}", str(wim_index))
        .replace("{{ADMIN_PASSWORD}}", DEFAULT_ADMIN_PW)
        .replace("{{COMPUTER_NAME}}", computer_name)
    )
    with tempfile.TemporaryDirectory(prefix="gfl-win-unattend-") as td:
        d = Path(td)
        (d / "autounattend.xml").write_text(xml_out, encoding="utf-8")
        (d / "setup-gfl-vm.ps1").write_text(build_setup_ps1(), encoding="utf-8")
        (d / "authorized_keys").write_text(pub_key + "\n", encoding="utf-8")
        shutil.copy2(openssh_zip, d / "openssh-win64.zip")
        out_iso.unlink(missing_ok=True)
        subprocess.run(
            [
                "xorriso",
                "-as", "mkisofs",
                "-iso-level", "3",
                "-R", "-J",
                "-V", "GFLUNATTEND",
                "-o", str(out_iso),
                str(d),
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )


def ssh_base_args(port: int, key_path: Path, user: str = "gfltest") -> list[str]:
    return [
        "ssh",
        "-i", str(key_path),
        "-p", str(port),
        "-o", "StrictHostKeyChecking=no",
        "-o", "UserKnownHostsFile=/dev/null",
        "-o", "BatchMode=yes",
        "-o", "ConnectTimeout=8",
        "-o", "ServerAliveInterval=15",
        "-o", "ServerAliveCountMax=4",
        f"{user}@127.0.0.1",
    ]


def win_ps(port: int, key_path: Path, script: str, timeout: int = 120) -> subprocess.CompletedProcess[str]:
    wrapped = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n$ProgressPreference = 'SilentlyContinue'\n" + script
    b64 = base64.b64encode(wrapped.encode("utf-16-le")).decode("ascii")
    cmd = ssh_base_args(port, key_path) + [
        f"powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand {b64}"
    ]
    return subprocess.run(cmd, text=True, capture_output=True, timeout=timeout)


def wait_for_desktop_explorer(port: int, key_path: Path, timeout_secs: int = 180) -> bool:
    """Wait until interactive desktop shell (`explorer.exe`) is up and first-logon animation has exited."""
    deadline = time.monotonic() + timeout_secs
    while time.monotonic() < deadline:
        try:
            r = win_ps(
                port,
                key_path,
                r"""
$exp = @(Get-Process -Name 'explorer' -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -ge 1 })
$fla = @(Get-Process -Name 'FirstLogonAnim' -ErrorAction SilentlyContinue)
$logon = @(Get-Process -Name 'LogonUI' -ErrorAction SilentlyContinue)
if ($exp.Count -gt 0 -and $fla.Count -eq 0 -and $logon.Count -eq 0) {
  Write-Output 'DESKTOP_READY'
} else {
  Write-Output "WAITING exp=$($exp.Count) fla=$($fla.Count) logon=$($logon.Count)"
}
""",
                timeout=15,
            )
            if r.returncode == 0 and "DESKTOP_READY" in r.stdout:
                time.sleep(3)
                return True
        except subprocess.TimeoutExpired:
            pass
        time.sleep(4)
    return False


def wait_for_win_ssh(
    port: int,
    key_path: Path,
    timeout_secs: int,
    qmp: QmpClient | None = None,
    progress_dir: Path | None = None,
    require_ready_file: bool = False,
    disk_to_watch: Path | None = None,
    qemu_proc: subprocess.Popen[bytes] | None = None,
    stderr_log: Path | None = None,
) -> bool:
    deadline = time.monotonic() + timeout_secs
    last_shot = 0.0
    shot_idx = 0
    while time.monotonic() < deadline:
        if qemu_proc is not None and qemu_proc.poll() is not None:
            err_tail = ""
            if stderr_log and stderr_log.is_file():
                err_tail = stderr_log.read_text(encoding="utf-8", errors="replace")[-1200:]
            raise RuntimeError(f"QEMU exited prematurely (rc={qemu_proc.returncode}):\n{err_tail}")
        try:
            check = "if (Test-Path 'C:\\gfl-vm-ready.txt') { Write-Output 'GFL_READY' }" if require_ready_file else "Write-Output 'GFL_SSH_OK'"
            r = win_ps(port, key_path, check, timeout=12)
            marker = "GFL_READY" if require_ready_file else "GFL_SSH_OK"
            if r.returncode == 0 and marker in r.stdout:
                return True
        except subprocess.TimeoutExpired:
            pass
        now = time.monotonic()
        if qmp and progress_dir and (now - last_shot) >= 35.0:
            shot_idx += 1
            last_shot = now
            png = progress_dir / f"progress-{shot_idx:02d}.png"
            size_info = ""
            if disk_to_watch and disk_to_watch.is_file():
                size_mib = disk_to_watch.stat().st_size / (1024 * 1024)
                size_info = f" (disk={size_mib:.1f} MiB)"
            if qmp.screendump_png(png):
                log(f"  captured progress screenshot -> {png.name}{size_info}")
        time.sleep(5)
    return False


class LocalArtifactServer:
    """Loopback-only HTTP server tunneled into the offline Windows VM via SSH -R."""

    def __init__(self, routes: dict[str, tuple[Path, int, int]]) -> None:
        # route -> (path, byte_offset, byte_length)
        self.routes = routes
        self.port = pick_free_port()
        self._server: http.server.ThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None

    def start(self) -> None:
        routes = self.routes

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, fmt: str, *args: Any) -> None:
                pass

            def do_GET(self) -> None:
                path_only = self.path.split("?", 1)[0]
                if path_only == "/health":
                    body = b'{"ok":true,"offline_tunnel":true}\n'
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                    return
                entry = routes.get(path_only)
                if not entry:
                    self.send_error(404, f"Not found: {path_only}")
                    return
                fpath, offset, length = entry
                if not fpath.is_file():
                    self.send_error(404, f"Missing backing file: {fpath}")
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(length))
                self.end_headers()
                rem = length
                with fpath.open("rb") as f:
                    f.seek(offset)
                    while rem > 0:
                        chunk = f.read(min(1024 * 1024, rem))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        rem -= len(chunk)

        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", self.port), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()

    def stop(self) -> None:
        if self._server:
            self._server.shutdown()
            self._server.server_close()
            self._server = None


class WindowsVmSession:
    def __init__(
        self,
        disk_qcow2: Path,
        ovmf_vars: Path,
        tpm_state_dir: Path,
        ssh_port: int,
        qmp_sock: Path,
        ram_mb: int = 2048,
        cpus: int = 2,
        win_iso: Path | None = None,
        unattend_iso: Path | None = None,
        usb_devices: list[dict[str, Any]] | None = None,
        stderr_log: Path | None = None,
        ephemeral_cache: bool = False,
    ) -> None:
        self.disk_qcow2 = disk_qcow2
        self.ovmf_vars = ovmf_vars
        self.tpm_state_dir = tpm_state_dir
        self.ssh_port = ssh_port
        self.qmp_sock = qmp_sock
        self.ram_mb = ram_mb
        self.cpus = cpus
        self.win_iso = win_iso
        self.unattend_iso = unattend_iso
        self.usb_devices = usb_devices or []
        self.stderr_log = stderr_log
        self.ephemeral_cache = ephemeral_cache
        self.swtpm_proc: subprocess.Popen[bytes] | None = None
        self.qemu_proc: subprocess.Popen[bytes] | None = None
        self.qmp: QmpClient | None = None
        self._stderr_fp: Any = None

    def start(self) -> QmpClient:
        tpm_sock = self.qmp_sock.with_name(self.qmp_sock.stem + ".swtpm.sock")
        self.swtpm_proc = start_swtpm(self.tpm_state_dir, tpm_sock)
        self.qmp_sock.unlink(missing_ok=True)
        kvm_args = (
            [
                "-enable-kvm",
                "-cpu",
                "host,hv_relaxed,hv_spinlocks=0x1fff,hv_vapic,hv_time,hv_vpindex,hv_synic,hv_stimer",
            ]
            if Path("/dev/kvm").exists()
            else ["-cpu", "max"]
        )
        cmd = [
            "qemu-system-x86_64",
            *kvm_args,
            # Standard UEFI (smm=off) avoids the nested-KVM multi-vCPU SMM crash on Windows AP init,
            # while W5/W6 Linux target VMs enforce strict OVMF Microsoft Secure Boot (smm=on, -smp 1).
            "-machine", "q35,smm=off",
            "-m", str(self.ram_mb),
            "-smp", str(self.cpus),
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF_CODE}",
            "-drive", f"if=pflash,format=raw,unit=1,file={self.ovmf_vars}",
            "-chardev", f"socket,id=chrtpm,path={tpm_sock}",
            "-tpmdev", "emulator,id=tpm0,chardev=chrtpm",
            "-device", "tpm-tis,tpmdev=tpm0",
            # HARD OFFLINE INVARIANT: restrict=on blocks ALL external internet!
            "-netdev", f"user,id=net0,restrict=on,hostfwd=tcp:127.0.0.1:{self.ssh_port}-:22",
            "-device", "e1000e,netdev=net0",
            "-display", "none",
            "-vga", "std",
            "-qmp", f"unix:{self.qmp_sock},server=on,wait=off",
            "-drive", f"id=sysdisk,file={self.disk_qcow2},format=qcow2,if=none,discard=unmap,cache={'unsafe' if self.ephemeral_cache else 'writeback'}",
            "-device", "ide-hd,drive=sysdisk,bus=ide.0,bootindex=1",
            "-device", "qemu-xhci,id=xhci,p2=8,p3=8",
            "-device", "usb-tablet,bus=xhci.0",
            "-device", "usb-kbd,bus=xhci.0",
        ]
        if self.win_iso:
            cmd += [
                "-drive", f"id=winiso,file={self.win_iso},media=cdrom,readonly=on,if=none",
                "-device", "ide-cd,drive=winiso,bus=ide.1,bootindex=2",
            ]
        if self.unattend_iso:
            cmd += [
                "-drive", f"id=unattend,file={self.unattend_iso},media=cdrom,readonly=on,if=none",
                "-device", "ide-cd,drive=unattend,bus=ide.2",
            ]
        for idx, dev in enumerate(self.usb_devices):
            did = f"usbdrv{idx}"
            fpath = dev["path"]
            kind = dev["kind"]  # "usb-storage" or "usb-bot"
            serial = dev["serial"]
            cmd += ["-drive", f"id={did},file={fpath},format=raw,if=none,cache={'unsafe' if self.ephemeral_cache else 'writeback'}"]
            if kind == "usb-storage":
                cmd += [
                    "-device",
                    f"usb-storage,bus=xhci.0,drive={did},removable=on,serial={serial}",
                ]
            elif kind == "usb-bot":
                bot_id = f"bot{idx}"
                rot = dev.get("rotation_rate", 1)
                product = dev.get("product", "USB_DRIVE")
                cmd += [
                    "-device", f"usb-bot,bus=xhci.0,id={bot_id},serial={serial}",
                    "-device",
                    f"scsi-hd,bus={bot_id}.0,drive={did},removable=off,rotation_rate={rot},product={product},serial={serial}",
                ]
            else:
                raise ValueError(f"Unknown USB device kind: {kind}")

        self._stderr_fp = open(self.stderr_log, "wb") if self.stderr_log else subprocess.DEVNULL
        self.qemu_proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=self._stderr_fp)
        self.qmp = QmpClient(self.qmp_sock)
        deadline = time.monotonic() + 20.0
        connected = False
        while time.monotonic() < deadline:
            if self.qemu_proc.poll() is not None:
                err_tail = ""
                if self.stderr_log and self.stderr_log.is_file():
                    err_tail = self.stderr_log.read_text(encoding="utf-8", errors="replace")[-1200:]
                raise RuntimeError(f"QEMU exited early (rc={self.qemu_proc.returncode}):\n{err_tail}")
            if self.qmp.connect(timeout=1.0):
                connected = True
                break
        if not connected:
            raise RuntimeError("Failed to connect to QEMU QMP socket")
        return self.qmp

    def stop_gracefully(self, key_path: Path | None = None, timeout: int = 90) -> None:
        if self.qemu_proc and self.qemu_proc.poll() is None:
            if key_path:
                try:
                    win_ps(self.ssh_port, key_path, "Stop-Computer -Force", timeout=15)
                except Exception:
                    pass
            try:
                self.qemu_proc.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                log("  Windows shutdown exceeded timeout; sending ACPI powerdown...")
                if self.qmp:
                    try:
                        self.qmp.cmd("system_powerdown")
                    except Exception:
                        pass
                try:
                    self.qemu_proc.wait(timeout=25)
                except subprocess.TimeoutExpired:
                    log("  Forcing QEMU termination...")
                    self.qemu_proc.kill()
                    self.qemu_proc.wait()
        self.cleanup()

    def cleanup(self) -> None:
        if self.qmp:
            self.qmp.close()
            self.qmp = None
        if self.qemu_proc and self.qemu_proc.poll() is None:
            self.qemu_proc.kill()
            self.qemu_proc.wait()
        if self.swtpm_proc and self.swtpm_proc.poll() is None:
            self.swtpm_proc.terminate()
            try:
                self.swtpm_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.swtpm_proc.kill()
                self.swtpm_proc.wait()
        if self._stderr_fp and self._stderr_fp != subprocess.DEVNULL:
            self._stderr_fp.close()
            self._stderr_fp = None


def cmd_provision(args: argparse.Namespace) -> int:
    iso_path = Path(args.iso).resolve()
    if not iso_path.is_file():
        log(f"ERROR: Windows ISO not found: {iso_path}")
        return 2
    base_qcow2 = WIN_ROOT / "win10-base.qcow2"
    base_vars = WIN_ROOT / "OVMF_VARS.win10.fd"
    base_tpm = WIN_ROOT / "tpm-state-clean"
    if base_qcow2.is_file() and base_vars.is_file() and base_tpm.is_dir() and not args.force:
        log(f"Clean Windows 10 base image already exists at {base_qcow2} (pass --force to rebuild).")
        return 0

    log(f"Parsing real WIM metadata inside {iso_path.name}...")
    wim_index, ed_id, ed_name = find_pro_wim_index(iso_path)
    log(f"Located WIM INDEX={wim_index} (EDITIONID={ed_id}, NAME={ed_name})")

    key_path, pub_key = ensure_ssh_keypair()
    unattend_iso = WIN_ROOT / "unattend.iso"
    build_unattend_iso(unattend_iso, wim_index, pub_key)
    log(f"Built offline unattend.iso with Win32-OpenSSH & zero-update policy ({unattend_iso.stat().st_size // 1024} KiB)")

    for p in (base_qcow2, base_vars):
        p.unlink(missing_ok=True)
    shutil.rmtree(base_tpm, ignore_errors=True)
    base_tpm.mkdir(parents=True, exist_ok=True)
    shutil.copy2(OVMF_VARS, base_vars)
    subprocess.run(
        ["qemu-img", "create", "-f", "qcow2", str(base_qcow2), f"{args.disk_gib}G"],
        check=True,
        stdout=subprocess.DEVNULL,
    )

    progress_dir = WIN_ROOT / "provision-shots"
    shutil.rmtree(progress_dir, ignore_errors=True)
    progress_dir.mkdir(parents=True, exist_ok=True)

    ssh_port = pick_free_port()
    qmp_sock = WIN_ROOT / "provision.qmp.sock"
    stderr_log = WIN_ROOT / "provision.qemu.stderr.log"

    log(f"Launching strictly OFFLINE {ed_name} unattended install (RAM={args.ram_mb} MiB, CPUs={args.cpus}, restrict=on)...")
    vm = WindowsVmSession(
        disk_qcow2=base_qcow2,
        ovmf_vars=base_vars,
        tpm_state_dir=base_tpm,
        ssh_port=ssh_port,
        qmp_sock=qmp_sock,
        ram_mb=args.ram_mb,
        cpus=args.cpus,
        win_iso=iso_path,
        unattend_iso=unattend_iso,
        stderr_log=stderr_log,
    )
    t0 = time.monotonic()
    try:
        qmp = vm.start()
        # Tap Space every 0.7s during first 20s to pass UEFI "Press any key to boot from CD or DVD..."
        log("Sending UEFI CD-ROM boot prompt keypresses (first 20s)...")
        for i in range(28):
            try:
                qmp.send_key("spc")
            except Exception:
                break
            if i == 10:
                qmp.screendump_png(progress_dir / "boot-00.png")
            time.sleep(0.7)

        log(f"Waiting up to {args.timeout}s for unattended {ed_name} Setup + OOBE + OpenSSH (`C:\\gfl-vm-ready.txt`)...")
        ready = wait_for_win_ssh(
            ssh_port,
            key_path,
            timeout_secs=args.timeout,
            qmp=qmp,
            progress_dir=progress_dir,
            require_ready_file=True,
            disk_to_watch=base_qcow2,
            qemu_proc=vm.qemu_proc,
            stderr_log=stderr_log,
        )
        if not ready:
            qmp.screendump_png(progress_dir / "timeout-final.png")
            log(f"ERROR: Windows 10 provisioning timed out after {args.timeout}s! See {progress_dir}/ and {stderr_log}")
            return 1

        log("Waiting for interactive desktop shell (explorer.exe) to finish first-logon setup...")
        wait_for_desktop_explorer(ssh_port, key_path, timeout_secs=180)
        qmp.screendump_png(progress_dir / "ready-desktop.png")
        r = win_ps(ssh_port, key_path, "Get-Content -Encoding UTF8 C:\\gfl-vm-ready.txt", timeout=20)
        log(f"Windows 10 22H2 provisioned cleanly in {time.monotonic() - t0:.1f}s!\n{r.stdout.strip()}")
        log("Shutting down Windows 10 cleanly to seal golden base image...")
        vm.stop_gracefully(key_path=key_path, timeout=90)
    finally:
        vm.cleanup()

    log(f"Sealed clean Windows 10 base image: {base_qcow2} ({base_qcow2.stat().st_size / (1024**3):.2f} GiB)")
    return 0


def find_latest_exe(pattern_root: Path, prefix: str) -> Path | None:
    cands = sorted(
        (p for p in pattern_root.rglob(f"{prefix}*.exe") if p.is_file()),
        key=lambda p: p.stat().st_mtime,
        reverse=True,
    )
    return cands[0] if cands else None


def newest_source_mtime(dirs: list[Path]) -> tuple[float, Path | None]:
    newest = 0.0
    newest_path: Path | None = None
    for root in dirs:
        if not root.is_dir():
            continue
        for p in root.rglob("*"):
            if not p.is_file():
                continue
            if "target" in p.parts or "node_modules" in p.parts:
                continue
            if p.suffix in (".rs", ".toml") or p.name in ("Cargo.lock", "tauri.conf.json"):
                mt = p.stat().st_mtime
                if mt > newest:
                    newest = mt
                    newest_path = p
    return newest, newest_path


def verify_windows_artifacts_fresh(
    artifacts: list[tuple[str, Path | None, list[Path], str]],
) -> list[str]:
    """Article IV freshness guard: ensure no Windows test binary lags behind edited Rust sources."""
    errors: list[str] = []
    for label, bin_path, src_dirs, rebuild_hint in artifacts:
        if bin_path is None or not bin_path.is_file():
            continue
        src_mt, src_file = newest_source_mtime(src_dirs)
        bin_mt = bin_path.stat().st_mtime
        if src_file is not None and bin_mt + 1.0 < src_mt:
            lag_s = int(src_mt - bin_mt)
            errors.append(
                f"{label} ({bin_path.name}) is {lag_s}s older than {src_file.relative_to(REPO_ROOT)}; rebuild with:\n  {rebuild_hint}"
            )
    return errors


def find_host_gfl() -> Path:
    cands = [
        p
        for p in (REPO_ROOT / "target" / "release" / "gfl", REPO_ROOT / "target" / "debug" / "gfl")
        if p.is_file()
    ]
    if cands:
        return max(cands, key=lambda p: p.stat().st_mtime)
    raise FileNotFoundError("Host Linux gfl binary not found")


def verify_w5_linux_secure_boot(usb_img: Path, shot_path: Path) -> dict[str, Any]:
    """
    Boot Windows-flashed Fedora KDE 45 USB image in a 2nd Linux OVMF Microsoft
    Secure Boot KVM VM and prove zero Secure Boot violations + valid manifest.
    """
    host_gfl = find_host_gfl()
    verify_res = subprocess.run(
        [str(host_gfl), "verify-usb", "--disk", str(usb_img), "--json"],
        text=True,
        capture_output=True,
    )
    manifest_ok = verify_res.returncode == 0
    manifest_out = verify_res.stdout.strip() or verify_res.stderr.strip()

    with tempfile.TemporaryDirectory(prefix="gfl-win-w5-sb-") as td:
        tmp = Path(td)
        ovmf_vars = tmp / "OVMF_VARS.fd"
        shutil.copy2(OVMF_SB_VARS, ovmf_vars)
        qmp_sock = tmp / "w5.qmp.sock"
        debugcon = tmp / "ovmf-debug.log"
        serial_log = tmp / "serial.log"
        kvm_args = ["-enable-kvm", "-cpu", "host"] if Path("/dev/kvm").exists() else ["-cpu", "max"]
        cmd = [
            "qemu-system-x86_64",
            *kvm_args,
            "-machine", "q35,smm=on",
            "-global", "driver=cfi.pflash01,property=secure,value=on",
            "-m", "2048",
            "-smp", "1",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF_SB_CODE}",
            "-drive", f"if=pflash,format=raw,unit=1,file={ovmf_vars}",
            "-debugcon", f"file:{debugcon}",
            "-global", "isa-debugcon.iobase=0x402",
            "-serial", f"file:{serial_log}",
            "-display", "none",
            "-vga", "std",
            "-qmp", f"unix:{qmp_sock},server=on,wait=off",
            "-device", "qemu-xhci,id=xhci,p2=8,p3=8",
            "-drive", f"id=usb5,file={usb_img},format=raw,if=none,readonly=on",
            "-device", "usb-storage,bus=xhci.0,drive=usb5,bootindex=1",
        ]
        proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        qmp = QmpClient(qmp_sock)
        try:
            qmp.connect(timeout=15.0)
            # Wait for UEFI shimx64.efi -> grubx64.efi menu to appear under strict Secure Boot
            time.sleep(14)
            qmp.screendump_png(shot_path)
            # Let GRUB boot kernel for a few seconds to verify no Secure Boot kernel rejection
            try:
                qmp.send_key("ret")
            except Exception:
                pass
            time.sleep(8)
        finally:
            qmp.close()
            if proc.poll() is None:
                proc.kill()
                proc.wait()

        dbg = debugcon.read_text(encoding="utf-8", errors="replace") if debugcon.is_file() else ""
        serial_raw = serial_log.read_text(encoding="utf-8", errors="replace") if serial_log.is_file() else ""
        serial_clean = re.sub(r"\x1b\[[0-9;?=]*[A-Za-z~]", "", serial_raw).replace("\r", "")
        combined = dbg + "\n" + serial_clean
        sec_violation = any(
            tok in combined for tok in ("Security Violation", "Access Denied", "bad shim signature")
        )
        booted_efi = (
            any(tok in dbg for tok in ("BOOTX64.EFI", "bootx64.efi", "grubx64.efi", "shimx64.efi", "Usb("))
            or ("BdsDxe: starting" in serial_clean and "USB(" in serial_clean)
        )
        grub_menu_ok = ("GRUB version" in serial_clean) and ("GoForLinux" in serial_clean)
        shot_ok = shot_path.is_file() and shot_path.stat().st_size > 2000
        serial_lines = [ln.strip() for ln in serial_clean.splitlines() if ln.strip()]
        return {
            "ok": manifest_ok and not sec_violation and booted_efi and grub_menu_ok and shot_ok,
            "manifest_ok": manifest_ok,
            "manifest_summary": manifest_out[:500],
            "security_violation": sec_violation,
            "booted_efi_usb": booted_efi,
            "grub_menu_rendered": grub_menu_ok,
            "serial_excerpt": "\n".join(serial_lines[:20])[:600],
            "screenshot": str(shot_path),
        }


def _load_verify_fast_kvm() -> Any:
    spec = importlib.util.spec_from_file_location("verify_fast_kvm", REPO_ROOT / "scripts" / "verify-fast-kvm.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def verify_w6_linux_togo_boot(
    togo_img: Path,
    ssh_key: Path,
    pw_plain: str,
    shot_boot1: Path,
    shot_boot2: Path,
) -> dict[str, Any]:
    """
    Boot Windows-flashed Bazzite To-Go 36 GiB virtual SSD in a 2nd Linux OVMF
    Microsoft Secure Boot (+ uBlue MOK) KVM VM: Boot #1 seeding -> Boot #2 audit.
    """
    vfk = _load_verify_fast_kvm()

    host_gfl = find_host_gfl()
    verify_res = subprocess.run(
        [str(host_gfl), "verify-usb", "--disk", str(togo_img), "--json"],
        text=True,
        capture_output=True,
    )
    manifest_ok = verify_res.returncode == 0

    with tempfile.TemporaryDirectory(prefix="gfl-win-w6-togo-") as td:
        tmp = Path(td)
        ovmf_vars = tmp / "OVMF_VARS.fd"
        enrolled_mok = vfk.extract_bazzite_mok_to_ovmf_vars(togo_img, ovmf_vars)
        if not enrolled_mok:
            shutil.copy2(OVMF_SB_VARS, ovmf_vars)
        dummy_host = tmp / "host-nvme.raw"
        decoy_sha_before = vfk.create_decoy_host_disk(dummy_host, tmp)
        ssh_port = pick_free_port()
        serial_log = tmp / "serial.log"
        qmp_sock = tmp / "w6.qmp.sock"
        kvm_args = ["-enable-kvm", "-cpu", "host"] if Path("/dev/kvm").exists() else ["-cpu", "max"]

        def launch() -> tuple[subprocess.Popen[bytes], QmpClient]:
            qmp_sock.unlink(missing_ok=True)
            cmd = [
                "qemu-system-x86_64",
                *kvm_args,
                "-machine", "q35,smm=on",
                "-global", "driver=cfi.pflash01,property=secure,value=on",
                "-m", "2048",
                "-smp", "1",
                "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF_SB_CODE}",
                "-drive", f"if=pflash,format=raw,unit=1,file={ovmf_vars}",
                "-display", "none",
                "-vga", "std",
                "-qmp", f"unix:{qmp_sock},server=on,wait=off",
                "-serial", f"file:{serial_log}",
                "-netdev", f"user,id=net0,restrict=on,hostfwd=tcp:127.0.0.1:{ssh_port}-:22",
                "-device", "virtio-net-pci,netdev=net0",
                "-device", "qemu-xhci,id=xhci,p2=8,p3=8",
                "-drive", f"id=togo,file={togo_img},format=raw,if=none",
                "-device", "usb-storage,bus=xhci.0,drive=togo,bootindex=1",
                "-drive", f"file={dummy_host},format=raw,if=virtio",
            ]
            p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            q = QmpClient(qmp_sock)
            q.connect(timeout=15.0)
            return p, q

        # Boot #1
        log("[W6-Linux] Boot #1 of Windows-flashed Bazzite To-Go under OVMF Secure Boot...")
        vm1, qmp1 = launch()
        boot1_tele: dict[str, Any] = {}
        try:
            if not vfk.wait_for_ssh(ssh_port, ssh_key, "gflgate", 240):
                qmp1.screendump_png(shot_boot1)
                return {"ok": False, "error": "Boot #1 SSH timeout", "manifest_ok": manifest_ok}
            for _ in range(30):
                r = vfk.ssh_exec(ssh_port, ssh_key, "gflgate", "test -f /var/lib/goforlinux/togo-seeded.done && echo OK")
                if "OK" in r.stdout:
                    break
                time.sleep(2)
            time.sleep(4)
            qmp1.screendump_png(shot_boot1)
            b1_cmd = (
                f"echo '{pw_plain}' | sudo -S -p '' bash -c "
                "'printf \"%s|||%s\" \"$(cat /etc/locale.conf 2>/dev/null)\" \"$(systemctl show-environment 2>/dev/null | grep ^LANG=)\"'"
            )
            b1 = vfk.ssh_exec(ssh_port, ssh_key, "gflgate", b1_cmd, timeout=30)
            parts = b1.stdout.strip().split("|||")
            boot1_tele = {
                "locale_conf": parts[0] if parts else "",
                "systemd_lang": parts[1] if len(parts) > 1 else "",
            }
            vfk.ssh_exec(ssh_port, ssh_key, "gflgate", f"echo '{pw_plain}' | sudo -S poweroff || true")
            vm1.wait(timeout=45)
        finally:
            qmp1.close()
            if vm1.poll() is None:
                vm1.kill()
                vm1.wait()

        # Boot #2
        log("[W6-Linux] Boot #2 steady-state telemetry audit (Secure Boot + SELinux + locale + PAM)...")
        vm2, qmp2 = launch()
        try:
            if not vfk.wait_for_ssh(ssh_port, ssh_key, "gflgate", 240):
                qmp2.screendump_png(shot_boot2)
                return {"ok": False, "error": "Boot #2 SSH timeout", "manifest_ok": manifest_ok}
            # Wait up to 45s for the actual login greeter UI process (not just bare kwin_wayland!)
            greeter_up = False
            for _ in range(22):
                r_dm = vfk.ssh_exec(
                    ssh_port,
                    ssh_key,
                    "gflgate",
                    "pgrep -f 'sddm-greeter|plasma-login-greeter|plasmalogin-greeter' >/dev/null 2>&1 && echo GREETER_UP || true",
                    timeout=10,
                )
                if "GREETER_UP" in r_dm.stdout:
                    greeter_up = True
                    break
                time.sleep(2)
            # Software llvmpipe QML first-frame render on 1-vCPU KVM can take several seconds after
            # greeter spawn; poll screendump until the real greeter UI (>15 KB PNG) is painted.
            for attempt in range(10):
                time.sleep(3)
                if attempt > 0:
                    try:
                        qmp2.send_key("shift")
                    except Exception:
                        pass
                    time.sleep(1)
                qmp2.screendump_png(shot_boot2)
                if shot_boot2.is_file() and shot_boot2.stat().st_size > 15000:
                    break
            audit_py = r"""
import ctypes, glob, json, subprocess, sys
from pathlib import Path
def sh(c):
    p = subprocess.run(c, shell=True, text=True, capture_output=True)
    return p.returncode, p.stdout.strip()
def pam_check(user, pw):
    class PamMessage(ctypes.Structure):
        _fields_ = [("msg_style", ctypes.c_int), ("msg", ctypes.c_char_p)]
    class PamResponse(ctypes.Structure):
        _fields_ = [("resp", ctypes.c_char_p), ("resp_retcode", ctypes.c_int)]
    CONV = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.POINTER(PamMessage)), ctypes.POINTER(ctypes.POINTER(PamResponse)), ctypes.c_void_p)
    class PamConv(ctypes.Structure):
        _fields_ = [("conv", CONV), ("appdata_ptr", ctypes.c_void_p)]
    libpam, libc = ctypes.CDLL("libpam.so.0"), ctypes.CDLL("libc.so.6")
    libc.calloc.restype = ctypes.c_void_p; libc.calloc.argtypes = [ctypes.c_size_t, ctypes.c_size_t]
    libc.strdup.restype = ctypes.c_void_p; libc.strdup.argtypes = [ctypes.c_char_p]
    pwb = pw.encode()
    def cb(n, mp, rp, _):
        arr = ctypes.cast(libc.calloc(n, ctypes.sizeof(PamResponse)), ctypes.POINTER(PamResponse))
        for i in range(n):
            if mp[i].contents.msg_style in (1, 2):
                arr[i].resp = ctypes.cast(libc.strdup(pwb), ctypes.c_char_p); arr[i].resp_retcode = 0
        rp[0] = arr; return 0
    conv = PamConv(CONV(cb), None); h = ctypes.c_void_p()
    rc = libpam.pam_start(b"login", user.encode(), ctypes.byref(conv), ctypes.byref(h))
    if rc != 0: return rc
    try: return int(libpam.pam_authenticate(h, 0))
    finally: libpam.pam_end(h, 0)
pw = sys.argv[1]
_, sb = sh("od -An -tx1 /sys/firmware/efi/efivars/SecureBoot-* 2>/dev/null || true")
_, sel = sh("getenforce 2>/dev/null || echo none")
_, failed = sh("systemctl --failed --no-legend --plain 2>/dev/null || true")
_, dumps = sh("coredumpctl list --no-legend 2>/dev/null || true")
_, root_src = sh("findmnt -no SOURCE /sysroot | sed 's/\\[.*//'")
_, root_pk = sh(f"lsblk -no PKNAME {root_src} 2>/dev/null | head -n1")
togo_gflseed = ""
if root_pk:
    _, labels = sh(f"lsblk -no NAME,LABEL /dev/{root_pk} 2>/dev/null || true")
    for line in labels.splitlines():
        if "GFLSEED" in line: togo_gflseed = line.strip()
_, decoy_udisks = sh("udevadm info --query=property --name=/dev/vda1 2>/dev/null | grep '^UDISKS_AUTO=' || true")
_, gib = sh("df -BG --output=size /sysroot | tail -n1 | tr -dc '0-9'")
_, swaps = sh("cat /proc/swaps")
lc = Path("/etc/locale.conf").read_text(encoding="utf-8", errors="replace").strip() if Path("/etc/locale.conf").is_file() else ""
_, sys_env = sh("systemctl show-environment 2>/dev/null || true")
_, root_sh = sh("awk -F: '$1==\"root\"{print $2}' /etc/shadow 2>/dev/null || true")
print(json.dumps({
    "secure_boot_enabled": sb.strip().endswith("01"),
    "selinux": sel,
    "failed_units": [l for l in failed.splitlines() if l.strip()],
    "coredumps": [l for l in dumps.splitlines() if l.strip()],
    "togo_gflseed_remaining": togo_gflseed,
    "decoy_udisks_auto": decoy_udisks,
    "root_gib": int(gib) if gib.isdigit() else 0,
    "zram_active": "/dev/zram" in swaps,
    "locale_conf": lc,
    "systemd_lang_set": "LANG=zh_CN.UTF-8" in sys_env.splitlines(),
    "pam_auth_ok": pam_check("gflgate", pw) == 0,
    "pam_bad_rejected": pam_check("gflgate", "WrongPassword!") != 0,
    "root_locked": root_sh.startswith("!") or root_sh.startswith("*"),
}))
"""
            b64 = base64.b64encode(audit_py.encode("utf-8")).decode("ascii")
            res = vfk.ssh_exec(
                ssh_port,
                ssh_key,
                "gflgate",
                f"echo '{pw_plain}' | sudo -S -p '' python3 -c \"$(echo {b64} | base64 -d)\" '{pw_plain}'",
                timeout=60,
            )
            vfk.ssh_exec(ssh_port, ssh_key, "gflgate", f"echo '{pw_plain}' | sudo -S poweroff || true")
            vm2.wait(timeout=45)
        finally:
            qmp2.close()
            if vm2.poll() is None:
                vm2.kill()
                vm2.wait()

        decoy_sha_after = vfk.sha256_file(dummy_host)
        tele = json.loads(res.stdout.splitlines()[-1])
        tele["manifest_ok"] = manifest_ok
        tele["decoy_host_intact"] = decoy_sha_before == decoy_sha_after
        tele["boot1"] = boot1_tele
        ignored = {"mcelog.service", "systemd-remount-fs.service"}
        unexpected_failed = [u for u in tele["failed_units"] if u.strip().split()[0] not in ignored]
        tele["unexpected_failed_units"] = unexpected_failed
        tele["boot2_greeter_up"] = greeter_up
        tele["boot2_screenshot_bytes"] = shot_boot2.stat().st_size if shot_boot2.is_file() else 0
        ok = all(
            [
                manifest_ok,
                tele["secure_boot_enabled"],
                tele["selinux"].lower() == "enforcing",
                len(unexpected_failed) == 0,
                len(tele["coredumps"]) == 0,
                tele["togo_gflseed_remaining"] == "",
                tele["decoy_host_intact"],
                tele["decoy_udisks_auto"] == "UDISKS_AUTO=0",
                tele["root_gib"] >= 32,
                tele["zram_active"],
                "LANG=zh_CN.UTF-8" in boot1_tele.get("locale_conf", ""),
                "LANG=zh_CN.UTF-8" in tele["locale_conf"],
                tele["systemd_lang_set"],
                tele["pam_auth_ok"],
                tele["pam_bad_rejected"],
                tele["root_locked"],
                tele["boot2_screenshot_bytes"] > 15000,
            ]
        )
        tele["ok"] = ok
        tele["screenshots"] = [str(shot_boot1), str(shot_boot2)]
        return tele


def cmd_test(args: argparse.Namespace) -> int:
    base_qcow2 = WIN_ROOT / "win10-base.qcow2"
    base_vars = WIN_ROOT / "OVMF_VARS.win10.fd"
    base_tpm = WIN_ROOT / "tpm-state-clean"
    key_path, _ = ensure_ssh_keypair()
    if not base_qcow2.is_file() or not base_vars.is_file() or not base_tpm.is_dir():
        log("ERROR: Provision Windows 10 base image first with `verify-windows-kvm.py provision --iso <iso>`")
        return 2

    suites = (
        {"w1", "w2", "w3", "w4", "w5", "w6", "w7", "w8"}
        if args.suite.strip().lower() == "all"
        else {s.strip().lower() for s in args.suite.split(",") if s.strip()}
    )
    out_dir = Path(args.out_dir).resolve() if args.out_dir else (WIN_ROOT / "results")
    out_dir.mkdir(parents=True, exist_ok=True)

    # Prefer shipped x86_64-pc-windows-msvc release artifacts when present; fall back to
    # Linux cross-compiled x86_64-pc-windows-gnu binaries.
    msvc_gfl = REPO_ROOT / "target" / "release" / "gfl.exe"
    gnu_gfl = REPO_ROOT / "target" / "x86_64-pc-windows-gnu" / "release" / "gfl.exe"
    gfl_exe = (
        Path(args.gfl_exe)
        if args.gfl_exe
        else (msvc_gfl if msvc_gfl.is_file() else gnu_gfl)
    )
    if not gfl_exe.is_file():
        log(f"ERROR: Windows gfl.exe not found at {gfl_exe}")
        return 2

    platform_test_exe = find_latest_exe(REPO_ROOT / "target" / "x86_64-pc-windows-gnu", "gfl_platform-")
    tauri_test_exe = find_latest_exe(REPO_ROOT / "apps" / "desktop" / "src-tauri" / "target" / "x86_64-pc-windows-gnu", "goforlinux_desktop_lib-")
    msvc_desktop = REPO_ROOT / "apps" / "desktop" / "src-tauri" / "target" / "release" / "goforlinux-desktop.exe"
    gnu_desktop = REPO_ROOT / "apps" / "desktop" / "src-tauri" / "target" / "x86_64-pc-windows-gnu" / "release" / "goforlinux-desktop.exe"
    default_desktop_exe = msvc_desktop if msvc_desktop.is_file() else gnu_desktop
    desktop_exe = Path(args.desktop_exe).resolve() if args.desktop_exe else (default_desktop_exe if default_desktop_exe.is_file() else None)
    wv2_loader_cands = sorted(
        (
            p
            for p in (REPO_ROOT / "apps" / "desktop" / "src-tauri" / "target" / "x86_64-pc-windows-gnu").rglob("x64/WebView2Loader.dll")
            if p.is_file()
        ),
        key=lambda p: p.stat().st_mtime,
        reverse=True,
    )
    wv2_loader_dll = wv2_loader_cands[0] if wv2_loader_cands else None
    wv2_default = WIN_TOOLS_ROOT / "MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
    wv2_installer = Path(args.webview2_installer).resolve() if args.webview2_installer else (wv2_default if wv2_default.is_file() else None)

    if not args.allow_stale:
        crates_dir = REPO_ROOT / "crates"
        tauri_dir = REPO_ROOT / "apps" / "desktop" / "src-tauri"
        checks: list[tuple[str, Path | None, list[Path], str]] = [
            (
                "gfl.exe",
                gfl_exe,
                [crates_dir],
                "cargo build --locked --release -p gfl-cli --target x86_64-pc-windows-gnu",
            ),
        ]
        if ("w2" in suites or "w8" in suites) and not args.installer:
            checks.append(
                (
                    "goforlinux-desktop.exe",
                    desktop_exe,
                    [crates_dir, tauri_dir],
                    "cargo build --locked --release --manifest-path apps/desktop/src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --features tauri/custom-protocol --bin goforlinux-desktop",
                )
            )
        if "w3" in suites:
            checks.append(
                (
                    "gfl_platform_tests.exe",
                    platform_test_exe,
                    [crates_dir / "gfl-platform", crates_dir / "gfl-schema"],
                    "cargo test --locked --no-run -p gfl-platform --target x86_64-pc-windows-gnu",
                )
            )
        if "w3" in suites or "w7" in suites:
            checks.append(
                (
                    "goforlinux_desktop_lib_tests.exe",
                    tauri_test_exe,
                    [crates_dir, tauri_dir],
                    "cargo test --locked --release --no-run --manifest-path apps/desktop/src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --lib",
                )
            )
        stale_errs = verify_windows_artifacts_fresh(checks)
        if stale_errs:
            log("ERROR: Stale Windows binary artifact(s) detected (Article IV freshness guard):")
            for err in stale_errs:
                log(f"  - {err}")
            log("Pass --allow-stale only if intentionally re-testing older binaries.")
            return 2
    fedora_iso = Path(args.fedora_iso) if args.fedora_iso else (CACHE_ROOT / "iso" / "Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso")
    bazzite_iso = CACHE_ROOT / "iso" / "bazzite-stable-amd64.iso"
    bazzite_iso_size = bazzite_iso.stat().st_size if bazzite_iso.is_file() else 0
    bazzite_head_len = 4 * 1024 * 1024
    bazzite_tail_len = 16 * 1024 * 1024
    bazzite_togo = (
        Path(args.bazzite_togo)
        if args.bazzite_togo
        else (
            CACHE_ROOT / "togo-rc3" / "bazzite-kde.raw.zst"
            if (CACHE_ROOT / "togo-rc3" / "bazzite-kde.raw.zst").is_file()
            else CACHE_ROOT / "togo" / "gfl-togo-bazzite-kde-45-x86_64.raw.zst"
        )
    )

    routes: dict[str, tuple[Path, int, int]] = {
        "/bin/gfl.exe": (gfl_exe, 0, gfl_exe.stat().st_size),
    }
    if platform_test_exe:
        routes["/bin/gfl_platform_tests.exe"] = (platform_test_exe, 0, platform_test_exe.stat().st_size)
    if tauri_test_exe:
        routes["/bin/goforlinux_desktop_lib_tests.exe"] = (tauri_test_exe, 0, tauri_test_exe.stat().st_size)
    if wv2_loader_dll:
        routes["/bin/WebView2Loader.dll"] = (wv2_loader_dll, 0, wv2_loader_dll.stat().st_size)
    if args.installer:
        inst = Path(args.installer).resolve()
        routes["/bin/installer.exe"] = (inst, 0, inst.stat().st_size)
    if desktop_exe and desktop_exe.is_file():
        routes["/bin/goforlinux-desktop.exe"] = (desktop_exe, 0, desktop_exe.stat().st_size)
    if wv2_installer and wv2_installer.is_file():
        routes["/bin/webview2-setup.exe"] = (wv2_installer, 0, wv2_installer.stat().st_size)
    if "w4" in suites and bazzite_iso.is_file() and bazzite_iso_size > (bazzite_head_len + bazzite_tail_len):
        routes["/iso/bazzite.head"] = (bazzite_iso, 0, bazzite_head_len)
        routes["/iso/bazzite.tail"] = (bazzite_iso, bazzite_iso_size - bazzite_tail_len, bazzite_tail_len)
    if ("w5" in suites or "w8" in suites) and fedora_iso.is_file():
        routes["/iso/fedora.iso"] = (fedora_iso, 0, fedora_iso.stat().st_size)
    if ("w6" in suites or "w8" in suites) and bazzite_togo.is_file():
        total = bazzite_togo.stat().st_size
        half = (total // 2) & ~4095
        routes["/togo/bazzite.part00"] = (bazzite_togo, 0, half)
        routes["/togo/bazzite.part01"] = (bazzite_togo, half, total - half)

    artifact_srv = LocalArtifactServer(routes)
    artifact_srv.start()
    log(f"Started loopback-only artifact server on 127.0.0.1:{artifact_srv.port} ({len(routes)} routes)")

    results: dict[str, Any] = {
        "vm_spec": {"cpus": args.cpus, "ram_mb": args.ram_mb},
        "suites_requested": sorted(suites),
        "cases": {},
    }

    with tempfile.TemporaryDirectory(prefix="gfl-win10-test-") as td:
        tmp = Path(td)
        overlay = tmp / "win10-overlay.qcow2"
        ovmf_vars = tmp / "OVMF_VARS.fd"
        tpm_dir = tmp / "tpm-state"
        shutil.copy2(base_vars, ovmf_vars)
        shutil.copytree(base_tpm, tpm_dir)
        subprocess.run(
            ["qemu-img", "create", "-f", "qcow2", "-b", str(base_qcow2), "-F", "qcow2", str(overlay)],
            check=True,
            stdout=subprocess.DEVNULL,
        )

        # Create sparse virtual USB images
        usb_8g = tmp / "usb-w4-8g.raw"
        usb_hdd = tmp / "usb-w4-hdd32g.raw"
        usb_16g = tmp / "usb-w5-16g.raw"
        usb_ssd = tmp / "usb-w6-ssd36g.raw"
        with usb_8g.open("wb") as f:
            f.truncate(8_000_000_000)  # real decimal 8 GB USB stick
        with usb_hdd.open("wb") as f:
            f.truncate(32 * 1024 * 1024 * 1024)
        with usb_16g.open("wb") as f:
            f.truncate(16 * 1024 * 1024 * 1024)
        with usb_ssd.open("wb") as f:
            f.truncate(36 * 1024 * 1024 * 1024)

        usb_devs = [
            {"path": usb_8g, "kind": "usb-storage", "serial": "GFLUSB8G001"},
            {"path": usb_hdd, "kind": "usb-bot", "rotation_rate": 5400, "product": "USB_HDD_5400RPM", "serial": "GFLHDD32G01"},
            {"path": usb_16g, "kind": "usb-storage", "serial": "GFLUSB16G01"},
            {"path": usb_ssd, "kind": "usb-bot", "rotation_rate": 1, "product": "USB_SSD_NVME", "serial": "GFLSSD36G01"},
        ]

        # Prepare ephemeral SSH key for W6 Linux To-Go boot verification
        togo_ssh_key = tmp / "togo_id_ed25519"
        subprocess.run(
            ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(togo_ssh_key)],
            check=True,
        )
        togo_ssh_pub = (tmp / "togo_id_ed25519.pub").read_text(encoding="utf-8").strip()
        togo_pw = "GflWinTogo2026!"

        def boot_win_with_tunnel() -> tuple[WindowsVmSession, QmpClient, subprocess.Popen[bytes], int]:
            ssh_port = pick_free_port()
            vm = WindowsVmSession(
                disk_qcow2=overlay,
                ovmf_vars=ovmf_vars,
                tpm_state_dir=tpm_dir,
                ssh_port=ssh_port,
                qmp_sock=tmp / f"win10-{ssh_port}.qmp.sock",
                ram_mb=args.ram_mb,
                cpus=args.cpus,
                usb_devices=usb_devs,
                stderr_log=out_dir / "win10-test.qemu.stderr.log",
                ephemeral_cache=True,
            )
            qmp = vm.start()
            log(f"Booting offline Windows 10 overlay (2C2G={args.cpus}vCPU/{args.ram_mb}MiB, SSH 127.0.0.1:{ssh_port}, restrict=on)...")
            if not wait_for_win_ssh(
                ssh_port,
                key_path,
                timeout_secs=300,
                qmp=qmp,
                qemu_proc=vm.qemu_proc,
                stderr_log=out_dir / "win10-test.qemu.stderr.log",
            ):
                qmp.screendump_png(out_dir / "win10-boot-timeout.png")
                vm.cleanup()
                raise TimeoutError("Windows 10 overlay did not reach SSH within 300s")
            if not wait_for_desktop_explorer(ssh_port, key_path, timeout_secs=180):
                log("  WARNING: explorer.exe desktop shell wait timed out; proceeding anyway...")
            tunnel_cmd = ssh_base_args(ssh_port, key_path) + [
                "-N",
                "-o", "ExitOnForwardFailure=yes",
                "-R", f"127.0.0.1:{TUNNEL_REMOTE_PORT}:127.0.0.1:{artifact_srv.port}",
            ]
            tunnel = subprocess.Popen(tunnel_cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(2.0)
            return vm, qmp, tunnel, ssh_port

        vm: WindowsVmSession | None = None
        tunnel: subprocess.Popen[bytes] | None = None
        w5_did_flash = False
        w6_did_flash = False

        try:
            vm, qmp, tunnel, ssh_port = boot_win_with_tunnel()
            # Pull gfl.exe (and x64 WebView2Loader.dll for MinGW-built desktop binaries/tests) into C:\gfl-test\
            has_wv2_dll = "/bin/WebView2Loader.dll" in routes
            dl_gfl = win_ps(
                ssh_port,
                key_path,
                f"""
New-Item -ItemType Directory -Force -Path 'C:\\gfl-test' | Out-Null
Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/gfl.exe' -OutFile 'C:\\gfl-test\\gfl.exe'
if ({'$true' if has_wv2_dll else '$false'}) {{
  Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/WebView2Loader.dll' -OutFile 'C:\\gfl-test\\WebView2Loader.dll'
}}
& 'C:\\gfl-test\\gfl.exe' --version
""",
                timeout=90,
            )
            log(f"Uploaded gfl.exe into Win10: {dl_gfl.stdout.strip()}")

            # === W1: Strict Offline + Zero-Update Guard + 2C2G Telemetry ===
            if "w1" in suites:
                log("=== Running W1: Offline Network, Zero-Update Guard & 2C2G Guest Telemetry ===")
                r = win_ps(
                    ssh_port,
                    key_path,
                    f"""
$extBlocked = $false
try {{
  $tcp = New-Object System.Net.Sockets.TcpClient
  $ar = $tcp.BeginConnect('1.1.1.1', 443, $null, $null)
  if (-not $ar.AsyncWaitHandle.WaitOne(2500, $false) -or -not $tcp.Connected) {{ $extBlocked = $true }}
  $tcp.Close()
}} catch {{ $extBlocked = $true }}

$wuDnsBlocked = $false
try {{
  Invoke-WebRequest -UseBasicParsing -Uri 'http://download.windowsupdate.com/' -TimeoutSec 3 | Out-Null
}} catch {{ $wuDnsBlocked = $true }}

$tunnelOk = $false
try {{
  $resp = Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/health' -TimeoutSec 5
  if ($resp.StatusCode -eq 200) {{ $tunnelOk = $true }}
}} catch {{}}

$svcs = @{{}}
foreach ($s in @('wuauserv', 'UsoSvc', 'DoSvc', 'BITS', 'WaaSMedicSvc')) {{
  $startVal = (Get-ItemProperty -Path "HKLM:\\SYSTEM\\CurrentControlSet\\Services\\$s" -Name Start -ErrorAction SilentlyContinue).Start
  $status = (Get-Service -Name $s -ErrorAction SilentlyContinue).Status.ToString()
  $svcs[$s] = @{{ start = $startVal; status = $status }}
}}
$noAuto = (Get-ItemProperty -Path 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\WindowsUpdate\\AU' -Name NoAutoUpdate -ErrorAction SilentlyContinue).NoAutoUpdate
$uacLua = (Get-ItemProperty -Path 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System' -Name EnableLUA -ErrorAction SilentlyContinue).EnableLUA
$os = Get-CimInstance Win32_OperatingSystem
$wv2Ver = @(
  'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}',
  'HKLM:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}',
  'HKCU:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}'
) | ForEach-Object {{ (Get-ItemProperty -Path $_ -Name pv -ErrorAction SilentlyContinue).pv }} | Where-Object {{ $_ }} | Select-Object -First 1

@{{
  os_caption = $os.Caption
  os_build = $os.BuildNumber
  total_mem_mb = [math]::Round($os.TotalVisibleMemorySize / 1024, 1)
  free_mem_mb = [math]::Round($os.FreePhysicalMemory / 1024, 1)
  webview2_version = if ($wv2Ver) {{ [string]$wv2Ver }} else {{ '' }}
  external_tcp_blocked = $extBlocked
  wu_http_blocked = $wuDnsBlocked
  localhost_tunnel_ok = $tunnelOk
  no_auto_update = $noAuto
  uac_enable_lua = $uacLua
  services = $svcs
}} | ConvertTo-Json -Depth 4 -Compress
""",
                    timeout=45,
                )
                w1 = json.loads(r.stdout.strip().splitlines()[-1])
                svcs_ok = all(
                    w1["services"][s]["start"] == 4 and w1["services"][s]["status"] == "Stopped"
                    for s in ("wuauserv", "UsoSvc", "DoSvc", "BITS", "WaaSMedicSvc")
                )
                w1["ok"] = bool(
                    w1["external_tcp_blocked"]
                    and w1["wu_http_blocked"]
                    and w1["localhost_tunnel_ok"]
                    and w1["no_auto_update"] == 1
                    and w1["uac_enable_lua"] == 1
                    and svcs_ok
                )
                results["cases"]["w1"] = w1
                log(f"[{'PASS' if w1['ok'] else 'FAIL'}] W1: {json.dumps(w1, ensure_ascii=False)}")

            # === W2: Desktop App / NSIS Installer Interactive Launch & WebView2 Smoke ===
            if "w2" in suites:
                log("=== Running W2: Desktop Installer / GUI WebView2 Smoke ===")
                if "/bin/installer.exe" not in routes and "/bin/goforlinux-desktop.exe" not in routes:
                    results["cases"]["w2"] = {
                        "ok": True,
                        "skipped": True,
                        "reason": "No --installer or --desktop-exe provided",
                    }
                    log("[SKIP] W2: no desktop binary or installer provided")
                else:
                    use_inst = "/bin/installer.exe" in routes
                    has_wv2_setup = "/bin/webview2-setup.exe" in routes
                    r = win_ps(
                        ssh_port,
                        key_path,
                        f"""
$ErrorActionPreference = 'Stop'
$wv2Ver = @(
  'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}',
  'HKLM:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}',
  'HKCU:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}'
) | ForEach-Object {{ (Get-ItemProperty -Path $_ -Name pv -ErrorAction SilentlyContinue).pv }} | Where-Object {{ $_ }} | Select-Object -First 1

$wv2InstalledNow = $false
if (-not $wv2Ver -and {'$true' if has_wv2_setup else '$false'}) {{
  $wc = New-Object System.Net.WebClient
  $wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/webview2-setup.exe', 'C:\\gfl-test\\webview2-setup.exe')
  $pWv = Start-Process -FilePath 'C:\\gfl-test\\webview2-setup.exe' -ArgumentList '/silent','/install' -Wait -PassThru
  $wv2InstalledNow = ($pWv.ExitCode -eq 0)
  $wv2Ver = @(
    'HKLM:\\SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}',
    'HKLM:\\SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}'
  ) | ForEach-Object {{ (Get-ItemProperty -Path $_ -Name pv -ErrorAction SilentlyContinue).pv }} | Where-Object {{ $_ }} | Select-Object -First 1
}}

if ({'$true' if use_inst else '$false'}) {{
  Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/installer.exe' -OutFile 'C:\\gfl-test\\gfl-setup.exe'
  $p = Start-Process -FilePath 'C:\\gfl-test\\gfl-setup.exe' -ArgumentList '/S' -Wait -PassThru
  $instExit = $p.ExitCode
  $exe = @(
    'C:\\Program Files\\GoForLinux\\goforlinux-desktop.exe',
    'C:\\Users\\gfltest\\AppData\\Local\\GoForLinux\\goforlinux-desktop.exe',
    'C:\\Users\\gfltest\\AppData\\Local\\Programs\\GoForLinux\\goforlinux-desktop.exe'
  ) | Where-Object {{ Test-Path $_ }} | Select-Object -First 1
  if (-not $exe) {{
    $found = Get-ChildItem -Path 'C:\\Program Files','C:\\Users\\gfltest\\AppData\\Local' -Filter 'goforlinux-desktop.exe' -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found) {{ $exe = $found.FullName }}
  }}
}} else {{
  $instExit = 0
  $wc = New-Object System.Net.WebClient
  $wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/goforlinux-desktop.exe', 'C:\\gfl-test\\goforlinux-desktop.exe')
  $exe = 'C:\\gfl-test\\goforlinux-desktop.exe'
}}
if (-not $exe -or -not (Test-Path $exe)) {{ throw "goforlinux-desktop.exe not found (instExit=$instExit)" }}

# Launch inside interactive desktop Session 1 at Medium-IL via schtasks /IT
$taskName = 'GflLaunchDesktop'
cmd /c "schtasks /Delete /TN $taskName /F >nul 2>&1"
schtasks /Create /TN $taskName /TR "`"$exe`"" /SC ONCE /ST 23:59 /RU gfltest /RL LIMITED /IT /F | Out-Null
schtasks /Run /TN $taskName | Out-Null

$logPath = 'C:\\Users\\gfltest\\AppData\\Local\\GoForLinux\\logs\\goforlinux.log'
for ($i = 0; $i -lt 25; $i++) {{
  Start-Sleep -Seconds 1
  $wvCount = @(Get-Process -Name 'msedgewebview2' -ErrorAction SilentlyContinue).Count
  if ((Test-Path $logPath) -and $wvCount -ge 1) {{ break }}
}}
Start-Sleep -Seconds 10

$appProcs = @(Get-Process -Name 'goforlinux-desktop' -ErrorAction SilentlyContinue)
$wvProcs = @(Get-Process -Name 'msedgewebview2' -ErrorAction SilentlyContinue)
$logExists = Test-Path $logPath
$logTail = if ($logExists) {{ (Get-Content -Encoding UTF8 -Path $logPath -Tail 25) -join "`n" }} else {{ '' }}
$os = Get-CimInstance Win32_OperatingSystem

@{{
  installer_exit = $instExit
  exe_path = $exe
  webview2_version = if ($wv2Ver) {{ [string]$wv2Ver }} else {{ '' }}
  webview2_installed_offline = $wv2InstalledNow
  app_running = ($appProcs.Count -gt 0)
  webview2_count = $wvProcs.Count
  free_mem_mb = [math]::Round($os.FreePhysicalMemory / 1024, 1)
  log_exists = $logExists
  log_tail = $logTail
}} | ConvertTo-Json -Compress
""",
                        timeout=300,
                    )
                    w2_shot = out_dir / "win10-w2-desktop.png"
                    qmp.screendump_png(w2_shot)
                    try:
                        w2 = json.loads(r.stdout.strip().splitlines()[-1])
                    except Exception:
                        w2 = {"ok": False, "stdout": r.stdout, "stderr": r.stderr}
                    else:
                        w2["screenshot"] = str(w2_shot)
                        log_tail_l = w2.get("log_tail", "").lower()
                        w2["ok"] = bool(
                            w2.get("installer_exit") == 0
                            and w2.get("app_running")
                            and w2.get("webview2_count", 0) >= 1
                            and w2.get("log_exists")
                            and "goforlinux desktop" in log_tail_l
                            and "started" in log_tail_l
                        )
                    # Close desktop app cleanly after screenshot
                    win_ps(ssh_port, key_path, "Stop-Process -Name 'goforlinux-desktop' -Force -ErrorAction SilentlyContinue", timeout=20)
                    results["cases"]["w2"] = w2
                    log(f"[{'PASS' if w2.get('ok') else 'FAIL'}] W2: {json.dumps(w2, ensure_ascii=False)}")

            # === W3: Real Win32 Unit Tests (Named Pipe, Disk/Host/BitLocker, Logging, Medium-IL UAC mmc) ===
            if "w3" in suites:
                log("=== Running W3: Real Win32 Kernel Unit Tests & Medium-IL UAC open_disk_management ===")
                w3: dict[str, Any] = {}

                if "/bin/gfl_platform_tests.exe" in routes:
                    r = win_ps(
                        ssh_port,
                        key_path,
                        f"""
Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/gfl_platform_tests.exe' -OutFile 'C:\\gfl-test\\gfl_platform_tests.exe'
& 'C:\\gfl-test\\gfl_platform_tests.exe' --nocapture
exit $LASTEXITCODE
""",
                        timeout=120,
                    )
                    w3["gfl_platform_tests_ok"] = r.returncode == 0
                    w3["gfl_platform_tests_tail"] = (r.stdout + "\n" + r.stderr)[-800:]

                if "/bin/goforlinux_desktop_lib_tests.exe" in routes:
                    r = win_ps(
                        ssh_port,
                        key_path,
                        f"""
Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/goforlinux_desktop_lib_tests.exe' -OutFile 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe'
& 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe' --nocapture
exit $LASTEXITCODE
""",
                        timeout=120,
                    )
                    w3["desktop_lib_tests_ok"] = r.returncode == 0
                    w3["desktop_lib_tests_tail"] = (r.stdout + "\n" + r.stderr)[-1200:]

                # Real Windows 10 22H2 host-info --preflight (BitLocker SHGetPropertyStore, VMD, Fast Startup, Unallocated Space)
                r_pf = win_ps(ssh_port, key_path, "& 'C:\\gfl-test\\gfl.exe' host-info --preflight", timeout=60)
                w3["preflight_rc"] = r_pf.returncode
                try:
                    w3["preflight"] = json.loads(r_pf.stdout)
                except Exception:
                    w3["preflight_raw"] = (r_pf.stdout + "\n" + r_pf.stderr)[-600:]

                # Real Medium-IL UAC test:
                #   1) Prove direct CreateProcessW(mmc.exe) fails with Error 740 in Medium-IL
                #   2) Invoke our ACTUAL compiled Rust `commands::host::open_disk_management()` in
                #      Medium-IL Session 1 (`goforlinux_desktop_lib_tests.exe` with
                #      `GFL_RUN_INTERACTIVE_UAC_TEST=1`) and prove zero Error 740 + mmc/consent launch!
                r_uac = win_ps(
                    ssh_port,
                    key_path,
                    r"""
$probeScript = @'
$sys32 = "$env:SystemRoot\System32"
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$cpErr = 0
try {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = "$sys32\mmc.exe"
    $psi.Arguments = "`"$sys32\diskmgmt.msc`""
    $psi.UseShellExecute = $false
    [System.Diagnostics.Process]::Start($psi) | Out-Null
} catch [System.ComponentModel.Win32Exception] {
    $cpErr = $_.Exception.NativeErrorCode
} catch {
    if ($_.Exception.InnerException -is [System.ComponentModel.Win32Exception]) {
        $cpErr = $_.Exception.InnerException.NativeErrorCode
    } else {
        $cpErr = -1
    }
}

$env:GFL_RUN_INTERACTIVE_UAC_TEST = '1'
$rustOut = (& 'C:\gfl-test\goforlinux_desktop_lib_tests.exe' 'commands::host::tests::interactive_uac_open_disk_management_succeeds_in_medium_il' '--exact' '--nocapture' 2>&1 | ForEach-Object { "$_" }) -join "`n"
$rustRc = $LASTEXITCODE
Start-Sleep -Seconds 2
$mmcUp = (@(Get-Process -Name 'mmc' -ErrorAction SilentlyContinue).Count -gt 0)
@{
    medium_il = (-not $isAdmin)
    create_process_error = $cpErr
    rust_open_disk_management_rc = $rustRc
    rust_open_disk_management_ok = ($rustRc -eq 0)
    mmc_process_running = $mmcUp
    rust_output_tail = if ($rustOut.Length -gt 400) { $rustOut.Substring($rustOut.Length - 400) } else { $rustOut }
} | ConvertTo-Json -Compress | Set-Content -Path 'C:\gfl-test\uac-probe.json' -Encoding UTF8
'@
# Avoid blocking on Secure Desktop during automated probe: temporarily disable PromptOnSecureDesktop, restore after
$polPath = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
$origSd = (Get-ItemProperty -Path $polPath -Name PromptOnSecureDesktop -ErrorAction SilentlyContinue).PromptOnSecureDesktop
if ($null -eq $origSd) { $origSd = 1 }
Set-Content -Path 'C:\gfl-test\orig-sd.txt' -Value "$origSd" -Encoding Ascii
Set-ItemProperty -Path $polPath -Name PromptOnSecureDesktop -Type DWord -Value 0 -Force
[System.IO.File]::WriteAllText('C:\gfl-test\uac-probe.ps1', $probeScript, [System.Text.UTF8Encoding]::new($false))
Remove-Item -Force 'C:\gfl-test\uac-probe.json' -ErrorAction SilentlyContinue
Stop-Process -Name 'mmc' -Force -ErrorAction SilentlyContinue

schtasks /Delete /TN 'GflUacProbe' /F 2>$null | Out-Null
schtasks /Create /TN 'GflUacProbe' /TR 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\gfl-test\uac-probe.ps1' /SC ONCE /ST 23:59 /RU gfltest /RL LIMITED /IT /F | Out-Null
schtasks /Run /TN 'GflUacProbe' | Out-Null

# Wait up to 25s for real Rust open_disk_management() to spawn mmc.exe or UAC consent.exe
$consentSeen = $false
for ($i = 0; $i -lt 25; $i++) {
  Start-Sleep -Seconds 1
  if (@(Get-Process -Name 'consent' -ErrorAction SilentlyContinue).Count -gt 0) {
    $consentSeen = $true
    break
  }
  if (Test-Path 'C:\gfl-test\uac-probe.json') { break }
}
@{ consent_running = $consentSeen } | ConvertTo-Json -Compress
""",
                    timeout=90,
                )
                consent_info = json.loads(r_uac.stdout.strip().splitlines()[-1])
                time.sleep(1.5)
                qmp.screendump_png(out_dir / "win10-w3-uac-diskmgmt.png")
                # Dismiss UAC prompt with Esc via QMP if consent.exe appeared
                if consent_info.get("consent_running"):
                    qmp.send_key("esc")
                    time.sleep(1.5)
                    qmp.send_key("esc")
                r_uac_res = win_ps(
                    ssh_port,
                    key_path,
                    r"""
for ($i = 0; $i -lt 15; $i++) {
  if (Test-Path 'C:\gfl-test\uac-probe.json') { break }
  Start-Sleep -Seconds 1
}
$origSd = 1
if (Test-Path 'C:\gfl-test\orig-sd.txt') {
  $origSd = [int](Get-Content 'C:\gfl-test\orig-sd.txt' -Raw).Trim()
}
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name PromptOnSecureDesktop -Type DWord -Value $origSd -Force
$resJson = if (Test-Path 'C:\gfl-test\uac-probe.json') { Get-Content -Encoding UTF8 'C:\gfl-test\uac-probe.json' -Raw } else { '{}' }
Stop-Process -Name 'mmc' -Force -ErrorAction SilentlyContinue
$resJson
""",
                    timeout=35,
                )
                uac_probe = json.loads(r_uac_res.stdout.strip().splitlines()[-1])
                uac_probe["consent_dialog_triggered"] = consent_info["consent_running"]
                # Verify: (1) truly Medium-IL, (2) CreateProcessW hit Error 740, (3) real Rust open_disk_management()
                # succeeded cleanly (launching mmc.exe or triggering UAC consent without Error 740).
                uac_probe["ok"] = bool(
                    uac_probe.get("medium_il") is True
                    and uac_probe.get("create_process_error") == 740
                    and uac_probe.get("rust_open_disk_management_ok") is True
                    and (uac_probe.get("mmc_process_running") is True or uac_probe.get("consent_dialog_triggered") is True)
                )
                w3["uac_disk_management"] = uac_probe
                w3["ok"] = bool(
                    w3.get("gfl_platform_tests_ok", False)
                    and w3.get("desktop_lib_tests_ok", False)
                    and w3.get("preflight_rc") == 0
                    and uac_probe["ok"]
                )
                results["cases"]["w3"] = w3
                log(f"[{'PASS' if w3['ok'] else 'FAIL'}] W3: platform_ok={w3.get('gfl_platform_tests_ok')}, desktop_lib_ok={w3.get('desktop_lib_tests_ok')}, preflight_rc={w3.get('preflight_rc')}, uac={json.dumps(uac_probe)}")
                if not w3.get("gfl_platform_tests_ok", True):
                    log(f"  gfl_platform_tests_tail:\n{w3.get('gfl_platform_tests_tail', '')}")
                if not w3.get("desktop_lib_tests_ok", True):
                    log(f"  desktop_lib_tests_tail:\n{w3.get('desktop_lib_tests_tail', '')}")

            # Enumerate virtual USB disks inside Win10 (used by W4, W5, W6, W7)
            r_disks = win_ps(ssh_port, key_path, "& 'C:\\gfl-test\\gfl.exe' disks --include-fixed-usb", timeout=45)
            win_disks: list[dict[str, Any]] = json.loads(r_disks.stdout)
            log(f"Windows enumerated {len(win_disks)} virtual USB disk(s): " + ", ".join(f"{d['disk_id']}({d['size_bytes']//(10**9)}GB,ssd={d.get('is_ssd_like')})" for d in win_disks))

            def find_disk_by_size(disks: list[dict[str, Any]], target_bytes: int, tol_bytes: int = 500_000_000) -> dict[str, Any] | None:
                for d in disks:
                    if abs(int(d["size_bytes"]) - target_bytes) <= tol_bytes:
                        return d
                return None

            d_8g = find_disk_by_size(win_disks, 8_000_000_000)
            d_hdd = find_disk_by_size(win_disks, 32 * 1024 * 1024 * 1024)
            d_16g = find_disk_by_size(win_disks, 16 * 1024 * 1024 * 1024)
            d_ssd = find_disk_by_size(win_disks, 36 * 1024 * 1024 * 1024)

            # === W4: Virtual USB Enumeration & Guardrails ===
            if "w4" in suites:
                log("=== Running W4: Virtual USB Enumeration, 8 GB Bazzite Guardrail & HDD SSD-Classification ===")
                w4: dict[str, Any] = {
                    "disk_count": len(win_disks),
                    "disk_8g": d_8g,
                    "disk_hdd32g": d_hdd,
                    "disk_16g": d_16g,
                    "disk_ssd36g": d_ssd,
                }
                # Confirm 8 GB drive fails REAL capacity gate for 7.91 GB Bazzite ISO (DualEspIso9660 needs > 8.0 GB).
                # Splice real 4 MiB head + 16 MiB tail of bazzite-stable-amd64.iso into an NTFS sparse file so
                # ISO9660 / UEFI / kernel / grub.cfg validation all pass and the actual disk-size guardrail fires!
                cap_rejected = False
                cap_msg = ""
                if d_8g and "/iso/bazzite.head" in routes:
                    r_cap = win_ps(
                        ssh_port,
                        key_path,
                        f"""
& 'C:\\gfl-test\\gfl.exe' init-intent --distro bazzite-kde --user gflwin --password '{togo_pw}' --out 'C:\\gfl-test\\baz-intent.json'
$wc = New-Object System.Net.WebClient
$wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/iso/bazzite.head', 'C:\\gfl-test\\baz.head')
$wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/iso/bazzite.tail', 'C:\\gfl-test\\baz.tail')
$isoPath = 'C:\\gfl-test\\bazzite-sparse.iso'
Remove-Item -Force $isoPath -ErrorAction SilentlyContinue
fsutil file createnew $isoPath {bazzite_iso_size} | Out-Null
fsutil sparse setflag $isoPath | Out-Null
fsutil sparse setrange $isoPath 0 {bazzite_iso_size} | Out-Null
$fs = [System.IO.File]::Open($isoPath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Write)
try {{
  $hb = [System.IO.File]::ReadAllBytes('C:\\gfl-test\\baz.head')
  $fs.Seek(0, [System.IO.SeekOrigin]::Begin) | Out-Null
  $fs.Write($hb, 0, $hb.Length)
  $tb = [System.IO.File]::ReadAllBytes('C:\\gfl-test\\baz.tail')
  $fs.Seek({bazzite_iso_size - bazzite_tail_len}, [System.IO.SeekOrigin]::Begin) | Out-Null
  $fs.Write($tb, 0, $tb.Length)
}} finally {{
  $fs.Close()
}}
$outLines = & 'C:\\gfl-test\\gfl.exe' flash-usb --intent 'C:\\gfl-test\\baz-intent.json' --iso $isoPath --disk '{d_8g['disk_id']}' --yes 2>&1 | ForEach-Object {{ "$_" }}
$rc = $LASTEXITCODE
$outLines | ForEach-Object {{ Write-Output $_ }}
Remove-Item -Force $isoPath, 'C:\\gfl-test\\baz.head', 'C:\\gfl-test\\baz.tail' -ErrorAction SilentlyContinue
exit $rc
""",
                        timeout=90,
                    )
                    cap_msg = "\n".join(
                        ln for ln in r_cap.stdout.splitlines() if ln.strip()
                    ) or (r_cap.stderr.strip())
                    low = cap_msg.lower()
                    cap_rejected = (
                        r_cap.returncode != 0
                        and ("not a usable iso" not in low)
                        and any(tok in low for tok in ("too small", "insufficient", "capacity", "space", "need", "fit", "larger"))
                    )
                w4["bazzite_8g_rejected"] = cap_rejected
                w4["bazzite_8g_error"] = cap_msg[-500:]
                hdd_not_ssd = (d_hdd is not None) and (d_hdd.get("is_ssd_like") is not True)
                w4["hdd_not_misclassified_ssd"] = hdd_not_ssd
                w4["ok"] = bool(
                    d_8g is not None
                    and d_hdd is not None
                    and d_16g is not None
                    and d_ssd is not None
                    and hdd_not_ssd
                    and cap_rejected
                )
                results["cases"]["w4"] = w4
                log(f"[{'PASS' if w4['ok'] else 'FAIL'}] W4: found_all_4={all(x is not None for x in (d_8g, d_hdd, d_16g, d_ssd))}, hdd_not_ssd={hdd_not_ssd}, bazzite_8g_rejected={cap_rejected}")

            # === W5 (Part 1): Flash real Fedora KDE 45 ISO inside Windows 10 ===
            if "w5" in suites and d_16g is not None:
                log(f"=== Running W5 (Win10 side): Stream Fedora 45 ISO & flash-usb onto {d_16g['disk_id']} ===")
                t_w5 = time.monotonic()
                r_w5 = win_ps(
                    ssh_port,
                    key_path,
                    f"""
$ErrorActionPreference = 'Stop'
$wc = New-Object System.Net.WebClient
$wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/iso/fedora.iso', 'C:\\gfl-test\\fedora45.iso')
$ErrorActionPreference = 'Continue'
& 'C:\\gfl-test\\gfl.exe' init-intent --distro fedora-kde-45 --region cn --user gflwin --password '{togo_pw}' --out 'C:\\gfl-test\\fedora-intent.json'
if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}
& 'C:\\gfl-test\\gfl.exe' flash-usb --intent 'C:\\gfl-test\\fedora-intent.json' --iso 'C:\\gfl-test\\fedora45.iso' --disk '{d_16g['disk_id']}' --yes
$flashRc = $LASTEXITCODE
Remove-Item -Force 'C:\\gfl-test\\fedora45.iso' -ErrorAction SilentlyContinue
exit $flashRc
""",
                    timeout=1200,
                )
                w5_out = (r_w5.stdout + "\n" + r_w5.stderr)
                w5_did_flash = (r_w5.returncode == 0) and ("Flashed & verified" in w5_out)
                results["cases"]["w5"] = {
                    "win_flash_ok": w5_did_flash,
                    "win_flash_secs": round(time.monotonic() - t_w5, 1),
                    "win_tail": (r_w5.stdout + "\n" + r_w5.stderr)[-800:],
                    "ok": False,
                }
                log(f"[{'OK' if w5_did_flash else 'FAIL'}] W5 Win10 flash ({results['cases']['w5']['win_flash_secs']}s)")

            # === W6 (Part 1): Split-Part Bazzite To-Go from C:\测试用户\下载\ + Cancel + Full Flash ===
            if "w6" in suites and d_ssd is not None:
                log(f"=== Running W6 (Win10 side): Split-part Bazzite To-Go from C:\\测试用户\\下载\\ onto {d_ssd['disk_id']} ===")
                t_w6 = time.monotonic()
                # Build exact To-Go intent JSON matching our Linux verification SSH key
                togo_intent_json = json.dumps(
                    {
                        "schema_version": 1,
                        "target": {"distro_id": "bazzite-kde", "safety_mode": "interactive_storage", "include_live_entry": True},
                        "identity": {
                            "display_name": "测试用户",
                            "username": "gflgate",
                            "password_sha512": "",  # filled inside Win10 by gfl.exe hash-password
                            "hostname": "gfl-win10-togo",
                            "auto_login": False,
                            "ssh_authorized_keys": [togo_ssh_pub],
                            "enable_ssh_server": True,
                        },
                        "localization": {
                            "locale": "zh_CN.UTF-8",
                            "timezone": "Asia/Shanghai",
                            "keyboard_layout": "us",
                            "region_profile": "cn",
                        },
                        "network": {"wifi": None, "proxy": {"mode": "none"}},
                        "mirrors": {},
                        "experience": {
                            "ime_preset": "pinyin",
                            "cjk_font_tuning": True,
                            "multimedia_codecs": False,
                            "auto_gpu_driver": False,
                            "gaming_ready": True,
                            "windows_like_desktop": False,
                            "dev_toolchain": False,
                            "container_runtime": "none",
                        },
                        "software": {"preset_ids": [], "curated_ids": [], "flatpak_ids": []},
                        "output": {"mode": "linux_to_go"},
                    },
                    ensure_ascii=False,
                )
                intent_b64 = base64.b64encode(togo_intent_json.encode("utf-8")).decode("ascii")
                r_w6 = win_ps(
                    ssh_port,
                    key_path,
                    f"""
$ErrorActionPreference = 'Stop'
$ErrorActionPreference = 'Continue'
$pwHash = (& 'C:\\gfl-test\\gfl.exe' hash-password --password '{togo_pw}').Trim()
if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}
$ErrorActionPreference = 'Stop'
$intentJson = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('{intent_b64}'))
$obj = $intentJson | ConvertFrom-Json
$obj.identity.password_sha512 = $pwHash
$finalJson = $obj | ConvertTo-Json -Depth 10
[System.IO.File]::WriteAllText('C:\\gfl-test\\bazzite-togo-intent.json', $finalJson, [System.Text.UTF8Encoding]::new($false))

$cjkDir = 'C:\\测试用户\\下载'
New-Item -ItemType Directory -Force -Path $cjkDir | Out-Null
$part0 = Join-Path $cjkDir 'gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00'
$part1 = Join-Path $cjkDir 'gfl-togo-bazzite-kde-45-x86_64.raw.zst.part01'
$wc = New-Object System.Net.WebClient
$wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/togo/bazzite.part00', $part0)
$wc.DownloadFile('http://127.0.0.1:{TUNNEL_REMOTE_PORT}/togo/bazzite.part01', $part1)

$ErrorActionPreference = 'Continue'
# Mid-flash cancellation smoke: spawn flash-togo, confirm it is actively running after 4s,
# terminate cleanly, confirm zero lingering gfl.exe locks, and verify full flash succeeds immediately.
$cancelProc = Start-Process -FilePath 'C:\\gfl-test\\gfl.exe' -ArgumentList @('flash-togo','--intent','C:\\gfl-test\\bazzite-togo-intent.json','--image',$part0,'--disk','{d_ssd['disk_id']}','--allow-fixed-usb','--skip-speed-gate','--yes') -PassThru -NoNewWindow
Start-Sleep -Seconds 4
$cancelWasRunning = (-not $cancelProc.HasExited)
$cancelExited = $false
if ($cancelWasRunning) {{
  Stop-Process -Id $cancelProc.Id -Force -ErrorAction SilentlyContinue
  $cancelExited = $cancelProc.WaitForExit(5000)
}}
Start-Sleep -Seconds 2
$lingeringGfl = @(Get-Process -Name 'gfl' -ErrorAction SilentlyContinue).Count
Write-Output ("GFL_CANCEL_TELEMETRY=" + (@{{
  cancel_was_running = $cancelWasRunning
  cancel_exited_cleanly = ($cancelExited -and ($lingeringGfl -eq 0))
  lingering_gfl_procs = $lingeringGfl
}} | ConvertTo-Json -Compress))

# Full streaming split-part flash from CJK path!
& 'C:\\gfl-test\\gfl.exe' flash-togo --intent 'C:\\gfl-test\\bazzite-togo-intent.json' --image $part0 --disk '{d_ssd['disk_id']}' --allow-fixed-usb --skip-speed-gate --yes
$flashRc = $LASTEXITCODE
Remove-Item -Force $part0, $part1 -ErrorAction SilentlyContinue
if ($flashRc -ne 0) {{ exit $flashRc }}
& 'C:\\gfl-test\\gfl.exe' verify-usb --disk '{d_ssd['disk_id']}' --allow-fixed-usb --json
exit $LASTEXITCODE
""",
                    timeout=1800,
                )
                cancel_tele: dict[str, Any] = {
                    "cancel_was_running": False,
                    "cancel_exited_cleanly": False,
                }
                for ln in r_w6.stdout.splitlines():
                    if ln.startswith("GFL_CANCEL_TELEMETRY="):
                        try:
                            cancel_tele = json.loads(ln.split("=", 1)[1])
                        except Exception:
                            pass
                cancel_ok = bool(
                    cancel_tele.get("cancel_was_running")
                    and cancel_tele.get("cancel_exited_cleanly")
                )
                w6_did_flash = (r_w6.returncode == 0) and cancel_ok
                results["cases"]["w6"] = {
                    "win_flash_ok": w6_did_flash,
                    "win_flash_secs": round(time.monotonic() - t_w6, 1),
                    "cancel": cancel_tele,
                    "cancel_ok": cancel_ok,
                    "win_tail": (r_w6.stdout + "\n" + r_w6.stderr)[-800:],
                    "ok": False,
                }
                log(f"[{'OK' if w6_did_flash else 'FAIL'}] W6 Win10 CJK split-part flash ({results['cases']['w6']['win_flash_secs']}s, cancel_ok={cancel_ok})")

            # === W8 (Part 1): Real Medium-IL Desktop GUI + Real UAC -> Fedora USB & Bazzite To-Go ===
            w8_win: dict[str, Any] | None = None
            if "w8" in suites and d_16g is not None and d_ssd is not None:
                import win_gui_uac_e2e as w8mod

                w8_win = w8mod.run_w8_windows_side(
                    ssh_port=ssh_port,
                    key_path=key_path,
                    tunnel_port=TUNNEL_REMOTE_PORT,
                    qmp=qmp,
                    d_16g=d_16g,
                    d_ssd=d_ssd,
                    togo_pw=togo_pw,
                    togo_ssh_pub=togo_ssh_pub,
                    out_dir=out_dir,
                    win_ps=win_ps,
                    ssh_base_args=ssh_base_args,
                    pick_free_port=pick_free_port,
                    log=log,
                )
                results["cases"]["w8"] = {"win_side": w8_win, "ok": False}

            # === Shutdown Windows 10 before booting Linux Secure Boot VM (memory discipline!) ===
            log("Shutting down Windows 10 VM cleanly before launching 2nd Linux OVMF Secure Boot VM (memory discipline)...")
            if tunnel and tunnel.poll() is None:
                tunnel.terminate()
                tunnel.wait(timeout=5)
                tunnel = None
            vm.stop_gracefully(key_path=key_path, timeout=90)
            vm = None

            # === W5 (Part 2): Boot Windows-flashed Fedora 45 USB in 2nd Linux OVMF Secure Boot KVM VM ===
            if "w5" in suites and w5_did_flash:
                log("=== Running W5 (Linux Secure Boot VM): Boot Windows-flashed Fedora KDE 45 USB ===")
                w5_linux = verify_w5_linux_secure_boot(usb_16g, out_dir / "win10-w5-fedora-secureboot.png")
                results["cases"]["w5"].update(w5_linux)
                results["cases"]["w5"]["ok"] = bool(w5_did_flash and w5_linux["ok"])
                log(f"[{'PASS' if results['cases']['w5']['ok'] else 'FAIL'}] W5: {json.dumps(w5_linux)}")

            # === W6 (Part 2): Boot Windows-flashed Bazzite To-Go SSD in 2nd Linux OVMF Secure Boot KVM VM ===
            if "w6" in suites and w6_did_flash:
                log("=== Running W6 (Linux Secure Boot VM): Boot #1 -> #2 Windows-flashed Bazzite To-Go ===")
                w6_linux = verify_w6_linux_togo_boot(
                    usb_ssd,
                    togo_ssh_key,
                    togo_pw,
                    out_dir / "win10-w6-bazzite-boot1.png",
                    out_dir / "win10-w6-bazzite-boot2.png",
                )
                results["cases"]["w6"].update(w6_linux)
                results["cases"]["w6"]["ok"] = bool(w6_did_flash and w6_linux["ok"])
                log(f"[{'PASS' if results['cases']['w6']['ok'] else 'FAIL'}] W6: ok={results['cases']['w6']['ok']}, sb={w6_linux.get('secure_boot_enabled')}, selinux={w6_linux.get('selinux')}, root_gib={w6_linux.get('root_gib')}, locale={w6_linux.get('locale_conf')}")

            # === W8 (Part 2): Boot BOTH Windows-GUI-flashed drives in 2nd Linux OVMF Secure Boot VM ===
            if "w8" in suites and w8_win is not None:
                import win_gui_uac_e2e as w8mod

                w8_case = results["cases"]["w8"]
                w8_usb_ok = False
                w8_togo_ok = False
                if w8_win.get("usb_flash", {}).get("ok"):
                    log("=== Running W8 (Linux Secure Boot VM): Inspect & Boot Windows-GUI-flashed Fedora KDE 45 USB ===")
                    fed_overlays = w8mod.inspect_flashed_fedora_usb_overlays(usb_16g)
                    fed_boot = verify_w5_linux_secure_boot(usb_16g, out_dir / "win10-w8-fedora-grub.png")
                    w8_case["fedora_usb_overlays"] = fed_overlays
                    w8_case["fedora_usb_boot"] = fed_boot
                    w8_usb_ok = bool(fed_overlays.get("ok") and fed_boot.get("ok"))
                    log(f"[{'PASS' if w8_usb_ok else 'FAIL'}] W8-Fedora-USB: overlays_ok={fed_overlays.get('ok')}, boot_ok={fed_boot.get('ok')}")
                if w8_win.get("togo_flash", {}).get("ok"):
                    log("=== Running W8 (Linux Secure Boot VM): Boot #1 -> #2 Windows-GUI-flashed Bazzite To-Go ===")
                    vfk = _load_verify_fast_kvm()
                    baz_boot = w8mod.verify_w8_bazzite_gui_expectations(
                        togo_img=usb_ssd,
                        ssh_key=togo_ssh_key,
                        pw_plain=togo_pw,
                        shot_boot1=out_dir / "win10-w8-bazzite-boot1.png",
                        shot_boot2=out_dir / "win10-w8-bazzite-boot2.png",
                        vfk=vfk,
                        find_host_gfl=find_host_gfl,
                        pick_free_port=pick_free_port,
                        ovmf_sb_code=OVMF_SB_CODE,
                        ovmf_sb_vars=OVMF_SB_VARS,
                        qmp_cls=QmpClient,
                        log=log,
                    )
                    w8_case["bazzite_togo_boot"] = baz_boot
                    w8_togo_ok = bool(baz_boot.get("ok"))
                    log(
                        f"[{'PASS' if w8_togo_ok else 'FAIL'}] W8-Bazzite-ToGo: ok={w8_togo_ok}, "
                        f"hostname={baz_boot.get('hostname')}, locale={baz_boot.get('locale_conf')}, "
                        f"proxy_clean={baz_boot.get('plan_secrets_proxy_clean')}, env_absent={baz_boot.get('env_proxy_file_absent')}, "
                        f"kwinrc={baz_boot.get('kwinrc_fcitx5_ok')}, fcitx={baz_boot.get('fcitx5_profile_pinyin_ok')}, "
                        f"ann_seen={baz_boot.get('bazzite_announcement_seen_ok')}"
                    )
                w8_case["ok"] = bool(w8_win.get("ok") and w8_usb_ok and w8_togo_ok)
                log(f"[{'PASS' if w8_case['ok'] else 'FAIL'}] W8 OVERALL")

            # === W7: USB Restore (incl. NTFS & Multi-Partition Transitions), Diagnostics Bundle Export & Log Redaction ===
            if "w7" in suites:
                log("=== Running W7: Windows restore-usb (FAT32/exFAT + NTFS/2-Part Stress), Diagnostic Bundle Export & Log Redaction ===")
                vm, qmp, tunnel, ssh_port = boot_win_with_tunnel()
                # Ensure desktop lib test exe is available even if `--suite w7` is invoked standalone
                if "/bin/goforlinux_desktop_lib_tests.exe" in routes:
                    win_ps(
                        ssh_port,
                        key_path,
                        f"""
if (-not (Test-Path 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe')) {{
  Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:{TUNNEL_REMOTE_PORT}/bin/goforlinux_desktop_lib_tests.exe' -OutFile 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe'
}}
""",
                        timeout=120,
                    )
                # Re-enumerate disks after reboot because USB PhysicalDrive numbering is not guaranteed stable across boots!
                r_disks_w7 = win_ps(ssh_port, key_path, "& 'C:\\gfl-test\\gfl.exe' disks --include-fixed-usb", timeout=45)
                w7_disks: list[dict[str, Any]] = json.loads(r_disks_w7.stdout)
                d_16g_w7 = find_disk_by_size(w7_disks, 16 * 1024 * 1024 * 1024)
                d_ssd_w7 = find_disk_by_size(w7_disks, 36 * 1024 * 1024 * 1024)
                if d_16g_w7 is None:
                    raise RuntimeError(f"Could not find 16 GiB USB disk after W7 reboot: {w7_disks}")
                target_disk = d_16g_w7["disk_id"]
                target_num = int(d_16g_w7["disk_number"])
                exfat_disk = d_ssd_w7["disk_id"] if d_ssd_w7 else ""
                exfat_num = int(d_ssd_w7["disk_number"]) if d_ssd_w7 else -1
                log(f"  W7 re-enumerated 16 GiB target -> {target_disk}, 36 GiB exFAT target -> {exfat_disk or 'none'}")
                w2_ran = "w2" in suites
                r_w7 = win_ps(
                    ssh_port,
                    key_path,
                    f"""
$ErrorActionPreference = 'Continue'
# 1. Restore flashed Fedora (16 GiB) -> FAT32 and Bazzite To-Go (36 GiB) -> exFAT
& 'C:\\gfl-test\\gfl.exe' restore-usb --disk '{target_disk}' --label 'GFL_RESTORE' --yes
if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}
if ('{exfat_disk}' -ne '') {{
  & 'C:\\gfl-test\\gfl.exe' restore-usb --disk '{exfat_disk}' --allow-fixed-usb --label 'GFL_EXFAT' --yes
  if ($LASTEXITCODE -ne 0) {{ exit $LASTEXITCODE }}
}}
Start-Sleep -Seconds 3

# 2. Extra Win10 partition-state stress transitions (verifies raw write without IOCTL_DISK_CREATE_DISK(RAW)):
#    (a) Mounted Windows NTFS -> restore-usb (FAT32) without reboot
$ntfsTransitionOk = $false
try {{
  Clear-Disk -Number {target_num} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue
  Initialize-Disk -Number {target_num} -PartitionStyle GPT -ErrorAction SilentlyContinue
  $pNtfs = New-Partition -DiskNumber {target_num} -UseMaximumSize
  Format-Volume -Partition $pNtfs -FileSystem NTFS -NewFileSystemLabel 'WIN_NTFS' -Confirm:$false | Out-Null
  Add-PartitionAccessPath -DiskNumber {target_num} -PartitionNumber $pNtfs.PartitionNumber -AssignDriveLetter
  Start-Sleep -Seconds 2
  & 'C:\\gfl-test\\gfl.exe' restore-usb --disk '{target_disk}' --label 'GFL_RESTORE' --yes
  $ntfsTransitionOk = ($LASTEXITCODE -eq 0)
}} catch {{
  $ntfsTransitionOk = $false
}}

#    (b) Mounted 2-partition GPT (FAT32 + NTFS) -> restore-usb (exFAT) without reboot
$twoPartTransitionOk = ('{exfat_disk}' -eq '')
if ('{exfat_disk}' -ne '') {{
  try {{
    Clear-Disk -Number {exfat_num} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue
    Initialize-Disk -Number {exfat_num} -PartitionStyle GPT -ErrorAction SilentlyContinue
    $p1 = New-Partition -DiskNumber {exfat_num} -Size 2GB
    Format-Volume -Partition $p1 -FileSystem FAT32 -NewFileSystemLabel 'PART_ONE' -Confirm:$false | Out-Null
    Add-PartitionAccessPath -DiskNumber {exfat_num} -PartitionNumber $p1.PartitionNumber -AssignDriveLetter
    $p2 = New-Partition -DiskNumber {exfat_num} -UseMaximumSize
    Format-Volume -Partition $p2 -FileSystem NTFS -NewFileSystemLabel 'PART_TWO' -Confirm:$false | Out-Null
    Add-PartitionAccessPath -DiskNumber {exfat_num} -PartitionNumber $p2.PartitionNumber -AssignDriveLetter
    Start-Sleep -Seconds 2
    & 'C:\\gfl-test\\gfl.exe' restore-usb --disk '{exfat_disk}' --allow-fixed-usb --label 'GFL_EXFAT' --yes
    $twoPartTransitionOk = ($LASTEXITCODE -eq 0)
  }} catch {{
    $twoPartTransitionOk = $false
  }}
}}

Start-Sleep -Seconds 4
$vol = Get-Volume -FileSystemLabel 'GFL_RESTORE' -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $vol) {{
  Update-HostStorageCache
  Start-Sleep -Seconds 3
  $vol = Get-Volume -FileSystemLabel 'GFL_RESTORE' -ErrorAction SilentlyContinue | Select-Object -First 1
}}
$writeOk = $false
$driveLetter = ''
if ($vol -and $vol.DriveLetter) {{
  $driveLetter = "$($vol.DriveLetter):"
  $probeFile = "$driveLetter\\gfl-restore-probe.txt"
  [System.IO.File]::WriteAllText($probeFile, 'RESTORE_OK_2026', [System.Text.UTF8Encoding]::new($false))
  $readBack = [System.IO.File]::ReadAllText($probeFile)
  $writeOk = ($readBack -eq 'RESTORE_OK_2026')
}}

$exVol = if ('{exfat_disk}' -ne '') {{ Get-Volume -FileSystemLabel 'GFL_EXFAT' -ErrorAction SilentlyContinue | Select-Object -First 1 }} else {{ $null }}
if ('{exfat_disk}' -ne '' -and (-not $exVol -or -not $exVol.DriveLetter)) {{
  Update-HostStorageCache
  Start-Sleep -Seconds 3
  $exVol = Get-Volume -FileSystemLabel 'GFL_EXFAT' -ErrorAction SilentlyContinue | Select-Object -First 1
}}
$exWriteOk = $false
$exLetter = ''
if ($exVol -and $exVol.DriveLetter) {{
  $exLetter = "$($exVol.DriveLetter):"
  $exProbe = "$exLetter\\gfl-exfat-probe.txt"
  [System.IO.File]::WriteAllText($exProbe, 'EXFAT_OK_2026', [System.Text.UTF8Encoding]::new($false))
  $exWriteOk = ([System.IO.File]::ReadAllText($exProbe) -eq 'EXFAT_OK_2026')
}}

$logPath = 'C:\\Users\\gfltest\\AppData\\Local\\GoForLinux\\logs\\goforlinux.log'
$logExists = Test-Path $logPath
$logLeak = $false
if ($logExists) {{
  $content = Get-Content -Encoding UTF8 -Path $logPath -Raw -ErrorAction SilentlyContinue
  if ($content -match '{re.escape(togo_pw)}|\\$6\\$rounds=') {{ $logLeak = $true }}
}}

# 3. Export real redacted diagnostic bundle on Windows 10 via our Rust export_diagnostic_bundle()
$diagPath = 'C:\\gfl-test\\win10-diagnostic-bundle.json'
Remove-Item -Force $diagPath -ErrorAction SilentlyContinue
$diagOk = $false
$diagBytes = 0
$diagUsbCount = 0
$diagHasLogTail = $false
$diagLeak = $false
if (Test-Path 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe') {{
  $env:GFL_TEST_DIAG_EXPORT_PATH = $diagPath
  & 'C:\\gfl-test\\goforlinux_desktop_lib_tests.exe' 'commands::host::tests::export_diagnostic_bundle_writes_valid_redacted_file_with_real_host_probe' '--exact' '--nocapture' | Out-Null
  $diagRc = $LASTEXITCODE
  Remove-Item Env:GFL_TEST_DIAG_EXPORT_PATH -ErrorAction SilentlyContinue
  if ($diagRc -eq 0 -and (Test-Path $diagPath)) {{
    $diagRaw = Get-Content -Encoding UTF8 -Path $diagPath -Raw
    $diagBytes = [System.Text.Encoding]::UTF8.GetByteCount($diagRaw)
    $diagObj = $diagRaw | ConvertFrom-Json
    $diagUsbCount = @($diagObj.usb_disks).Count
    $diagHasLogTail = ($diagObj.log_tail -match 'GoForLinux desktop application started')
    if ($diagRaw -match '{re.escape(togo_pw)}|DiagProxySecret42|DiagPlainPassword99!|DiagWifiPsk77!|\\$6\\$rounds=') {{
      $diagLeak = $true
    }}
    $diagOk = (
      $diagObj.schema_version -eq 1 -and
      $diagObj.host.os -eq 'windows' -and
      $null -ne $diagObj.preflight -and
      $diagUsbCount -ge 4 -and
      (-not $diagLeak) -and
      ((-not {'$true' if w2_ran else '$false'}) -or $diagHasLogTail)
    )
  }}
}}

# Open File Explorer -> This PC in interactive Session 1 so the screenshot visibly shows restored drives
schtasks /Delete /TN 'GflShowDrives' /F 2>$null | Out-Null
schtasks /Create /TN 'GflShowDrives' /TR 'explorer.exe shell:MyComputerFolder' /SC ONCE /ST 23:59 /RU gfltest /RL LIMITED /IT /F | Out-Null
schtasks /Run /TN 'GflShowDrives' | Out-Null
Start-Sleep -Seconds 4

@{{
  target_disk = '{target_disk}'
  restored_label = if ($vol) {{ $vol.FileSystemLabel }} else {{ '' }}
  filesystem = if ($vol) {{ [string]$vol.FileSystem }} else {{ '' }}
  size_bytes = if ($vol) {{ [int64]$vol.Size }} else {{ 0 }}
  drive_letter = $driveLetter
  write_read_ok = $writeOk
  ntfs_to_fat32_ok = $ntfsTransitionOk
  exfat_target_disk = '{exfat_disk}'
  exfat_label = if ($exVol) {{ $exVol.FileSystemLabel }} else {{ '' }}
  exfat_filesystem = if ($exVol) {{ [string]$exVol.FileSystem }} else {{ '' }}
  exfat_size_bytes = if ($exVol) {{ [int64]$exVol.Size }} else {{ 0 }}
  exfat_drive_letter = $exLetter
  exfat_write_read_ok = $exWriteOk
  two_part_gpt_to_exfat_ok = $twoPartTransitionOk
  log_exists = $logExists
  log_secret_leak = $logLeak
  diagnostic_bundle_ok = $diagOk
  diagnostic_bundle_bytes = $diagBytes
  diagnostic_bundle_usb_count = $diagUsbCount
  diagnostic_bundle_has_log_tail = $diagHasLogTail
  diagnostic_bundle_secret_leak = $diagLeak
}} | ConvertTo-Json -Compress
""",
                    timeout=240,
                )
                qmp.screendump_png(out_dir / "win10-w7-restored-usb.png")
                lines_w7 = [ln for ln in r_w7.stdout.strip().splitlines() if ln.strip()]
                if r_w7.returncode != 0 or not lines_w7:
                    w7 = {
                        "ok": False,
                        "returncode": r_w7.returncode,
                        "stdout": r_w7.stdout[-1200:],
                        "stderr": r_w7.stderr[-1200:],
                        "screenshot": str(out_dir / "win10-w7-restored-usb.png"),
                    }
                else:
                    w7 = json.loads(lines_w7[-1])
                    w7["screenshot"] = str(out_dir / "win10-w7-restored-usb.png")
                    exfat_ok = (not exfat_disk) or (
                        w7["exfat_label"] == "GFL_EXFAT"
                        and w7["exfat_filesystem"].lower() == "exfat"
                        and w7["exfat_size_bytes"] >= 35 * 1024 * 1024 * 1024
                        and w7["exfat_write_read_ok"]
                        and w7["two_part_gpt_to_exfat_ok"]
                    )
                    log_ok = (not w2_ran) or (w7["log_exists"] and not w7["log_secret_leak"])
                    w7["ok"] = bool(
                        w7["restored_label"] == "GFL_RESTORE"
                        and w7["filesystem"].lower() in ("exfat", "fat32")
                        and w7["size_bytes"] >= 15 * 1024 * 1024 * 1024
                        and w7["write_read_ok"]
                        and w7["ntfs_to_fat32_ok"]
                        and exfat_ok
                        and log_ok
                        and w7["diagnostic_bundle_ok"]
                    )
                results["cases"]["w7"] = w7
                log(f"[{'PASS' if w7['ok'] else 'FAIL'}] W7: {json.dumps(w7)}")
        finally:
            if tunnel and tunnel.poll() is None:
                tunnel.terminate()
                try:
                    tunnel.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    tunnel.kill()
            if vm is not None:
                vm.stop_gracefully(key_path=key_path, timeout=60)
            artifact_srv.stop()

    all_ok = all(bool(v.get("ok")) for v in results["cases"].values()) and len(results["cases"]) > 0
    results["ok"] = all_ok
    if args.json_out:
        Path(args.json_out).write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    summary_path = out_dir / "win10-results.json"
    summary_path.write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    log(f"=== Windows 10 22H2 Verification Matrix Complete: {'ALL PASS' if all_ok else 'FAILED'} ({summary_path}) ===")
    return 0 if all_ok else 1


def main() -> int:
    parser = argparse.ArgumentParser(description="GoForLinux Offline Windows 10 22H2 KVM Verification Harness (2C2G default)")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_prov = sub.add_parser("provision", help="Unattended offline Windows 10 Pro installation into clean qcow2 backing image")
    p_prov.add_argument("--iso", required=True, help="Path to Windows 10 ISO")
    p_prov.add_argument("--disk-gib", type=int, default=40, help="Virtual system disk size in GiB (default: 40)")
    p_prov.add_argument("--ram-mb", type=int, default=2048, help="VM RAM in MiB (default: 2048)")
    p_prov.add_argument("--cpus", type=int, default=2, help="VM vCPU count (default: 2)")
    p_prov.add_argument("--timeout", type=int, default=2400, help="Max provisioning seconds (default: 2400)")
    p_prov.add_argument("--force", action="store_true", help="Overwrite existing clean base image")

    p_test = sub.add_parser("test", help="Run W1-W7 verification matrix on ephemeral offline Windows 10 overlay")
    p_test.add_argument("--suite", default="all", help="Comma-separated cases (w1,w2,w3,w4,w5,w6,w7,w8) or 'all'")
    p_test.add_argument("--installer", help="Optional official NSIS setup .exe for W2")
    p_test.add_argument("--desktop-exe", help="Optional standalone goforlinux-desktop.exe for W2 (auto-detected if built)")
    p_test.add_argument("--webview2-installer", help="Optional offline Evergreen WebView2 x64 standalone installer for W2")
    p_test.add_argument("--gfl-exe", help="Optional override path for Windows gfl.exe")
    p_test.add_argument("--fedora-iso", help="Optional override path for Fedora KDE 45 ISO")
    p_test.add_argument("--bazzite-togo", help="Optional override path for Bazzite To-Go .raw.zst")
    p_test.add_argument("--out-dir", help="Directory for screenshots and JSON report")
    p_test.add_argument("--json-out", help="Write final JSON report to file")
    p_test.add_argument("--ram-mb", type=int, default=2048, help="VM RAM in MiB (default: 2048)")
    p_test.add_argument("--cpus", type=int, default=2, help="VM vCPU count (default: 2)")
    p_test.add_argument("--allow-stale", action="store_true", help="Skip Article IV freshness guard on Windows binaries")

    args = parser.parse_args()
    if args.cmd == "provision":
        return cmd_provision(args)
    if args.cmd == "test":
        return cmd_test(args)
    return 2


if __name__ == "__main__":
    sys.exit(main())
