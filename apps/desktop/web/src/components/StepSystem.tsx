import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Cpu,
  Film,
  Gamepad2,
  Info,
  Keyboard,
  LayoutPanelTop,
  ShieldCheck,
  Sparkles,
  Type,
  Wifi,
} from "lucide-react";
import { pickI18n } from "../i18n";
import { useWizard } from "../state/wizardStore";
import type { AdvisoryCode, ImePreset } from "../types/gfl";

function formatGiB(bytes: number): string {
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
}

const STEP1_ADVISORY_CODES = new Set<AdvisoryCode>([
  "legacy_bios_detected",
  "intel_rst_vmd_active",
  "nvidia_secure_boot",
]);

export function StepSystem() {
  const {
    uiLang,
    t,
    catalog,
    hostPreflight,
    distroId,
    setDistroId,
    experience,
    setExperience,
  } = useWizard();

  const distros = catalog?.distros ?? [];
  const step1Advisories =
    hostPreflight?.advisories.filter((a) => STEP1_ADVISORY_CODES.has(a.code)) ??
    [];

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-bold text-white tracking-tight">
          {t.step1.title}
        </h1>
        <p className="text-sm text-slate-400 mt-1">{t.step1.subtitle}</p>
      </div>

      {/* Host Hardware Readiness Scan */}
      {hostPreflight && (
        <section className="rounded-2xl bg-slate-900/75 border border-slate-800 p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-semibold text-slate-200">
              <ShieldCheck className="w-4 h-4 text-emerald-400" />
              <span>{t.preflight.step1Title}</span>
            </div>
            <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
              <span
                className={`px-2 py-0.5 rounded-full border font-medium ${
                  hostPreflight.firmware === "uefi"
                    ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-300"
                    : hostPreflight.firmware === "legacy_bios"
                      ? "bg-amber-500/15 border-amber-500/35 text-amber-300"
                      : "bg-slate-800 border-slate-700 text-slate-300"
                }`}
              >
                {hostPreflight.firmware === "uefi"
                  ? t.preflight.firmwareUefi
                  : hostPreflight.firmware === "legacy_bios"
                    ? t.preflight.firmwareLegacy
                    : t.preflight.firmwareUnknown}
              </span>

              {hostPreflight.secure_boot !== null && (
                <span className="px-2 py-0.5 rounded-full bg-cyan-500/10 border border-cyan-500/30 text-cyan-300 font-medium">
                  {hostPreflight.secure_boot
                    ? t.preflight.secureBootOn
                    : t.preflight.secureBootOff}
                </span>
              )}

              {hostPreflight.gpus.map((gpu) => (
                <span
                  key={`${gpu.vendor}-${gpu.name}`}
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-slate-950 border border-slate-800 text-slate-200"
                >
                  <Cpu className="w-3 h-3 text-emerald-400" />
                  {gpu.name}
                </span>
              ))}

              {hostPreflight.wifi_adapters.some(
                (w) => w.support === "supported",
              ) && (
                <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-emerald-300">
                  <Wifi className="w-3 h-3" />
                  {t.preflight.wifiReady}
                </span>
              )}
            </div>
          </div>

          {step1Advisories.length > 0 && (
            <div className="space-y-2">
              {step1Advisories.map((adv) => {
                const isBlocker = adv.severity === "blocker";
                const isWarning = adv.severity === "warning";
                const recommendedDistro = adv.recommended_distro_id
                  ? distros.find((d) => d.id === adv.recommended_distro_id)
                  : undefined;
                const showSwitch =
                  Boolean(recommendedDistro) &&
                  adv.recommended_distro_id !== distroId;
                const localized = t.preflight.advisoryCopy[adv.code];
                const advTitle =
                  uiLang === "en" && adv.title
                    ? adv.title
                    : (localized?.title ?? adv.title);
                const advDetail =
                  uiLang === "en" && adv.detail
                    ? adv.detail
                    : (localized?.detail ?? adv.detail);

                return (
                  <div
                    key={adv.code}
                    className={`rounded-xl p-3 border text-xs flex flex-col sm:flex-row sm:items-center justify-between gap-3 ${
                      isBlocker
                        ? "bg-rose-500/10 border-rose-500/40 text-rose-100"
                        : isWarning
                          ? "bg-amber-500/10 border-amber-500/35 text-amber-100"
                          : "bg-cyan-500/10 border-cyan-500/30 text-slate-200"
                    }`}
                  >
                    <div className="flex items-start gap-2.5">
                      {isBlocker || isWarning ? (
                        <AlertTriangle
                          className={`w-4 h-4 shrink-0 mt-0.5 ${
                            isBlocker ? "text-rose-400" : "text-amber-400"
                          }`}
                        />
                      ) : (
                        <Info className="w-4 h-4 text-cyan-400 shrink-0 mt-0.5" />
                      )}
                      <div className="space-y-0.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <span
                            className={`text-[10px] font-bold uppercase tracking-wider px-1.5 py-0.5 rounded ${
                              isBlocker
                                ? "bg-rose-500/25 text-rose-200"
                                : isWarning
                                  ? "bg-amber-500/25 text-amber-200"
                                  : "bg-cyan-500/20 text-cyan-200"
                            }`}
                          >
                            {t.preflight.severity[adv.severity]}
                          </span>
                          <strong className="font-semibold text-white">
                            {advTitle}
                          </strong>
                        </div>
                        <p className="text-[11px] text-slate-300 leading-relaxed">
                          {advDetail}
                        </p>
                      </div>
                    </div>

                    {showSwitch && recommendedDistro && (
                      <button
                        type="button"
                        onClick={() => setDistroId(recommendedDistro.id)}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-emerald-500 hover:bg-emerald-400 text-slate-950 transition cursor-pointer shrink-0 self-start sm:self-center"
                      >
                        <span>
                          {t.preflight.switchToPrefix} {recommendedDistro.name}
                        </span>
                        <ArrowRight className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>
      )}

      {/* Distro Cards */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
        {distros.map((d) => {
          const selected = d.id === distroId;
          const badge = pickI18n(d.scene_badge_i18n, uiLang, d.name);
          const summary = pickI18n(d.summary_i18n, uiLang, "");
          return (
            <button
              key={d.id}
              type="button"
              onClick={() => setDistroId(d.id)}
              className={`text-left rounded-2xl p-5 border transition relative cursor-pointer ${
                selected
                  ? "bg-gradient-to-br from-emerald-500/15 via-slate-900 to-slate-900 border-emerald-500/70 shadow-lg shadow-emerald-500/10"
                  : "bg-slate-900/70 hover:bg-slate-900 border-slate-800 hover:border-slate-700"
              }`}
            >
              <div className="flex items-start justify-between gap-3">
                <div>
                  <span className="inline-flex items-center gap-1 text-[11px] font-semibold px-2.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                    <Sparkles className="w-3 h-3" />
                    {badge}
                  </span>
                  <h2 className="text-lg font-bold text-white mt-2.5">
                    {d.name}
                  </h2>
                </div>
                <div
                  className={`w-6 h-6 rounded-full flex items-center justify-center shrink-0 ${
                    selected
                      ? "bg-emerald-400 text-slate-950"
                      : "border border-slate-700 text-transparent"
                  }`}
                >
                  <CheckCircle2 className="w-4 h-4" />
                </div>
              </div>

              <p className="text-xs text-slate-300 leading-relaxed mt-2.5">
                {summary}
              </p>

              <div className="mt-4 pt-3 border-t border-slate-800/80 flex flex-wrap items-center gap-4 text-[11px] text-slate-400">
                <span>
                  {t.step1.isoSize}:{" "}
                  <strong className="text-slate-200">
                    {formatGiB(d.iso.size_bytes)}
                  </strong>
                </span>
                <span>
                  {t.step1.arch}:{" "}
                  <strong className="text-slate-200">{d.arch}</strong>
                </span>
                <span className="text-cyan-300 font-mono text-[10px]">
                  {d.adapter}
                </span>
              </div>
            </button>
          );
        })}
      </div>

      {/* Desktop Experience Tweaks */}
      <section className="rounded-2xl bg-slate-900/70 border border-slate-800 p-5 space-y-4">
        <h3 className="text-sm font-semibold text-white">
          {t.step1.experienceTitle}
        </h3>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
          <ToggleCard
            icon={<LayoutPanelTop className="w-4 h-4 text-cyan-400" />}
            title={t.step1.windowsLike}
            desc={t.step1.windowsLikeDesc}
            checked={experience.windows_like_desktop}
            onChange={(v) => setExperience({ windows_like_desktop: v })}
          />
          <ToggleCard
            icon={<Cpu className="w-4 h-4 text-emerald-400" />}
            title={t.step1.autoGpu}
            desc={t.step1.autoGpuDesc}
            checked={experience.auto_gpu_driver}
            onChange={(v) => setExperience({ auto_gpu_driver: v })}
          />
          <ToggleCard
            icon={<Film className="w-4 h-4 text-amber-400" />}
            title={t.step1.codecs}
            desc={t.step1.codecsDesc}
            checked={experience.multimedia_codecs}
            onChange={(v) => setExperience({ multimedia_codecs: v })}
          />
          <ToggleCard
            icon={<Gamepad2 className="w-4 h-4 text-purple-400" />}
            title={t.step1.gamingReady}
            desc={t.step1.gamingReadyDesc}
            checked={experience.gaming_ready}
            onChange={(v) => setExperience({ gaming_ready: v })}
          />
          <ToggleCard
            icon={<Type className="w-4 h-4 text-pink-400" />}
            title={t.step1.cjkFonts}
            desc={t.step1.cjkFontsDesc}
            checked={experience.cjk_font_tuning}
            onChange={(v) => setExperience({ cjk_font_tuning: v })}
          />

          {/* Wayland-native IME Selector */}
          <div className="rounded-xl bg-slate-950/70 border border-slate-800/90 p-3.5 flex flex-col justify-between gap-2">
            <div className="flex items-center gap-2">
              <Keyboard className="w-4 h-4 text-cyan-400 shrink-0" />
              <label
                htmlFor="ime-select"
                className="text-xs font-semibold text-slate-100"
              >
                {t.step1.imeLabel}
              </label>
            </div>
            <select
              id="ime-select"
              value={experience.ime_preset}
              onChange={(e) =>
                setExperience({ ime_preset: e.target.value as ImePreset })
              }
              className="w-full rounded-lg bg-slate-900 border border-slate-700 px-3 py-2 text-xs text-slate-100 focus:outline-none focus:border-emerald-500"
            >
              <option value="none">{t.step1.imes.none}</option>
              <option value="pinyin">{t.step1.imes.pinyin}</option>
              <option value="mozc">{t.step1.imes.mozc}</option>
              <option value="hangul">{t.step1.imes.hangul}</option>
            </select>
          </div>
        </div>
      </section>
    </div>
  );
}

function ToggleCard({
  icon,
  title,
  desc,
  checked,
  onChange,
}: {
  icon: React.ReactNode;
  title: string;
  desc: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <label className="rounded-xl bg-slate-950/70 hover:bg-slate-950 border border-slate-800/90 p-3.5 flex items-start gap-3 cursor-pointer transition">
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        className="mt-1 h-4 w-4 rounded border-slate-700 bg-slate-900 text-emerald-500 focus:ring-emerald-500/40"
      />
      <div className="space-y-1">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-slate-100">
          {icon}
          <span>{title}</span>
        </div>
        <p className="text-[11px] text-slate-400 leading-relaxed">{desc}</p>
      </div>
    </label>
  );
}
