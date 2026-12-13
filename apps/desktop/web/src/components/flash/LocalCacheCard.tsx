import { useState } from "react";
import { ChevronDown, ChevronUp, Database, Trash2 } from "lucide-react";
import type { Dictionary } from "../../i18n/en";
import type { IsoCacheStatus, OfflineCacheStatus } from "../../types/gfl";
import { formatSize } from "./PartitionBlueprints";

export interface LocalCacheCardProps {
  isoCache: IsoCacheStatus | null;
  deleteCachedIsoFile: (filename: string) => Promise<void>;
  offlineCache: OfflineCacheStatus | null;
  clearingOfflineCache: boolean;
  refreshOfflineCache: () => Promise<void>;
  clearOfflineCacheFiles: () => Promise<void>;
  t: Dictionary;
}

export function LocalCacheCard({
  isoCache,
  deleteCachedIsoFile,
  offlineCache,
  clearingOfflineCache,
  refreshOfflineCache,
  clearOfflineCacheFiles,
  t,
}: LocalCacheCardProps) {
  const [open, setOpen] = useState(false);

  const totalLocalCacheBytes =
    (isoCache?.total_bytes ?? 0) + (offlineCache?.total_bytes ?? 0);
  const hasAnyCachedData =
    (isoCache?.entries.length ?? 0) > 0 ||
    (offlineCache?.total_bytes ?? 0) > 0 ||
    (offlineCache?.direct_packages.length ?? 0) > 0 ||
    (offlineCache?.ostree_objects_count ?? 0) > 0;

  return (
    <section className="rounded-lg bg-surface-2 border border-white/[0.08] px-3.5 py-2.5 space-y-2.5">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => {
          const next = !open;
          setOpen(next);
          if (next) {
            void refreshOfflineCache();
          }
        }}
        className="w-full flex items-center justify-between gap-2 text-xs cursor-pointer"
      >
        <span className="inline-flex items-center gap-2 font-semibold text-zinc-200 min-w-0">
          <Database className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
          <span className="truncate">{t.flashExtras.cacheDrawer.title}</span>
        </span>
        <span className="inline-flex items-center gap-2 shrink-0">
          <span
            className={`text-[11px] font-mono tabular-nums px-1.5 py-0.5 rounded ${
              hasAnyCachedData
                ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/25"
                : "bg-surface-3 text-zinc-400"
            }`}
          >
            {formatSize(totalLocalCacheBytes)}
          </span>
          {open ? (
            <ChevronUp className="w-3.5 h-3.5 text-zinc-400" />
          ) : (
            <ChevronDown className="w-3.5 h-3.5 text-zinc-400" />
          )}
        </span>
      </button>

      {open && (
        <div className="pt-2 border-t border-white/[0.07] space-y-3 text-xs">
          <div className="space-y-1.5">
            <div className="text-[11px] font-semibold text-zinc-300">
              {t.flashExtras.cacheDrawer.isoSection}
            </div>
            {!isoCache || isoCache.entries.length === 0 ? (
              <div className="text-[11px] text-zinc-500">
                {t.flashExtras.cacheDrawer.isoEmpty}
              </div>
            ) : (
              <div className="space-y-1">
                {isoCache.entries.map((entry) => (
                  <div
                    key={entry.filename}
                    className="rounded bg-surface-3 border border-white/[0.06] px-2.5 py-1.5 flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0 flex items-center gap-2">
                      <span className="font-mono text-[11px] text-zinc-200 truncate">
                        {entry.filename}
                      </span>
                      <span className="text-[10.5px] font-mono tabular-nums text-zinc-400 shrink-0">
                        ({formatSize(entry.size_bytes)})
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => void deleteCachedIsoFile(entry.filename)}
                      className="h-6 px-2 rounded bg-surface-2 hover:bg-rose-500/15 border border-white/[0.09] hover:border-rose-500/35 text-[11px] text-zinc-300 hover:text-rose-200 inline-flex items-center gap-1 shrink-0 cursor-pointer"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>{t.flashExtras.isoCacheClear}</span>
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="pt-2 border-t border-white/[0.06] space-y-1.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[11px] font-semibold text-zinc-300">
                {t.flashExtras.cacheDrawer.offlineSection}
              </span>
              {offlineCache &&
                (offlineCache.total_bytes > 0 ||
                  offlineCache.direct_packages.length > 0 ||
                  offlineCache.ostree_objects_count > 0) && (
                  <button
                    type="button"
                    disabled={clearingOfflineCache}
                    onClick={() => void clearOfflineCacheFiles()}
                    className="h-6 px-2 rounded bg-surface-3 hover:bg-rose-500/15 disabled:opacity-45 border border-white/[0.1] hover:border-rose-500/35 text-[11px] text-zinc-300 hover:text-rose-200 inline-flex items-center gap-1 cursor-pointer"
                  >
                    <Trash2 className="w-3 h-3" />
                    <span>
                      {clearingOfflineCache
                        ? t.flashExtras.cacheDrawer.clearingBtn
                        : t.flashExtras.cacheDrawer.clearOfflineBtn}
                    </span>
                  </button>
                )}
            </div>

            {!offlineCache ||
            (offlineCache.total_bytes === 0 &&
              offlineCache.direct_packages.length === 0 &&
              offlineCache.ostree_objects_count === 0) ? (
              <div className="text-[11px] text-zinc-500">
                {t.flashExtras.cacheDrawer.offlineEmpty}
              </div>
            ) : (
              <div className="rounded bg-surface-3 border border-white/[0.06] px-2.5 py-1.5 space-y-1">
                <div className="font-mono text-[11px] text-emerald-300 tabular-nums">
                  {formatSize(offlineCache.total_bytes)} —{" "}
                  {offlineCache.direct_packages.length} +{" "}
                  {offlineCache.ostree_objects_count}{" "}
                  {t.flashExtras.cacheDrawer.offlineSummary}
                </div>
                {offlineCache.direct_packages.length > 0 && (
                  <div className="text-[10.5px] font-mono text-zinc-400 truncate">
                    {offlineCache.direct_packages
                      .map((p) => p.filename)
                      .join(", ")}
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
