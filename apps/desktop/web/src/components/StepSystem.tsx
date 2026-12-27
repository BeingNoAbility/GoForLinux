import { HardDrive, ShieldCheck, Sparkles, Usb } from "lucide-react";
import { pickI18n } from "../i18n";
import { useAppStore } from "../store/appStore";
import { PersonalizeDesktopPanel } from "./PersonalizeDesktopPanel";

export function StepSystem() {
  const t = useAppStore((s) => s.t);
  const uiLang = useAppStore((s) => s.uiLang);
  const isTauri = useAppStore((s) => s.isTauri);
  const catalog = useAppStore((s) => s.catalog);
  const distroId = useAppStore((s) => s.distroId);
  const output = useAppStore((s) => s.output);
  const lastPrimaryMode = useAppStore((s) => s.lastPrimaryMode);
  const setOutputMode = useAppStore((s) => s.setOutputMode);

  const distro =
    catalog.distros.find((d) => d.id === distroId) ?? catalog.distros[0];
  const activePrimary =
    output.mode === "usb_uefi" ||
    output.mode === "linux_to_go" ||
    output.mode === "raw_iso_pass_through"
      ? output.mode
      : lastPrimaryMode;
  const isRawIso = activePrimary === "raw_iso_pass_through";
  const isLinuxToGo = activePrimary === "linux_to_go";
  const isInstaller = activePrimary === "usb_uefi";

  return (
    <div className="space-y-5">
      <div>
        <h1 className="text-xl font-semibold tracking-tight">{t.system.title}</h1>
        <p className="text-sm text-fg-secondary mt-1">{t.system.subtitle}</p>
      </div>

      {/* Primary Mode Cards (Single Authoritative Mode Entry Point) */}
      <section
        className={`grid grid-cols-1 gap-3 ${isTauri ? "" : "@3xl:grid-cols-2"}`}
      >
        <button
          type="button"
          onClick={() => setOutputMode("usb_uefi")}
          aria-pressed={isInstaller}
          className={`w-full min-w-0 overflow-hidden flex flex-col items-start justify-start text-left p-3.5 sm:p-4 rounded-xl border transition cursor-pointer shadow-card gap-1.5 ${
            isInstaller
              ? "bg-surface-2 border-accent-solid ring-1 ring-accent-solid"
              : "bg-surface-2 border-border-subtle hover:border-border-control"
          }`}
        >
          <div className="w-full min-w-0 flex items-center">
            <span className="inline-flex items-center gap-1.5 max-w-full min-w-0 text-xs font-semibold px-2.5 py-0.5 rounded-xl bg-accent-soft text-accent-fg border border-accent-border">
              <Sparkles className="w-3 h-3 shrink-0" aria-hidden="true" />
              <span className="min-w-0 whitespace-normal leading-snug">
                {pickI18n(distro?.scene_badge_i18n, uiLang, t.system.flagshipBadge)}
              </span>
            </span>
          </div>
          <div className="font-semibold text-sm text-fg-primary">
            {t.system.modeFlagship}
          </div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.system.modeFlagshipDesc}
          </p>
        </button>

        <button
          type="button"
          onClick={() => setOutputMode("linux_to_go")}
          aria-pressed={isLinuxToGo}
          className={`w-full min-w-0 overflow-hidden flex flex-col items-start justify-start text-left p-3.5 sm:p-4 rounded-xl border transition cursor-pointer shadow-card gap-1.5 ${
            isLinuxToGo
              ? "bg-surface-2 border-accent-solid ring-1 ring-accent-solid"
              : "bg-surface-2 border-border-subtle hover:border-border-control"
          }`}
        >
          <div className="w-full min-w-0 flex items-center">
            <span className="inline-flex items-center gap-1.5 max-w-full min-w-0 text-xs font-semibold px-2.5 py-0.5 rounded-xl bg-success-soft text-success-fg border border-success-border">
              <HardDrive className="w-3 h-3 shrink-0" aria-hidden="true" />
              <span className="min-w-0 whitespace-normal leading-snug">
                {t.system.modeLinuxToGoBadge}
              </span>
            </span>
          </div>
          <div className="font-semibold text-sm text-fg-primary">
            {t.system.modeLinuxToGo}
          </div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.system.modeLinuxToGoDesc}
          </p>
        </button>

        {isTauri && (
          <button
            type="button"
            onClick={() => setOutputMode("raw_iso_pass_through")}
            aria-pressed={isRawIso}
            className={`w-full min-w-0 overflow-hidden flex flex-col items-start justify-start text-left p-3.5 sm:p-4 rounded-xl border transition cursor-pointer shadow-card gap-1.5 ${
              isRawIso
                ? "bg-surface-2 border-accent-solid ring-1 ring-accent-solid"
                : "bg-surface-2 border-border-subtle hover:border-border-control"
            }`}
          >
            <div className="inline-flex items-center gap-1.5 text-xs font-semibold px-2 py-0.5 rounded-xl bg-surface-1 text-fg-secondary border border-border-subtle">
              <Usb className="w-3 h-3 text-accent-fg shrink-0" aria-hidden="true" />
              <span>Tier 2</span>
            </div>
            <div className="font-semibold text-sm text-fg-primary">
              {t.system.modeRawIso}
            </div>
            <p className="text-xs text-fg-secondary leading-relaxed">
              {t.system.modeRawIsoDesc}
            </p>
          </button>
        )}
      </section>

      {!isRawIso && (
        <>
          {/* Compact Host Isolation Assurance for Linux To Go */}
          {isLinuxToGo && (
            <section className="rounded-xl bg-success-soft border border-success-border p-3.5 flex items-start gap-2.5">
              <ShieldCheck className="w-4 h-4 text-success-fg shrink-0 mt-0.5" aria-hidden="true" />
              <div className="space-y-0.5 min-w-0">
                <h2 className="text-xs font-semibold text-success-fg">
                  {t.system.togoHostSafeTitle}
                </h2>
                <p className="text-xs text-fg-secondary leading-relaxed">
                  {t.system.togoHostSafeDesc}
                </p>
              </div>
            </section>
          )}

          {/* Pure Look & Feel Presets + GNOME 50 Personalization (100% Desktop ≡ Web) */}
          <PersonalizeDesktopPanel />
        </>
      )}
    </div>
  );
}
