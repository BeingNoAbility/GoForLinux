import { useEffect, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Boxes,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Cpu,
  Disc,
  Download,
  Eye,
  Languages,
  Loader2,
  Menu,
  MonitorCog,
  PanelLeftClose,
  PanelLeftOpen,
  Rocket,
  RotateCcw,
  Share2,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Terminal,
  UserCheck,
  Wifi,
  X,
} from "lucide-react";
import { UI_LANG_LABELS, type UiLang } from "../i18n";
import type { Dictionary } from "../i18n/en";
import {
  DESKTOP_DOWNLOAD_OS_ORDER,
  getReleaseDownloadProfile,
} from "../lib/hostPlatform";
import {
  buildCliInitSnippet,
  encodeRecipeDeepLink,
  encodeRecipeShareHash,
} from "../lib/recipe";
import type { WorkbenchSection } from "../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import type { PipelineEvent } from "../types/gfl";
import { PayloadPreviewModal } from "./PayloadPreviewModal";
import { RecipeModal, copyTextToClipboard } from "./RecipeModal";

const SECTION_LIST: WorkbenchSection[] = [
  "system",
  "account",
  "network",
  "apps",
  "flash",
];

const UI_LANG_ORDER: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];

function nextUiLang(cur: UiLang): UiLang {
  const idx = UI_LANG_ORDER.indexOf(cur);
  return UI_LANG_ORDER[(idx + 1) % UI_LANG_ORDER.length] ?? "en";
}

