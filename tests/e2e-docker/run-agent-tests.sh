#!/usr/bin/env bash
# GoForLinux L1 Target-Matched Container E2E Regression Suite.
#
# Dynamically derives target container tags from `catalog/catalog.v1.json` (currently
# `ubuntu:26.04` and `fedora:45` — NEVER stale `24.04`/`41`!) and exercises the static
# `x86_64-unknown-linux-musl` `gfl-agent` binary across:
#   1. Zero-dependency execution, privilege separation (`0600 plan-secrets.json`), and proxy redaction.
#   2. New compiled Rust installer subcommands (`stage-payload`, `live-boot`, `ks-pre`, `cache-mount`).
#   3. Root symlink privilege-escalation defense & unpinned `GFLCACHE/direct` fail-closed rejection.
#   4. Offline `--network=none` Ubuntu Flatpak sideload ordering & `togo-init` grow-and-seed.
#   5. Fedora 45 `graphical.target` + `/etc/plasma-setup-done`, `99-default-disable.preset` override,
#      Bazzite `nss-altfiles` (`/usr/lib/group` + real `usermod`), Atomic Flatpak Fcitx5 + Podman-Docker,
#      and RPM 6.0 strict GPG signature enforcement (`LC_ALL=C`).
#   6. Optional `--deep-desktop` mode: real `fedora:45` `kcm-fcitx5` + `ldd -r` ABI symbol audit
#      and `vulkan-loader` `.x86_64`/`.i686` multilib version-sync check.
#   7. Optional `--offline-flatpak` mode: real `gfl prefetch-packages` + `--network=none`
#      `gfl-agent apply --stage install` verifying offline `org.fcitx.Fcitx5` + `ChineseAddons`
#      + `GL.default` sideload and `FlathubRemoteRestoreGuard` HTTPS URL restoration.

set -euo pipefail

DEEP_DESKTOP=0
OFFLINE_FLATPAK=0
for arg in "$@"; do
    case "$arg" in
        --deep-desktop) DEEP_DESKTOP=1 ;;
        --offline-flatpak) OFFLINE_FLATPAK=1 ;;
        -h|--help)
            echo "Usage: $0 [--deep-desktop] [--offline-flatpak]"
            exit 0
            ;;
        *)
            echo "Unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/../.." && pwd)"
AGENT_BIN="${GFL_AGENT_BIN:-${REPO_ROOT}/target/x86_64-unknown-linux-musl/release-agent/gfl-agent}"
RPMFUSION_KEY_DIR="${REPO_ROOT}/crates/gfl-adapter/assets/rpmfusion-gpg"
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

# Derive exact target OCI images from `catalog/catalog.v1.json` (Catalog Single Source of Truth).
UBUNTU_IMAGE="$(python3 -c '
import json, sys
cat = json.load(open(sys.argv[1]))
u = next(d for d in cat["distros"] if d["family"] == "ubuntu")
ver = ".".join(u["version"].split(".")[:2])
print(f"ubuntu:{ver}")
' "${CATALOG_JSON}")"

FEDORA_IMAGE="$(python3 -c '
import json, sys
cat = json.load(open(sys.argv[1]))
f = next(d for d in cat["distros"] if d["adapter"] == "fedora-anaconda-live-v1")
ver = f["version"]
print(f"fedora:{ver}")
' "${CATALOG_JSON}")"

echo "Catalog-derived L1 target images: Ubuntu=${UBUNTU_IMAGE}, Fedora=${FEDORA_IMAGE}"

# Generate a syntactically valid, digest-valid, UNSIGNED `.rpm` on the host so Fedora 45 RPM 6.0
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

echo "==> [1/2] Running gfl-agent L1 E2E suite inside real ${UBUNTU_IMAGE} (--network=none)..."
docker run --rm --network=none \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    "${UBUNTU_IMAGE}" \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

# 0. Test new compiled Rust `stage-payload` + `cache-mount --copy-agent` under umask 077!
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
echo "   [OK] Compiled Rust stage-payload (umask 077 safe) & cache-mount/umount verified."

mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.3",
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
  "enable_ssh_server": true,
  "ssh_authorized_keys": ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey alex@test"],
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
  "proxy_http": "http://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
  "proxy_https": "http://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
  "no_proxy": "localhost,127.0.0.1"
}
EOF
chmod 0600 /usr/local/lib/goforlinux/plan-secrets.json

# 1. Privilege separation: unprivileged user CANNOT read plan-secrets.json,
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
# Minimal container has no gcc/cc/clang -> gfl-doctor MUST report real dev_toolchain probe (false), not echo plan-meta!
if ! command -v gcc >/dev/null 2>&1 && ! command -v cc >/dev/null 2>&1 && ! command -v clang >/dev/null 2>&1; then
    echo "${DOCTOR_OUT}" | grep -q "\"dev_toolchain\": false"
fi
su -s /bin/sh alex -c "HOME=/home/alex /usr/local/bin/gfl-agent desktop-check"

# 2. Root symlink privilege-escalation defense + offline Flatpak ordering + SSH hardening + proxy 0600!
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
if [[ "$*" == *"--url=http://127.0.0.1:"* || "$*" == *"--url=file:///run/gfl-offline-cache/.ostree/repo"* ]]; then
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

