/**
 * Pure-frontend Offline Ventoy Auto-Install Bundle (`.zip`) generator for the Online Recipe Workshop.
 *
 * Lets Linux, macOS, Chromebook, and existing Ventoy USB owners customize a recipe in their browser,
 * hash their Linux password locally via 5,000-round `$6$` SHA-512 crypt, and download a ready-to-unzip
 * `GoForLinux-Ventoy-Bundle-<distro>--<slug>.zip` with zero backend server uploads.
 */

import type {
  ContainerRuntime,
  DistroFamily,
  DistroSpec,
  ExperienceConfig,
  LocalizationConfig,
  ProxyConfig,
  RemoteCatalog,
  SoftwareSelection,
  WifiConfig,
} from "../types/gfl.ts";
import { encodeRecipeShareHash, validateRecipe } from "./recipe.ts";
import { sha512Crypt } from "./sha512Crypt.ts";
import {
  RESERVED_USERNAMES,
  hasControlChars,
  isValidDotfilesRepoUrl,
  isValidHostname,
  isValidKeyboardVariant,
  isValidNoProxy,
  isValidProxyUrl,
  isValidSshPublicKey,
  isValidUsernameFormat,
  isValidWpaPassphrase,
  utf8ByteLength,
} from "./validation.ts";

export interface ZipFileEntry {
  path: string;
  data: Uint8Array;
}

export interface DirectPkgSpec {
  id: string;
  url: string;
}

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[i] = c >>> 0;
  }
  return table;
})();

export function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) {
    c = CRC32_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

/**
 * Build a spec-compliant PKZIP (`STORE`, UTF-8 bit 11) archive in memory.
 */
export function buildZipArchive(entries: ZipFileEntry[]): Uint8Array {
  const enc = new TextEncoder();
  const localChunks: Uint8Array[] = [];
  const centralChunks: Uint8Array[] = [];
  let offset = 0;

  // Fixed deterministic DOS timestamp (2026-01-01 00:00:00) for clean reproducibility
  const dosTime = 0x0000;
  const dosDate = ((2026 - 1980) << 9) | (1 << 5) | 1;

  for (const entry of entries) {
    const cleanPath = entry.path.replace(/^\/+/, "");
    const nameBytes = enc.encode(cleanPath);
    const data = entry.data;
    const sum = crc32(data);

    const local = new Uint8Array(30 + nameBytes.length + data.length);
    const lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true); // Local file header signature
    lv.setUint16(4, 20, true); // Version needed (2.0)
    lv.setUint16(6, 0x0800, true); // Bit 11: UTF-8 filename
    lv.setUint16(8, 0, true); // Compression method 0 = STORE
    lv.setUint16(10, dosTime, true);
    lv.setUint16(12, dosDate, true);
    lv.setUint32(14, sum, true);
    lv.setUint32(18, data.length, true);
    lv.setUint32(22, data.length, true);
    lv.setUint16(26, nameBytes.length, true);
    lv.setUint16(28, 0, true);
    local.set(nameBytes, 30);
    local.set(data, 30 + nameBytes.length);
    localChunks.push(local);

    const central = new Uint8Array(46 + nameBytes.length);
    const cv = new DataView(central.buffer);
    cv.setUint32(0, 0x02014b50, true); // Central directory header signature
    cv.setUint16(4, 0x0314, true); // Unix + v2.0
    cv.setUint16(6, 20, true);
    cv.setUint16(8, 0x0800, true); // UTF-8
    cv.setUint16(10, 0, true); // STORE
    cv.setUint16(12, dosTime, true);
    cv.setUint16(14, dosDate, true);
    cv.setUint32(16, sum, true);
    cv.setUint32(20, data.length, true);
    cv.setUint32(24, data.length, true);
    cv.setUint16(28, nameBytes.length, true);
    cv.setUint16(30, 0, true);
    cv.setUint16(32, 0, true);
    cv.setUint16(34, 0, true);
    cv.setUint16(36, 0, true);
    cv.setUint32(38, (0o100644 << 16) >>> 0, true);
    cv.setUint32(42, offset, true);
    central.set(nameBytes, 46);
    centralChunks.push(central);

    offset += local.length;
  }

  let centralSize = 0;
  for (const c of centralChunks) centralSize += c.length;

  const eocd = new Uint8Array(22);
  const ev = new DataView(eocd.buffer);
  ev.setUint32(0, 0x06054b50, true);
  ev.setUint16(4, 0, true);
  ev.setUint16(6, 0, true);
  ev.setUint16(8, entries.length, true);
  ev.setUint16(10, entries.length, true);
  ev.setUint32(12, centralSize, true);
  ev.setUint32(16, offset, true);
  ev.setUint16(20, 0, true);

  const out = new Uint8Array(offset + centralSize + 22);
  let pos = 0;
  for (const l of localChunks) {
    out.set(l, pos);
    pos += l.length;
  }
  for (const c of centralChunks) {
    out.set(c, pos);
    pos += c.length;
  }
  out.set(eocd, pos);
  return out;
}

const FEDORA_VENTOY_DRACUT_HOOK = `#!/bin/sh
# GoForLinux Ventoy Kickstart Bridge for Fedora Live & Bazzite Anaconda (dracut pre-pivot)
if [ -s /ventoy/autoinstall ] && [ -d /sysroot/usr/share/anaconda ]; then
  if [ ! -s /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks ] && [ -s /sysroot/usr/share/anaconda/interactive-defaults.ks ]; then
    cp /sysroot/usr/share/anaconda/interactive-defaults.ks /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks 2>/dev/null || true
    chmod 0644 /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks 2>/dev/null || true
  fi
  if [ -x /sysroot/usr/bin/liveinst ]; then
    cp /ventoy/autoinstall /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    chmod 0644 /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    mkdir -p /sysroot/etc/xdg/autostart 2>/dev/null || true
    cat >/sysroot/etc/xdg/autostart/goforlinux-ventoy-liveinst.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=GoForLinux Preconfigured Installer
Exec=/usr/bin/liveinst
Terminal=false
X-GNOME-Autostart-enabled=true
X-KDE-autostart-after=panel
EOF
    chmod 0644 /sysroot/etc/xdg/autostart/goforlinux-ventoy-liveinst.desktop 2>/dev/null || true
  elif [ -f /sysroot/usr/share/anaconda/interactive-defaults.ks ]; then
    # Anaconda inst.stage2 ISO (e.g. Bazzite): Ventoy passes inst.ks=/ventoy/autoinstall;
    # neutralize interactive-defaults.ks so Anaconda does not execute upstream ostreecontainer/%post twice.
    : >/sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
    chmod 0644 /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
  fi
fi
`;

function writeOctalTarField(
  buf: Uint8Array,
  offset: number,
  len: number,
  val: number,
): void {
  const oct = val.toString(8).padStart(len - 1, "0");
  for (let i = 0; i < oct.length && i < len - 1; i++) {
    buf[offset + i] = oct.charCodeAt(i);
  }
  buf[offset + len - 1] = 0;
}

async function gzipBytes(raw: Uint8Array): Promise<Uint8Array> {
  const cs = new CompressionStream("gzip");
  const writer = cs.writable.getWriter();
  await writer.write(raw as unknown as BufferSource);
  await writer.close();
  const ab = await new Response(cs.readable).arrayBuffer();
  return new Uint8Array(ab);
}

/**
 * Build a minimal POSIX ustar `.tar.gz` containing Fedora's dracut pre-pivot Ventoy liveinst/stage2 bridge.
 */
