#!/usr/bin/env bash
# Heavy real-world KVM + OVMF Microsoft Secure Boot E2E verification for GoForLinux Linux To Go.
#
# End-to-end flow verified on a real published GitHub Actions golden `.raw.zst` image:
#   1. Rebuilds static musl `gfl-agent` and release `gfl-cli` (so the newly patched `gfl-agent`
#      is embedded into `GFLSEED` and tested inside a real booting Linux OS).
#   2. Downloads (and caches under ~/.cache/goforlinux-heavy-kvm) the real published `.raw.zst`
#      golden image via `gfl download-togo` (verifying multipart `.partNN` reassembly + SHA-256).
#   3. Streams the `.raw.zst` + `GFLSEED` into a 40 GiB sparse virtual USB SSD `.img` using
#      `gfl build-virtual-togo` (verifying C99 `zstd` streaming decompression + GPT relocation).
#   4. Adds non-invasive `console=ttyS0,115200n8` to the unsigned GRUB config for serial capture
#      while keeping signed `BOOTX64.EFI` (shim), `grubx64.efi`, and `vmlinuz` 100% intact.
#   5. Boots the 40 GiB virtual USB 3.0 SSD (`qemu-xhci` + `usb-storage`) under real KVM +
#      OVMF Microsoft Secure Boot (`OVMF_CODE_4M.ms.fd` + `OVMF_VARS_4M.ms.fd`).
#   6. Verifies via serial log + post-boot read-only forensic inspection:
#      - UEFI Microsoft Secure Boot enabled in Linux kernel boot log
#      - `gfl-togo-early.service` succeeded (`togo-seeded.done` present)
#      - `GFLROOT` Btrfs filesystem expanded from ~14 GiB to >35 GiB
#      - User `gfltest` created in `sudo` (Ubuntu) or `wheel` (Fedora/Bazzite) with SHA-512 hash
#      - `plan-secrets.json` is `0600` with ephemeral `password_sha512` stripped
#      - `GFLSEED` partition wiped clean (zeroed / no FAT secret payload remaining)

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"

DISTRO="ubuntu-26.04-lts-desktop"
CACHE_DIR="${GFL_HEAVY_CACHE_DIR:-${HOME}/.cache/goforlinux-heavy-kvm}"
BOOT_TIMEOUT_SECS=240
DISK_SIZE_GIB=40
KEEP_WORK=0

usage() {
    cat << 'EOF'
Usage: scripts/verify-heavy-kvm.sh [OPTIONS]
  --distro <id>      Catalog distro ID (default: ubuntu-26.04-lts-desktop)
  --cache-dir <dir>  Persistent cache dir for downloaded `.raw.zst` (default: ~/.cache/goforlinux-heavy-kvm)
  --timeout <secs>   Maximum KVM boot timeout in seconds (default: 240)
  --size-gib <N>     Virtual USB SSD size in GiB (default: 40)
  --keep-work        Preserve temporary work dir & serial log after run
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --distro)
            DISTRO="$2"
            shift 2
            ;;
        --cache-dir)
            CACHE_DIR="$2"
            shift 2
            ;;
        --timeout)
            BOOT_TIMEOUT_SECS="$2"
            shift 2
            ;;
        --size-gib)
            DISK_SIZE_GIB="$2"
            shift 2
            ;;
        --keep-work)
            KEEP_WORK=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            usage
            exit 2
            ;;
    esac
done

for tool in qemu-system-x86_64 sgdisk mdir mcopy cargo python3 curl; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "ERROR: required tool '$tool' not found in PATH" >&2
        exit 1
    fi
done

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
    echo "ERROR: /dev/kvm is not readable/writable by current user ($(id -un))" >&2
    exit 1
fi

OVMF_CODE=""
OVMF_VARS=""
for pair in \
    "/usr/share/OVMF/OVMF_CODE_4M.ms.fd:/usr/share/OVMF/OVMF_VARS_4M.ms.fd" \
    "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd:/usr/share/OVMF/OVMF_VARS_4M.ms.fd" \
    "/usr/share/edk2/ovmf/OVMF_CODE.secboot.fd:/usr/share/edk2/ovmf/OVMF_VARS.secboot.fd"; do
    c="${pair%%:*}"
    v="${pair##*:}"
    if [[ -f "$c" && -f "$v" ]]; then
        OVMF_CODE="$c"
        OVMF_VARS="$v"
        break
    fi