test "$(cat /etc/gfl-symlink-canary)" = "CANARY_UNTOUCHED"
test "$(stat -c "%u:%g:%a" /etc/gfl-symlink-canary)" = "0:0:600"
echo "   [OK] Symlink privilege-escalation defense verified."

# Verify 0600 APT proxy config & 0600 redacted log file + SSH drop-in priority
test -f /etc/apt/apt.conf.d/95goforlinux-proxy
test "$(stat -c "%a" /etc/apt/apt.conf.d/95goforlinux-proxy)" = "600"
if [[ -f /var/log/goforlinux.log ]]; then
    test "$(stat -c "%a" /var/log/goforlinux.log)" = "600"
    if grep -q "TOPSECRET_PROXY_PASS" /var/log/goforlinux.log; then
        echo "FAIL: /var/log/goforlinux.log leaked proxy password!" >&2
        exit 1
    fi
fi
test -f /etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf
grep -q "PasswordAuthentication no" /etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf
echo "   [OK] Agent log mode 0600, Basic-Auth proxy isolation & SSH drop-in verified."

# 3. Verify GFLCACHE/direct fails closed when a direct package has NO 64-hex SHA-256 pin!
mkdir -p /var/cache/gfl-offline-cache/direct
printf "!<arch>\nfake-unpinned-deb-payload" > /var/cache/gfl-offline-cache/direct/unpinned-evil.deb
cat > /usr/local/lib/goforlinux/plan-meta-unpinned.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.3",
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
test ! -f /var/lib/goforlinux/direct-unpinned-evil.done
grep -q "SECURITY: refusing unpinned GFLCACHE/direct package" /var/log/goforlinux.log
rm -f /var/lib/goforlinux/firstboot.done
cp /usr/local/lib/goforlinux/plan-meta.orig.json /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/cache/gfl-offline-cache /run/gfl-offline-cache
echo "   [OK] Unpinned GFLCACHE/direct fail-closed rejection verified."

# 3b. Verify Ventoy `/mnt/ventoy/gfl/cache/direct` offline cache discovery & SHA-256-pinned install!
mkdir -p /mnt/ventoy/gfl/cache/direct
printf "!<arch>\nventoy-pinned-deb-payload\n" > /mnt/ventoy/gfl/cache/direct/ventoy-pinned.deb
VENTOY_DEB_SHA="$(sha256sum /mnt/ventoy/gfl/cache/direct/ventoy-pinned.deb | awk "{print \$1}")"
printf "{\"schema_version\":1,\"direct\":[\"ventoy-pinned.deb\"]}\n" > /mnt/ventoy/gfl/cache/gfl-cache-manifest.json
sed "s/\"id\": \"unpinned-evil\"/\"id\": \"ventoy-pinned\"/; s|unpinned-evil.deb|ventoy-pinned.deb|; s/\"sha256\": null/\"sha256\": \"${VENTOY_DEB_SHA}\"/" \
    /usr/local/lib/goforlinux/plan-meta-unpinned.json > /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/lib/goforlinux/direct-ventoy-pinned.done /var/lib/goforlinux/offline-cache-used.done /var/lib/goforlinux/firstboot.done
: > /tmp/ventoy-dpkg.log
cat > /tmp/fp-mockbin/dpkg << "MOCK_VENTOY_DPKG"
#!/usr/bin/env bash
echo "VENTOY_DPKG:$*" >> /tmp/ventoy-dpkg.log
exit 0
MOCK_VENTOY_DPKG
chmod 0755 /tmp/fp-mockbin/dpkg
PATH="/tmp/fp-mockbin:${PATH}" /usr/local/bin/gfl-agent apply --stage retry || true
test -f /var/lib/goforlinux/direct-ventoy-pinned.done
test -f /var/lib/goforlinux/offline-cache-used.done
grep -q "VENTOY_DPKG:-i " /tmp/ventoy-dpkg.log
cp /usr/local/lib/goforlinux/plan-meta.orig.json /usr/local/lib/goforlinux/plan-meta.json
rm -rf /mnt/ventoy /var/lib/goforlinux/firstboot.done /tmp/fp-mockbin/dpkg
echo "   [OK] Ventoy /mnt/ventoy/gfl/cache offline pinned direct-package discovery verified."

grep -q "APT_INSTALLED_FLATPAK" /tmp/fp-order.log
grep -q "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log
APT_LINE="$(grep -n "APT_INSTALLED_FLATPAK" /tmp/fp-order.log | head -n1 | cut -d: -f1)"
FP_LINE="$(grep -n "FLATPAK_OFFLINE_SIDELOAD_RAN" /tmp/fp-order.log | head -n1 | cut -d: -f1)"
if (( APT_LINE >= FP_LINE )); then
    echo "FAIL: offline Flatpak sideload did not run AFTER apt-get installed flatpak!" >&2
    cat /tmp/fp-order.log >&2
    exit 1
fi
echo "   [OK] Ubuntu offline Loopback/OSTree Flatpak ordering verified under --network=none."

# 4. Fail-closed storage-guard (single internal NVMe passes; dual internal disks abort).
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
      name: direct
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