async function buildFedoraVentoyBridgeTarGz(): Promise<Uint8Array> {
  const enc = new TextEncoder();
  const pathBytes = enc.encode(
    "usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh",
  );
  const body = enc.encode(FEDORA_VENTOY_DRACUT_HOOK);
  const bodyBlocks = Math.ceil(body.length / 512) * 512;
  const tar = new Uint8Array(512 + bodyBlocks + 1024); // header + body + 2 zero EOF blocks

  tar.set(pathBytes, 0);
  writeOctalTarField(tar, 100, 8, 0o755);
  writeOctalTarField(tar, 108, 8, 0);
  writeOctalTarField(tar, 116, 8, 0);
  writeOctalTarField(tar, 124, 12, body.length);
  writeOctalTarField(tar, 136, 12, 1735689600);
  for (let i = 148; i < 156; i++) tar[i] = 0x20;
  tar[156] = "0".charCodeAt(0); // Regular file
  tar.set(enc.encode("ustar\0"), 257);
  tar.set(enc.encode("00"), 263);

  let chksum = 0;
  for (let i = 0; i < 512; i++) chksum += tar[i];
  const chkOct = chksum.toString(8).padStart(6, "0");
  for (let i = 0; i < 6; i++) tar[148 + i] = chkOct.charCodeAt(i);
  tar[154] = 0;
  tar[155] = 0x20;

  tar.set(body, 512);
  return gzipBytes(tar);
}

export function computeVentoyProfileSlug(
  username: string,
  hostname: string,
): string {
  const clean = (s: string) =>
    s
      .replace(/[A-Z]/g, (c) => c.toLowerCase())
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "");
  const u = clean(username) || "profile";
  const h = clean(hostname);
  const defaults = new Set([`${u}-pc`, `${u}-linux`, `${u}-linux-pc`, u]);
  const combined =
    !h || defaults.has(h)
      ? u
      : h.startsWith(`${u}-`)
        ? `${u}-${h.slice(u.length + 1)}`
        : `${u}-${h}`;
  return combined.slice(0, 36).replace(/-+$/g, "") || "profile";
}

