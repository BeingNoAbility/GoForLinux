#!/usr/bin/env python3
"""
Real Windows 10 Medium-IL Desktop GUI + Real UAC Consent Dialog + Real Named Pipe IPC
(`--gfl-helper flash-usb-raw` & `flash-togo-raw`) + 2nd Linux OVMF Secure Boot VM E2E Suite (W8).

Zero shortcuts:
  1. Launches `goforlinux-desktop.exe` in interactive Session 1 at REAL Medium-IL
     (`schtasks /RL LIMITED /IT`, verifying `TokenElevation == 0`) with UAC enabled (`EnableLUA=1`)
     and WebView2's official `--remote-debugging-port=9222` flag (localhost-only, VM is `restrict=on`).
  2. Drives the REAL embedded React/Tauri WebView2 DOM over SSH-forwarded CDP:
     - Configures Chinese locale (`zh_CN.UTF-8`), Pinyin IME, US keyboard, CN region,
       `gaming_ready`, `windows_like_desktop`, SSH server + key, custom user/password/hostname,
       AND host loopback proxy `http://127.0.0.1:7890` (verifying the real WebView2 UI renders
       `[data-testid="proxy-host-only-notice"]` and disables `#gfl-input-proxy-apply-target`).
     - Flashes #1: Fedora KDE 45 UEFI USB (`usb_uefi` -> 16 GiB virtual USB), capturing the REAL
       Windows 10 UAC Consent Dialog (`consent.exe`), approving via QMP `alt-y`, and verifying
       live Named Pipe progress -> completion (zero `IPC safety cap` failure).
     - Flashes #2: Bazzite KDE Linux To Go (`linux_to_go` split-part `.part00/.part01` from CJK path
       `C:\\测试用户\\下载\\` -> 36 GiB virtual SSD), capturing the REAL UAC Consent Dialog, approving
       via QMP `alt-y`, and verifying live Named Pipe progress -> completion.
  3. Shuts down Windows 10, then verifies BOTH GUI-flashed virtual drives:
     - Fedora USB: extracts flashed `plan-meta.json` & `plan-secrets.json` from `gfl/live-overlay-safe.img`
       confirming 100% match with GUI selections & zero `127.0.0.1` proxy leak, then boots in a 2nd
       Linux OVMF Microsoft Secure Boot KVM VM to GoForLinux GRUB menu.
     - Bazzite To-Go SSD: boots Boot #1 -> Boot #2 in a 2nd Linux OVMF Microsoft Secure Boot (+ uBlue MOK)
       KVM VM and audits EVERY GUI setting inside the live booted OS (hostname, locale, PAM auth,
       zero `127.0.0.1` proxy poison, zero `95-goforlinux-proxy.conf`, `kwinrc` + `fcitx5/profile`
       pinyin, Bazzite `announcements_seen` if present, gaming tuning, `GFLSEED` wiped, decoy host
       disk untouched, `gfl-doctor` clean, and real desktop screenshots).

Pure Python 3 stdlib (zero external pip dependencies).
"""

from __future__ import annotations

import base64
import gzip
import hashlib
import json
import os
import secrets
import shutil
import socket
import struct
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path
from typing import Any, Callable


class CdpClient:
    """Minimal pure-stdlib RFC 6455 WebSocket client for Edge WebView2 CDP."""

    def __init__(self, host: str, port: int, path: str, timeout: float = 30.0) -> None:
        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.settimeout(timeout)
        self._buf = bytearray()
        self._next_id = 1

        ws_key = base64.b64encode(secrets.token_bytes(16)).decode("ascii")
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {ws_key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        ).encode("ascii")
        self.sock.sendall(req)

        while b"\r\n\r\n" not in self._buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("CDP WebSocket handshake closed early")
            self._buf.extend(chunk)
        sep = self._buf.index(b"\r\n\r\n")
        header = bytes(self._buf[:sep]).decode("iso-8859-1")
        del self._buf[: sep + 4]
        if " 101 " not in header.splitlines()[0]:
            raise ConnectionError(f"CDP WebSocket upgrade failed: {header.splitlines()[0]}")

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass

    def _recv_exact(self, n: int) -> bytes:
        while len(self._buf) < n:
            chunk = self.sock.recv(max(4096, n - len(self._buf)))
            if not chunk:
                raise ConnectionError("CDP WebSocket closed unexpectedly")
            self._buf.extend(chunk)
        out = bytes(self._buf[:n])
        del self._buf[:n]
        return out

    def _send_frame(self, opcode: int, payload: bytes) -> None:
        mask = secrets.token_bytes(4)
        header = bytearray([0x80 | (opcode & 0x0F)])
        ln = len(payload)
        if ln < 126:
            header.append(0x80 | ln)
        elif ln < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack("!H", ln))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack("!Q", ln))
        header.extend(mask)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def _recv_text(self) -> str:
        msg_chunks: list[bytes] = []
        while True:
            b0, b1 = self._recv_exact(2)
            fin = bool(b0 & 0x80)
            opcode = b0 & 0x0F
            masked = bool(b1 & 0x80)
            ln = b1 & 0x7F
            if ln == 126:
                ln = struct.unpack("!H", self._recv_exact(2))[0]
            elif ln == 127:
                ln = struct.unpack("!Q", self._recv_exact(8))[0]
            mask = self._recv_exact(4) if masked else None
            data = self._recv_exact(ln)
            if mask is not None:
                data = bytes(b ^ mask[i & 3] for i, b in enumerate(data))
            if opcode == 0x8:  # close
                raise ConnectionError("CDP WebSocket closed by peer")
            if opcode == 0x9:  # ping
                self._send_frame(0xA, data)
                continue
            if opcode == 0xA:  # pong
                continue
            msg_chunks.append(data)
            if fin:
                return b"".join(msg_chunks).decode("utf-8", errors="replace")

    def call(self, method: str, params: dict[str, Any] | None = None, timeout: float = 30.0) -> dict[str, Any]:
        req_id = self._next_id
        self._next_id += 1
        self.sock.settimeout(timeout)
        payload = json.dumps({"id": req_id, "method": method, "params": params or {}}).encode("utf-8")
        self._send_frame(0x1, payload)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            raw = self._recv_text()
            msg = json.loads(raw)
            if msg.get("id") == req_id:
                if "error" in msg:
                    raise RuntimeError(f"CDP {method} error: {msg['error']}")
                return msg.get("result", {})
        raise TimeoutError(f"CDP {method} timed out after {timeout}s")

    def eval_js(self, expr: str, timeout: float = 30.0) -> Any:
        res = self.call(
            "Runtime.evaluate",
            {
                "expression": f"(async () => {{ {expr} }})()",
                "awaitPromise": True,
                "returnByValue": True,
            },
            timeout=timeout,
        )
        if "exceptionDetails" in res:
            exc = res["exceptionDetails"]
            desc = exc.get("exception", {}).get("description") or exc.get("text") or str(exc)
            raise RuntimeError(f"WebView2 JS exception: {desc}")
        return res.get("result", {}).get("value")


def connect_webview2_cdp(local_port: int, timeout_secs: float = 60.0) -> CdpClient:
    deadline = time.monotonic() + timeout_secs
    last_err = ""
    while time.monotonic() < deadline:
        cdp: CdpClient | None = None
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{local_port}/json/list", timeout=3) as resp:
                targets = json.loads(resp.read().decode("utf-8"))
            for t in targets:
                url = str(t.get("url", ""))
                ws_url = str(t.get("webSocketDebuggerUrl", ""))
                if t.get("type") == "page" and ws_url and ("tauri.localhost" in url or "index.html" in url):
                    path = "/" + ws_url.split("/", 3)[3]
                    cdp = CdpClient("127.0.0.1", local_port, path)
                    cdp.call("Runtime.enable")
                    ready = cdp.eval_js(
                        "return document.readyState === 'complete' && Boolean(document.querySelector('[data-testid=\"welcome-choose-expert\"], #root > *'));",
                        timeout=10.0,
                    )
                    if ready:
                        return cdp
                    cdp.close()
                    cdp = None
        except Exception as exc:
            last_err = str(exc)
            if cdp is not None:
                cdp.close()
        time.sleep(0.8)
    raise TimeoutError(f"Timed out connecting to WebView2 CDP on 127.0.0.1:{local_port} ({last_err})")


