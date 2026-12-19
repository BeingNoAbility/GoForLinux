import { HardDriveDownload } from "lucide-react";
import { useEnvironment, useIntentConfig, useIsBusy } from "../../state/wizardStore";
import { Toggle } from "../ui/Toggle";

export interface OfflineBundleToggleCardProps {
  variant: "guided" | "expert";
  className?: string;
}

/**
 * Shared offline-package pre-bundling toggle card.
 *
 * - Automatically hides on Web (`!isTauri`) and in `vm_seed` mode (which only writes a ~1 MiB seed ISO).
 * - `guided`: strictly jargon-free plain language (zero `GFLCACHE` / `Flatpak` / `DEB` / `RPM` tokens).
 * - `expert`: clear technical summary with recommended drive capacity badge.
 */
export function OfflineBundleToggleCard({
  variant,
  className = "",
}: OfflineBundleToggleCardProps) {
  const { isTauri, t } = useEnvironment();
  const isBusy = useIsBusy();
  const { output, setOutput } = useIntentConfig();

  if (!isTauri || output.mode === "vm_seed") {
    return null;
  }

  const checked = Boolean(output.bundle_offline_packages);
  const title =
    variant === "guided"
      ? t.guided.appsStep.offlineTitle
      : t.flashExtras.bundleOfflineTitle;
  const description =
    variant === "guided"
      ? t.guided.appsStep.offlineDesc
      : t.flashExtras.bundleOfflineDesc;

  return (
    <div
      className={`rounded-xl border border-border-subtle bg-surface-2 shadow-card p-4 ${className}`}
      data-testid="offline-bundle-toggle-card"
    >
      <div className="flex items-start gap-3">
        <div className="w-8 h-8 rounded-lg bg-accent-soft border border-accent-border flex items-center justify-center shrink-0 mt-0.5">
          <HardDriveDownload
            className="w-4 h-4 text-accent-fg"
            aria-hidden="true"
          />
        </div>
        <div className="flex-1 min-w-0 space-y-1.5">
          {variant === "expert" && (
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[11px] font-semibold px-2 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border">
                {t.flashExtras.bundleOfflineBadge}
              </span>
            </div>
          )}
          <Toggle
            checked={checked}
            disabled={isBusy}
            onChange={(next) => setOutput({ bundle_offline_packages: next })}
            label={title}
            description={description}
          />
        </div>
      </div>
    </div>
  );
}
