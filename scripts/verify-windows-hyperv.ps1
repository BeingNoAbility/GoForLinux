<#
.SYNOPSIS
    Native Windows 11 MSVC + Hyper-V Gen 2 verification gate for GoForLinux.

.DESCRIPTION
    Verifies the actual shipped Windows x86_64-pc-windows-msvc release artifacts
    (static CRT, zero WebView2Loader.dll in standard + delay-load PE import tables,
    embedded Win32 manifest with asInvoker + Win10/11 supportedOS + ComCtl32 v6),
    runs full Windows Rust + Tauri + Frontend unit/lint gates, and optionally runs
    the live signed catalog check and Hyper-V Gen 2 Linux (GFL-*) native/L0/L1 gates.

.EXAMPLE
    .\scripts\verify-windows-hyperv.ps1
.EXAMPLE
    .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$SkipTests,
    [switch]$RunLiveCatalog,
    [switch]$RunLinuxHyperV,
    [string]$LinuxVmName = "GFL-Ubuntu-Dev",
    [string]$LinuxVmUser = "gfldev",
    [string]$LinuxVmIp = "",
    [string]$LinuxVmSshKey = ""
)

$ErrorActionPreference = "Stop"
if (Get-Variable -Name PSNativeCommandUseErrorActionPreference -ErrorAction SilentlyContinue) {
    $PSNativeCommandUseErrorActionPreference = $false
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

# Ensure standard toolchain directories are on PATH for non-interactive shells.
$extraPaths = @(
    (Join-Path $env:USERPROFILE ".cargo\bin"),
    "C:\Program Files\qemu",
    "C:\Program Files\7-Zip",
    "C:\Program Files\WinGet\Links"
)
foreach ($p in $extraPaths) {
    if ((Test-Path $p) -and ($env:PATH -notlike "*$p*")) {
        $env:PATH = "$p;$env:PATH"
    }
}

function Invoke-Step {
    param(
        [Parameter(Mandatory = $true)][string]$Title,
        [Parameter(Mandatory = $true)][scriptblock]$Action
    )
    Write-Host "`n================================================================" -ForegroundColor Cyan
    Write-Host "  $Title" -ForegroundColor Cyan
    Write-Host "================================================================" -ForegroundColor Cyan
    & $Action
}

function Assert-LastExit {
    param([Parameter(Mandatory = $true)][string]$Label)
    if ($LASTEXITCODE -ne 0) {
        throw "$Label failed with exit code $LASTEXITCODE"
    }
}

$AgentMuslBin = Join-Path $RepoRoot "target\x86_64-unknown-linux-musl\release-agent\gfl-agent"
$GflExe = Join-Path $RepoRoot "target\release\gfl.exe"
$HelperExe = Join-Path $RepoRoot "target\release\gfl-helper.exe"
$DesktopExe = Join-Path $RepoRoot "apps\desktop\src-tauri\target\release\goforlinux-desktop.exe"

if (-not $SkipBuild) {
    Invoke-Step "1/5 Build static musl gfl-agent, Desktop frontend & Release MSVC binaries" {
        Write-Host "[1a] Building static PIE musl gfl-agent..."
        & cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
        Assert-LastExit "cargo build gfl-agent (musl)"

        Write-Host "[1b] Materializing Tauri icons & building Desktop frontend..."
        & node apps/desktop/scripts/ensure-icons.mjs
        Assert-LastExit "ensure-icons.mjs"
        Push-Location (Join-Path $RepoRoot "apps\desktop\web")
        try {
            & npm run build:desktop
            Assert-LastExit "npm run build:desktop"
        } finally {
            Pop-Location
        }

        Write-Host "[1c] Building Release MSVC gfl.exe, gfl-helper.exe and goforlinux-desktop.exe..."
        $env:GFL_AGENT_BIN = $AgentMuslBin
        & cargo build --locked --release -p gfl-cli -p gfl-helper
        Assert-LastExit "cargo build --release gfl-cli gfl-helper"
        & cargo build --locked --release --manifest-path apps/desktop/src-tauri/Cargo.toml --features tauri/custom-protocol --bin goforlinux-desktop
        Assert-LastExit "cargo build --release goforlinux-desktop"
    }
}

Invoke-Step "2/5 Verify MSVC PE Imports (Standard + Delay-Load), Embedded Manifest & Hygiene" {
    if (-not (Test-Path $GflExe)) { throw "Missing Release CLI binary: $GflExe" }
    if (-not (Test-Path $HelperExe)) { throw "Missing Release Helper binary: $HelperExe" }
    if (-not (Test-Path $DesktopExe)) { throw "Missing Release Desktop binary: $DesktopExe" }

    & python -B scripts/check-windows-pe-imports.py $GflExe $HelperExe $DesktopExe
    Assert-LastExit "check-windows-pe-imports.py"

    # Verify embedded Win32 RT_MANIFEST carries asInvoker + Win10/11 supportedOS + ComCtl32 v6 + PerMonitorV2 + longPathAware.
    & python -B -c @"
import pathlib, sys
data = pathlib.Path(sys.argv[1]).read_bytes()
required = [
    b'level=\"asInvoker\"',
    b'{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}',
    b'Microsoft.Windows.Common-Controls',
    b'6.0.0.0',
    b'PerMonitorV2',
    b'longPathAware',
]
missing = [r.decode() for r in required if r not in data]
if missing:
    sys.exit(f'Embedded Win32 manifest missing required tokens: {missing}')
print(f'[OK] Embedded Win32 manifest verified (asInvoker + Win10/11 supportedOS + ComCtl32 v6 + PerMonitorV2 + longPathAware): {sys.argv[1]}')
"@ $DesktopExe
    Assert-LastExit "Win32 embedded manifest check"

    $pyScripts = @(Get-ChildItem -Path (Join-Path $RepoRoot "scripts") -Filter "*.py" | Select-Object -ExpandProperty FullName)
    & python -B -m py_compile @pyScripts
    Assert-LastExit "python py_compile scripts/*.py"

    & python -B scripts/check-code-hygiene.py
    Assert-LastExit "check-code-hygiene.py"
}

if (-not $SkipTests) {
    Invoke-Step "3/5 Run Windows MSVC Formatting, 4-Way Clippy, Rust/Tauri & Frontend Tests" {
        $env:GFL_AGENT_BIN = $AgentMuslBin

        & cargo fmt --all -- --check
        Assert-LastExit "cargo fmt (workspace)"
        & cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
        Assert-LastExit "cargo fmt (src-tauri)"

        & cargo clippy --locked --workspace --all-targets -- -D warnings
        Assert-LastExit "cargo clippy (workspace)"
        & cargo clippy --locked -p gfl-cli --features maintainer-tools --all-targets -- -D warnings
        Assert-LastExit "cargo clippy (maintainer-tools)"
        & cargo clippy --locked -p gfl-agent --target x86_64-unknown-linux-musl --all-targets -- -D warnings
        Assert-LastExit "cargo clippy (gfl-agent musl)"
        & cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
        Assert-LastExit "cargo clippy (src-tauri)"

        & cargo test --locked --workspace
        Assert-LastExit "cargo test (workspace)"
        & cargo test --locked -p gfl-cli --features maintainer-tools
        Assert-LastExit "cargo test (maintainer-tools)"
        & cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
        Assert-LastExit "cargo test (src-tauri)"

        Push-Location (Join-Path $RepoRoot "apps\desktop\web")
        try {
            & npm run typecheck
            Assert-LastExit "npm run typecheck"
            & npm test
            Assert-LastExit "npm test"
        } finally {
            Pop-Location
        }
    }
}

if ($RunLiveCatalog) {
    Invoke-Step "4/5 Run Live Signed Catalog, Upstream Checksum & Flathub OSTree Probe" {
        & $GflExe verify-catalog `
            --catalog (Join-Path $RepoRoot "catalog\catalog.v1.json") `
            --sig (Join-Path $RepoRoot "catalog\catalog.v1.json.minisig") `
            --live
        Assert-LastExit "gfl verify-catalog --live"
    }
}

if ($RunLinuxHyperV) {
    Invoke-Step "5/5 Run Hyper-V Gen 2 Linux ($LinuxVmName) Native Rust + L0 + L1 Container Gate" {
        if ($LinuxVmName -notlike "GFL-*") {
            throw "Safety red line: LinuxVmName '$LinuxVmName' MUST start with 'GFL-' (never touch non-GFL VMs)."
        }
        if (-not $LinuxVmSshKey) {
            $LinuxVmSshKey = Join-Path $env:USERPROFILE ".cache\goforlinux-e2e\hyperv\id_ed25519"
        }
        if (-not (Test-Path $LinuxVmSshKey)) {
            throw "SSH key not found: $LinuxVmSshKey"
        }

        $vm = Get-VM -Name $LinuxVmName -ErrorAction Stop
        if ($vm.State -ne "Running") {
            Write-Host "Starting Hyper-V VM '$LinuxVmName'..."
            Start-VM -Name $LinuxVmName
        }

        if (-not $LinuxVmIp) {
            $adapters = @(Get-VMNetworkAdapter -VMName $LinuxVmName)
            $macPatterns = @(
                $adapters |
                    Where-Object { $_.MacAddress -and $_.MacAddress.Length -eq 12 } |
                    ForEach-Object { ($_.MacAddress -replace '(.{2})(?=.)', '$1-').ToUpperInvariant() }
            )
            for ($i = 0; $i -lt 15; $i++) {
                $ips = @(
                    Get-VMNetworkAdapter -VMName $LinuxVmName |
                        Select-Object -ExpandProperty IPAddresses |
                        Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' }
                )
                if ($ips.Count -gt 0) {
                    $LinuxVmIp = $ips[0]
                    break
                }
                if ($macPatterns.Count -gt 0) {
                    $nbr = @(
                        Get-NetNeighbor -AddressFamily IPv4 -ErrorAction SilentlyContinue |
                            Where-Object { $_.LinkLayerAddress -and ($macPatterns -contains $_.LinkLayerAddress.ToUpperInvariant()) -and $_.State -ne 'Unreachable' }
                    )
                    if ($nbr.Count -gt 0) {
                        $LinuxVmIp = $nbr[0].IPAddress
                        break
                    }
                }
                Start-Sleep -Seconds 2
            }
        }
        if (-not $LinuxVmIp) {
            throw "Could not discover IPv4 address for Hyper-V VM '$LinuxVmName'"
        }
        Write-Host "Target Hyper-V Linux node: $LinuxVmUser@$LinuxVmIp"

        $sshOpts = @("-i", $LinuxVmSshKey, "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-o", "BatchMode=yes")
        $syncArchive = Join-Path $env:TEMP ("gfl-sync-" + [System.Diagnostics.Process]::GetCurrentProcess().Id + ".tar.gz")
        try {
            Write-Host "Syncing repository snapshot to $LinuxVmName..."
            & tar --exclude=".git" --exclude="target" --exclude="apps/desktop/src-tauri/target" --exclude="apps/desktop/web/node_modules" --exclude="apps/desktop/node_modules" --exclude="apps/desktop/web/dist" -czf $syncArchive .
            Assert-LastExit "tar archive repo"

            & ssh @sshOpts "$LinuxVmUser@$LinuxVmIp" "rm -rf ~/GoForLinux && mkdir -p ~/GoForLinux"
            Assert-LastExit "ssh prepare remote dir"
            & scp @sshOpts $syncArchive "${LinuxVmUser}@${LinuxVmIp}:/tmp/gfl-sync.tar.gz"
            Assert-LastExit "scp repo archive"
        } finally {
            if (Test-Path $syncArchive) { Remove-Item -Force $syncArchive -ErrorAction SilentlyContinue }
        }

        $remoteScript = @'
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/.cache/gfl-target"
mkdir -p "$CARGO_TARGET_DIR"
tar -xzf /tmp/gfl-sync.tar.gz -C ~/GoForLinux
rm -f /tmp/gfl-sync.tar.gz
cd ~/GoForLinux
find tests -type f -name '*.sh' -exec sed -i 's/\r$//' {} +
chmod +x tests/e2e-docker/*.sh tests/e2e-qemu/*.sh

cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
export GFL_AGENT_BIN="$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release-agent/gfl-agent"
if command -v file >/dev/null 2>&1; then
  file "$GFL_AGENT_BIN" | grep -qiE "statically linked|static-pie linked"
else
  python3 -c 'import pathlib, struct, sys; b = pathlib.Path(sys.argv[1]).read_bytes(); assert b[:4] == b"\x7fELF" and b[4] == 2; phoff, phent, phnum = struct.unpack_from("<Q", b, 32)[0], struct.unpack_from("<H", b, 54)[0], struct.unpack_from("<H", b, 56)[0]; assert all(struct.unpack_from("<I", b, phoff + i * phent)[0] != 3 for i in range(phnum)), "PT_INTERP found"' "$GFL_AGENT_BIN"
fi

shellcheck tests/e2e-docker/run-agent-tests.sh tests/e2e-qemu/run.sh
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked -p gfl-agent --target x86_64-unknown-linux-musl --all-targets -- -D warnings

mkdir -p apps/desktop/web/dist
[ -f apps/desktop/web/dist/index.html ] || printf '<!doctype html><title>GoForLinux</title>' >apps/desktop/web/dist/index.html
node apps/desktop/scripts/ensure-icons.mjs || true
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings

cargo test --locked --workspace
cargo test --locked -p gfl-cli --features maintainer-tools
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

cargo build --locked -p gfl-cli
python3 scripts/verify-upstream-contracts.py generated --gfl "$CARGO_TARGET_DIR/debug/gfl" --agent-bin "$GFL_AGENT_BIN"
./tests/e2e-docker/run-agent-tests.sh
'@
        $remoteScript | & ssh @sshOpts "$LinuxVmUser@$LinuxVmIp" "tr -d '\r' | bash -s"
        Assert-LastExit "Hyper-V Linux verification suite"
    }
}

Write-Host "`n[PASS] GoForLinux Windows MSVC + Hyper-V verification completed successfully." -ForegroundColor Green