JS_HELPERS = r"""
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function setNativeValue(el, value) {
  const proto = el.tagName === 'TEXTAREA'
    ? window.HTMLTextAreaElement.prototype
    : el.tagName === 'SELECT'
      ? window.HTMLSelectElement.prototype
      : window.HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;
  setter.call(el, value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.dispatchEvent(new Event('change', { bubbles: true }));
  el.dispatchEvent(new FocusEvent('blur', { bubbles: true }));
}
async function waitFor(fn, timeoutMs = 20000, label = 'element') {
  const end = Date.now() + timeoutMs;
  while (Date.now() < end) {
    const val = fn();
    if (val) return val;
    await sleep(150);
  }
  throw new Error('Timed out waiting for ' + label + '; body=' + document.body.innerText.slice(0, 600));
}
function findButtonByText(substrs, root = document, includeControls = false) {
  const list = Array.isArray(substrs) ? substrs : [substrs];
  const buttons = Array.from(root.querySelectorAll('button')).filter((btn) => {
    if (includeControls) return true;
    const role = btn.getAttribute('role');
    return role !== 'radio' && role !== 'checkbox';
  });
  for (const s of list) {
    const exact = buttons.find((btn) => (btn.innerText || btn.getAttribute('aria-label') || '').trim() === s);
    if (exact) return exact;
  }
  for (const s of list) {
    const sub = buttons.find((btn) => (btn.innerText || btn.getAttribute('aria-label') || '').trim().includes(s));
    if (sub) return sub;
  }
  return null;
}
function setCheckboxButton(btn, wantChecked) {
  if (!btn) throw new Error('checkbox button not found');
  const cur = btn.getAttribute('aria-checked') === 'true';
  if (cur !== wantChecked) btn.click();
}
"""


def _read_ppm_rgb(shot_path: Path) -> tuple[int, int, bytes] | None:
    """Pure-stdlib binary P6 PPM parser (QEMU `screendump` outputs P6 PPM natively)."""
    raw = shot_path.read_bytes()
    if not raw.startswith(b"P6"):
        return None
    i = 2
    tokens: list[bytes] = []
    n = len(raw)
    while len(tokens) < 3 and i < n:
        while i < n and raw[i] in b" \t\r\n":
            i += 1
        if i < n and raw[i] == ord("#"):
            while i < n and raw[i] != ord("\n"):
                i += 1
            continue
        start = i
        while i < n and raw[i] not in b" \t\r\n":
            i += 1
        if i > start:
            tokens.append(raw[start:i])
    if len(tokens) != 3 or i >= n:
        return None
    w, h, maxval = int(tokens[0]), int(tokens[1]), int(tokens[2])
    if maxval != 255:
        return None
    pixels = raw[i + 1 :]
    if len(pixels) < w * h * 3:
        return None
    return w, h, pixels


def _find_uac_yes_button_px(shot_path: Path) -> tuple[int, int, int, int]:
    """Locate the center (cx, cy) of the Windows 10 UAC 'Yes / 是' button (pure stdlib, zero PIL)."""
    try:
        parsed = _read_ppm_rgb(shot_path)
        if parsed is None:
            return 535, 517, 1280, 800
        w, h, pixels = parsed

        def px(x: int, y: int) -> tuple[int, int, int]:
            off = (y * w + x) * 3
            return pixels[off], pixels[off + 1], pixels[off + 2]

        banner_rows: list[tuple[int, int, int]] = []
        for y in range(h):
            run_start: int | None = None
            for x in range(w):
                r, g, b = px(x, y)
                if 235 <= r <= 255 and 195 <= g <= 230 and 65 <= b <= 115:
                    if run_start is None:
                        run_start = x
                else:
                    if run_start is not None and x - run_start >= 350:
                        banner_rows.append((y, run_start, x - 1))
                    run_start = None
            if run_start is not None and w - run_start >= 350:
                banner_rows.append((y, run_start, w - 1))
        if banner_rows:
            y1 = max(row[0] for row in banner_rows)
            x0 = min(row[1] for row in banner_rows)
            x1 = max(row[2] for row in banner_rows)
            body_y1 = y1
            for y in range(y1 + 1, h):
                r, g, b = px(x0 + 20, y)
                if 215 <= r <= 240 and 215 <= g <= 240 and 215 <= b <= 240:
                    body_y1 = y
                elif y > y1 + 40 and not (170 <= r <= 245 and 170 <= g <= 245 and 170 <= b <= 245):
                    break
            mid_x = (x0 + x1) // 2
            btn_xs: list[int] = []
            btn_ys: list[int] = []
            for y in range(max(y1, body_y1 - 80), min(h, body_y1 + 1)):
                for x in range(x0 + 10, max(x0 + 11, mid_x - 5)):
                    r, g, b = px(x, y)
                    if 170 <= r <= 198 and 170 <= g <= 198 and 170 <= b <= 198 and abs(r - g) <= 3 and abs(g - b) <= 3:
                        btn_xs.append(x)
                        btn_ys.append(y)
            if btn_xs and btn_ys:
                return (min(btn_xs) + max(btn_xs)) // 2, (min(btn_ys) + max(btn_ys)) // 2, w, h
        return int(w * 0.418), int(h * 0.646), w, h
    except Exception:
        return 535, 517, 1280, 800


def _approve_uac_dialog(
    ssh_port: int,
    key_path: Path,
    win_ps: Callable[..., subprocess.CompletedProcess[str]],
    qmp: Any,
    uac_shot: Path,
    log: Callable[[str], None],
    label: str,
    timeout_secs: int = 45,
) -> dict[str, Any]:
    """Wait for real Windows UAC `consent.exe` popup, screenshot it, approve via real USB HID click / Alt+Y."""
    consent_seen = False
    consent_dismissed = False
    helper_seen = False
    deadline = time.monotonic() + timeout_secs
    while time.monotonic() < deadline:
        r = win_ps(
            ssh_port,
            key_path,
            r"""
$c = @(Get-Process -Name 'consent' -ErrorAction SilentlyContinue).Count
$h = @(Get-CimInstance Win32_Process -Filter "Name='goforlinux-desktop.exe'" | Where-Object { $_.CommandLine -like '*--gfl-helper*' }).Count
"$c|$h"
""",
            timeout=15,
        )
        tail = (r.stdout.strip().splitlines() or ["0|0"])[-1]
        parts = tail.split("|")
        c_cnt = int(parts[0]) if parts and parts[0].isdigit() else 0
        h_cnt = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else 0
        if c_cnt > 0:
            consent_seen = True
            log(f"[W8-{label}] Real Windows UAC consent.exe detected! Capturing screenshot -> {uac_shot.name}")
            time.sleep(1.5)
            qmp.screendump_png(uac_shot)
            cx, cy, sw, sh = _find_uac_yes_button_px(uac_shot)
            log(f"[W8-{label}] Approving real UAC dialog: clicking '是/Yes' at ({cx},{cy}) on {sw}x{sh}...")
            for attempt in range(4):
                if attempt < 2:
                    # Real USB HID absolute mouse click directly on the UAC "是/Yes" button!
                    qres = qmp.click_abs(cx, cy, sw, sh)
                elif attempt == 2:
                    # Focus dialog via click on title bar then send real USB HID Alt+Y
                    qmp.click_abs(cx, max(10, cy - 220), sw, sh)
                    time.sleep(0.3)
                    qres = qmp.send_keys(["alt", "y"], hold_time=150)
                else:
                    qmp.send_keys(["shift", "tab"], hold_time=100)
                    time.sleep(0.35)
                    qres = qmp.send_keys(["spc"], hold_time=100)
                if isinstance(qres, dict) and "error" in qres:
                    log(f"[W8-{label}] QMP input warning (attempt {attempt + 1}): {qres['error']}")
                time.sleep(1.5)
                r2 = win_ps(
                    ssh_port,
                    key_path,
                    "@(Get-Process -Name 'consent' -ErrorAction SilentlyContinue).Count",
                    timeout=15,
                )
                if (r2.stdout.strip().splitlines() or ["0"])[-1] == "0":
                    consent_dismissed = True
                    log(f"[W8-{label}] UAC consent.exe accepted and dismissed (attempt {attempt + 1})!")
                    break
            break
        if h_cnt > 0:
            helper_seen = True
            break
        time.sleep(0.8)

    # Confirm elevated `--gfl-helper` launched after UAC approval
    if consent_seen and not helper_seen:
        end_h = time.monotonic() + 15
        while time.monotonic() < end_h:
            r = win_ps(
                ssh_port,
                key_path,
                r"@(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'goforlinux-desktop.exe' -and $_.CommandLine -like '*--gfl-helper*' }).Count",
                timeout=15,
            )
            if (r.stdout.strip().splitlines() or ["0"])[-1] != "0":
                helper_seen = True
                break
            time.sleep(0.5)
    return {
        "uac_consent_triggered": consent_seen,
        "uac_consent_dismissed": consent_dismissed,
        "elevated_helper_seen": helper_seen,
    }


