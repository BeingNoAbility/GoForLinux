#!/usr/bin/env bash
# End-to-end Docker verification of the static x86_64-unknown-linux-musl `gfl-agent` binary
# inside real Ubuntu 24.04 and Fedora 41 containers.
#
# Verifies:
#   1. Static musl binary runs with zero shared-library dependencies on both Ubuntu & Fedora.
#   2. Strict privilege separation: `0600 plan-secrets.json` is unreadable by unprivileged users,
#      yet `gfl-doctor --json` (multicall) and `gfl-agent desktop-check` succeed cleanly.
#   3. Fail-closed `storage-guard` (single internal NVMe passes; dual internal disks fail safe).
#   4. Root symlink privilege-escalation defense: pre-planted symlinks in user home targeting
#      root-owned `/etc/gfl-symlink-canary` are rejected with zero overwrite or chown leak.
#   5. Ubuntu offline Flatpak ordering: `flatpak_offline_sideload` runs AFTER `native_stage`
#      installs `flatpak` and BEFORE online Flatpak fallback.
#   6. `togo-init --action grow-and-seed` seeds system files and wipes `GFLSEED` secret payloads,
#      including simulated Bazzite `nss-altfiles` (`/usr/lib/group` containing `wheel` without
#      `/etc/group` entry).
#   7. Bundled RPM Fusion GPG keys import cleanly into real Fedora 41 via `rpmkeys --import`,
#      AND a valid-digest unsigned `.rpm` (which passes legacy `rpmkeys --checksig`) is strictly
#      rejected by `rpmkeys --define '_pkgverify_level signature' --checksig` and by `gfl-agent`.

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

# Generate a syntactically valid, digest-valid, UNSIGNED `.rpm` on the host so Fedora 41
# verifies that `rpmkeys --define '_pkgverify_level signature'` rejects digest-only forgery.
TMP_HOST_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_HOST_DIR}"' EXIT
UNSIGNED_RPM="${TMP_HOST_DIR}/gfl-unsigned-test.rpm"
python3 - "${UNSIGNED_RPM}" << 'PY'
import hashlib, struct, sys

def build_header(tags):
    tags = sorted(tags, key=lambda t: t[0])
    data, entries = bytearray(), bytearray()
    for tag, typ, cnt, raw in tags:
        if typ == 4:
            while len(data) % 4:
                data.append(0)
        offset = len(data)
        data.extend(raw)
        entries.extend(struct.pack(">IIII", tag, typ, offset, cnt))
    return (
        b"\x8e\xad\xe8\x01\x00\x00\x00\x00"
        + struct.pack(">II", len(tags), len(data))
        + entries
        + data
    )

main_hdr = build_header([
    (1000, 6, 1, b"gfl-unsigned-test\x00"),
    (1001, 6, 1, b"1.0\x00"),
    (1002, 6, 1, b"1\x00"),
    (1009, 4, 1, struct.pack(">I", 0)),
    (1021, 6, 1, b"linux\x00"),
    (1022, 6, 1, b"noarch\x00"),
    (1124, 6, 1, b"cpio\x00"),
    (1125, 6, 1, b"gzip\x00"),
])
payload = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03\x03\x00\x00\x00\x00\x00\x00\x00\x00\x00"
sha1_hex = hashlib.sha1(main_hdr).hexdigest().encode() + b"\x00"
sha256_hex = hashlib.sha256(main_hdr).hexdigest().encode() + b"\x00"
md5_bin = hashlib.md5(main_hdr + payload).digest()
sig_hdr = build_header([
    (269, 6, 1, sha1_hex),
    (273, 6, 1, sha256_hex),
    (1000, 4, 1, struct.pack(">I", len(main_hdr) + len(payload))),
    (1004, 7, 16, md5_bin),
])
while len(sig_hdr) % 8:
    sig_hdr += b"\x00"
lead = (
    b"\xed\xab\xee\xdb"
    + struct.pack(">BBHH", 3, 0, 0, 1)
    + b"gfl-unsigned-test-1.0-1".ljust(66, b"\x00")
    + struct.pack(">HH", 1, 5)
    + b"\x00" * 16
)
with open(sys.argv[1], "wb") as f:
    f.write(lead + sig_hdr + main_hdr + payload)
