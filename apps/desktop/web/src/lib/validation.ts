import type {
  IsoInspectResult,
  OutputConfig,
  PhysicalDisk,
  ProxyConfig,
  ToGoInspectResult,
  UsbSpeedBenchmarkReport,
  WifiConfig,
} from "../types/gfl";

/** Minimum physical capacity (`32 GB` decimal = `32_000_000_000` bytes) required for `Linux To Go`. */
export const MIN_LINUX_TO_GO_DISK_BYTES = 32_000_000_000;
/** Minimum physical 4 KiB random-write throughput (`5.0 MB/s`) required for `Linux To Go`. */
export const MIN_LINUX_TO_GO_RANDOM_4K_MBPS = 5.0;
/** Reserved GPT + FAT32 ESP + alignment overhead (`512 MiB`) required above raw ISO size for `usb_uefi`. */
export const USB_UEFI_ESP_OVERHEAD_BYTES = 512 * 1024 * 1024;
/** Strictly allowlisted official GoForLinux GitHub Releases URL prefix. */
export const OFFICIAL_RELEASES_URL_PREFIX =
  "https://github.com/BeingNoAbility/GoForLinux/releases/";

/**
 * Mirror `apps/desktop/src-tauri/src/commands/catalog.rs::validate_official_release_url`:
 * strictly permits canonical HTTPS URLs under the official GoForLinux GitHub Releases path,
 * rejecting raw/percent-encoded traversal (`..`, `%2e`, `%2f`, `%5c`), queries, fragments,
 * control/non-ASCII bytes, and shell metacharacters.
 */
export function isValidOfficialReleaseUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (
    !trimmed.startsWith(OFFICIAL_RELEASES_URL_PREFIX) ||
    trimmed.length > 256 ||
    trimmed.includes("..") ||
    trimmed.includes("\\")
  ) {
    return false;
  }
  const lower = trimmed.toLowerCase();
  if (
    lower.includes("%2e") ||
    lower.includes("%2f") ||
    lower.includes("%5c")
  ) {
    return false;
  }
  for (let i = 0; i < trimmed.length; i++) {
    const ch = trimmed[i];
    const code = trimmed.charCodeAt(i);
    if (code <= 0x20 || code >= 0x7f || "\"'<>`?#&|;$()".includes(ch)) {
      return false;
    }
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return false;
  }
  return (
    parsed.protocol === "https:" &&
    parsed.hostname === "github.com" &&
    parsed.port === "" &&
    parsed.username === "" &&
    parsed.password === "" &&
    parsed.search === "" &&
    parsed.hash === "" &&
    parsed.pathname.startsWith("/BeingNoAbility/GoForLinux/releases/") &&
    parsed.pathname.length > "/BeingNoAbility/GoForLinux/releases/".length
  );
}

export function isValidLocalToGoImagePath(rawPath: string): boolean {
  const lower = rawPath.trim().toLowerCase();
  if (!lower) return false;
  // Support split multipart release files (`.raw.zst.part00`, `.part01`, ...) while rejecting
  // bare `.part` incomplete download temporary files.
  const logical = lower.replace(/\.part[0-9]+$/, "");
  return (
    logical.endsWith(".raw.zst") ||
    logical.endsWith(".img.zst") ||
    logical.endsWith(".raw") ||
    logical.endsWith(".img")
  );
}

/**
 * Mirror `gfl_schema::is_valid_github_mirror_url` 1:1: clean HTTPS prefix (`https://gh-proxy.org/`)
 * OR `{url}` template (`https://mirror.example.com/proxy?url={url}`), without credentials,
 * fragments, stray `{...}` placeholders, whitespace, or path traversal.
 */
export function isValidGithubMirrorUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (
    !trimmed ||
    trimmed.length > 512 ||
    !trimmed.startsWith("https://") ||
    trimmed !== raw
  ) {
    return false;
  }
  const placeholderMatches = trimmed.match(/\{url\}/g);
  const placeholderCount = placeholderMatches ? placeholderMatches.length : 0;
  if (placeholderCount > 1) {
    return false;
  }
  if (placeholderCount === 0 && trimmed.includes("?")) {
    return false;
  }
  const withoutPlaceholder = trimmed.replace("{url}", "");
  if (withoutPlaceholder.includes("{") || withoutPlaceholder.includes("}")) {
    return false;
  }
  if (
    trimmed.includes("/../") ||
    trimmed.endsWith("/..") ||
    trimmed.includes("/./")
  ) {
    return false;
  }
  const phPos = trimmed.indexOf("{url}");
  if (phPos !== -1) {
    const afterScheme = trimmed.slice("https://".length, phPos);
    if (!afterScheme.includes("/")) {
      return false;
    }
  }
  const sample =
    "https://github.com/BeingNoAbility/GoForLinux/releases/download/togo-images-v1/SHA256SUMS";
  const expanded =
    placeholderCount === 1
      ? trimmed.replace("{url}", sample)
      : `${trimmed.replace(/\/+$/, "")}/${sample}`;
  if (
    expanded.length > 2048 ||
    !expanded.startsWith("https://") ||
    expanded.startsWith("https:///")
  ) {
    return false;
  }
  for (let i = 0; i < expanded.length; i++) {
    const ch = expanded[i];
    const code = expanded.charCodeAt(i);
    if (
      code <= 0x20 ||
      code >= 0x7f ||
      "\"'`$\\;|<>(){}*!#".includes(ch)
    ) {
      return false;
    }
  }
  let parsed: URL;
  try {
    parsed = new URL(expanded);
  } catch {
    return false;
  }
  if (
    parsed.protocol !== "https:" ||
    parsed.username !== "" ||
    parsed.password !== "" ||
    parsed.hash !== "" ||
    parsed.port === "0" ||
    parsed.hostname.startsWith("[") ||
    parsed.pathname.includes("[") ||
    parsed.pathname.includes("]") ||
    parsed.search.includes("[") ||
    parsed.search.includes("]")
  ) {
    return false;
  }
  const labels = parsed.hostname.split(".");
  if (labels.length < 2 || !labels.every((l) => HOSTNAME_LABEL_RE.test(l))) {
    return false;
  }
  const tld = labels[labels.length - 1] ?? "";
  return tld.length >= 2 && /^[A-Za-z]+$/.test(tld);
}

