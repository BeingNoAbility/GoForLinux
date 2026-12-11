import type { ProxyConfig, WifiConfig } from "../types/gfl";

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

/** Mirror `gfl_schema::is_valid_proxy_url` (`http`, `https`, `socks5`, `socks5h`, port 1..65535). */
export function isValidProxyUrl(u: string): boolean {
  if (!u || u.length > 1024) return false;
  for (let i = 0; i < u.length; i++) {
    const ch = u[i];
    const code = u.charCodeAt(i);
    if (code <= 0x20 || code >= 0x7f || "\"'`$\\;|&<>(){}*!#".includes(ch)) {
      return false;
    }
  }
  const sepIdx = u.indexOf("://");
  if (sepIdx <= 0) return false;
  const scheme = u.slice(0, sepIdx);
  if (!["http", "https", "socks5", "socks5h"].includes(scheme)) {
    return false;
  }
  let rest = u.slice(sepIdx + 3);
  if (rest.endsWith("/")) rest = rest.slice(0, -1);
  if (!rest || rest.includes("/")) return false;

  const atIdx = rest.lastIndexOf("@");
  let hostPort = rest;
  if (atIdx !== -1) {
    const userinfo = rest.slice(0, atIdx);
    hostPort = rest.slice(atIdx + 1);
    if (!userinfo || userinfo.includes("@") || !/^[A-Za-z0-9._~%:-]+$/.test(userinfo)) {
      return false;
    }
  }

  let host = "";
  let portStr: string | null = null;
  if (hostPort.startsWith("[")) {
    const closeIdx = hostPort.indexOf("]");
    if (closeIdx <= 1) return false;
    const ipv6 = hostPort.slice(1, closeIdx);
    if (!/^[0-9a-fA-F:.]+$/.test(ipv6)) return false;
    const tail = hostPort.slice(closeIdx + 1);
    if (tail === "") {
      host = ipv6;
    } else if (tail.startsWith(":")) {
      host = ipv6;
      portStr = tail.slice(1);
    } else {
      return false;
    }
  } else {
    const colonIdx = hostPort.indexOf(":");
    if (colonIdx !== -1) {
      host = hostPort.slice(0, colonIdx);
      portStr = hostPort.slice(colonIdx + 1);
      if (portStr.includes(":")) return false;
    } else {
      host = hostPort;
    }
    if (!host || !/^[A-Za-z0-9.-]+$/.test(host)) return false;
  }

  if (portStr !== null) {
    if (!/^[0-9]{1,5}$/.test(portStr)) return false;
    const port = Number(portStr);
    if (port < 1 || port > 65535) return false;
  }
  return host.length > 0;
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
  hostname: string;
  timezone: string;
  keyboardVariant: string;
  wifiSsid: string;
  wifiPsk: string;
  proxyEmpty: string;
  proxyInvalidUrl: (u: string) => string;
  noProxyInvalid: string;
}

export function validateStep2Fields(
  input: {
    displayName: string;
    username: string;
    plainPassword: string;
    hostname: string;
    timezone: string;
    keyboardVariant: string | null;
    wifi: WifiConfig | null;
    proxy: ProxyConfig;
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
  }

  if (!isValidHostname(input.hostname.trim())) {
    errs["identity.hostname"] = msg.hostname;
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
    if (sec !== "open") {
      if (!input.wifi.psk || !isValidWpaPassphrase(input.wifi.psk)) {
        errs["network.wifi.psk"] = msg.wifiPsk;
      }
    }
  }

  if (input.proxy.mode === "manual") {
    const h1 = input.proxy.http_url?.trim() || "";
    const h2 = input.proxy.https_url?.trim() || "";
    if (!h1 && !h2) {
      errs["network.proxy"] = msg.proxyEmpty;
    } else {
      for (const uUrl of [h1, h2].filter(Boolean)) {
        if (!isValidProxyUrl(uUrl)) {
          errs["network.proxy"] = msg.proxyInvalidUrl(uUrl);
          break;
        }
      }
    }
  }

  if (!isValidNoProxy(input.proxy.no_proxy.trim())) {
    errs["network.proxy.no_proxy"] = msg.noProxyInvalid;
  }

  return errs;
}