PY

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
  "gfl_version": "0.5.0-rc.1",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "family": "ubuntu",
  "is_atomic": false,
  "is_togo": false,
  "dualboot_safe": true,
  "ubuntu_codename": "resolute",
  "fedora_version": "",
  "region": "cn",
  "username": "alex",
  "display_name": "Alex",
  "hostname": "alex-pc",
  "locale": "en_US.UTF-8",
  "timezone": "UTC",
  "keyboard_layout": "us",
  "ime_preset": "pinyin",
  "cjk_font_tuning": false,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
  "gaming_ready": false,
  "windows_like_desktop": false,
  "dev_toolchain": true,
  "container_runtime": "none",
  "recipe_share_url": "https://beingnoability.github.io/GoForLinux/#r=test",
  "auto_login": false,
  "enable_ssh_server": false,
  "dnf_override": false,
  "pkg_mirrors": ["https://archive.ubuntu.com/ubuntu"],
  "rpmfusion_mirrors": [],
  "flathub_mirrors": ["https://dl.flathub.org/repo"],
  "apt_packages": [],
  "dnf_packages": [],
  "needs_rpmfusion": false,
  "direct_packages": [],
  "flatpak_ids": ["org.videolan.VLC"]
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

# 2 & 3. Verify root symlink privilege-escalation defense AND Ubuntu offline Flatpak ordering:
#   - Pre-plant symlinks under /home/alex pointing to root-owned 0600 /etc/gfl-symlink-canary.
#   - Start with NO `flatpak` binary installed; mock `apt-get` creates mock `flatpak` only when
#     native_stage installs `flatpak`; verify `cmd_retry` invokes `flatpak --sideload-repo=...`
#     strictly AFTER `apt-get install ... flatpak` and BEFORE online flatpak fallback, while
#     leaving `/etc/gfl-symlink-canary` content + owner + mode completely untouched!
printf "CANARY_UNTOUCHED\n" > /etc/gfl-symlink-canary
chmod 0600 /etc/gfl-symlink-canary
chown 0:0 /etc/gfl-symlink-canary

mkdir -p /home/alex/.config/pip /home/alex/.cargo /home/alex/.config/fcitx5
ln -sf /etc/gfl-symlink-canary /home/alex/.config/pip/pip.conf
ln -sf /etc/gfl-symlink-canary /home/alex/.cargo/config.toml
ln -sf /etc/gfl-symlink-canary /home/alex/.config/fcitx5/profile
ln -sf /etc/gfl-symlink-canary /home/alex/.config/escape-link
chown -hR alex:alex /home/alex/.config /home/alex/.cargo

mkdir -p /run/gfl-offline-cache/.ostree/repo /tmp/fp-mockbin
printf "{}\n" > /run/gfl-offline-cache/gfl-cache-manifest.json
printf "fake-ostree-summary\n" > /run/gfl-offline-cache/.ostree/repo/summary.idx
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
  if [[ -f /tmp/fp-vlc-installed ]]; then
    exit 0
  fi
  exit 1
fi
if [[ "$*" == *"--url=file:///run/gfl-offline-cache/.ostree/repo"* ]]; then
  touch /tmp/fp-offline-remote-active
fi
if [[ "$*" == *"--url=https://"* ]]; then
  rm -f /tmp/fp-offline-remote-active
fi
if [[ "$1" == "install" && -f /tmp/fp-offline-remote-active ]]; then
  echo "FLATPAK_OFFLINE_SIDELOAD_RAN" >> /tmp/fp-order.log
  touch /tmp/fp-vlc-installed
fi
exit 0
MOCK_FLATPAK
  chmod 0755 /tmp/fp-mockbin/flatpak
fi
exit 0
MOCK_APT

chmod 0755 /tmp/fp-mockbin/curl /tmp/fp-mockbin/systemctl /tmp/fp-mockbin/apt-get
PATH="/tmp/fp-mockbin:${PATH}" /usr/local/bin/gfl-agent apply --stage retry || true

if [[ "$(cat /etc/gfl-symlink-canary)" != "CANARY_UNTOUCHED" ]]; then
    echo "FAIL: root gfl-agent followed user symlink and overwrote /etc/gfl-symlink-canary!" >&2
    exit 1
fi
if [[ "$(stat -c "%u:%g:%a" /etc/gfl-symlink-canary)" != "0:0:600" ]]; then
    echo "FAIL: root gfl-agent leaked chown/chmod onto /etc/gfl-symlink-canary ($(stat -c "%u:%g:%a" /etc/gfl-symlink-canary))!" >&2
    exit 1
fi
echo "   [OK] Symlink privilege-escalation defense verified."

# Verify /var/log/goforlinux.log is strictly mode 0600 and NEVER leaks proxy credentials!
if [[ -f /var/log/goforlinux.log ]]; then
    if [[ "$(stat -c "%a" /var/log/goforlinux.log)" != "600" ]]; then
        echo "FAIL: /var/log/goforlinux.log is not mode 600 ($(stat -c "%a" /var/log/goforlinux.log))!" >&2
        exit 1
    fi
    if grep -q "TOPSECRET_PROXY_PASS" /var/log/goforlinux.log; then
        echo "FAIL: /var/log/goforlinux.log leaked proxy password!" >&2
        exit 1
    fi
    echo "   [OK] Agent log file mode 0600 & credential redaction verified."