/** Exact 36 reserved system accounts mirrored from `crates/gfl-schema/src/validation.rs`. */
export const RESERVED_USERNAMES = new Set<string>([
  "root",
  "daemon",
  "bin",
  "sys",
  "sync",
  "games",
  "man",
  "lp",
  "mail",
  "news",
  "uucp",
  "proxy",
  "www-data",
  "backup",
  "list",
  "irc",
  "nobody",
  "systemd-network",
  "admin",
  "ubuntu",
  "fedora",
  "liveuser",
  "lightdm",
  "gdm",
  "sddm",
  "plasmalogin",
  "adm",
  "wheel",
  "sudo",
  "messagebus",
  "polkitd",
  "avahi",
  "colord",
  "pulse",
  "rtkit",
  "flatpak",
]);

export const MAX_SSH_AUTHORIZED_KEYS = 16;

const ALLOWED_SSH_KEY_TYPES = new Set<string>([
  "ssh-ed25519",
  "ssh-rsa",
  "ecdsa-sha2-nistp256",
  "ecdsa-sha2-nistp384",
  "ecdsa-sha2-nistp521",
  "sk-ssh-ed25519@openssh.com",
  "sk-ecdsa-sha2-nistp256@openssh.com",
]);

const USERNAME_RE = /^[a-z_][a-z0-9_-]{0,31}$/;
const HOSTNAME_LABEL_RE = /^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/;
const TIMEZONE_RE =
  /^(UTC|GMT|Etc\/(UTC|GMT([+-][0-9]{1,2})?)|[A-Z][A-Za-z_-]+(\/[A-Z0-9][A-Za-z0-9_+-]*){1,2})$/;
const XKB_VARIANT_RE = /^[a-z0-9_-]{1,32}$/;

const utf8Encoder = new TextEncoder();

export function utf8ByteLength(s: string): number {
  return utf8Encoder.encode(s).length;
}

