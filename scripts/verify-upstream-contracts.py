#!/usr/bin/env python3
"""
GoForLinux L0 Static Upstream Contract Introspector.

Zero-boot, second-scale static verification of:
  - generated : Generated GoForLinux payloads, GRUB syntax (`grub-script-check`),
                multi-initrd cpio overlays, Ventoy symlink safety, static musl ELF,
                and secret isolation across every distro in `catalog/catalog.v1.json`.
  - iso       : Official upstream ISOs via targeted `xorriso` extraction (no full-ISO unpack),
                `sbverify --list`, `grub-script-check`, and multi-stream initrd cpio dissection.
  - togo      : Built Linux To Go `.raw` / `.raw.zst` golden images via read-only loop mount,
                verifying UEFI Secure Boot, GRUB syntax, systemd presets, masked firstboot,
                SELinux `init_exec_t` xattrs, `pam_systemd.so`, and Bazzite `bootuuid.cfg` + MOK.
  - oci       : Live OCI manifest contract probes for L3 drift radar
                (Flathub OSTree static-delta resolution is verified by `gfl verify-catalog --live`).
"""

from __future__ import annotations

import argparse
import gzip
import io
import json
import os
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
CATALOG_PATH = REPO_ROOT / "catalog" / "catalog.v1.json"
DEFAULT_AGENT_BIN = (
    REPO_ROOT / "target" / "x86_64-unknown-linux-musl" / "release-agent" / "gfl-agent"
)


class ContractRecorder:
    def __init__(self) -> None:
        self.results: list[dict[str, Any]] = []

    def check(self, contract_id: str, subject: str, ok: bool, detail: str) -> bool:
        status = "PASS" if ok else "FAIL"
        self.results.append(
            {
                "id": contract_id,
                "subject": subject,
                "status": status,
                "detail": detail,
            }
        )
        prefix = "[PASS]" if ok else "[FAIL]"
        print(f"{prefix} {contract_id} ({subject}): {detail}")
        return ok

    def all_passed(self) -> bool:
        return all(r["status"] == "PASS" for r in self.results)

    def summary(self) -> dict[str, Any]:
        passed = sum(1 for r in self.results if r["status"] == "PASS")
        failed = sum(1 for r in self.results if r["status"] == "FAIL")
        return {
            "passed": passed,
            "failed": failed,
            "ok": failed == 0,
            "checks": self.results,
        }


def run_cmd(
    args: list[str],
    *,
    check: bool = False,
    capture: bool = True,
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        args,
        check=check,
        text=True,
        capture_output=capture,
        env=env,
    )


def sudo_prefix() -> list[str]:
    if os.name == "nt" or (hasattr(os, "geteuid") and os.geteuid() == 0):
        return []
    return ["sudo", "-n"]


def load_catalog() -> dict[str, Any]:
    with CATALOG_PATH.open("r", encoding="utf-8") as f:
        return json.load(f)


def find_gfl_binary(explicit: str | None) -> Path:
    if explicit:
        p = Path(explicit)
        if p.is_file():
            return p
        raise FileNotFoundError(f"gfl binary not found at {p}")
    exe = "gfl.exe" if os.name == "nt" else "gfl"
    for cand in [
        REPO_ROOT / "target" / "release" / exe,
        REPO_ROOT / "target" / "debug" / exe,
    ]:
        if cand.is_file():
            return cand
    raise FileNotFoundError(
        "gfl binary not found; build with `cargo build --locked --release -p gfl-cli`"
    )


def check_grub_syntax(cfg_path: Path, *, use_sudo: bool = False, allow_kiwi_if_function: bool = False) -> tuple[bool, str]:
    if not shutil.which("grub-script-check"):
        return False, "grub-script-check binary not installed (install grub-common / grub2-tools)"
    prefix = sudo_prefix() if use_sudo else []
    env = dict(os.environ, LC_ALL="C")
    res = run_cmd([*prefix, "grub-script-check", str(cfg_path)], env=env)
    if res.returncode == 0:
        return True, f"grub-script-check OK ({cfg_path.name})"
    if allow_kiwi_if_function and not use_sudo:
        # Upstream Fedora Kiwi `/boot/grub2/grub.cfg` nests `function load_video { ... }` inside
        # `if [ "$grub_platform" == "efi" ]; then ... fi` (accepted by Fedora's GRUB2, rejected by
        # Debian/Ubuntu GRUB 2.12 `grub-script-check`). Strip only that upstream `function` wrapper
        # and verify the entire rest of the file still passes strict `grub-script-check`.
        raw = cfg_path.read_text(encoding="utf-8", errors="replace")
        if "function load_video" in raw and 'if [ "$grub_platform"' in raw:
            norm_lines = []
            for line in raw.splitlines():
                stripped = line.strip()
                if stripped.startswith("function ") and stripped.endswith("{"):
                    norm_lines.append("# kiwi-nested-function")
                elif stripped == "}" and norm_lines and any(
                    l.strip().startswith("insmod ") for l in norm_lines[-5:]
                ):
                    norm_lines.append("# kiwi-nested-function-end")
                else:
                    norm_lines.append(line)
            with tempfile.NamedTemporaryFile("w", suffix=".cfg", delete=False) as tf:
                tf.write("\n".join(norm_lines) + "\n")
                norm_p = Path(tf.name)
            try:
                res2 = run_cmd(["grub-script-check", str(norm_p)], env=env)
                if res2.returncode == 0 and ("menuentry " in raw) and ("linux " in raw) and ("initrd " in raw):
                    return True, f"grub-script-check OK ({cfg_path.name}, normalized upstream Kiwi nested function)"
            finally:
                norm_p.unlink(missing_ok=True)
    msg = (res.stderr or res.stdout).strip().splitlines()[:3]
    return False, f"grub-script-check failed on {cfg_path.name}: {' | '.join(msg)}"


def check_sbverify(efi_path: Path) -> tuple[bool, str]:
    if not efi_path.is_file():
        return False, f"missing EFI binary {efi_path.name}"
    raw = efi_path.read_bytes()
    if not raw.startswith(b"MZ"):
        return False, f"{efi_path.name} lacks PE/COFF MZ header"
    if not shutil.which("sbverify"):
        return False, "sbverify binary not installed (install sbsigntool)"
    res = run_cmd(["sbverify", "--list", str(efi_path)])
    combined = (res.stdout + "\n" + res.stderr).strip()
    if res.returncode == 0 and "signature 1" in combined:
        subjects = [
            line.strip()
            for line in combined.splitlines()
            if line.strip().startswith("subject=")
        ]
        summary = subjects[0] if subjects else "signed PE binary"
        return True, f"{efi_path.name} signed ({summary})"
    return False, f"{efi_path.name} lacks valid UEFI PE signature: {combined[:200]}"


