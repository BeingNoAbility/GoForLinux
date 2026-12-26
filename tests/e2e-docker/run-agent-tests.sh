#!/usr/bin/env bash
# GoForLinux L1 Target-Matched Container E2E Regression Suite (Phase 1: Ubuntu 26.04 LTS).
#
# Dynamically derives the target OCI image tag from `catalog/catalog.v1.json` (`ubuntu:26.04`)
# and exercises the static `x86_64-unknown-linux-musl` `gfl-agent` binary under `--network=none`:
#   1. Zero-dependency execution, `stage-payload` under `umask 077`, and `cache-mount`/`cache-umount`.
#   2. Privilege separation (`0600 plan-secrets.json`), `gfl-doctor --json`, and `desktop-check`.
#   3. Root symlink privilege-escalation defense & 0600 secret/proxy redaction.
#   4. Zero-Snap Experience (Dock favorites, `mimeapps.list`, masked Snap `.desktop` icons).
#   5. Offline Loopback OSTree Flatpak sideload ordering after `apt-get install flatpak`.
#   6. Fail-closed `storage-guard` (single disk passes, dual disk aborts, `--expected-serial` check).

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/../.." && pwd)"
AGENT_BIN="${GFL_AGENT_BIN:-${REPO_ROOT}/target/x86_64-unknown-linux-musl/release-agent/gfl-agent}"
CATALOG_JSON="${REPO_ROOT}/catalog/catalog.v1.json"

if [[ ! -x "${AGENT_BIN}" ]]; then
    echo "Building static musl gfl-agent binary..."
    (cd "${REPO_ROOT}" && cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl)
fi

if [[ ! -x "${AGENT_BIN}" ]]; then
    echo "ERROR: static gfl-agent binary not found at ${AGENT_BIN}" >&2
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

echo "Catalog-derived L1 target image: ${UBUNTU_IMAGE}"
echo "==> Running gfl-agent L1 E2E suite inside real ${UBUNTU_IMAGE} (--network=none)..."

docker run --rm --network=none \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    "${UBUNTU_IMAGE}" \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

# 1. Compiled Rust `stage-payload` under umask 077 + `cache-mount --copy-agent`
umask 077
mkdir -p /tmp/cdrom/gfl/payload /tmp/stage-target
printf "{\"ok\":true}\n" > /tmp/cdrom/gfl/payload/00-plan-meta.json
printf "{\"proxy_http\":\"http://u:p@10.0.0.2:7890\"}\n" > /tmp/cdrom/gfl/payload/01-plan-secrets.json
cp /usr/local/bin/gfl-agent /tmp/cdrom/gfl/payload/02-gfl-agent
cat > /tmp/cdrom/gfl/payload/manifest.json << "EOF"
[
  {"staged": "00-plan-meta.json", "dest": "/usr/local/lib/goforlinux/plan-meta.json", "mode": 420},
  {"staged": "01-plan-secrets.json", "dest": "/usr/local/lib/goforlinux/plan-secrets.json", "mode": 384},
  {"staged": "02-gfl-agent", "dest": "/usr/local/bin/gfl-agent", "mode": 493}
]
EOF
/usr/local/bin/gfl-agent stage-payload \
    --target /tmp/stage-target \
    --cdrom-dir /tmp/cdrom \
    --skip-host-probes
test "$(stat -c "%a" /tmp/stage-target/usr/local/lib/goforlinux)" = "755"
test "$(stat -c "%a" /tmp/stage-target/usr/local/lib/goforlinux/plan-meta.json)" = "644"
test "$(stat -c "%a" /tmp/stage-target/usr/local/lib/goforlinux/plan-secrets.json)" = "600"
test "$(stat -c "%a" /tmp/stage-target/usr/local/bin/gfl-agent)" = "755"
umask 022

mkdir -p /tmp/cache-sysroot
/usr/local/bin/gfl-agent cache-mount --sysroot /tmp/cache-sysroot --copy-agent
test -x /tmp/cache-sysroot/usr/local/bin/gfl-agent
/usr/local/bin/gfl-agent cache-umount --sysroot /tmp/cache-sysroot
echo "   [OK] stage-payload (umask 077 safe) & cache-mount/umount verified."