function formatEta(secs: number): string {
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${String(mins).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
}

function formatThroughputTelemetry(
  speedBps?: number | null,
  etaSecs?: number | null,
): string | null {
  const parts: string[] = [];
  if (speedBps && speedBps > 0) {
    parts.push(`${(speedBps / (1024 * 1024)).toFixed(1)} MB/s`);
  }
  if (etaSecs !== null && etaSecs !== undefined && etaSecs >= 0) {
    parts.push(`ETA ${formatEta(etaSecs)}`);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

function summarizePipelineProgress(
  events: PipelineEvent[],
  t: Dictionary,
): { label: string; pct: number; telemetry: string | null } | null {
  const last = events[events.length - 1];
  if (!last) return null;
  const p = t.step4.phases;
  switch (last.phase) {
    case "generating_payload":
      return { label: p.generatingPayload, pct: 8, telemetry: null };
    case "resolving_checksum":
      return { label: p.resolvingChecksum, pct: 12, telemetry: null };
    case "downloading_iso": {
      const pct =
        last.total_bytes > 0
          ? Math.min(
              60,
              Math.round((last.downloaded_bytes / last.total_bytes) * 48) + 12,
            )
          : 28;
      return {
        label: p.downloadingIso.replace(/[:：]\s*$/, ""),
        pct,
        telemetry: formatThroughputTelemetry(last.speed_bps, last.eta_secs),
      };
    }
    case "downloading_offline_packages": {
      const ratio =
        last.item_total > 0 ? last.item_index / last.item_total : 0.5;
      const pct = Math.min(75, Math.round(ratio * 12) + 63);
      return {
        label: `${p.downloadingOfflinePackages} (${last.item_index}/${Math.max(1, last.item_total)})`,
        pct,
        telemetry: last.label || null,
      };
    }
    case "mirror_switched":
      return { label: p.mirrorSwitched, pct: 30, telemetry: null };
    case "verifying_checksum":
      return { label: p.verifyingChecksum, pct: 61, telemetry: null };
    case "checksum_verified":
      return { label: p.checksumVerified, pct: 63, telemetry: null };
    case "formatting_usb":
      return {
        label: p.formattingUsb.replace(/[:：]\s*$/, ""),
        pct: 77,
        telemetry: null,
      };
    case "writing_files": {
      const pct =
        last.bytes_total > 0
          ? Math.min(
              99,
              Math.round((last.bytes_done / last.bytes_total) * 22) + 77,
            )
          : 88;
      return {
        label: `${p.writingFiles} ${last.current_file || "grub.cfg"}`,
        pct,
        telemetry: formatThroughputTelemetry(last.speed_bps, last.eta_secs),
      };
    }
    case "completed":
      return { label: t.step4.doneTitle, pct: 100, telemetry: null };
  }
}

function SidebarBuildDockCard({
  compact = false,
  onNavigate,
}: {
  compact?: boolean;
  onNavigate?: () => void;
}) {
  const { isTauri, t } = useEnvironment();
  const { section, setSection, readiness, safetyMode, output } =
    useIntentConfig();
  const { building, restoringUsb, pipelineEvents, buildResult } =
    useBuildPipeline();

  const handleGoFlash = () => {
    setSection("flash");
    onNavigate?.();
  };

  if (building || restoringUsb) {
    const info = summarizePipelineProgress(pipelineEvents, t);
    const pct = restoringUsb ? 55 : (info?.pct ?? 18);
    const label = restoringUsb
      ? t.usbRestore.restoring
      : (info?.label ?? t.step4.building);

    if (compact) {
      return (
        <button
          type="button"
          onClick={handleGoFlash}
          title={`${label} (${pct}%)`}
          aria-label={`${label} (${pct}%)`}
          className="w-10 h-10 mx-auto rounded-md bg-surface-2 hover:bg-[#1e2229] border border-emerald-500/40 flex flex-col items-center justify-center gap-0.5 text-emerald-300 transition cursor-pointer"
        >
          <Loader2 className="w-4 h-4 animate-spin" />
          <span className="text-[9px] font-mono tabular-nums leading-none">
            {pct}%
          </span>
        </button>
      );
    }

    return (
      <button
        type="button"
        onClick={handleGoFlash}
        className="w-full text-left rounded-md bg-surface-2 hover:bg-[#1e2229] border border-emerald-500/40 p-2.5 space-y-1.5 transition cursor-pointer"
      >
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="inline-flex items-center gap-1.5 font-medium text-emerald-300 truncate">
            <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
            <span className="truncate">{label}</span>
          </span>
          <span className="font-mono tabular-nums text-[11px] text-zinc-300 shrink-0">
            {pct}%
          </span>
        </div>
        {info?.telemetry && !restoringUsb && (
          <div className="text-[11px] font-mono tabular-nums text-zinc-400 truncate">
            {info.telemetry}
          </div>
        )}
        <div className="w-full h-1.5 rounded-full bg-surface-3 overflow-hidden">
          <div
            className="h-full bg-emerald-400 transition-all duration-200"
            style={{ width: `${pct}%` }}
          />
        </div>
      </button>
    );
  }

  if (section === "flash") {
    if (buildResult) {
      if (compact) {
        return (
          <div
            title={t.step4.doneTitle}
            className="w-10 h-9 mx-auto rounded-md bg-emerald-500/[0.12] border border-emerald-500/30 flex items-center justify-center text-emerald-300"
          >
            <CheckCircle2 className="w-4 h-4" />
          </div>
        );
      }
      return (
        <div className="rounded-md bg-emerald-500/[0.08] border border-emerald-500/30 px-2.5 py-2 flex items-center gap-2 text-xs text-emerald-300">
          <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
          <span className="truncate font-medium">{t.step4.doneTitle}</span>
        </div>
      );
    }
    return null;
  }

  const issueCount = readiness.issues.length;
  const isArmed =
    isTauri &&
    output.mode !== "linux_to_go" &&
    safetyMode === "full_wipe_unattended";
  const ctaLabel = isTauri
    ? t.workbench.status.goToBuild
    : t.workbench.status.webGoToExport;

  if (compact) {
    return (
      <button
        type="button"
        onClick={handleGoFlash}
        title={
          issueCount > 0
            ? `${ctaLabel} (${issueCount} ${t.workbench.status.pendingItems})`
            : ctaLabel
        }
        aria-label={ctaLabel}
        className={`relative w-10 h-9 mx-auto rounded-md flex items-center justify-center transition cursor-pointer ${
          isArmed
            ? "bg-rose-500 hover:bg-rose-400 text-white"
            : readiness.canBuild
              ? "bg-emerald-500 hover:bg-emerald-400 text-zinc-950"
              : "bg-surface-2 hover:bg-[#1e2229] border border-white/[0.1] text-zinc-100"
        }`}
      >
        <Rocket className="w-4 h-4" />
        {issueCount > 0 && (
          <span className="absolute -top-1 -right-1 min-w-[15px] h-[15px] px-1 rounded-full bg-amber-500 text-zinc-950 text-[9px] font-mono font-bold flex items-center justify-center">
            {issueCount}
          </span>
        )}
      </button>
    );
  }

  return (
    <button
      type="button"
      onClick={handleGoFlash}
      className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-md text-xs font-semibold transition cursor-pointer ${
        isArmed
          ? "bg-rose-500 hover:bg-rose-400 text-white"
          : readiness.canBuild
            ? "bg-emerald-500 hover:bg-emerald-400 text-zinc-950"
            : "bg-surface-2 hover:bg-[#1e2229] border border-white/[0.1] text-zinc-100"
      }`}
    >
      <span className="inline-flex items-center gap-1.5 truncate">
        <Rocket className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate">{ctaLabel}</span>
      </span>
      {issueCount > 0 ? (
        <span className="text-[11px] font-mono tabular-nums px-1.5 py-0.5 rounded bg-amber-500/20 text-amber-300 shrink-0">
          {issueCount} {t.workbench.status.pendingItems}
        </span>
      ) : (
        <ArrowRight className="w-3.5 h-3.5 shrink-0" />
      )}
    </button>
  );
}

export function WorkbenchShell({ children }: { children: ReactNode }) {
  const {
    isTauri,
    uiLang,
    setUiLang,
    t,
    catalog,
    hostPreflight,
    webDownloadOs,
    setWebDownloadOs,
  } = useEnvironment();
  const {
    isBusy,
    section,
    setSection,
    pendingFocusDomId,
    clearPendingFocus,
    jumpToField,
    distroId,
    includeLiveEntry,
    safetyMode,
    username,
    plainPassword,
    localization,
    wifi,
    experience,
    software,
    selectedAppCount,
    output,
    activeRecipeBanner,
    dismissRecipeBanner,
    resetSavedPreferences,
    readiness,
  } = useIntentConfig();
  const { speedtest, speedtesting, usbDisks } = useDiagnostics();

  const [previewOpen, setPreviewOpen] = useState(false);
  const [recipeModalOpen, setRecipeModalOpen] = useState(false);
  const [preflightDrawerOpen, setPreflightDrawerOpen] = useState(false);
  const [webCopiedKind, setWebCopiedKind] = useState<
    "mobileLink" | "pcDownload" | "cli" | null
  >(null);

  const [mobileDrawerOpen, setMobileDrawerOpen] = useState(false);
  const [desktopCollapsed, setDesktopCollapsed] = useState(false);

  useEffect(() => {
    if (!pendingFocusDomId) return;
    setMobileDrawerOpen(false);
    const timer = window.setTimeout(() => {
      const el = document.getElementById(pendingFocusDomId);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
        if ("focus" in el && typeof el.focus === "function") {
          (el as HTMLElement).focus();
        }
      }
      clearPendingFocus();
    }, 40);
    return () => window.clearTimeout(timer);
  }, [clearPendingFocus, pendingFocusDomId, section]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.key === "Escape" &&
        mobileDrawerOpen &&
        !previewOpen &&
        !recipeModalOpen
      ) {
        setMobileDrawerOpen(false);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === "\\") {
        e.preventDefault();
        if (typeof window !== "undefined" && window.innerWidth < 768) {
          setMobileDrawerOpen((v) => !v);
        } else {
          setDesktopCollapsed((v) => !v);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mobileDrawerOpen, previewOpen, recipeModalOpen]);

  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];
  const enabledTweaksCount = [
    experience.windows_like_desktop,
    experience.auto_gpu_driver,
    experience.multimedia_codecs,
    experience.gaming_ready,
    experience.cjk_font_tuning,
    Boolean(experience.dev_toolchain),
    Boolean(experience.dotfiles_repo?.trim()),
    experience.ime_preset !== "none",
  ].filter(Boolean).length;

  const topIsoMirror = speedtest?.iso.results.find((r) => r.reachable);
  const selectedUsb = usbDisks.find((d) => d.disk_id === output.target_disk_id);

  const actionableAdvisories =
    hostPreflight?.advisories.filter(
      (a) => a.severity === "blocker" || a.severity === "warning",
    ) ?? [];

  const isToGoMode = output.mode === "linux_to_go";
  const isWipeArmed =
    isTauri && !isToGoMode && safetyMode === "full_wipe_unattended";

  const navItems: {
    id: WorkbenchSection;
    shortTitle: string;
    title: string;
    subtitle: string;
    icon: ReactNode;
    status: "ready" | "incomplete" | "error";
    badge?: ReactNode;
    railDotClass?: string;
  }[] = [
    {
      id: "system",
      shortTitle: t.workbench.sections.system,
      title: `1. ${t.workbench.sections.system}`,
      subtitle: `${currentDistro?.name.replace(" Plasma Desktop", "") ?? distroId} · ${enabledTweaksCount} ${t.workbench.subtitles.tweaksSuffix}`,
      icon: <MonitorCog className="w-4 h-4 shrink-0" />,
      status: readiness.sectionStatus.system,
      railDotClass:
        readiness.sectionStatus.system === "error" ? "bg-rose-400" : undefined,
      badge:
        readiness.sectionStatus.system === "error" ? (
          <span className="w-2 h-2 rounded-full bg-rose-400 shrink-0" />
        ) : null,
    },
    {
      id: "account",
      shortTitle: t.workbench.sections.account,
      title: `2. ${t.workbench.sections.account}`,
      subtitle:
        plainPassword.length === 0
          ? isTauri
            ? `${username || "linux"} · ${t.workbench.subtitles.passwordPending}`
            : `${t.regions[localization.region_profile].split(" (")[0]} · ${t.workbench.subtitles.webLocalOnly}`
          : `${username} · ${t.regions[localization.region_profile].split(" (")[0]}`,
      icon: <UserCheck className="w-4 h-4 shrink-0" />,
      status: readiness.sectionStatus.account,
      railDotClass:
        readiness.sectionStatus.account === "error"
          ? "bg-rose-400"
          : readiness.sectionStatus.account === "incomplete"
            ? "bg-amber-400"
            : "bg-emerald-400",
      badge:
        readiness.sectionStatus.account === "error" ? (
          <span className="w-2 h-2 rounded-full bg-rose-400 shrink-0" />
        ) : readiness.sectionStatus.account === "incomplete" ? (
          <span
            title={t.workbench.subtitles.passwordPending}
            className="w-2 h-2 rounded-full bg-amber-400 shrink-0"
          />
        ) : (
          <Check className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
        ),
    },
    {
      id: "network",
      shortTitle: t.workbench.sections.network,
      title: `3. ${t.workbench.sections.network}`,
      subtitle: `${
        topIsoMirror
          ? topIsoMirror.name.split(" (")[0]
          : t.workbench.subtitles.mirrorDefault
      }${isTauri && wifi?.ssid ? ` · ${wifi.ssid}` : ""}`,
      icon: <Wifi className="w-4 h-4 shrink-0" />,
      status: readiness.sectionStatus.network,
      railDotClass:
        readiness.sectionStatus.network === "error" ? "bg-rose-400" : undefined,
      badge: speedtesting ? (
        <Loader2 className="w-3.5 h-3.5 text-zinc-400 animate-spin shrink-0" />
      ) : readiness.sectionStatus.network === "error" ? (
        <span className="w-2 h-2 rounded-full bg-rose-400 shrink-0" />
      ) : null,
    },
    {
      id: "apps",
      shortTitle: t.workbench.sections.apps,
      title: `4. ${t.workbench.sections.apps}`,
      subtitle:
        selectedAppCount > 0
          ? `${t.workbench.subtitles.appsSelected} ${selectedAppCount} ${t.workbench.subtitles.appsUnit}`
          : t.workbench.subtitles.appsClean,
      icon: <Boxes className="w-4 h-4 shrink-0" />,
      status: "ready",
      railDotClass: selectedAppCount > 0 ? "bg-emerald-400" : undefined,
      badge: (
        <span
          className={`text-[11px] font-mono tabular-nums px-1.5 py-0.5 rounded shrink-0 ${
            selectedAppCount > 0
              ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/25"
              : "bg-white/[0.05] text-zinc-400"
          }`}
        >
          {selectedAppCount}
        </span>
      ),
    },
    {
      id: "flash",
      shortTitle: t.workbench.sections.flash,
      title: `5. ${t.workbench.sections.flash}`,
      subtitle: !isTauri
        ? t.workbench.subtitles.webExportReady
        : isToGoMode
          ? `${selectedUsb?.model.split(" ").slice(0, 2).join(" ") ?? "Linux To Go"} · ${t.workbench.subtitles.toGoPortable}`
          : `${
              output.mode === "usb_uefi"
                ? (selectedUsb?.model.split(" ").slice(0, 2).join(" ") ??
                  "UEFI USB")
                : output.mode === "vm_seed"
                  ? "VM Seed ISO"
                  : output.mode === "ventoy_bundle"
                    ? "Ventoy"
                    : "UEFI .img"
            } · ${
              safetyMode === "full_wipe_unattended"
                ? t.workbench.subtitles.wipeArmed
                : t.workbench.subtitles.safeInstall
            }`,
      icon: <Disc className="w-4 h-4 shrink-0" />,
      status: readiness.sectionStatus.flash,
      railDotClass:
        isWipeArmed || readiness.sectionStatus.flash === "error"
          ? "bg-rose-400"
          : isToGoMode
            ? "bg-emerald-400"
            : undefined,
      badge: isWipeArmed ? (
        <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-rose-500/20 text-rose-300 border border-rose-500/35 shrink-0">
          WIPE
        </span>
      ) : isTauri && isToGoMode ? (
        <span className="text-[10px] font-mono font-semibold px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
          TO-GO
        </span>
      ) : readiness.sectionStatus.flash === "error" ? (
        <span className="w-2 h-2 rounded-full bg-rose-400 shrink-0" />
      ) : null,
    },
  ];

  const currentIdx = SECTION_LIST.indexOf(section);
  const currentNav = navItems[currentIdx] ?? navItems[0];
  const firstPendingIssue = readiness.issues[0];

  const isRail = desktopCollapsed && !mobileDrawerOpen;

  const webLiveRecipe = !isTauri
    ? {
        schema_version: 1,
        ...(activeRecipeBanner?.title
          ? { name: activeRecipeBanner.title }
          : {}),
        distro_id: distroId,
        include_live_entry: includeLiveEntry,
        region_profile: localization.region_profile,
        experience,
        software,
      }
    : null;

  const downloadProfile = getReleaseDownloadProfile(webDownloadOs);

  const buildCurrentWebShareUrl = (): string => {
    if (!webLiveRecipe) return "https://beingnoability.github.io/GoForLinux/";
    const shareHash = encodeRecipeShareHash(webLiveRecipe);
    if (
      typeof window !== "undefined" &&
      /^https?:$/i.test(window.location.protocol)
    ) {
      return `${window.location.origin}${window.location.pathname}${shareHash}`;
    }
    return `https://beingnoability.github.io/GoForLinux/${shareHash}`;
  };

  return (
    <div className="h-dvh w-full overflow-hidden flex bg-surface-1 text-zinc-100 select-none relative">
      {mobileDrawerOpen && (
        <div
          onClick={() => setMobileDrawerOpen(false)}
          aria-hidden="true"
          className="fixed inset-0 z-30 bg-black/70 backdrop-blur-[2px] md:hidden"
        />
      )}

      <aside
        id="gfl-workbench-sidebar"
        className={`fixed inset-y-0 left-0 z-40 w-[264px] shrink-0 h-full bg-surface-0 border-r border-white/[0.07] flex flex-col justify-between transition-all duration-200 ease-out md:static md:z-auto md:translate-x-0 ${
          mobileDrawerOpen
            ? "translate-x-0 shadow-2xl"
            : "-translate-x-full md:shadow-none"
        } ${desktopCollapsed ? "md:w-[60px]" : "md:w-[248px]"}`}
      >
        <div
          className={`border-b border-white/[0.06] ${
            isRail ? "p-2 space-y-2" : "px-3.5 pt-3.5 pb-2.5 space-y-2.5"
          }`}
        >
          {isRail ? (
            <div className="flex flex-col items-center gap-2">
              <button
                type="button"
                onClick={() => setDesktopCollapsed(false)}
                title={t.workbench.status.expandSidebar}
                aria-label={t.workbench.status.expandSidebar}
                className="w-10 h-9 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] flex items-center justify-center text-emerald-400 hover:text-emerald-300 transition cursor-pointer"
              >
                <PanelLeftOpen className="w-4 h-4" />
              </button>
              {isTauri && hostPreflight ? (
                <button
                  type="button"
                  onClick={() => {
                    setDesktopCollapsed(false);
                    setPreflightDrawerOpen(true);
                  }}
                  title={
                    actionableAdvisories.length > 0
                      ? `${actionableAdvisories.length} ${t.workbench.status.hardwareIssues}`
                      : t.workbench.status.hardwareOk
                  }
                  className={`w-10 h-8 rounded-md border flex items-center justify-center transition cursor-pointer ${
                    actionableAdvisories.length > 0
                      ? "bg-amber-500/[0.08] border-amber-500/30 text-amber-300 hover:bg-amber-500/[0.14]"
                      : "bg-surface-2 border-white/[0.07] text-emerald-400 hover:bg-[#1e2229]"
                  }`}
                >
                  {actionableAdvisories.length > 0 ? (
                    <AlertTriangle className="w-3.5 h-3.5" />
                  ) : (
                    <ShieldCheck className="w-3.5 h-3.5" />
                  )}
                </button>
              ) : (
                !isTauri && (
                  <div
                    title={t.workbench.status.webWorkshopSidebarBadge}
                    className="w-10 h-8 rounded-md bg-emerald-500/[0.09] border border-emerald-500/30 flex items-center justify-center text-emerald-400"
                  >
                    <Sparkles className="w-3.5 h-3.5" />
                  </div>
                )
              )}
            </div>
          ) : (
            <>
              <div className="flex items-center justify-between gap-1.5">
                <div className="flex items-center gap-2 min-w-0">
                  <div className="w-7 h-7 rounded-md bg-emerald-500 flex items-center justify-center text-zinc-950 shrink-0">
                    <Terminal className="w-4 h-4 stroke-[2.5]" />
                  </div>
                  <div className="min-w-0 flex items-center gap-1.5">
                    <span className="font-semibold text-[14px] tracking-tight text-zinc-100 truncate">
                      GoForLinux
                    </span>
                    <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-white/[0.06] text-zinc-300 shrink-0">
                      {isTauri ? "UEFI" : "WEB"}
                    </span>
                  </div>
                </div>

                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={() => setDesktopCollapsed(true)}
                    title={t.workbench.status.collapseSidebar}
                    aria-label={t.workbench.status.collapseSidebar}
                    className="hidden md:inline-flex h-7 w-7 rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.06] items-center justify-center transition cursor-pointer"
                  >
                    <PanelLeftClose className="w-4 h-4" />
                  </button>
                  <button
                    type="button"
                    onClick={() => setMobileDrawerOpen(false)}
                    title={t.workbench.status.closeNavMenu}
                    aria-label={t.workbench.status.closeNavMenu}
                    className="md:hidden inline-flex h-7 w-7 rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-white/[0.06] items-center justify-center transition cursor-pointer"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>
              </div>

              {!isTauri ? (
                <div className="px-2.5 py-1.5 rounded-md bg-emerald-500/[0.08] border border-emerald-500/25 flex items-center gap-1.5 text-xs text-emerald-200">
                  <Sparkles className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                  <span className="truncate font-medium">
                    {t.workbench.status.webWorkshopSidebarBadge}
                  </span>
                </div>
              ) : (
                hostPreflight && (
                  <div className="space-y-1.5">
                    <button
                      type="button"
                      onClick={() => setPreflightDrawerOpen((v) => !v)}
                      className={`w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-md border text-xs transition cursor-pointer ${
                        actionableAdvisories.length > 0
                          ? "bg-amber-500/[0.07] border-amber-500/25 text-amber-200 hover:bg-amber-500/[0.12]"
                          : "bg-surface-2 border-white/[0.07] text-zinc-300 hover:bg-[#1e2229]"
                      }`}
                    >
                      <span className="inline-flex items-center gap-1.5 truncate">
                        {actionableAdvisories.length > 0 ? (
                          <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                        ) : (
                          <ShieldCheck className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                        )}
                        <span className="truncate">
                          {actionableAdvisories.length > 0
                            ? `${actionableAdvisories.length} ${t.workbench.status.hardwareIssues}`
                            : t.workbench.status.hardwareOk}
                        </span>
                      </span>
                      {preflightDrawerOpen ? (
                        <ChevronUp className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                      ) : (
                        <ChevronDown className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                      )}
                    </button>

                    {preflightDrawerOpen && (
                      <div className="max-h-60 overflow-y-auto rounded-md bg-surface-2 border border-white/[0.08] p-2.5 space-y-1.5 text-xs select-text">
                        <div className="flex flex-wrap gap-1 text-[11px] font-mono text-zinc-300">
                          <span className="px-1.5 py-0.5 rounded bg-surface-3">
                            {hostPreflight.firmware === "uefi"
                              ? "UEFI"
                              : hostPreflight.firmware === "legacy_bios"
                                ? "Legacy BIOS"
                                : "Firmware ?"}
                          </span>
                          {hostPreflight.secure_boot !== null && (
                            <span className="px-1.5 py-0.5 rounded bg-surface-3">
                              SB: {hostPreflight.secure_boot ? "ON" : "OFF"}
                            </span>
                          )}
                          {hostPreflight.host_arch && (
                            <span className="px-1.5 py-0.5 rounded bg-surface-3">
                              {hostPreflight.host_arch}
                            </span>
                          )}
                          {typeof hostPreflight.total_ram_bytes === "number" && (
                            <span className="px-1.5 py-0.5 rounded bg-surface-3 tabular-nums">
                              RAM:{" "}
                              {(
                                hostPreflight.total_ram_bytes /
                                (1024 * 1024 * 1024)
                              ).toFixed(1)}{" "}
                              GiB
                            </span>
                          )}
                          {hostPreflight.boot_menu_hotkey && (
                            <span
                              title={`${t.flashExtras.bootHotkeyBadgePrefix} ${hostPreflight.boot_menu_hotkey}`}
                              className="px-1.5 py-0.5 rounded bg-surface-3 text-emerald-300 truncate max-w-full"
                            >
                              {hostPreflight.system_manufacturer ?? "UEFI"} ·{" "}
                              {hostPreflight.boot_menu_hotkey}
                            </span>
                          )}
                          {typeof hostPreflight.max_internal_unallocated_bytes ===
                            "number" && (
                            <span className="px-1.5 py-0.5 rounded bg-surface-3 tabular-nums">
                              {t.flashExtras.unallocatedBadgePrefix}{" "}
                              {(
                                hostPreflight.max_internal_unallocated_bytes /
                                (1024 * 1024 * 1024)
                              ).toFixed(1)}{" "}
                              GiB
                            </span>
                          )}
                        </div>
                        {hostPreflight.gpus[0] && (
                          <div className="flex items-center gap-1.5 text-zinc-400 truncate">
                            <Cpu className="w-3 h-3 text-emerald-400 shrink-0" />
                            <span className="truncate">
                              {hostPreflight.gpus[0].name}
                            </span>
                          </div>
                        )}
                        {hostPreflight.advisories.map((adv) => {
                          const copy = t.preflight.advisoryCopy[adv.code];
                          const titleText =
                            uiLang === "en" && adv.title
                              ? adv.title
                              : (copy?.title ?? adv.title);
                          const detailText =
                            uiLang === "en" && adv.detail
                              ? adv.detail
                              : (copy?.detail ?? adv.detail);
                          return (
                            <div
                              key={adv.code}
                              className="pt-1.5 border-t border-white/[0.06] space-y-0.5 text-zinc-300 leading-snug"
                            >
                              <div
                                className={`font-medium ${
                                  adv.severity === "blocker"
                                    ? "text-rose-300"
                                    : adv.severity === "warning"
                                      ? "text-amber-300"
                                      : "text-emerald-300"
                                }`}
                              >
                                • {titleText}
                              </div>
                              {detailText && (
                                <p className="text-[11px] text-zinc-400 leading-relaxed pl-2.5">
                                  {detailText}
                                </p>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                )
              )}
            </>
          )}
        </div>

        <nav
          aria-label="Workbench navigation"
          className={`flex-1 overflow-y-auto py-2.5 space-y-1 ${
            isRail ? "px-2" : "px-2.5"
          }`}
        >
          {navItems.map((item) => {
            const active = section === item.id;
            if (isRail) {
              return (
                <button
                  key={item.id}
                  type="button"
                  aria-current={active ? "page" : undefined}
                  title={`${item.title} — ${item.subtitle}`}
                  aria-label={item.title}
                  onClick={() => setSection(item.id)}
                  className={`w-10 h-10 mx-auto rounded-md relative flex items-center justify-center transition cursor-pointer ${
                    active
                      ? "bg-white/[0.08] text-emerald-400"
                      : "text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.04]"
                  }`}
                >
                  {active && (
                    <span className="absolute left-0 top-1/2 -translate-y-1/2 w-[3px] h-[18px] rounded-r bg-emerald-400" />
                  )}
                  {item.icon}
                  {item.railDotClass && (
                    <span
                      className={`absolute top-1.5 right-1.5 w-1.5 h-1.5 rounded-full ${item.railDotClass}`}
                    />
                  )}
                </button>
              );
            }

            return (
              <button
                key={item.id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => {
                  setSection(item.id);
                  setMobileDrawerOpen(false);
                }}
                className={`w-full text-left px-3 py-2 rounded-md relative transition cursor-pointer ${
                  active
                    ? "bg-white/[0.07] text-zinc-100"
                    : "text-zinc-400 hover:text-zinc-200 hover:bg-white/[0.035]"
                }`}
              >
                {active && (
                  <span className="absolute left-0 top-1/2 -translate-y-1/2 w-[3px] h-[18px] rounded-r bg-emerald-400" />
                )}
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-2 min-w-0">
                    <span
                      className={active ? "text-emerald-400" : "text-zinc-400"}
                    >
                      {item.icon}
                    </span>
                    <span className="text-[13px] font-medium truncate">
                      {item.title}
                    </span>
                  </span>
                  {item.badge}
                </div>
                <div className="text-xs text-zinc-500 truncate pl-6 mt-0.5">
                  {item.subtitle}
                </div>
              </button>
            );
          })}
        </nav>

        <div
          className={`border-t border-white/[0.06] bg-surface-0 ${
            isRail ? "p-2 space-y-1.5" : "p-2.5 space-y-2"
          }`}
        >
          {!isRail && activeRecipeBanner && (
            <div className="rounded-md bg-emerald-500/[0.07] border border-emerald-500/25 px-2.5 py-1.5 flex items-start justify-between gap-2 text-xs">
              <div className="min-w-0">
                <div className="flex items-center gap-1 text-emerald-300 font-medium truncate">
                  <Sparkles className="w-3 h-3 shrink-0" />
                  <span className="truncate">{activeRecipeBanner.title}</span>
                </div>
                <div className="text-zinc-400 truncate mt-0.5">
                  {activeRecipeBanner.distroName} ·{" "}
                  {activeRecipeBanner.itemCount} {t.recipes.bannerAppsSuffix}
                </div>
              </div>
              <button
                type="button"
                onClick={dismissRecipeBanner}
                aria-label={t.recipes.bannerDismiss}
                className="p-0.5 rounded text-zinc-400 hover:text-zinc-100 cursor-pointer shrink-0"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          )}

          <SidebarBuildDockCard
            compact={isRail}
            onNavigate={() => setMobileDrawerOpen(false)}
          />

          {isRail ? (
            <div className="flex flex-col items-center gap-1.5">
              <button
                type="button"
                onClick={() => setRecipeModalOpen(true)}
                disabled={isBusy}
                title={t.recipes.button}
                aria-label={t.recipes.button}
                className="w-10 h-8 rounded-md bg-surface-2 hover:bg-[#1e2229] disabled:opacity-40 disabled:pointer-events-none border border-white/[0.08] flex items-center justify-center text-zinc-300 hover:text-zinc-100 transition cursor-pointer"
              >
                <Share2 className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setPreviewOpen(true)}
                title={t.nav.previewConfig}
                aria-label={t.nav.previewConfig}
                className="w-10 h-8 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] flex items-center justify-center text-zinc-300 hover:text-zinc-100 transition cursor-pointer"
              >
                <Eye className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setUiLang(nextUiLang(uiLang))}
                title={`${UI_LANG_LABELS[uiLang].full} → ${UI_LANG_LABELS[nextUiLang(uiLang)].full}`}
                className="w-10 h-8 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] flex items-center justify-center text-[11px] font-semibold text-zinc-200 transition cursor-pointer"
              >
                {UI_LANG_LABELS[uiLang].short}
              </button>
            </div>
          ) : (
            <div className="space-y-1.5">
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setRecipeModalOpen(true);
                  }}
                  disabled={isBusy}
                  title={t.recipes.button}
                  className="flex-1 min-w-0 h-8 px-2 rounded-md bg-surface-2 hover:bg-[#1e2229] disabled:opacity-40 disabled:pointer-events-none border border-white/[0.08] inline-flex items-center justify-center gap-1 text-xs text-zinc-200 transition cursor-pointer"
                >
                  <Share2 className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                  <span className="truncate">{t.recipes.button}</span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setPreviewOpen(true);
                  }}
                  title={t.nav.previewConfig}
                  className="flex-1 min-w-0 h-8 px-2 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] inline-flex items-center justify-center gap-1 text-xs text-zinc-200 transition cursor-pointer"
                >
                  <Eye className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                  <span className="truncate">{t.nav.previewConfig}</span>
                </button>
              </div>

              <div className="flex items-center gap-1.5">
                <div className="relative flex-1 min-w-0">
                  <Languages className="w-3.5 h-3.5 text-zinc-400 absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
                  <select
                    aria-label="UI Language"
                    value={uiLang}
                    onChange={(e) => setUiLang(e.target.value as UiLang)}
                    className="w-full h-7 pl-7 pr-2 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] text-xs text-zinc-200 cursor-pointer"
                  >
                    {UI_LANG_ORDER.map((code) => (
                      <option key={code} value={code}>
                        {UI_LANG_LABELS[code].full}
                      </option>
                    ))}
                  </select>
                </div>

                <button
                  type="button"
                  onClick={resetSavedPreferences}
                  disabled={isBusy}
                  title={t.workbench.status.resetPrefsTitle}
                  aria-label={t.workbench.status.resetPrefsTitle}
                  className="h-7 w-8 rounded-md bg-surface-2 hover:bg-[#1e2229] disabled:opacity-40 disabled:pointer-events-none border border-white/[0.08] inline-flex items-center justify-center text-zinc-400 hover:text-zinc-100 transition cursor-pointer shrink-0"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          )}
        </div>
      </aside>

      <div className="flex-1 min-w-0 h-full flex flex-col bg-surface-1">
        <header className="md:hidden h-11 shrink-0 px-3.5 bg-surface-0 border-b border-white/[0.07] flex items-center justify-between gap-2">
          <button
            type="button"
            onClick={() => setMobileDrawerOpen(true)}
            aria-expanded={mobileDrawerOpen}
            aria-controls="gfl-workbench-sidebar"
            aria-label={t.workbench.status.openNavMenu}
            className="min-w-0 h-8 px-2 -ml-1 rounded-md hover:bg-white/[0.06] inline-flex items-center gap-2 text-zinc-100 transition cursor-pointer"
          >
            <Menu className="w-4 h-4 text-zinc-300 shrink-0" />
            <span className="w-5 h-5 rounded bg-emerald-500 flex items-center justify-center text-zinc-950 shrink-0">
              <Terminal className="w-3 h-3 stroke-[2.5]" />
            </span>
            <span className="text-xs font-semibold truncate">
              {currentIdx + 1}/5 · {currentNav.shortTitle}
            </span>
            {firstPendingIssue && (
              <span
                className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                  firstPendingIssue.kind === "invalid"
                    ? "bg-rose-400"
                    : "bg-amber-400"
                }`}
              />
            )}
          </button>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => setRecipeModalOpen(true)}
              disabled={isBusy}
              title={t.recipes.button}
              aria-label={t.recipes.button}
              className="h-7 w-7 rounded-md bg-surface-2 hover:bg-[#1e2229] disabled:opacity-40 border border-white/[0.08] inline-flex items-center justify-center text-zinc-200 transition cursor-pointer"
            >
              <Share2 className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => setPreviewOpen(true)}
              title={t.nav.previewConfig}
              aria-label={t.nav.previewConfig}
              className="h-7 w-7 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] inline-flex items-center justify-center text-zinc-200 transition cursor-pointer"
            >
              <Eye className="w-3.5 h-3.5" />
            </button>
            <select
              aria-label="UI Language"
              value={uiLang}
              onChange={(e) => setUiLang(e.target.value as UiLang)}
              className="h-7 px-1.5 rounded-md bg-surface-2 border border-white/[0.08] text-[11px] font-semibold text-zinc-200 cursor-pointer"
            >
              {UI_LANG_ORDER.map((code) => (
                <option key={code} value={code}>
                  {UI_LANG_LABELS[code].short}
                </option>
              ))}
            </select>
          </div>
        </header>

        {webLiveRecipe && (
          <div className="shrink-0 px-3.5 sm:px-6 py-2 bg-emerald-500/[0.07] border-b border-emerald-500/25 flex flex-wrap items-center justify-between gap-2 text-xs">
            <div className="hidden sm:flex items-center gap-2 min-w-0">
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 font-semibold shrink-0">
                <Sparkles className="w-3 h-3" />
                <span>{t.recipes.webHubBadge}</span>
              </span>
              <span className="hidden xl:inline text-zinc-300 truncate">
                {t.recipes.webHubSubtitle}
              </span>
            </div>

            <div className="flex md:hidden items-center justify-between gap-2 w-full">
              <button
                type="button"
                onClick={() => {
                  void copyTextToClipboard(buildCurrentWebShareUrl());
                  setWebCopiedKind("mobileLink");
                  window.setTimeout(() => setWebCopiedKind(null), 2200);
                }}
                className="flex-1 h-8 px-3 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold inline-flex items-center justify-center gap-1.5 transition cursor-pointer"
              >
                {webCopiedKind === "mobileLink" ? (
                  <>
                    <Check className="w-3.5 h-3.5 shrink-0" />
                    <span className="truncate">
                      {t.flashExtras.webMobileCopiedLink}
                    </span>
                  </>
                ) : (
                  <>
                    <Copy className="w-3.5 h-3.5 shrink-0" />
                    <span className="truncate">
                      {t.flashExtras.webMobileCopyLinkBtn}
                    </span>
                  </>
                )}
              </button>
            </div>

            <div className="hidden md:flex flex-wrap items-center gap-1.5 shrink-0">
              {/* Synchronized 3-OS Desktop Download Switcher */}
              <div
                role="tablist"
                aria-label={t.flashExtras.webOsDownload.targetOsLabel}
                className="inline-flex items-center rounded-md bg-surface-2 border border-white/[0.1] p-0.5"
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
                      className={`h-6 px-2 rounded text-[11px] font-medium transition cursor-pointer ${
                        active
                          ? "bg-emerald-500/20 text-emerald-300 font-semibold"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {prof.osLabel}
                    </button>
                  );
                })}
              </div>

              <a
                href={downloadProfile.primaryUrl}
                target="_blank"
                rel="noopener noreferrer"
                onClick={() => {
                  void copyTextToClipboard(buildCurrentWebShareUrl());
                  setWebCopiedKind("pcDownload");
                  window.setTimeout(() => setWebCopiedKind(null), 2600);
                }}
                className="h-7 px-2.5 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold inline-flex items-center gap-1 transition"
              >
                {webCopiedKind === "pcDownload" ? (
                  <>
                    <Check className="w-3 h-3" />
                    <span>{t.flashExtras.webCopiedAndDownloading}</span>
                  </>
                ) : (
                  <>
                    <Download className="w-3 h-3" />
                    <span>
                      {t.flashExtras.webOsDownload.topBarBtn[webDownloadOs]}
                    </span>
                  </>
                )}
              </a>
              <a
                href={encodeRecipeDeepLink(webLiveRecipe)}
                className="h-7 px-2.5 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.1] text-zinc-200 font-medium inline-flex items-center gap-1 transition"
              >
                <Rocket className="w-3 h-3 text-emerald-400" />
                <span>{t.recipes.openInDesktopBtn}</span>
              </a>
              <button
                type="button"
                onClick={() => {
                  const cliCmd = buildCliInitSnippet(
                    buildCurrentWebShareUrl(),
                    username,
                    webDownloadOs,
                  );
                  void copyTextToClipboard(cliCmd);
                  setWebCopiedKind("cli");
                  window.setTimeout(() => setWebCopiedKind(null), 1800);
                }}
                title={`${downloadProfile.cliBinary} init-intent`}
                className="h-7 px-2 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.09] text-zinc-300 inline-flex items-center gap-1 transition cursor-pointer"
              >
                {webCopiedKind === "cli" ? (
                  <>
                    <Check className="w-3 h-3 text-emerald-400" />
                    <span>{t.recipes.copiedCliCmd}</span>
                  </>
                ) : (
                  <>
                    <Terminal className="w-3 h-3 text-zinc-400" />
                    <span>{t.recipes.copyCliCmd}</span>
                  </>
                )}
              </button>
            </div>
          </div>
        )}

        {isBusy && (
          <div className="h-8 shrink-0 px-3.5 sm:px-6 bg-amber-500/[0.08] border-b border-amber-500/25 flex items-center justify-between text-xs text-amber-200">
            <span className="inline-flex items-center gap-1.5 truncate">
              <ShieldAlert className="w-3.5 h-3.5 text-amber-400 shrink-0" />
              <span className="truncate">{t.workbench.status.buildingLocked}</span>
            </span>
          </div>
        )}

        <main className="flex-1 overflow-y-auto px-3.5 sm:px-6 py-4 sm:py-5">
          <div className="max-w-[840px] mx-auto w-full">{children}</div>
        </main>

        <footer className="h-11 shrink-0 px-3.5 sm:px-6 border-t border-white/[0.06] bg-surface-1 flex items-center justify-between gap-2 sm:gap-3">
          <div className="min-w-0 flex items-center gap-2 text-xs">
            {firstPendingIssue ? (
              <button
                type="button"
                onClick={() =>
                  jumpToField(firstPendingIssue.section, firstPendingIssue.domId)
                }
                className={`inline-flex items-center gap-1.5 truncate hover:underline cursor-pointer ${
                  firstPendingIssue.kind === "invalid"
                    ? "text-rose-300"
                    : "text-amber-300"
                }`}
              >
                <span
                  className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                    firstPendingIssue.kind === "invalid"
                      ? "bg-rose-400"
                      : "bg-amber-400"
                  }`}
                />
                <span className="truncate">{firstPendingIssue.message}</span>
              </button>
            ) : (
              <span className="inline-flex items-center gap-1.5 text-zinc-400 truncate">
                <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                <span className="truncate">
                  {isTauri
                    ? t.workbench.status.readyToBuild
                    : t.workbench.status.webWorkshopReady}
                </span>
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 sm:gap-2 shrink-0">
            {currentIdx > 0 && (
              <button
                type="button"
                onClick={() => setSection(SECTION_LIST[currentIdx - 1])}
                className="h-7 px-2.5 rounded-md bg-surface-2 hover:bg-[#1e2229] border border-white/[0.08] inline-flex items-center gap-1 text-xs text-zinc-300 transition cursor-pointer"
              >
                <ArrowLeft className="w-3.5 h-3.5" />
                <span>{t.workbench.status.prevSection}</span>
              </button>
            )}
            {currentIdx < SECTION_LIST.length - 1 && (
              <button
                type="button"
                onClick={() => setSection(SECTION_LIST[currentIdx + 1])}
                className="h-7 px-3 rounded-md bg-emerald-500 hover:bg-emerald-400 text-zinc-950 font-semibold inline-flex items-center gap-1 text-xs transition cursor-pointer"
              >
                <span>{t.workbench.status.nextSection}</span>
                <ArrowRight className="w-3.5 h-3.5" />
              </button>
            )}
          </div>
        </footer>
      </div>

      {previewOpen && (
        <PayloadPreviewModal onClose={() => setPreviewOpen(false)} />
      )}
      {recipeModalOpen && (
        <RecipeModal onClose={() => setRecipeModalOpen(false)} />
      )}
    </div>
  );
}
