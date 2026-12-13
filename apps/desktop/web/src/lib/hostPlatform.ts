/**
 * Smart 3-OS Desktop App & CLI Release Download Funnel for the Online Recipe Workshop.
 *
 * Maps visitor platforms (`windows` | `macos` | `linux`, safely filtering out iPadOS desktop-mode
 * `MacIntel` touch devices and Android `Linux` mobile browsers) to collision-free GitHub Releases
 * `/releases/latest/download/<asset>` direct URLs and OS-specific CLI binary invocations.
 */

export type DesktopDownloadOs = "windows" | "macos" | "linux";

export const DESKTOP_DOWNLOAD_OS_ORDER: DesktopDownloadOs[] = [
  "windows",
  "macos",
  "linux",
];

export const RELEASES_LATEST_PAGE_URL =
  "https://github.com/BeingNoAbility/GoForLinux/releases/latest";
export const RELEASES_LATEST_DOWNLOAD_BASE =
  "https://github.com/BeingNoAbility/GoForLinux/releases/latest/download";

export interface ReleaseSecondaryDownload {
  id: string;
  label: string;
  filename: string;
  url: string;
}

export interface ReleaseDownloadProfile {
  os: DesktopDownloadOs;
  osLabel: "Windows" | "macOS" | "Linux";
  primaryAsset: string;
  primaryUrl: string;
  secondaryDownloads: ReleaseSecondaryDownload[];
  cliAsset: string;
  cliUrl: string;
  cliBinary: string;
  releasesPageUrl: string;
}

/**
 * Detect desktop host OS (`"windows" | "macos" | "linux"`) from browser User-Agent,
 * platform, and touch capabilities.
 *
 * - iPadOS Safari ("Request Desktop Website") reports `platform === "MacIntel"` with
 *   `maxTouchPoints > 1`: treated as mobile and defaults cleanly to `"windows"` (with manual switcher).
 * - iOS (`iPhone`/`iPad`/`iPod`) and Android (`Linux; Android ...`) mobile browsers also default to `"windows"`.
 */
export function detectBrowserDesktopOs(
  ua?: string,
  platform?: string,
  maxTouchPoints?: number,
): DesktopDownloadOs {
  const effectiveUa =
    ua !== undefined
      ? ua
      : typeof navigator !== "undefined"
        ? navigator.userAgent || ""
        : "";
  const effectivePlatform =
    platform !== undefined
      ? platform
      : typeof navigator !== "undefined"
        ? navigator.platform || ""
        : "";
  const effectiveTouch =
    maxTouchPoints !== undefined
      ? maxTouchPoints
      : typeof navigator !== "undefined"
        ? navigator.maxTouchPoints || 0
        : 0;

  const uaLower = effectiveUa.toLowerCase();
  const platLower = effectivePlatform.toLowerCase();

  // Exclude mobile phones & tablets (iOS, iPadOS desktop-mode MacIntel+touch, Android)
  if (
    /iphone|ipod|ipad/.test(uaLower) ||
    /iphone|ipod|ipad/.test(platLower) ||
    uaLower.includes("android")
  ) {
    return "windows";
  }
  if (
    (platLower === "macintel" ||
      ( !platLower && uaLower.includes("macintosh"))) &&
    effectiveTouch > 1
  ) {
    return "windows";
  }

  if (platLower.startsWith("win") || uaLower.includes("windows")) {
    return "windows";
  }
  if (
    platLower.startsWith("mac") ||
    uaLower.includes("macintosh") ||
    uaLower.includes("mac os x")
  ) {
    return "macos";
  }
  if (
    platLower.startsWith("linux") ||
    uaLower.includes("linux") ||
    uaLower.includes("x11")
  ) {
    return "linux";
  }

  return "windows";
}

/**
 * Return collision-free `/releases/latest/download/...` URLs and CLI binary metadata
 * matching GoForLinux's 3-OS release assets.
 */
export function getReleaseDownloadProfile(
  os: DesktopDownloadOs,
): ReleaseDownloadProfile {
  switch (os) {
    case "macos":
      return {
        os: "macos",
        osLabel: "macOS",
        primaryAsset: "GoForLinux-macos-arm64.dmg",
        primaryUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-macos-arm64.dmg`,
        secondaryDownloads: [
          {
            id: "macos-tar",
            label: "Releases Page (.app.tar.gz)",
            filename: "GoForLinux-macos-arm64.app.tar.gz",
            url: RELEASES_LATEST_PAGE_URL,
          },
        ],
        cliAsset: "gfl-macos-arm64",
        cliUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/gfl-macos-arm64`,
        cliBinary: "./gfl-macos-arm64",
        releasesPageUrl: RELEASES_LATEST_PAGE_URL,
      };
    case "linux":
      return {
        os: "linux",
        osLabel: "Linux",
        primaryAsset: "GoForLinux-linux-amd64.deb",
        primaryUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-linux-amd64.deb`,
        secondaryDownloads: [
          {
            id: "linux-rpm",
            label: "GoForLinux-linux-x86_64.rpm",
            filename: "GoForLinux-linux-x86_64.rpm",
            url: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-linux-x86_64.rpm`,
          },
        ],
        cliAsset: "gfl-linux-x86_64",
        cliUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/gfl-linux-x86_64`,
        cliBinary: "./gfl-linux-x86_64",
        releasesPageUrl: RELEASES_LATEST_PAGE_URL,
      };
    case "windows":
    default:
      return {
        os: "windows",
        osLabel: "Windows",
        primaryAsset: "GoForLinux-setup-x64.exe",
        primaryUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-setup-x64.exe`,
        secondaryDownloads: [
          {
            id: "win-portable",
            label: "GoForLinux-portable-x64.exe",
            filename: "GoForLinux-portable-x64.exe",
            url: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-portable-x64.exe`,
          },
          {
            id: "win-msi",
            label: "GoForLinux-x64.msi",
            filename: "GoForLinux-x64.msi",
            url: `${RELEASES_LATEST_DOWNLOAD_BASE}/GoForLinux-x64.msi`,
          },
        ],
        cliAsset: "gfl.exe",
        cliUrl: `${RELEASES_LATEST_DOWNLOAD_BASE}/gfl.exe`,
        cliBinary: ".\\gfl.exe",
        releasesPageUrl: RELEASES_LATEST_PAGE_URL,
      };
  }
}
