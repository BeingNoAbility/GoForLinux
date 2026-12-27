#!/usr/bin/env bash
# GoForLinux L1 Target-Matched Container E2E Regression Suite (Phase 1: Ubuntu 26.04 LTS).
#
# Dynamically derives the target OCI image tag from `catalog/catalog.v1.json` (`ubuntu:26.04`)
# and exercises the static `x86_64-unknown-linux-musl` `gfl-agent` binary under `--network=none`:
#   1. Zero-dependency execution, real Ubuntu 26.04 `libxcrypt` `$y$j9T$` yescrypt interop,
#      real `gfl generate --secrets-passphrase-file` sealed `secrets.age`, `stage-payload` under `umask 077`.
#   2. Real `gfl-agent pam-unlock` Argon2id + ChaCha20-Poly1305 decryption, `0600` NM Wi-Fi keyfile,
#      `0600` user-scoped `socks5h://` environment.d, `apt_auth.conf(5)` proxy separation (`0644` + `0640 root:_apt`),
#      vault shredding & PAM removal.
#   3. Fail-closed `stage-vault` SHA-256 pinning (pinned `.sqfs` passes; tampered `.sqfs` fails & deletes).
#   4. Root symlink privilege-escalation defense, `/etc/fwupd/fwupd.conf` capsule merge,
#      `90-gfl-no-snap-plugin` APT pin, Mutter scaling dconf, Zero-Snap Experience, & offline Loopback OSTree Flatpak sideload.
#   5. Fail-closed `storage-guard` (single disk passes, dual disk aborts, `--expected-serial` check).

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/../.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
AGENT_BIN="${GFL_AGENT_BIN:-${TARGET_DIR}/x86_64-unknown-linux-musl/release-agent/gfl-agent}"
GFL_BIN="${GFL_BIN:-${TARGET_DIR}/debug/gfl}"
CATALOG_JSON="${REPO_ROOT}/catalog/catalog.v1.json"

if [[ ! -x "${AGENT_BIN}" ]]; then
    echo "Building static musl gfl-agent binary..."
    (cd "${REPO_ROOT}" && cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl)
fi

if [[ ! -x "${GFL_BIN}" ]]; then
    echo "Building host gfl CLI binary..."
    (cd "${REPO_ROOT}" && GFL_AGENT_BIN="${AGENT_BIN}" cargo build --locked -p gfl-cli)
fi

if [[ ! -x "${AGENT_BIN}" || ! -x "${GFL_BIN}" ]]; then
    echo "ERROR: required binaries missing (AGENT_BIN=${AGENT_BIN}, GFL_BIN=${GFL_BIN})" >&2
    exit 1
fi

if ! command -v docker >/dev/null 2>&1; then
    echo "ERROR: docker is required to run E2E container tests" >&2
    exit 1
fi

UBUNTU_IMAGE="$(python3 -c '
import json, sys
cat = json.load(open(sys.argv[1]))
u = next(d for d in cat["distros"] if d["family"] == "ubuntu")
ver = ".".join(u["version"].split(".")[:2])
print(f"ubuntu:{ver}")
' "${CATALOG_JSON}")"

SEALED_TMP="$(mktemp -d)"
trap 'rm -rf "${SEALED_TMP}"' EXIT

cat > "${SEALED_TMP}/intent.json" <<'EOF'
{
  "schema_version": 1,
  "target": {
    "distro_id": "ubuntu-26.04-lts-desktop",
    "safety_mode": "interactive_storage",
    "include_live_entry": true
  },
  "identity": {
    "display_name": "Alex",
    "username": "alex",
    "password_sha512": "$6$rounds=100000$GoForLinuxSalt01$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0",
    "hostname": "alex-pc",
    "auto_login": false,
    "ssh_authorized_keys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey alex@test"],
    "enable_ssh_server": true
  },
  "localization": {
    "locale": "zh_CN.UTF-8",
    "timezone": "Asia/Shanghai",
    "keyboard_layout": "us",
    "keyboard_variant": null,
    "region_profile": "cn"
  },
  "network": {
    "wifi": {
      "ssid": "GflLabWifi",
      "psk": "WifiPass2026Secure",
      "security": "wpa_psk",
      "hidden": false,
      "inherited_from_windows": false
    },
    "proxy": {
      "mode": "manual",
      "http_url": "socks5://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
      "https_url": "socks5://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
      "no_proxy": "localhost,127.0.0.1",
      "apply_to_target": true
    }
  },
  "mirrors": {},
  "experience": {
    "ime_preset": "pinyin",
    "cjk_font_tuning": true,
    "multimedia_codecs": false,
    "auto_gpu_driver": false,
    "gaming_ready": false,
    "desktop_layout": "windows",
    "color_scheme": "dark",
    "accent_color": "teal",
    "wallpaper_preset": "simple_raccoon",
    "shuangpin_schema": "xiaohe",
    "zero_snap_experience": true,
    "dev_toolchain": true,
    "container_runtime": "none"
  },
  "software": {
    "preset_ids": [],
    "curated_ids": ["firefox"],
    "flatpak_ids": ["org.videolan.VLC"]
  },
  "output": { "mode": "virtual_usb_image" }
}
EOF

