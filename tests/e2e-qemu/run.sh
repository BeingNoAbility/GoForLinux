#!/usr/bin/env bash
# GoForLinux — Headless / VNC QEMU + KVM + OVMF (UEFI Secure Boot) E2E test harness.
#
# Usage:
#   ./tests/e2e-qemu/run.sh --intent tests/fixtures/ubuntu-global-safe.json --iso /path/to/ubuntu-26.04.1-desktop-amd64.iso
#   ./tests/e2e-qemu/run.sh --intent tests/fixtures/ubuntu-cn-wipe.json --iso /path/to/ubuntu-26.04.1-desktop-amd64.iso --secure-boot
#
# Builds a rootless GPT 3-Partition Raw ISO virtual UEFI USB stick (`gfl build-virtual-usb`)
# and boots it against a fresh 30 GiB virtio target disk under OVMF UEFI (with optional real
# Microsoft Secure Boot keys via OVMF_CODE_4M.ms.fd).

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK_DIR="${GFL_QEMU_WORK_DIR:-$REPO_ROOT/tests/e2e-qemu/work}"
TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"

INTENT=""
ISO=""
PASSPHRASE_FILE=""
SECURE_BOOT=1
RAM_MB=4096
CPUS=1
DISK_SIZE="30G"
VNC_DISPLAY=":1"
SERIAL_LOG=""
TIMEOUT_SECS=0

usage() {
    cat <<'EOF'
Usage: run.sh --intent <intent.json> --iso <official.iso> [options]

Options:
  --intent <path>       UserIntent JSON fixture (required)
  --iso <path>          Official Ubuntu 26.04 LTS desktop ISO (required)
  --secrets-passphrase-file <path>
                        Optional passphrase file for sealing secrets.age (required if intent has Wi-Fi/target proxy)
  --secure-boot         Use OVMF Microsoft Secure Boot keys (default)
  --no-secure-boot      Use standard OVMF without Secure Boot enforcement
  --ram <MB>            Guest memory in MiB (default: 4096)
  --cpus <N>            Guest vCPUs (default: 1; safe for nested KVM + SMM)
  --disk-size <size>    Blank target disk size (default: 30G)
  --vnc <:N>            VNC display (default: :1 -> port 5901; pass "none" for nographic)
  --timeout <secs>      Optional hard timeout for CI runs (default: 0 = no timeout)
EOF
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
    --intent) INTENT=${2:-}; shift 2 ;;
    --iso) ISO=${2:-}; shift 2 ;;
    --secrets-passphrase-file) PASSPHRASE_FILE=${2:-}; shift 2 ;;
    --secure-boot) SECURE_BOOT=1; shift ;;
    --no-secure-boot) SECURE_BOOT=0; shift ;;
    --ram) RAM_MB=${2:-}; shift 2 ;;
    --cpus) CPUS=${2:-}; shift 2 ;;
    --disk-size) DISK_SIZE=${2:-}; shift 2 ;;
    --vnc) VNC_DISPLAY=${2:-}; shift 2 ;;
    --timeout) TIMEOUT_SECS=${2:-}; shift 2 ;;
    -h|--help) usage ;;
    *) echo "Unknown option: $1" >&2; usage ;;
    esac
done

if [ -z "$INTENT" ] || [ -z "$ISO" ]; then
    usage
fi
[ -f "$INTENT" ] || { echo "Intent not found: $INTENT" >&2; exit 1; }
[ -f "$ISO" ] || { echo "ISO not found: $ISO" >&2; exit 1; }

pick_first_existing() {
    local candidate
    for candidate in "$@"; do
        if [ -f "$candidate" ]; then
            printf '%s' "$candidate"
            return 0
        fi
    done
    return 1
}

if [ "$SECURE_BOOT" = 1 ]; then
    OVMF_CODE=$(pick_first_existing \
        /usr/share/OVMF/OVMF_CODE_4M.ms.fd \
        /usr/share/OVMF/OVMF_CODE.secboot.fd \
        /usr/share/edk2/ovmf/OVMF_CODE.secboot.fd \
        /usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd) || {
        echo "Missing Secure Boot OVMF_CODE firmware (install ovmf / edk2-ovmf)" >&2
        exit 1
    }
    OVMF_VARS_TMPL=$(pick_first_existing \
        /usr/share/OVMF/OVMF_VARS_4M.ms.fd \
        /usr/share/OVMF/OVMF_VARS.ms.fd \
        /usr/share/edk2/ovmf/OVMF_VARS.secboot.fd \
        /usr/share/edk2/x64/OVMF_VARS.4m.fd) || {
        echo "Missing Secure Boot OVMF_VARS template" >&2
        exit 1
    }