mkdir -p /tmp/sg/sys_block/nvme1n1/device
echo 0 > /tmp/sg/sys_block/nvme1n1/removable
echo 1000000000 > /tmp/sg/sys_block/nvme1n1/size
echo 0 > /tmp/sg/sys_block/nvme1n1/ro
cat > /tmp/sg/autoinstall2.yaml << "EOF"
autoinstall:
  version: 1
  storage:
    layout:
      name: direct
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

# 5. Linux To Go grow-and-seed: seeds shadow, strips password, wipes GFLSEED, writes pure dracut roaming config.
mkdir -p /tmp/togo-seed/gfl/togo /tmp/togo-root/etc/systemd
cp /usr/local/bin/gfl-agent /tmp/togo-seed/gfl/togo/gfl-agent
cp /usr/local/lib/goforlinux/plan-meta.json /tmp/togo-seed/gfl/togo/plan-meta.json
cat > /tmp/togo-seed/gfl/togo/plan-secrets.json << "EOF"
{
  "proxy_http": "http://alice:TOPSECRET_PROXY_PASS@10.0.0.2:7890",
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
test -f /tmp/togo-root/etc/dracut.conf.d/90-gfl-togo-universal.conf
test ! -e /tmp/togo-root/etc/initramfs-tools/conf.d/90-gfl-togo-universal.conf
test -f /tmp/togo-root/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules
test -f /tmp/togo-root/etc/X11/xorg.conf.d/00-keyboard.conf
grep -q "XkbLayout" /tmp/togo-root/etc/X11/xorg.conf.d/00-keyboard.conf
grep -q "testsalt\$hashvalue" /tmp/togo-root/etc/shadow
if grep -q "password_sha512" /tmp/togo-root/usr/local/lib/goforlinux/plan-secrets.json; then
    echo "FAIL: ephemeral password_sha512 was not stripped from persistent plan-secrets.json!" >&2
    exit 1
fi
test ! -e /tmp/togo-seed/gfl/togo/plan-secrets.json
test ! -e /tmp/togo-seed/gfl/togo/goforlinux-wifi.nmconnection
echo "Ubuntu target container E2E checks PASSED!"
'

echo "==> [2/2] Running gfl-agent, live-boot/ks-pre, Bazzite Atomic & RPM 6.0 GPG suite inside real ${FEDORA_IMAGE} (--network=none)..."
docker run --rm --network=none \
    -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
    -v "${RPMFUSION_KEY_DIR}:/mnt/rpmfusion-gpg:ro" \
    -v "${UNSIGNED_RPM}:/mnt/unsigned.rpm:ro" \
    "${FEDORA_IMAGE}" \
    bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
ln -sf /usr/local/bin/gfl-agent /usr/local/bin/gfl-doctor
/usr/local/bin/gfl-agent --version

# 0a. Test new compiled Rust `live-boot` (both Safe Mode and Full Wipe single-disk + --run-anaconda dry-run)!
mkdir -p /tmp/lb-safe/usr/share/anaconda /tmp/lb-wipe/usr/share/anaconda /tmp/lb-wipe/run/initramfs/live/LiveOS /tmp/lb-wipe/etc
mkdir -p /tmp/lb-sg/sys_block/nvme0n1/device /tmp/lb-sg/sys_class_block /tmp/lb-sg/by_label
echo 0 > /tmp/lb-sg/sys_block/nvme0n1/removable
echo 1000000000 > /tmp/lb-sg/sys_block/nvme0n1/size
echo 0 > /tmp/lb-sg/sys_block/nvme0n1/ro
: > /tmp/lb-sg/mounts
: > /tmp/lb-sg/swaps

printf "# GFL_INSTALL_MODE=safe\ngraphical\n" > /tmp/lb-safe/usr/share/anaconda/interactive-defaults.ks
/usr/local/bin/gfl-agent live-boot \
    --root-prefix /tmp/lb-safe \
    --sys-block /tmp/lb-sg/sys_block \
    --sys-class-block /tmp/lb-sg/sys_class_block \
    --proc-mounts /tmp/lb-sg/mounts \
    --proc-swaps /tmp/lb-sg/swaps \
    --by-label /tmp/lb-sg/by_label
test -f /tmp/lb-safe/etc/polkit-1/rules.d/49-gfl-liveinst.rules
test -f /tmp/lb-safe/etc/xdg/autostart/goforlinux-liveinst.desktop
test ! -e /tmp/lb-safe/run/systemd/system/display-manager.service

printf "# GFL_INSTALL_MODE=wipe\ngraphical\nlang zh_CN.UTF-8\n" > /tmp/lb-wipe/usr/share/anaconda/interactive-defaults.ks
printf "hsqs" > /tmp/lb-wipe/run/initramfs/live/LiveOS/squashfs.img
printf "Fedora Linux release 45 (KDE Plasma Desktop Edition)\n" > /tmp/lb-wipe/etc/system-release
/usr/local/bin/gfl-agent live-boot \
    --root-prefix /tmp/lb-wipe \
    --sys-block /tmp/lb-sg/sys_block \
    --sys-class-block /tmp/lb-sg/sys_class_block \
    --proc-mounts /tmp/lb-sg/mounts \
    --proc-swaps /tmp/lb-sg/swaps \
    --by-label /tmp/lb-sg/by_label
test "$(readlink /tmp/lb-wipe/run/systemd/system/display-manager.service)" = "/dev/null"
grep -q "ExecStart=/usr/local/bin/gfl-agent live-boot --run-anaconda" /tmp/lb-wipe/run/systemd/system/goforlinux-autoinstall.service
/usr/local/bin/gfl-agent live-boot --run-anaconda --root-prefix /tmp/lb-wipe
test "$(stat -c "%a" /tmp/lb-wipe/run/gfl-unattended.ks)" = "600"
grep -q "^liveimg --url=file://" /tmp/lb-wipe/run/gfl-unattended.ks
grep -q "^text$" /tmp/lb-wipe/run/gfl-unattended.ks
echo "   [OK] Compiled Rust live-boot (Safe + Wipe + --run-anaconda) verified."

# 0b. Test new compiled Rust `ks-pre` (Atomic mode with oci-layout discovery + single-disk storage-guard)!
mkdir -p /tmp/kspre/repo/bazzite-oci /tmp/kspre/post /tmp/kspre/out
printf "{}\n" > /tmp/kspre/repo/bazzite-oci/oci-layout
printf "%%post\necho bazz\n%%end\n" > /tmp/kspre/post/01-post.ks
cat > /tmp/kspre/orig.ks << "EOF"
lang en_US.UTF-8
%post
echo upstream-post
%end
user --name=stale-user --password=x
EOF
/usr/local/bin/gfl-agent ks-pre \
    --mode atomic --wipe \
    --ks-tmp-dir /tmp/kspre/out \
    --orig-ks /tmp/kspre/orig.ks \
    --install-repo /tmp/kspre/repo \
    --post-scripts-dir /tmp/kspre/post \
    --sys-block /tmp/lb-sg/sys_block \
    --sys-class-block /tmp/lb-sg/sys_class_block \
    --proc-mounts /tmp/lb-sg/mounts \
    --proc-swaps /tmp/lb-sg/swaps \
    --by-label /tmp/lb-sg/by_label
grep -q "ostreecontainer --url=" /tmp/kspre/out/gfl-upstream-defaults.ks
grep -q "echo upstream-post" /tmp/kspre/out/gfl-upstream-defaults.ks
! grep -q "stale-user" /tmp/kspre/out/gfl-upstream-defaults.ks
grep -q "ignoredisk --only-use=nvme0n1" /tmp/kspre/out/gfl-storage.ks
echo "   [OK] Compiled Rust ks-pre (--mode atomic --wipe) verified."

# 0c. Verify Fedora 45 systemd preset reality (99-default-disable.preset vs 00-goforlinux-togo.preset).
if [[ -f /usr/lib/systemd/system-preset/99-default-disable.preset ]]; then
    mkdir -p /etc/systemd/system-preset /etc/systemd/system
    cat > /etc/systemd/system/gfl-togo-early.service << "EOF"
[Unit]
Description=Test To-Go Early
[Service]
Type=oneshot
ExecStart=/bin/true
[Install]
WantedBy=sysinit.target
EOF
    cat > /etc/systemd/system-preset/00-goforlinux-togo.preset << "EOF"
enable gfl-togo-early.service
disable systemd-firstboot.service
EOF
    if command -v systemctl >/dev/null 2>&1; then
        systemctl preset gfl-togo-early.service >/dev/null 2>&1 || true
        test -L /etc/systemd/system/sysinit.target.wants/gfl-togo-early.service
        echo "   [OK] Fedora 45 00-goforlinux-togo.preset overrides 99-default-disable.preset."
    fi
fi

mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.3",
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
  "proxy_http": "http://bob:FEDORA_SECRET_PASS@10.0.0.2:7890",
  "no_proxy": "localhost"
}
EOF
chmod 0600 /usr/local/lib/goforlinux/plan-secrets.json