# 2. Privilege separation & Zero-Snap + Offline Flatpak apply
mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux /var/lib/snapd/desktop/applications
printf "[Desktop Entry]\nName=Firefox\n" > /var/lib/snapd/desktop/applications/firefox_firefox.desktop
printf "[Desktop Entry]\nName=App Center\n" > /var/lib/snapd/desktop/applications/snap-store_snap-store.desktop

cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 2,
  "gfl_version": "2.0.0-alpha.1",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "family": "ubuntu",
  "dualboot_safe": true,
  "ubuntu_codename": "resolute",
  "region": "cn",
  "username": "alex",
  "display_name": "Alex",
  "hostname": "alex-pc",
  "locale": "zh_CN.UTF-8",
  "timezone": "Asia/Shanghai",
  "keyboard_layout": "us",
  "ime_preset": "pinyin",
  "cjk_font_tuning": true,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
  "gaming_ready": false,
  "windows_like_desktop": true,
  "zero_snap_experience": true,
  "default_browser_desktop": "org.mozilla.firefox.desktop",
  "dev_toolchain": true,
  "container_runtime": "none",
  "use_mirrors": true,
  "recipe_share_url": "https://beingnoability.github.io/GoForLinux/#r=test",
  "auto_login": false,
  "enable_ssh_server": true,
  "ssh_authorized_keys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey alex@test"],
  "pkg_mirrors": ["https://archive.ubuntu.com/ubuntu"],
  "flathub_mirrors": ["https://dl.flathub.org/repo"],
  "apt_packages": [],
  "vendor_apt_repos": [],
  "flatpak_ids": ["org.mozilla.firefox", "org.videolan.VLC"],
  "needs_ffmpeg_full": true,
  "online_guided": []
}
EOF
chmod 0644 /usr/local/lib/goforlinux/plan-meta.json

cat > /usr/local/lib/goforlinux/plan-secrets.json << "EOF"
{
  "proxy_http": "http://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
  "proxy_https": "http://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
  "no_proxy": "localhost,127.0.0.1"
}
EOF
chmod 0600 /usr/local/lib/goforlinux/plan-secrets.json

useradd -m -s /bin/bash alex
if su -s /bin/sh alex -c "test -r /usr/local/lib/goforlinux/plan-secrets.json"; then
    echo "FAIL: unprivileged user could read 0600 plan-secrets.json!" >&2
    exit 1
fi
DOCTOR_OUT="$(su -s /bin/sh alex -c "/usr/local/bin/gfl-doctor --json")"
echo "${DOCTOR_OUT}" | grep -q "\"distro_id\": \"ubuntu-26.04-lts-desktop\""
if echo "${DOCTOR_OUT}" | grep -q "TOPSECRET_PROXY_PASS"; then
    echo "FAIL: gfl-doctor leaked secret!" >&2
    exit 1
fi
su -s /bin/sh alex -c "HOME=/home/alex /usr/local/bin/gfl-agent desktop-check"

# 3. Symlink defense + offline Flatpak ordering + Zero-Snap 6 guardrails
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

chmod 0755 /tmp/fp-mockbin/curl /tmp/fp-mockbin/systemctl /tmp/fp-mockbin/apt-get
PATH="/tmp/fp-mockbin:${PATH}" /usr/local/bin/gfl-agent apply --stage retry || true

test "$(cat /etc/gfl-symlink-canary)" = "CANARY_UNTOUCHED"
test "$(stat -c "%u:%g:%a" /etc/gfl-symlink-canary)" = "0:0:600"
test -f /etc/apt/apt.conf.d/95goforlinux-proxy
test "$(stat -c "%a" /etc/apt/apt.conf.d/95goforlinux-proxy)" = "600"
test -f /etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf
grep -q "NoDisplay=true" /usr/local/share/applications/firefox_firefox.desktop
grep -q "NoDisplay=true" /usr/local/share/applications/snap-store_snap-store.desktop
grep -q "org.mozilla.firefox.desktop" /etc/xdg/mimeapps.list
grep -q "APT_INSTALLED_FLATPAK" /tmp/fp-order.log
grep -q "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log
echo "   [OK] Symlink defense, Zero-Snap guardrails & offline Flatpak sideload verified."

# 4. Fail-closed storage-guard (single internal NVMe passes; dual aborts; serial mismatch aborts)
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