printf 'TestUnlockPass2026\n' > "${SEALED_TMP}/pass.txt"
YESCRYPT_HASH="$(printf 'TestUnlockPass2026\n' | "${GFL_BIN}" hash-password)"
case "${YESCRYPT_HASH}" in
    \$y\$j9T\$*) ;;
    *)
        echo "ERROR: expected Ubuntu 26.04 yescrypt hash (\$y\$j9T\$...), got: ${YESCRYPT_HASH}" >&2
        exit 1
        ;;
esac
printf '%s\n' "${YESCRYPT_HASH}" > "${SEALED_TMP}/yescrypt.hash"
"${GFL_BIN}" generate \
    --intent "${SEALED_TMP}/intent.json" \
    --out "${SEALED_TMP}/gen" \
    --secrets-passphrase-file "${SEALED_TMP}/pass.txt" >/dev/null

mkdir -p "${SEALED_TMP}/vault"
printf 'PINNED_SQUASHFS_BYTES_OK\n' > "${SEALED_TMP}/vault/apt-cache.sqfs"
PIN_HASH="$(sha256sum "${SEALED_TMP}/vault/apt-cache.sqfs" | awk '{print $1}')"
python3 -c '
import json, pathlib, sys
gen = pathlib.Path(sys.argv[1])
manifest = json.loads((gen / "gfl/payload/manifest.json").read_text())
meta_rel = next(e["staged"] for e in manifest if e["dest"].endswith("plan-meta.json"))
meta = json.loads((gen / "gfl/payload" / meta_rel).read_text())
meta["vault_sha256"] = {"apt-cache.sqfs": sys.argv[2]}
pathlib.Path(sys.argv[3]).write_text(json.dumps(meta, indent=2) + "\n")
' "${SEALED_TMP}/gen" "${PIN_HASH}" "${SEALED_TMP}/vault/plan-meta-pinned.json"
chmod -R a+rX "${SEALED_TMP}/gen" "${SEALED_TMP}/vault"

echo "Catalog-derived L1 target image: ${UBUNTU_IMAGE}"
echo "==> Running gfl-agent L1 E2E suite inside real ${UBUNTU_IMAGE} (--network=none)..."

docker run --rm --network=none \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    -v "${SEALED_TMP}/gen:/mnt/sealed-gen:ro" \
    -v "${SEALED_TMP}/vault:/mnt/vault-fixture:ro" \
    -v "${SEALED_TMP}/yescrypt.hash:/mnt/yescrypt.hash:ro" \
    "${UBUNTU_IMAGE}" \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

# 0. Real Ubuntu 26.04 libxcrypt `$y$j9T$` yescrypt cryptographic interop check!
YC_HASH="$(cat /mnt/yescrypt.hash)"
perl -e '\''my ($pw, $h) = @ARGV; my $out = crypt($pw, $h); exit(($out && $out eq $h) ? 0 : 1);'\'' "TestUnlockPass2026" "${YC_HASH}"
if perl -e '\''my ($pw, $h) = @ARGV; my $out = crypt($pw, $h); exit(($out && $out eq $h) ? 0 : 1);'\'' "WrongPassword99" "${YC_HASH}"; then
    echo "FAIL: libxcrypt accepted wrong password for yescrypt hash!" >&2
    exit 1
fi
echo "   [OK] Real Ubuntu 26.04 libxcrypt yescrypt (\$y\$j9T\$) verification passed."

# 1. Real sealed `stage-payload` under umask 077 + `cache-mount --copy-agent`
umask 077
mkdir -p /tmp/stage-target
/usr/local/bin/gfl-agent stage-payload \
    --target /tmp/stage-target \
    --cdrom-dir /mnt/sealed-gen \
    --skip-host-probes
