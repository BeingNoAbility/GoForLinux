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
  RemoteCatalog,
  SoftwareSelection,
} from "../types/gfl.ts";
import { encodeRecipeShareHash, validateRecipe } from "./recipe.ts";
import { sha512Crypt } from "./sha512Crypt.ts";
import {
  RESERVED_USERNAMES,
  hasControlChars,
  isValidDotfilesRepoUrl,
  isValidHostname,
  isValidUsernameFormat,
} from "./validation.ts";

export interface ZipFileEntry {
  path: string;
  data: Uint8Array;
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
# GoForLinux Ventoy Live Kickstart Bridge for Fedora Live / Bazzite Live (dracut pre-pivot)
if [ -s /ventoy/autoinstall ] && [ -d /sysroot/usr/share/anaconda ] && [ -x /sysroot/usr/bin/liveinst ]; then
  cp /sysroot/usr/share/anaconda/interactive-defaults.ks /sysroot/usr/share/anaconda/gfl-orig-interactive-defaults.ks 2>/dev/null || true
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
 * Build a minimal POSIX ustar `.tar.gz` containing Fedora's dracut pre-pivot Ventoy liveinst bridge.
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
      .toLowerCase()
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

function pickBestMirrorUrl(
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

function collectSelectedSoftware(
  catalog: RemoteCatalog,
  distro: DistroSpec,
  software: SoftwareSelection,
): {
  aptPkgs: string[];
  dnfPkgs: string[];
  flatpakIds: string[];
} {
  const isAtomic = distro.adapter === "fedora-atomic-v1";
  const aptSet = new Set<string>();
  const dnfSet = new Set<string>();
  const fpSet = new Set<string>(software.flatpak_ids);
  const curatedIds = new Set<string>(software.curated_ids);

  for (const pid of software.preset_ids) {
    const preset = catalog.curated_presets.find((p) => p.id === pid);
    if (preset) {
      for (const cid of preset.curated_ids) curatedIds.add(cid);
      for (const fid of preset.flatpak_ids) fpSet.add(fid);
    }
  }

  for (const cid of curatedIds) {
    if (isAtomic) {
      // On Bazzite (`fedora-atomic-v1`), Steam & Proton are pre-baked in the OCI image,
      // and Chrome / VS Code / WeChat route cleanly through Flathub without `rpm-ostree`.
      if (cid === "steam") continue;
      if (cid === "chrome") fpSet.add("com.google.Chrome");
      else if (cid === "vscode") fpSet.add("com.visualstudio.code");
      else if (cid === "wechat") fpSet.add("com.tencent.WeChat");
      else if (cid === "firefox") fpSet.add("org.mozilla.firefox");
      else if (cid === "lutris") fpSet.add("net.lutris.Lutris");
      else if (cid === "bottles") fpSet.add("com.usebottles.bottles");
      continue;
    }

    const app = catalog.curated_apps.find((a) => a.id === cid);
    if (!app) continue;
    const inst = app.installers[distro.family] as
      | { kind?: string; packages?: string[]; app_id?: string }
      | undefined;
    if (!inst) continue;
    if (inst.kind === "apt" && Array.isArray(inst.packages)) {
      for (const pkg of inst.packages) aptSet.add(pkg);
    } else if (inst.kind === "dnf" && Array.isArray(inst.packages)) {
      for (const pkg of inst.packages) dnfSet.add(pkg);
    } else if (inst.kind === "flatpak" && typeof inst.app_id === "string") {
      fpSet.add(inst.app_id);
    } else if (cid === "vscode") {
      fpSet.add("com.visualstudio.code");
    } else if (cid === "chrome") {
      fpSet.add("com.google.Chrome");
    } else if (cid === "wechat") {
      fpSet.add("com.tencent.WeChat");
    }
  }

  return {
    aptPkgs: [...aptSet],
    dnfPkgs: [...dnfSet],
    flatpakIds: [...fpSet],
  };
}

function buildFirstbootProvisionScript(params: {
  family: DistroFamily;
  isAtomic: boolean;
  username: string;
  region: string;
  experience: ExperienceConfig;
  containerRuntime: ContainerRuntime;
  flathubMirror: string | null;
  aptPkgs: string[];
  dnfPkgs: string[];
  flatpakIds: string[];
  shareUrl: string;
}): string {
  const {
    family,
    isAtomic,
    username,
    region,
    experience,
    containerRuntime,
    flathubMirror,
    aptPkgs,
    dnfPkgs,
    flatpakIds,
    shareUrl,
  } = params;

  const extraApt: string[] = [...aptPkgs];
  const extraDnf: string[] = [...dnfPkgs];

  if (!isAtomic) {
    if (experience.cjk_font_tuning) {
      if (family === "ubuntu") extraApt.push("fonts-noto-cjk");
      else extraDnf.push("google-noto-sans-cjk-fonts", "google-noto-serif-cjk-fonts");
    }
    if (experience.ime_preset === "pinyin") {
      if (family === "ubuntu") extraApt.push("ibus-libpinyin");
      else extraDnf.push("fcitx5", "fcitx5-chinese-addons", "fcitx5-configtool");
    } else if (experience.ime_preset === "mozc") {
      if (family === "ubuntu") extraApt.push("ibus-mozc");
      else extraDnf.push("fcitx5", "fcitx5-mozc", "fcitx5-configtool");
    } else if (experience.ime_preset === "hangul") {
      if (family === "ubuntu") extraApt.push("ibus-hangul");
      else extraDnf.push("fcitx5", "fcitx5-hangul", "fcitx5-configtool");
    }
    if (experience.multimedia_codecs && family === "ubuntu") {
      extraApt.push("ubuntu-restricted-addons");
    }
    if (experience.gaming_ready) {
      if (family === "ubuntu") extraApt.push("gamemode", "mangohud", "steam-devices");
      else extraDnf.push("gamemode", "mangohud");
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
      else extraDnf.push("podman", "shadow-utils");
    } else if (containerRuntime === "docker") {
      if (family === "ubuntu") extraApt.push("docker.io");
      else extraDnf.push("moby-engine");
    }
    if (flatpakIds.length > 0) {
      if (family === "ubuntu") extraApt.push("flatpak");
      else extraDnf.push("flatpak");
    }
  }

  const lines: string[] = [
    "#!/usr/bin/env bash",
    "set -uo pipefail",
    "LOG=/var/log/goforlinux-ventoy-firstboot.log",
    "exec >>\"$LOG\" 2>&1",
    `GFL_USER=${shellSingleQuote(username)}`,
    `GFL_ATOMIC=${isAtomic ? "1" : "0"}`,
    `GFL_SHARE_URL=${shellSingleQuote(shareUrl)}`,
    "timedatectl set-local-rtc 1 --adjust-system-clock 2>/dev/null || true",
  ];

  if (experience.gaming_ready) {
    lines.push(
      "mkdir -p /etc/sysctl.d && printf 'vm.max_map_count = 2147483642\\n' >/etc/sysctl.d/99-goforlinux-gaming.conf",
      "sysctl --system 2>/dev/null || true",
    );
  }

  lines.push(
    "if command -v nm-online >/dev/null 2>&1; then nm-online -q -t 25 || true; fi",
  );

  if (!isAtomic) {
    if (family === "ubuntu") {
      if (experience.auto_gpu_driver) {
        lines.push(
          "if lspci 2>/dev/null | grep -qi nvidia; then apt-get update -y && apt-get install -y ubuntu-drivers-common && ubuntu-drivers install || true; fi",
        );
      }
      if (extraApt.length > 0) {
        const quoted = [...new Set(extraApt)].map(shellSingleQuote).join(" ");
        lines.push(
          `DEBIAN_FRONTEND=noninteractive apt-get update -y && DEBIAN_FRONTEND=noninteractive apt-get install -y ${quoted} || true`,
        );
      }
    } else if (extraDnf.length > 0) {
      const quoted = [...new Set(extraDnf)].map(shellSingleQuote).join(" ");
      lines.push(`dnf -y install ${quoted} || true`);
    }
  }

  if (experience.gaming_ready) {
    lines.push(
      "getent group gamemode >/dev/null 2>&1 && usermod -aG gamemode \"$GFL_USER\" || true",
    );
  }
  if (containerRuntime === "docker") {
    lines.push(
      "systemctl enable --now docker.service 2>/dev/null || true",
      "getent group docker >/dev/null 2>&1 && usermod -aG docker \"$GFL_USER\" || true",
    );
  } else if (containerRuntime === "podman_rootless") {
    lines.push(
      "grep -q \"^${GFL_USER}:\" /etc/subuid 2>/dev/null || usermod --add-subuids 100000-165535 --add-subgids 100000-165535 \"$GFL_USER\" 2>/dev/null || true",
    );
  }
  if (experience.dev_toolchain && region === "cn") {
    lines.push(
      "UHOME=$(getent passwd \"$GFL_USER\" | cut -d: -f6)",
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
      "UHOME=$(getent passwd \"$GFL_USER\" | cut -d: -f6)",
      "if command -v git >/dev/null 2>&1 && [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ] && [ ! -e \"$UHOME/dotfiles\" ]; then",
      `  runuser -u "$GFL_USER" -- env GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1 git -c core.hooksPath=/dev/null -c protocol.allow=never -c protocol.https.allow=always -c submodule.recurse=false clone --depth 1 --no-recurse-submodules -- ${shellSingleQuote(dotfilesRepo)} "$UHOME/dotfiles" 2>/dev/null || true`,
      "fi",
    );
  }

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
      lines.push(
        `  flatpak install --system -y --noninteractive flathub ${shellSingleQuote(fid)} || flatpak remote-modify --system --url=https://dl.flathub.org/repo flathub && flatpak install --system -y --noninteractive flathub ${shellSingleQuote(fid)} || true`,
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
    "rm -f /etc/systemd/system/gfl-ventoy-firstboot.service",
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
    username,
    region,
    experience: input.experience,
    containerRuntime,
    flathubMirror,
    aptPkgs: resolvedSw.aptPkgs,
    dnfPkgs: resolvedSw.dnfPkgs,
    flatpakIds: resolvedSw.flatpakIds,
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
        input.localization.keyboard_variant
          ? `, variant: ${JSON.stringify(input.localization.keyboard_variant)}`
          : ""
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
      `    - "sh -c 'set +x; mkdir -p /target/usr/local/lib/goforlinux /target/etc/systemd/system/multi-user.target.wants && printf %s ${firstbootB64} | base64 -d >/target/usr/local/lib/goforlinux/ventoy-firstboot.sh && chmod 0755 /target/usr/local/lib/goforlinux/ventoy-firstboot.sh && printf %s ${unitB64} | base64 -d >/target/etc/systemd/system/gfl-ventoy-firstboot.service && ln -sf /etc/systemd/system/gfl-ventoy-firstboot.service /target/etc/systemd/system/multi-user.target.wants/gfl-ventoy-firstboot.service'"`,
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
    const ks = [
      `# Generated by GoForLinux Online Recipe Workshop (${distro.id} -- ${slug})`,
      "%include /tmp/gfl-upstream-defaults.ks",
      "graphical",
      `lang ${input.localization.locale}`,
      `keyboard --xlayouts='${input.localization.keyboard_layout}'`,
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
      "  if [ -r \"$cand\" ] && ! grep -q 'Generated by GoForLinux' \"$cand\" 2>/dev/null; then src_ks=\"$cand\"; break; fi",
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
      "mkdir -p /usr/local/lib/goforlinux /etc/systemd/system/multi-user.target.wants",
      `printf '%s' '${firstbootB64}' | base64 -d >/usr/local/lib/goforlinux/ventoy-firstboot.sh`,
      "chmod 0755 /usr/local/lib/goforlinux/ventoy-firstboot.sh",
      `printf '%s' '${unitB64}' | base64 -d >/etc/systemd/system/gfl-ventoy-firstboot.service`,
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
    "   Safe Disk Policy: the installer pauses ONLY at the disk picker so you confirm",
    "   where to install (never wipes drives automatically).",
    "",
    `Account configured : ${username}@${hostname} (salted $6$ SHA-512 crypt, zero plaintext)`,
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