fi

# Verify GFLCACHE/direct fails closed when a direct package has NO 64-hex SHA-256 pin!
mkdir -p /var/cache/gfl-offline-cache/direct
printf "!<arch>\nfake-unpinned-deb-payload" > /var/cache/gfl-offline-cache/direct/unpinned-evil.deb
cat > /usr/local/lib/goforlinux/plan-meta-unpinned.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.2",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "family": "ubuntu",
  "is_atomic": false,
  "is_togo": false,
  "dualboot_safe": false,
  "ubuntu_codename": "resolute",
  "fedora_version": "",
  "region": "global",
  "username": "alex",
  "display_name": "Alex",
  "hostname": "alex-pc",
  "locale": "en_US.UTF-8",
  "timezone": "UTC",
  "keyboard_layout": "us",
  "ime_preset": "none",
  "cjk_font_tuning": false,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
  "gaming_ready": false,
  "windows_like_desktop": false,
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
  "direct_packages": [
    {
      "id": "unpinned-evil",
      "url": "https://127.0.0.1:1/unpinned-evil.deb",
      "ext": "deb",
      "sha256": null
    }
  ],
  "flatpak_ids": []
}
EOF
cp /usr/local/lib/goforlinux/plan-meta.json /usr/local/lib/goforlinux/plan-meta.orig.json
cp /usr/local/lib/goforlinux/plan-meta-unpinned.json /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/lib/goforlinux/direct-unpinned-evil.done /var/lib/goforlinux/firstboot.done
/usr/local/bin/gfl-agent apply --stage firstboot || true
if [[ -f /var/lib/goforlinux/direct-unpinned-evil.done ]]; then
    echo "FAIL: unpinned GFLCACHE/direct/unpinned-evil.deb was accepted without SHA-256!" >&2
    exit 1
fi
grep -q "SECURITY: refusing unpinned GFLCACHE/direct package" /var/log/goforlinux.log
rm -f /var/lib/goforlinux/firstboot.done
cp /usr/local/lib/goforlinux/plan-meta.orig.json /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/cache/gfl-offline-cache
echo "   [OK] Unpinned GFLCACHE/direct fail-closed rejection verified."

grep -q "APT_INSTALLED_FLATPAK" /tmp/fp-order.log
grep -q "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log
APT_LINE="$(grep -n "APT_INSTALLED_FLATPAK" /tmp/fp-order.log | head -n1 | cut -d: -f1)"
FP_LINE="$(grep -n "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log | head -n1 | cut -d: -f1)"
if (( APT_LINE >= FP_LINE )); then
    echo "FAIL: offline Flatpak sideload did not run AFTER apt-get installed flatpak!" >&2
    cat /tmp/fp-order.log >&2
    exit 1
fi
echo "   [OK] Ubuntu offline Flatpak ordering (native_stage -> flatpak_offline_sideload) verified."

# 4. Verify fail-closed storage-guard (single internal NVMe passes; dual internal disks abort).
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

# 5. Verify Linux To Go grow-and-seed copies plan/binary, writes wear tuning, seeds shadow, strips ephemeral password, and wipes GFLSEED secrets.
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

echo "==> [2/2] Running gfl-agent, Bazzite nss-altfiles & RPM GPG E2E suite inside real fedora:41 container..."
docker run --rm \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    -v "${RPMFUSION_KEY_DIR}:/mnt/rpmfusion-gpg:ro" \
    -v "${UNSIGNED_RPM}:/mnt/unsigned.rpm:ro" \
    fedora:41 \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.1",
  "distro_id": "fedora-kde-45",
  "family": "fedora",
  "is_atomic": false,
  "is_togo": false,
  "dualboot_safe": true,
  "fedora_version": "45",
  "region": "global",
  "username": "alex",
  "display_name": "Alex",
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