export function hasControlChars(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

export function isValidUsernameFormat(u: string): boolean {
  return USERNAME_RE.test(u);
}

export function isValidHostname(h: string): boolean {
  if (!h || h.length > 253) return false;
  return h.split(".").every((label) => HOSTNAME_LABEL_RE.test(label));
}

export function isValidTimezone(tz: string): boolean {
  return TIMEZONE_RE.test(tz);
}

export function isValidKeyboardVariant(variant: string | null): boolean {
  if (!variant || !variant.trim()) return true;
  return XKB_VARIANT_RE.test(variant.trim());
}

export function isValidWpaPassphrase(psk: string): boolean {
  if (/^[0-9a-fA-F]{64}$/.test(psk)) {
    return true;
  }
  const bytes = utf8ByteLength(psk);
  return bytes >= 8 && bytes <= 63 && !hasControlChars(psk);
}

/**
 * Mirror `gfl_schema::is_valid_ssh_public_key`: single-line OpenSSH key
 * `<type> <base64>[ <comment>]` without `command="..."` option prefixes.
 */
export function isValidSshPublicKey(line: string): boolean {
  const trimmed = line.trim();
  const byteLen = utf8ByteLength(trimmed);
  if (byteLen < 32 || byteLen > 4096 || hasControlChars(trimmed)) {
    return false;
  }
  const firstSpace = trimmed.indexOf(" ");
  if (firstSpace <= 0) return false;
  const algo = trimmed.slice(0, firstSpace);
  if (!ALLOWED_SSH_KEY_TYPES.has(algo)) return false;

  const rest = trimmed.slice(firstSpace + 1).replace(/^ +/, "");
  const secondSpace = rest.indexOf(" ");
  const blob = secondSpace >= 0 ? rest.slice(0, secondSpace) : rest;
  const comment =
    secondSpace >= 0 ? rest.slice(secondSpace + 1).trim() : undefined;

  if (blob.length < 16 || blob.length > 3800 || blob.length % 4 !== 0) {
    return false;
  }
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(blob)) {
    return false;
  }
  if (
    comment !== undefined &&
    ([...comment].length > 128 || /["'`$\\;]/.test(comment))
  ) {
    return false;
  }
  return true;
}

export function parseSshAuthorizedKeysInput(raw: string): string[] {
  if (!raw.trim()) return [];
  return raw
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0 && !l.startsWith("#"));
}

/**
 * Mirror `gfl_schema::is_valid_dotfiles_repo_url`: HTTPS-only public Git URL
 * without credentials, query strings, fragments, leading `-` option injection, or `..` traversal.
 */
export function isValidDotfilesRepoUrl(u: string): boolean {
  if (!u || u.length > 512 || !u.startsWith("https://")) {
    return false;
  }
  for (let i = 0; i < u.length; i++) {
    const ch = u[i];
    const code = u.charCodeAt(i);
    if (
      code <= 0x20 ||
      code >= 0x7f ||
      "\"'`$\\;|&<>(){}*!?#".includes(ch)
    ) {
      return false;
    }
  }
  const rest = u.slice("https://".length);
  const slashIdx = rest.indexOf("/");
  if (slashIdx <= 0) return false;
  const authority = rest.slice(0, slashIdx);
  const rawPath = rest.slice(slashIdx + 1);
  if (
    !authority ||
    authority.includes("@") ||
    authority.startsWith("[")
  ) {
    return false;
  }
  let host = authority;
  const colonIdx = authority.indexOf(":");
  if (colonIdx !== -1) {
    host = authority.slice(0, colonIdx);
    const portStr = authority.slice(colonIdx + 1);
    if (!/^[0-9]{1,5}$/.test(portStr)) return false;
    const port = Number(portStr);
    if (port < 1 || port > 65535) return false;
  }
  const labels = host.split(".");
  if (labels.length < 2 || !labels.every((l) => HOSTNAME_LABEL_RE.test(l))) {
    return false;
  }
  const tld = labels[labels.length - 1] ?? "";
  if (tld.length < 2 || !/^[A-Za-z]+$/.test(tld)) {
    return false;
  }
  const lowerHost = host.toLowerCase();
  if (
    lowerHost === "localhost" ||
    lowerHost === "local" ||
    lowerHost === "internal" ||
    lowerHost === "localdomain" ||
    lowerHost.endsWith(".localhost") ||
    lowerHost.endsWith(".local") ||
    lowerHost.endsWith(".localdomain") ||
    lowerHost.endsWith(".internal") ||
    lowerHost.endsWith(".home.arpa") ||
    lowerHost.endsWith(".nip.io") ||
    lowerHost.endsWith(".xip.io") ||
    lowerHost.endsWith(".sslip.io")
  ) {
    return false;
  }
  const trimmedPath = rawPath.replace(/\/+$/, "");
  if (!trimmedPath) return false;
  const segs = trimmedPath.split("/");
  if (segs.length < 2 || segs.length > 8) {
    return false;
  }
  return segs.every(
    (seg) =>
      seg.length >= 1 &&
      seg.length <= 100 &&
      seg !== "." &&
      seg !== ".." &&
      !seg.startsWith("-") &&
      !seg.startsWith(".") &&
      /^[A-Za-z0-9._-]+$/.test(seg),
  );
}

const HOST_ONLY_PROXY_DOMAINS = new Set<string>([
  "localhost",
  "localhost.localdomain",
  "localhost4",
  "localhost4.localdomain4",
  "localhost6",
  "localhost6.localdomain6",
  "ip6-localhost",
  "ip6-loopback",
  "host.docker.internal",
  "host.containers.internal",
]);

function parseProxyUrl(u: string): URL | null {
  const trimmed = u.trim();
  const sepIdx = trimmed.indexOf("://");
  if (sepIdx <= 0) return null;
  const schemeLower = trimmed.slice(0, sepIdx).toLowerCase();
  if (
    schemeLower !== "http" &&
    schemeLower !== "https" &&
    schemeLower !== "socks5" &&
    schemeLower !== "socks5h"
  ) {
    return null;
  }
  const rest = trimmed.slice(sepIdx + 3);
  const normalized =
    schemeLower === "socks5" || schemeLower === "socks5h"
      ? `http://${rest}`
      : `${schemeLower}://${rest}`;
  try {
    return new URL(normalized);
  } catch {
    return null;
  }
}

function isHostOnlyIpv4Octets(a: number, b: number): boolean {
  return a === 127 || a === 0 || (a === 169 && b === 254);
}

/**
 * Parse a canonical WHATWG-serialized IPv6 literal (without surrounding `[...]`) into 8 16-bit
 * segments, supporting `::` compression and optional dotted-quad IPv4 suffix.
 */
function parseCanonicalIpv6Segments(inner: string): number[] | null {
  if (!inner) return null;
  let headStr = inner;
  let tailStr: string | null = null;
  const doubleColon = inner.indexOf("::");
  if (doubleColon !== -1) {
    if (inner.indexOf("::", doubleColon + 2) !== -1) return null;
    headStr = inner.slice(0, doubleColon);
    tailStr = inner.slice(doubleColon + 2);
  }

  const parseSide = (part: string): number[] | null => {
    if (!part) return [];
    const tokens = part.split(":");
    const segs: number[] = [];
    for (let i = 0; i < tokens.length; i++) {
      const tok = tokens[i];
      if (!tok) return null;
      if (tok.includes(".")) {
        if (i !== tokens.length - 1) return null;
        const octs = tok.split(".");
        if (octs.length !== 4) return null;
        const nums = octs.map((o) => Number(o));
        if (
          nums.some(
            (n, idx) => !/^[0-9]{1,3}$/.test(octs[idx]) || n < 0 || n > 255,
          )
        ) {
          return null;
        }
        segs.push((nums[0] << 8) | nums[1], (nums[2] << 8) | nums[3]);
      } else {
        if (!/^[0-9a-fA-F]{1,4}$/.test(tok)) return null;
        segs.push(parseInt(tok, 16));
      }
    }
    return segs;
  };

  const head = parseSide(headStr);
  if (!head) return null;
  if (tailStr === null) {
    return head.length === 8 ? head : null;
  }
  const tail = parseSide(tailStr);
  if (!tail) return null;
  const missing = 8 - head.length - tail.length;
  if (missing < 1) return null;
  return [...head, ...Array<number>(missing).fill(0), ...tail];
}

/**
 * Positive detector mirroring `gfl_schema::is_host_only_proxy_url` 1:1.
 * Empty, incomplete, or unparseable URLs return `false` so typing in the UI never false-alarms.
 */
export function isHostOnlyProxyUrl(u: string): boolean {
  const parsed = parseProxyUrl(u);
  if (!parsed) return false;
  const host = parsed.hostname;
  if (!host) return false;

  if (host.startsWith("[") && host.endsWith("]")) {
    const segs = parseCanonicalIpv6Segments(host.slice(1, -1));
    if (!segs) return false;
    const isAllZeroPrefix6 =
      segs[0] === 0 &&
      segs[1] === 0 &&
      segs[2] === 0 &&
      segs[3] === 0 &&
      segs[4] === 0 &&
      segs[5] === 0;
    if (isAllZeroPrefix6 && segs[6] === 0 && (segs[7] === 0 || segs[7] === 1)) {
      return true;
    }
    if ((segs[0] & 0xffc0) === 0xfe80) {
      return true;
    }
    const isIpv4Mapped =
      segs[0] === 0 &&
      segs[1] === 0 &&
      segs[2] === 0 &&
      segs[3] === 0 &&
      segs[4] === 0 &&
      segs[5] === 0xffff;
    if (isIpv4Mapped || isAllZeroPrefix6) {
      const a = (segs[6] >> 8) & 0xff;
      const b = segs[6] & 0xff;
      if (isHostOnlyIpv4Octets(a, b)) {
        return true;
      }
    }
    return false;
  }

  if (/^[0-9]{1,3}(\.[0-9]{1,3}){3}$/.test(host)) {
    const octs = host.split(".").map((n) => Number(n));
    if (octs.every((n) => n >= 0 && n <= 255)) {
      return isHostOnlyIpv4Octets(octs[0], octs[1]);
    }
  }

  const lower = host.replace(/\.+$/, "").toLowerCase();
  return (
    HOST_ONLY_PROXY_DOMAINS.has(lower) ||
    lower.endsWith(".localhost") ||
    lower.endsWith(".localhost.localdomain")
  );
}

/** Fail-closed allowlist mirroring `gfl_schema::is_routable_target_proxy_url`. */
export function isRoutableTargetProxyUrl(u: string): boolean {
  return isValidProxyUrl(u) && !isHostOnlyProxyUrl(u);
}

export function redactProxyUrlForDisplay(u: string): string {
  const trimmed = u.trim();
  const sepIdx = trimmed.indexOf("://");
  if (sepIdx !== -1) {
    const scheme = trimmed.slice(0, sepIdx);
    const rest = trimmed.slice(sepIdx + 3);
    const atIdx = rest.lastIndexOf("@");
    if (atIdx !== -1) {
      return `${scheme}://***:***@${rest.slice(atIdx + 1)}`;
    }
    return trimmed;
  }
  const atIdx = trimmed.lastIndexOf("@");
  if (atIdx !== -1) {
    return `***:***@${trimmed.slice(atIdx + 1)}`;
  }
  return trimmed;
}

/** Mirror `gfl_schema::is_valid_proxy_url` (`http`, `https`, `socks5`, `socks5h`, port 1..65535). */
export function isValidProxyUrl(u: string): boolean {
  if (!u || u.length > 1024) return false;
  for (let i = 0; i < u.length; i++) {
    const ch = u[i];
    const code = u.charCodeAt(i);
    if (code <= 0x20 || code >= 0x7f || "\"'`$\\;|&<>(){}*!#?".includes(ch)) {
      return false;
    }
  }
  const sepIdx = u.indexOf("://");
  if (sepIdx <= 0) return false;
  const scheme = u.slice(0, sepIdx);
  if (
    scheme !== "http" &&
    scheme !== "https" &&
    scheme !== "socks5" &&
    scheme !== "socks5h"
  ) {
    return false;
  }
  const rest = u.slice(sepIdx + 3);
  const authority = rest.endsWith("/") ? rest.slice(0, -1) : rest;
  if (!authority || authority.includes("/")) return false;
  const firstAt = authority.indexOf("@");
  if (firstAt === 0) return false;
  if (firstAt !== -1 && authority.indexOf("@", firstAt + 1) !== -1) {
    return false;
  }

  const parsed = parseProxyUrl(u);
  if (!parsed) return false;
  if (
    parsed.search !== "" ||
    parsed.hash !== "" ||
    (parsed.pathname !== "" && parsed.pathname !== "/")
  ) {
    return false;
  }
  if (parsed.port === "0") return false;
  const lastColon = authority.lastIndexOf(":");
  if (lastColon !== -1) {
    const tail = authority.slice(lastColon + 1);
    if (
      !tail.includes("]") &&
      !tail.includes("@") &&
      (tail === "" || tail === "0")
    ) {
      return false;
    }
  }
  const host = parsed.hostname;
  if (!host) return false;
  if (host.startsWith("[") && host.endsWith("]")) {
    return true;
  }
  if (/^[0-9]{1,3}(\.[0-9]{1,3}){3}$/.test(host)) {
    return true;
  }
  return host
    .split(".")
    .every((l) => l.length > 0 && HOSTNAME_LABEL_RE.test(l));
}

export function isValidNoProxy(noProxy: string): boolean {
  return (
    !hasControlChars(noProxy) &&
    ![" ", '"', "'", "$", "`"].some((c) => noProxy.includes(c))
  );
}

export interface ValidationMessages {
  displayName: string;
  usernameFormat: string;
  usernameReserved: (u: string) => string;
  passwordShort: string;
  passwordMismatch?: string;
  hostname: string;
  timezone: string;
  keyboardVariant: string;
  wifiSsid: string;
  wifiPsk: string;
  proxyEmpty: string;
  proxyInvalidUrl: (u: string) => string;
  proxyApplyTargetHostOnly?: string;
  noProxyInvalid: string;
  githubMirrorInvalid?: string;
  sshKeyInvalid?: string;
  dotfilesInvalid?: string;
}

export function validateStep2Fields(
  input: {
    displayName: string;
    username: string;
    plainPassword: string;
    confirmPassword?: string;
    hostname: string;
    timezone: string;
    keyboardVariant: string | null;
    wifi: WifiConfig | null;
    proxy: ProxyConfig;
    githubMirror?: string | null;
    sshAuthorizedKeys?: string[];
    dotfilesRepo?: string | null;
  },
  msg: ValidationMessages,
): Record<string, string> {
  const errs: Record<string, string> = {};
  const dn = input.displayName.trim();
  if (
    !dn ||
    [...dn].length > 64 ||
    hasControlChars(dn) ||
    [":", '"', "\\", "$", "`"].some((c) => dn.includes(c))
  ) {
    errs["identity.display_name"] = msg.displayName;
  }

  const u = input.username.trim();
  if (!isValidUsernameFormat(u)) {
    errs["identity.username"] = msg.usernameFormat;
  } else if (RESERVED_USERNAMES.has(u)) {
    errs["identity.username"] = msg.usernameReserved(u);
  }

  if (
    [...input.plainPassword].length < 4 ||
    utf8ByteLength(input.plainPassword) > 1024
  ) {
    errs["password"] = msg.passwordShort;
  } else if (
    input.confirmPassword !== undefined &&
    input.confirmPassword !== input.plainPassword
  ) {
    errs["password.confirm"] =
      msg.passwordMismatch ?? "Passwords do not match";
  }

  if (!isValidHostname(input.hostname.trim())) {
    errs["identity.hostname"] = msg.hostname;
  }

  if (input.sshAuthorizedKeys && input.sshAuthorizedKeys.length > 0) {
    if (
      input.sshAuthorizedKeys.length > MAX_SSH_AUTHORIZED_KEYS ||
      !input.sshAuthorizedKeys.every((k) => isValidSshPublicKey(k))
    ) {
      errs["identity.ssh_authorized_keys"] =
        msg.sshKeyInvalid ??
        "Invalid OpenSSH public key (expected ssh-ed25519 / ecdsa / ssh-rsa single-line key)";
    }
  }

  const dotfilesTrimmed = input.dotfilesRepo?.trim() ?? "";
  if (dotfilesTrimmed && !isValidDotfilesRepoUrl(dotfilesTrimmed)) {
    errs["experience.dotfiles_repo"] =
      msg.dotfilesInvalid ??
      "Enter a public HTTPS Git repository URL without credentials or query strings (e.g. https://github.com/user/dotfiles)";
  }

  if (!isValidTimezone(input.timezone.trim())) {
    errs["localization.timezone"] = msg.timezone;
  }

  if (!isValidKeyboardVariant(input.keyboardVariant)) {
    errs["localization.keyboard_variant"] = msg.keyboardVariant;
  }

  if (input.wifi) {
    const ssid = input.wifi.ssid;
    const ssidBytes = utf8ByteLength(ssid);
    if (
      !ssid.trim() ||
      ssidBytes === 0 ||
      ssidBytes > 32 ||
      hasControlChars(ssid)
    ) {
      errs["network.wifi.ssid"] = msg.wifiSsid;
    }
    const sec = input.wifi.security ?? (input.wifi.psk ? "wpa_psk" : "open");
    if (sec !== "open") {
      if (!input.wifi.psk || !isValidWpaPassphrase(input.wifi.psk)) {
        errs["network.wifi.psk"] = msg.wifiPsk;
      }
    }
  }

  if (input.proxy.mode === "manual") {
    const h1 = input.proxy.http_url?.trim() || "";
    const h2 = input.proxy.https_url?.trim() || "";
    const urls = [h1, h2].filter(Boolean);
    if (urls.length === 0) {
      errs["network.proxy"] = msg.proxyEmpty;
    } else {
      for (const uUrl of urls) {
        if (!isValidProxyUrl(uUrl)) {
          errs["network.proxy"] = msg.proxyInvalidUrl(
            redactProxyUrlForDisplay(uUrl),
          );
          break;
        }
      }
      if (
        input.proxy.apply_to_target &&
        urls.some((uUrl) => isValidProxyUrl(uUrl) && isHostOnlyProxyUrl(uUrl))
      ) {
        errs["network.proxy.apply_to_target"] =
          msg.proxyApplyTargetHostOnly ??
          "Host loopback or link-local proxy addresses cannot be applied to the target Linux OS";
      }
    }
  }

  if (!isValidNoProxy(input.proxy.no_proxy.trim())) {
    errs["network.proxy.no_proxy"] = msg.noProxyInvalid;
  }

  const gmTrimmed = input.githubMirror?.trim() ?? "";
  if (gmTrimmed && !isValidGithubMirrorUrl(gmTrimmed)) {
    errs["network.github_mirror"] =
      msg.githubMirrorInvalid ??
      "Enter a valid HTTPS GitHub mirror prefix (e.g. https://gh-proxy.org) or {url} template without credentials";
  }

  return errs;
}

export type WorkbenchSection = "system" | "apps" | "account" | "flash";

export function formatDiskVolumesSummary(disk: PhysicalDisk): string | null {
  const vols = disk.volumes;
  if (!vols || vols.length === 0) return null;
  const parts = vols
    .slice(0, 3)
    .map((v) => {
      const mp = v.mount_point.replace(/\\+$/, "");
      const lbl = v.label?.trim();
      const fs = v.fs_type?.trim();
      const head = lbl ? `${mp} ${lbl}` : mp;
      return fs ? `${head} (${fs})` : head;
    })
    .filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : null;
}

export interface ReadinessIssue {
  field: string;
  section: WorkbenchSection;
  domId: string;
  kind: "incomplete" | "invalid";
  message: string;
}

export interface ReadinessMessages extends ValidationMessages {
  displayNamePending?: string;
  passwordPending: string;
  passwordConfirmPending?: string;
  usbTargetMissing: string;
  outputPathMissing: string;
  localIsoMissing: string;
  localIsoLayoutInvalid: string;
  localIsoChecksumMismatch: string;
  usbDiskTooSmall?: string;
  togoDiskTooSmall?: string;
  togoSpeedTooSlow?: string;
  localToGoImageMissing?: string;
  localToGoImageInvalidExt?: string;
}

export interface WorkbenchReadinessSummary {
  fieldErrors: Record<string, string>;
  issues: ReadinessIssue[];
  sectionStatus: Record<WorkbenchSection, "ready" | "incomplete" | "error">;
  canBuild: boolean;
}

export const FIELD_SECTION_MAP: Record<
  string,
  { section: WorkbenchSection; domId: string }
> = {
  "experience.dotfiles_repo": {
    section: "system",
    domId: "gfl-input-dotfiles-repo",
  },
  "identity.display_name": {
    section: "account",
    domId: "gfl-input-display-name",
  },
  "identity.username": {
    section: "account",
    domId: "gfl-input-username",
  },
  password: {
    section: "account",
    domId: "gfl-input-password",
  },
  "password.confirm": {
    section: "account",
    domId: "gfl-input-password-confirm",
  },
  "identity.hostname": {
    section: "account",
    domId: "gfl-input-hostname",
  },
  "identity.ssh_authorized_keys": {
    section: "account",
    domId: "gfl-input-ssh-keys",
  },
  "localization.timezone": {
    section: "system",
    domId: "gfl-input-timezone",
  },
  "localization.keyboard_variant": {
    section: "system",
    domId: "gfl-input-keyboard-variant",
  },
  "network.wifi.ssid": {
    section: "account",
    domId: "gfl-input-wifi-ssid",
  },
  "network.wifi.psk": {
    section: "account",
    domId: "gfl-input-wifi-psk",
  },
  "network.proxy": {
    section: "account",
    domId: "gfl-input-proxy-http",
  },
  "network.proxy.apply_to_target": {
    section: "account",
    domId: "gfl-input-proxy-apply-target",
  },
  "network.proxy.no_proxy": {
    section: "account",
    domId: "gfl-input-no-proxy",
  },
  "network.github_mirror": {
    section: "account",
    domId: "gfl-input-github-mirror",
  },
  "output.target_disk_id": {
    section: "flash",
    domId: "gfl-flash-target-section",
  },
  "output.output_path": {
    section: "flash",
    domId: "gfl-input-output-path",
  },
  "output.local_iso": {
    section: "flash",
    domId: "gfl-input-local-iso",
  },
};

export function evaluateWorkbenchReadiness(
  input: {
    displayName: string;
    username: string;
    plainPassword: string;
    confirmPassword?: string;
    hostname: string;
    timezone: string;
    keyboardVariant: string | null;
    wifi: WifiConfig | null;
    proxy: ProxyConfig;
    githubMirror?: string | null;
    output: OutputConfig;
    outputPath: string;
    usbDisks: PhysicalDisk[];
    usbBenchmarks?: Record<string, UsbSpeedBenchmarkReport>;
    togoSpeedOverrideByDisk?: Record<string, boolean>;
    isoInspection: IsoInspectResult | null;
    togoInspection?: ToGoInspectResult | null;
    expectedIsoBytes?: number | null;
    skipLocalChecksum: boolean;
    copyIsoToVentoy?: boolean;
    sshAuthorizedKeys?: string[];
    dotfilesRepo?: string | null;
  },
  msg: ReadinessMessages,
): WorkbenchReadinessSummary {
  const step2Errs = validateStep2Fields(input, msg);
  const issues: ReadinessIssue[] = [];

  for (const [field, message] of Object.entries(step2Errs)) {
    const target = FIELD_SECTION_MAP[field] ?? {
      section: "account" as WorkbenchSection,
      domId: field,
    };
    const isBlankRequiredIdentity =
      (field === "identity.display_name" && !input.displayName.trim()) ||
      (field === "identity.username" && !input.username.trim()) ||
      (field === "identity.hostname" && !input.hostname.trim());
    if (field === "password" && input.plainPassword.length === 0) {
      issues.push({
        field,
        section: target.section,
        domId: target.domId,
        kind: "incomplete",
        message: msg.passwordPending,
      });
    } else if (
      field === "password.confirm" &&
      (input.confirmPassword?.length ?? 0) === 0
    ) {
      issues.push({
        field,
        section: target.section,
        domId: target.domId,
        kind: "incomplete",
        message: msg.passwordConfirmPending ?? message,
      });
    } else if (isBlankRequiredIdentity) {
      const pendingMsg =
        field === "identity.display_name" && msg.displayNamePending
          ? msg.displayNamePending
          : message;
      issues.push({
        field,
        section: target.section,
        domId: target.domId,
        kind: "incomplete",
        message: pendingMsg,
      });
    } else {
      issues.push({
        field,
        section: target.section,
        domId: target.domId,
        kind: "invalid",
        message,
      });
    }
  }

  const isToGo = input.output.mode === "linux_to_go";
  const needsIso =
    input.output.mode === "usb_uefi" ||
    input.output.mode === "virtual_usb_image" ||
    (input.output.mode === "ventoy_bundle" && Boolean(input.copyIsoToVentoy));

  if (isToGo && input.output.iso_source.kind === "local") {
    const localPath = input.output.iso_source.local_path?.trim() ?? "";
    if (!localPath) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "incomplete",
        message: msg.localToGoImageMissing ?? msg.localIsoMissing,
      });
    } else if (!isValidLocalToGoImagePath(localPath)) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "invalid",
        message:
          msg.localToGoImageInvalidExt ??
          "Select a valid .raw.zst, .raw.zst.part00, .img.zst, .raw, or .img Linux To Go image",
      });
    } else if (input.togoInspection && !input.togoInspection.layout_valid) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "invalid",
        message: input.togoInspection.layout_error || msg.localIsoLayoutInvalid,
      });
    } else if (
      input.togoInspection &&
      input.togoInspection.checksum_matched === false &&
      !input.skipLocalChecksum
    ) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "invalid",
        message: msg.localIsoChecksumMismatch,
      });
    }
  } else if (needsIso && input.output.iso_source.kind === "local") {
    const localPath = input.output.iso_source.local_path?.trim() ?? "";
    if (!localPath) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "incomplete",
        message: msg.localIsoMissing,
      });
    } else if (input.isoInspection && !input.isoInspection.layout_valid) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "invalid",
        message: input.isoInspection.layout_error || msg.localIsoLayoutInvalid,
      });
    } else if (
      input.isoInspection &&
      input.isoInspection.checksum_matched === false &&
      !input.skipLocalChecksum
    ) {
      issues.push({
        field: "output.local_iso",
        section: "flash",
        domId: "gfl-input-local-iso",
        kind: "invalid",
        message: msg.localIsoChecksumMismatch,
      });
    }
  }

  if (input.output.mode === "usb_uefi") {
    const selectedDisk = input.output.target_disk_id
      ? input.usbDisks.find((d) => d.disk_id === input.output.target_disk_id)
      : undefined;
    if (!selectedDisk) {
      issues.push({
        field: "output.target_disk_id",
        section: "flash",
        domId: "gfl-flash-target-section",
        kind: "incomplete",
        message: msg.usbTargetMissing,
      });
    } else {
      const effectiveIsoBytes =
        input.isoInspection?.total_file_bytes ?? input.expectedIsoBytes ?? 0;
      const requiredBytes =
        effectiveIsoBytes > 0
          ? effectiveIsoBytes + USB_UEFI_ESP_OVERHEAD_BYTES
          : 0;
      if (requiredBytes > 0 && selectedDisk.size_bytes < requiredBytes) {
        const reqGib = (requiredBytes / (1024 * 1024 * 1024)).toFixed(1);
        issues.push({
          field: "output.target_disk_id",
          section: "flash",
          domId: "gfl-flash-target-section",
          kind: "invalid",
          message:
            msg.usbDiskTooSmall ??
            `Selected USB drive is too small for this system image (requires at least ${reqGib} GiB / 16 GB+ USB drive)`,
        });
      }
    }
  } else if (isToGo) {
    const selectedDisk = input.output.target_disk_id
      ? input.usbDisks.find((d) => d.disk_id === input.output.target_disk_id)
      : undefined;
    if (!selectedDisk) {
      issues.push({
        field: "output.target_disk_id",
        section: "flash",
        domId: "gfl-flash-target-section",
        kind: "incomplete",
        message: msg.usbTargetMissing,
      });
    } else if (selectedDisk.size_bytes < MIN_LINUX_TO_GO_DISK_BYTES) {
      issues.push({
        field: "output.target_disk_id",
        section: "flash",
        domId: "gfl-flash-target-section",
        kind: "invalid",
        message:
          msg.togoDiskTooSmall ??
          "Linux To Go requires a >= 32 GB USB SSD or Portable NVMe SSD",
      });
    } else {
      const bench = input.usbBenchmarks?.[selectedDisk.disk_id];
      const overrideAllowed =
        Boolean(bench?.passes_capacity_gate) &&
        Boolean(input.togoSpeedOverrideByDisk?.[selectedDisk.disk_id]);
      if (bench && !bench.qualified_for_linux_to_go && !overrideAllowed) {
        issues.push({
          field: "output.target_disk_id",
          section: "flash",
          domId: "gfl-flash-target-section",
          kind: "invalid",
          message:
            msg.togoSpeedTooSlow ??
            bench.rejection_reason ??
            "Selected USB drive failed the 5.0 MB/s 4K random-write Linux To Go redline",
        });
      }
    }
  } else if (!input.outputPath.trim()) {
    issues.push({
      field: "output.output_path",
      section: "flash",
      domId: "gfl-input-output-path",
      kind: "incomplete",
      message: msg.outputPathMissing,
    });
  }

  const sectionStatus: Record<
    WorkbenchSection,
    "ready" | "incomplete" | "error"
  > = {
    system: "ready",
    apps: "ready",
    account: "ready",
    flash: "ready",
  };

  for (const iss of issues) {
    if (iss.kind === "invalid") {
      sectionStatus[iss.section] = "error";
    } else if (sectionStatus[iss.section] === "ready") {
      sectionStatus[iss.section] = "incomplete";
    }
  }

  return {
    fieldErrors: step2Errs,
    issues,
    sectionStatus,
    canBuild: issues.length === 0,
  };
}