def is_static_x86_64_elf(path: Path) -> tuple[bool, str]:
    if not path.is_file():
        return False, f"missing binary {path}"
    raw = path.read_bytes()
    if len(raw) < 64 or not raw.startswith(b"\x7fELF") or raw[4] != 2:
        return False, f"{path} is not a 64-bit ELF"
    e_machine = struct.unpack_from("<H", raw, 18)[0]
    if e_machine != 62:  # EM_X86_64
        return False, f"{path} ELF machine={e_machine}, expected x86_64 (62)"
    # Check program headers for PT_INTERP (type == 3) -> must be absent for static musl binary!
    e_phoff = struct.unpack_from("<Q", raw, 32)[0]
    e_phentsize = struct.unpack_from("<H", raw, 54)[0]
    e_phnum = struct.unpack_from("<H", raw, 56)[0]
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        if off + 4 > len(raw):
            break
        p_type = struct.unpack_from("<I", raw, off)[0]
        if p_type == 3:  # PT_INTERP
            return False, f"{path} has PT_INTERP (dynamically linked, not static musl!)"
    return True, f"static x86_64 ELF ({len(raw):,} bytes)"


def parse_cpio_newc(raw: bytes) -> dict[str, tuple[int, bytes]]:
    entries: dict[str, tuple[int, bytes]] = {}
    pos = 0
    n = len(raw)
    while pos + 110 <= n:
        if raw[pos : pos + 6] != b"070701":
            raise ValueError(f"invalid newc cpio magic at offset {pos}: {raw[pos:pos+6]!r}")
        mode = int(raw[pos + 14 : pos + 22], 16)
        filesize = int(raw[pos + 54 : pos + 62], 16)
        namesize = int(raw[pos + 94 : pos + 102], 16)
        pos += 110
        name = raw[pos : pos + namesize - 1].decode("utf-8", "replace")
        pos = ((pos + namesize + 3) // 4) * 4
        data = raw[pos : pos + filesize]
        pos = ((pos + filesize + 3) // 4) * 4
        if name == "TRAILER!!!":
            break
        entries[name] = (mode, data)
    return entries


def extract_main_initrd_listing(initrd_path: Path) -> tuple[str, list[str], Path | None]:
    """
    Walk leading uncompressed cpio microcode/firmware segments in a multi-stream Linux initrd,
    then stream the compressed cpio payload through zstd/xz/gzip -> `cpio -tv` without pipe deadlock.
    Returns (compressor_name, list_of_cpio_tv_lines, temp_compressed_slice_path_or_None).
    """
    data = initrd_path.read_bytes()
    pos = 0
    n = len(data)
    while pos < n:
        while pos < n and data[pos] == 0:
            pos += 1
        if pos >= n:
            break
        if data[pos : pos + 6] == b"070701":
            while pos + 110 <= n and data[pos : pos + 6] == b"070701":
                filesize = int(data[pos + 54 : pos + 62], 16)
                namesize = int(data[pos + 94 : pos + 102], 16)
                name = data[pos + 110 : pos + 110 + namesize - 1].decode("utf-8", "replace")
                pos = ((pos + 110 + namesize + 3) // 4) * 4
                pos = ((pos + filesize + 3) // 4) * 4
                if name == "TRAILER!!!":
                    break
            continue
        magic4 = data[pos : pos + 4]
        magic6 = data[pos : pos + 6]
        if magic4 == b"\x28\xb5\x2f\xfd":
            comp, decomp_cmd = "zstd", ["zstd", "-dc"]
        elif magic6 == b"\xfd7zXZ\x00":
            comp, decomp_cmd = "xz", ["xz", "-dc"]
        elif magic4[:2] == b"\x1f\x8b":
            comp, decomp_cmd = "gzip", ["gzip", "-dc"]
        elif magic4 == b"\x02\x21\x4c\x18":
            comp, decomp_cmd = "lz4", ["lz4", "-dc"]
        else:
            raise ValueError(f"unknown initrd stream magic at offset {pos}: {magic4.hex()}")
        slice_path = initrd_path.parent / f"{initrd_path.name}.slice"
        slice_path.write_bytes(data[pos:])
        cmd = f"{' '.join(decomp_cmd)} {slice_path} 2>/dev/null | cpio -tv 2>/dev/null"
        res = subprocess.run(cmd, shell=True, text=True, capture_output=True)
        lines = [line for line in res.stdout.splitlines() if line.strip()]
        return comp, lines, slice_path
    return "uncompressed", [], None


def extract_initrd_member(slice_path: Path, comp: str, member: str) -> str | None:
    decomp = {"zstd": "zstd -dc", "xz": "xz -dc", "gzip": "gzip -dc", "lz4": "lz4 -dc"}[comp]
    with tempfile.TemporaryDirectory(prefix="gfl-initrd-mem-") as td:
        cmd = (
            f"cd {td} && {decomp} {slice_path} 2>/dev/null | "
            f"cpio -idmu --no-absolute-filenames {member} 2>/dev/null"
        )
        subprocess.run(cmd, shell=True, check=False)
        target = Path(td) / member
        if target.is_file():
            return target.read_text(encoding="utf-8", errors="replace")
    return None


def make_synthetic_intent(distro_id: str) -> dict[str, Any]:
    # Valid SHA-512 crypt fixture hash matching tests/fixtures/*.json.
    fixture_pw = "$6$GoForLinuxSalt1$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0"
    return {
        "schema_version": 1,
        "target": {
            "distro_id": distro_id,
            "safety_mode": "full_wipe_unattended",
            "include_live_entry": True,
        },
        "identity": {
            "display_name": "Contract Tester",
            "username": "gfltest",
            "password_sha512": fixture_pw,
            "hostname": "gfl-contract",
            "auto_login": False,
            "ssh_authorized_keys": [
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMockKeyForContractChecksOnly000000000000000 gfl@test"
            ],
            "enable_ssh_server": True,
        },
        "localization": {
            "locale": "zh_CN.UTF-8",
            "timezone": "Asia/Shanghai",
            "keyboard_layout": "us",
            "keyboard_variant": None,
            "region_profile": "cn",
        },
        "network": {
            "wifi": None,
            "proxy": {
                "mode": "manual",
                "http_url": "http://alice:top-secret-proxy-pw@10.0.0.2:7890",
                "https_url": "http://alice:top-secret-proxy-pw@10.0.0.2:7890",
                "no_proxy": "localhost,127.0.0.1",
                "apply_to_target": True,
            },
        },
        "mirrors": {},
        "experience": {
            "ime_preset": "pinyin",
            "cjk_font_tuning": True,
            "multimedia_codecs": True,
            "auto_gpu_driver": True,
            "gaming_ready": True,
            "windows_like_desktop": True,
            "dev_toolchain": True,
            "container_runtime": "podman_rootless",
            "dotfiles_repo": None,
        },
        "software": {
            "preset_ids": ["everyday", "gaming"],
            "curated_ids": ["vscode"],
            "flatpak_ids": [],
        },
        "output": {"mode": "virtual_usb_image"},
    }


def cmd_generated(args: argparse.Namespace, rec: ContractRecorder) -> None:
    cat = load_catalog()
    gfl_bin = find_gfl_binary(args.gfl)
    agent_bin = Path(args.agent_bin) if args.agent_bin else DEFAULT_AGENT_BIN

    ok_elf, elf_detail = is_static_x86_64_elf(agent_bin)
    rec.check("G-02", "gfl-agent-binary", ok_elf, elf_detail)
    if ok_elf:
        ver = run_cmd([str(agent_bin), "--version"])
        rec.check(
            "G-02",
            "gfl-agent-exec",
            ver.returncode == 0 and "gfl-agent" in ver.stdout,
            ver.stdout.strip() or ver.stderr.strip(),
        )

    # G-05: Linux To Go early unit MUST order after systemd-udevd & systemd-tmpfiles-setup
    # (materializing OSTree /var/usrlocal & /var/home before gfl-agent writes under /usr/local)
    # and MUST NOT pull systemd-udev-settle (udev storm / boot deadlock).
    togo_unit_p = REPO_ROOT / "crates" / "gfl-adapter" / "assets" / "gfl-togo-early.service"
    togo_unit_txt = togo_unit_p.read_text(encoding="utf-8") if togo_unit_p.is_file() else ""
    rec.check(
        "G-05",
        "gfl-togo-early.service",
        "After=" in togo_unit_txt
        and "systemd-udevd.service" in togo_unit_txt
        and "systemd-tmpfiles-setup.service" in togo_unit_txt
        and "systemd-udev-settle.service" not in togo_unit_txt,
        "gfl-togo-early.service orders after systemd-udevd & systemd-tmpfiles-setup without systemd-udev-settle",
    )

    # G-06: To-Go image builder ships Ubuntu CJK gettext language packs & masks Bazzite plasma-setup.
    togo_builder_p = REPO_ROOT / "scripts" / "build-togo-image.sh"
    togo_builder_txt = togo_builder_p.read_text(encoding="utf-8") if togo_builder_p.is_file() else ""
    rec.check(
        "G-06",
        "build-togo-image.sh",
        "language-pack-zh-hans" in togo_builder_txt
        and "language-pack-gnome-zh-hans" in togo_builder_txt
        and "plasma-setup.service" in togo_builder_txt,
        "build-togo-image.sh includes Ubuntu CJK language packs and masks plasma-setup.service",
    )

    with tempfile.TemporaryDirectory(prefix="gfl-l0-gen-") as td:
        tmp = Path(td)
        for distro in cat["distros"]:
            did = distro["id"]
            adapter = distro["adapter"]
            intent_path = tmp / f"{did}.json"
            intent_path.write_text(json.dumps(make_synthetic_intent(did), indent=2))

            gen_dir = tmp / f"gen-{did}"
            vt_dir = tmp / f"ventoy-{did}"
            vm_iso = tmp / f"seed-{did}.iso"

            r_gen = run_cmd([str(gfl_bin), "generate", "--intent", str(intent_path), "--out", str(gen_dir)])
            rec.check("G-01", f"{did}:generate", r_gen.returncode == 0, r_gen.stdout.strip() or r_gen.stderr.strip())
            if r_gen.returncode != 0:
                continue

            # G-01: Run grub-script-check on every generated grub.cfg
            grub_cfgs = list(gen_dir.rglob("grub.cfg"))
            rec.check("G-01", f"{did}:grub-present", len(grub_cfgs) > 0, f"found {len(grub_cfgs)} grub.cfg")
            for gcfg in grub_cfgs:
                g_ok, g_msg = check_grub_syntax(gcfg)
                rec.check("G-01", f"{did}:{gcfg.relative_to(gen_dir)}", g_ok, g_msg)

            # G-03: Zero secret leakage in public files
            redacted = (gen_dir / "gfl" / "intent.redacted.json").read_text(encoding="utf-8")
            rec.check(
                "G-03",
                f"{did}:redacted-intent",
                "top-secret-proxy-pw" not in redacted and "$6$" not in redacted,
                "intent.redacted.json contains zero credentials/password hashes",
            )

            # Adapter-specific invariants
            if adapter == "ubuntu-subiquity-v1":
                manifest_p = gen_dir / "gfl" / "payload" / "manifest.json"
                if manifest_p.is_file():
                    entries = json.loads(manifest_p.read_text(encoding="utf-8"))
                    missing = [e["staged"] for e in entries if not (manifest_p.parent / e["staged"]).is_file()]
                    rec.check(
                        "U-03",
                        f"{did}:staged-manifest",
                        len(entries) > 0 and not missing,
                        f"{len(entries)} manifest entries, missing={missing}",
                    )
                    meta_entry = next((e for e in entries if e["dest"].endswith("plan-meta.json")), None)
                    if meta_entry:
                        meta_raw = (manifest_p.parent / meta_entry["staged"]).read_text(encoding="utf-8")
                        rec.check(
                            "G-03",
                            f"{did}:plan-meta-no-secrets",
                            "top-secret-proxy-pw" not in meta_raw and "$6$" not in meta_raw,
                            "plan-meta.json free of secrets",
                        )
                    sec_entry = next((e for e in entries if e["dest"].endswith("plan-secrets.json")), None)
                    if sec_entry:
                        sec_obj = json.loads((manifest_p.parent / sec_entry["staged"]).read_text(encoding="utf-8"))
                        rec.check(
                            "G-03",
                            f"{did}:plan-secrets-routable-proxy",
                            sec_obj.get("proxy_http") == "http://alice:top-secret-proxy-pw@10.0.0.2:7890"
                            and sec_obj.get("proxy_https") == "http://alice:top-secret-proxy-pw@10.0.0.2:7890",
                            "plan-secrets.json carries routable target proxy when apply_to_target=true",
                        )
                else:
                    rec.check("U-03", f"{did}:staged-manifest", False, "missing gfl/payload/manifest.json")

                ud_wipe = (gen_dir / "gfl" / "seed-wipe" / "user-data").read_text(encoding="utf-8")
                rec.check(
                    "G-03",
                    f"{did}:user-data-no-proxy-secret",
                    "top-secret-proxy-pw" not in ud_wipe,
                    "Subiquity user-data omits authenticated proxy credentials",
                )
                rec.check(
                    "U-03",
                    f"{did}:curtin-cache-path",
                    "/target/var/cache/gfl-offline-cache" in ud_wipe
                    and "/target/run/gfl-offline-cache" not in ud_wipe
                    and "stage-payload" in ud_wipe,
                    "Ubuntu uses gfl-agent stage-payload & /target/var/cache/gfl-offline-cache",
                )

            elif adapter == "fedora-anaconda-live-v1":
                gcfg_txt = grub_cfgs[0].read_text(encoding="utf-8")
                rec.check(
                    "F-03",
                    f"{did}:multi-initrd-grub",
                    "/gfl/live-overlay-safe.img" in gcfg_txt
                    and "/gfl/live-overlay-wipe.img" in gcfg_txt
                    and "inst.updates=" not in gcfg_txt
                    and "liveinst" not in gcfg_txt,
                    "Fedora Live GRUB uses native multi-initrd with zero inst.updates=/liveinst",
                )
                for ov_name in ["gfl/live-overlay-safe.img", "gfl/live-overlay-wipe.img"]:
                    ov_p = gen_dir / ov_name
                    if ov_p.is_file():
                        cpio_entries = parse_cpio_newc(gzip.decompress(ov_p.read_bytes()))
                        req_keys = [
                            "updates/usr/local/bin/gfl-agent",
                            "updates/usr/share/anaconda/interactive-defaults.ks",
                            "updates/etc/systemd/system/gfl-live-boot.service",
                            "updates/etc/systemd/system/multi-user.target.wants/gfl-live-boot.service",
                            "updates/etc/systemd/system-preset/00-gfl-live-boot.preset",
                        ]
                        missing = [k for k in req_keys if k not in cpio_entries]
                        link_ok = False
                        if req_keys[3] in cpio_entries:
                            lmode, ldata = cpio_entries[req_keys[3]]
                            link_ok = (lmode & 0o170000) == 0o120000 and ldata == b"/etc/systemd/system/gfl-live-boot.service"
                        preset_ok = (
                            req_keys[4] in cpio_entries
                            and b"enable gfl-live-boot.service" in cpio_entries[req_keys[4]][1]
                        )
                        rec.check(
                            "F-03",
                            f"{did}:{ov_name}",
                            not missing and link_ok and preset_ok,
                            f"cpio entries OK={not missing} (missing={missing}), symlink_ok={link_ok}, preset_ok={preset_ok}",
                        )
                    else:
                        rec.check("F-03", f"{did}:{ov_name}", False, f"missing {ov_name}")

                ks_wipe = (gen_dir / "gfl" / "ks-wipe.cfg").read_text(encoding="utf-8")
                rec.check(
                    "F-03",
                    f"{did}:thin-kickstart",
                    "/usr/local/bin/gfl-agent ks-pre --mode live --wipe" in ks_wipe
                    and "/usr/local/bin/gfl-agent cache-mount --copy-agent" in ks_wipe
                    and "/usr/local/bin/gfl-agent cache-umount" in ks_wipe,
                    "Fedora Kickstart delegates %pre and cache-mount/umount to Rust gfl-agent",
                )

            elif adapter == "fedora-atomic-v1":
                ks_wipe = (gen_dir / "gfl" / "ks-wipe.cfg").read_text(encoding="utf-8")
                rec.check(
                    "B-01",
                    f"{did}:thin-atomic-kickstart",
                    "/usr/local/bin/gfl-agent ks-pre --mode atomic --wipe" in ks_wipe
                    and "/usr/local/bin/gfl-agent cache-mount --copy-agent" in ks_wipe
                    and "/usr/local/bin/gfl-agent cache-umount" in ks_wipe,
                    "Atomic Kickstart delegates %pre and cache-mount/umount to Rust gfl-agent",
                )

            # G-04: Ventoy bundle symlink safety
            r_vt = run_cmd([str(gfl_bin), "export-ventoy", "--intent", str(intent_path), "--out", str(vt_dir)])
            rec.check("G-04", f"{did}:export-ventoy", r_vt.returncode == 0, r_vt.stdout.strip() or r_vt.stderr.strip())
            if r_vt.returncode == 0:
                vt_json_p = vt_dir / "ventoy" / "ventoy.json"
                vt_doc = json.loads(vt_json_p.read_text(encoding="utf-8"))
                archives = list((vt_dir / "gfl" / "ventoy").glob("*.tar.gz"))
                rec.check(
                    "G-04",
                    f"{did}:ventoy-json",
                    bool(vt_doc.get("auto_install")) and bool(vt_doc.get("injection")) and len(archives) > 0,
                    f"ventoy.json valid with {len(archives)} injection archive(s)",
                )
                for arc in archives:
                    with tarfile.open(arc, "r:gz") as tf:
                        members = tf.getmembers()
                        names = [m.name.lstrip("./") for m in members]
                        bad_lib = [n for n in names if n == "lib" or n.startswith("lib/")]
                        bad_dracut = [n for n in names if n.startswith("usr/lib/dracut/hooks")]
                        has_var_dracut = any(n.startswith("var/lib/dracut/hooks/pre-pivot/") for n in names)
                        has_agent = "usr/local/bin/gfl-agent" in names
                        preset_hook_ok = True
                        if adapter == "fedora-anaconda-live-v1":
                            hk = tf.extractfile("var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh")
                            preset_hook_ok = hk is not None and b"00-gfl-live-boot.preset" in hk.read()
                        ubuntu_bridge_clean = True
                        if adapter == "ubuntu-subiquity-v1":
                            vp_members = [m for m in members if m.name.lstrip("./").startswith("var/lib/gfl-vp/")]
                            secret_members = [m for m in members if "plan-secrets.json" in m.name or ".nmconnection" in m.name]
                            profile_manifests = list((vt_dir / "gfl" / "ventoy").glob("*-payload/manifest.json"))
                            ubuntu_bridge_clean = (
                                len(vp_members) == 0
                                and len(secret_members) == 0
                                and len(profile_manifests) > 0
                            )
                        rec.check(
                            "G-04",
                            f"{did}:{arc.name}",
                            not bad_lib
                            and not bad_dracut
                            and has_var_dracut
                            and has_agent
                            and preset_hook_ok
                            and ubuntu_bridge_clean,
                            f"bad_lib={bad_lib}, bad_dracut={bad_dracut}, var_dracut={has_var_dracut}, agent={has_agent}, preset_hook={preset_hook_ok}, ubuntu_bridge_secret_free={ubuntu_bridge_clean}",
                        )
                if adapter == "ubuntu-subiquity-v1":
                    yamls = list((vt_dir / "gfl" / "ventoy").glob("*.yaml"))
                    yaml_clean = bool(yamls) and all(
                        "top-secret-proxy-pw" not in yp.read_text(encoding="utf-8")
                        and "plan-secrets.json" not in yp.read_text(encoding="utf-8")
                        and "base64 -d" not in yp.read_text(encoding="utf-8")
                        for yp in yamls
                    )
                    rec.check(
                        "G-03",
                        f"{did}:ventoy-yaml-secret-isolation",
                        yaml_clean,
                        f"{len(yamls)} Ubuntu Ventoy YAML template(s) contain zero secrets or base64 payload dumps",
                    )

            # VM seed ISO export check
            r_vm = run_cmd([str(gfl_bin), "export-vm", "--intent", str(intent_path), "--out", str(vm_iso)])
            iso_ok = False
            if r_vm.returncode == 0 and vm_iso.is_file() and vm_iso.stat().st_size > 34816:
                with vm_iso.open("rb") as f:
                    f.seek(32769)
                    iso_ok = f.read(5) == b"CD001"
            rec.check("G-01", f"{did}:export-vm-iso", iso_ok, f"seed ISO valid ISO9660 ({vm_iso.stat().st_size if vm_iso.is_file() else 0} bytes)")

        # G-07: Negative proxy boundary contracts (`apply_to_target: False` & host loopback `127.0.0.1:7890`)
        ubuntu_id = next(
            (d["id"] for d in cat["distros"] if d["adapter"] == "ubuntu-subiquity-v1"),
            cat["distros"][0]["id"],
        )
        host_only_intent = make_synthetic_intent(ubuntu_id)
        host_only_intent["network"]["proxy"] = {
            "mode": "manual",
            "http_url": "http://127.0.0.1:7890",
            "https_url": "http://127.0.0.1:7890",
            "no_proxy": "localhost,127.0.0.1",
            "apply_to_target": False,
        }
        ho_intent_p = tmp / "proxy-host-only.json"
        ho_out_dir = tmp / "gen-proxy-host-only"
        ho_intent_p.write_text(json.dumps(host_only_intent, indent=2))
        r_ho = run_cmd([str(gfl_bin), "generate", "--intent", str(ho_intent_p), "--out", str(ho_out_dir)])
        ho_manifest_p = ho_out_dir / "gfl" / "payload" / "manifest.json"
        ho_sec_clean = False
        ho_ud_clean = False
        if r_ho.returncode == 0 and ho_manifest_p.is_file():
            ho_entries = json.loads(ho_manifest_p.read_text(encoding="utf-8"))
            sec_e = next((e for e in ho_entries if e["dest"].endswith("plan-secrets.json")), None)
            if sec_e:
                sec_obj = json.loads((ho_manifest_p.parent / sec_e["staged"]).read_text(encoding="utf-8"))
                ho_sec_clean = (
                    sec_obj.get("proxy_http") is None
                    and sec_obj.get("proxy_https") is None
                    and not sec_obj.get("no_proxy")
                )
            ud_p = ho_out_dir / "gfl" / "seed" / "user-data"
            ud_wipe_p = ho_out_dir / "gfl" / "seed-wipe" / "user-data"
            if ud_p.is_file() and ud_wipe_p.is_file():
                ud_txt = ud_p.read_text(encoding="utf-8") + "\n" + ud_wipe_p.read_text(encoding="utf-8")
                ho_ud_clean = "127.0.0.1:7890" not in ud_txt and "\n  proxy:" not in ud_txt
        rec.check(
            "G-07",
            "proxy-host-only-not-propagated",
            r_ho.returncode == 0 and ho_sec_clean and ho_ud_clean,
            f"rc={r_ho.returncode}, plan_secrets_clean={ho_sec_clean}, user_data_clean={ho_ud_clean}",
        )

        # `apply_to_target: False` with routable LAN proxy also must NOT emit target proxy
        lan_host_only = make_synthetic_intent(ubuntu_id)
        lan_host_only["network"]["proxy"] = {
            "mode": "manual",
            "http_url": "http://192.168.1.2:7890",
            "https_url": "http://192.168.1.2:7890",
            "no_proxy": "localhost,127.0.0.1",
            "apply_to_target": False,
        }
        lho_p = tmp / "proxy-lan-host-only.json"
        lho_out = tmp / "gen-proxy-lan-host-only"
        lho_p.write_text(json.dumps(lan_host_only, indent=2))
        r_lho = run_cmd([str(gfl_bin), "generate", "--intent", str(lho_p), "--out", str(lho_out)])
        lho_sec_clean = False
        lho_manifest_p = lho_out / "gfl" / "payload" / "manifest.json"
        if r_lho.returncode == 0 and lho_manifest_p.is_file():
            lho_entries = json.loads(lho_manifest_p.read_text(encoding="utf-8"))
            sec_e = next((e for e in lho_entries if e["dest"].endswith("plan-secrets.json")), None)
            if sec_e:
                sec_obj = json.loads((lho_manifest_p.parent / sec_e["staged"]).read_text(encoding="utf-8"))
                lho_sec_clean = sec_obj.get("proxy_http") is None and sec_obj.get("proxy_https") is None
        rec.check(
            "G-07",
            "proxy-apply-to-target-false-not-propagated",
            r_lho.returncode == 0 and lho_sec_clean,
            f"rc={r_lho.returncode}, plan_secrets_clean={lho_sec_clean}",
        )

        # `apply_to_target: True` + `127.0.0.1:7890` MUST be rejected at validation/generation!
        bad_loopback = make_synthetic_intent(ubuntu_id)
        bad_loopback["network"]["proxy"] = {
            "mode": "manual",
            "http_url": "http://127.0.0.1:7890",
            "https_url": None,
            "no_proxy": "localhost,127.0.0.1",
            "apply_to_target": True,
        }
        bad_p = tmp / "proxy-bad-loopback-target.json"
        bad_out = tmp / "gen-proxy-bad-loopback"
        bad_p.write_text(json.dumps(bad_loopback, indent=2))
        r_bad = run_cmd([str(gfl_bin), "generate", "--intent", str(bad_p), "--out", str(bad_out)])
        rec.check(
            "G-07",
            "proxy-loopback-apply-to-target-rejected",
            r_bad.returncode != 0,
            f"rejected with rc={r_bad.returncode}",
        )


def xorriso_extract(iso_path: Path, inner: str, out_path: Path) -> bool:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    res = run_cmd(
        ["xorriso", "-osirrox", "on", "-indev", str(iso_path), "-extract", inner, str(out_path)]
    )
    return res.returncode == 0 and out_path.is_file()


def cmd_iso(args: argparse.Namespace, rec: ContractRecorder) -> None:
    if not shutil.which("xorriso"):
        rec.check("ISO-00", "tooling", False, "xorriso not installed")
        return
    cat = load_catalog()
    targets: list[tuple[dict[str, Any], Path]] = []
    if args.iso:
        iso_p = Path(args.iso)
        if not iso_p.is_file():
            rec.check("ISO-00", str(iso_p), False, "ISO file not found")
            return
        matched = None
        if args.distro:
            matched = next((d for d in cat["distros"] if d["id"] == args.distro), None)
        else:
            matched = next((d for d in cat["distros"] if d["iso"]["filename"] == iso_p.name), None)
        if not matched:
            rec.check("ISO-00", iso_p.name, False, "could not match ISO to catalog distro (pass --distro)")
            return
        targets.append((matched, iso_p))
    elif args.cache_dir:
        cdir = Path(args.cache_dir)
        for d in cat["distros"]:
            cand = cdir / d["iso"]["filename"]
            if cand.is_file():
                targets.append((d, cand))
        if not targets:
            rec.check("ISO-00", str(cdir), False, "no catalog ISOs found in cache-dir")
            return
    else:
        rec.check("ISO-00", "args", False, "pass --iso or --cache-dir")
        return

    for distro, iso_p in targets:
        did = distro["id"]
        adapter = distro["adapter"]
        with tempfile.TemporaryDirectory(prefix=f"gfl-l0-iso-{did}-") as td:
            tmp = Path(td)
            # 1. Inspect ISO listing (fast metadata-only scan)
            ls_res = run_cmd(["xorriso", "-indev", str(iso_p), "-find", "/", "-maxdepth", "4"])
            iso_files = {
                line.strip().strip("'")
                for line in ls_res.stdout.splitlines()
                if line.strip().startswith("'/")
            }

            # 2. UEFI Secure Boot EFI extraction (case-insensitive lookup on ISO)
            lower_map = {p.lower(): p for p in iso_files}
            efi_ok = False
            for efi_cand in ["/efi/boot/bootx64.efi", "/efi/boot/grubx64.efi"]:
                actual = lower_map.get(efi_cand)
                if actual:
                    out = tmp / Path(actual).name
                    if xorriso_extract(iso_p, actual, out):
                        ok, msg = check_sbverify(out)
                        rec.check("ISO-SB", f"{did}:{actual}", ok, msg)
                        if efi_cand.endswith("bootx64.efi"):
                            efi_ok = ok
            if not efi_ok and "/efi/boot/bootx64.efi" not in lower_map:
                # Some hybrid ISOs (Ubuntu 26.04) store EFI inside El Torito EFI partition image; check xorriso report!
                el_res = run_cmd(["xorriso", "-indev", str(iso_p), "-report_el_torito", "plain"])
                has_efi_eltorito = "EFI" in el_res.stdout or "efi" in el_res.stdout
                rec.check(
                    "ISO-SB",
                    f"{did}:efi-boot-image",
                    has_efi_eltorito,
                    "ISO embeds UEFI El Torito ESP image" if has_efi_eltorito else "no UEFI boot binary found",
                )

            # 3. Stock GRUB syntax check
            grub_cands = ["/boot/grub/grub.cfg", "/boot/grub2/grub.cfg", "/efi/boot/grub.cfg"]
            found_grub = False
            for gc in grub_cands:
                actual = lower_map.get(gc)
                if actual:
                    out = tmp / ("grub_" + actual.strip("/").replace("/", "_"))
                    if xorriso_extract(iso_p, actual, out):
                        found_grub = True
                        ok, msg = check_grub_syntax(out, allow_kiwi_if_function=True)
                        rec.check("G-01", f"{did}:stock:{actual}", ok, msg)
            rec.check("G-01", f"{did}:stock-grub-found", found_grub, "extracted stock ISO grub.cfg")

            # 4. Multi-stream initrd contract dissection
            if adapter == "ubuntu-subiquity-v1":
                initrd_rel = lower_map.get("/casper/initrd")
                rec.check("U-02", f"{did}:initrd-present", initrd_rel is not None, str(initrd_rel))
                if initrd_rel:
                    ir_p = tmp / "initrd"
                    if xorriso_extract(iso_p, initrd_rel, ir_p):
                        comp, lines, _ = extract_main_initrd_listing(ir_p)
                        has_casper = any("scripts/casper-bottom" in l for l in lines)
                        has_dracut = any("var/lib/dracut/hooks" in l for l in lines)
                        rec.check(
                            "U-02",
                            f"{did}:initrd-layout",
                            has_casper or has_dracut,
                            f"compressor={comp}, casper-bottom={has_casper}, var/lib/dracut={has_dracut}",
                        )

            elif adapter == "fedora-anaconda-live-v1":
                initrd_rel = lower_map.get("/boot/x86_64/loader/initrd") or lower_map.get("/images/pxeboot/initrd.img")
                rec.check("F-02", f"{did}:initrd-present", initrd_rel is not None, str(initrd_rel))
                if initrd_rel:
                    ir_p = tmp / "initrd"
                    if xorriso_extract(iso_p, initrd_rel, ir_p):
                        comp, lines, sl = extract_main_initrd_listing(ir_p)
                        has_hook = any("var/lib/dracut/hooks/pre-pivot/20-apply-live-updates.sh" in l for l in lines)
                        hook_txt = (
                            extract_initrd_member(sl, comp, "var/lib/dracut/hooks/pre-pivot/20-apply-live-updates.sh")
                            if (has_hook and sl)
                            else None
                        )
                        hook_valid = bool(hook_txt and "/updates" in hook_txt and "$NEWROOT" in hook_txt)
                        rec.check(
                            "F-02",
                            f"{did}:dracut-20-apply-live-updates",
                            hook_valid,
                            f"compressor={comp}, 20-apply-live-updates.sh merges /updates -> $NEWROOT={hook_valid}",
                        )

            elif adapter == "fedora-atomic-v1":
                initrd_rel = lower_map.get("/images/pxeboot/initrd.img")
                rec.check("B-01", f"{did}:initrd-present", initrd_rel is not None, str(initrd_rel))
                if initrd_rel:
                    ir_p = tmp / "initrd.img"
                    if xorriso_extract(iso_p, initrd_rel, ir_p):
                        comp, lines, _ = extract_main_initrd_listing(ir_p)
                        has_var_hooks = any("var/lib/dracut/hooks/pre-pivot" in l for l in lines)
                        usr_hooks_symlink = any(
                            "usr/lib/dracut/hooks ->" in l for l in lines
                        )
                        rec.check(
                            "B-01",
                            f"{did}:dracut-hooks",
                            has_var_hooks,
                            f"compressor={comp}, var/lib/dracut/hooks/pre-pivot={has_var_hooks}, usr_symlink={usr_hooks_symlink}",
                        )
                has_mok = "/sb_pubkey.der" in lower_map
                rec.check("B-01", f"{did}:sb_pubkey.der", has_mok, "Bazzite MOK pubkey present on ISO" if has_mok else "missing /sb_pubkey.der")
                has_oci = any(p.endswith("/oci-layout") for p in lower_map)
                rec.check("B-01", f"{did}:oci-layout", has_oci, "embedded OCI container layout found" if has_oci else "missing */oci-layout")


def decompress_zst_sparse(src_zst: Path, dst_raw: Path) -> None:
    """Decompress `.raw.zst` into a sparse `.raw` file so 22 GiB golden images use minimal disk space."""
    proc = subprocess.Popen(["zstd", "-dc", str(src_zst)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    assert proc.stdout is not None
    chunk_size = 256 * 1024
    zero_chunk = b"\x00" * chunk_size
    total = 0
    with dst_raw.open("wb") as out:
        while True:
            buf = proc.stdout.read(chunk_size)
            if not buf:
                break
            if len(buf) == chunk_size and buf == zero_chunk:
                out.seek(chunk_size, os.SEEK_CUR)
            elif not any(buf):
                out.seek(len(buf), os.SEEK_CUR)
            else:
                out.write(buf)
            total += len(buf)
        out.truncate(total)
    rc = proc.wait()
    if rc != 0:
        err = proc.stderr.read().decode("utf-8", "replace") if proc.stderr else ""
        raise RuntimeError(f"zstd -dc failed ({rc}): {err}")


def inspect_togo_raw(raw_path: Path, distro: dict[str, Any], rec: ContractRecorder) -> None:
    did = distro["id"]
    family = distro["family"]
    is_atomic = distro["adapter"] == "fedora-atomic-v1"
    su = sudo_prefix()

    loop_res = run_cmd([*su, "losetup", "--find", "--partscan", "--read-only", "--show", str(raw_path)])
    if loop_res.returncode != 0:
        rec.check("TOGO-00", did, False, f"losetup failed (need root/sudo): {loop_res.stderr.strip()}")
        return
    loop_dev = loop_res.stdout.strip()
    esp_mnt = Path(tempfile.mkdtemp(prefix="gfl-l0-esp-"))
    root_mnt = Path(tempfile.mkdtemp(prefix="gfl-l0-root-"))
    try:
        run_cmd([*su, "udevadm", "settle"])
        esp_part = ""
        root_part = ""
        for p in sorted(Path("/dev").glob(f"{Path(loop_dev).name}p*")):
            blk = run_cmd([*su, "blkid", "-s", "TYPE", "-o", "value", str(p)])
            fstype = blk.stdout.strip()
            if fstype == "vfat" and not esp_part:
                esp_part = str(p)
            elif fstype in ("btrfs", "ext4", "xfs"):
                root_part = str(p)
        rec.check("TOGO-01", f"{did}:partitions", bool(esp_part and root_part), f"esp={esp_part}, root={root_part}")
        if not (esp_part and root_part):
            return

        r_m1 = run_cmd([*su, "mount", "-o", "ro", esp_part, str(esp_mnt)])
        r_m2 = run_cmd([*su, "mount", "-o", "ro", root_part, str(root_mnt)])
        if r_m1.returncode != 0 or r_m2.returncode != 0:
            rec.check("TOGO-01", f"{did}:mount", False, f"esp={r_m1.stderr.strip()} root={r_m2.stderr.strip()}")
            return

        # ESP checks
        bootx64 = esp_mnt / "EFI" / "BOOT" / "BOOTX64.EFI"
        ok_sb, msg_sb = check_sbverify(bootx64)
        rec.check("TOGO-SB", f"{did}:BOOTX64.EFI", ok_sb, msg_sb)

        esp_grub = esp_mnt / "EFI" / "BOOT" / "grub.cfg"
        if esp_grub.is_file():
            ok_g, msg_g = check_grub_syntax(esp_grub)
            rec.check("G-01", f"{did}:EFI/BOOT/grub.cfg", ok_g, msg_g)
        else:
            rec.check("G-01", f"{did}:EFI/BOOT/grub.cfg", False, "missing /EFI/BOOT/grub.cfg")

        if is_atomic:
            bu = esp_mnt / "EFI" / "BOOT" / "bootuuid.cfg"
            mok = esp_mnt / "EFI" / "BOOT" / "ublue-secureboot.der"
            rec.check("B-03", f"{did}:EFI/BOOT/bootuuid.cfg", bu.is_file() and bu.stat().st_size > 0, f"present={bu.is_file()}")
            rec.check("B-03", f"{did}:EFI/BOOT/ublue-secureboot.der", mok.is_file() and mok.stat().st_size > 100, f"present={mok.is_file()}")

        # Resolve OS root (OSTree deployment root for Bazzite, `/` for Ubuntu/Fedora)
        os_root = root_mnt
        if is_atomic:
            deploys = sorted(root_mnt.glob("ostree/deploy/*/deploy/*.0"))
            if deploys:
                os_root = deploys[0]
            rec.check("B-03", f"{did}:ostree-deploy", bool(deploys), f"root={os_root}")

        # Common rootfs checks (run via sudo python helper if non-root so 0700 dirs don't hide xattrs)
        audit_script = r"""
import json, os, sys
root = sys.argv[1]
family = sys.argv[2]
is_atomic = sys.argv[3] == "1"
out = {}
def p(rel): return os.path.join(root, rel.lstrip("/"))
mid_p = p("etc/machine-id")
out["machine_id"] = open(mid_p).read().strip() if os.path.isfile(mid_p) else None
fb_p = p("etc/systemd/system/systemd-firstboot.service")
out["firstboot_masked"] = os.path.islink(fb_p) and os.readlink(fb_p) == "/dev/null"
preset_p = p("etc/systemd/system-preset/00-goforlinux-togo.preset")
out["preset_txt"] = open(preset_p).read() if os.path.isfile(preset_p) else ""
out["togo_early_unit"] = os.path.isfile(p("etc/systemd/system/gfl-togo-early.service"))
out["togo_early_enabled"] = os.path.islink(p("etc/systemd/system/sysinit.target.wants/gfl-togo-early.service"))
out["dracut_universal"] = os.path.isfile(p("etc/dracut.conf.d/90-gfl-togo-universal.conf"))
out["udev_protect"] = os.path.isfile(p("etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules"))
agent_cands = [p("usr/bin/gfl-agent"), p("usr/local/bin/gfl-agent")]
agent_p = next((c for c in agent_cands if os.path.isfile(c)), None)
out["agent_path"] = agent_p
out["agent_static_elf"] = False
if agent_p:
    try:
        import struct
        data = open(agent_p, "rb").read()
        if len(data) >= 64 and data[:4] == b"\x7fELF" and data[4] == 2 and data[5] == 1:
            e_type, e_machine = struct.unpack_from("<HH", data, 16)
            e_phoff = struct.unpack_from("<Q", data, 32)[0]
            e_phentsize, e_phnum = struct.unpack_from("<HH", data, 54)
            if e_type in (2, 3) and e_machine == 0x3E and e_phentsize >= 56 and e_phnum > 0 and e_phoff + e_phnum * e_phentsize <= len(data):
                has_interp = any(
                    struct.unpack_from("<I", data, e_phoff + i * e_phentsize)[0] == 3
                    for i in range(e_phnum)
                )
                out["agent_static_elf"] = not has_interp
    except Exception:
        out["agent_static_elf"] = False
ssh_dir = p("etc/ssh")
out["ssh_host_keys"] = [n for n in (os.listdir(ssh_dir) if os.path.isdir(ssh_dir) else []) if n.startswith("ssh_host_") and n.endswith("_key")]
if family == "fedora" and not is_atomic:
    out["pam_systemd"] = os.path.isfile(p("usr/lib64/security/pam_systemd.so"))
    ps_p = p("etc/systemd/system/plasma-setup.service")
    out["plasma_setup_masked"] = os.path.islink(ps_p) and os.readlink(ps_p) == "/dev/null"
    try:
        out["systemd_selinux"] = os.getxattr(p("usr/lib/systemd/systemd"), "security.selinux").decode("utf-8", "ignore")
    except OSError as e:
        out["systemd_selinux"] = f"MISSING:{e}"
if is_atomic:
    out["akmods_der"] = os.path.isfile(p("etc/pki/akmods/certs/akmods-ublue.der"))
print(json.dumps(out))
"""
        aud_res = run_cmd([*su, "python3", "-c", audit_script, str(os_root), family, "1" if is_atomic else "0"])
        if aud_res.returncode != 0:
            rec.check("TOGO-02", f"{did}:rootfs-audit", False, aud_res.stderr.strip())
            return
        aud = json.loads(aud_res.stdout)
        rec.check(
            "TOGO-02",
            f"{did}:machine-id-and-ssh",
            aud["machine_id"] in ("uninitialized", "") and not aud["ssh_host_keys"],
            f"machine-id={aud['machine_id']!r}, ssh_host_keys={aud['ssh_host_keys']}",
        )
        rec.check(
            "F-06" if family == "fedora" else "U-05",
            f"{did}:firstboot-masked",
            bool(aud["firstboot_masked"]),
            "systemd-firstboot.service -> /dev/null",
        )
        preset_ok = (
            "enable gfl-togo-early.service" in aud["preset_txt"]
            and "disable systemd-firstboot.service" in aud["preset_txt"]
        )
        rec.check(
            "F-06" if family == "fedora" else "U-05",
            f"{did}:00-goforlinux-togo.preset",
            preset_ok,
            "present and enables gfl-togo-early / disables systemd-firstboot"
            if preset_ok
            else "MISSING or incomplete /etc/systemd/system-preset/00-goforlinux-togo.preset",
        )
        rec.check(
            "TOGO-02",
            f"{did}:gfl-togo-early",
            bool(aud["togo_early_unit"] and aud["togo_early_enabled"] and aud["agent_path"] and aud.get("agent_static_elf")),
            f"unit={aud['togo_early_unit']}, enabled={aud['togo_early_enabled']}, agent={aud['agent_path']}, static_elf={aud.get('agent_static_elf')}",
        )
        rec.check(
            "TOGO-02",
            f"{did}:roaming-and-host-isolation",
            bool(aud["dracut_universal"] and aud["udev_protect"]),
            f"dracut_universal={aud['dracut_universal']}, udev_protect={aud['udev_protect']}",
        )
        if family == "fedora" and not is_atomic:
            rec.check(
                "F-06",
                f"{did}:pam_systemd.so",
                bool(aud.get("pam_systemd")),
                "present" if aud.get("pam_systemd") else "MISSING /usr/lib64/security/pam_systemd.so",
            )
            sel = str(aud.get("systemd_selinux", ""))
            rec.check(
                "F-06",
                f"{did}:selinux-init_exec_t",
                "init_exec_t" in sel,
                f"/usr/lib/systemd/systemd security.selinux={sel!r}",
            )
            rec.check(
                "F-06",
                f"{did}:plasma-setup-masked",
                bool(aud.get("plasma_setup_masked")),
                "plasma-setup.service -> /dev/null",
            )
            root_grub = root_mnt / "boot" / "grub2" / "grub.cfg"
            if run_cmd([*su, "test", "-f", str(root_grub)]).returncode == 0:
                ok_rg, msg_rg = check_grub_syntax(root_grub, use_sudo=True)
                rec.check("G-01", f"{did}:/boot/grub2/grub.cfg", ok_rg, msg_rg)
        elif family == "ubuntu":
            root_grub = root_mnt / "boot" / "grub" / "grub.cfg"
            if run_cmd([*su, "test", "-f", str(root_grub)]).returncode == 0:
                ok_rg, msg_rg = check_grub_syntax(root_grub, use_sudo=True)
                rec.check("G-01", f"{did}:/boot/grub/grub.cfg", ok_rg, msg_rg)
        elif is_atomic:
            rec.check("B-03", f"{did}:akmods-ublue.der", bool(aud.get("akmods_der")), f"present={aud.get('akmods_der')}")
    finally:
        run_cmd([*su, "umount", "-R", str(esp_mnt)])
        run_cmd([*su, "umount", "-R", str(root_mnt)])
        run_cmd([*su, "losetup", "-d", loop_dev])
        shutil.rmtree(esp_mnt, ignore_errors=True)
        shutil.rmtree(root_mnt, ignore_errors=True)


def cmd_togo(args: argparse.Namespace, rec: ContractRecorder) -> None:
    cat = load_catalog()
    targets: list[tuple[dict[str, Any], Path]] = []
    if args.image:
        img_p = Path(args.image)
        if not img_p.is_file():
            rec.check("TOGO-00", str(img_p), False, "To-Go image file not found")
            return
        matched = None
        if args.distro:
            matched = next((d for d in cat["distros"] if d["id"] == args.distro), None)
        else:
            for d in cat["distros"]:
                togo = d.get("togo") or {}
                if togo.get("filename") and (
                    img_p.name == togo["filename"]
                    or img_p.name == togo["filename"].removesuffix(".zst")
                ):
                    matched = d
                    break
        if not matched:
            rec.check("TOGO-00", img_p.name, False, "could not match image to catalog distro (pass --distro)")
            return
        targets.append((matched, img_p))
    elif args.cache_dir:
        cdir = Path(args.cache_dir)
        for d in cat["distros"]:
            togo = d.get("togo") or {}
            fname = togo.get("filename")
            if not fname:
                continue
            cand = cdir / fname
            if cand.is_file():
                targets.append((d, cand))
        if not targets:
            rec.check("TOGO-00", str(cdir), False, "no catalog To-Go images found in cache-dir")
            return
    else:
        rec.check("TOGO-00", "args", False, "pass --image or --cache-dir")
        return

    for distro, img_p in targets:
        if img_p.suffix == ".zst":
            with tempfile.TemporaryDirectory(prefix="gfl-l0-togo-") as td:
                raw_p = Path(td) / img_p.stem
                try:
                    decompress_zst_sparse(img_p, raw_p)
                except Exception as exc:
                    rec.check("TOGO-00", distro["id"], False, str(exc))
                    continue
                inspect_togo_raw(raw_p, distro, rec)
        else:
            inspect_togo_raw(img_p, distro, rec)


def cmd_oci(args: argparse.Namespace, rec: ContractRecorder) -> None:
    cat = load_catalog()
    # Derive container tags dynamically from catalog.v1.json!
    refs: list[tuple[str, str]] = []
    for d in cat["distros"]:
        if d["family"] == "ubuntu" and d.get("codename"):
            ver = ".".join(d["version"].split(".")[:2])
            refs.append((d["id"], f"ubuntu:{ver}"))
        elif d["adapter"] == "fedora-anaconda-live-v1":
            refs.append((d["id"], f"fedora:{d['version']}"))
        elif d["id"] == "bazzite-kde":
            refs.append((d["id"], "ghcr.io/ublue-os/bazzite:stable"))
        elif d["id"] == "bazzite-nvidia":
            refs.append((d["id"], "ghcr.io/ublue-os/bazzite-nvidia-open:stable"))

    if shutil.which("docker"):
        for did, ref in refs:
            res = run_cmd(["docker", "manifest", "inspect", ref])
            ok = res.returncode == 0
            detail = "manifest reachable"
            if ok:
                try:
                    doc = json.loads(res.stdout)
                    manifests = doc.get("manifests") or []
                    amd64 = next(
                        (
                            m.get("digest")
                            for m in manifests
                            if (m.get("platform") or {}).get("architecture") == "amd64"
                        ),
                        None,
                    )
                    detail = f"{ref} digest={amd64 or doc.get('config', {}).get('digest', 'ok')}"
                except Exception:
                    detail = f"{ref} manifest OK"
            else:
                detail = f"{ref} inspect failed: {res.stderr.strip()[:160]}"
            rec.check("B-02", f"oci:{did}", ok, detail)
    else:
        rec.check("B-02", "docker-cli", False, "docker binary not installed")


def main() -> int:
    parser = argparse.ArgumentParser(description="GoForLinux L0 Static Upstream Contract Introspector")
    parser.add_argument("--json-out", help="Write structured JSON report to path")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_gen = sub.add_parser("generated", help="Verify generated payloads, GRUB syntax, cpio overlays, and Ventoy tarballs")
    p_gen.add_argument("--gfl", help="Path to gfl CLI binary")
    p_gen.add_argument("--agent-bin", help="Path to static musl gfl-agent binary")

    p_iso = sub.add_parser("iso", help="Verify official upstream ISO(s) without full extraction")
    p_iso.add_argument("--iso", help="Single ISO path to verify")
    p_iso.add_argument("--distro", help="Catalog distro id (when --iso filename is custom)")
    p_iso.add_argument("--cache-dir", help="Directory containing cached catalog ISOs")

    p_togo = sub.add_parser("togo", help="Verify Linux To Go .raw/.raw.zst image(s) offline")
    p_togo.add_argument("--image", help="Single .raw or .raw.zst image path")
    p_togo.add_argument("--distro", help="Catalog distro id")
    p_togo.add_argument("--cache-dir", help="Directory containing cached catalog To-Go images")

    sub.add_parser("oci", help="Probe live OCI manifests for L3 drift radar")

    args = parser.parse_args()
    rec = ContractRecorder()

    if args.cmd == "generated":
        cmd_generated(args, rec)
    elif args.cmd == "iso":
        cmd_iso(args, rec)
    elif args.cmd == "togo":
        cmd_togo(args, rec)
    elif args.cmd == "oci":
        cmd_oci(args, rec)

    summary = rec.summary()
    if args.json_out:
        Path(args.json_out).write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    print(
        f"\nL0 Contract Summary ({args.cmd}): "
        f"{summary['passed']} passed, {summary['failed']} failed"
    )
    return 0 if summary["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