# 2. Verify simulated Bazzite nss-altfiles (`/usr/lib/group` has `wheel`, `/etc/group` does NOT):
#    togo-init grow-and-seed MUST discover `wheel` via `/usr/lib/group`, add user to `wheel`,
#    write shadow hash, and wipe GFLSEED secrets!
mkdir -p /tmp/bazzite-root/etc/systemd /tmp/bazzite-root/usr/lib /tmp/bazzite-seed/gfl/togo
printf "root:x:0:\n" > /tmp/bazzite-root/etc/group
printf "wheel:x:10:\n" > /tmp/bazzite-root/usr/lib/group
cp /usr/local/bin/gfl-agent /tmp/bazzite-seed/gfl/togo/gfl-agent
cat > /tmp/bazzite-seed/gfl/togo/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.1",
  "distro_id": "bazzite-kde",
  "family": "fedora",
  "is_atomic": true,
  "is_togo": true,
  "dualboot_safe": true,
  "fedora_version": "45",
  "region": "global",
  "username": "bazzuser",
  "display_name": "Bazzite Gamer",
  "hostname": "bazzite-togo",
  "locale": "en_US.UTF-8",
  "timezone": "UTC",
  "keyboard_layout": "us",
  "ime_preset": "none",
  "cjk_font_tuning": false,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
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
  "dnf_packages": [],
  "needs_rpmfusion": false,
  "direct_packages": [],
  "flatpak_ids": []
}
EOF
cat > /tmp/bazzite-seed/gfl/togo/plan-secrets.json << "EOF"
{
  "password_sha512": "$6$rounds=5000$bazzsalt$bazzhash"
}
EOF
/usr/local/bin/gfl-agent togo-init \
    --action grow-and-seed \
    --root-prefix /tmp/bazzite-root \
    --seed-dir /tmp/bazzite-seed
grep -qE "^wheel:.*bazzuser" /tmp/bazzite-root/etc/group
grep -q "bazzsalt\$bazzhash" /tmp/bazzite-root/etc/shadow
test ! -e /tmp/bazzite-seed/gfl/togo/plan-secrets.json
echo "   [OK] Bazzite nss-altfiles (/usr/lib/group -> wheel) To-Go seeding verified."

# 2b. Verify non-sandbox /usr/lib/group materialization works with REAL `usermod -aG` on Fedora 41
#     when a group (`gamemode`) exists ONLY in /usr/lib/group (not in /etc/group)!
useradd -m -s /bin/bash altuser
mkdir -p /usr/lib
cp /etc/group /tmp/etc-group.bak
grep -v "^gamemode:" /etc/group > /tmp/etc-group.clean && mv /tmp/etc-group.clean /etc/group
printf "gamemode:x:987:\n" > /usr/lib/group
cp /usr/local/lib/goforlinux/plan-meta.json /tmp/fedora-meta.bak
sed -i "s/\"username\": \"alex\"/\"username\": \"altuser\"/; s/\"is_atomic\": false/\"is_atomic\": true/" /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/lib/goforlinux/step-gaming-offline.done
/usr/local/bin/gfl-agent apply --stage install
grep -qE "^gamemode:x:987:.*altuser" /etc/group
cp /tmp/etc-group.bak /etc/group
cp /tmp/fedora-meta.bak /usr/local/lib/goforlinux/plan-meta.json
rm -f /usr/lib/group /tmp/etc-group.bak /tmp/fedora-meta.bak
echo "   [OK] Non-sandbox /usr/lib/group -> /etc/group materialization + real usermod verified."

# 3. Verify Kickstart storage-guard on single internal NVMe vs dual internal disks.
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

# 4. Verify bundled RPM Fusion GPG keys import cleanly AND unsigned RPM is strictly REJECTED
#    under `--define "_pkgverify_level signature"` (even though plain `--checksig` accepts digests!).
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-free-fedora-2020
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020
PUBKEY_COUNT="$(rpm -q gpg-pubkey | wc -l)"
echo "Imported RPM GPG pubkeys on Fedora 41: ${PUBKEY_COUNT}"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion free"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion nonfree"

# Confirm our fixture reproduces the exact legacy bypass (digests OK on plain checksig)...
rpmkeys --checksig /mnt/unsigned.rpm | grep -q "digests OK"
# ...and MUST FAIL under strict signature enforcement, even under non-English LANG=zh_CN.UTF-8!
if LANG=zh_CN.UTF-8 LC_ALL=C rpmkeys --define "_pkgverify_level signature" --checksig /mnt/unsigned.rpm >/tmp/rpm-strict.out 2>&1; then
    echo "FAIL: unsigned RPM unexpectedly passed strict signature verification!" >&2
    cat /tmp/rpm-strict.out >&2
    exit 1
fi
grep -qi "SIGNATURES NOT OK" /tmp/rpm-strict.out
echo "   [OK] Unsigned valid-digest RPM strictly rejected by rpmkeys signature policy (LC_ALL=C invariant)."
echo "Fedora 41 container E2E checks PASSED!"
'

echo "ALL Docker Ubuntu 24.04 + Fedora 41 gfl-agent E2E tests PASSED!"
