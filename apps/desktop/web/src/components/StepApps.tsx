import { useEffect, useState } from "react";
import {
  BadgeCheck,
  Boxes,
  Check,
  Package,
  Plus,
  Search,
  X,
} from "lucide-react";
import { pickI18n } from "../i18n";
import { gflApi } from "../lib/ipc";
import { useWizard } from "../state/wizardStore";
import type { FlathubAppCard } from "../types/gfl";

export function StepApps() {
  const {
    uiLang,
    t,
    catalog,
    localization,
    proxy,
    software,
    togglePreset,
    toggleCuratedApp,
    toggleFlatpakApp,
    knownFlatpaks,
    registerFlatpakCards,
  } = useWizard();

  const [query, setQuery] = useState("");
  const [results, setResults] = useState<FlathubAppCard[]>([]);
  const [searching, setSearching] = useState(false);

  const region = localization.region_profile;
  const presets = (catalog?.curated_presets ?? []).filter(
    (p) => p.regions.includes("*") || p.regions.includes(region),
  );
  const curatedApps = (catalog?.curated_apps ?? []).filter(
    (a) => a.regions.includes("*") || a.regions.includes(region),
  );

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(async () => {
      setSearching(true);
      try {
        const cards = await gflApi.flathubSearch(query, 12, proxy);
        if (!cancelled) {
          setResults(cards);
          registerFlatpakCards(cards);
        }
      } catch {
        if (!cancelled) setResults([]);
      } finally {
        if (!cancelled) setSearching(false);
      }
    }, 220);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [query, proxy, registerFlatpakCards]);

  const totalSelected =
    software.preset_ids.length +
    software.curated_ids.length +
    software.flatpak_ids.length;

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-bold text-white tracking-tight">
          {t.step3.title}
        </h1>
        <p className="text-sm text-slate-400 mt-1">{t.step3.subtitle}</p>
      </div>

      {/* Selected Summary Strip */}
      <div className="rounded-2xl bg-slate-900/80 border border-slate-800 p-4">
        <div className="text-xs font-semibold text-slate-300 mb-2">
          {t.step3.selectedTitle} ({totalSelected})
        </div>
        {totalSelected === 0 ? (
          <p className="text-xs text-slate-500">{t.step3.noAppsSelected}</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {software.preset_ids.map((id) => {
              const p = catalog?.curated_presets.find((x) => x.id === id);
              return (
                <button
                  key={`preset-${id}`}
                  type="button"
                  onClick={() => togglePreset(id)}
                  className="inline-flex items-center gap-1 text-xs px-2.5 py-1 rounded-full bg-emerald-500/15 text-emerald-200 border border-emerald-500/35 hover:bg-emerald-500/25 cursor-pointer"
                >
                  <span>{pickI18n(p?.name_i18n, uiLang, id)}</span>
                  <X className="w-3 h-3" />
                </button>
              );
            })}
            {software.curated_ids.map((id) => {
              const a = catalog?.curated_apps.find((x) => x.id === id);
              return (
                <button
                  key={`native-${id}`}
                  type="button"
                  onClick={() => toggleCuratedApp(id)}
                  className="inline-flex items-center gap-1 text-xs px-2.5 py-1 rounded-full bg-cyan-500/15 text-cyan-200 border border-cyan-500/35 hover:bg-cyan-500/25 cursor-pointer"
                >
                  <span>{a?.name ?? id}</span>
                  <X className="w-3 h-3" />
                </button>
              );
            })}
            {software.flatpak_ids.map((id) => {
              const card = knownFlatpaks[id];
              return (
                <button
                  key={`fp-${id}`}
                  type="button"
                  onClick={() => toggleFlatpakApp(id)}
                  className="inline-flex items-center gap-1 text-xs px-2.5 py-1 rounded-full bg-purple-500/15 text-purple-200 border border-purple-500/35 hover:bg-purple-500/25 cursor-pointer"
                >
                  <span>{card?.name ?? id}</span>
                  <X className="w-3 h-3" />
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* Starter Bundles */}
      <section className="space-y-3">
        <div className="flex items-center gap-2 text-sm font-semibold text-white">
          <Boxes className="w-4 h-4 text-emerald-400" />
          <h2>{t.step3.presetsTitle}</h2>
        </div>
        <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
          {presets.map((p) => {
            const active = software.preset_ids.includes(p.id);
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => togglePreset(p.id)}
                className={`text-left rounded-xl p-4 border transition cursor-pointer ${
                  active
                    ? "bg-emerald-500/15 border-emerald-500/60"
                    : "bg-slate-900/60 hover:bg-slate-900 border-slate-800"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-bold text-white">
                    {pickI18n(p.name_i18n, uiLang, p.id)}
                  </span>
                  <span
                    className={`w-5 h-5 rounded-md flex items-center justify-center ${
                      active
                        ? "bg-emerald-400 text-slate-950"
                        : "bg-slate-800 text-slate-400"
                    }`}
                  >
                    {active ? (
                      <Check className="w-3.5 h-3.5" />
                    ) : (
                      <Plus className="w-3.5 h-3.5" />
                    )}
                  </span>
                </div>
                <p className="text-[11px] text-slate-400 mt-1.5 leading-relaxed">
                  {pickI18n(p.description_i18n, uiLang, "")}
                </p>
              </button>
            );
          })}
        </div>
      </section>

      {/* Curated Native Apps */}
      <section className="space-y-3">
        <div className="flex items-center gap-2 text-sm font-semibold text-white">
          <Package className="w-4 h-4 text-cyan-400" />
          <h2>{t.step3.curatedTitle}</h2>
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
          {curatedApps.map((a) => {
            const active = software.curated_ids.includes(a.id);
            return (
              <button
                key={a.id}
                type="button"
                onClick={() => toggleCuratedApp(a.id)}
                className={`text-left rounded-xl p-3.5 border transition cursor-pointer ${
                  active
                    ? "bg-cyan-500/15 border-cyan-500/60"
                    : "bg-slate-900/60 hover:bg-slate-900 border-slate-800"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-bold text-white">{a.name}</span>
                  <span className="text-[10px] uppercase tracking-wider px-1.5 py-0.5 rounded bg-slate-800 text-slate-400">
                    {a.category}
                  </span>
                </div>
                <p className="text-[11px] text-slate-400 mt-1.5 leading-relaxed">
                  {pickI18n(a.description_i18n, uiLang, "")}
                </p>
              </button>
            );
          })}
        </div>
      </section>

      {/* Flathub Search */}
      <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-sm font-semibold text-white">
            {t.step3.flathubTitle}
          </h2>
          {searching && (
            <span className="text-xs text-cyan-400">{t.step3.searching}</span>
          )}
        </div>

        <div className="relative">
          <Search className="w-4 h-4 text-slate-400 absolute left-3.5 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            aria-label={t.step3.flathubTitle}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t.step3.searchPlaceholder}
            className="w-full rounded-xl bg-slate-950 border border-slate-700 pl-10 pr-4 py-2.5 text-xs text-white focus:outline-none focus:border-emerald-500"
          />
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3">
          {results.map((card) => {
            const active = software.flatpak_ids.includes(card.app_id);
            return (
              <button
                key={card.app_id}
                type="button"
                onClick={() => toggleFlatpakApp(card)}
                className={`text-left rounded-xl p-3.5 border transition flex items-start justify-between gap-3 cursor-pointer ${
                  active
                    ? "bg-purple-500/15 border-purple-500/60"
                    : "bg-slate-950/70 hover:bg-slate-950 border-slate-800"
                }`}
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-xs font-semibold text-white truncate">
                      {card.name}
                    </span>
                    {card.verified && (
                      <span
                        title={t.step3.verified}
                        className="text-emerald-400 shrink-0"
                      >
                        <BadgeCheck className="w-3.5 h-3.5" />
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] text-slate-400 line-clamp-2 mt-1">
                    {card.summary}
                  </p>
                  <span className="block text-[10px] font-mono text-slate-500 truncate mt-1.5">
                    {card.app_id}
                  </span>
                </div>
                <span
                  className={`w-6 h-6 rounded-lg flex items-center justify-center shrink-0 ${
                    active
                      ? "bg-purple-400 text-slate-950"
                      : "bg-slate-800 text-slate-300"
                  }`}
                >
                  {active ? (
                    <Check className="w-3.5 h-3.5" />
                  ) : (
                    <Plus className="w-3.5 h-3.5" />
                  )}
                </span>
              </button>
            );
          })}
        </div>
      </section>
    </div>
  );
}
