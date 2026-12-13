#!/usr/bin/env bash
# End-to-end Docker verification of the static x86_64-unknown-linux-musl `gfl-agent` binary
# inside real Ubuntu 24.04 and Fedora 41 containers.
#
# Verifies:
#   1. Static musl binary runs with zero shared-library dependencies on both Ubuntu & Fedora.
#   2. Strict privilege separation: `0600 plan-secrets.json` is unreadable by unprivileged users,
#      yet `gfl-doctor --json` (multicall) and `gfl-agent desktop-check` succeed cleanly.
#   3. Fail-closed `storage-guard` (single internal NVMe passes; dual internal disks fail safe).
#   4. `togo-init --action grow-and-seed` seeds system files and wipes `GFLSEED` secret payloads.
#   5. Bundled RPM Fusion GPG keys import cleanly into real Fedora 41 via `rpmkeys --import`.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/../.." && pwd)"
AGENT_BIN="${GFL_AGENT_BIN:-${REPO_ROOT}/target/x86_64-unknown-linux-musl/release-agent/gfl-agent}"
RPMFUSION_KEY_DIR="${REPO_ROOT}/crates/gfl-adapter/assets/rpmfusion-gpg"

if [[ ! -x "${AGENT_BIN}" ]]; then
    echo "Building static musl gfl-agent binary..."
    (cd "${REPO_ROOT}" && cargo build -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl)
fi

if [[ ! -x "${AGENT_BIN}" ]]; then
    echo "ERROR: static gfl-agent binary not found at ${AGENT_BIN}" >&2
    exit 1
fi

if ! command -v docker >/dev/null 2>&1; then
    echo "ERROR: docker is required to run E2E container tests" >&2
    exit 1
fi

echo "==> [1/2] Running gfl-agent E2E suite inside real ubuntu:24.04 container..."
docker run --rm \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    ubuntu:24.04 \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.4.0",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "family": "ubuntu",
  "is_atomic": false,
  "is_togo": false,
  "dualboot_safe": true,
  "ubuntu_codename": "resolute",
  "fedora_version": "",
  "region": "global",
  "username": "alex",
  "display_name": "Alex Morgan",
  "hostname": "alex-pc",
  "locale": "en_US.UTF-8",
  "timezone": "UTC",
  "keyboard_layout": "us",
  "ime_preset": "none",
  "cjk_font_tuning": false,
  "multimedia_codecs": true,
  "auto_gpu_driver": true,
  "gaming_ready": false,
  "windows_like_desktop": true,
  "dev_toolchain": false,
  "container_runtime": "none",
  "recipe_share_url": "https://beingnoability.github.io/GoForLinux/#r=test",
  "auto_login": false,
  "enable_ssh_server": false,
  "dnf_override": false,
  "pkg_mirrors": [],
  "rpmfusion_mirrors": [],
  "flathub_mirrors": [],
  "apt_packages": [],
  "dnf_packages": [],
  "needs_rpmfusion": false,
  "direct_packages": [],
  "flatpak_ids": []
}
EOF
chmod 0644 /usr/local/lib/goforlinux/plan-meta.json

cat > /usr/local/lib/goforlinux/plan-secrets.json << "EOF"
{
  "proxy_http": "http://alice:TOPSECRET_PROXY_PASS@127.0.0.1:7890",
  "proxy_https": "http://alice:TOPSECRET_PROXY_PASS@127.0.0.1:7890",
  "no_proxy": "localhost,127.0.0.1"
}
EOF
chmod 0600 /usr/local/lib/goforlinux/plan-secrets.json

# 1. Verify privilege separation: unprivileged user CANNOT read plan-secrets.json,
#    yet BusyBox multicall `gfl-doctor --json` and `gfl-agent desktop-check` SUCCEED.
useradd -m -s /bin/bash alex
if su -s /bin/sh alex -c "test -r /usr/local/lib/goforlinux/plan-secrets.json"; then
    echo "FAIL: unprivileged user could read 0600 plan-secrets.json!" >&2
    exit 1
fi
DOCTOR_OUT="$(su -s /bin/sh alex -c "/usr/local/bin/gfl-doctor --json")"
echo "${DOCTOR_OUT}" | grep -q "\"distro_id\": \"ubuntu-26.04-lts-desktop\""
if echo "${DOCTOR_OUT}" | grep -q "TOPSECRET_PROXY_PASS"; then
    echo "FAIL: gfl-doctor leaked secret from plan-secrets.json!" >&2
    exit 1