def _wait_gui_flash_completion(
    cdp: CdpClient,
    qmp: Any,
    done_shot: Path,
    log: Callable[[str], None],
    label: str,
    timeout_secs: int = 1200,
) -> dict[str, Any]:
    """Poll real WebView2 DOM while elevated `--gfl-helper` streams progress until completion or error."""
    deadline = time.monotonic() + timeout_secs
    saw_progress_text = ""
    last_log = 0.0
    while time.monotonic() < deadline:
        state = cdp.eval_js(
            r"""
const text = document.body.innerText || '';
const doneH1 = Array.from(document.querySelectorAll('h1'))
  .map((el) => (el.innerText || '').trim())
  .find((t) => t.includes('制作完成') || t.includes('Ready to Boot') || t.includes('All Set') || t.includes('已准备就绪'));
const makeAnotherBtn = Array.from(document.querySelectorAll('button'))
  .find((b) => {
    const t = (b.innerText || '').trim();
    return t.includes('再制作一块盘') || t.includes('Make another') || t.includes('Create another');
  });
const backBtn = Array.from(document.querySelectorAll('button'))
  .find((b) => {
    const t = (b.innerText || '').trim();
    return t.includes('返回修改配置') || t.includes('Back to Settings') || t === 'Back';
  });
const cancelBtn = Array.from(document.querySelectorAll('button'))
  .find((b) => {
    const t = (b.innerText || '').trim();
    return t.includes('取消任务') || t.includes('正在取消') || t.includes('Cancel');
  });
const progressEl = document.querySelector('[role="progressbar"]');
const progressVal = progressEl
  ? (progressEl.getAttribute('aria-valuetext') || progressEl.getAttribute('aria-valuenow') || '')
  : '';
let errorDetail = '';
if (backBtn && !cancelBtn) {
  // State B with terminal buildError (building === false): expand technical error details if folded
  const techToggle = Array.from(document.querySelectorAll('button'))
    .find((b) => b.getAttribute('aria-expanded') === 'false' && ((b.innerText || '').includes('技术错误详情') || (b.innerText || '').includes('Technical')));
  if (techToggle) techToggle.click();
  const pre = document.querySelector('pre');
  const h1 = document.querySelector('h1');
  errorDetail = ((h1 ? h1.innerText.trim() : '') + ' | ' + (pre ? pre.innerText.trim() : text.slice(0, 600))).trim();
}
return {
  done: Boolean(doneH1 || makeAnotherBtn),
  doneHeading: doneH1 || (makeAnotherBtn ? 'done' : null),
  failed: Boolean(backBtn && !cancelBtn),
  errorDetail,
  progressVal,
  ipcCapHit: text.includes('IPC safety cap') || text.includes('exceeded 8 MiB') || text.includes('exceeded 32 MiB'),
  snippet: text.slice(0, 700),
};
""",
            timeout=20.0,
        )
        if state.get("ipcCapHit"):
            qmp.screendump_png(done_shot)
            return {"ok": False, "error": "Hit IPC safety cap in GUI!", "state": state}
        if state.get("done"):
            time.sleep(1.0)
            qmp.screendump_png(done_shot)
            log(f"[W8-{label}] GUI reported completion: {state.get('doneHeading')}")
            return {
                "ok": True,
                "done_heading": state.get("doneHeading"),
                "saw_progress": saw_progress_text,
                "snippet": state.get("snippet", "")[:400],
            }
        if state.get("failed"):
            time.sleep(0.5)
            # Re-read expanded <pre> if techToggle was just clicked
            raw_err = cdp.eval_js(
                r"const pre = document.querySelector('pre'); return pre ? pre.innerText.trim() : '';",
                timeout=10.0,
            )
            qmp.screendump_png(done_shot)
            err_msg = (raw_err or state.get("errorDetail") or "GUI build failed")[:800]
            return {"ok": False, "error": err_msg, "state": state}
        pv = str(state.get("progressVal", "")).strip()
        if pv:
            saw_progress_text = pv
        if time.monotonic() - last_log >= 15.0:
            log(f"[W8-{label}] GUI flashing in progress ({pv or 'streaming'})...")
            last_log = time.monotonic()
        time.sleep(2.0)
    qmp.screendump_png(done_shot)
    return {"ok": False, "error": f"Timed out waiting {timeout_secs}s for GUI flash completion"}


def inspect_flashed_fedora_usb_overlays(usb_img: Path) -> dict[str, Any]:
    """
    Mount-free inspection of the FAT32 partition on a Windows-GUI-flashed Fedora KDE 45 USB image:
    extracts `gfl/live-overlay-safe.img` (gzipped newc cpio) via `mcopy` and parses the actual
    flashed `plan-meta.json` and `plan-secrets.json` to prove every GUI choice landed accurately.
    """
    with tempfile.TemporaryDirectory(prefix="gfl-w8-fed-inspect-") as td:
        tmp = Path(td)
        # Parse GPT Partition 1 LBA start from LBA 2 (standard GPT partition entries)
        with usb_img.open("rb") as f:
            f.seek(512)
            gpt_hdr = f.read(92)
            if gpt_hdr[:8] != b"EFI PART":
                return {"ok": False, "error": "Missing GPT header on flashed Fedora USB"}
            part_entry_lba = struct.unpack_from("<Q", gpt_hdr, 72)[0]
            part_entry_sz = struct.unpack_from("<I", gpt_hdr, 84)[0]
            f.seek(part_entry_lba * 512)
            p1 = f.read(part_entry_sz)
            first_lba = struct.unpack_from("<Q", p1, 32)[0]
            part_offset = first_lba * 512

        overlay_gz = tmp / "live-overlay-safe.img"
        ks_safe = tmp / "ks-safe.cfg"
        # SingleFat32 puts gfl/ on P1; DualEspIso9660 puts gfl/ on P1 ESP as well!
        img_spec = f"{usb_img}@@{part_offset}"
        r1 = subprocess.run(
            ["mcopy", "-n", "-i", img_spec, "::/gfl/live-overlay-safe.img", str(overlay_gz)],
            text=True,
            capture_output=True,
        )
        r2 = subprocess.run(
            ["mcopy", "-n", "-i", img_spec, "::/gfl/ks-safe.cfg", str(ks_safe)],
            text=True,
            capture_output=True,
        )
        if r1.returncode != 0 or not overlay_gz.is_file():
            return {"ok": False, "error": f"mcopy live-overlay-safe.img failed: {r1.stderr.strip()}"}

        cpio_bytes = gzip.decompress(overlay_gz.read_bytes())
        # Parse SVR4 newc cpio archive in pure Python to extract plan-meta.json & plan-secrets.json
        entries: dict[str, bytes] = {}
        pos = 0
        n = len(cpio_bytes)
        while pos + 110 <= n:
            if cpio_bytes[pos : pos + 6] != b"070701":
                break
            filesize = int(cpio_bytes[pos + 54 : pos + 62], 16)
            namesize = int(cpio_bytes[pos + 94 : pos + 102], 16)
            name_start = pos + 110
            name = cpio_bytes[name_start : name_start + namesize].rstrip(b"\x00").decode("utf-8", errors="replace")
            data_start = (name_start + namesize + 3) & ~3
            data_end = data_start + filesize
            if name == "TRAILER!!!":
                break
            entries[name.lstrip("./")] = cpio_bytes[data_start:data_end]
            pos = (data_end + 3) & ~3

        # Fedora live-overlay-safe.img carries `updates/usr/local/bin/gfl-agent` and
        # `updates/usr/share/anaconda/interactive-defaults.ks` (which embeds base64 heredocs for
        # `/usr/local/lib/goforlinux/plan-meta.json` and `/usr/local/lib/goforlinux/plan-secrets.json`).
        agent_bin = entries.get("updates/usr/local/bin/gfl-agent", b"")
        ks_in_cpio = entries.get("updates/usr/share/anaconda/interactive-defaults.ks")
        if ks_in_cpio is None:
            return {"ok": False, "error": f"Missing interactive-defaults.ks in cpio (keys={list(entries.keys())[:20]})"}
        ks_text = ks_in_cpio.decode("utf-8", errors="replace")

        def _extract_ks_b64(target_path: str) -> bytes | None:
            marker = f"base64 -d > {target_path} <<'GFL_B64_EOF'\n"
            idx = ks_text.find(marker)
            if idx < 0:
                return None
            start = idx + len(marker)
            end = ks_text.find("\nGFL_B64_EOF", start)
            if end < 0:
                return None
            return base64.b64decode("".join(ks_text[start:end].split()))

        meta_raw = _extract_ks_b64("/usr/local/lib/goforlinux/plan-meta.json")
        sec_raw = _extract_ks_b64("/usr/local/lib/goforlinux/plan-secrets.json")
        if meta_raw is None or sec_raw is None:
            return {"ok": False, "error": "Missing plan-meta.json or plan-secrets.json base64 heredoc in interactive-defaults.ks"}

        meta = json.loads(meta_raw.decode("utf-8"))
        sec = json.loads(sec_raw.decode("utf-8"))
        ks_file_text = ks_safe.read_text(encoding="utf-8", errors="replace") if r2.returncode == 0 and ks_safe.is_file() else ""
        checks = {
            "gfl_agent_elf_embedded": agent_bin[:4] == b"\x7fELF" and len(agent_bin) > 1_000_000,
            "ks_file_matches_cpio": bool(ks_file_text) and ks_file_text == ks_text,
            "distro_id_ok": meta.get("distro_id") == "fedora-kde-45",
            "username_ok": meta.get("username") == "gflgate",
            "display_name_ok": meta.get("display_name") == "测试用户",
            "hostname_ok": meta.get("hostname") == "gfl-gui-fedora",
            "locale_ok": meta.get("locale") == "zh_CN.UTF-8",
            "ime_ok": meta.get("ime_preset") == "pinyin",
            "keyboard_ok": meta.get("keyboard_layout") == "us",
            "gaming_ready_ok": meta.get("gaming_ready") is True,
            "windows_like_ok": meta.get("windows_like_desktop") is True,
            "ssh_server_ok": meta.get("enable_ssh_server") is True,
            "ssh_keys_present": len(meta.get("ssh_authorized_keys") or []) >= 1,
            "proxy_http_not_leaked": sec.get("proxy_http") is None,
            "proxy_https_not_leaked": sec.get("proxy_https") is None,
            "ks_has_user_and_locale": ("gflgate" in ks_text and "zh_CN.UTF-8" in ks_text),
            "ks_no_loopback_proxy": "127.0.0.1:7890" not in ks_text,
        }
        return {
            "ok": all(checks.values()),
            "checks": checks,
            "gfl_agent_bytes": len(agent_bin),
            "meta_summary": {
                k: meta.get(k)
                for k in ("distro_id", "username", "hostname", "locale", "ime_preset", "gaming_ready", "windows_like_desktop", "enable_ssh_server")
            },
        }


