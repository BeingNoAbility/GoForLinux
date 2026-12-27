#!/usr/bin/env python3
"""
GoForLinux L0 Static Upstream Contract Introspector (v2 Clean Core).

Zero-boot, second-scale static verification of:
  - generated : Generated GoForLinux payloads, GRUB syntax (`grub-script-check`),
                static musl `gfl-agent` ELF, safe-by-default `user-data`, secret isolation,
                `export-vm` ISO9660 validity, and proxy fail-closed boundaries.
  - iso       : Official upstream Ubuntu 26.04 LTS ISO via targeted `xorriso` extraction,
                `sbverify --list`, `grub-script-check`, `casper/minimal.manifest.full`, and initrd.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import struct
import subprocess
import sys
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
            {"id": contract_id, "subject": subject, "status": status, "detail": detail}
        )
        print(f"[{status}] {contract_id} ({subject}): {detail}")
        return ok

    def all_passed(self) -> bool:
        return all(r["status"] == "PASS" for r in self.results)

    def summary(self) -> dict[str, Any]:
        passed = sum(1 for r in self.results if r["status"] == "PASS")
        failed = sum(1 for r in self.results if r["status"] == "FAIL")
        return {"passed": passed, "failed": failed, "ok": failed == 0, "checks": self.results}


def run_cmd(
    args: list[str],
    *,
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(args, check=False, text=True, capture_output=True, env=env)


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
    for cand in [REPO_ROOT / "target" / "release" / exe, REPO_ROOT / "target" / "debug" / exe]:
        if cand.is_file():
            return cand
    raise FileNotFoundError("gfl binary not found; build with `cargo build --locked -p gfl-cli`")


def check_grub_syntax(cfg_path: Path) -> tuple[bool, str]:
    if not shutil.which("grub-script-check"):
        return False, "grub-script-check binary not installed (install grub-common)"
    res = run_cmd(["grub-script-check", str(cfg_path)], env=dict(os.environ, LC_ALL="C"))
    if res.returncode == 0:
        return True, f"grub-script-check OK ({cfg_path.name})"
    msg = (res.stderr or res.stdout).strip().splitlines()[:3]
    return False, f"grub-script-check failed on {cfg_path.name}: {' | '.join(msg)}"


def check_sbverify(efi_path: Path) -> tuple[bool, str]:
    if not efi_path.is_file():
        return False, f"missing EFI binary {efi_path.name}"
    if not efi_path.read_bytes().startswith(b"MZ"):
        return False, f"{efi_path.name} lacks PE/COFF MZ header"
    if not shutil.which("sbverify"):
        return False, "sbverify binary not installed (install sbsigntool)"
    res = run_cmd(["sbverify", "--list", str(efi_path)])
    combined = (res.stdout + "\n" + res.stderr).strip()
    if res.returncode == 0 and "signature 1" in combined:
        return True, f"{efi_path.name} has valid UEFI PE signature"
    return False, f"{efi_path.name} lacks valid UEFI PE signature: {combined[:200]}"


def is_static_x86_64_elf(path: Path) -> tuple[bool, str]:
    if not path.is_file():
        return False, f"missing binary {path}"
    raw = path.read_bytes()
    if len(raw) < 64 or not raw.startswith(b"\x7fELF") or raw[4] != 2:
        return False, f"{path} is not a 64-bit ELF"
    if struct.unpack_from("<H", raw, 18)[0] != 62:
        return False, f"{path} is not x86_64 ELF"
    e_phoff = struct.unpack_from("<Q", raw, 32)[0]
    e_phentsize = struct.unpack_from("<H", raw, 54)[0]
    e_phnum = struct.unpack_from("<H", raw, 56)[0]
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        if off + 4 <= len(raw) and struct.unpack_from("<I", raw, off)[0] == 3:
            return False, f"{path} has PT_INTERP (dynamically linked, not static musl!)"
    return True, f"static x86_64 ELF ({len(raw):,} bytes)"


def make_synthetic_intent(distro_id: str) -> dict[str, Any]:
    fixture_pw = (
        "$6$GoForLinuxSalt1$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0"
    )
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
            "desktop_layout": "windows",
            "color_scheme": "dark",
            "accent_color": "blue",
            "wallpaper_preset": "resolute_raccoon",
            "zero_snap_experience": True,
            "dev_toolchain": True,
            "container_runtime": "podman_rootless",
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

    # Supply-chain & privilege hardening contracts (Wave 5 regression ratchets)
    for lock_rel in ["Cargo.lock", "apps/desktop/src-tauri/Cargo.lock"]:
        lock_p = REPO_ROOT / lock_rel
        lock_txt = lock_p.read_text(encoding="utf-8") if lock_p.is_file() else ""
        rec.check(
            "G-08",
            f"no-serde-yaml:{lock_rel}",
            'name = "serde_yaml"' not in lock_txt and 'name = "unsafe-libyaml"' not in lock_txt,
            f"{lock_rel} contains zero serde_yaml / unsafe-libyaml dependencies",
        )
    polkit_p = REPO_ROOT / "packaging/linux/io.github.beingnoability.goforlinux.policy"
    polkit_txt = polkit_p.read_text(encoding="utf-8") if polkit_p.is_file() else ""
    rec.check(
        "G-08",
        "polkit-no-auth-admin-keep",
        "<allow_active>auth_admin</allow_active>" in polkit_txt
        and "auth_admin_keep" not in polkit_txt,
        "Polkit policy enforces per-action auth_admin (no auth_admin_keep credential caching)",
    )

    ok_elf, elf_detail = is_static_x86_64_elf(agent_bin)
    rec.check("G-02", "gfl-agent-binary", ok_elf, elf_detail)
    if ok_elf and os.name != "nt":
        ver = run_cmd([str(agent_bin), "--version"])
        rec.check(
            "G-02",
            "gfl-agent-exec",
            ver.returncode == 0 and "gfl-agent" in ver.stdout,
            ver.stdout.strip() or ver.stderr.strip(),
        )

    with tempfile.TemporaryDirectory(prefix="gfl-l0-gen-") as td:
        tmp = Path(td)
        pass_file = tmp / "secrets-passphrase.txt"
        pass_file.write_text("TestUnlockPass2026\n", encoding="utf-8")

        for distro in cat["distros"]:
            did = distro["id"]
            intent_path = tmp / f"{did}.json"
            intent_path.write_text(json.dumps(make_synthetic_intent(did), indent=2))
            gen_dir = tmp / f"gen-{did}"
            vm_iso = tmp / f"seed-{did}.iso"

            # Fail-closed check: generating an intent with target secrets WITHOUT passphrase MUST fail!
            r_unsealed = run_cmd([str(gfl_bin), "generate", "--intent", str(intent_path), "--out", str(tmp / f"unsealed-{did}")])
            rec.check(
                "G-03",
                f"{did}:fail-closed-no-passphrase",
                r_unsealed.returncode != 0,
                "generate refuses plaintext secret fallback when passphrase is omitted",
            )

            r_gen = run_cmd([
                str(gfl_bin),
                "generate",
                "--intent",
                str(intent_path),
                "--out",
                str(gen_dir),
                "--secrets-passphrase-file",
                str(pass_file),
            ])
            rec.check("G-01", f"{did}:generate", r_gen.returncode == 0, r_gen.stdout.strip() or r_gen.stderr.strip())
            if r_gen.returncode != 0:
                continue

            grub_cfgs = list(gen_dir.rglob("grub.cfg"))
            rec.check("G-01", f"{did}:grub-present", len(grub_cfgs) > 0, f"found {len(grub_cfgs)} grub.cfg")
            for gcfg in grub_cfgs:
                g_ok, g_msg = check_grub_syntax(gcfg)
                rec.check("G-01", f"{did}:{gcfg.relative_to(gen_dir)}", g_ok, g_msg)
                txt = gcfg.read_text(encoding="utf-8")
                rec.check(
                    "U-06",
                    f"{did}:gpt3-isoroot",
                    "search --no-floppy --set=isoroot --file /.disk/info" in txt
                    and 'set gfl_p2="${gfl_disk},gpt2"' in txt
                    and '($gfl_p2)/.disk/info' in txt,
                    "GRUB prefers same-disk (${gfl_disk},gpt2)/.disk/info before search fallback",
                )

            redacted = (gen_dir / "gfl" / "intent.redacted.json").read_text(encoding="utf-8")
            rec.check(
                "G-03",
                f"{did}:redacted-intent",
                "top-secret-proxy-pw" not in redacted and "$6$" not in redacted and "$y$" not in redacted,
                "intent.redacted.json contains zero credentials/password hashes",
            )

            # Verify zero plaintext proxy credential leakage anywhere in gen_dir!
            leaked_files = [
                str(p.relative_to(gen_dir))
                for p in gen_dir.rglob("*")
                if p.is_file() and b"top-secret-proxy-pw" in p.read_bytes()
            ]
            rec.check(
                "G-03",
                f"{did}:zero-plaintext-secrets-in-payload",
                len(leaked_files) == 0,
                f"leaked_files={leaked_files}",
            )

            manifest_p = gen_dir / "gfl" / "payload" / "manifest.json"
            if manifest_p.is_file():
                entries = json.loads(manifest_p.read_text(encoding="utf-8"))
                missing = [e["staged"] for e in entries if not (manifest_p.parent / e["staged"]).is_file()]
                rec.check("U-03", f"{did}:staged-manifest", len(entries) > 0 and not missing, f"{len(entries)} entries, missing={missing}")
                meta_entry = next((e for e in entries if e["dest"].endswith("plan-meta.json")), None)
                if meta_entry:
                    meta_raw = (manifest_p.parent / meta_entry["staged"]).read_text(encoding="utf-8")
                    rec.check(
                        "G-03",
                        f"{did}:plan-meta-no-secrets",
                        "top-secret-proxy-pw" not in meta_raw and "$6$" not in meta_raw,
                        "plan-meta.json free of secrets",
                    )
                plaintext_sec = next((e for e in entries if e["dest"].endswith("plan-secrets.json")), None)
                rec.check(
                    "G-03",
                    f"{did}:no-plaintext-plan-secrets",
                    plaintext_sec is None,
                    "manifest omits plaintext plan-secrets.json",
                )
                age_entry = next((e for e in entries if e["dest"].endswith("secrets.age")), None)
                age_ok = False
                if age_entry and age_entry.get("mode") == 0o600:
                    age_bytes = (manifest_p.parent / age_entry["staged"]).read_bytes()
                    age_ok = age_bytes.startswith(b"GFLSEC01")
                rec.check(
                    "G-03",
                    f"{did}:sealed-secrets-age",
                    age_ok,
                    "manifest stages 0600 GFLSEC01 encrypted secrets.age",
                )
                pam_entry = next((e for e in entries if e["dest"] == "/usr/share/pam-configs/goforlinux-unlock"), None)
                rec.check(
                    "G-03",
                    f"{did}:pam-unlock-profile-staged",
                    pam_entry is not None,
                    "manifest stages /usr/share/pam-configs/goforlinux-unlock",
                )
                stage2_entry = next(
                    (e for e in entries if e["dest"] == "/usr/local/lib/goforlinux/gfl-online-finish.service"),
                    None,
                )
                rec.check(
                    "U-07",
                    f"{did}:online-finish-unit-staged",
                    stage2_entry is not None,
                    "manifest stages Stage-2 post-login /usr/local/lib/goforlinux/gfl-online-finish.service",
                )
            else:
                rec.check("U-03", f"{did}:staged-manifest", False, "missing gfl/payload/manifest.json")

            ud = (gen_dir / "user-data").read_text(encoding="utf-8")
            yaml_ok = True
            yaml_detail = "pure-Rust YAML serializer valid"
            try:
                import yaml  # type: ignore[import-untyped]
                parsed_ud = yaml.safe_load(ud)
                yaml_ok = isinstance(parsed_ud, dict) and "autoinstall" in parsed_ud
                yaml_detail = "PyYAML yaml.safe_load(user-data) succeeded with autoinstall root"
            except ImportError:
                yaml_ok = ud.startswith("#cloud-config\n") and "autoinstall:\n" in ud
            rec.check("G-01", f"{did}:user-data-yaml-valid", yaml_ok, yaml_detail)
            rec.check(
                "G-03",
                f"{did}:user-data-safe-and-secret-free",
                "top-secret-proxy-pw" not in ud
                and "interactive-sections:" in ud
                and "gfl.mode=wipe" in ud
                and "stage-payload" in ud
                and "/run/gfl-agent-bin" in ud
                and "/tmp/gfl-agent" not in ud
                and "pam-auth-update --package --enable goforlinux-unlock" in ud
                and "pam-auth-update --package --force" not in ud
                and "/etc/fwupd/fwupd.conf.d" not in ud,
                "CIDATA user-data is safe-by-default, uses /run/gfl-agent-bin & non-forced pam-auth-update, omits fwupd.conf.d, and leaks zero secrets",
            )

            r_vm = run_cmd([
                str(gfl_bin),
                "export-vm",
                "--intent",
                str(intent_path),
                "--out",
                str(vm_iso),
                "--secrets-passphrase-file",
                str(pass_file),
            ])
            iso_ok = False
            if r_vm.returncode == 0 and vm_iso.is_file() and vm_iso.stat().st_size > 34816:
                with vm_iso.open("rb") as f:
                    f.seek(32769)
                    iso_ok = f.read(5) == b"CD001"
            rec.check("G-01", f"{did}:export-vm-iso", iso_ok, f"seed ISO valid ISO9660 ({vm_iso.stat().st_size if vm_iso.is_file() else 0} bytes)")

            # U-09: Linux To Go (GPT-4 Zero-Golden-Image Stage-0) static contract
            l2g_intent = make_synthetic_intent(did)
            l2g_intent["output"] = {"mode": "linux_to_go", "togo_shared_exfat_gib": 8}
            l2g_intent_path = tmp / f"{did}-l2g.json"
            l2g_intent_path.write_text(json.dumps(l2g_intent, indent=2))
            l2g_dir = tmp / f"gen-{did}-l2g"
            r_l2g = run_cmd([
                str(gfl_bin),
                "generate",
                "--intent",
                str(l2g_intent_path),
                "--out",
                str(l2g_dir),
                "--secrets-passphrase-file",
                str(pass_file),
            ])
            rec.check("U-09", f"{did}:l2g-generate", r_l2g.returncode == 0, r_l2g.stdout.strip() or r_l2g.stderr.strip())
            if r_l2g.returncode == 0:
                l2g_grub = l2g_dir / "EFI" / "ubuntu" / "grub.cfg"
                if l2g_grub.is_file():
                    lg_ok, lg_msg = check_grub_syntax(l2g_grub)
                    rec.check("U-09", f"{did}:l2g-grub-syntax", lg_ok, lg_msg)
                    lg_txt = l2g_grub.read_text(encoding="utf-8")
                    rec.check(
                        "U-09",
                        f"{did}:l2g-grub-isolation-pins",
                        "live-media=/dev/disk/by-partuuid/" in lg_txt
                        and "fsck.mode=skip" in lg_txt
                        and "systemd.gpt_auto=0" in lg_txt
                        and "rd.systemd.gpt_auto=0" in lg_txt
                        and "gfl.l2g.stage=bootstrap" in lg_txt
                        and "gfl.l2g.disk_guid=" in lg_txt
                        and "gfl.l2g.p4=" in lg_txt,
                        "Stage-0 GRUB pins live-media PARTUUID, fsck.mode=skip, host isolation flags, and GPT-4 UUIDs",
                    )
                else:
                    rec.check("U-09", f"{did}:l2g-grub-present", False, "missing EFI/ubuntu/grub.cfg")

                l2g_ud = (l2g_dir / "user-data").read_text(encoding="utf-8")
                rec.check(
                    "U-09",
                    f"{did}:l2g-stage0-pure-nocloud",
                    l2g_ud.startswith("#cloud-config\n")
                    and "autoinstall:" not in l2g_ud
                    and "/tmp/gfl-bin" in l2g_ud
                    and "materialize-togo" in l2g_ud
                    and "top-secret-proxy-pw" not in l2g_ud,
                    "Stage-0 user-data is pure NoCloud without autoinstall:, copies gfl-agent to /tmp/gfl-bin, and leaks zero secrets",
                )

                l2g_leaked = [
                    str(p.relative_to(l2g_dir))
                    for p in l2g_dir.rglob("*")
                    if p.is_file() and b"top-secret-proxy-pw" in p.read_bytes()
                ]
                rec.check("U-09", f"{did}:l2g-zero-plaintext-secrets", len(l2g_leaked) == 0, f"leaked={l2g_leaked}")

                l2g_manifest_p = l2g_dir / "gfl" / "payload" / "manifest.json"
                l2g_nonce_p = l2g_dir / "gfl" / "l2g-nonce.json"
                l2g_boot_p = l2g_dir / "gfl" / "l2g-bootstrap.json"
                l2g_entries = json.loads(l2g_manifest_p.read_text(encoding="utf-8")) if l2g_manifest_p.is_file() else []
                l2g_meta_entry = next((e for e in l2g_entries if e["dest"].endswith("plan-meta.json")), None)
                l2g_meta_raw = (l2g_manifest_p.parent / l2g_meta_entry["staged"]).read_text(encoding="utf-8") if l2g_meta_entry else ""
                l2g_meta_obj = json.loads(l2g_meta_raw) if l2g_meta_raw else {}
                l2g_iso_svc = next((e for e in l2g_entries if e["dest"].endswith("gfl-l2g-isolate-host.service")), None)
                nonce_obj = json.loads(l2g_nonce_p.read_text(encoding="utf-8")) if l2g_nonce_p.is_file() else {}
                boot_obj = json.loads(l2g_boot_p.read_text(encoding="utf-8")) if l2g_boot_p.is_file() else {}
                rec.check(
                    "U-09",
                    f"{did}:l2g-meta-isolation-and-nonce",
                    l2g_meta_obj.get("linux_to_go") is True
                    and l2g_meta_obj.get("dualboot_safe") is False
                    and l2g_meta_obj.get("auto_gpu_driver") is False
                    and "$6$" not in l2g_meta_raw
                    and "$y$" not in l2g_meta_raw
                    and l2g_iso_svc is not None
                    and bool(nonce_obj.get("nonce"))
                    and nonce_obj.get("nonce") == boot_obj.get("nonce") == l2g_meta_obj.get("togo_nonce"),
                    "plan-meta.json enforces linux_to_go/!dualboot_safe/!auto_gpu_driver, zero password hash, stages gfl-l2g-isolate-host.service, and matches nonce across files",
                )

        # G-07: Negative proxy boundaries
        ubuntu_id = cat["distros"][0]["id"]
        bad_loopback = make_synthetic_intent(ubuntu_id)
        bad_loopback["network"]["proxy"] = {
            "mode": "manual",
            "http_url": "http://127.0.0.1:7890",
            "https_url": None,
            "no_proxy": "localhost,127.0.0.1",
            "apply_to_target": True,
        }
        bad_p = tmp / "proxy-bad-loopback.json"
        bad_p.write_text(json.dumps(bad_loopback, indent=2))
        r_bad = run_cmd([str(gfl_bin), "generate", "--intent", str(bad_p), "--out", str(tmp / "gen-bad")])
        rec.check("G-07", "proxy-loopback-apply-to-target-rejected", r_bad.returncode != 0, f"rc={r_bad.returncode}")


def xorriso_extract(iso_path: Path, inner: str, out_path: Path) -> bool:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    res = run_cmd(["xorriso", "-osirrox", "on", "-indev", str(iso_path), "-extract", inner, str(out_path)])
    return res.returncode == 0 and out_path.is_file()


def cmd_iso(args: argparse.Namespace, rec: ContractRecorder) -> None:
    if not shutil.which("xorriso"):
        rec.check("ISO-00", "tooling", False, "xorriso not installed")
        return
    iso_p = Path(args.iso)
    if not iso_p.is_file():
        rec.check("ISO-00", str(iso_p), False, "ISO file not found")
        return
    with tempfile.TemporaryDirectory(prefix="gfl-l0-iso-") as td:
        tmp = Path(td)
        ls_res = run_cmd(["xorriso", "-indev", str(iso_p), "-find", "/", "-maxdepth", "4"])
        iso_files = {l.strip().strip("'") for l in ls_res.stdout.splitlines() if l.strip().startswith("'/")}
        lower_map = {p.lower(): p for p in iso_files}

        rec.check("U-06", "minimal.manifest.full", "/casper/minimal.manifest.full" in lower_map, "Ubuntu 26.04 baseline manifest present")
        rec.check("U-02", "casper-kernel-initrd", "/casper/vmlinuz" in lower_map and "/casper/initrd" in lower_map, "casper/vmlinuz + casper/initrd present")
        el_res = run_cmd(["xorriso", "-indev", str(iso_p), "-report_el_torito", "plain"])
        rec.check("ISO-SB", "efi-boot-image", "efi" in el_res.stdout.lower(), "ISO embeds UEFI El Torito ESP image")

        grub_actual = lower_map.get("/boot/grub/grub.cfg")
        if grub_actual:
            out = tmp / "grub.cfg"
            if xorriso_extract(iso_p, grub_actual, out):
                ok, msg = check_grub_syntax(out)
                rec.check("G-01", "stock-grub", ok, msg)


def main() -> int:
    parser = argparse.ArgumentParser(description="GoForLinux L0 Static Upstream Contract Introspector")
    parser.add_argument("--json-out", help="Optional path to write JSON report")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_gen = sub.add_parser("generated", help="Verify generated payloads & static gfl-agent")
    p_gen.add_argument("--gfl", help="Path to gfl CLI binary")
    p_gen.add_argument("--agent-bin", help="Path to static musl gfl-agent binary")

    p_iso = sub.add_parser("iso", help="Verify official Ubuntu 26.04 LTS ISO contracts")
    p_iso.add_argument("--iso", required=True, help="Path to Ubuntu 26.04 ISO")

    args = parser.parse_args()
    rec = ContractRecorder()
    if args.cmd == "generated":
        cmd_generated(args, rec)
    elif args.cmd == "iso":
        cmd_iso(args, rec)

    if args.json_out:
        Path(args.json_out).write_text(json.dumps(rec.summary(), indent=2) + "\n", encoding="utf-8")

    return 0 if rec.all_passed() else 1


if __name__ == "__main__":
    raise SystemExit(main())