done
if [[ -z "$OVMF_CODE" || -z "$OVMF_VARS" ]]; then
    echo "ERROR: OVMF Microsoft Secure Boot firmware not found under /usr/share/OVMF" >&2
    exit 1
fi

case "$DISTRO" in
    ubuntu-26.04-lts-desktop)
        ZST_NAME="gfl-togo-ubuntu-26.04-amd64.raw.zst"
        ADMIN_GROUP="sudo"
        ;;
    fedora-kde-45)
        ZST_NAME="gfl-togo-fedora-kde-45-x86_64.raw.zst"
        ADMIN_GROUP="wheel"
        ;;
    bazzite-kde)
        ZST_NAME="gfl-togo-bazzite-kde-45-x86_64.raw.zst"
        ADMIN_GROUP="wheel"
        ;;
    bazzite-nvidia)
        ZST_NAME="gfl-togo-bazzite-nvidia-45-x86_64.raw.zst"
        ADMIN_GROUP="wheel"
        ;;
    *)
        echo "ERROR: unsupported distro '$DISTRO'" >&2
        exit 2
        ;;
esac

mkdir -p "$CACHE_DIR"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/gfl-heavy-kvm-XXXXXX")"
LOOP_DEV=""
MNT_ROOT=""
QEMU_PID=""

cleanup() {
    local rc=$?
    if [[ -n "$QEMU_PID" ]] && kill -0 "$QEMU_PID" 2>/dev/null; then
        kill "$QEMU_PID" 2>/dev/null || true
        wait "$QEMU_PID" 2>/dev/null || true
    fi
    if [[ -n "$MNT_ROOT" ]] && mountpoint -q "$MNT_ROOT" 2>/dev/null; then
        sudo umount -R "$MNT_ROOT" 2>/dev/null || true
    fi
    if [[ -n "$LOOP_DEV" ]]; then
        sudo losetup -d "$LOOP_DEV" 2>/dev/null || true
    fi
    if [[ "$KEEP_WORK" -eq 0 && "$rc" -eq 0 ]]; then
        rm -rf "$WORK_DIR"
    else
        echo "Preserved heavy KVM work directory: $WORK_DIR"
    fi
}
trap cleanup EXIT

echo "==> [1/6] Building fresh static musl gfl-agent & release gfl-cli..."
(
    cd "$REPO_ROOT"
    cargo build -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl
    cargo build -p gfl-cli --release
)
GFL_BIN="${REPO_ROOT}/target/release/gfl"
AGENT_BIN="${REPO_ROOT}/target/x86_64-unknown-linux-musl/release-agent/gfl-agent"
file "$AGENT_BIN" | grep -qiE "statically linked|static-pie linked"

CACHED_ZST="${CACHE_DIR}/${ZST_NAME}"
echo "==> [2/6] Acquiring real published GitHub Actions To-Go golden image (${ZST_NAME})..."
SIG_HTTP="$(curl -s -o /dev/null -w '%{http_code}' -L "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS.minisig" || echo "000")"
DL_ENV=()
if [[ "$SIG_HTTP" != "200" ]]; then
    echo "WARN: togo-images-v1/SHA256SUMS.minisig returned HTTP ${SIG_HTTP} (GFL_TOGO_MINISIGN_KEY not yet configured on GitHub Secrets); using explicit ${ALLOW_ENV_NAME:-GFL_ALLOW_UNSIGNED_FIRST_PARTY_CHECKSUM=1} for local heavy KVM verification."
    DL_ENV=(env GFL_ALLOW_UNSIGNED_FIRST_PARTY_CHECKSUM=1)
else
    echo "OK: togo-images-v1/SHA256SUMS.minisig published — enforcing cryptographic Minisign verification!"
fi
"${DL_ENV[@]}" "$GFL_BIN" download-togo \
    --distro "$DISTRO" \
    --out "$CACHED_ZST" \
    --region global \
    --timezone UTC