def run_w8_windows_side(
    ssh_port: int,
    key_path: Path,
    tunnel_port: int,
    qmp: Any,
    d_16g: dict[str, Any],
    d_ssd: dict[str, Any],
    togo_pw: str,
    togo_ssh_pub: str,
    out_dir: Path,
    win_ps: Callable[..., subprocess.CompletedProcess[str]],
    ssh_base_args: Callable[[int, Path], list[str]],
    pick_free_port: Callable[[], int],
    log: Callable[[str], None],
) -> dict[str, Any]:
    """Execute the Windows-side portion of W8 (real Medium-IL GUI + real UAC for USB & To-Go)."""
    log("=== Running W8 (Win10 side): Real Medium-IL Desktop GUI + Real UAC -> Fedora USB & Bazzite To-Go ===")
    t0 = time.monotonic()

    # 1. Stage binaries, Fedora ISO, and split-part Bazzite To-Go image inside Win10
    r_stage = win_ps(
        ssh_port,
        key_path,
        f"""
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path 'C:\\gfl-test' | Out-Null
$wc = New-Object System.Net.WebClient
$wc.DownloadFile('http://127.0.0.1:{tunnel_port}/bin/goforlinux-desktop.exe', 'C:\\gfl-test\\goforlinux-desktop.exe')
try {{
  $wc.DownloadFile('http://127.0.0.1:{tunnel_port}/bin/WebView2Loader.dll', 'C:\\gfl-test\\WebView2Loader.dll')
}} catch {{}}
if (-not (Test-Path 'C:\\gfl-test\\fedora45.iso')) {{
  $wc.DownloadFile('http://127.0.0.1:{tunnel_port}/iso/fedora.iso', 'C:\\gfl-test\\fedora45.iso')
}}
$cjkDir = 'C:\\测试用户\\下载'
New-Item -ItemType Directory -Force -Path $cjkDir | Out-Null
$part0 = Join-Path $cjkDir 'gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00'
$part1 = Join-Path $cjkDir 'gfl-togo-bazzite-kde-45-x86_64.raw.zst.part01'
if (-not (Test-Path $part0)) {{ $wc.DownloadFile('http://127.0.0.1:{tunnel_port}/togo/bazzite.part00', $part0) }}
if (-not (Test-Path $part1)) {{ $wc.DownloadFile('http://127.0.0.1:{tunnel_port}/togo/bazzite.part01', $part1) }}
Write-Output 'STAGED_OK'
""",
        timeout=900,
    )
    if r_stage.returncode != 0 or "STAGED_OK" not in r_stage.stdout:
        raise RuntimeError(f"W8 staging failed (rc={r_stage.returncode}): stdout={r_stage.stdout!r} stderr={r_stage.stderr!r}")

    # 2. Keep EnableLUA=1, temporarily set PromptOnSecureDesktop=0 so QMP sees real consent.exe
    r_launch = win_ps(
        ssh_port,
        key_path,
        r"""
$ErrorActionPreference = 'Stop'
Stop-Process -Name 'goforlinux-desktop' -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 500
Remove-Item -Recurse -Force 'C:\gfl-test\wv2-w8' -ErrorAction SilentlyContinue
Remove-Item -Force 'C:\gfl-test\w8-il.json' -ErrorAction SilentlyContinue
$polPath = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
$origSd = (Get-ItemProperty -Path $polPath -Name PromptOnSecureDesktop -ErrorAction SilentlyContinue).PromptOnSecureDesktop
if ($null -eq $origSd) { $origSd = 1 }
Set-Content -Path 'C:\gfl-test\w8-orig-sd.txt' -Value "$origSd" -Encoding Ascii
Set-ItemProperty -Path $polPath -Name PromptOnSecureDesktop -Type DWord -Value 0 -Force

$launchPs1 = @'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222 --remote-allow-origins=*'
$env:WEBVIEW2_USER_DATA_FOLDER = 'C:\gfl-test\wv2-w8'
$isElevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
@{ launcher_medium_il = (-not $isElevated) } | ConvertTo-Json -Compress | Set-Content -Path 'C:\gfl-test\w8-il.json' -Encoding UTF8
Start-Process -FilePath 'C:\gfl-test\goforlinux-desktop.exe' -WorkingDirectory 'C:\gfl-test'
'@
[System.IO.File]::WriteAllText('C:\gfl-test\launch-w8-gui.ps1', $launchPs1, [System.Text.UTF8Encoding]::new($false))
cmd /c "schtasks /Delete /TN GflW8Gui /F >nul 2>&1"
schtasks /Create /TN 'GflW8Gui' /TR 'powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\gfl-test\launch-w8-gui.ps1' /SC ONCE /ST 23:59 /RU gfltest /RL LIMITED /IT /F | Out-Null
schtasks /Run /TN 'GflW8Gui' | Out-Null

$cdpReady = $false
for ($i = 0; $i -lt 45; $i++) {
  Start-Sleep -Seconds 1
  if (Test-Path 'C:\gfl-test\w8-il.json') {
    try {
      $resp = Invoke-WebRequest -UseBasicParsing -Uri 'http://127.0.0.1:9222/json/list' -TimeoutSec 2
      if ($resp.StatusCode -eq 200) { $cdpReady = $true; break }
    } catch {}
  }
}
$ilRaw = if (Test-Path 'C:\gfl-test\w8-il.json') { (Get-Content -Raw 'C:\gfl-test\w8-il.json').Trim() } else { '{}' }
$appCount = @(Get-Process -Name 'goforlinux-desktop' -ErrorAction SilentlyContinue).Count
$wv2Count = @(Get-Process -Name 'msedgewebview2' -ErrorAction SilentlyContinue).Count
$wv2Cmd = (Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty CommandLine)
$logPath = 'C:\Users\gfltest\AppData\Local\GoForLinux\logs\goforlinux.log'
$logTail = if (Test-Path $logPath) { (Get-Content -Encoding UTF8 -Path $logPath -Tail 10) -join "`n" } else { '' }
@{
  il_raw = $ilRaw
  cdp_ready = $cdpReady
  app_count = $appCount
  wv2_count = $wv2Count
  wv2_cmd = if ($wv2Cmd) { [string]$wv2Cmd } else { '' }
  log_tail = $logTail
} | ConvertTo-Json -Compress
""",
        timeout=120,
    )
    if r_launch.returncode != 0:
        raise RuntimeError(f"W8 GUI launch script failed (rc={r_launch.returncode}): stdout={r_launch.stdout!r} stderr={r_launch.stderr!r}")
    launch_info = json.loads((r_launch.stdout.strip().splitlines() or ["{}"])[-1])
    il_info = json.loads(launch_info.get("il_raw") or "{}")
    medium_il_verified = bool(il_info.get("launcher_medium_il") is True)
    log(
        f"[W8] Launched real goforlinux-desktop.exe in Session 1 "
        f"(medium_il={medium_il_verified}, cdp_ready={launch_info.get('cdp_ready')}, "
        f"app={launch_info.get('app_count')}, wv2={launch_info.get('wv2_count')})"
    )
    if not launch_info.get("cdp_ready"):
        log(f"[W8] CDP diagnostic: wv2_cmd={launch_info.get('wv2_cmd', '')[:300]} | log_tail={launch_info.get('log_tail', '')[:400]}")

    local_cdp_port = pick_free_port()
    ssh_base = ssh_base_args(ssh_port, key_path)
    cdp_tunnel = subprocess.Popen(
        [
            *ssh_base[:-1],
            "-N",
            "-o",
            "ExitOnForwardFailure=yes",
            "-L",
            f"127.0.0.1:{local_cdp_port}:127.0.0.1:9222",
            ssh_base[-1],
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
    )
    cdp: CdpClient | None = None
    out: dict[str, Any] = {
        "medium_il_verified": medium_il_verified,
        "loopback_proxy_ui_ok": False,
        "usb_flash": {},
        "togo_flash": {},
        "ok": False,
    }
    try:
        cdp = connect_webview2_cdp(local_cdp_port, timeout_secs=60.0)
        log("[W8] Connected to real Edge WebView2 CDP inside Windows 10!")

        # Step A: Enter Expert Mode & configure zh-CN UI, Account, SSH, and host loopback proxy 127.0.0.1:7890
        proxy_ui = cdp.eval_js(
            JS_HELPERS
            + f"""
const expertBtn = await waitFor(() => document.querySelector('[data-testid="welcome-choose-expert"]'), 30000, 'welcome-choose-expert');
expertBtn.click();
await sleep(400);

// Switch to Account & Network tab (tab index 2 in sidebar/tabs)
const acctBtn = await waitFor(() => findButtonByText(['账号与网络', 'Account & Network', 'Account']), 15000, 'Account tab');
acctBtn.click();
await sleep(300);

setNativeValue(await waitFor(() => document.getElementById('gfl-input-display-name'), 10000, 'display name'), '测试用户');
setNativeValue(await waitFor(() => document.getElementById('gfl-input-password'), 10000, 'password'), {json.dumps(togo_pw)});
setNativeValue(await waitFor(() => document.getElementById('gfl-input-password-confirm'), 10000, 'password confirm'), {json.dumps(togo_pw)});

// Expand Advanced username/hostname/SSH Disclosure
const advBtn = findButtonByText(['系统标识', 'Linux 账号', '高级账号', 'Username & SSH', 'username', 'Derived', '@']);
if (advBtn && !document.getElementById('gfl-input-username')) {{
  advBtn.click();
  await sleep(300);
}}
setNativeValue(await waitFor(() => document.getElementById('gfl-input-username'), 10000, 'username'), 'gflgate');
setNativeValue(await waitFor(() => document.getElementById('gfl-input-hostname'), 10000, 'hostname'), 'gfl-gui-fedora');
setNativeValue(await waitFor(() => document.getElementById('gfl-input-ssh-keys'), 10000, 'ssh keys'), {json.dumps(togo_ssh_pub)});
const sshChk = Array.from(document.querySelectorAll('button[role="checkbox"]')).find((b) => (b.innerText || '').includes('OpenSSH'));
setCheckboxButton(sshChk, true);

// Expand DownloadNetworkCard Disclosure and enter host loopback proxy http://127.0.0.1:7890
const netCard = await waitFor(() => document.querySelector('[data-testid="download-network-card"]'), 10000, 'download-network-card');
const netToggle = Array.from(netCard.querySelectorAll('button')).find((b) => b.getAttribute('aria-expanded') === 'false');
if (netToggle) {{
  netToggle.click();
  await sleep(300);
}}
const proxyToggle = Array.from(netCard.querySelectorAll('button[role="checkbox"]')).find((b) => (b.innerText || '').includes('代理') || (b.innerText || '').toLowerCase().includes('proxy'));
setCheckboxButton(proxyToggle, true);
await sleep(250);
const proxyHttpInput = await waitFor(() => document.getElementById('gfl-input-proxy-http'), 10000, 'proxy http');
setNativeValue(proxyHttpInput, 'http://127.0.0.1:7890');
await sleep(300);

const hostNotice = document.querySelector('[data-testid="proxy-host-only-notice"]');
const applyTargetBtn = document.getElementById('gfl-input-proxy-apply-target');
if (applyTargetBtn) applyTargetBtn.scrollIntoView({{ block: 'center' }});
await sleep(300);
return {{
  hostNoticeVisible: Boolean(hostNotice && hostNotice.innerText.trim().length > 0),
  hostNoticeText: hostNotice ? hostNotice.innerText.trim() : '',
  applyTargetDisabled: Boolean(applyTargetBtn && applyTargetBtn.disabled),
  applyTargetChecked: applyTargetBtn ? applyTargetBtn.getAttribute('aria-checked') === 'true' : null,
}};
""",
            timeout=60.0,
        )
        time.sleep(0.6)
        qmp.screendump_png(out_dir / "win10-w8-gui-loopback-proxy.png")
        out["loopback_proxy_ui"] = proxy_ui
        out["loopback_proxy_ui_ok"] = bool(
            proxy_ui.get("hostNoticeVisible")
            and proxy_ui.get("applyTargetDisabled") is True
            and proxy_ui.get("applyTargetChecked") is False
        )
        log(f"[W8] Loopback proxy UI check: {json.dumps(proxy_ui, ensure_ascii=False)}")

        # Step B: Tab 1 (System: Fedora KDE 45 + usb_uefi + gaming + windows-like) & Tab 2 (disable offline bundle)
        sys_state = cdp.eval_js(
            JS_HELPERS
            + r"""
const sysBtn = await waitFor(() => findButtonByText(['系统与本地化', 'System & Locale', 'System']), 10000, 'System tab');
sysBtn.click();
await sleep(300);

// Select UEFI Installer USB mode (`usb_uefi`)
const usbModeBtn = Array.from(document.querySelectorAll('[role="radio"]')).find((el) => {
  const txt = el.innerText || '';
  return txt.includes('UEFI') || txt.includes('启动 U 盘') || txt.includes('Installer USB');
});
if (usbModeBtn) usbModeBtn.click();
await sleep(250);

// Select Fedora KDE 45
const fedBtn = Array.from(document.querySelectorAll('[role="radio"]')).find((el) => (el.innerText || '').includes('Fedora KDE'));
if (!fedBtn) throw new Error('Fedora KDE distro card not found');
fedBtn.click();
await sleep(250);

// Ensure Windows-like desktop & Gaming Ready are enabled
const winLike = Array.from(document.querySelectorAll('button[role="checkbox"]')).find((b) => (b.innerText || '').includes('Windows'));
if (winLike) setCheckboxButton(winLike, true);
const gaming = Array.from(document.querySelectorAll('button[role="checkbox"]')).find((b) => (b.innerText || '').includes('游戏') || (b.innerText || '').toLowerCase().includes('gaming'));
if (gaming) setCheckboxButton(gaming, true);
await sleep(200);

// Record host auto-detected localization & assert/set zh_CN.UTF-8 + pinyin + us
const locSel = document.getElementById('gfl-input-locale');
const imeSel = document.getElementById('gfl-select-ime');
const kbSel = document.getElementById('gfl-input-keyboard-layout');
const detectedLocale = locSel ? locSel.value : null;
const detectedIme = imeSel ? imeSel.value : null;
const detectedKb = kbSel ? kbSel.value : null;
if (locSel && locSel.value !== 'zh_CN.UTF-8') setNativeValue(locSel, 'zh_CN.UTF-8');
if (imeSel && imeSel.value !== 'pinyin') setNativeValue(imeSel, 'pinyin');
if (kbSel && kbSel.value !== 'us') setNativeValue(kbSel, 'us');
await sleep(200);

// Tab 2: Disable offline bundle (Win10 VM has zero internet)
const appsBtn = await waitFor(() => findButtonByText(['软件与离线包', 'Apps & Offline', 'Apps']), 10000, 'Apps tab');
appsBtn.click();
await sleep(300);
const offCard = document.querySelector('[data-testid="offline-bundle-toggle-card"]');
if (offCard) {
  const offChk = offCard.querySelector('button[role="checkbox"]');
  if (offChk) setCheckboxButton(offChk, false);
}
await sleep(200);
return { ok: true, detectedLocale, detectedIme, detectedKb };
""",
            timeout=45.0,
        )
        assert sys_state.get("ok")
        out["host_detected_localization"] = {
            "locale": sys_state.get("detectedLocale"),
            "ime": sys_state.get("detectedIme"),
            "keyboard": sys_state.get("detectedKb"),
        }
        log(f"[W8] Host-detected GUI localization: {out['host_detected_localization']}")

        # Step C: Tab 4 (Flash) -> Flash #1: Fedora KDE 45 UEFI USB via real GUI + real UAC
        log(f"[W8-USB] Driving real GUI to flash Fedora KDE 45 ISO onto {d_16g['disk_id']}...")
        t_usb = time.monotonic()
        cdp.eval_js(
            JS_HELPERS
            + f"""
const flashBtn = await waitFor(() => findButtonByText(['核对与制作', 'Review & Flash', 'Flash']), 10000, 'Flash tab');
flashBtn.click();
await sleep(400);

// Switch ISO source to local file
const localRadio = await waitFor(() => Array.from(document.querySelectorAll('[role="radio"]')).find((el) => {{
  const t = (el.innerText || '').trim();
  return t.includes('本地') || t.toLowerCase().includes('local');
}}), 10000, 'local ISO radio');
localRadio.click();
await sleep(250);

const isoInput = await waitFor(() => document.getElementById('gfl-input-local-iso'), 10000, 'gfl-input-local-iso');
setNativeValue(isoInput, 'C:\\\\gfl-test\\\\fedora45.iso');
await sleep(200);

const inspectBtn = findButtonByText(['校验 SHA-256', 'Verify SHA-256', 'Inspect']);
if (inspectBtn) {{
  inspectBtn.click();
  await waitFor(() => !inspectBtn.disabled && (document.body.innerText.includes('UEFI x86_64') || document.body.innerText.includes('哈希完全一致') || document.body.innerText.includes('不一致')), 120000, 'ISO inspection');
}}
await sleep(300);

// Assert local ISO input is still active & populated (never reverted to download mode)
const isoStill = document.getElementById('gfl-input-local-iso');
if (!isoStill || !isoStill.value.includes('fedora45.iso')) {{
  throw new Error('Local ISO mode lost before flashing! value=' + (isoStill ? isoStill.value : 'MISSING'));
}}

// Check offline checksum skip toggle
const skipChk = Array.from(document.querySelectorAll('button[role="checkbox"]')).find((b) => {{
  const t = (b.innerText || '').toLowerCase();
  return t.includes('跳过官方') || t.includes('跳过') || t.includes('skip');
}});
if (skipChk) setCheckboxButton(skipChk, true);
await sleep(200);

// Select the 16 GiB target virtual USB drive (enable fixed USB visibility if needed)
const usbSec = await waitFor(() => document.getElementById('gfl-flash-target-section'), 10000, 'usb section');
let diskRadio = Array.from(usbSec.querySelectorAll('button[role="radio"]')).find((b) => (b.innerText || '').includes({json.dumps(d_16g['disk_id'])}));
if (!diskRadio) {{
  const fixedChk0 = Array.from(usbSec.querySelectorAll('button[role="checkbox"]')).find((b) => {{
    const t = (b.innerText || '').toLowerCase();
    return t.includes('外置移动硬盘') || t.includes('移动固态') || t.includes('fixed') || t.includes('ssd');
  }});
  if (fixedChk0) {{
    setCheckboxButton(fixedChk0, true);
    await sleep(600);
  }}
  diskRadio = await waitFor(() => Array.from(usbSec.querySelectorAll('button[role="radio"]')).find((b) => (b.innerText || '').includes({json.dumps(d_16g['disk_id'])})), 15000, '16GB USB disk radio');
}}
diskRadio.click();
await sleep(300);

// Click primary Start Flash CTA
const startBtn = await waitFor(() => findButtonByText(['开始制作预配置启动介质', '开始制作', '立即制作', 'Start', 'Flash USB', 'Write']), 10000, 'Start Flash button');
if (startBtn.disabled) {{
  throw new Error('Start button disabled! text=' + document.body.innerText.slice(0, 900));
}}
startBtn.click();
await sleep(400);

// Confirm in UsbEraseConfirmModal
const confirmBtn = await waitFor(() => {{
  const dlg = document.querySelector('[role="dialog"]');
  return dlg ? findButtonByText(['确认清空 U 盘并开始制作', '确认清空', '确认擦除', '确认并开始', 'Erase', 'Confirm'], dlg) : null;
}}, 10000, 'erase confirm button');
confirmBtn.click();
return {{ triggered: true }};
""",
            timeout=120.0,
        )

        uac_usb = _approve_uac_dialog(
            ssh_port, key_path, win_ps, qmp, out_dir / "win10-w8-uac-usb.png", log, "USB", timeout_secs=90
        )
        if uac_usb.get("uac_consent_triggered") and not uac_usb.get("uac_consent_dismissed"):
            usb_res = {"ok": False, "error": "UAC consent.exe was not dismissed after QMP approval attempts"}
        else:
            usb_res = _wait_gui_flash_completion(
                cdp, qmp, out_dir / "win10-w8-gui-usb-done.png", log, "USB", timeout_secs=1200
            )
        usb_res.update(uac_usb)
        usb_res["secs"] = round(time.monotonic() - t_usb, 1)
        out["usb_flash"] = usb_res
        log(f"[{'PASS' if usb_res['ok'] else 'FAIL'}] W8-USB GUI+UAC flash ({usb_res['secs']}s): uac={uac_usb}")
        if not usb_res["ok"]:
            return out

        # Step D: Flash #2: Bazzite KDE Linux To Go (split-part .part00 from CJK path -> 36 GiB SSD) via real GUI + real UAC
        log(f"[W8-TOGO] Driving real GUI to flash Bazzite KDE To-Go split-part onto {d_ssd['disk_id']}...")
        t_togo = time.monotonic()
        cdp.eval_js(
            JS_HELPERS
            + f"""
// Leave Completion Guide back to configuration workbench
const againBtn = await waitFor(() => findButtonByText(['再制作一块盘', '再制作', '制作另一个', 'Make another', 'Create another']), 10000, 'Make another button');
againBtn.click();
await sleep(400);

// Tab 1: Switch to Linux To Go + Bazzite KDE
const sysBtn = await waitFor(() => findButtonByText(['系统与本地化', 'System & Locale', 'System']), 10000, 'System tab');
sysBtn.click();
await sleep(300);

const togoModeBtn = await waitFor(() => Array.from(document.querySelectorAll('[role="radio"]')).find((el) => (el.innerText || '').includes('Linux To Go') || (el.innerText || '').includes('随身')), 10000, 'Linux To Go mode');
togoModeBtn.click();
await sleep(300);

const bazBtn = await waitFor(() => Array.from(document.querySelectorAll('[role="radio"]')).find((el) => {{
  const t = el.innerText || '';
  return t.includes('Bazzite') && !t.includes('NVIDIA');
}}), 10000, 'Bazzite KDE radio');
bazBtn.click();
await sleep(300);

// Tab 3: Change hostname to `gfl-gui-bazzite` (verify proxy 127.0.0.1:7890 & apply_to_target=false remain intact)
const acctBtn = await waitFor(() => findButtonByText(['账号与网络', 'Account & Network', 'Account']), 10000, 'Account tab');
acctBtn.click();
await sleep(300);
const advBtn = findButtonByText(['系统标识', 'Linux 账号', '高级账号', 'Username & SSH', 'Derived', '@']);
if (advBtn && !document.getElementById('gfl-input-hostname')) {{
  advBtn.click();
  await sleep(250);
}}
setNativeValue(await waitFor(() => document.getElementById('gfl-input-hostname'), 10000, 'hostname'), 'gfl-gui-bazzite');
await sleep(200);

// Tab 4: Select local split-part Bazzite .part00 image from CJK folder
const flashBtn = await waitFor(() => findButtonByText(['核对与制作', 'Review & Flash', 'Flash']), 10000, 'Flash tab');
flashBtn.click();
await sleep(400);

const localRadio = await waitFor(() => Array.from(document.querySelectorAll('[role="radio"]')).find((el) => {{
  const t = (el.innerText || '').trim();
  return t.includes('本地') || t.toLowerCase().includes('local');
}}), 10000, 'local To-Go radio');
localRadio.click();
await sleep(250);

const imgInput = await waitFor(() => document.getElementById('gfl-input-local-iso'), 10000, 'gfl-input-local-iso');
setNativeValue(imgInput, 'C:\\\\测试用户\\\\下载\\\\gfl-togo-bazzite-kde-45-x86_64.raw.zst.part00');
await sleep(250);

const inspectBtn = findButtonByText(['校验镜像', 'Inspect Image', 'Inspect']);
if (inspectBtn) {{
  inspectBtn.click();
  await waitFor(() => !inspectBtn.disabled && (document.body.innerText.includes('UEFI GPT') || document.body.innerText.includes('分卷')), 150000, 'To-Go multipart inspection');
}}
await sleep(300);

// Assert local To-Go multipart path is still active & populated
const imgStill = document.getElementById('gfl-input-local-iso');
if (!imgStill || !imgStill.value.includes('.part00')) {{
  throw new Error('Local To-Go mode lost before flashing! value=' + (imgStill ? imgStill.value : 'MISSING'));
}}

const skipChk = Array.from(document.querySelectorAll('button[role="checkbox"]')).find((b) => {{
  const t = (b.innerText || '').toLowerCase();
  return t.includes('跳过官方') || t.includes('跳过') || t.includes('skip');
}});
if (skipChk) setCheckboxButton(skipChk, true);
await sleep(250);

// Enable fixed USB / external SSD visibility & select 36 GiB virtual SSD
const usbSec = await waitFor(() => document.getElementById('gfl-flash-target-section'), 10000, 'usb section');
const fixedChk = Array.from(usbSec.querySelectorAll('button[role="checkbox"]')).find((b) => {{
  const t = (b.innerText || '').toLowerCase();
  return t.includes('外置移动硬盘') || t.includes('移动固态') || t.includes('固定') || t.includes('fixed') || t.includes('ssd');
}});
if (fixedChk) {{
  setCheckboxButton(fixedChk, true);
  await sleep(600);
}}

const ssdRadio = await waitFor(() => Array.from(usbSec.querySelectorAll('button[role="radio"]')).find((b) => (b.innerText || '').includes({json.dumps(d_ssd['disk_id'])})), 15000, '36GB SSD radio');
ssdRadio.click();
await sleep(300);

// Run GUI speed benchmark if required for Linux To Go
const benchBtn = findButtonByText(['运行 1 秒 4K', '测速', '基准测试', 'Benchmark'], usbSec);
if (benchBtn) {{
  benchBtn.click();
  await waitFor(() => !benchBtn.disabled && (usbSec.innerText.includes('IOPS') || usbSec.innerText.includes('MB/s') || usbSec.innerText.includes('达标') || usbSec.innerText.includes('硬件总线探测')), 90000, 'To-Go disk benchmark');
  await sleep(300);
}}

// If QEMU virtual USB speed fell below SSD threshold, expand override disclosure and check it
const overrideToggle = Array.from(usbSec.querySelectorAll('button')).find((b) => {{
  const t = (b.innerText || '').toLowerCase();
  return b.getAttribute('aria-expanded') === 'false' && (t.includes('跳过测速') || t.includes('高级选项') || t.includes('override') || t.includes('继续'));
}});
if (overrideToggle) {{
  overrideToggle.click();
  await sleep(250);
  const overrideChk = Array.from(usbSec.querySelectorAll('button[role="checkbox"]')).find((b) => {{
    const t = (b.innerText || '').toLowerCase();
    return t.includes('跳过 5.0') || t.includes('外置 ssd') || t.includes('override') || t.includes('继续制作');
  }});
  if (overrideChk) setCheckboxButton(overrideChk, true);
  await sleep(250);
}}

// Click primary Start Flash CTA -> confirm erase modal
const startBtn = await waitFor(() => findButtonByText(['开始制作 Linux To Go', '开始制作', '立即制作', 'Start', 'Flash', 'Write']), 10000, 'Start To-Go Flash button');
if (startBtn.disabled) {{
  throw new Error('To-Go Start button disabled! text=' + document.body.innerText.slice(0, 1200));
}}
startBtn.click();
await sleep(400);
const confirmBtn = await waitFor(() => {{
  const dlg = document.querySelector('[role="dialog"]');
  return dlg ? findButtonByText(['确认清空 U 盘并开始制作', '确认清空', '确认擦除', '确认并开始', 'Erase', 'Confirm'], dlg) : null;
}}, 10000, 'To-Go erase confirm button');
confirmBtn.click();
return {{ triggered: true, multipartSeen: document.body.innerText.includes('分卷') }};
""",
            timeout=180.0,
        )

        uac_togo = _approve_uac_dialog(
            ssh_port, key_path, win_ps, qmp, out_dir / "win10-w8-uac-togo.png", log, "TOGO", timeout_secs=90
        )
        if uac_togo.get("uac_consent_triggered") and not uac_togo.get("uac_consent_dismissed"):
            togo_res = {"ok": False, "error": "UAC consent.exe was not dismissed after QMP approval attempts"}
        else:
            togo_res = _wait_gui_flash_completion(
                cdp, qmp, out_dir / "win10-w8-gui-togo-done.png", log, "TOGO", timeout_secs=1500
            )
        togo_res.update(uac_togo)
        togo_res["secs"] = round(time.monotonic() - t_togo, 1)
        out["togo_flash"] = togo_res
        log(f"[{'PASS' if togo_res['ok'] else 'FAIL'}] W8-TOGO GUI+UAC flash ({togo_res['secs']}s): uac={uac_togo}")

        out["win_total_secs"] = round(time.monotonic() - t0, 1)
        out["ok"] = bool(
            medium_il_verified
            and out["loopback_proxy_ui_ok"]
            and usb_res.get("ok")
            and usb_res.get("uac_consent_triggered")
            and togo_res.get("ok")
            and togo_res.get("uac_consent_triggered")
        )
        return out
    finally:
        if cdp is not None:
            cdp.close()
        if cdp_tunnel.poll() is None:
            cdp_tunnel.terminate()
            try:
                cdp_tunnel.wait(timeout=5)
            except subprocess.TimeoutExpired:
                cdp_tunnel.kill()
        # Restore PromptOnSecureDesktop & clean up desktop process/temp media
        try:
            win_ps(
                ssh_port,
                key_path,
                r"""
Stop-Process -Name 'goforlinux-desktop' -Force -ErrorAction SilentlyContinue
$origSd = 1
if (Test-Path 'C:\gfl-test\w8-orig-sd.txt') {
  $origSd = [int](Get-Content 'C:\gfl-test\w8-orig-sd.txt' -Raw).Trim()
}
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name PromptOnSecureDesktop -Type DWord -Value $origSd -Force
Remove-Item -Force 'C:\gfl-test\fedora45.iso' -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force 'C:\测试用户' -ErrorAction SilentlyContinue
""",
                timeout=30,
            )
        except Exception:
            pass


def verify_w8_bazzite_gui_expectations(
    togo_img: Path,
    ssh_key: Path,
    pw_plain: str,
    shot_boot1: Path,
    shot_boot2: Path,
    vfk: Any,
    find_host_gfl: Callable[[], Path],
    pick_free_port: Callable[[], int],
    ovmf_sb_code: Path,
    ovmf_sb_vars: Path,
    qmp_cls: Any,
    log: Callable[[str], None],
) -> dict[str, Any]:
    """
    Boot the Windows-GUI-flashed Bazzite To-Go SSD in a 2nd Linux OVMF Microsoft Secure Boot
    (+ uBlue MOK) VM and verify EVERY GUI-configured setting took effect in the running OS.
    """
    host_gfl = find_host_gfl()
    verify_res = subprocess.run(
        [str(host_gfl), "verify-usb", "--disk", str(togo_img), "--json"],
        text=True,
        capture_output=True,
    )
    manifest_ok = verify_res.returncode == 0

    with tempfile.TemporaryDirectory(prefix="gfl-win-w8-bazzite-") as td:
        tmp = Path(td)
        ovmf_vars = tmp / "OVMF_VARS.fd"
        enrolled_mok = vfk.extract_bazzite_mok_to_ovmf_vars(togo_img, ovmf_vars)
        if not enrolled_mok:
            shutil.copy2(ovmf_sb_vars, ovmf_vars)
        dummy_host = tmp / "host-nvme.raw"
        decoy_sha_before = vfk.create_decoy_host_disk(dummy_host, tmp)
        ssh_port = pick_free_port()
        serial_log = tmp / "serial.log"
        qmp_sock = tmp / "w8-baz.qmp.sock"
        kvm_args = ["-enable-kvm", "-cpu", "host"] if Path("/dev/kvm").exists() else ["-cpu", "max"]

        def launch() -> tuple[subprocess.Popen[bytes], Any]:
            qmp_sock.unlink(missing_ok=True)
            cmd = [
                "qemu-system-x86_64",
                *kvm_args,
                "-machine", "q35,smm=on",
                "-global", "driver=cfi.pflash01,property=secure,value=on",
                "-m", "2048",
                "-smp", "1",
                "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={ovmf_sb_code}",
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
            q = qmp_cls(qmp_sock)
            q.connect(timeout=15.0)
            return p, q

        # Boot #1
        log("[W8-Bazzite] Boot #1 under OVMF Secure Boot (+ uBlue MOK)...")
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
            b1 = vfk.ssh_exec(
                ssh_port,
                ssh_key,
                "gflgate",
                f"echo '{pw_plain}' | sudo -S -p '' bash -c 'printf \"%s|||%s\" \"$(cat /etc/locale.conf 2>/dev/null)\" \"$(systemctl show-environment 2>/dev/null | grep ^LANG=)\"'",
                timeout=30,
            )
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

        # Boot #2 deep GUI-expectation audit
        log("[W8-Bazzite] Boot #2 steady-state audit of EVERY GUI option...")
        vm2, qmp2 = launch()
        try:
            if not vfk.wait_for_ssh(ssh_port, ssh_key, "gflgate", 240):
                qmp2.screendump_png(shot_boot2)
                return {"ok": False, "error": "Boot #2 SSH timeout", "manifest_ok": manifest_ok}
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
import ctypes, hashlib, json, os, pwd, subprocess, sys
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
_, hostname = sh("hostnamectl --static 2>/dev/null || hostname")
lc = Path("/etc/locale.conf").read_text(encoding="utf-8", errors="replace").strip() if Path("/etc/locale.conf").is_file() else ""
_, sys_env = sh("systemctl show-environment 2>/dev/null || true")
_, root_sh = sh("awk -F: '$1==\"root\"{print $2}' /etc/shadow 2>/dev/null || true")
pw_ent = pwd.getpwnam("gflgate")
home = Path(pw_ent.pw_dir)

meta = json.loads(Path("/usr/local/lib/goforlinux/plan-meta.json").read_text(encoding="utf-8"))
sec = json.loads(Path("/usr/local/lib/goforlinux/plan-secrets.json").read_text(encoding="utf-8"))
env_proxy_exists = Path("/etc/environment.d/95-goforlinux-proxy.conf").exists()

kwinrc = Path("/etc/xdg/kwinrc").read_text(encoding="utf-8", errors="replace") if Path("/etc/xdg/kwinrc").is_file() else ""
fcitx_native = (home / ".config/fcitx5/profile").read_text(encoding="utf-8", errors="replace") if (home / ".config/fcitx5/profile").is_file() else ""
fcitx_flatpak = (home / ".var/app/org.fcitx.Fcitx5/config/fcitx5/profile").read_text(encoding="utf-8", errors="replace") if (home / ".var/app/org.fcitx.Fcitx5/config/fcitx5/profile").is_file() else ""

ann_src = Path("/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json")
ann_present = ann_src.is_file()
ann_seen_ok = True
if ann_present:
    stripped = bytes(b for b in ann_src.read_bytes() if b not in (0x20, 0x09, 0x0A, 0x0B, 0x0C, 0x0D))
    sha = hashlib.sha256(stripped).hexdigest()
    seen_file = home / f".local/share/bazzite/announcements_seen/{sha}"
    ann_seen_ok = seen_file.is_file() and seen_file.stat().st_uid == pw_ent.pw_uid

_, vm_map = sh("sysctl -n vm.max_map_count 2>/dev/null || echo 0")
_, user_groups = sh("id -nG gflgate 2>/dev/null || true")
_, doctor_out = sh("gfl-doctor 2>&1 || true")

print(json.dumps({
    "secure_boot_enabled": sb.strip().endswith("01"),
    "selinux": sel,
    "failed_units": [l for l in failed.splitlines() if l.strip()],
    "coredumps": [l for l in dumps.splitlines() if l.strip()],
    "togo_gflseed_remaining": togo_gflseed,
    "decoy_udisks_auto": decoy_udisks,
    "root_gib": int(gib) if gib.isdigit() else 0,
    "zram_active": "/dev/zram" in swaps,
    "hostname": hostname,
    "gecos": pw_ent.pw_gecos,
    "locale_conf": lc,
    "systemd_lang_set": "LANG=zh_CN.UTF-8" in sys_env.splitlines(),
    "pam_auth_ok": pam_check("gflgate", pw) == 0,
    "pam_bad_rejected": pam_check("gflgate", "WrongPassword!") != 0,
    "root_locked": root_sh.startswith("!") or root_sh.startswith("*"),
    "plan_secrets_proxy_clean": (sec.get("proxy_http") is None and sec.get("proxy_https") is None),
    "env_proxy_file_absent": not env_proxy_exists,
    "kwinrc_fcitx5_ok": "org.fcitx.Fcitx5.desktop" in kwinrc,
    "fcitx5_profile_pinyin_ok": ("DefaultIM=pinyin" in fcitx_native and "DefaultIM=pinyin" in fcitx_flatpak),
    "bazzite_announcement_present": ann_present,
    "bazzite_announcement_seen_ok": ann_seen_ok,
    "gaming_vm_map_count_ok": int(vm_map) >= 2147483642 if vm_map.isdigit() else False,
    "gaming_gamemode_group_ok": "gamemode" in user_groups.split(),
    "plan_meta_matches_gui": (
        meta.get("hostname") == "gfl-gui-bazzite"
        and meta.get("locale") == "zh_CN.UTF-8"
        and meta.get("ime_preset") == "pinyin"
        and meta.get("gaming_ready") is True
        and meta.get("windows_like_desktop") is True
        and meta.get("enable_ssh_server") is True
    ),
    "doctor_no_proxy_tip": "Proxy Tip" not in doctor_out,
}, ensure_ascii=False))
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
                tele["hostname"] == "gfl-gui-bazzite",
                "测试用户" in tele["gecos"],
                "LANG=zh_CN.UTF-8" in boot1_tele.get("locale_conf", ""),
                "LANG=zh_CN.UTF-8" in tele["locale_conf"],
                tele["systemd_lang_set"],
                tele["pam_auth_ok"],
                tele["pam_bad_rejected"],
                tele["root_locked"],
                tele["plan_secrets_proxy_clean"],
                tele["env_proxy_file_absent"],
                tele["kwinrc_fcitx5_ok"],
                tele["fcitx5_profile_pinyin_ok"],
                tele["bazzite_announcement_seen_ok"],
                tele["gaming_vm_map_count_ok"],
                tele["gaming_gamemode_group_ok"],
                tele["plan_meta_matches_gui"],
                tele["doctor_no_proxy_tip"],
                tele["boot2_screenshot_bytes"] > 15000,
            ]
        )
        tele["ok"] = ok
        tele["screenshots"] = [str(shot_boot1), str(shot_boot2)]
        return tele