# 1. Privilege separation & unprivileged doctor/desktop-check on Fedora 45 (UID 65534).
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

# 1b. Verify Fedora traditional `apply --stage install` sets graphical.target & /etc/plasma-setup-done!
mkdir -p /tmp/fed-install/etc /tmp/fed-install/usr/local/lib/goforlinux /tmp/fed-install/var/lib/goforlinux
touch /tmp/fed-install/etc/plasmalogin.conf
cp /usr/local/lib/goforlinux/plan-meta.json /tmp/fed-install/usr/local/lib/goforlinux/plan-meta.json
/usr/local/bin/gfl-agent apply --stage install --root-prefix /tmp/fed-install
test "$(readlink /tmp/fed-install/etc/systemd/system/default.target)" = "/usr/lib/systemd/system/graphical.target"
test -f /tmp/fed-install/etc/plasma-setup-done
echo "   [OK] Fedora apply --stage install restores graphical.target & /etc/plasma-setup-done."

# 2. Verify Bazzite nss-altfiles + Atomic Flatpak Fcitx5 + Podman-Docker compat!
mkdir -p /tmp/bazzite-root/etc/systemd /tmp/bazzite-root/usr/lib /tmp/bazzite-seed/gfl/togo
printf "root:x:0:\n" > /tmp/bazzite-root/etc/group
printf "wheel:x:10:\n" > /tmp/bazzite-root/usr/lib/group
cp /usr/local/bin/gfl-agent /tmp/bazzite-seed/gfl/togo/gfl-agent
cat > /tmp/bazzite-seed/gfl/togo/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "0.5.0-rc.3",
  "distro_id": "bazzite-kde",
  "family": "fedora",
  "is_atomic": true,
  "is_togo": true,
  "dualboot_safe": true,
  "fedora_version": "45",
  "region": "cn",
  "username": "bazzuser",
  "display_name": "Bazzite Gamer",
  "hostname": "bazzite-togo",
  "locale": "zh_CN.UTF-8",
  "timezone": "Asia/Shanghai",
  "keyboard_layout": "us",
  "ime_preset": "pinyin",
  "cjk_font_tuning": true,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
  "gaming_ready": true,
  "windows_like_desktop": true,
  "dev_toolchain": true,
  "use_mirrors": false,
  "container_runtime": "docker",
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
  "proxy_http": "http://bob:FEDORA_SECRET_PASS@10.0.0.2:7890",
  "no_proxy": "localhost",
  "password_sha512": "$6$rounds=5000$bazzsalt$bazzhash"
}
EOF
/usr/local/bin/gfl-agent togo-init \
    --action grow-and-seed \
    --root-prefix /tmp/bazzite-root \
    --seed-dir /tmp/bazzite-seed