function shellSingleQuote(s: string): string {
  return `'${s.replace(/'/g, `'\\''`)}'`;
}

export function pickBestMirrorUrl(
  catalog: RemoteCatalog,
  poolId: string | null | undefined,
  region: string,
): string | null {
  if (!poolId) return null;
  const pool = catalog.mirror_pools[poolId];
  if (!pool) return null;
  const regional = pool.mirrors.find((m) => m.regions.includes(region));
  const official = pool.mirrors.find((m) => m.official);
  return (regional ?? official ?? pool.mirrors[0])?.base_url ?? null;
}

export function collectSelectedSoftware(
  catalog: RemoteCatalog,
  distro: DistroSpec,
  software: SoftwareSelection,
): {
  aptPkgs: string[];
  dnfPkgs: string[];
  dnfNeedsRpmfusion: boolean;
  enablesGamingReady: boolean;
  directDebUrls: DirectPkgSpec[];
  directRpmUrls: DirectPkgSpec[];
  flatpakIds: string[];
} {
  const isAtomic = distro.adapter === "fedora-atomic-v1";
  const curatedOrdered: string[] = [];
  const presetAndUserFlatpaks: string[] = [];
  let enablesGamingReady = false;

  for (const pid of software.preset_ids) {
    const preset = catalog.curated_presets.find((p) => p.id === pid);
    if (preset) {
      if (preset.enables_gaming_ready) enablesGamingReady = true;
      for (const cid of preset.curated_ids) curatedOrdered.push(cid);
      for (const fid of preset.flatpak_ids) presetAndUserFlatpaks.push(fid);
    }
  }
  for (const cid of software.curated_ids) curatedOrdered.push(cid);
  for (const fid of software.flatpak_ids) presetAndUserFlatpaks.push(fid);

  const seenCurated = new Set<string>();
  const aptSet = new Set<string>();
  const dnfSet = new Set<string>();
  let dnfNeedsRpmfusion = false;
  const directDebMap = new Map<string, string>();
  const directRpmMap = new Map<string, string>();
  const atomicMappedFlatpaks: string[] = [];
  const nativeFlatpakApps: string[] = [];

  for (const cid of curatedOrdered) {
    if (seenCurated.has(cid)) continue;
    seenCurated.add(cid);

    const app = catalog.curated_apps.find((a) => a.id === cid);
    if (!app) continue;
    const inst = app.installers[distro.family] as
      | {
          kind?: string;
          packages?: string[];
          app_id?: string;
          url?: string;
          needs_rpmfusion?: boolean;
        }
      | undefined;
    if (!inst) continue;

    if (inst.kind === "flatpak" && typeof inst.app_id === "string") {
      nativeFlatpakApps.push(inst.app_id);
      continue;
    }

    if (isAtomic) {
      if (cid === "steam") {
        enablesGamingReady = true;
      } else if (cid === "chrome") {
        atomicMappedFlatpaks.push("com.google.Chrome");
      } else if (cid === "vscode") {
        atomicMappedFlatpaks.push("com.visualstudio.code");
      } else if (cid === "wechat") {
        atomicMappedFlatpaks.push("com.tencent.WeChat");
      }
      continue;
    }

    if (inst.kind === "apt" && Array.isArray(inst.packages)) {
      for (const pkg of inst.packages) aptSet.add(pkg);
    } else if (inst.kind === "dnf" && Array.isArray(inst.packages)) {
      for (const pkg of inst.packages) dnfSet.add(pkg);
      if (inst.needs_rpmfusion) dnfNeedsRpmfusion = true;
    } else if (
      inst.kind === "direct_deb" &&
      typeof inst.url === "string" &&
      inst.url.startsWith("https://")
    ) {
      directDebMap.set(cid, inst.url);
    } else if (
      inst.kind === "direct_rpm" &&
      typeof inst.url === "string" &&
      inst.url.startsWith("https://")
    ) {
      directRpmMap.set(cid, inst.url);
    }
  }

  // Exact ordering matching `RemoteCatalog::resolve_software_for_distro`:
  // - On `fedora-atomic-v1`: mapped native curated apps (`chrome`/`vscode`/`wechat`) come first,
  //   followed by `preset.flatpak_ids` + `software.flatpak_ids` + `AppInstaller::Flatpak` curated apps.
  // - On Ubuntu/Fedora: `preset.flatpak_ids` + `software.flatpak_ids` + `AppInstaller::Flatpak` curated apps.
  const fpSet = new Set<string>();
  if (isAtomic) {
    for (const fid of atomicMappedFlatpaks) fpSet.add(fid);
  }
  for (const fid of presetAndUserFlatpaks) fpSet.add(fid);
  for (const fid of nativeFlatpakApps) fpSet.add(fid);

  return {
    aptPkgs: [...aptSet],
    dnfPkgs: [...dnfSet],
    dnfNeedsRpmfusion,
    enablesGamingReady,
    directDebUrls: [...directDebMap.entries()].map(([id, url]) => ({
      id,
      url,
    })),
    directRpmUrls: [...directRpmMap.entries()].map(([id, url]) => ({
      id,
      url,
    })),
    flatpakIds: [...fpSet],
  };
}

function buildNmWifiKeyfile(wifi: WifiConfig): string {
  const enc = new TextEncoder();
  const ssidBytes = enc.encode(wifi.ssid);
  const needsByteList =
    /^[0-9;]+$/.test(wifi.ssid) ||
    wifi.ssid.trim() !== wifi.ssid ||
    hasControlChars(wifi.ssid);
  const ssidLine = needsByteList
    ? `ssid=${Array.from(ssidBytes).join(";")};`
    : `ssid=${wifi.ssid.replace(/\\/g, "\\\\")}`;

  const sec = wifi.security ?? (wifi.psk ? "wpa_psk" : "open");
  const lines = [
    "[connection]",
    "id=GoForLinux-WiFi",
    "type=wifi",
    "autoconnect=true",
    "",
    "[wifi]",
    "mode=infrastructure",
    ssidLine,
    ...(wifi.hidden ? ["hidden=true"] : []),
  ];
  if (sec !== "open" && wifi.psk) {
    lines.push(
      "",
      "[wifi-security]",
      `key-mgmt=${sec === "wpa3_sae" ? "sae" : "wpa-psk"}`,
      `psk=${wifi.psk.replace(/\\/g, "\\\\")}`,
    );
  }
  lines.push(
    "",
    "[ipv4]",
    "method=auto",
    "",
    "[ipv6]",
    "addr-gen-mode=default",
    "method=auto",
    "",
  );
  return lines.join("\n");
}

function buildFirstbootProvisionScript(params: {
  family: DistroFamily;
  isAtomic: boolean;
  distroVersion: string;
  username: string;
  autoLogin: boolean;
  region: string;
  keyboardLayout: string;
  keyboardVariant: string | null;
  experience: ExperienceConfig;
  containerRuntime: ContainerRuntime;
  pkgMirror: string | null;
  rpmfusionMirror: string | null;
  flathubMirror: string | null;
  aptPkgs: string[];
  dnfPkgs: string[];
  dnfNeedsRpmfusion: boolean;
  directDebUrls: DirectPkgSpec[];
  directRpmUrls: DirectPkgSpec[];
  flatpakIds: string[];
  wifi: WifiConfig | null;
  proxy: ProxyConfig | null;
  sshAuthorizedKeys: string[];
  enableSshServer: boolean;
  shareUrl: string;
}): string {
  const {
    family,
    isAtomic,
    distroVersion,
    username,
    autoLogin,
    region,
    keyboardLayout,
    keyboardVariant,
    experience,
    containerRuntime,
    pkgMirror,
    rpmfusionMirror,
    flathubMirror,
    aptPkgs,
    dnfPkgs,
    dnfNeedsRpmfusion,
    directDebUrls,
    directRpmUrls,
    flatpakIds,
    wifi,
    proxy,
    sshAuthorizedKeys,
    enableSshServer,
    shareUrl,
  } = params;

  const extraApt: string[] = [...aptPkgs];
  const extraDnf: string[] = [...dnfPkgs];
  const fedVer = /^\d+$/.test(distroVersion.trim())
    ? distroVersion.trim()
    : "45";

  const needsSteamUbuntu =
    !isAtomic &&
    family === "ubuntu" &&
    extraApt.some((p) => p === "steam" || p === "steam-installer");
  const needsI386Ubuntu =
    !isAtomic &&
    family === "ubuntu" &&
    (needsSteamUbuntu || experience.gaming_ready);
  const needsRpmFusionFedora =
    !isAtomic &&
    family === "fedora" &&
    (dnfNeedsRpmfusion ||
      experience.multimedia_codecs ||
      experience.gaming_ready ||
      experience.auto_gpu_driver);

  if (!isAtomic) {
    if (experience.cjk_font_tuning) {
      if (family === "ubuntu") extraApt.push("fonts-noto-cjk");
      else
        extraDnf.push(
          "google-noto-sans-cjk-fonts",
          "google-noto-serif-cjk-fonts",
        );
    }
    if (experience.ime_preset === "pinyin") {
      if (family === "ubuntu") extraApt.push("ibus", "ibus-libpinyin", "dconf-cli");
      else
        extraDnf.push(
          "fcitx5",
          "fcitx5-autostart",
          "fcitx5-configtool",
          "kcm-fcitx5",
          "fcitx5-qt",
          "fcitx5-gtk",
          "fcitx5-chinese-addons",
        );
    } else if (experience.ime_preset === "mozc") {
      if (family === "ubuntu") extraApt.push("ibus", "ibus-mozc", "dconf-cli");
      else
        extraDnf.push(
          "fcitx5",
          "fcitx5-autostart",
          "fcitx5-configtool",
          "kcm-fcitx5",
          "fcitx5-qt",
          "fcitx5-gtk",
          "fcitx5-mozc",
        );
    } else if (experience.ime_preset === "hangul") {
      if (family === "ubuntu") extraApt.push("ibus", "ibus-hangul", "dconf-cli");
      else
        extraDnf.push(
          "fcitx5",
          "fcitx5-autostart",
          "fcitx5-configtool",
          "kcm-fcitx5",
          "fcitx5-qt",
          "fcitx5-gtk",
          "fcitx5-hangul",
        );
    }
    if (
      family === "ubuntu" &&
      (experience.windows_like_desktop || experience.gaming_ready)
    ) {
      extraApt.push("dconf-cli");
    }
    if (experience.multimedia_codecs && family === "ubuntu") {
      extraApt.push("ubuntu-restricted-addons", "libavcodec-extra", "gstreamer1.0-vaapi");
    }
    if (experience.gaming_ready) {
      if (family === "ubuntu") {
        extraApt.push(
          "gamemode",
          "mesa-vulkan-drivers",
          "mesa-vulkan-drivers:i386",
          "libvulkan1:i386",
          "mangohud",
          "steam-devices",
        );
      } else {
        extraDnf.push(
          "gamemode",
          "mangohud",
          "vulkan-loader.i686",
          "mesa-vulkan-drivers.i686",
          "steam-devices",
        );
      }
    }
    if (experience.dev_toolchain) {
      if (family === "ubuntu") {
        extraApt.push(
          "build-essential",
          "git",
          "curl",
          "wget",
          "cmake",
          "pkg-config",
          "python3-venv",
          "python3-pip",
          "ripgrep",
          "tmux",
          "fonts-jetbrains-mono",
        );
      } else {
        extraDnf.push(
          "gcc",
          "gcc-c++",
          "make",
          "git",
          "curl",
          "wget",
          "cmake",
          "pkgconf-pkg-config",
          "python3-pip",
          "ripgrep",
          "tmux",
          "jetbrains-mono-fonts-all",
        );
      }
    }
    if (containerRuntime === "podman_rootless") {
      if (family === "ubuntu") extraApt.push("podman", "uidmap", "slirp4netns");
      else extraDnf.push("podman", "shadow-utils", "slirp4netns");
    } else if (containerRuntime === "docker") {
      if (family === "ubuntu") extraApt.push("docker.io", "docker-compose-v2");
      else extraDnf.push("moby-engine", "docker-compose");
    }
    if (enableSshServer) {
      if (family === "ubuntu") extraApt.push("openssh-server");
      else extraDnf.push("openssh-server");
    }
    if (directDebUrls.length > 0 || directRpmUrls.length > 0) {
      if (family === "ubuntu") extraApt.push("curl", "ca-certificates");
      else extraDnf.push("curl", "ca-certificates");
    }
    if (flatpakIds.length > 0) {
      if (family === "ubuntu") extraApt.push("flatpak");
      else extraDnf.push("flatpak");
    }
  }

  const lines: string[] = [
    "#!/usr/bin/env bash",
    "set -uo pipefail",
    "umask 022",
    "LOG=/var/log/goforlinux-ventoy-firstboot.log",
    "touch \"$LOG\" && chmod 0600 \"$LOG\" 2>/dev/null || true",
    "exec >>\"$LOG\" 2>&1",
    `GFL_USER=${shellSingleQuote(username)}`,
    `GFL_ATOMIC=${isAtomic ? "1" : "0"}`,
    `GFL_SHARE_URL=${shellSingleQuote(shareUrl)}`,
    "UHOME=$(getent passwd \"$GFL_USER\" | cut -d: -f6)",
    "timedatectl set-local-rtc 1 --adjust-system-clock 2>/dev/null || true",
  ];

  // 1. Optional pre-configured Wi-Fi profile (0600 root-only NetworkManager keyfile)
  if (wifi && wifi.ssid.trim().length > 0) {
    const nmB64 = toBase64(buildNmWifiKeyfile(wifi));
    lines.push(
      "mkdir -p /etc/NetworkManager/system-connections",
      "install -m 0600 /dev/null /etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection",
      `printf '%s' '${nmB64}' | base64 -d >/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection`,
      "chmod 0600 /etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection",
      "nmcli connection reload 2>/dev/null || true",
    );
  }

  // 2. Optional manual proxy configuration (isolates credentials to 0600 root-only drop-ins)
  const httpProxy =
    proxy?.mode === "manual" ? proxy.http_url?.trim() || null : null;
  const httpsProxy =
    proxy?.mode === "manual"
      ? proxy.https_url?.trim() || httpProxy
      : null;
  const noProxy =
    proxy?.mode === "manual"
      ? proxy.no_proxy.trim() || "localhost,127.0.0.1,::1"
      : "";
  if (httpProxy || httpsProxy) {
    const effHttp = httpProxy ?? httpsProxy!;
    const effHttps = httpsProxy ?? httpProxy!;
    lines.push(
      `export HTTP_PROXY=${shellSingleQuote(effHttp)} http_proxy=${shellSingleQuote(effHttp)}`,
      `export HTTPS_PROXY=${shellSingleQuote(effHttps)} https_proxy=${shellSingleQuote(effHttps)}`,
      `export NO_PROXY=${shellSingleQuote(noProxy)} no_proxy=${shellSingleQuote(noProxy)}`,
    );
    if (!isAtomic && family === "ubuntu") {
      const aptHttp = effHttp.replace(/^socks5:\/\//, "socks5h://");
      const aptHttps = effHttps.replace(/^socks5:\/\//, "socks5h://");
      lines.push(
        "install -m 0600 /dev/null /etc/apt/apt.conf.d/95goforlinux-proxy",
        `printf 'Acquire::http::Proxy "%s";\\nAcquire::https::Proxy "%s";\\n' ${shellSingleQuote(aptHttp)} ${shellSingleQuote(aptHttps)} >/etc/apt/apt.conf.d/95goforlinux-proxy`,
      );
    } else if (!isAtomic && family === "fedora") {
      lines.push(
        "mkdir -p /etc/dnf/libdnf5.conf.d",
        "install -m 0600 /dev/null /etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf",
        `printf '[main]\\nproxy=%s\\n' ${shellSingleQuote(effHttps)} >/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf`,
      );
    } else if (isAtomic && !effHttps.includes("@") && !effHttp.includes("@")) {
      lines.push(
        "mkdir -p /etc/environment.d",
        `printf 'HTTPS_PROXY=%s\\nhttps_proxy=%s\\nHTTP_PROXY=%s\\nhttp_proxy=%s\\nNO_PROXY=%s\\nno_proxy=%s\\n' ${shellSingleQuote(effHttps)} ${shellSingleQuote(effHttps)} ${shellSingleQuote(effHttp)} ${shellSingleQuote(effHttp)} ${shellSingleQuote(noProxy)} ${shellSingleQuote(noProxy)} >/etc/environment.d/95-goforlinux-proxy.conf`,
        "chmod 0644 /etc/environment.d/95-goforlinux-proxy.conf 2>/dev/null || true",
      );
    }
  }

  // 3. Offline-safe SSH authorized_keys & automatic login & gaming sysctl
  if (sshAuthorizedKeys.length > 0) {
    const keysB64 = toBase64(sshAuthorizedKeys.join("\n") + "\n");
    lines.push(
      "if [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ]; then",
      "  install -d -m 0700 -o \"$GFL_USER\" \"$UHOME/.ssh\"",
      "  install -m 0600 -o \"$GFL_USER\" /dev/null \"$UHOME/.ssh/authorized_keys\"",
      `  printf '%s' '${keysB64}' | base64 -d >"$UHOME/.ssh/authorized_keys"`,
      "  chown -R \"$GFL_USER:\" \"$UHOME/.ssh\" && chmod 0700 \"$UHOME/.ssh\" && chmod 0600 \"$UHOME/.ssh/authorized_keys\"",
      "  command -v restorecon >/dev/null 2>&1 && restorecon -RF \"$UHOME/.ssh\" 2>/dev/null || true",
      "fi",
    );
    if (enableSshServer) {
      lines.push(
        "mkdir -p /etc/ssh/sshd_config.d",
        "printf 'PasswordAuthentication no\\nKbdInteractiveAuthentication no\\nPermitRootLogin no\\n' >/etc/ssh/sshd_config.d/50-goforlinux.conf",
        "chmod 0644 /etc/ssh/sshd_config.d/50-goforlinux.conf",
      );
    }
  }

  if (autoLogin) {
    if (family === "ubuntu") {
      lines.push(
        "mkdir -p /etc/gdm3",
        "[ -f /etc/gdm3/custom.conf ] || printf '[daemon]\\n' >/etc/gdm3/custom.conf",
        "grep -q '^\\[daemon\\]' /etc/gdm3/custom.conf || printf '[daemon]\\n' >>/etc/gdm3/custom.conf",
        "sed -i '/^AutomaticLogin\\(Enable\\)\\?=/d' /etc/gdm3/custom.conf",
        "sed -i \"/^\\[daemon\\]/a AutomaticLoginEnable=true\\nAutomaticLogin=${GFL_USER}\" /etc/gdm3/custom.conf",
      );
    } else {
      lines.push(
        "mkdir -p /etc/sddm.conf.d",
        "printf '[Autologin]\\nUser=%s\\nSession=plasma\\n' \"$GFL_USER\" >/etc/sddm.conf.d/50-goforlinux-autologin.conf",
        "if command -v plasmalogin >/dev/null 2>&1 || [ -e /usr/lib/systemd/system/plasmalogin.service ] || [ -d /etc/plasmalogin.conf.d ]; then",
        "  mkdir -p /etc/plasmalogin.conf.d",
        "  printf '[Autologin]\\nUser=%s\\nSession=plasma\\n' \"$GFL_USER\" >/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf",
        "fi",
      );
    }
  }

  if (experience.gaming_ready) {
    lines.push(
      "mkdir -p /etc/sysctl.d && printf 'vm.max_map_count = 2147483642\\n' >/etc/sysctl.d/99-goforlinux-gaming.conf",
      "sysctl --system 2>/dev/null || true",
    );
  }

  lines.push(
    "if command -v nm-online >/dev/null 2>&1; then nm-online -q -t 25 || true; fi",
  );

  // 4. Native package managers, RPM Fusion, GPU drivers, codecs & direct .deb/.rpm packages
  if (!isAtomic) {
    if (family === "ubuntu") {
      if (needsI386Ubuntu) {
        lines.push(
          "dpkg --print-foreign-architectures | grep -qx i386 || dpkg --add-architecture i386 || true",
        );
      }
      if (needsSteamUbuntu) {
        lines.push(
          "for owner in steam steam-installer; do",
          "  printf '%s steam/question select I AGREE\\n%s steam/license note \\n' \"$owner\" \"$owner\" | debconf-set-selections 2>/dev/null || true",
          "done",
        );
      }
      lines.push("DEBIAN_FRONTEND=noninteractive apt-get update -y || true");
      if (experience.auto_gpu_driver) {
        lines.push(
          "if lspci 2>/dev/null | grep -qi nvidia; then DEBIAN_FRONTEND=noninteractive apt-get install -y ubuntu-drivers-common && ubuntu-drivers install || true; fi",
        );
      }
      const uniqueApt = [...new Set(extraApt)];
      if (uniqueApt.length > 0) {
        const quoted = uniqueApt.map(shellSingleQuote).join(" ");
        lines.push(
          `if ! DEBIAN_FRONTEND=noninteractive apt-get install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold ${quoted}; then`,
          `  for p in ${quoted}; do DEBIAN_FRONTEND=noninteractive apt-get install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$p" || true; done`,
          "fi",
        );
      }
      if (directDebUrls.length > 0) {
        lines.push(
          "TMP_PKG_DIR=$(mktemp -d /tmp/gfl-direct-deb.XXXXXX)",
          "chmod 0755 \"$TMP_PKG_DIR\" 2>/dev/null || true",
        );
        directDebUrls.forEach((spec, idx) => {
          lines.push(
            `DEB_FILE="$TMP_PKG_DIR/pkg-${idx}.deb"`,
            `if curl -fL --retry 3 --connect-timeout 15 --max-time 300 -o "$DEB_FILE" ${shellSingleQuote(spec.url)} && [ "$(head -c 7 "$DEB_FILE" 2>/dev/null || true)" = "!<arch>" ]; then`,
            "  chmod 0644 \"$DEB_FILE\"",
            "  DEBIAN_FRONTEND=noninteractive apt-get install -y \"$DEB_FILE\" || true",
            "fi",
            "rm -f \"$DEB_FILE\"",
          );
        });
        lines.push("rm -rf \"$TMP_PKG_DIR\"");
      }
    } else {
      // Fedora KDE (`!isAtomic`)
      if (pkgMirror && region !== "global") {
        const cleanMirror = pkgMirror.replace(/\/+$/, "");
        lines.push(
          "mkdir -p /etc/dnf/repos.override.d",
          "cat >/etc/dnf/repos.override.d/80-goforlinux.repo <<'EOF'",
          "# Managed by GoForLinux. Delete to restore Fedora MirrorManager defaults.",
          "[fedora]",
          "metalink=",
          `baseurl=${cleanMirror}/releases/$releasever/Everything/$basearch/os/`,
          "",
          "[updates]",
          "metalink=",
          `baseurl=${cleanMirror}/updates/$releasever/Everything/$basearch/`,
          "EOF",
          "if ! dnf -y makecache; then rm -f /etc/dnf/repos.override.d/80-goforlinux.repo && dnf -y makecache || true; fi",
        );
      }

      if (needsRpmFusionFedora) {
        const rfCandidates = [
          ...(rpmfusionMirror ? [rpmfusionMirror.replace(/\/+$/, "")] : []),
          "https://download1.rpmfusion.org",
        ];
        const uniqueRf = [...new Set(rfCandidates)]
          .map(shellSingleQuote)
          .join(" ");
        lines.push(
          "if ! rpm -q rpmfusion-free-release rpmfusion-nonfree-release >/dev/null 2>&1; then",
          `  RF_VER=${shellSingleQuote(fedVer)}`,
          "  RF_GPG_DIR=/usr/share/distribution-gpg-keys/rpmfusion",
          "  if [ -f \"$RF_GPG_DIR/RPM-GPG-KEY-rpmfusion-free-fedora-$RF_VER\" ] && [ -f \"$RF_GPG_DIR/RPM-GPG-KEY-rpmfusion-nonfree-fedora-$RF_VER\" ] && command -v rpmkeys >/dev/null 2>&1; then",
          "    rpmkeys --import \"$RF_GPG_DIR/RPM-GPG-KEY-rpmfusion-free-fedora-$RF_VER\" \"$RF_GPG_DIR/RPM-GPG-KEY-rpmfusion-nonfree-fedora-$RF_VER\" || true",
          "  fi",
          "  RF_TMP=$(mktemp -d /tmp/gfl-rf.XXXXXX)",
          `  for rf_base in ${uniqueRf}; do`,
          "    if curl -fL --retry 2 --connect-timeout 15 --max-time 120 -o \"$RF_TMP/free.rpm\" \"$rf_base/free/fedora/rpmfusion-free-release-$RF_VER.noarch.rpm\" && \\",
          "       curl -fL --retry 2 --connect-timeout 15 --max-time 120 -o \"$RF_TMP/nonfree.rpm\" \"$rf_base/nonfree/fedora/rpmfusion-nonfree-release-$RF_VER.noarch.rpm\" && \\",
          "       dnf -y install \"$RF_TMP/free.rpm\" \"$RF_TMP/nonfree.rpm\"; then",
          "      dnf -y makecache || true",
          "      break",
          "    fi",
          "  done",
          "  rm -rf \"$RF_TMP\"",
          "fi",
        );
      }

      if (experience.multimedia_codecs) {
        lines.push(
          "dnf -y swap ffmpeg-free ffmpeg --allowerasing || true",
          "dnf -y group install --with-optional multimedia --setopt=install_weak_deps=False --exclude=PackageKit-gstreamer-plugin || true",
        );
      }

      if (experience.auto_gpu_driver) {
        lines.push(
          "if lspci 2>/dev/null | grep -qi nvidia; then",
          "  SB_ON=0",
          "  for efivar in /sys/firmware/efi/efivars/SecureBoot-*; do",
          "    if [ -r \"$efivar\" ] && [ \"$(od -An -t u1 -j 4 -N 1 \"$efivar\" 2>/dev/null | tr -d ' ')\" = \"1\" ]; then SB_ON=1; fi",
          "  done",
          "  if [ \"$SB_ON\" = \"0\" ]; then",
          "    dnf -y install akmod-nvidia xorg-x11-drv-nvidia-cuda && command -v akmods >/dev/null 2>&1 && akmods --force || true",
          "  else",
          "    mkdir -p /usr/share/goforlinux",
          "    printf 'UEFI Secure Boot is enabled: enroll a local akmods MOK key before installing akmod-nvidia (https://rpmfusion.org/Howto/Secure%%20Boot).\\n' >/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt",
          "  fi",
          "fi",
        );
      }

      const uniqueDnf = [...new Set(extraDnf)];
      if (uniqueDnf.length > 0) {
        const quoted = uniqueDnf.map(shellSingleQuote).join(" ");
        lines.push(
          `if ! dnf -y install ${quoted}; then`,
          `  for p in ${quoted}; do dnf -y install "$p" || true; done`,
          "fi",
        );
      }

      if (directRpmUrls.length > 0) {
        lines.push(
          "TMP_PKG_DIR=$(mktemp -d /tmp/gfl-direct-rpm.XXXXXX)",
          "chmod 0755 \"$TMP_PKG_DIR\" 2>/dev/null || true",
        );
        directRpmUrls.forEach((spec, idx) => {
          lines.push(
            `RPM_FILE="$TMP_PKG_DIR/pkg-${idx}.rpm"`,
            `if curl -fL --retry 3 --connect-timeout 15 --max-time 300 -o "$RPM_FILE" ${shellSingleQuote(spec.url)} && [ "$(od -An -tx1 -N4 "$RPM_FILE" 2>/dev/null | tr -d ' \\n')" = "edabeedb" ]; then`,
            "  chmod 0644 \"$RPM_FILE\"",
            "  dnf -y install \"$RPM_FILE\" || true",
            "fi",
            "rm -f \"$RPM_FILE\"",
          );
        });
        lines.push("rm -rf \"$TMP_PKG_DIR\"");
      }
    }
  }

  // 5. Desktop environment & Wayland input method activation across Ubuntu GNOME, Fedora KDE, and Bazzite
  if (family === "ubuntu") {
    const needsDconf =
      experience.ime_preset !== "none" ||
      experience.windows_like_desktop ||
      experience.gaming_ready;
    if (needsDconf) {
      lines.push(
        "mkdir -p /etc/dconf/profile /etc/dconf/db/local.d",
        "[ -f /etc/dconf/profile/user ] || printf 'user-db:user\\nsystem-db:local\\n' >/etc/dconf/profile/user",
        "grep -q '^system-db:local' /etc/dconf/profile/user || printf 'system-db:local\\n' >>/etc/dconf/profile/user",
      );
      if (experience.ime_preset !== "none") {
        const ibusEngine =
          experience.ime_preset === "pinyin"
            ? "libpinyin"
            : experience.ime_preset === "mozc"
              ? "mozc-jp"
              : "hangul";
        const xkb = keyboardVariant
          ? `${keyboardLayout}+${keyboardVariant}`
          : keyboardLayout;
        lines.push(
          `printf '[org/gnome/desktop/input-sources]\\nsources=[(\\x27xkb\\x27, %s), (\\x27ibus\\x27, %s)]\\n' ${shellSingleQuote(`'${xkb}'`)} ${shellSingleQuote(`'${ibusEngine}'`)} >/etc/dconf/db/local.d/10-goforlinux-input`,
        );
      }
      if (experience.windows_like_desktop) {
        lines.push(
          "cat >/etc/dconf/db/local.d/20-goforlinux-layout <<'EOF'",
          "[org/gnome/shell/extensions/dash-to-dock]",
          "dock-position='BOTTOM'",
          "extend-height=true",
          "dock-fixed=true",
          "click-action='minimize'",
          "",
          "[org/gnome/desktop/wm/preferences]",
          "button-layout='appmenu:minimize,maximize,close'",
          "EOF",
        );
      }
      if (experience.gaming_ready) {
        lines.push(
          "cat >/etc/dconf/db/local.d/25-goforlinux-gaming <<'EOF'",
          "[org/gnome/mutter]",
          "experimental-features=['variable-refresh-rate', 'scale-monitor-framebuffer', 'xwayland-native-scaling']",
          "EOF",
        );
      }
      lines.push("command -v dconf >/dev/null 2>&1 && dconf update || true");
    }
  } else if (experience.ime_preset !== "none") {
    const fcitxIm =
      experience.ime_preset === "pinyin"
        ? "pinyin"
        : experience.ime_preset === "mozc"
          ? "mozc"
          : "hangul";
    const fcLayout = keyboardVariant
      ? `${keyboardLayout}-${keyboardVariant}`
      : keyboardLayout;
    lines.push(
      "if command -v fcitx5 >/dev/null 2>&1 || [ -f /usr/share/applications/org.fcitx.Fcitx5.desktop ]; then",
      "  mkdir -p /etc/xdg",
      "  if ! grep -q 'org.fcitx.Fcitx5.desktop' /etc/xdg/kwinrc 2>/dev/null; then",
      "    printf '\\n[Wayland]\\nInputMethod[$e]=/usr/share/applications/org.fcitx.Fcitx5.desktop\\n' >>/etc/xdg/kwinrc",
      "  fi",
      "  if [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ]; then",
      "    mkdir -p \"$UHOME/.config/fcitx5\"",
      "    cat >\"$UHOME/.config/fcitx5/profile\" <<'EOF'",
      "[Groups/0]",
      "Name=Default",
      `Default Layout=${fcLayout}`,
      `DefaultIM=${fcitxIm}`,
      "",
      "[Groups/0/Items/0]",
      `Name=keyboard-${fcLayout}`,
      "Layout=",
      "",
      "[Groups/0/Items/1]",
      `Name=${fcitxIm}`,
      "Layout=",
      "",
      "[GroupOrder]",
      "0=Default",
      "EOF",
      "    chown -R \"$GFL_USER:\" \"$UHOME/.config\" 2>/dev/null || true",
      "  fi",
      "fi",
    );
  }

  // 6. Post-package group memberships, services, CN developer mirrors & sandboxed dotfiles
  if (experience.gaming_ready) {
    lines.push(
      "getent group gamemode >/dev/null 2>&1 && usermod -aG gamemode \"$GFL_USER\" || true",
    );
  }
  if (enableSshServer) {
    lines.push(
      "systemctl enable --now ssh.service 2>/dev/null || systemctl enable --now sshd.service 2>/dev/null || true",
    );
  }
  if (containerRuntime === "docker") {
    lines.push(
      "systemctl enable --now docker.service 2>/dev/null || systemctl enable --now docker.socket 2>/dev/null || true",
      "getent group docker >/dev/null 2>&1 && usermod -aG docker \"$GFL_USER\" || true",
    );
  } else if (containerRuntime === "podman_rootless") {
    lines.push(
      "grep -q \"^${GFL_USER}:\" /etc/subuid 2>/dev/null || usermod --add-subuids 100000-165535 --add-subgids 100000-165535 \"$GFL_USER\" 2>/dev/null || true",
    );
  }
  if (experience.dev_toolchain && region === "cn") {
    lines.push(
      "if [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ]; then",
      "  mkdir -p \"$UHOME/.config/pip\" \"$UHOME/.cargo\"",
      "  printf '[global]\\nindex-url = https://pypi.tuna.tsinghua.edu.cn/simple\\n' >\"$UHOME/.config/pip/pip.conf\"",
      "  printf '[source.crates-io]\\nreplace-with = \\x27tuna\\x27\\n[source.tuna]\\nregistry = \"sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/\"\\n' >\"$UHOME/.cargo/config.toml\"",
      "  chown -R \"$GFL_USER:\" \"$UHOME/.config\" \"$UHOME/.cargo\" 2>/dev/null || true",
      "fi",
    );
  }

  const dotfilesRepo = experience.dotfiles_repo?.trim() || "";
  if (dotfilesRepo && isValidDotfilesRepoUrl(dotfilesRepo)) {
    lines.push(
      "if command -v git >/dev/null 2>&1 && [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ] && [ ! -e \"$UHOME/dotfiles\" ]; then",
      `  runuser -u "$GFL_USER" -- env GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1 git -c core.hooksPath=/dev/null -c protocol.allow=never -c protocol.https.allow=always -c submodule.recurse=false clone --depth 1 --no-recurse-submodules -- ${shellSingleQuote(dotfilesRepo)} "$UHOME/dotfiles" 2>/dev/null || true`,
      "fi",
    );
  }

  // 7. Flatpak applications (with strict if/then mirror failover — never running twice on success)
  if (flatpakIds.length > 0) {
    lines.push(
      "if command -v flatpak >/dev/null 2>&1; then",
      "  flatpak remote-add --system --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo || true",
    );
    if (flathubMirror && !flathubMirror.includes("dl.flathub.org")) {
      lines.push(
        `  flatpak remote-modify --system --url=${shellSingleQuote(flathubMirror)} flathub || true`,
      );
    }
    for (const fid of flatpakIds) {
      const qFid = shellSingleQuote(fid);
      lines.push(
        `  if ! flatpak install --system -y --noninteractive flathub ${qFid}; then`,
        "    flatpak remote-modify --system --url=https://dl.flathub.org/repo flathub || true",
        `    flatpak install --system -y --noninteractive flathub ${qFid} || true`,
        "  fi",
      );
    }
    lines.push("fi");
  }

  // On Fedora Atomic / OSTree (`bazzite-*`), `/usr/share` is read-only whereas `/usr/local/share` -> `/var/usrlocal/share` is writable.
  const shareReceiptDir = isAtomic
    ? "/usr/local/share/goforlinux"
    : "/usr/share/goforlinux";
  lines.push(
    `mkdir -p ${shareReceiptDir}`,
    `printf 'Clone Recipe URL: %s\\n' "$GFL_SHARE_URL" >${shareReceiptDir}/RECIPE-URL.txt`,
    "systemctl disable gfl-ventoy-firstboot.service 2>/dev/null || true",
    "rm -f /etc/systemd/system/gfl-ventoy-firstboot.service /etc/systemd/system/multi-user.target.wants/gfl-ventoy-firstboot.service",
    "rm -f /usr/local/lib/goforlinux/ventoy-firstboot.sh",
    "exit 0",
  );
  return lines.join("\n") + "\n";
}