export interface HostFlashUiCapabilities {
  isWindowsDesktop: boolean;
  showWindowsDiskMgmtShortcut: boolean;
  showWindowsPowerCfgShortcut: boolean;
  showWindowsFormatPopupWarning: boolean;
  showWindowsShiftRestartTip: boolean;
  localIsoPlaceholder: string;
  ventoyRootPlaceholder: string;
}

export function getHostFlashUiCapabilities(
  hostOs: string | null | undefined,
  isTauri: boolean,
  isoFilename = "ubuntu-26.04.1-desktop-amd64.iso",
): HostFlashUiCapabilities {
  const normalized = (hostOs ?? "").trim().toLowerCase();
  const isWindowsDesktop = isTauri && normalized === "windows";
  const localIsoPlaceholder =
    normalized === "linux" || normalized === "macos"
      ? `~/Downloads/${isoFilename}`
      : `C:\\Downloads\\${isoFilename}`;
  const ventoyRootPlaceholder =
    normalized === "macos"
      ? "/Volumes/Ventoy"
      : normalized === "linux"
        ? "/run/media/user/Ventoy"
        : "E:\\";
  return {
    isWindowsDesktop,
    showWindowsDiskMgmtShortcut: isWindowsDesktop,
    showWindowsPowerCfgShortcut: isWindowsDesktop,
    showWindowsFormatPopupWarning: isWindowsDesktop,
    showWindowsShiftRestartTip: isWindowsDesktop,
    localIsoPlaceholder,
    ventoyRootPlaceholder,
  };
}