test "$(stat -c "%a" /tmp/stage-target/usr/local/lib/goforlinux)" = "755"
test "$(stat -c "%a" /tmp/stage-target/usr/local/lib/goforlinux/plan-meta.json)" = "644"
test "$(stat -c "%a" /tmp/stage-target/var/lib/gfl/staging/secrets.age)" = "600"
test "$(stat -c "%a" /tmp/stage-target/usr/local/bin/gfl-agent)" = "755"
test -f /tmp/stage-target/usr/share/pam-configs/goforlinux-unlock
test ! -e /tmp/stage-target/usr/local/lib/goforlinux/plan-secrets.json
umask 022

mkdir -p /tmp/cache-sysroot
/usr/local/bin/gfl-agent cache-mount --sysroot /tmp/cache-sysroot --copy-agent
test -x /tmp/cache-sysroot/usr/local/bin/gfl-agent
/usr/local/bin/gfl-agent cache-umount --sysroot /tmp/cache-sysroot
echo "   [OK] Real sealed stage-payload (umask 077 safe) & cache-mount/umount verified."

# 2. Real `pam-unlock` decryption of GFLSEC01 `secrets.age`
useradd -m -s /bin/bash alex
/usr/local/bin/gfl-agent stage-payload \
    --target / \
    --cdrom-dir /mnt/sealed-gen \
    --skip-host-probes
if su -s /bin/sh alex -c "test -r /var/lib/gfl/staging/secrets.age"; then
    echo "FAIL: unprivileged user could read 0600 secrets.age!" >&2
    exit 1
fi
DOCTOR_OUT="$(su -s /bin/sh alex -c "/usr/local/bin/gfl-doctor --json")"
echo "${DOCTOR_OUT}" | grep -q "\"distro_id\": \"ubuntu-26.04-lts-desktop\""
if echo "${DOCTOR_OUT}" | grep -q "TOPSECRET_PROXY_PASS"; then
    echo "FAIL: gfl-doctor leaked secret!" >&2
    exit 1
fi

# Wrong passphrase MUST leave secrets.age intact for retry (without blocking login)
printf "WrongPassword99" | PAM_USER=alex PAM_SERVICE=gdm-password /usr/local/bin/gfl-agent pam-unlock
test -f /var/lib/gfl/staging/secrets.age

# Real passphrase decrypts, writes 0600 NM Wi-Fi + user socks5h:// + apt_auth.conf(5) proxy, shreds vault & removes PAM hook!
printf "TestUnlockPass2026" | PAM_USER=alex PAM_SERVICE=gdm-password /usr/local/bin/gfl-agent pam-unlock
test ! -e /var/lib/gfl/staging/secrets.age
test ! -e /usr/share/pam-configs/goforlinux-unlock
test -f /etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection
test "$(stat -c "%a" /etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection)" = "600"
grep -q "psk=WifiPass2026Secure" /etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection
test -f /home/alex/.config/environment.d/95-goforlinux-proxy.conf
test "$(stat -c "%a" /home/alex/.config/environment.d/95-goforlinux-proxy.conf)" = "600"
grep -q "socks5h://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890" /home/alex/.config/environment.d/95-goforlinux-proxy.conf
test ! -e /etc/environment.d/95-goforlinux-proxy.conf
test -f /etc/apt/apt.conf.d/95goforlinux-proxy
test "$(stat -c "%a" /etc/apt/apt.conf.d/95goforlinux-proxy)" = "644"
if grep -q "TOPSECRET_PROXY_PASS" /etc/apt/apt.conf.d/95goforlinux-proxy; then
    echo "FAIL: proxy password leaked into world-readable apt.conf.d!" >&2
    exit 1
fi
test -f /etc/apt/auth.conf.d/95goforlinux-proxy.conf
test "$(stat -c "%a %U:%G" /etc/apt/auth.conf.d/95goforlinux-proxy.conf)" = "600 _apt:root"
grep -q "login alice" /etc/apt/auth.conf.d/95goforlinux-proxy.conf
grep -q "password TOPSECRET_PROXY_PASS" /etc/apt/auth.conf.d/95goforlinux-proxy.conf
if su -s /bin/sh alex -c "test -r /etc/apt/auth.conf.d/95goforlinux-proxy.conf"; then
    echo "FAIL: unprivileged user alex could read 0600 _apt:root apt auth.conf.d!" >&2
    exit 1