grep -qE "^wheel:.*bazzuser" /tmp/bazzite-root/etc/group
grep -q "bazzsalt\$bazzhash" /tmp/bazzite-root/etc/shadow
test -f /tmp/bazzite-root/etc/plasma-setup-done
test -f /tmp/bazzite-root/etc/X11/xorg.conf.d/00-keyboard.conf
test ! -e /tmp/bazzite-root/home/bazzuser/.config/pip/pip.conf
test ! -e /tmp/bazzite-seed/gfl/togo/plan-secrets.json
test -f /tmp/bazzite-root/etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf
test "$(stat -c "%a" /tmp/bazzite-root/etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf)" = "600"
echo "   [OK] Bazzite nss-altfiles To-Go seeding, plasma-setup-done, xorg keyboard, use_mirrors=false & Podman proxy verified."

# 2a. Bazzite To-Go loopback proxy stripping + pre-DM Fcitx5 announcement seen marker & O(depth) lchown!
mkdir -p /tmp/bazzloop-root/etc/systemd /tmp/bazzloop-root/usr/lib /tmp/bazzloop-root/usr/share/ublue-os/announcements /tmp/bazzloop-root/home/bazzloop/.local /tmp/bazzloop-seed/gfl/togo
printf "root:x:0:\n" > /tmp/bazzloop-root/etc/group
printf "wheel:x:10:\n" > /tmp/bazzloop-root/usr/lib/group
printf "root-sentinel\n" > /tmp/bazzloop-root/home/bazzloop/.local/root-sentinel
chown 0:0 /tmp/bazzloop-root/home/bazzloop/.local/root-sentinel
cat > /tmp/bazzloop-root/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json << "EOF"
{
  "title": "Changes to Fcitx5 on Bazzite",
  "body": "Install org.fcitx.Fcitx5"
}
EOF
EXPECTED_ANN_SHA="$(tr -d "[:space:]" < /tmp/bazzloop-root/usr/share/ublue-os/announcements/fcitx5-flatpak.msg.json | sha256sum | cut -d " " -f 1)"
cp /usr/local/bin/gfl-agent /tmp/bazzloop-seed/gfl/togo/gfl-agent
sed "s/\"username\": \"bazzuser\"/\"username\": \"bazzloop\"/" /tmp/bazzite-seed/gfl/togo/plan-meta.json > /tmp/bazzloop-seed/gfl/togo/plan-meta.json
cat > /tmp/bazzloop-seed/gfl/togo/plan-secrets.json << "EOF"
{
  "proxy_http": "http://127.0.0.1:7890",
  "proxy_https": "http://127.0.0.1:7890",
  "no_proxy": "localhost,127.0.0.1",
  "password_sha512": "$6$rounds=5000$loopsalt$loophash"
}
EOF
/usr/local/bin/gfl-agent togo-init \
    --action grow-and-seed \
    --root-prefix /tmp/bazzloop-root \
    --seed-dir /tmp/bazzloop-seed
test ! -e /tmp/bazzloop-root/etc/systemd/system/podman.service.d/95-goforlinux-proxy.conf
test ! -e /tmp/bazzloop-root/etc/environment.d/95-goforlinux-proxy.conf
if grep -q "127.0.0.1:7890" /tmp/bazzloop-root/usr/local/lib/goforlinux/plan-secrets.json; then
    echo "FAIL: loopback proxy was not stripped from Bazzite To-Go plan-secrets.json!" >&2
    exit 1