function toBase64(str: string): string {
  const bytes = new TextEncoder().encode(str);
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin);
}

export interface BrowserVentoyBundleInput {
  catalog: RemoteCatalog;
  distroId: string;
  includeLiveEntry: boolean;
  displayName: string;
  username: string;
  plainPassword: string;
  hostname: string;
  autoLogin: boolean;
  localization: LocalizationConfig;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  recipeName?: string | null;
  wifi?: WifiConfig | null;
  proxy?: ProxyConfig | null;
  sshAuthorizedKeys?: string[];
  enableSshServer?: boolean;
}

export interface BrowserVentoyBundleOutput {
  filename: string;
  slug: string;
  isoFilename: string;
  templatePath: string;
  shareUrl: string;
  zipBytes: Uint8Array;
}

export async function buildBrowserVentoyBundleZip(
  input: BrowserVentoyBundleInput,
): Promise<BrowserVentoyBundleOutput> {
  const username = input.username.trim();
  const displayName = input.displayName.trim() || username;
  const hostname = input.hostname.trim() || `${username}-pc`;

  if (!isValidUsernameFormat(username) || RESERVED_USERNAMES.has(username)) {
    throw new Error(
      "Please enter a valid lowercase Linux username (e.g. alex, student01).",
    );
  }
  if (
    !displayName ||
    [...displayName].length > 64 ||
    hasControlChars(displayName) ||
    [":", '"', "\\", "$", "`"].some((c) => displayName.includes(c))
  ) {
    throw new Error("Display name must be 1–64 safe characters.");
  }
  if (!isValidHostname(hostname)) {
    throw new Error("Hostname must contain only letters, digits, and hyphens.");
  }
  const kbVariant = input.localization.keyboard_variant?.trim() || null;
  if (kbVariant && !isValidKeyboardVariant(kbVariant)) {
    throw new Error("Invalid keyboard variant.");
  }

  const sshKeys = (input.sshAuthorizedKeys ?? [])
    .map((k) => k.trim())
    .filter((k) => k.length > 0);
  if (sshKeys.length > 16 || sshKeys.some((k) => !isValidSshPublicKey(k))) {
    throw new Error("One or more SSH public keys are invalid.");
  }

  const wifi =
    input.wifi && input.wifi.ssid.trim().length > 0 ? input.wifi : null;
  if (wifi) {
    const ssidBytes = utf8ByteLength(wifi.ssid);
    if (ssidBytes === 0 || ssidBytes > 32 || hasControlChars(wifi.ssid)) {
      throw new Error("Wi-Fi SSID must be 1–32 UTF-8 bytes.");
    }
    const sec = wifi.security ?? (wifi.psk ? "wpa_psk" : "open");
    if (sec !== "open" && (!wifi.psk || !isValidWpaPassphrase(wifi.psk))) {
      throw new Error("Wi-Fi password must be 8–63 UTF-8 bytes (or 64 hex chars).");
    }
  }

  const proxy = input.proxy?.mode === "manual" ? input.proxy : null;
  if (proxy) {
    const h1 = proxy.http_url?.trim() || null;
    const h2 = proxy.https_url?.trim() || null;
    if ((h1 && !isValidProxyUrl(h1)) || (h2 && !isValidProxyUrl(h2))) {
      throw new Error("Proxy URL must be a valid http(s):// or socks5(h):// URL.");
    }
    if (!isValidNoProxy(proxy.no_proxy)) {
      throw new Error("Invalid no_proxy list.");
    }
  }

  const passwordSha512 = await sha512Crypt(input.plainPassword);
  const distro =
    input.catalog.distros.find((d) => d.id === input.distroId) ??
    input.catalog.distros[0];
  const isAtomic = distro.adapter === "fedora-atomic-v1";

  const validatedRecipe = validateRecipe(
    {
      schema_version: 1,
      ...(input.recipeName ? { name: input.recipeName } : {}),
      distro_id: distro.id,
      include_live_entry: input.includeLiveEntry,
      region_profile: input.localization.region_profile,
      experience: input.experience,
      software: input.software,
    },
    input.catalog,
  );
  const shareUrl = `https://beingnoability.github.io/GoForLinux/${encodeRecipeShareHash(validatedRecipe)}`;

  const slug = computeVentoyProfileSlug(username, hostname);
  const region = input.localization.region_profile;
  const pkgMirror = pickBestMirrorUrl(
    input.catalog,
    distro.pools.pkg,
    region,
  );
  const rpmfusionMirror = pickBestMirrorUrl(
    input.catalog,
    distro.pools.rpmfusion,
    region,
  );
  const flathubMirror = pickBestMirrorUrl(
    input.catalog,
    distro.pools.flathub,
    region,
  );
  const isoMirrorBase =
    pickBestMirrorUrl(input.catalog, distro.pools.iso, region) ?? "";
  const isoDownloadUrl = isoMirrorBase
    ? `${isoMirrorBase.replace(/\/+$/, "")}/${distro.iso.relative_path.replace(/^\/+/, "")}`
    : distro.iso.checksum_url;

  const resolvedSw = collectSelectedSoftware(
    input.catalog,
    distro,
    input.software,
  );
  const containerRuntime: ContainerRuntime =
    input.experience.container_runtime ?? "none";

  const firstbootScript = buildFirstbootProvisionScript({
    family: distro.family,
    isAtomic,
    distroVersion: distro.version,
    username,
    autoLogin: input.autoLogin,
    region,
    keyboardLayout: input.localization.keyboard_layout,
    keyboardVariant: kbVariant,
    experience: {
      ...input.experience,
      gaming_ready: Boolean(
        input.experience.gaming_ready || resolvedSw.enablesGamingReady,
      ),
    },
    containerRuntime,
    pkgMirror,
    rpmfusionMirror,
    flathubMirror,
    aptPkgs: resolvedSw.aptPkgs,
    dnfPkgs: resolvedSw.dnfPkgs,
    dnfNeedsRpmfusion: resolvedSw.dnfNeedsRpmfusion,
    directDebUrls: resolvedSw.directDebUrls,
    directRpmUrls: resolvedSw.directRpmUrls,
    flatpakIds: resolvedSw.flatpakIds,
    wifi,
    proxy,
    sshAuthorizedKeys: sshKeys,
    enableSshServer: Boolean(input.enableSshServer),
    shareUrl,
  });
  const firstbootB64 = toBase64(firstbootScript);

  const firstbootUnit = `[Unit]
Description=GoForLinux Non-Blocking First-Boot App & Driver Setup
After=NetworkManager.service network-online.target NetworkManager-wait-online.service
Wants=NetworkManager.service network-online.target NetworkManager-wait-online.service

[Service]
Type=oneshot
TimeoutStartSec=1200
ExecStart=/usr/bin/bash /usr/local/lib/goforlinux/ventoy-firstboot.sh
RemainAfterExit=no

[Install]
WantedBy=multi-user.target
`;
  const unitB64 = toBase64(firstbootUnit);

  const enc = new TextEncoder();
  const entries: ZipFileEntry[] = [];
  let templateRelPath = "";

  if (distro.family === "ubuntu") {
    templateRelPath = `gfl/ventoy/${distro.id}--${slug}-safe.yaml`;
    const aptBlock =
      pkgMirror && region !== "global"
        ? [
            "  apt:",
            "    geoip: false",
            "    fallback: offline-install",
            "    primary:",
            "      - arches: [amd64, i386]",
            `        uri: ${JSON.stringify(pkgMirror)}`,
          ].join("\n")
        : "  apt:\n    geoip: false\n    fallback: offline-install";

    const yaml = [
      "#cloud-config",
      `# Generated by GoForLinux Online Recipe Workshop (${distro.id} -- ${slug})`,
      "autoinstall:",
      "  version: 1",
      "  refresh-installer: { update: false }",
      `  locale: ${JSON.stringify(input.localization.locale)}`,
      `  timezone: ${JSON.stringify(input.localization.timezone)}`,
      `  keyboard: { layout: ${JSON.stringify(input.localization.keyboard_layout)}${
        kbVariant ? `, variant: ${JSON.stringify(kbVariant)}` : ""
      } }`,
      "  interactive-sections:",
      "    - storage",
      "  identity:",
      `    realname: ${JSON.stringify(displayName)}`,
      `    username: ${JSON.stringify(username)}`,
      `    hostname: ${JSON.stringify(hostname)}`,
      `    password: ${JSON.stringify(passwordSha512)}`,
      aptBlock,
      "  drivers: { install: false }",
      "  oem: { install: false }",
      "  codecs: { install: false }",
      "  source: { search_drivers: false }",
      "  late-commands:",
      `    - "sh -c 'set +x; umask 077; mkdir -p /target/usr/local/lib/goforlinux /target/etc/systemd/system/multi-user.target.wants && printf %s ${firstbootB64} | base64 -d >/target/usr/local/lib/goforlinux/ventoy-firstboot.sh && chmod 0700 /target/usr/local/lib/goforlinux/ventoy-firstboot.sh && printf %s ${unitB64} | base64 -d >/target/etc/systemd/system/gfl-ventoy-firstboot.service && chmod 0644 /target/etc/systemd/system/gfl-ventoy-firstboot.service && ln -sf /etc/systemd/system/gfl-ventoy-firstboot.service /target/etc/systemd/system/multi-user.target.wants/gfl-ventoy-firstboot.service'"`,
      "  shutdown: reboot",
      "",
    ].join("\n");

    entries.push({
      path: templateRelPath,
      data: enc.encode(yaml),
    });

    const ventoyJson = JSON.stringify(
      {
        auto_install: [
          {
            image: `/${distro.iso.filename}`,
            template: [`/${templateRelPath}`],
          },
          {
            image: `/ISO/${distro.iso.filename}`,
            template: [`/${templateRelPath}`],
          },
        ],
      },
      null,
      2,
    );
    entries.push({
      path: "ventoy/ventoy.json",
      data: enc.encode(ventoyJson + "\n"),
    });
  } else {
    templateRelPath = `gfl/ventoy/${distro.id}--${slug}-safe.ks`;
    const bridgeRelPath = `gfl/ventoy/${distro.id}-live-bridge.tar.gz`;
    const ksDquote = (s: string) =>
      s.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
    const ksXlayout = kbVariant
      ? `${input.localization.keyboard_layout} (${kbVariant})`
      : input.localization.keyboard_layout;
    const ks = [
      `# Generated by GoForLinux Online Recipe Workshop (${distro.id} -- ${slug})`,
      "%include /tmp/gfl-upstream-defaults.ks",
      "graphical",
      `lang ${input.localization.locale}`,
      `keyboard --xlayouts='${ksXlayout}'`,
      `timezone ${input.localization.timezone}`,
      "rootpw --lock",
      `user --name=${username} --gecos="${ksDquote(displayName)}" --groups=wheel --iscrypted --password=${passwordSha512}`,
      `network --hostname=${hostname}`,
      "firstboot --disable",
      "# SAFE MODE: stops ONLY at Installation Destination so you confirm the target disk.",
      "reboot",
      "",
      "%pre --log=/tmp/goforlinux-ks-pre.log",
      "out_upstream=/tmp/gfl-upstream-defaults.ks",
      ": >\"$out_upstream\"",
      "pct=$(printf '\\045')",
      "src_ks=\"\"",
      "for cand in /usr/share/anaconda/gfl-orig-interactive-defaults.ks /run/rootfsbase/usr/share/anaconda/interactive-defaults.ks /usr/share/anaconda/interactive-defaults.ks; do",
      "  if [ -r \"$cand\" ] && [ -s \"$cand\" ] && ! grep -q 'Generated by GoForLinux' \"$cand\" 2>/dev/null; then src_ks=\"$cand\"; break; fi",
      "done",
      "if [ -n \"$src_ks\" ]; then",
      "  in_skip=0",
      "  while IFS= read -r line || [ -n \"$line\" ]; do",
      "    trimmed=\"${line#\"${line%%[![:space:]]*}\"}\"",
      "    if [ \"$in_skip\" -eq 1 ]; then",
      "      case \"$trimmed\" in \"${pct}end\"*) in_skip=0 ;; esac",
      "      continue",
      "    fi",
      "    case \"$trimmed\" in",
      "      \"${pct}packages\"*) in_skip=1; continue ;;",
      "      \"${pct}include\"*|\"${pct}pre\"*|\"${pct}post\"*|\"${pct}onerror\"*|\"${pct}end\"*) printf \"${pct}s\\n\" \"$line\" >>\"$out_upstream\"; continue ;;",
      "      \"$pct\"*) continue ;;",
      "      graphical*|text*|lang*|keyboard*|timezone*|rootpw*|user*|network*|firstboot*|reboot*|clearpart*|autopart*|ignoredisk*|zerombr*) continue ;;",
      "    esac",
      "    printf \"${pct}s\\n\" \"$line\" >>\"$out_upstream\"",
      "  done <\"$src_ks\"",
      "fi",
      ...(isAtomic
        ? [
            "if ! grep -q '^ostreecontainer' \"$out_upstream\" 2>/dev/null; then",
            "  for layout in /run/install/repo/*/oci-layout /run/install/source/*/oci-layout; do",
            "    if [ -f \"$layout\" ]; then",
            "      oci_dir=$(dirname \"$layout\")",
            "      printf 'ostreecontainer --url=%s --transport=oci --no-signature-verification\\n' \"$oci_dir\" >>\"$out_upstream\"",
            "      break",
            "    fi",
            "  done",
            "fi",
            "for post_ks in /usr/share/anaconda/post-scripts/*.ks; do",
            "  if [ -r \"$post_ks\" ] && ! grep -Fq \"$post_ks\" \"$out_upstream\" 2>/dev/null; then",
            "    printf \"${pct}include ${pct}s\\n\" \"$post_ks\" >>\"$out_upstream\"",
            "  fi",
            "done",
          ]
        : []),
      "%end",
      "",
      "%post --log=/var/log/goforlinux-ks-post.log",
      "umask 077",
      "mkdir -p /usr/local/lib/goforlinux /etc/systemd/system/multi-user.target.wants",
      `printf '%s' '${firstbootB64}' | base64 -d >/usr/local/lib/goforlinux/ventoy-firstboot.sh`,
      "chmod 0700 /usr/local/lib/goforlinux/ventoy-firstboot.sh",
      `printf '%s' '${unitB64}' | base64 -d >/etc/systemd/system/gfl-ventoy-firstboot.service`,
      "chmod 0644 /etc/systemd/system/gfl-ventoy-firstboot.service",
      "ln -sf /etc/systemd/system/gfl-ventoy-firstboot.service /etc/systemd/system/multi-user.target.wants/gfl-ventoy-firstboot.service",
      "%end",
      "",
    ].join("\n");

    const bridgeTarGz = await buildFedoraVentoyBridgeTarGz();
    entries.push(
      { path: templateRelPath, data: enc.encode(ks) },
      { path: bridgeRelPath, data: bridgeTarGz },
    );

    const ventoyJson = JSON.stringify(
      {
        auto_install: [
          {
            image: `/${distro.iso.filename}`,
            template: [`/${templateRelPath}`],
          },
          {
            image: `/ISO/${distro.iso.filename}`,
            template: [`/${templateRelPath}`],
          },
        ],
        injection: [
          {
            image: `/${distro.iso.filename}`,
            archive: `/${bridgeRelPath}`,
          },
          {
            image: `/ISO/${distro.iso.filename}`,
            archive: `/${bridgeRelPath}`,
          },
        ],
      },
      null,
      2,
    );
    entries.push({
      path: "ventoy/ventoy.json",
      data: enc.encode(ventoyJson + "\n"),
    });
  }

  const readme = [
    "======================================================================",
    ` GoForLinux Offline Ventoy Bundle (${distro.name} -- ${slug})`,
    "======================================================================",
    "",
    "How to use on Linux, macOS, or Windows (3 Steps / 三步免刷盘上车):",
    "",
    "1. Extract this ZIP archive directly to the ROOT of your Ventoy USB drive",
    "   (so `ventoy/ventoy.json` and `gfl/ventoy/...` sit at the Ventoy USB root).",
    "   将本压缩包直接解压到你的 Ventoy U 盘根目录（使 `ventoy/ventoy.json` 位于根目录）。",
    "   * Already have a `ventoy/ventoy.json`? Copy the `auto_install` (and `injection`)",
    "     array entries into your existing `ventoy/ventoy.json`, or run `gfl export-ventoy`.",
    "",
    `2. Download the untouched official ISO (${distro.iso.filename})`,
    "   and place it into `/ISO/` (or `/` root) on your Ventoy USB drive:",
    "   下载未修改的官方原版 ISO 镜像，放入 Ventoy U 盘的 `/ISO/` 目录（或根目录）：",
    `     Fast Regional Mirror : ${isoDownloadUrl}`,
    `     Official SHA256SUMS  : ${distro.iso.checksum_url}`,
    "",
    "3. Boot your PC from the Ventoy USB stick, select the ISO, and pick:",
    `     /${templateRelPath}`,
    "   Disk Selection: the installer pauses at disk selection so you choose",
    "   the target partition.",
    "",
    `Account configured : ${username}@${hostname} (salted $6$ SHA-512 hash)`,
    `Clone Recipe Link  : ${shareUrl}`,
    "======================================================================",
    "",
  ].join("\n");

  entries.push({
    path: "gfl/README-VENTOY.txt",
    data: enc.encode(readme),
  });

  return {
    filename: `GoForLinux-Ventoy-Bundle-${distro.id}--${slug}.zip`,
    slug,
    isoFilename: distro.iso.filename,
    templatePath: `/${templateRelPath}`,
    shareUrl,
    zipBytes: buildZipArchive(entries),
  };
}