fi
su -s /bin/sh alex -c "HOME=/home/alex /usr/local/bin/gfl-agent desktop-check"

# 2. Verify fail-closed storage-guard (single internal NVMe passes; dual internal disks abort).
mkdir -p /tmp/sg/sys_block/nvme0n1/device /tmp/sg/sys_class_block /tmp/sg/by_label
echo 0 > /tmp/sg/sys_block/nvme0n1/removable
echo 1000000000 > /tmp/sg/sys_block/nvme0n1/size
echo 0 > /tmp/sg/sys_block/nvme0n1/ro
: > /tmp/sg/mounts
: > /tmp/sg/swaps
cat > /tmp/sg/autoinstall.yaml << "EOF"
autoinstall:
  version: 1
  storage:
    layout:
      name: lvm
      match:
        size: largest
EOF
/usr/local/bin/gfl-agent storage-guard \
    --mode ubuntu-autoinstall \
    --autoinstall-path /tmp/sg/autoinstall.yaml \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard.log
grep -q "/dev/nvme0n1" /tmp/sg/autoinstall.yaml

# Add a second internal disk -> storage-guard must refuse unattended wipe and switch to interactive!
mkdir -p /tmp/sg/sys_block/nvme1n1/device
echo 0 > /tmp/sg/sys_block/nvme1n1/removable
echo 1000000000 > /tmp/sg/sys_block/nvme1n1/size
echo 0 > /tmp/sg/sys_block/nvme1n1/ro
cat > /tmp/sg/autoinstall2.yaml << "EOF"
autoinstall:
  version: 1
  storage:
    layout:
      name: lvm
      match:
        size: largest
EOF
/usr/local/bin/gfl-agent storage-guard \
    --mode ubuntu-autoinstall \
    --autoinstall-path /tmp/sg/autoinstall2.yaml \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard2.log
grep -q "interactive-sections" /tmp/sg/autoinstall2.yaml

# 3. Verify Linux To Go grow-and-seed copies plan/binary, writes wear tuning, seeds shadow, strips ephemeral password, and wipes GFLSEED secrets.
mkdir -p /tmp/togo-seed/gfl/togo /tmp/togo-root/etc/systemd
cp /usr/local/bin/gfl-agent /tmp/togo-seed/gfl/togo/gfl-agent
cp /usr/local/lib/goforlinux/plan-meta.json /tmp/togo-seed/gfl/togo/plan-meta.json
cat > /tmp/togo-seed/gfl/togo/plan-secrets.json << "EOF"
{
  "proxy_http": "http://alice:TOPSECRET_PROXY_PASS@127.0.0.1:7890",
  "no_proxy": "localhost,127.0.0.1",
  "password_sha512": "$6$rounds=5000$testsalt$hashvalue"
}
EOF
printf "[connection]\nid=gfl-wifi\n" > /tmp/togo-seed/gfl/togo/goforlinux-wifi.nmconnection

/usr/local/bin/gfl-agent togo-init \
    --action grow-and-seed \
    --root-prefix /tmp/togo-root \
    --seed-dir /tmp/togo-seed

test -x /tmp/togo-root/usr/local/bin/gfl-agent
test -f /tmp/togo-root/usr/local/lib/goforlinux/plan-meta.json
test -f /tmp/togo-root/etc/systemd/journald.conf.d/90-gfl-togo.conf
test -f /tmp/togo-root/etc/systemd/zram-generator.conf
test -f /tmp/togo-root/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules
grep -q "testsalt\$hashvalue" /tmp/togo-root/etc/shadow
if grep -q "password_sha512" /tmp/togo-root/usr/local/lib/goforlinux/plan-secrets.json; then
    echo "FAIL: ephemeral password_sha512 was not stripped from persistent plan-secrets.json!" >&2
    exit 1
fi
test ! -e /tmp/togo-seed/gfl/togo/plan-secrets.json
test ! -e /tmp/togo-seed/gfl/togo/goforlinux-wifi.nmconnection
echo "Ubuntu 24.04 container E2E checks PASSED!"
'