fi
grep -q "org.fcitx.Fcitx5.desktop" /tmp/bazzloop-root/etc/xdg/kwinrc
grep -q "DefaultIM=pinyin" /tmp/bazzloop-root/home/bazzloop/.var/app/org.fcitx.Fcitx5/config/fcitx5/profile
SEEN_MARKER="/tmp/bazzloop-root/home/bazzloop/.local/share/bazzite/announcements_seen/${EXPECTED_ANN_SHA}"
test -f "${SEEN_MARKER}"
BAZZLOOP_UID="$(awk -F: "\$1==\"bazzloop\"{print \$3\":\"\$4}" /tmp/bazzloop-root/etc/passwd)"
test -n "${BAZZLOOP_UID}"
test "$(stat -c "%u:%g" "${SEEN_MARKER}")" = "${BAZZLOOP_UID}"
test "$(stat -c "%u:%g" /tmp/bazzloop-root/home/bazzloop/.local/root-sentinel)" = "0:0"
# Verify `gfl-agent doctor` reports Proxy Tip on legacy/dirty loopback `/etc/environment.d/95-goforlinux-proxy.conf`
# without echoing raw credentials, and stays silent on clean roots.
if /usr/local/bin/gfl-agent doctor --root-prefix /tmp/bazzloop-root | grep -q "Proxy Tip"; then
    echo "FAIL: clean Bazzite root unexpectedly emitted Proxy Tip!" >&2
    exit 1
fi
mkdir -p /tmp/bazzloop-root/etc/environment.d
printf "HTTPS_PROXY=http://alice:DoctorSecret99@127.0.0.1:7890\n" > /tmp/bazzloop-root/etc/environment.d/95-goforlinux-proxy.conf
DOCTOR_DIRTY="$(/usr/local/bin/gfl-agent doctor --root-prefix /tmp/bazzloop-root)"
printf "%s\n" "${DOCTOR_DIRTY}" | grep -q "Proxy Tip"
if printf "%s\n" "${DOCTOR_DIRTY}" | grep -q "DoctorSecret99"; then
    echo "FAIL: doctor Proxy Tip leaked proxy credentials!" >&2
    exit 1
fi
rm -f /tmp/bazzloop-root/etc/environment.d/95-goforlinux-proxy.conf
echo "   [OK] Bazzite To-Go loopback proxy strip, pre-DM Fcitx5 announcement seen marker, doctor Proxy Tip & O(depth) lchown verified."

# 2b. Non-sandbox /usr/lib/group materialization with REAL `usermod -aG` on Fedora 45!
useradd -m -s /bin/bash altuser
mkdir -p /usr/lib
cp /etc/group /tmp/etc-group.bak
grep -v "^gamemode:" /etc/group > /tmp/etc-group.clean && mv /tmp/etc-group.clean /etc/group
printf "gamemode:x:987:\n" > /usr/lib/group
cp /usr/local/lib/goforlinux/plan-meta.json /tmp/fedora-meta.bak
sed -i "s/\"username\": \"alex\"/\"username\": \"altuser\"/; s/\"is_atomic\": false/\"is_atomic\": true/; s/\"ime_preset\": \"none\"/\"ime_preset\": \"pinyin\"/" /usr/local/lib/goforlinux/plan-meta.json
rm -rf /var/lib/goforlinux/step-gaming-offline.done /var/lib/goforlinux/step-ime-config.done
/usr/local/bin/gfl-agent apply --stage install
grep -qE "^gamemode:x:987:.*altuser" /etc/group
grep -q "org.fcitx.Fcitx5.desktop" /etc/xdg/kwinrc
grep -q "DefaultIM=pinyin" /home/altuser/.var/app/org.fcitx.Fcitx5/config/fcitx5/profile
cp /tmp/etc-group.bak /etc/group
cp /tmp/fedora-meta.bak /usr/local/lib/goforlinux/plan-meta.json
rm -f /usr/lib/group /tmp/etc-group.bak /tmp/fedora-meta.bak
echo "   [OK] Real usermod /usr/lib/group materialization & Bazzite Atomic Flatpak Fcitx5 kwinrc verified."

# 3. Verify bundled RPM Fusion GPG keys import cleanly on Fedora 45 RPM 6.0 AND unsigned RPM is strictly REJECTED!
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-free-fedora-2020
rpmkeys --import /mnt/rpmfusion-gpg/RPM-GPG-KEY-rpmfusion-nonfree-fedora-2020
PUBKEY_COUNT="$(rpm -q gpg-pubkey | wc -l)"
echo "Imported RPM GPG pubkeys on Fedora 45: ${PUBKEY_COUNT}"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion free"
rpm -qi gpg-pubkey | grep -qi "RPM Fusion nonfree"

if LANG=zh_CN.UTF-8 LC_ALL=C rpmkeys --define "_pkgverify_level signature" --checksig /mnt/unsigned.rpm >/tmp/rpm-strict.out 2>&1; then
    echo "FAIL: unsigned RPM unexpectedly passed strict signature verification on Fedora 45!" >&2
    cat /tmp/rpm-strict.out >&2
    exit 1
fi
grep -qiE "NOT OK|NOKEY|unsigned" /tmp/rpm-strict.out
echo "   [OK] Fedora 45 RPM 6.0 strict GPG signature enforcement verified."
echo "Fedora target container E2E checks PASSED!"
'

