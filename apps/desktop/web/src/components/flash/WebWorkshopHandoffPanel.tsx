import { useState } from "react";
import {
  Check,
  Copy,
  Download,
  Rocket,
  ShieldCheck,
  Sparkles,
  Terminal,
  Usb,
} from "lucide-react";
import type { UiLang } from "../../i18n";
import type { Dictionary } from "../../i18n/en";
import {
  DESKTOP_DOWNLOAD_OS_ORDER,
  getReleaseDownloadProfile,
} from "../../lib/hostPlatform";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
  serializeRecipeJson,
} from "../../lib/recipe";
import { parseSshAuthorizedKeysInput } from "../../lib/validation";
import { useEnvironment } from "../../state/wizardStore";
import type {
  ExperienceConfig,
  LocalizationConfig,
  ProxyConfig,
  RemoteCatalog,
  SoftwareSelection,
  WifiConfig,
} from "../../types/gfl";
import { copyTextToClipboard, makeSafeRecipeFilename } from "../RecipeModal";
import { EmergencyQrCheatSheetCard } from "./EmergencyQrCheatSheetCard";

export function WebWorkshopHandoffPanel({
  catalog,
  distroId,
  distroName,
  includeLiveEntry,
  setIncludeLiveEntry,
  localization,
  experience,
  software,
  recipeTitle,
  displayName,
  username,
  setUsername,
  plainPassword,
  setPlainPassword,
  hostname,
  autoLogin,
  sshKeysInput,
  enableSshServer,
  wifi,
  proxy,
  webCopiedKind,
  setWebCopiedKind,
  uiLang,
  t,
}: {
  catalog: RemoteCatalog | null;
  distroId: string;
  distroName: string;
  includeLiveEntry: boolean;
  setIncludeLiveEntry: (v: boolean) => void;
  localization: LocalizationConfig;
  experience: ExperienceConfig;
  software: SoftwareSelection;
  recipeTitle?: string;
  displayName: string;
  username: string;
  setUsername: (u: string) => void;
  plainPassword: string;
  setPlainPassword: (p: string) => void;
  hostname: string;
  autoLogin: boolean;
  sshKeysInput: string;
  enableSshServer: boolean;
  wifi: WifiConfig | null;
  proxy: ProxyConfig;
  webCopiedKind: "pcDownload" | "mobileLink" | "link" | "cli" | null;
  setWebCopiedKind: (
    v: "pcDownload" | "mobileLink" | "link" | "cli" | null,
  ) => void;
  uiLang: UiLang;
  t: Dictionary;
}) {
  const { webDownloadOs, setWebDownloadOs } = useEnvironment();
  const [buildingZip, setBuildingZip] = useState(false);
  const [zipError, setZipError] = useState<string | null>(null);
  const [lastZipInfo, setLastZipInfo] = useState<{
    filename: string;
    isoFilename: string;
  } | null>(null);

  const downloadProfile = getReleaseDownloadProfile(webDownloadOs);

  const regionProfile = localization.region_profile;
  const recipe = {
    schema_version: 1,
    ...(recipeTitle ? { name: recipeTitle } : {}),
    distro_id: distroId,
    include_live_entry: includeLiveEntry,
    region_profile: regionProfile,
    experience,
    software,
  };

  const handleDownloadVentoyZip = async () => {
    if (!catalog || buildingZip || typeof document === "undefined") return;
    setZipError(null);
    setBuildingZip(true);
    try {
      const { buildBrowserVentoyBundleZip } = await import(
        "../../lib/ventoyBundleZip"
      );
      const built = await buildBrowserVentoyBundleZip({
        catalog,
        distroId,
        includeLiveEntry,
        displayName,
        username,
        plainPassword,
        hostname,
        autoLogin,
        localization,
        experience,
        software,
        recipeName: recipeTitle ?? null,
        wifi,
        proxy,
        sshAuthorizedKeys: parseSshAuthorizedKeysInput(sshKeysInput),
        enableSshServer,
      });
      const blob = new Blob([built.zipBytes as unknown as BlobPart], {
        type: "application/zip",
      });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = built.filename;
      document.body.appendChild(link);
      link.click();
      document.body.removeChild(link);
      window.setTimeout(() => URL.revokeObjectURL(url), 1500);
      setLastZipInfo({
        filename: built.filename,
        isoFilename: built.isoFilename,
      });
    } catch (err: unknown) {
      setZipError(err instanceof Error ? err.message : String(err));
    } finally {
      setBuildingZip(false);
    }
  };

  const shareHash = encodeRecipeShareHash(recipe);
  const shareUrl =
    typeof window !== "undefined" && /^https?:$/i.test(window.location.protocol)
      ? `${window.location.origin}${window.location.pathname}${shareHash}`
      : `https://beingnoability.github.io/GoForLinux/${shareHash}`;
  const deepLink = encodeRecipeDeepLink(recipe);
  const cliSnippet = buildCliInitSnippet(shareUrl, username, webDownloadOs);

  const handleDownloadRecipeJson = () => {
    if (typeof document === "undefined") return;
    const json = serializeRecipeJson(recipe);
    const blob = new Blob([json], { type: "application/json;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = makeSafeRecipeFilename(recipeTitle ?? "", distroId);
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  return (
    <div className="space-y-4">
      <section className="rounded-lg p-3.5 border bg-surface-2 border-emerald-500/30 space-y-2.5">
        <div className="flex items-start gap-2.5">
          <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
          <div className="space-y-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                {t.flashExtras.armingSafeBadge}
              </span>
              <span className="text-[13px] font-semibold text-zinc-100">
                {t.step4.safeModeTitle}
              </span>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.armingSafeSummary}
            </p>
          </div>
        </div>

        <div className="rounded-md bg-emerald-500/[0.06] border border-emerald-500/25 px-3 py-2 flex items-start gap-2 text-xs text-zinc-200 leading-relaxed">
          <Sparkles className="w-3.5 h-3.5 text-emerald-400 shrink-0 mt-0.5" />
          <div>
            <strong className="text-emerald-200">
              {t.step4.modes.linux_to_go}:{" "}
            </strong>
            <span>{t.flashExtras.linuxToGo.panelSubtitle}</span>
          </div>
        </div>

        <div className="pt-2 border-t border-white/[0.07]">
          <button
            type="button"
            role="checkbox"
            aria-checked={includeLiveEntry}
            onClick={() => setIncludeLiveEntry(!includeLiveEntry)}
            className="text-left inline-flex items-start gap-2 text-xs text-zinc-300 cursor-pointer"
          >
            <span
              className={`mt-0.5 w-4 h-4 rounded flex items-center justify-center border shrink-0 ${
                includeLiveEntry
                  ? "bg-emerald-500 border-emerald-500 text-zinc-950"
                  : "bg-surface-3 border-zinc-600 text-transparent"
              }`}
            >
              <Check className="w-3 h-3 stroke-[2.75]" />
            </span>
            <span className="leading-snug">{t.step4.includeLive}</span>
          </button>
        </div>
      </section>

      <section className="rounded-lg bg-surface-2 border border-emerald-500/40 p-4 sm:p-5 space-y-4">
        <div className="flex flex-col sm:flex-row sm:items-start justify-between gap-3">
          <div className="space-y-1.5 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <Rocket className="w-4 h-4 text-emerald-400 shrink-0" />
              <h2 className="text-[14.5px] font-semibold text-zinc-100">
                {t.flashExtras.webHandoffTitle}
              </h2>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.webHandoffBody}
            </p>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <span className="text-[11px] text-zinc-400">
              {t.flashExtras.webOsDownload.targetOsLabel}
            </span>
            <div
              role="tablist"
              aria-label={t.flashExtras.webOsDownload.targetOsLabel}
              className="inline-flex items-center rounded-md bg-surface-3 border border-white/[0.1] p-0.5"
            >
              {DESKTOP_DOWNLOAD_OS_ORDER.map((osKey) => {
                const prof = getReleaseDownloadProfile(osKey);
                const active = webDownloadOs === osKey;
                return (
                  <button
                    key={osKey}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    onClick={() => setWebDownloadOs(osKey)}
                    className={`h-7 px-2.5 rounded text-xs font-medium transition cursor-pointer ${
                      active
                        ? "bg-emerald-500 text-zinc-950 font-semibold"
                        : "text-zinc-300 hover:text-zinc-100"
                    }`}
                  >
                    {prof.osLabel}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="md:hidden">
          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("mobileLink");
              window.setTimeout(() => setWebCopiedKind(null), 2400);
            }}
            className="w-full h-10 px-4 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold text-xs inline-flex items-center justify-center gap-2 transition cursor-pointer"
          >
            {webCopiedKind === "mobileLink" ? (
              <>
                <Check className="w-4 h-4 shrink-0" />
                <span>{t.flashExtras.webMobileCopiedLink}</span>
              </>
            ) : (
              <>
                <Copy className="w-4 h-4 shrink-0" />
                <span>{t.flashExtras.webMobileCopyLinkBtn}</span>
              </>
            )}
          </button>
        </div>

        <div className="hidden md:flex flex-wrap items-center gap-2.5">
          <a
            href={downloadProfile.primaryUrl}
            target="_blank"
            rel="noopener noreferrer"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("pcDownload");
              window.setTimeout(() => setWebCopiedKind(null), 2800);
            }}
            className="h-10 px-4 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold text-[13px] inline-flex items-center gap-2 transition"
          >
            {webCopiedKind === "pcDownload" ? (
              <>
                <Check className="w-4 h-4" />
                <span>{t.flashExtras.webCopiedAndDownloading}</span>
              </>
            ) : (
              <>
                <Download className="w-4 h-4" />
                <span>
                  {t.flashExtras.webOsDownload.primaryBtn[webDownloadOs]}
                </span>
              </>
            )}
          </a>

          <a
            href={deepLink}
            className="h-10 px-3.5 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.12] text-zinc-100 font-medium text-xs inline-flex items-center gap-1.5 transition"
          >
            <Rocket className="w-3.5 h-3.5 text-emerald-400" />
            <span>{t.recipes.openInDesktopBtn}</span>
          </a>
        </div>

        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="text-[11px] text-zinc-400">
            {t.flashExtras.webOsDownload.altFormatsLabel}
          </span>
          {downloadProfile.secondaryDownloads.map((sec) => (
            <a
              key={sec.id}
              href={sec.url}
              target="_blank"
              rel="noopener noreferrer"
              className="h-7 px-2.5 rounded bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.09] font-mono text-[11px] text-zinc-200 inline-flex items-center gap-1 transition"
            >
              <Download className="w-3 h-3 text-emerald-400" />
              <span>{sec.label}</span>
            </a>
          ))}
          <span className="text-[11px] text-zinc-500 pl-1">
            {t.flashExtras.webOsDownload.cliBinaryLabel}
          </span>
          <a
            href={downloadProfile.cliUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="h-7 px-2.5 rounded bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.09] font-mono text-[11px] text-zinc-300 inline-flex items-center gap-1 transition"
          >
            <Terminal className="w-3 h-3 text-zinc-400" />
            <span>{downloadProfile.cliAsset}</span>
          </a>
        </div>

        <div className="flex flex-wrap items-center gap-2 pt-0.5">
          <button
            type="button"
            onClick={handleDownloadRecipeJson}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            <Download className="w-3.5 h-3.5 text-emerald-400" />
            <span>
              {t.recipes.downloadJson} ({distroName.split(" ")[0]})
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(shareUrl);
              setWebCopiedKind("link");
              window.setTimeout(() => setWebCopiedKind(null), 2000);
            }}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            {webCopiedKind === "link" ? (
              <>
                <Check className="w-3.5 h-3.5 text-emerald-400" />
                <span>{t.recipes.copiedShareLink}</span>
              </>
            ) : (
              <>
                <Copy className="w-3.5 h-3.5 text-zinc-400" />
                <span>{t.recipes.copyShareLink}</span>
              </>
            )}
          </button>

          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(cliSnippet);
              setWebCopiedKind("cli");
              window.setTimeout(() => setWebCopiedKind(null), 2000);
            }}
            title={cliSnippet}
            className="h-8 px-3 rounded-md bg-surface-3 hover:bg-[#1a1f28] border border-white/[0.1] text-xs text-zinc-200 inline-flex items-center gap-1.5 transition cursor-pointer"
          >
            {webCopiedKind === "cli" ? (
              <>
                <Check className="w-3.5 h-3.5 text-emerald-400" />
                <span>{t.recipes.copiedCliCmd}</span>
              </>
            ) : (
              <>
                <Terminal className="w-3.5 h-3.5 text-zinc-400" />
                <span>
                  {t.recipes.copyCliCmd} ({downloadProfile.cliBinary})
                </span>
              </>
            )}
          </button>
        </div>

        <div className="rounded-md bg-surface-3 border border-white/[0.08] p-3 space-y-1 select-text">
          <div className="text-xs font-semibold text-emerald-300">
            {t.flashExtras.webOsDownload.trustTipTitle[webDownloadOs]}
          </div>
          <p className="text-[11.5px] text-zinc-300 leading-relaxed font-mono">
            {t.flashExtras.webOsDownload.trustTipBody[webDownloadOs]}
          </p>
        </div>

        <p className="text-[11.5px] text-zinc-400 leading-relaxed pt-1 border-t border-white/[0.07] select-text">
          {t.flashExtras.webDownloadGuideNote}
        </p>
      </section>

      {catalog && (
        <section className="rounded-lg bg-surface-2 border border-white/[0.1] p-4 sm:p-5 space-y-3.5">
          <div className="space-y-1">
            <div className="flex items-center gap-2">
              <Usb className="w-4 h-4 text-emerald-400 shrink-0" />
              <h2 className="text-[13.5px] sm:text-[14px] font-semibold text-zinc-100">
                {t.flashExtras.webVentoyZipTitle}
              </h2>
            </div>
            <p className="text-xs text-zinc-300 leading-relaxed">
              {t.flashExtras.webVentoyZipBody}
            </p>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <input
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              placeholder={t.flashExtras.webVentoyUsernamePlaceholder}
              aria-label={t.flashExtras.webVentoyUsernamePlaceholder}
              className="h-9 rounded-md bg-surface-3 border border-white/[0.12] px-3 text-xs font-mono text-zinc-100 select-text"
            />
            <input
              type="password"
              value={plainPassword}
              onChange={(e) => setPlainPassword(e.target.value)}
              placeholder={t.flashExtras.webVentoyPasswordPlaceholder}
              aria-label={t.flashExtras.webVentoyPasswordPlaceholder}
              className="h-9 rounded-md bg-surface-3 border border-white/[0.12] px-3 text-xs text-zinc-100 select-text"
            />
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            <button
              type="button"
              disabled={buildingZip || [...plainPassword].length < 4}
              onClick={() => void handleDownloadVentoyZip()}
              className="h-9 px-4 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 disabled:opacity-45 border border-emerald-500/45 text-emerald-200 font-semibold text-xs inline-flex items-center gap-2 transition cursor-pointer disabled:cursor-not-allowed"
            >
              <Download className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
              <span>
                {buildingZip
                  ? t.flashExtras.webVentoyBuildingBtn
                  : t.flashExtras.webVentoyDownloadBtn}
              </span>
            </button>
          </div>

          {zipError && (
            <div className="rounded-md bg-rose-500/[0.08] border border-rose-500/35 px-3 py-2 text-xs text-rose-200">
              {zipError}
            </div>
          )}

          {lastZipInfo && (
            <div className="space-y-3 select-text">
              <div className="rounded-md bg-emerald-500/[0.08] border border-emerald-500/30 px-3 py-2.5 space-y-1 text-xs">
                <div className="font-mono font-semibold text-emerald-300 break-all">
                  {t.flashExtras.webVentoyReadyPrefix} {lastZipInfo.filename}
                </div>
                <div className="text-zinc-300 leading-relaxed">
                  {t.flashExtras.webVentoyUnzipHint} (
                  <code className="font-mono text-zinc-100">
                    /ISO/{lastZipInfo.isoFilename}
                  </code>
                  )
                </div>
              </div>

              <EmergencyQrCheatSheetCard
                distroId={distroId}
                distroName={distroName}
                username={username}
                hostname={hostname}
                safetyMode="interactive_storage"
                isLinuxToGo={false}
                hostPreflight={null}
                uiLang={uiLang}
                t={t}
              />
            </div>
          )}
        </section>
      )}
    </div>
  );
}
