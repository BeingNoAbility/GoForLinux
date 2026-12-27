import type { ProxyConfig, SafetyMode, WifiConfig } from "../types/gfl";

export const OFFICIAL_RELEASES_URL_PREFIX =
  "https://github.com/BeingNoAbility/GoForLinux/releases/";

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
  if (lower.includes("%2e") || lower.includes("%2f") || lower.includes("%5c")) {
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
  if (/^[0-9a-fA-F]{64}$/.test(psk)) return true;
  const bytes = utf8ByteLength(psk);
  return bytes >= 8 && bytes <= 63 && !hasControlChars(psk);
}

export function isValidSshPublicKey(line: string): boolean {
  const trimmed = line.trim();
  const byteLen = utf8ByteLength(trimmed);
  if (byteLen < 32 || byteLen > 4096 || hasControlChars(trimmed)) return false;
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
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(blob)) return false;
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
  if (tailStr === null) return head.length === 8 ? head : null;
  const tail = parseSide(tailStr);
  if (!tail) return null;
  const missing = 8 - head.length - tail.length;
  if (missing < 1) return null;
  return [...head, ...Array<number>(missing).fill(0), ...tail];
}

export function isHostOnlyProxyUrl(u: string): boolean {
  const parsed = parseProxyUrl(u);
  if (!parsed) return false;
  const host = parsed.hostname;
  if (!host) return false;

  if (host.startsWith("[") && host.endsWith("]")) {
    const segs = parseCanonicalIpv6Segments(host.slice(1, -1));
    if (!segs) return false;
    const isAllZeroPrefix6 = segs.slice(0, 6).every((s) => s === 0);
    if (isAllZeroPrefix6 && segs[6] === 0 && (segs[7] === 0 || segs[7] === 1)) {
      return true;
    }
    if ((segs[0] & 0xffc0) === 0xfe80) return true;
    const isIpv4Mapped =
      segs.slice(0, 5).every((s) => s === 0) && segs[5] === 0xffff;
    if (isIpv4Mapped || isAllZeroPrefix6) {
      const a = (segs[6] >> 8) & 0xff;
      const b = segs[6] & 0xff;
      if (isHostOnlyIpv4Octets(a, b)) return true;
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

export function redactProxyUrlForDisplay(u: string): string {
  const trimmed = u.trim();
  const sepIdx = trimmed.indexOf("://");
  if (sepIdx !== -1) {
    const scheme = trimmed.slice(0, sepIdx);
    const rest = trimmed.slice(sepIdx + 3);
    const atIdx = rest.lastIndexOf("@");
    if (atIdx !== -1) return `${scheme}://***:***@${rest.slice(atIdx + 1)}`;
    return trimmed;
  }
  const atIdx = trimmed.lastIndexOf("@");
  return atIdx !== -1 ? `***:***@${trimmed.slice(atIdx + 1)}` : trimmed;
}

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
    if (!tail.includes("]") && !tail.includes("@") && (tail === "" || tail === "0")) {
      return false;
    }
  }
  const host = parsed.hostname;
  if (!host) return false;
  if (host.startsWith("[") && host.endsWith("]")) return true;
  if (/^[0-9]{1,3}(\.[0-9]{1,3}){3}$/.test(host)) return true;
  return host.split(".").every((l) => l.length > 0 && HOSTNAME_LABEL_RE.test(l));
}

const NO_PROXY_RE = /^[A-Za-z0-9._:,/*[\]-]*$/;

export function isValidNoProxy(noProxy: string): boolean {
  return noProxy.length <= 1024 && NO_PROXY_RE.test(noProxy);
}

/** Validate local-only Git `user.name` matching `crates/gfl-schema/src/personalization.rs`. */
export function isValidGitName(name: string): boolean {
  const trimmed = name.trim();
  if (!trimmed || [...trimmed].length > 128 || hasControlChars(trimmed)) {
    return false;
  }
  return !/[\[\]=\0\r\n]/.test(trimmed);
}

/** Validate local-only Git `user.email` matching `crates/gfl-schema/src/personalization.rs`. */
export function isValidGitEmail(email: string): boolean {
  const trimmed = email.trim();
  if (
    !trimmed ||
    trimmed.length > 254 ||
    hasControlChars(trimmed) ||
    /\s/.test(trimmed) ||
    /[\[\]="\'\\<>;]/.test(trimmed)
  ) {
    return false;
  }
  const atIdx = trimmed.indexOf("@");
  if (atIdx <= 0 || trimmed.indexOf("@", atIdx + 1) !== -1) return false;
  const domain = trimmed.slice(atIdx + 1);
  return (
    domain.length > 0 &&
    domain.includes(".") &&
    !domain.startsWith(".") &&
    !domain.endsWith(".")
  );
}

export interface ValidationMessages {
  displayName: string;
  usernameFormat: string;
  usernameReserved: (u: string) => string;
  passwordShort: string;
  passwordMismatch: string;
  hostname: string;
  autoLoginFullWipe: string;
  timezone: string;
  keyboardVariant: string;
  wifiSsid: string;
  wifiPsk: string;
  proxyEmpty: string;
  proxyInvalidUrl: (u: string) => string;
  proxyApplyTargetHostOnly: string;
  noProxyInvalid: string;
  sshKeyInvalid: string;
  gitNameInvalid: string;
  gitEmailInvalid: string;
}

export function validateAccountFields(
  input: {
    displayName: string;
    username: string;
    plainPassword: string;
    confirmPassword: string;
    hostname: string;
    autoLogin?: boolean;
    safetyMode?: SafetyMode;
    timezone: string;
    keyboardVariant: string | null;
    wifi: WifiConfig | null;
    proxy: ProxyConfig;
    sshAuthorizedKeys: string[];
    gitName?: string;
    gitEmail?: string;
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
  } else if (input.confirmPassword !== input.plainPassword) {
    errs["password.confirm"] = msg.passwordMismatch;
  }

  if (!isValidHostname(input.hostname.trim())) {
    errs["identity.hostname"] = msg.hostname;
  }

  if (input.autoLogin && input.safetyMode === "full_wipe_unattended") {
    errs["identity.auto_login"] = msg.autoLoginFullWipe;
  }

  if (
    input.sshAuthorizedKeys.length > 0 &&
    (input.sshAuthorizedKeys.length > MAX_SSH_AUTHORIZED_KEYS ||
      !input.sshAuthorizedKeys.every((k) => isValidSshPublicKey(k)))
  ) {
    errs["identity.ssh_authorized_keys"] = msg.sshKeyInvalid;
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
    if (!ssid.trim() || ssidBytes === 0 || ssidBytes > 32 || hasControlChars(ssid)) {
      errs["network.wifi.ssid"] = msg.wifiSsid;
    }
    const sec = input.wifi.security ?? (input.wifi.psk ? "wpa_psk" : "open");
    if (sec !== "open" && (!input.wifi.psk || !isValidWpaPassphrase(input.wifi.psk))) {
      errs["network.wifi.psk"] = msg.wifiPsk;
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
          errs["network.proxy"] = msg.proxyInvalidUrl(redactProxyUrlForDisplay(uUrl));
          break;
        }
      }
      if (
        input.proxy.apply_to_target &&
        urls.some((uUrl) => isValidProxyUrl(uUrl) && isHostOnlyProxyUrl(uUrl))
      ) {
        errs["network.proxy.apply_to_target"] = msg.proxyApplyTargetHostOnly;
      }
    }
  }

  if (!isValidNoProxy(input.proxy.no_proxy.trim())) {
    errs["network.proxy.no_proxy"] = msg.noProxyInvalid;
  }

  if (input.gitName && input.gitName.trim() && !isValidGitName(input.gitName)) {
    errs["identity.git_name"] = msg.gitNameInvalid;
  }
  if (input.gitEmail && input.gitEmail.trim() && !isValidGitEmail(input.gitEmail)) {
    errs["identity.git_email"] = msg.gitEmailInvalid;
  }

  return errs;
}