if [[ "${DEEP_DESKTOP}" == "1" ]]; then
    echo "==> [3/3] Running --deep-desktop ABI & multilib verification inside real ${FEDORA_IMAGE}..."
    docker run --rm "${FEDORA_IMAGE}" bash -euo pipefail -c '
dnf5 -y install --setopt=install_weak_deps=False \
    fcitx5 fcitx5-chinese-addons kcm-fcitx5 \
    vulkan-loader.x86_64 vulkan-loader.i686 \
    binutils glibc-common
echo "Checking installed kcm-fcitx5 / fcitx5 shared libraries with ldd -r for undefined symbols..."
FOUND_LIBS=0
while IFS= read -r so_file; do
    [ -n "${so_file}" ] || continue
    FOUND_LIBS=$((FOUND_LIBS + 1))
    LDD_OUT="$(LC_ALL=C ldd -r "${so_file}" 2>&1 || true)"
    if echo "${LDD_OUT}" | grep -q "not found"; then
        echo "FAIL: missing shared library in ${so_file}:" >&2
        echo "${LDD_OUT}" >&2
        exit 1
    fi
    if echo "${LDD_OUT}" | grep -q "undefined symbol:"; then
        echo "FAIL: ABI mismatch (undefined symbol) in ${so_file}:" >&2
        echo "${LDD_OUT}" | grep "undefined symbol:" >&2
        exit 1
    fi
done < <(rpm -ql kcm-fcitx5 fcitx5-chinese-addons | grep -E "\.so(\.|$)" || true)
if (( FOUND_LIBS == 0 )); then
    echo "FAIL: no shared libraries discovered in kcm-fcitx5 / fcitx5-chinese-addons!" >&2
    exit 1
fi
echo "   [OK] Audited ${FOUND_LIBS} kcm-fcitx5/fcitx5 libraries with ldd -r: ZERO undefined symbols!"
V64="$(rpm -q --qf "%{VERSION}-%{RELEASE}" vulkan-loader.x86_64)"
V32="$(rpm -q --qf "%{VERSION}-%{RELEASE}" vulkan-loader.i686)"
echo "   [OK] Multilib vulkan-loader synced: x86_64=${V64}, i686=${V32}"
test "${V64}" = "${V32}"
'
fi

if [[ "${OFFLINE_FLATPAK}" == "1" ]]; then
    echo "==> [--offline-flatpak] Running real gfl prefetch-packages + --network=none gfl-agent Flatpak sideload test..."
    GFL_CLI_BIN="${GFL_CLI_BIN:-}"
    if [[ -z "${GFL_CLI_BIN}" ]]; then
        echo "Building fresh gfl CLI binary..."
        (cd "${REPO_ROOT}" && cargo build --locked -p gfl-cli)
        GFL_CLI_BIN="${REPO_ROOT}/target/debug/gfl"
    fi

    FP_INTENT="${TMP_HOST_DIR}/bazzite-pinyin-intent.json"
    FP_STAGE_DIR="${TMP_HOST_DIR}/gflcache-stage"
    cat > "${FP_INTENT}" << 'EOF'
{
  "schema_version": 1,
  "target": {
    "distro_id": "bazzite-kde",
    "safety_mode": "interactive_storage",
    "include_live_entry": true
  },
  "identity": {
    "display_name": "Bazzite Offline Test",
    "username": "bazzuser",
    "password_sha512": "$6$GoForLinuxSalt1$rOSFkZBTX7k4.ssVoQE3FW2fg58Pfc.QY7fbcwIoUOQ35p3vDkb1PnByix4kGGmax3oj7EtbCZ1QKHnlo/oeC0",
    "hostname": "bazzite-offline",
    "auto_login": false
  },
  "localization": {
    "locale": "zh_CN.UTF-8",
    "timezone": "Asia/Shanghai",
    "keyboard_layout": "us",
    "keyboard_variant": null,
    "region_profile": "cn"
  },
  "network": {},
  "mirrors": {
    "use_mirrors": false
  },
  "experience": {
    "ime_preset": "pinyin",
    "cjk_font_tuning": true,
    "auto_gpu_driver": false,
    "multimedia_codecs": false,
    "gaming_ready": false,
    "windows_like_desktop": false
  },
  "software": {
    "preset_ids": [],
    "curated_ids": [],
    "flatpak_ids": []
  },
  "output": {
    "mode": "usb_uefi",
    "bundle_offline_packages": true
  }
}
EOF

    echo "   Prefetching Bazzite Fcitx5 + ChineseAddons static deltas via real gfl prefetch-packages..."
    "${GFL_CLI_BIN}" prefetch-packages --intent "${FP_INTENT}" --out "${FP_STAGE_DIR}" --no-mirrors

    # Verify manifest resolved runtime/ addon without dragging redundant org.freedesktop.Platform
    python3 - "${FP_STAGE_DIR}/gfl-cache-manifest.json" << 'PY'