else
    OVMF_CODE=$(pick_first_existing \
        /usr/share/OVMF/OVMF_CODE_4M.fd \
        /usr/share/OVMF/OVMF_CODE.fd \
        /usr/share/edk2/ovmf/OVMF_CODE.fd \
        /usr/share/edk2/x64/OVMF_CODE.4m.fd) || {
        echo "Missing OVMF_CODE firmware (install ovmf / edk2-ovmf)" >&2
        exit 1
    }
    OVMF_VARS_TMPL=$(pick_first_existing \
        /usr/share/OVMF/OVMF_VARS_4M.fd \
        /usr/share/OVMF/OVMF_VARS.fd \
        /usr/share/edk2/ovmf/OVMF_VARS.fd \
        /usr/share/edk2/x64/OVMF_VARS.4m.fd) || {
        echo "Missing OVMF_VARS template" >&2
        exit 1
    }
fi

RUN_ID="$(basename "$INTENT" .json)-$(date +%Y%m%d-%H%M%S)"
RUN_DIR="$WORK_DIR/$RUN_ID"
mkdir -p "$RUN_DIR"

USB_IMG="$RUN_DIR/usb.img"
TARGET_QCOW2="$RUN_DIR/target.qcow2"
OVMF_VARS="$RUN_DIR/OVMF_VARS.fd"
SERIAL_LOG="$RUN_DIR/serial.log"

echo "==> Building static musl gfl-agent & GoForLinux CLI..."
cargo build --locked --manifest-path "$REPO_ROOT/Cargo.toml" -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl
cargo build --locked --manifest-path "$REPO_ROOT/Cargo.toml" -p gfl-cli --release

echo "==> Building pure-Rust GPT 3-Partition Raw ISO UEFI virtual USB..."
BUILD_ARGS=(
    build-virtual-usb
    --intent "$INTENT"
    --iso "$ISO"
    --out "$USB_IMG"
)
if [ -n "$PASSPHRASE_FILE" ]; then
    BUILD_ARGS+=(--secrets-passphrase-file "$PASSPHRASE_FILE")
fi
"$TARGET_DIR/release/gfl" "${BUILD_ARGS[@]}"

echo "==> Preparing blank ${DISK_SIZE} target disk and UEFI NVRAM..."
qemu-img create -q -f qcow2 "$TARGET_QCOW2" "$DISK_SIZE"
cp "$OVMF_VARS_TMPL" "$OVMF_VARS"

QEMU_ARGS=(
    -m "$RAM_MB"
    -smp "$CPUS"
)
if [ "$SECURE_BOOT" = 1 ]; then
    QEMU_ARGS+=(
        -machine "q35,smm=on"
        -global "driver=cfi.pflash01,property=secure,value=on"
    )
else
    QEMU_ARGS+=(-machine "q35")
fi
QEMU_ARGS+=(
    -drive "if=pflash,format=raw,unit=0,readonly=on,file=$OVMF_CODE"
    -drive "if=pflash,format=raw,unit=1,file=$OVMF_VARS"
    # Bootable USB stick (attached via xHCI USB controller, like a real flash drive)
    -device "qemu-xhci,id=xhci"
    -drive "id=gflusb,file=$USB_IMG,format=raw,if=none,readonly=on"
    -device "usb-storage,bus=xhci.0,drive=gflusb,bootindex=1"
    # Target internal NVMe/virtio disk
    -drive "id=target,file=$TARGET_QCOW2,format=qcow2,if=none"
    -device "virtio-blk-pci,drive=target,bootindex=2"
    -netdev "user,id=net0"
    -device "virtio-net-pci,netdev=net0"
    -serial "file:$SERIAL_LOG"
)

if [ -r /dev/kvm ] && [ -w /dev/kvm ]; then
    QEMU_ARGS+=(-enable-kvm -cpu host)
else
    echo "WARN: /dev/kvm unavailable; falling back to TCG software emulation" >&2
    QEMU_ARGS+=(-cpu qemu64)
fi

if [ "$VNC_DISPLAY" = "none" ]; then
    QEMU_ARGS+=(-display none)
else
    QEMU_ARGS+=(-display "vnc=$VNC_DISPLAY" -device virtio-vga)
    echo "==> VNC listening on $VNC_DISPLAY (serial log: $SERIAL_LOG)"
fi

echo "==> Launching QEMU (Secure Boot=$SECURE_BOOT)..."
if [ "$TIMEOUT_SECS" -gt 0 ]; then
    set +e
    timeout "$TIMEOUT_SECS" qemu-system-x86_64 "${QEMU_ARGS[@]}"
    rc=$?
    set -e
    if [ "$rc" -ne 0 ] && [ "$rc" -ne 124 ]; then
        echo "QEMU exited with error code $rc" >&2
        exit "$rc"
    fi
else
    qemu-system-x86_64 "${QEMU_ARGS[@]}"
fi