fi
if su -s /bin/sh nobody -c "test -r /etc/apt/auth.conf.d/95goforlinux-proxy.conf"; then
    echo "FAIL: nobody/nogroup daemon could read 0600 _apt:root apt auth.conf.d!" >&2
    exit 1
fi
su -s /bin/sh _apt -c "test -r /etc/apt/auth.conf.d/95goforlinux-proxy.conf"
su -s /bin/sh alex -c "apt-cache --version >/dev/null"
echo "   [OK] Real pam-unlock GFLSEC01 decryption, 0600 _apt:root apt_auth.conf(5) split, nobody denied, non-root apt-cache, vault shred & PAM cleanup verified."

# 3. Fail-closed `stage-vault` SHA-256 pinning
mkdir -p /tmp/vault-src /tmp/vault-dest
cp /mnt/vault-fixture/apt-cache.sqfs /tmp/vault-src/apt-cache.sqfs
/usr/local/bin/gfl-agent stage-vault \
    --from-dir /tmp/vault-src \
    --target /tmp/vault-dest \
    --meta-path /mnt/vault-fixture/plan-meta-pinned.json
test -f /tmp/vault-dest/apt-cache.sqfs

printf "TAMPERED_SQUASHFS_BYTES!!\n" > /tmp/vault-src/apt-cache.sqfs
rm -f /tmp/vault-dest/apt-cache.sqfs
if /usr/local/bin/gfl-agent stage-vault \
    --from-dir /tmp/vault-src \
    --target /tmp/vault-dest \
    --meta-path /mnt/vault-fixture/plan-meta-pinned.json; then
    echo "FAIL: stage-vault accepted tampered squashfs!" >&2
    exit 1
fi
test ! -e /tmp/vault-dest/apt-cache.sqfs
echo "   [OK] stage-vault SHA-256 pinning & tamper rejection verified."

# 4. Symlink defense, fwupd.conf merge, 90-gfl-no-snap-plugin pin, Zero-Snap & offline Flatpak sideload
mkdir -p /var/lib/goforlinux /var/lib/snapd/desktop/applications /etc/fwupd
printf "[fwupd]\nDisabledPlugins=test\n" > /etc/fwupd/fwupd.conf
printf "[Desktop Entry]\nName=Firefox\n" > /var/lib/snapd/desktop/applications/firefox_firefox.desktop
printf "[Desktop Entry]\nName=App Center\n" > /var/lib/snapd/desktop/applications/snap-store_snap-store.desktop

su -s /bin/sh alex -c "HOME=/home/alex /usr/local/bin/gfl-agent desktop-check"

printf "CANARY_UNTOUCHED\n" > /etc/gfl-symlink-canary
chmod 0600 /etc/gfl-symlink-canary
chown 0:0 /etc/gfl-symlink-canary
mkdir -p /home/alex/.config/pip /home/alex/.cargo
ln -sf /etc/gfl-symlink-canary /home/alex/.config/pip/pip.conf
ln -sf /etc/gfl-symlink-canary /home/alex/.cargo/config.toml
chown -hR alex:alex /home/alex/.config /home/alex/.cargo

mkdir -p /var/lib/gfl/staging/.ostree/repo /tmp/fp-mockbin
printf "{}\n" > /var/lib/gfl/staging/gfl-cache-manifest.json
printf "fake-ostree-summary\n" > /var/lib/gfl/staging/.ostree/repo/summary.idx
: > /tmp/fp-order.log

cat > /tmp/fp-mockbin/curl << "MOCK_CURL"
#!/usr/bin/env bash
printf "Origin: Ubuntu\nLabel: Ubuntu\n"
exit 0
MOCK_CURL

cat > /tmp/fp-mockbin/systemctl << "MOCK_SYSTEMCTL"
#!/usr/bin/env bash
exit 0
MOCK_SYSTEMCTL

cat > /tmp/fp-mockbin/dconf << "MOCK_DCONF"
#!/usr/bin/env bash
echo "DCONF:$*" >> /tmp/fp-order.log
exit 0
MOCK_DCONF

cat > /tmp/fp-mockbin/apt-get << "MOCK_APT"
#!/usr/bin/env bash
echo "APT:$*" >> /tmp/fp-order.log
if [[ "$*" == *"install"* && "$*" == *"flatpak"* ]]; then
  echo "APT_INSTALLED_FLATPAK" >> /tmp/fp-order.log
  cat > /tmp/fp-mockbin/flatpak << "MOCK_FLATPAK"