echo "==> [2/2] Running gfl-agent & RPM Fusion GPG E2E suite inside real fedora:41 container..."
docker run --rm \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    -v "${RPMFUSION_KEY_DIR}:/mnt/rpmfusion-gpg:ro" \
    fedora:41 \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.4.0",
  "distro_id": "fedora-kde-45",
  "family": "fedora",
  "is_atomic": false,
  "is_togo": false,
  "dualboot_safe": true,
  "fedora_version": "45",
  "region": "global",
  "username": "alex",
  "display_name": "Alex Morgan",
  "hostname": "alex-fedora",
  "locale": "en_US.UTF-8",
  "timezone": "UTC",
  "keyboard_layout": "us",
  "ime_preset": "none",
  "cjk_font_tuning": false,
  "multimedia_codecs": true,
  "auto_gpu_driver": true,
  "gaming_ready": true,
  "windows_like_desktop": true,
  "dev_toolchain": false,
  "container_runtime": "none",
  "recipe_share_url": "https://beingnoability.github.io/GoForLinux/#r=test",
  "auto_login": false,
  "enable_ssh_server": false,
  "dnf_override": false,
  "pkg_mirrors": [],
  "rpmfusion_mirrors": [],
  "flathub_mirrors": [],
  "apt_packages": [],
  "dnf_packages": ["steam"],
  "needs_rpmfusion": true,
  "direct_packages": [],
  "flatpak_ids": []
}
EOF
chmod 0644 /usr/local/lib/goforlinux/plan-meta.json

cat > /usr/local/lib/goforlinux/plan-secrets.json << "EOF"
{
  "proxy_http": "http://bob:FEDORA_SECRET_PASS@127.0.0.1:7890",
  "no_proxy": "localhost"
}
EOF
chmod 0600 /usr/local/lib/goforlinux/plan-secrets.json

# 1. Verify privilege separation & unprivileged doctor/desktop-check on Fedora 41 (UID 65534).
mkdir -p /tmp/alex-home && chown 65534:65534 /tmp/alex-home
if chroot --userspec=65534:65534 / test -r /usr/local/lib/goforlinux/plan-secrets.json; then
    echo "FAIL: unprivileged user could read 0600 plan-secrets.json on Fedora!" >&2
    exit 1
fi
DOCTOR_OUT="$(chroot --userspec=65534:65534 / /usr/local/bin/gfl-doctor --json)"
echo "${DOCTOR_OUT}" | grep -q "\"distro_id\": \"fedora-kde-45\""
if echo "${DOCTOR_OUT}" | grep -q "FEDORA_SECRET_PASS"; then
    echo "FAIL: gfl-doctor leaked secret on Fedora!" >&2
    exit 1
fi
chroot --userspec=65534:65534 / env HOME=/tmp/alex-home /usr/local/bin/gfl-agent desktop-check

# 2. Verify Kickstart storage-guard on single internal NVMe vs dual internal disks.
mkdir -p /tmp/sg/sys_block/nvme0n1/device /tmp/sg/sys_class_block /tmp/sg/by_label
echo 0 > /tmp/sg/sys_block/nvme0n1/removable
echo 1000000000 > /tmp/sg/sys_block/nvme0n1/size
echo 0 > /tmp/sg/sys_block/nvme0n1/ro
: > /tmp/sg/mounts
: > /tmp/sg/swaps
/usr/local/bin/gfl-agent storage-guard \
    --mode fedora-kickstart \
    --out-ks /tmp/sg/single.ks \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard.log
grep -q "ignoredisk --only-use=nvme0n1" /tmp/sg/single.ks

mkdir -p /tmp/sg/sys_block/sda/device
echo 0 > /tmp/sg/sys_block/sda/removable
echo 1000000000 > /tmp/sg/sys_block/sda/size
echo 0 > /tmp/sg/sys_block/sda/ro
/usr/local/bin/gfl-agent storage-guard \
    --mode fedora-kickstart \
    --out-ks /tmp/sg/multi.ks \
    --sys-block /tmp/sg/sys_block \
    --sys-class-block /tmp/sg/sys_class_block \
    --proc-mounts /tmp/sg/mounts \
    --proc-swaps /tmp/sg/swaps \
    --by-label /tmp/sg/by_label \
    --log-file /tmp/sg/guard2.log
if grep -q "clearpart" /tmp/sg/multi.ks; then
    echo "FAIL: Kickstart storage-guard emitted clearpart when 2 internal disks exist!" >&2
    exit 1
fi

# 3. Verify bundled RPM Fusion GPG keys import cleanly into real Fedora RPM keyring!
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-free-fedora-2020
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020
PUBKEY_COUNT="$(rpm -q gpg-pubkey | wc -l)"
echo "Imported RPM GPG pubkeys on Fedora 41: ${PUBKEY_COUNT}"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion free"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion nonfree"
echo "Fedora 41 container E2E checks PASSED!"
'

echo "ALL Docker Ubuntu 24.04 + Fedora 41 gfl-agent E2E tests PASSED!"
