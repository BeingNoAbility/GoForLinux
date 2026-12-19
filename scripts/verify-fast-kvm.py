#!/usr/bin/env python3
"""
GoForLinux L2 Headless Telemetry Micro-KVM Verification Harness.

Zero-screenshot, structured serial/SSH telemetry verification:
  - direct-initrd (~15-30s):
      Boots the REAL upstream Fedora Live kernel + multi-stream initrd + GoForLinux
      `live-overlay-wipe.img` via QEMU `-kernel` / `-initrd` + `console=ttyS0`, proving
      Dracut `20-apply-live-updates.sh` merges `/updates/*` into `$NEWROOT` without
      clobbering `/lib -> usr/lib`, installs `gfl-live-boot.service`, and runs real
      `gfl-agent storage-guard` against a live VirtIO disk.
  - togo-gate (~90-150s, mandatory release gate for `build-togo-images.yml`):
      1. Runs L0 static offline audit (`scripts/verify-upstream-contracts.py togo`).
      2. Rootlessly builds a 36 GiB To-Go virtual SSD (`gfl build-virtual-togo`).
      3. Enrolls Bazzite's `EFI/BOOT/ublue-secureboot.der` via `virt-fw-vars --add-mok` when present.
      4. Boots Boot #1 -> verifies seed + GFLSEED wipe/P3 deletion -> reboots -> Boot #2 under
         strict OVMF Microsoft Secure Boot, collecting structured telemetry (`SecureBoot`,
         `getenforce`, `systemctl --failed`, `coredumpctl`, SELinux AVC denials, `gfl-doctor`).

Pure Python 3 stdlib (zero external pip dependencies).
"""

from __future__ import annotations

import argparse
import base64
import gzip
import hashlib
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
CATALOG_PATH = REPO_ROOT / "catalog" / "catalog.v1.json"
CACHE_ROOT = Path.home() / ".cache" / "goforlinux-e2e"
OVMF_SB_CODE = Path("/usr/share/OVMF/OVMF_CODE_4M.ms.fd")
OVMF_SB_VARS = Path("/usr/share/OVMF/OVMF_VARS_4M.ms.fd")
SHIM_LOCK_GUID = "605dab50-e046-4300-abb6-3dd810dd8b23"


def find_gfl_binary(explicit: str | None = None) -> Path:
    if explicit:
        p = Path(explicit)
        if p.is_file():
            return p
        raise FileNotFoundError(f"gfl binary not found: {p}")
    for cand in [REPO_ROOT / "target" / "release" / "gfl", REPO_ROOT / "target" / "debug" / "gfl"]:
        if cand.is_file():
            return cand
    raise FileNotFoundError("gfl binary not found; build with `cargo build --locked --release -p gfl-cli`")


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def push_cpio_newc(out: bytearray, ino: int, mode: int, nlink: int, name: str, data: bytes) -> None:
    name_b = name.encode("utf-8")
    namesize = len(name_b) + 1
    hdr = (
        f"070701{ino:08X}{mode:08X}{0:08X}{0:08X}{nlink:08X}{1700000000:08X}{len(data):08X}"
        f"{0:08X}{0:08X}{0:08X}{0:08X}{namesize:08X}{0:08X}"
    ).encode("ascii")
    out.extend(hdr)
    out.extend(name_b)
    out.append(0)
    while len(out) % 4:
        out.append(0)
    out.extend(data)
    while len(out) % 4:
        out.append(0)


def build_probe_cpio_gz(probe_script: str) -> bytes:
    buf = bytearray()
    for idx, d in enumerate(
        [
            "var",
            "var/lib",
            "var/lib/dracut",
            "var/lib/dracut/hooks",
            "var/lib/dracut/hooks/pre-pivot",
        ],
        start=1,
    ):
        push_cpio_newc(buf, idx, 0o040755, 2, d, b"")
    push_cpio_newc(
        buf,
        20,
        0o100755,
        1,
        "var/lib/dracut/hooks/pre-pivot/99-gfl-probe.sh",
        probe_script.encode("utf-8"),
    )
    push_cpio_newc(buf, 0, 0, 1, "TRAILER!!!", b"")
    while len(buf) % 512:
        buf.append(0)
    return gzip.compress(bytes(buf), compresslevel=1)


def read_iso_volume_label(iso_path: Path) -> str:
    res = subprocess.run(
        ["xorriso", "-indev", str(iso_path), "-pvd_info"],
        text=True,
        capture_output=True,
        check=True,
    )
    for line in res.stdout.splitlines():
        if line.strip().startswith("Volume Id"):
            _, val = line.split(":", 1)
            return val.strip()
    raise RuntimeError(f"could not determine ISO volume label for {iso_path}")


