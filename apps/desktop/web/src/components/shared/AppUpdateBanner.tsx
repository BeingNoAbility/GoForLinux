import { ArrowUpRight, Sparkles, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { gflApi } from "../../lib/ipc";
import { isValidOfficialReleaseUrl } from "../../lib/validation";
import { useEnvStore } from "../../stores/envStore";

export function AppUpdateBanner({ maxWidthClass = "max-w-3xl" }: { maxWidthClass?: string }) {
  const { isTauri, availableUpdate, updateBannerDismissed, dismissUpdateBanner, copy } =
    useEnvStore(
      useShallow((s) => ({
        isTauri: s.isTauri,
        availableUpdate: s.availableUpdate,
        updateBannerDismissed: s.updateBannerDismissed,
        dismissUpdateBanner: s.dismissUpdateBanner,
        copy: s.t.v05.updateBanner,
      })),
    );

  if (
    !isTauri ||
    !availableUpdate ||
    updateBannerDismissed ||
    !isValidOfficialReleaseUrl(availableUpdate.release_url)
  ) {
    return null;
  }

  const releaseUrl = availableUpdate.release_url;

  return (
    <div
      data-testid="app-update-banner"
      className="shrink-0 bg-accent-soft border-b border-accent-border px-4 py-2"
    >
      <div
        className={`${maxWidthClass} mx-auto flex items-center justify-between gap-2 text-xs`}
      >
        <div className="flex flex-wrap items-center gap-2 min-w-0 text-accent-fg font-medium">
          <Sparkles className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
          <span>
            {copy.availablePrefix}{" "}
            <strong className="font-mono">v{availableUpdate.latest_version}</strong>
            <span className="text-fg-muted ml-1.5 font-mono">
              (v{availableUpdate.current_version})
            </span>
          </span>
          <a
            href={releaseUrl}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(ev) => {
              ev.preventDefault();
              void gflApi.openReleasePage(releaseUrl).catch(() => {});
            }}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-accent-solid hover:bg-accent-hover text-accent-on font-semibold transition"
          >
            <span>{copy.viewReleaseBtn}</span>
            <ArrowUpRight className="w-3 h-3" aria-hidden="true" />
          </a>
        </div>
        <button
          type="button"
          onClick={dismissUpdateBanner}
          aria-label={copy.dismissLabel}
          className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer shrink-0"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
}