import json, sys
mf = json.load(open(sys.argv[1], encoding="utf-8"))
refs = mf.get("ostree_refs") or []
assert any(r.startswith("app/org.fcitx.Fcitx5/") for r in refs), f"missing Fcitx5 app ref: {refs}"
assert any(r.startswith("runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/") for r in refs), f"missing ChineseAddons runtime ref: {refs}"
assert any(r.startswith("runtime/org.freedesktop.Platform.GL.default/") for r in refs), f"missing GL.default ref: {refs}"
assert not any(r.startswith("runtime/org.freedesktop.Platform/x86_64/") for r in refs), f"redundant org.freedesktop.Platform dragged in: {refs}"
print(f"   [OK] Prefetched {len(refs)} clean OSTree refs ({mf.get('total_bytes', 0) / (1024*1024):.1f} MiB): {refs}")
PY

    FLATPAK_IMAGE_TAG="gfl-e2e-flatpak:${FEDORA_IMAGE//[:\/]/-}"
    if ! docker image inspect "${FLATPAK_IMAGE_TAG}" >/dev/null 2>&1; then
        echo "   Building cached local Flatpak test image ${FLATPAK_IMAGE_TAG} from ${FEDORA_IMAGE}..."
        docker build -t "${FLATPAK_IMAGE_TAG}" - << DOCKERFILE
FROM ${FEDORA_IMAGE}
RUN dnf5 -y install --setopt=install_weak_deps=False flatpak && dnf5 clean all
DOCKERFILE
    fi

    echo "   Running gfl-agent apply --stage install inside --network=none ${FLATPAK_IMAGE_TAG}..."
    docker run --rm --network=none \
        -v "${AGENT_BIN}:/mnt/gfl-agent:ro" \
        -v "${FP_STAGE_DIR}:/run/gfl-offline-cache:ro" \
        "${FLATPAK_IMAGE_TAG}" \
        bash -euo pipefail -c '
install -m 0755 /mnt/gfl-agent /usr/local/bin/gfl-agent
useradd -m -s /bin/bash bazzuser
mkdir -p /usr/local/lib/goforlinux /var/lib/goforlinux /var/lib/flatpak
cat > /usr/local/lib/goforlinux/plan-meta.json << "EOF"
{
  "schema_version": 1,
  "gfl_version": "1.0.0-rc.4",
  "distro_id": "bazzite-kde",
  "family": "fedora",
  "is_atomic": true,
  "is_togo": false,
  "dualboot_safe": false,
  "fedora_version": "45",
  "region": "cn",
  "username": "bazzuser",
  "display_name": "Bazzite Offline Test",
  "hostname": "bazzite-offline",
  "locale": "zh_CN.UTF-8",
  "timezone": "Asia/Shanghai",
  "keyboard_layout": "us",
  "ime_preset": "pinyin",
  "cjk_font_tuning": true,
  "multimedia_codecs": false,
  "auto_gpu_driver": false,
  "gaming_ready": false,
  "windows_like_desktop": false,
  "dev_toolchain": false,
  "use_mirrors": false,
  "container_runtime": "none",
  "recipe_share_url": "https://beingnoability.github.io/GoForLinux/",
  "auto_login": false,
  "enable_ssh_server": false,
  "dnf_override": false,
  "pkg_mirrors": [],
  "rpmfusion_mirrors": [],
  "flathub_mirrors": ["https://dl.flathub.org/repo"],
  "apt_packages": [],
  "dnf_packages": [],
  "needs_rpmfusion": false,
  "direct_packages": [],
  "flatpak_ids": []
}
EOF
chmod 0644 /usr/local/lib/goforlinux/plan-meta.json

/usr/local/bin/gfl-agent apply --stage install

flatpak info --system org.fcitx.Fcitx5 >/dev/null
flatpak info --system org.fcitx.Fcitx5.Addon.ChineseAddons >/dev/null
echo "   [OK] Installed org.fcitx.Fcitx5 and org.fcitx.Fcitx5.Addon.ChineseAddons 100% offline!"

GL_BRANCHES="$(grep -oE "runtime/org\.freedesktop\.Platform\.GL\.default/x86_64/[A-Za-z0-9._-]+" /run/gfl-offline-cache/gfl-cache-manifest.json | awk -F/ "{print \$NF}" | sort -u)"
test -n "${GL_BRANCHES}"
for br in ${GL_BRANCHES}; do
    flatpak info --system "org.freedesktop.Platform.GL.default//${br}" >/dev/null
    echo "   [OK] Installed org.freedesktop.Platform.GL.default//${br} 100% offline!"
done

REMOTE_URL="$(flatpak remotes --system --columns=name,url | awk "\$1==\"flathub\"{print \$2}")"
echo "   Restored flathub remote URL: ${REMOTE_URL}"
if [[ "${REMOTE_URL}" != https://* || "${REMOTE_URL}" == *"127.0.0.1"* ]]; then
    echo "FAIL: flathub remote URL was not restored to HTTPS: ${REMOTE_URL}" >&2
    exit 1
fi
echo "   [OK] FlathubRemoteRestoreGuard verified (HTTPS restored, zero loopback residue)."
'
fi

echo "ALL Docker L1 (${UBUNTU_IMAGE} + ${FEDORA_IMAGE}, deep_desktop=${DEEP_DESKTOP}, offline_flatpak=${OFFLINE_FLATPAK}) E2E tests PASSED!"