def cmd_direct_initrd(args: argparse.Namespace) -> int:
    cat = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    fed = next(d for d in cat["distros"] if d["adapter"] == "fedora-anaconda-live-v1")
    iso_path = Path(args.iso) if args.iso else (CACHE_ROOT / "iso" / fed["iso"]["filename"])
    if not iso_path.is_file():
        print(f"ERROR: Fedora Live ISO not found at {iso_path}", file=sys.stderr)
        return 2
    gfl_bin = find_gfl_binary(args.gfl)
    vol_label = read_iso_volume_label(iso_path)
    print(f"[L2 direct-initrd] ISO={iso_path.name} (CDLABEL={vol_label})")

    t0 = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="gfl-l2-initrd-") as td:
        tmp = Path(td)
        # 1. Generate real GoForLinux Fedora Live overlay (`gfl/live-overlay-wipe.img`)
        fixture_intent = json.loads((REPO_ROOT / "tests/fixtures/fedora-cn-wipe.json").read_text())
        intent_p = tmp / "intent.json"
        intent_p.write_text(json.dumps(fixture_intent))
        gen_dir = tmp / "gen"
        subprocess.run(
            [str(gfl_bin), "generate", "--intent", str(intent_p), "--out", str(gen_dir)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        overlay_img = gen_dir / "gfl" / "live-overlay-wipe.img"
        if not overlay_img.is_file():
            print(f"ERROR: missing {overlay_img}", file=sys.stderr)
            return 1

        # 2. Extract kernel + initrd from real Fedora Live ISO (~3 seconds)
        vmlinuz = tmp / "vmlinuz"
        orig_initrd = tmp / "orig-initrd"
        for inner, out_p in [
            ("/boot/x86_64/loader/linux", vmlinuz),
            ("/boot/x86_64/loader/initrd", orig_initrd),
        ]:
            subprocess.run(
                ["xorriso", "-osirrox", "on", "-indev", str(iso_path), "-extract", inner, str(out_p)],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )

        # 3. Concatenate stock initrd + GoForLinux multi-initrd overlay + 1 KiB pre-pivot probe hook
        probe_script = r"""#!/bin/sh
OUT="/dev/ttyS0"
[ -w "$OUT" ] || OUT="/dev/console"
{
  lib_symlink=0; [ -L "$NEWROOT/lib" ] && lib_symlink=1
  agent_exec=0; agent_ver=""
  if [ -x "$NEWROOT/usr/local/bin/gfl-agent" ]; then
    agent_ver=$("$NEWROOT/usr/local/bin/gfl-agent" --version 2>/dev/null || true)
    agent_ver=${agent_ver%%
*}
    [ -n "$agent_ver" ] && agent_exec=1
  fi
  ks_wipe=0
  if [ -f "$NEWROOT/usr/share/anaconda/interactive-defaults.ks" ] && grep -q '^# GFL_INSTALL_MODE=wipe' "$NEWROOT/usr/share/anaconda/interactive-defaults.ks"; then
    ks_wipe=1
  fi
  svc_present=0; [ -f "$NEWROOT/etc/systemd/system/gfl-live-boot.service" ] && svc_present=1
  svc_wants=0; [ -L "$NEWROOT/etc/systemd/system/multi-user.target.wants/gfl-live-boot.service" ] && svc_wants=1
  preset_present=0
  grep -q '^enable gfl-live-boot\.service$' "$NEWROOT/etc/systemd/system-preset/00-gfl-live-boot.preset" 2>/dev/null && preset_present=1
  sg_vda=0
  if [ "$agent_exec" = 1 ]; then
    "$NEWROOT/usr/local/bin/gfl-agent" storage-guard --mode fedora-kickstart --out-ks /tmp/probe-sg.ks >/dev/null 2>&1 || true
    grep -q '^ignoredisk --only-use=vda' /tmp/probe-sg.ks 2>/dev/null && sg_vda=1
  fi
  echo "GFL_DIRECT_INITRD_JSON={\"lib_symlink\":${lib_symlink},\"agent_exec\":${agent_exec},\"agent_ver\":\"${agent_ver}\",\"ks_wipe\":${ks_wipe},\"svc_present\":${svc_present},\"svc_wants\":${svc_wants},\"preset_present\":${preset_present},\"sg_vda\":${sg_vda}}"
} > "$OUT" 2>&1
sync
echo o > /proc/sysrq-trigger 2>/dev/null || poweroff -f 2>/dev/null || true
"""
        probe_gz = build_probe_cpio_gz(probe_script)
        combined = tmp / "combined-initrd.img"
        with combined.open("wb") as f:
            for part in [orig_initrd.read_bytes(), overlay_img.read_bytes(), probe_gz]:
                f.write(part)
                rem = len(part) % 4
                if rem:
                    f.write(b"\x00" * (4 - rem))

        # 4. Create sparse 12 GiB dummy internal target disk for live storage-guard verification
        target_disk = tmp / "target.raw"
        with target_disk.open("wb") as f:
            f.truncate(12 * 1024 * 1024 * 1024)

        kvm_args = ["-enable-kvm", "-cpu", "host"] if Path("/dev/kvm").exists() else ["-cpu", "max"]
        qemu_cmd = [
            "qemu-system-x86_64",
            *kvm_args,
            "-machine", "q35",
            "-m", "2048",
            "-smp", "2",
            "-nographic",
            "-no-reboot",
            "-kernel", str(vmlinuz),
            "-initrd", str(combined),
            "-append", f"root=live:CDLABEL={vol_label} rd.live.image console=ttyS0,115200 sysrq_always_enabled=1 quiet",
            "-drive", f"file={iso_path},media=cdrom,readonly=on,if=ide",
            "-drive", f"file={target_disk},format=raw,if=virtio",
        ]
        res = subprocess.run(qemu_cmd, text=True, capture_output=True, timeout=args.timeout)
        elapsed = time.monotonic() - t0
        combined_out = res.stdout + "\n" + res.stderr
        match = re.search(r"GFL_DIRECT_INITRD_JSON=(\{[^\r\n]+\})", combined_out)
        if not match:
            print(f"[FAIL] direct-initrd ({elapsed:.1f}s): missing telemetry line; tail:\n{combined_out[-1500:]}")
            return 1
        data = json.loads(match.group(1))
        ok = all(
            [
                data.get("lib_symlink") == 1,
                data.get("agent_exec") == 1,
                data.get("ks_wipe") == 1,
                data.get("svc_present") == 1,
                data.get("svc_wants") == 1,
                data.get("preset_present") == 1,
                data.get("sg_vda") == 1,
            ]
        )
        result = {"ok": ok, "elapsed_secs": round(elapsed, 1), "telemetry": data}
        if args.json_out:
            Path(args.json_out).write_text(json.dumps(result, indent=2) + "\n")
        print(f"[{'PASS' if ok else 'FAIL'}] direct-initrd ({elapsed:.1f}s): {json.dumps(data)}")
        return 0 if ok else 1


def _enroll_der_into_ovmf_vars(der_paths: list[Path], out_vars: Path) -> bool:
    valid_ders = [p for p in der_paths if p.is_file() and p.stat().st_size > 0]
    if not valid_ders or not shutil.which("virt-fw-vars") or not shutil.which("openssl"):
        return False
    pems: list[Path] = []
    try:
        cmd = [
            "virt-fw-vars",
            "--input", str(OVMF_SB_VARS),
            "--output", str(out_vars),
        ]
        for idx, der_path in enumerate(valid_ders):
            pem = out_vars.parent / f"{out_vars.name}.mok{idx}.pem"
            subprocess.run(
                ["openssl", "x509", "-inform", "DER", "-in", str(der_path), "-out", str(pem)],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            pems.append(pem)
            cmd += ["--add-db", SHIM_LOCK_GUID, str(pem), "--add-mok", SHIM_LOCK_GUID, str(pem)]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        return True
    finally:
        for pem in pems:
            pem.unlink(missing_ok=True)


def extract_bazzite_mok_to_ovmf_vars(togo_img: Path, out_vars: Path) -> bool:
    """
    If ESP contains `/EFI/BOOT/ublue-secureboot.der`, enroll it into OVMF `db` + `MokList`
    via `virt-fw-vars`. Prefers 100% rootless GPT + `mcopy` extraction.
    """
    extra_ders: list[Path] = []
    cached_der = CACHE_ROOT / "bazzite-sb-pubkey.der"
    if cached_der.is_file():
        extra_ders.append(cached_der)

    if shutil.which("mcopy") and shutil.which("virt-fw-vars") and shutil.which("openssl"):
        try:
            with togo_img.open("rb") as f:
                f.seek(512)
                hdr = f.read(92)
                if len(hdr) >= 92 and hdr[:8] == b"EFI PART":
                    part_lba = struct.unpack_from("<Q", hdr, 72)[0]
                    num_parts = struct.unpack_from("<I", hdr, 80)[0]
                    ent_size = struct.unpack_from("<I", hdr, 84)[0]
                    f.seek(part_lba * 512)
                    table = f.read(min(num_parts, 128) * ent_size)
                    der_tmp = out_vars.parent / f"{out_vars.name}.ublue.der"
                    for idx in range(min(num_parts, 128)):
                        off = idx * ent_size
                        entry = table[off : off + ent_size]
                        if len(entry) < 56 or entry[:16] == b"\x00" * 16:
                            continue
                        first_lba = struct.unpack_from("<Q", entry, 32)[0]
                        if first_lba == 0:
                            continue
                        der_tmp.unlink(missing_ok=True)
                        res = subprocess.run(
                            [
                                "mcopy",
                                "-n",
                                "-i",
                                f"{togo_img}@@{first_lba * 512}",
                                "::/EFI/BOOT/ublue-secureboot.der",
                                str(der_tmp),
                            ],
                            stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL,
                        )
                        if res.returncode == 0 and der_tmp.is_file() and der_tmp.stat().st_size > 0:
                            ok = _enroll_der_into_ovmf_vars([der_tmp, *extra_ders], out_vars)
                            der_tmp.unlink(missing_ok=True)
                            if ok:
                                return True
                    der_tmp.unlink(missing_ok=True)
        except OSError:
            pass

    cached_vars = CACHE_ROOT / "OVMF_VARS_4M.ms+ublue.fd"
    if cached_vars.is_file():
        shutil.copy2(cached_vars, out_vars)
        return True

    if not shutil.which("virt-fw-vars") or not shutil.which("openssl"):
        return False
    su = [] if os.geteuid() == 0 else ["sudo", "-n"]
    loop_res = subprocess.run(
        [*su, "losetup", "--find", "--partscan", "--read-only", "--show", str(togo_img)],
        text=True,
        capture_output=True,
    )
    if loop_res.returncode != 0:
        return False
    loop_dev = loop_res.stdout.strip()
    mnt = Path(tempfile.mkdtemp(prefix="gfl-l2-mok-"))
    try:
        subprocess.run([*su, "udevadm", "settle"], check=False)
        for p in sorted(Path("/dev").glob(f"{Path(loop_dev).name}p*")):
            blk = subprocess.run([*su, "blkid", "-s", "TYPE", "-o", "value", str(p)], text=True, capture_output=True)
            if blk.stdout.strip() == "vfat":
                if subprocess.run([*su, "mount", "-o", "ro", str(p), str(mnt)]).returncode == 0:
                    der = mnt / "EFI" / "BOOT" / "ublue-secureboot.der"
                    if _enroll_der_into_ovmf_vars([der, *extra_ders], out_vars):
                        return True
                    break
        return False
    finally:
        subprocess.run([*su, "umount", "-R", str(mnt)], check=False, stderr=subprocess.DEVNULL)
        subprocess.run([*su, "losetup", "-d", loop_dev], check=False, stderr=subprocess.DEVNULL)
        shutil.rmtree(mnt, ignore_errors=True)


def ssh_exec(port: int, key_path: Path, user: str, cmd: str, timeout: int = 30) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [
            "ssh",
            "-i", str(key_path),
            "-p", str(port),
            "-o", "StrictHostKeyChecking=no",
            "-o", "UserKnownHostsFile=/dev/null",
            "-o", "BatchMode=yes",
            "-o", "ConnectTimeout=5",
            f"{user}@127.0.0.1",
            cmd,
        ],
        text=True,
        capture_output=True,
        timeout=timeout,
    )


def wait_for_ssh(port: int, key_path: Path, user: str, timeout_secs: int) -> bool:
    deadline = time.monotonic() + timeout_secs
    while time.monotonic() < deadline:
        try:
            r = ssh_exec(port, key_path, user, "echo READY", timeout=8)
            if r.returncode == 0 and "READY" in r.stdout:
                return True
        except subprocess.TimeoutExpired:
            pass
        time.sleep(3)
    return False


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1024 * 1024)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def create_decoy_host_disk(path: Path, tmp_dir: Path, *, with_decoy_gflseed: bool = True) -> str:
    """
    Create a 64 MiB unprivileged GPT host disk. When `with_decoy_gflseed=True`, formats
    partition 1 as a poisoned FAT32 `GFLSEED` volume with decoy `gfl/togo/plan-meta.json`;
    otherwise formats a normal `HOSTDATA` FAT32 partition.
    Returns the pre-boot SHA-256 digest of the whole disk image so Boot #2 proves zero
    host-disk mutations.
    """
    part_start_lba = 2048
    part_size_mib = 34
    label = "GFLSEED" if with_decoy_gflseed else "HOSTDATA"
    with path.open("wb") as f:
        f.truncate(64 * 1024 * 1024)
    subprocess.run(
        [
            "sgdisk",
            "--clear",
            f"--new=1:{part_start_lba}:+{part_size_mib}M",
            "--typecode=1:0700",
            f"--change-name=1:{label}",
            str(path),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    fat_img = tmp_dir / "decoy-host.fat"
    with fat_img.open("wb") as f:
        f.truncate(part_size_mib * 1024 * 1024)
    subprocess.run(
        ["mkfs.vfat", "-F", "32", "-n", label, str(fat_img)],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    if with_decoy_gflseed and shutil.which("mmd") and shutil.which("mcopy"):
        decoy_meta = tmp_dir / "decoy-plan-meta.json"
        decoy_meta.write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "username": "decoyuser",
                    "display_name": "Decoy Host",
                    "hostname": "decoy-host",
                    "locale": "fr_FR.UTF-8",
                    "timezone": "Europe/Paris",
                }
            ),
            encoding="utf-8",
        )
        subprocess.run(["mmd", "-i", str(fat_img), "::/gfl", "::/gfl/togo"], check=True)
        subprocess.run(
            ["mcopy", "-i", str(fat_img), str(decoy_meta), "::/gfl/togo/plan-meta.json"],
            check=True,
        )
    with path.open("r+b") as dst, fat_img.open("rb") as src:
        dst.seek(part_start_lba * 512)
        shutil.copyfileobj(src, dst)
    fat_img.unlink(missing_ok=True)
    return sha256_file(path)


def dump_togo_timeout_diagnostics(togo_disk: Path) -> None:
    """
    Mount the guest Btrfs root partition read-only after killing a timed-out QEMU VM so CI logs
    immediately expose `/var/log/goforlinux.log`, partition state, and critical `journalctl` lines
    (never failing blindly on distributions whose kernel cmdline omits `console=ttyS0`).
    """
    su = [] if os.geteuid() == 0 else ["sudo", "-n"]
    if su and subprocess.run([*su, "true"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode != 0:
        print("[diag] Skipping offline disk forensics (no root/passwordless sudo)")
        return
    loop_res = subprocess.run(
        [*su, "losetup", "--find", "--partscan", "--read-only", "--show", str(togo_disk)],
        text=True,
        capture_output=True,
    )
    if loop_res.returncode != 0:
        print(f"[diag] losetup failed: {loop_res.stderr.strip()}")
        return
    loop_dev = loop_res.stdout.strip()
    mnt = Path(tempfile.mkdtemp(prefix="gfl-l2-diag-"))
    try:
        subprocess.run([*su, "udevadm", "settle"], check=False)
        lsblk = subprocess.run(
            [*su, "lsblk", "-o", "NAME,SIZE,FSTYPE,LABEL", loop_dev],
            text=True,
            capture_output=True,
        )
        print(f"[diag] Guest partitions:\n{lsblk.stdout.strip()}")
        root_part = None
        for p in sorted(Path("/dev").glob(f"{Path(loop_dev).name}p*")):
            blk = subprocess.run([*su, "blkid", "-s", "TYPE", "-o", "value", str(p)], text=True, capture_output=True)
            if blk.stdout.strip() == "btrfs":
                root_part = p
                break
        if not root_part:
            print("[diag] No btrfs root partition found on guest disk")
            return
        if subprocess.run([*su, "mount", "-o", "ro,norecovery", str(root_part), str(mnt)], stderr=subprocess.DEVNULL).returncode != 0:
            if subprocess.run([*su, "mount", "-o", "ro", str(root_part), str(mnt)]).returncode != 0:
                print(f"[diag] Failed to mount {root_part} read-only")
                return
        log_cands = [mnt / "var" / "log" / "goforlinux.log", *sorted(mnt.glob("ostree/deploy/*/var/log/goforlinux.log"))]
        found_log = False
        for glog in log_cands:
            if glog.is_file():
                found_log = True
                txt = subprocess.run([*su, "cat", str(glog)], text=True, capture_output=True).stdout
                print(f"[diag] {glog.relative_to(mnt)} (tail):\n{txt[-3000:]}")
                break
        if not found_log:
            print("[diag] /var/log/goforlinux.log does NOT exist on guest disk")
        j_cands = [mnt / "var" / "log" / "journal", *sorted(mnt.glob("ostree/deploy/*/var/log/journal"))]
        for jdir in j_cands:
            if jdir.is_dir():
                jout = subprocess.run(
                    [*su, "journalctl", "-D", str(jdir), "--no-pager"],
                    text=True,
                    capture_output=True,
                ).stdout
                hits = [
                    ln for ln in jout.splitlines()
                    if any(k in ln.lower() for k in (
                        "gfl-togo", "gfl-firstboot", "sshd", "gflgate", "ordering cycle",
                        "failed", "error", "emergency", "avc", "denied", "gflseed", "security block",
                    ))
                ]
                print(f"[diag] journalctl ({len(jout.splitlines())} total lines, {len(hits)} interesting; showing last 50):")
                for ln in hits[-50:]:
                    print(f"  {ln}")
                break
    finally:
        subprocess.run([*su, "umount", "-R", str(mnt)], check=False, stderr=subprocess.DEVNULL)
        subprocess.run([*su, "losetup", "-d", loop_dev], check=False, stderr=subprocess.DEVNULL)
        shutil.rmtree(mnt, ignore_errors=True)


def cmd_togo_gate(args: argparse.Namespace) -> int:
    t0 = time.monotonic()
    img_path = Path(args.image)
    if not img_path.is_file():
        print(f"ERROR: To-Go image not found at {img_path}", file=sys.stderr)
        return 2
    if not OVMF_SB_CODE.is_file() or not OVMF_SB_VARS.is_file():
        print("ERROR: OVMF_CODE_4M.ms.fd / OVMF_VARS_4M.ms.fd missing (install ovmf)", file=sys.stderr)
        return 2

    is_multipart_part = bool(re.search(r"\.part[0-9]{2,}$", img_path.name))
    # Step 1: Mandatory L0 offline static gate first (fast-fail in ~15s before spawning QEMU!)
    if not args.skip_l0 and not is_multipart_part:
        l0 = subprocess.run(
            [
                sys.executable,
                str(REPO_ROOT / "scripts" / "verify-upstream-contracts.py"),
                "togo",
                "--image", str(img_path),
                "--distro", args.distro,
            ]
        )
        if l0.returncode != 0:
            print("[FAIL] togo-gate aborted: L0 static contract check failed!")
            return 1

    gfl_bin = find_gfl_binary(args.gfl)
    cat = json.loads(CATALOG_PATH.read_text(encoding="utf-8"))
    distro = next(d for d in cat["distros"] if d["id"] == args.distro)
    is_atomic = distro["adapter"] == "fedora-atomic-v1"
    family = distro["family"]

    expected_locale = args.locale or ("zh_CN.UTF-8" if args.region == "cn" else "en_US.UTF-8")
    expected_tz = args.timezone or ("Asia/Shanghai" if args.region == "cn" else "UTC")
    expected_ime = args.ime or ("pinyin" if args.region == "cn" else "none")
    display_name = args.display_name or ("测试用户" if args.region == "cn" else "ToGo Gate")

    with tempfile.TemporaryDirectory(prefix=f"gfl-l2-togo-{args.distro}-") as td:
        tmp = Path(td)
        ssh_key = tmp / "id_ed25519"
        subprocess.run(
            ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(ssh_key)],
            check=True,
        )
        ssh_pub = (tmp / "id_ed25519.pub").read_text(encoding="utf-8").strip()
        pw_plain = "GflGate2026!"
        pw_hash = subprocess.run(
            [str(gfl_bin), "hash-password", "--password", pw_plain],
            text=True,
            capture_output=True,
            check=True,
        ).stdout.strip()

        intent = {
            "schema_version": 1,
            "target": {"distro_id": args.distro, "safety_mode": "interactive_storage", "include_live_entry": True},
            "identity": {
                "display_name": display_name,
                "username": "gflgate",
                "password_sha512": pw_hash,
                "hostname": "gfl-togo-gate",
                "auto_login": bool(args.auto_login),
                "ssh_authorized_keys": [ssh_pub],
                "enable_ssh_server": True,
            },
            "localization": {
                "locale": expected_locale,
                "timezone": expected_tz,
                "keyboard_layout": "us",
                "region_profile": args.region,
            },
            "network": {"wifi": None, "proxy": {"mode": "none"}},
            "mirrors": {},
            "experience": {
                "ime_preset": expected_ime,
                "cjk_font_tuning": expected_ime != "none",
                "multimedia_codecs": False,
                "auto_gpu_driver": False,
                "gaming_ready": True,
                "windows_like_desktop": False,
                "dev_toolchain": False,
                "container_runtime": "none",
            },
            "software": {"preset_ids": [], "curated_ids": [], "flatpak_ids": []},
            "output": {"mode": "linux_to_go"},
        }
        intent_p = tmp / "intent.json"
        intent_p.write_text(json.dumps(intent, indent=2))

        togo_disk = tmp / "togo-ssd.img"
        print(
            f"[L2 togo-gate] Building 36 GiB virtual To-Go SSD for {args.distro} "
            f"(locale={expected_locale}, tz={expected_tz}, multipart={is_multipart_part})..."
        )
        build_cmd = [
            str(gfl_bin),
            "build-virtual-togo",
            "--intent", str(intent_p),
            "--image", str(img_path),
            "--out", str(togo_disk),
            "--size-gib", "36",
        ]
        if args.offline_cache_dir:
            build_cmd += ["--bundle-packages", "--offline-cache-dir", str(args.offline_cache_dir)]
        subprocess.run(build_cmd, check=True)

        # Verify built To-Go virtual SSD directly with unified `gfl verify-usb`
        verify_res = subprocess.run(
            [str(gfl_bin), "verify-usb", "--disk", str(togo_disk)],
            text=True,
            capture_output=True,
        )
        if verify_res.returncode != 0:
            print(f"[FAIL] gfl verify-usb rejected built To-Go disk:\n{verify_res.stdout}\n{verify_res.stderr}")
            return 1

        ovmf_vars = tmp / "OVMF_VARS.fd"
        enrolled_mok = False
        if is_atomic:
            enrolled_mok = extract_bazzite_mok_to_ovmf_vars(togo_disk, ovmf_vars)
        if not enrolled_mok:
            shutil.copy2(OVMF_SB_VARS, ovmf_vars)

        dummy_host = tmp / "host-nvme.raw"
        decoy_sha_before = create_decoy_host_disk(
            dummy_host,
            tmp,
            with_decoy_gflseed=not args.no_decoy_gflseed,
        )
        print(
            f"[L2 togo-gate] Armed host disk "
            f"(decoy_gflseed={not args.no_decoy_gflseed}, sha256={decoy_sha_before[:16]}...)"
        )

        ssh_port = pick_free_port()
        serial_log = tmp / "serial.log"
        qemu_stderr = tmp / "qemu.stderr.log"
        kvm_args = ["-enable-kvm", "-cpu", "host"] if Path("/dev/kvm").exists() else ["-cpu", "max"]

        def launch_vm() -> subprocess.Popen[bytes]:
            netdev = f"user,id=net0,hostfwd=tcp:127.0.0.1:{ssh_port}-:22"
            if args.offline:
                netdev += ",restrict=on"
            cmd = [
                "qemu-system-x86_64",
                *kvm_args,
                "-machine", "q35,smm=on",
                "-global", "driver=cfi.pflash01,property=secure,value=on",
                "-m", "2048",
                "-smp", "2",
                "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={OVMF_SB_CODE}",
                "-drive", f"if=pflash,format=raw,unit=1,file={ovmf_vars}",
                "-display", "none",
                "-vga", "std",
                "-serial", f"file:{serial_log}",
                "-netdev", netdev,
                "-device", "virtio-net-pci,netdev=net0",
                "-device", "qemu-xhci,id=xhci",
                "-drive", f"id=togo,file={togo_disk},format=raw,if=none",
                "-device", "usb-storage,bus=xhci.0,drive=togo,bootindex=1",
                "-drive", f"file={dummy_host},format=raw,if=virtio",
            ]
            return subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=open(qemu_stderr, "wb"))

        # Boot #1: First-boot seeding + GFLSEED wipe + P3 deletion
        print(f"[L2 togo-gate] Boot #1 under OVMF Microsoft Secure Boot (mok={enrolled_mok})...")
        vm = launch_vm()
        boot1_timed_out = False
        try:
            if not wait_for_ssh(ssh_port, ssh_key, "gflgate", args.boot_timeout):
                tail = serial_log.read_text(errors="replace")[-1200:] if serial_log.is_file() else ""
                err_tail = qemu_stderr.read_text(errors="replace")[-800:] if qemu_stderr.is_file() else ""
                print(f"[FAIL] Boot #1 did not reach SSH before timeout (rc={vm.poll()}).\nQEMU stderr:\n{err_tail}\nSerial tail:\n{tail}")
                boot1_timed_out = True
                return 1
            print("[L2 togo-gate] Boot #1 SSH online; waiting for togo-seeded.done & capturing Boot #1 locale telemetry...")
            for _ in range(30):
                r = ssh_exec(ssh_port, ssh_key, "gflgate", "test -f /var/lib/goforlinux/togo-seeded.done && echo OK")
                if "OK" in r.stdout:
                    break
                time.sleep(2)
            boot1_probe_py = r"""
import json, subprocess, time
from pathlib import Path

def sh(c):
    return subprocess.run(c, shell=True, text=True, capture_output=True).stdout.strip()

lc = Path("/etc/locale.conf").read_text(encoding="utf-8", errors="replace").strip() if Path("/etc/locale.conf").is_file() else ""
se = sh("systemctl show-environment 2>/dev/null || true")
dm_pid = "0"
for _ in range(15):
    dm_pid = sh("systemctl show -p MainPID --value display-manager.service 2>/dev/null || echo 0")
    if dm_pid.isdigit() and int(dm_pid) > 0 and Path(f"/proc/{dm_pid}/environ").is_file():
        break
    time.sleep(1)
dm_env = (
    Path(f"/proc/{dm_pid}/environ").read_bytes().replace(b"\x00", b"\n").decode("utf-8", "replace")
    if dm_pid.isdigit() and int(dm_pid) > 0 and Path(f"/proc/{dm_pid}/environ").is_file()
    else ""
)
print(json.dumps({"locale_conf": lc, "systemd_env": se, "dm_env": dm_env}))
"""
            b1_b64 = base64.b64encode(boot1_probe_py.encode("utf-8")).decode("ascii")
            b1_res = ssh_exec(
                ssh_port,
                ssh_key,
                "gflgate",
                f"echo '{pw_plain}' | sudo -S -p '' python3 -c \"$(echo {b1_b64} | base64 -d)\"",
                timeout=45,
            )
            try:
                boot1_tele = json.loads(b1_res.stdout.splitlines()[-1])
            except Exception:
                boot1_tele = {"locale_conf": "", "systemd_env": "", "dm_env": ""}
            ssh_exec(ssh_port, ssh_key, "gflgate", f"echo '{pw_plain}' | sudo -S poweroff || true")
            vm.wait(timeout=45)
        finally:
            if vm.poll() is None:
                vm.kill()
                vm.wait()
            if boot1_timed_out:
                dump_togo_timeout_diagnostics(togo_disk)

        # Boot #2: Strict steady-state telemetry audit
        print("[L2 togo-gate] Boot #2 under strict Secure Boot & SELinux Enforcing...")
        vm2 = launch_vm()
        boot2_timed_out = False
        try:
            if not wait_for_ssh(ssh_port, ssh_key, "gflgate", args.boot_timeout):
                print("[FAIL] Boot #2 did not reach SSH before timeout")
                boot2_timed_out = True
                return 1
            telemetry_py = r"""
import ctypes, glob, json, subprocess, sys
from pathlib import Path

def sh(c):
    p = subprocess.run(c, shell=True, text=True, capture_output=True)
    return p.returncode, p.stdout.strip()

def pam_auth_check(service: str, username: str, password: str) -> int:
    class PamMessage(ctypes.Structure):
        _fields_ = [("msg_style", ctypes.c_int), ("msg", ctypes.c_char_p)]
    class PamResponse(ctypes.Structure):
        _fields_ = [("resp", ctypes.c_char_p), ("resp_retcode", ctypes.c_int)]
    CONV_FUNC = ctypes.CFUNCTYPE(
        ctypes.c_int,
        ctypes.c_int,
        ctypes.POINTER(ctypes.POINTER(PamMessage)),
        ctypes.POINTER(ctypes.POINTER(PamResponse)),
        ctypes.c_void_p,
    )
    class PamConv(ctypes.Structure):
        _fields_ = [("conv", CONV_FUNC), ("appdata_ptr", ctypes.c_void_p)]

    libpam = ctypes.CDLL("libpam.so.0")
    libc = ctypes.CDLL("libc.so.6")
    libc.calloc.restype = ctypes.c_void_p
    libc.calloc.argtypes = [ctypes.c_size_t, ctypes.c_size_t]
    libc.strdup.restype = ctypes.c_void_p
    libc.strdup.argtypes = [ctypes.c_char_p]

    pw_bytes = password.encode("utf-8")
    def conv_cb(num_msg, msg_ptr, resp_ptr, appdata):
        arr_ptr = libc.calloc(num_msg, ctypes.sizeof(PamResponse))
        if not arr_ptr:
            return 19
        resp_arr = ctypes.cast(arr_ptr, ctypes.POINTER(PamResponse))
        for i in range(num_msg):
            style = msg_ptr[i].contents.msg_style
            if style in (1, 2):
                resp_arr[i].resp = ctypes.cast(libc.strdup(pw_bytes), ctypes.c_char_p)
                resp_arr[i].resp_retcode = 0
        resp_ptr[0] = resp_arr
        return 0

    conv = PamConv(CONV_FUNC(conv_cb), None)
    handle = ctypes.c_void_p()
    rc = libpam.pam_start(service.encode(), username.encode(), ctypes.byref(conv), ctypes.byref(handle))
    if rc != 0:
        return rc
    try:
        return int(libpam.pam_authenticate(handle, 0))
    finally:
        libpam.pam_end(handle, 0)

is_atomic = sys.argv[1] == "1"
family = sys.argv[2]
expected_locale = sys.argv[3]
pw_plain = sys.argv[4]

_, sb = sh("od -An -tx1 /sys/firmware/efi/efivars/SecureBoot-* 2>/dev/null || true")
_, sel = sh("getenforce 2>/dev/null || echo none")
_, failed = sh("systemctl --failed --no-legend --plain 2>/dev/null || true")
_, dumps = sh("coredumpctl list --no-legend 2>/dev/null || true")
_, avc = sh("journalctl -k --no-pager 2>/dev/null | grep -i 'avc:.*denied' | head -n 10 || true")
_, doc = sh("gfl-doctor --json 2>/dev/null || /usr/local/bin/gfl-agent doctor --json 2>/dev/null || /usr/bin/gfl-agent doctor --json")

# Check GFLSEED specifically on the booted To-Go parent disk (decoy host VirtIO disk vda1 MUST keep its GFLSEED!)
mp = "/sysroot" if is_atomic else "/"
_, root_src = sh(f"findmnt -no SOURCE {mp} | sed 's/\\[.*//'")
_, root_pk = sh(f"lsblk -no PKNAME {root_src} 2>/dev/null | head -n1")
togo_gflseed = ""
if root_pk:
    _, lsblk_labels = sh(f"lsblk -no NAME,LABEL /dev/{root_pk} 2>/dev/null || true")
    for line in lsblk_labels.splitlines():
        if "GFLSEED" in line:
            togo_gflseed = line.strip()
_, decoy_udisks = sh("udevadm info --query=property --name=/dev/vda1 2>/dev/null | grep '^UDISKS_AUTO=' || true")

_, gib = sh(f"df -BG --output=size {mp} | tail -n1 | tr -dc '0-9'")
_, swaps = sh("cat /proc/swaps")
locale_conf = Path("/etc/locale.conf").read_text(encoding="utf-8", errors="replace").strip() if Path("/etc/locale.conf").is_file() else ""
_, sys_env = sh("systemctl show-environment 2>/dev/null || true")
_, root_shadow = sh("awk -F: '$1==\"root\"{print $2}' /etc/shadow 2>/dev/null || true")

pam_ok_rc = pam_auth_check("login", "gflgate", pw_plain)
pam_bad_rc = pam_auth_check("login", "gflgate", "WrongPassword123!")

lang_prefix = expected_locale.split(".")[0]
mo_files = glob.glob(f"/usr/share/locale/{lang_prefix}/LC_MESSAGES/*.mo") if lang_prefix != "en_US" else ["ok"]
_, sessions_out = sh("loginctl list-sessions --no-legend 2>/dev/null || true")
autologin_cfg_present = any(
    Path(p).is_file() and "gflgate" in Path(p).read_text(encoding="utf-8", errors="replace")
    for p in (
        "/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf",
        "/etc/sddm.conf.d/50-goforlinux-autologin.conf",
        "/etc/gdm3/custom.conf",
        "/etc/gdm/custom.conf",
    )
)
seat0_session_active = any("gflgate" in line and "seat0" in line for line in sessions_out.splitlines())

print(json.dumps({
    "secure_boot_enabled": sb.strip().endswith("01"),
    "selinux": sel,
    "failed_units": [l for l in failed.splitlines() if l.strip()],
    "coredumps": [l for l in dumps.splitlines() if l.strip()],
    "avc_denials": [l for l in avc.splitlines() if l.strip()],
    "togo_gflseed_remaining": togo_gflseed,
    "decoy_udisks_auto": decoy_udisks,
    "root_gib": int(gib) if gib.isdigit() else 0,
    "zram_active": "/dev/zram" in swaps,
    "locale_conf": locale_conf,
    "systemd_lang_set": f"LANG={expected_locale}" in sys_env.splitlines(),
    "locale_mo_count": len(mo_files),
    "pam_auth_ok": pam_ok_rc == 0,
    "pam_bad_rejected": pam_bad_rc != 0,
    "root_locked": root_shadow.startswith("!") or root_shadow.startswith("*"),
    "autologin_cfg_present": autologin_cfg_present,
    "seat0_session_active": seat0_session_active,
    "doctor": json.loads(doc) if doc.startswith("{") else {"ok": False, "raw": doc},
}))
"""
            tele_b64 = base64.b64encode(telemetry_py.encode("utf-8")).decode("ascii")
            res = ssh_exec(
                ssh_port,
                ssh_key,
                "gflgate",
                f"echo '{pw_plain}' | sudo -S -p '' python3 -c \"$(echo {tele_b64} | base64 -d)\" {'1' if is_atomic else '0'} {family} '{expected_locale}' '{pw_plain}'",
                timeout=60,
            )
            ssh_exec(ssh_port, ssh_key, "gflgate", f"echo '{pw_plain}' | sudo -S poweroff || true")
            vm2.wait(timeout=45)
        finally:
            if vm2.poll() is None:
                vm2.kill()
                vm2.wait()
            if boot2_timed_out:
                dump_togo_timeout_diagnostics(togo_disk)

        decoy_sha_after = sha256_file(dummy_host)
        elapsed = time.monotonic() - t0
        try:
            tele = json.loads(res.stdout.splitlines()[-1])
        except Exception:
            print(f"[FAIL] togo-gate telemetry parse error:\nstdout={res.stdout}\nstderr={res.stderr}")
            return 1

        tele["decoy_host_intact"] = decoy_sha_before == decoy_sha_after
        tele["boot1_locale_conf"] = boot1_tele.get("locale_conf", "")
        tele["boot1_systemd_lang_set"] = f"LANG={expected_locale}" in boot1_tele.get("systemd_env", "").splitlines()
        tele["boot1_dm_lang_set"] = f"LANG={expected_locale}" in boot1_tele.get("dm_env", "").splitlines()
        sel_ok = True if family == "ubuntu" else (tele["selinux"].lower() == "enforcing")
        ignored_virt_units = {"mcelog.service"}
        if is_atomic:
            ignored_virt_units.add("systemd-remount-fs.service")
        unexpected_failed = [
            u for u in tele["failed_units"] if u.strip().split()[0] not in ignored_virt_units
        ]
        tele["unexpected_failed_units"] = unexpected_failed
        autologin_ok = (not args.auto_login) or (
            tele["autologin_cfg_present"] and tele["seat0_session_active"]
        )
        ok = all(
            [
                tele["secure_boot_enabled"],
                sel_ok,
                len(unexpected_failed) == 0,
                len(tele["coredumps"]) == 0,
                tele["togo_gflseed_remaining"] == "",
                tele["decoy_host_intact"],
                tele["decoy_udisks_auto"] == "UDISKS_AUTO=0",
                tele["root_gib"] >= 32,
                tele["zram_active"],
                f"LANG={expected_locale}" in tele["boot1_locale_conf"],
                tele["boot1_systemd_lang_set"],
                tele["boot1_dm_lang_set"],
                f"LANG={expected_locale}" in tele["locale_conf"],
                tele["systemd_lang_set"],
                tele["locale_mo_count"] > 0,
                tele["pam_auth_ok"],
                tele["pam_bad_rejected"],
                tele["root_locked"],
                autologin_ok,
            ]
        )
        out_obj = {"distro": args.distro, "ok": ok, "elapsed_secs": round(elapsed, 1), "telemetry": tele}
        if args.json_out:
            Path(args.json_out).write_text(json.dumps(out_obj, indent=2) + "\n")
        print(f"[{'PASS' if ok else 'FAIL'}] togo-gate ({args.distro}, {elapsed:.1f}s): {json.dumps(tele)}")
        return 0 if ok else 1


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(line_buffering=True)
    parser = argparse.ArgumentParser(description="GoForLinux L2 Headless Telemetry Micro-KVM Harness")
    parser.add_argument("--json-out", help="Write structured JSON telemetry output to file")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_ir = sub.add_parser("direct-initrd", help="Boot real Fedora Live kernel + multi-initrd overlay in ~15s")
    p_ir.add_argument("--iso", help="Path to official Fedora Live ISO")
    p_ir.add_argument("--gfl", help="Path to gfl CLI binary")
    p_ir.add_argument("--timeout", type=int, default=120)

    p_tg = sub.add_parser("togo-gate", help="Run L0 + OVMF Secure Boot Boot #1->#2 telemetry gate on a To-Go image")
    p_tg.add_argument("--image", required=True, help="Path to .raw or .raw.zst To-Go image")
    p_tg.add_argument("--distro", required=True, help="Catalog distro id")
    p_tg.add_argument("--gfl", help="Path to gfl CLI binary")
    p_tg.add_argument("--skip-l0", action="store_true", help="Skip L0 static check (already executed)")
    p_tg.add_argument("--region", default="global", choices=["global", "cn", "jp", "kr"], help="Region profile for mirror selection")
    p_tg.add_argument("--locale", help="Override target POSIX locale (defaults to zh_CN.UTF-8 for --region cn, else en_US.UTF-8)")
    p_tg.add_argument("--timezone", help="Override target IANA timezone (defaults to Asia/Shanghai for --region cn, else UTC)")
    p_tg.add_argument("--ime", choices=["none", "pinyin", "mozc", "hangul"], help="Override target IME preset")
    p_tg.add_argument("--display-name", help="Override target account display name (supports non-ASCII CJK)")
    p_tg.add_argument("--offline-cache-dir", help="Optional GFLCACHE staging directory to bundle")
    p_tg.add_argument("--offline", action="store_true", help="Restrict QEMU guest networking (no internet)")
    p_tg.add_argument("--auto-login", action="store_true", help="Enable desktop auto_login and verify active seat0 graphical session")
    p_tg.add_argument("--no-decoy-gflseed", action="store_true", help="Use normal HOSTDATA partition on dummy host disk (for legacy pre-built images)")
    p_tg.add_argument("--boot-timeout", type=int, default=240)

    args = parser.parse_args()
    if args.cmd == "direct-initrd":
        return cmd_direct_initrd(args)
    if args.cmd == "togo-gate":
        return cmd_togo_gate(args)
    return 2


if __name__ == "__main__":
    sys.exit(main())
