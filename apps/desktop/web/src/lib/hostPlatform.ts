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

export const RELEASES_REPO_BASE =
  "https://github.com/BeingNoAbility/GoForLinux/releases";
export const RELEASES_LATEST_PAGE_URL = `${RELEASES_REPO_BASE}/latest`;
export const RELEASES_LATEST_DOWNLOAD_BASE = `${RELEASES_REPO_BASE}/latest/download`;

const SEMVER_TAG_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

function currentAppVersion(): string {
  try {
    return typeof __GFL_APP_VERSION__ === "string" ? __GFL_APP_VERSION__.trim() : "";
  } catch {
    return "";
  }
}

/**
 * Resolve release page & direct download base URLs from the build version:
 * - Pre-release tags (e.g. `1.0.0-rc.9`) target `/releases/download/v<ver>` & `/releases/tag/v<ver>`
 *   because GitHub's `/releases/latest` skips `prerelease: true` releases.
 * - Clean GA SemVer (`1.0.0`) automatically targets `/releases/latest/download` & `/releases/latest`.
 */
export function resolveReleaseUrls(versionOverride?: string): {
  pageUrl: string;
  downloadBase: string;
} {
  const v = (versionOverride ?? currentAppVersion()).trim().replace(/^v/i, "");
  if (v && v.includes("-") && SEMVER_TAG_RE.test(v)) {
    return {
      pageUrl: `${RELEASES_REPO_BASE}/tag/v${v}`,
      downloadBase: `${RELEASES_REPO_BASE}/download/v${v}`,
    };
  }
  return {
    pageUrl: RELEASES_LATEST_PAGE_URL,
    downloadBase: RELEASES_LATEST_DOWNLOAD_BASE,
  };
}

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
 * Return version-aware GitHub Releases direct download URLs and CLI binary metadata
 * matching GoForLinux's 3-OS release assets.
 */
export function getReleaseDownloadProfile(
  os: DesktopDownloadOs,
  versionOverride?: string,
): ReleaseDownloadProfile {
  const { pageUrl, downloadBase } = resolveReleaseUrls(versionOverride);
  switch (os) {
    case "macos":
      return {
        os: "macos",
        osLabel: "macOS",
        primaryAsset: "GoForLinux-macos-arm64.dmg",
        primaryUrl: `${downloadBase}/GoForLinux-macos-arm64.dmg`,
        secondaryDownloads: [
          {
            id: "macos-tar",
            label: "Releases Page (.app.tar.gz)",
            filename: "GoForLinux-macos-arm64.app.tar.gz",
            url: pageUrl,
          },
        ],
        cliAsset: "gfl-macos-arm64",
        cliUrl: `${downloadBase}/gfl-macos-arm64`,
        cliBinary: "./gfl-macos-arm64",
        releasesPageUrl: pageUrl,
      };
    case "linux":
      return {
        os: "linux",
        osLabel: "Linux",
        primaryAsset: "GoForLinux-linux-amd64.deb",
        primaryUrl: `${downloadBase}/GoForLinux-linux-amd64.deb`,
        secondaryDownloads: [
          {
            id: "linux-rpm",
            label: "GoForLinux-linux-x86_64.rpm",
            filename: "GoForLinux-linux-x86_64.rpm",
            url: `${downloadBase}/GoForLinux-linux-x86_64.rpm`,
          },
          {
            id: "linux-portable",
            label: "GoForLinux-portable-linux-x86_64.tar.gz",
            filename: "GoForLinux-portable-linux-x86_64.tar.gz",
            url: `${downloadBase}/GoForLinux-portable-linux-x86_64.tar.gz`,
          },
        ],
        cliAsset: "gfl-linux-x86_64",
        cliUrl: `${downloadBase}/gfl-linux-x86_64`,
        cliBinary: "./gfl-linux-x86_64",
        releasesPageUrl: pageUrl,
      };
    case "windows":
    default:
      return {
        os: "windows",
        osLabel: "Windows",
        primaryAsset: "GoForLinux-setup-x64.exe",
        primaryUrl: `${downloadBase}/GoForLinux-setup-x64.exe`,
        secondaryDownloads: [
          {
            id: "win-portable",
            label: "GoForLinux-portable-x64.zip",
            filename: "GoForLinux-portable-x64.zip",
            url: `${downloadBase}/GoForLinux-portable-x64.zip`,
          },
          {
            id: "win-msi",
            label: "GoForLinux-x64.msi",
            filename: "GoForLinux-x64.msi",
            url: `${downloadBase}/GoForLinux-x64.msi`,
          },
        ],
        cliAsset: "gfl.exe",
        cliUrl: `${downloadBase}/gfl.exe`,
        cliBinary: ".\\gfl.exe",
        releasesPageUrl: pageUrl,
      };
  }
}