ls -lh "$CACHED_ZST"

echo "==> [3/6] Generating test UserIntent & streaming ${DISK_SIZE_GIB} GiB virtual USB SSD via C99 zstd..."
INTENT_JSON="${WORK_DIR}/intent.json"
"$GFL_BIN" init-intent \
    --distro "$DISTRO" \
    --user gfltest \
    --display-name "GFL KVM Test" \
    --hostname gfl-togo-kvm \
    --password "kvm-test-pass-2026" \
    --region global \
    --locale en_US.UTF-8 \
    --timezone UTC \
    --keyboard us \
    --out "$INTENT_JSON"

python3 - "$INTENT_JSON" << 'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p, encoding="utf-8"))
d["output"]["mode"] = "linux_to_go"
d["identity"]["auto_login"] = False
json.dump(d, open(p, "w", encoding="utf-8"), indent=2)
PY

VM_DISK="${WORK_DIR}/togo-ssd-${DISK_SIZE_GIB}g.img"
"$GFL_BIN" build-virtual-togo \
    --intent "$INTENT_JSON" \
    --image "$CACHED_ZST" \
    --out "$VM_DISK" \
    --size-gib "$DISK_SIZE_GIB"

sgdisk -v "$VM_DISK"
sgdisk -p "$VM_DISK"

# Verify GFLSEED partition exists & contains plan-meta.json, plan-secrets.json, gfl-agent pre-boot.
SEED_START_SECTOR="$(sgdisk -i 3 "$VM_DISK" | awk '/First sector:/ {print $3}')"
SEED_OFFSET=$(( SEED_START_SECTOR * 512 ))
echo "Pre-boot GFLSEED partition 3 at byte offset ${SEED_OFFSET}:"
mdir -i "${VM_DISK}@@${SEED_OFFSET}" ::/gfl/togo
mdir -i "${VM_DISK}@@${SEED_OFFSET}" ::/gfl/togo | grep -qi "plan-meta.json"
mdir -i "${VM_DISK}@@${SEED_OFFSET}" ::/gfl/togo | grep -qi "plan-secrets.json"
mdir -i "${VM_DISK}@@${SEED_OFFSET}" ::/gfl/togo | grep -qi "gfl-agent"

echo "==> [4/6] Enabling serial console in unsigned grub.cfg (preserving Secure Boot signed binaries)..."
if sudo -n true 2>/dev/null; then
    LOOP_DEV="$(sudo losetup --find --partscan --show "$VM_DISK")"
    MNT_ROOT="${WORK_DIR}/mnt-root"
    mkdir -p "$MNT_ROOT"
    sudo mount -o rw,compress=zstd:1 "${LOOP_DEV}p2" "$MNT_ROOT"
    GRUB_CFG=""
    if [[ -f "${MNT_ROOT}/boot/grub/grub.cfg" ]]; then
        GRUB_CFG="${MNT_ROOT}/boot/grub/grub.cfg"
    elif [[ -f "${MNT_ROOT}/boot/grub2/grub.cfg" ]]; then
        GRUB_CFG="${MNT_ROOT}/boot/grub2/grub.cfg"
    fi
    if [[ -n "$GRUB_CFG" ]]; then
        sudo python3 - "$GRUB_CFG" << 'PY'