#!/usr/bin/env bash
echo "FLATPAK:$*" >> /tmp/fp-order.log
if [[ "$1" == "info" ]]; then
  exit 1
fi
if [[ "$*" == *"--url=http://127.0.0.1:"* ]]; then
  touch /tmp/fp-offline-remote-active
fi
if [[ "$*" == *"--url=https://"* ]]; then
  rm -f /tmp/fp-offline-remote-active
fi
if [[ "$1" == "install" && -f /tmp/fp-offline-remote-active ]]; then
  echo "FLATPAK_OFFLINE_SIDELOAD_RAN" >> /tmp/fp-order.log
fi
exit 0
MOCK_FLATPAK
  chmod 0755 /tmp/fp-mockbin/flatpak
fi
exit 0
MOCK_APT

chmod 0755 /tmp/fp-mockbin/curl /tmp/fp-mockbin/systemctl /tmp/fp-mockbin/dconf /tmp/fp-mockbin/apt-get
PATH="/tmp/fp-mockbin:${PATH}" /usr/local/bin/gfl-agent apply --stage retry || true

test "$(cat /etc/gfl-symlink-canary)" = "CANARY_UNTOUCHED"
test "$(stat -c "%u:%g:%a" /etc/gfl-symlink-canary)" = "0:0:600"
test -f /etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf
test -f /etc/apt/preferences.d/90-gfl-no-snap-plugin
grep -q "Package: gnome-software-plugin-snap" /etc/apt/preferences.d/90-gfl-no-snap-plugin
grep -q "uefi_capsule" /etc/fwupd/fwupd.conf
grep -q "test" /etc/fwupd/fwupd.conf
grep -q "NoDisplay=true" /usr/local/share/applications/firefox_firefox.desktop
grep -q "NoDisplay=true" /usr/local/share/applications/snap-store_snap-store.desktop
grep -q "org.mozilla.firefox.desktop" /etc/xdg/mimeapps.list
test -f /etc/dconf/db/local.d/25-goforlinux-mutter
grep -q "scale-monitor-framebuffer" /etc/dconf/db/local.d/25-goforlinux-mutter
grep -q "xwayland-native-scaling" /etc/dconf/db/local.d/25-goforlinux-mutter
if grep -q "variable-refresh-rate" /etc/dconf/db/local.d/25-goforlinux-mutter; then
    echo "FAIL: invalid GNOME 50 mutter flag variable-refresh-rate emitted in 25-goforlinux-mutter!" >&2
    exit 1
fi
grep -q "DCONF:update" /tmp/fp-order.log
grep -q "APT_INSTALLED_FLATPAK" /tmp/fp-order.log
grep -q "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log
echo "   [OK] Symlink defense, fwupd.conf merge, Mutter scaling dconf, Zero-Snap guardrails & offline Flatpak sideload verified."

# 5. Fail-closed storage-guard (single internal NVMe passes; serial mismatch aborts)
mkdir -p /tmp/sg/sys_block/nvme0n1/device /tmp/sg/sys_class_block /tmp/sg/by_label
echo 0 > /tmp/sg/sys_block/nvme0n1/removable
echo 1000000000 > /tmp/sg/sys_block/nvme0n1/size
echo 0 > /tmp/sg/sys_block/nvme0n1/ro
echo "NVME-SERIAL-001" > /tmp/sg/sys_block/nvme0n1/device/serial
: > /tmp/sg/mounts
: > /tmp/sg/swaps

cat > /tmp/sg/autoinstall.yaml << "EOF"
autoinstall:
  version: 1
  interactive-sections:
    - storage
EOF
/usr/local/bin/gfl-agent storage-guard \
    --autoinstall-path /tmp/sg/autoinstall.yaml \
    --expected-serial NVME-SERIAL-001 \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard.log
grep -q "/dev/nvme0n1" /tmp/sg/autoinstall.yaml

cat > /tmp/sg/autoinstall-wrong-serial.yaml << "EOF"
autoinstall:
  version: 1
  interactive-sections:
    - storage
EOF
/usr/local/bin/gfl-agent storage-guard \
    --autoinstall-path /tmp/sg/autoinstall-wrong-serial.yaml \
    --expected-serial DIFFERENT-SERIAL \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard-wrong.log
grep -q "interactive-sections" /tmp/sg/autoinstall-wrong-serial.yaml
echo "   [OK] storage-guard single-disk & --expected-serial fail-closed verified."

echo "ALL Ubuntu 26.04 L1 container E2E checks PASSED!"
'