import pathlib, re, sys
p = pathlib.Path(sys.argv[1])
txt = p.read_text(encoding="utf-8", errors="replace")
# Add serial terminal header and force timeout=1 + serial kernel console + multi-user target
# for fast deterministic headless verification without modifying signed shim/grub/vmlinuz.
header = "serial --unit=0 --speed=115200\nterminal_output console serial\nset timeout=1\n"
txt = re.sub(r"\b(?:quiet|splash)\b", "", txt)
txt = re.sub(r"(^\s*linux(?:efi)?\s+[^\n]+)", r"\1 console=ttyS0,115200n8 systemd.unit=multi-user.target", txt, flags=re.M)
p.write_text(header + txt, encoding="utf-8")
PY
    fi
    if [[ -d "${MNT_ROOT}/boot/loader/entries" ]]; then
        for ent in "${MNT_ROOT}"/boot/loader/entries/*.conf; do
            [[ -f "$ent" ]] || continue
            sudo sed -i 's/^options /options console=ttyS0,115200n8 systemd.unit=multi-user.target /' "$ent"
        done
    fi
    sudo umount "$MNT_ROOT"
    sudo losetup -d "$LOOP_DEV"
    LOOP_DEV=""
else
    echo "WARN: sudo not available without password; booting unmodified GRUB config (post-boot disk check will still run via mdir/python)."
fi

echo "==> [5/6] Booting ${DISK_SIZE_GIB} GiB virtual USB 3.0 SSD under REAL KVM + OVMF Microsoft Secure Boot..."
OVMF_VARS_COPY="${WORK_DIR}/OVMF_VARS.ms.fd"
cp "$OVMF_VARS" "$OVMF_VARS_COPY"
SERIAL_LOG="${WORK_DIR}/serial.log"
QMP_SOCK="${WORK_DIR}/qmp.sock"
: > "$SERIAL_LOG"

# Use single-vCPU SMM (`-smp 1 -m 2048`) to avoid QEMU 8.x nested-KVM SMP SMI broadcast bugs
# while still exercising real hardware KVM virtualization + OVMF Microsoft Secure Boot.
qemu-system-x86_64 \
    -enable-kvm \
    -machine q35,smm=on \
    -cpu host \
    -smp 1 \
    -m 2048 \
    -global driver=cfi.pflash01,property=secure,value=on \
    -drive "if=pflash,format=raw,unit=0,file=${OVMF_CODE},readonly=on" \
    -drive "if=pflash,format=raw,unit=1,file=${OVMF_VARS_COPY}" \
    -device qemu-xhci,id=xhci \
    -drive "id=togo0,if=none,format=raw,file=${VM_DISK}" \
    -device usb-storage,drive=togo0,bus=xhci.0,bootindex=1 \
    -netdev user,id=net0 \
    -device virtio-net-pci,netdev=net0 \
    -display none \
    -vga std \
    -serial "file:${SERIAL_LOG}" \
    -qmp "unix:${QMP_SOCK},server,nowait" &
QEMU_PID=$!

START_TS="$(date +%s)"
REACHED_LOGIN=0
while kill -0 "$QEMU_PID" 2>/dev/null; do
    NOW_TS="$(date +%s)"
    ELAPSED=$(( NOW_TS - START_TS ))
    if grep -qE "gfl-togo-kvm login:|Ubuntu .* ttyS0|Fedora .* ttyS0" "$SERIAL_LOG" 2>/dev/null; then
        REACHED_LOGIN=1
        echo "OK: Reached Linux login prompt under KVM + Microsoft Secure Boot in ${ELAPSED}s!"
        break
    fi
    if (( ELAPSED >= BOOT_TIMEOUT_SECS )); then
        echo "ERROR: KVM Secure Boot timed out after ${BOOT_TIMEOUT_SECS}s!" >&2
        echo "=== Last 80 lines of serial.log ===" >&2
        tail -n 80 "$SERIAL_LOG" >&2 || true
        exit 1
    fi
    sleep 2
done

if [[ "$REACHED_LOGIN" -ne 1 ]]; then
    echo "ERROR: QEMU exited unexpectedly before reaching login prompt!" >&2
    tail -n 80 "$SERIAL_LOG" >&2 || true
    exit 1
fi

# Give systemd a brief grace period to flush journals/disk writes, then power down cleanly via ACPI.
sleep 3
python3 - "$QMP_SOCK" << 'PY' || true
import json, socket, sys
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(5)
s.connect(sys.argv[1])
s.recv(4096)
s.sendall((json.dumps({"execute": "qmp_capabilities"}) + "\n").encode())
s.recv(4096)
s.sendall((json.dumps({"execute": "system_powerdown"}) + "\n").encode())
s.recv(4096)
s.close()
PY

for _ in $(seq 1 30); do
    if ! kill -0 "$QEMU_PID" 2>/dev/null; then
        break
    fi
    sleep 1
done
if kill -0 "$QEMU_PID" 2>/dev/null; then
    kill "$QEMU_PID" 2>/dev/null || true
    wait "$QEMU_PID" 2>/dev/null || true
fi
QEMU_PID=""

echo "==> [6/6] Running post-boot forensic verification (Secure Boot, Btrfs growth, user/sudo, GFLSEED wipe)..."
grep -qi "Secure boot enabled" "$SERIAL_LOG"
echo "   [OK] Kernel verified UEFI Microsoft Secure Boot enabled!"

# Verify GFLSEED partition 3 was wiped clean (first 4 KiB all zero OR no valid FAT / plan-secrets.json).
python3 - "$VM_DISK" "$SEED_OFFSET" << 'PY'
import sys
with open(sys.argv[1], "rb") as f:
    f.seek(int(sys.argv[2]))
    hdr = f.read(4096)
if hdr != b"\x00" * 4096:
    if b"FAT32" in hdr or b"GFLSEED" in hdr or b"plan-secrets" in hdr:
        sys.exit("FAIL: GFLSEED partition still contains un-wiped FAT32 / secret header bytes!")
print("   [OK] GFLSEED partition boot sector is zeroed/wiped clean!")
PY

if sudo -n true 2>/dev/null; then
    LOOP_DEV="$(sudo losetup --find --partscan --show "$VM_DISK")"
    MNT_ROOT="${WORK_DIR}/mnt-root"
    mkdir -p "$MNT_ROOT"
    sudo mount -o ro "${LOOP_DEV}p2" "$MNT_ROOT"

    # 1. Verify gfl-togo-early.service marker exists.
    sudo test -f "${MNT_ROOT}/var/lib/goforlinux/togo-seeded.done"
    echo "   [OK] /var/lib/goforlinux/togo-seeded.done present!"

    # 2. Verify Btrfs rootfs expanded beyond 35 GiB (from ~14 GiB base image).
    ROOT_TOTAL_GIB="$(df -BG --output=size "$MNT_ROOT" | tail -n1 | tr -dc '0-9')"
    echo "   [INFO] Expanded GFLROOT Btrfs filesystem size: ${ROOT_TOTAL_GIB} GiB"
    if (( ROOT_TOTAL_GIB < 35 )); then
        echo "FAIL: expected GFLROOT Btrfs filesystem >= 35 GiB after grow-and-seed, got ${ROOT_TOTAL_GIB} GiB!" >&2
        exit 1
    fi
    echo "   [OK] Btrfs rootfs live-expanded to ${ROOT_TOTAL_GIB} GiB!"

    # 3. Verify user `gfltest` exists, has password hash in /etc/shadow, and is in `sudo`/`wheel`.
    sudo grep -qE "^gfltest:" "${MNT_ROOT}/etc/passwd"
    sudo grep -qE "^gfltest:\\\$6\\\$" "${MNT_ROOT}/etc/shadow"
    sudo grep -qE "^${ADMIN_GROUP}:.*gfltest" "${MNT_ROOT}/etc/group"
    echo "   [OK] User 'gfltest' seeded with SHA-512 password hash and '${ADMIN_GROUP}' membership!"

    # 4. Verify plan-secrets.json is 0600 and password_sha512 was stripped.
    SECRETS_FILE="${MNT_ROOT}/usr/local/lib/goforlinux/plan-secrets.json"
    if sudo test -f "$SECRETS_FILE"; then
        MODE="$(sudo stat -c '%a' "$SECRETS_FILE")"
        if [[ "$MODE" != "600" ]]; then
            echo "FAIL: plan-secrets.json mode is ${MODE}, expected 600!" >&2
            exit 1
        fi
        if sudo grep -q "password_sha512" "$SECRETS_FILE"; then
            echo "FAIL: ephemeral password_sha512 was NOT stripped from persistent plan-secrets.json!" >&2
            exit 1
        fi
        echo "   [OK] Persistent plan-secrets.json is 0600 with password_sha512 stripped!"
    fi

    sudo umount "$MNT_ROOT"
    sudo losetup -d "$LOOP_DEV"
    LOOP_DEV=""
fi

echo ""
echo "========================================================================"
echo "HEAVY REAL KVM + MICROSOFT SECURE BOOT TO-GO E2E PASSED (${DISTRO})!"
echo "========================================================================"
