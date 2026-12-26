import { useEffect, useId, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Boxes,
  Check,
  CheckCircle2,
  Compass,
  Copy,
  Cpu,
  Disc,
  Eye,
  Languages,
  Loader2,
  Menu,
  MonitorCog,
  PanelLeftClose,
  PanelLeftOpen,
  RefreshCw,
  RotateCcw,
  Share2,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  UserCheck,
  Wrench,
  X,
} from "lucide-react";
import { getShortLocaleLabel } from "../data/localizationPresets";
import { UI_LANG_LABELS, type UiLang } from "../i18n";
import { encodeRecipeShareHash } from "../lib/recipe";
import type { WorkbenchSection } from "../lib/validation";
import {
  useBuildPipeline,
  useDiagnostics,
  useEnvironment,
  useIntentConfig,
} from "../state/wizardStore";
import { summarizePipelineProgress } from "../stores/pipelineProgress";
import { PayloadPreviewModal } from "./PayloadPreviewModal";
import { RecipeModal, copyTextToClipboard } from "./RecipeModal";
import { AppUpdateBanner } from "./shared/AppUpdateBanner";
import { EnvironmentBar } from "./shared/EnvironmentBar";
import { ToolsModal } from "./ToolsModal";
import { Button } from "./ui/Button";
import { announceStatus } from "./ui/LiveRegion";
import { Modal } from "./ui/Modal";
import { StatusIndicator } from "./ui/StatusIndicator";
import { ThemeToggle } from "./ui/ThemeToggle";

const DESKTOP_SECTION_LIST: WorkbenchSection[] = [
  "system",
  "apps",
  "account",
  "flash",
];

const WEB_SECTION_LIST: WorkbenchSection[] = ["system", "apps", "flash"];

const UI_LANG_ORDER: UiLang[] = ["en", "zh-CN", "ja-JP", "ko-KR"];

function nextUiLang(cur: UiLang): UiLang {
  const idx = UI_LANG_ORDER.indexOf(cur);
  return UI_LANG_ORDER[(idx + 1) % UI_LANG_ORDER.length] ?? "en";
}

/**
 * Compact sidebar status dock shown ONLY while a media build/restore is running or just finished.
 * Eliminates the competing second emerald primary CTA in the sidebar during configuration.
 */
function SidebarBuildDockCard({
  compact = false,
  onNavigate,
}: {
  compact?: boolean;
  onNavigate?: () => void;
}) {
  const { t } = useEnvironment();
  const { setSection } = useIntentConfig();
  const { building, restoringUsb, pipelineEvents, maxProgressPct, buildResult } =
    useBuildPipeline();

  const handleGoFlash = () => {
    setSection("flash");
    onNavigate?.();
  };

  if (building || restoringUsb) {
    const info = summarizePipelineProgress(pipelineEvents, t, maxProgressPct);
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
          className="gfl-touch-target w-10 h-10 mx-auto rounded-lg bg-surface-2 hover:bg-surface-hover border border-accent-border flex flex-col items-center justify-center gap-0.5 text-accent-fg transition cursor-pointer select-none"
        >
          <Loader2 className="w-4 h-4 animate-spin motion-reduce:animate-none" />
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
        className="w-full text-left rounded-lg bg-surface-2 hover:bg-surface-hover border border-accent-border p-2.5 space-y-1.5 transition cursor-pointer select-none shadow-card"
      >
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="inline-flex items-center gap-1.5 font-medium text-accent-fg truncate">
            <Loader2 className="w-3.5 h-3.5 animate-spin motion-reduce:animate-none shrink-0" />
            <span className="truncate">{label}</span>
          </span>
          <span className="font-mono tabular-nums text-[11px] text-fg-secondary shrink-0">
            {pct}%
          </span>
        </div>
        {info?.telemetry && !restoringUsb && (
          <div className="text-[11px] font-mono tabular-nums text-fg-muted truncate">
            {info.telemetry}
          </div>
        )}
        <div className="w-full h-1.5 rounded-full bg-surface-well overflow-hidden">
          <div
            className="h-full bg-accent-solid transition-all duration-200"
            style={{ width: `${pct}%` }}
          />
        </div>
      </button>
    );
  }

  if (buildResult) {
    if (compact) {
      return (
        <button
          type="button"
          onClick={handleGoFlash}
          title={t.step4.doneTitle}
          aria-label={t.step4.doneTitle}
          className="gfl-touch-target w-10 h-9 mx-auto rounded-lg bg-success-soft border border-success-border flex items-center justify-center text-success-fg cursor-pointer select-none"
        >
          <CheckCircle2 className="w-4 h-4" />
        </button>
      );
    }
    return (
      <button
        type="button"
        onClick={handleGoFlash}
        className="w-full text-left rounded-lg bg-success-soft hover:bg-accent-soft-strong border border-success-border px-2.5 py-2 flex items-center gap-2 text-xs text-success-fg transition cursor-pointer select-none"
      >
        <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
        <span className="truncate font-medium">{t.step4.doneTitle}</span>
      </button>
    );
  }

  return null;
}

export function WorkbenchShell({ children }: { children: ReactNode }) {
  const {
    isTauri,
    uiLang,
    setUiLang,
    setUiMode,
    t,
    catalog,
    hostPreflight,
    refreshingPreflight,
    refreshHostPreflight,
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
  const { usbDisks } = useDiagnostics();

  const resetTitleId = useId();
  const preflightTitleId = useId();
  const [previewOpen, setPreviewOpen] = useState(false);
  const [recipeModalOpen, setRecipeModalOpen] = useState(false);
  const [toolsModalOpen, setToolsModalOpen] = useState(false);
  const [resetModalOpen, setResetModalOpen] = useState(false);
  const [preflightModalOpen, setPreflightModalOpen] = useState(false);
  const [webCopiedMobileLink, setWebCopiedMobileLink] = useState(false);

  const [mobileDrawerOpen, setMobileDrawerOpen] = useState(false);
  const [desktopCollapsed, setDesktopCollapsed] = useState(false);

  useEffect(() => {
    if (!pendingFocusDomId) return;
    setMobileDrawerOpen(false);
    let cancelled = false;
    let attempts = 0;
    let timer = 0;
    const tryFocus = () => {
      if (cancelled) return;
      const el = document.getElementById(pendingFocusDomId);
      if (el) {
        el.scrollIntoView({ behavior: "smooth", block: "center" });
        if ("focus" in el && typeof el.focus === "function") {
          (el as HTMLElement).focus();
        }
        clearPendingFocus();
        return;
      }
      attempts += 1;
      if (attempts < 15) {
        timer = window.setTimeout(tryFocus, 40);
      } else {
        clearPendingFocus();
      }
    };
    timer = window.setTimeout(tryFocus, 45);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [clearPendingFocus, pendingFocusDomId, section]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.key === "Escape" &&
        mobileDrawerOpen &&
        !previewOpen &&
        !recipeModalOpen &&
        !toolsModalOpen &&
        !resetModalOpen &&
        !preflightModalOpen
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
  }, [
    mobileDrawerOpen,
    preflightModalOpen,
    previewOpen,
    recipeModalOpen,
    resetModalOpen,
    toolsModalOpen,
  ]);

  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];
  const enabledTweaksCount = [
    experience.windows_like_desktop,
    experience.auto_gpu_driver,
    experience.multimedia_codecs,
    experience.gaming_ready,
    experience.cjk_font_tuning,
    Boolean(experience.dev_toolchain),
    (experience.container_runtime ?? "none") !== "none",
    Boolean(experience.dotfiles_repo?.trim()),
    experience.ime_preset !== "none",
  ].filter(Boolean).length;

  const selectedUsb = usbDisks.find((d) => d.disk_id === output.target_disk_id);

  const actionableAdvisories =
    hostPreflight?.advisories.filter(
      (a) => a.severity === "blocker" || a.severity === "warning",
    ) ?? [];

  const isToGoMode = output.mode === "linux_to_go";
  const isWipeArmed =
    isTauri && !isToGoMode && safetyMode === "full_wipe_unattended";

  const sectionList = isTauri ? DESKTOP_SECTION_LIST : WEB_SECTION_LIST;
  const allNavItems: {
    id: WorkbenchSection;
    shortTitle: string;
    title: string;
    subtitle: string;
    icon: ReactNode;
    status: "ready" | "incomplete" | "error";
    badge?: ReactNode;
    railStatus?: "success" | "warning" | "danger";
  }[] = [
    {
      id: "system",
      shortTitle: isTauri
        ? t.workbench.sections.system
        : t.studio.webSteps.system,
      title: `1. ${isTauri ? t.workbench.sections.system : t.studio.webSteps.system}`,
      subtitle: isTauri
        ? `${currentDistro?.name.replace(" Plasma Desktop", "") ?? distroId} · ${getShortLocaleLabel(localization.locale)} · ${t.envBar.imeShort[experience.ime_preset]}`
        : `${currentDistro?.name.replace(" Plasma Desktop", "") ?? distroId} · ${enabledTweaksCount} ${t.workbench.subtitles.tweaksSuffix}`,
      icon: <MonitorCog className="w-4 h-4 shrink-0" aria-hidden="true" />,
      status: readiness.sectionStatus.system,
      railStatus:
        readiness.sectionStatus.system === "error" ? "danger" : undefined,
      badge:
        readiness.sectionStatus.system === "error" ? (
          <StatusIndicator tone="danger" srPrefix={t.workbench.status.errorItems} />
        ) : null,
    },
    {
      id: "apps",
      shortTitle: isTauri ? t.workbench.sections.apps : t.studio.webSteps.apps,
      title: `2. ${isTauri ? t.workbench.sections.apps : t.studio.webSteps.apps}`,
      subtitle: `${
        selectedAppCount > 0
          ? `${t.workbench.subtitles.appsSelected} ${selectedAppCount} ${t.workbench.subtitles.appsUnit}`
          : t.workbench.subtitles.appsClean
      }${
        isTauri && output.mode !== "vm_seed" && output.bundle_offline_packages
          ? ` · ${t.envBar.offlineSidebarOn}`
          : ""
      }`,
      icon: <Boxes className="w-4 h-4 shrink-0" aria-hidden="true" />,
      status: "ready",
      railStatus: selectedAppCount > 0 ? "success" : undefined,
      badge: (
        <span
          className={`text-[11px] font-mono tabular-nums px-1.5 py-0.5 rounded shrink-0 ${
            selectedAppCount > 0
              ? "bg-accent-soft text-accent-fg border border-accent-border"
              : "bg-surface-chip text-fg-muted"
          }`}
        >
          {selectedAppCount}
        </span>
      ),
    },
    {
      id: "account",
      shortTitle: t.workbench.sections.account,
      title: `3. ${t.workbench.sections.account}`,
      subtitle:
        plainPassword.length < 4 || !username.trim()
          ? `${username || t.v05.account.usernamePlaceholder} · ${t.workbench.subtitles.passwordPending}`
          : `${username}${wifi?.ssid ? ` · ${wifi.ssid}` : ` · ${t.regions[localization.region_profile].split(" (")[0]}`}`,
      icon: <UserCheck className="w-4 h-4 shrink-0" aria-hidden="true" />,
      status: readiness.sectionStatus.account,
      railStatus:
        readiness.sectionStatus.account === "error"
          ? "danger"
          : readiness.sectionStatus.account === "incomplete"
            ? "warning"
            : "success",
      badge:
        readiness.sectionStatus.account === "error" ? (
          <StatusIndicator tone="danger" srPrefix={t.workbench.status.errorItems} />
        ) : readiness.sectionStatus.account === "incomplete" ? (
          <StatusIndicator
            tone="warning"
            srPrefix={t.workbench.subtitles.passwordPending}
          />
        ) : (
          <StatusIndicator
            tone="success"
            srPrefix={t.workbench.subtitles.accountReady}
          />
        ),
    },
    {
      id: "flash",
      shortTitle: isTauri
        ? t.workbench.sections.flash
        : t.studio.webSteps.flash,
      title: isTauri
        ? `4. ${t.workbench.sections.flash}`
        : `3. ${t.studio.webSteps.flash}`,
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
      icon: <Disc className="w-4 h-4 shrink-0" aria-hidden="true" />,
      status: readiness.sectionStatus.flash,
      railStatus:
        isWipeArmed || readiness.sectionStatus.flash === "error"
          ? "danger"
          : isToGoMode
            ? "success"
            : undefined,
      badge: isWipeArmed ? (
        <span className="text-[10.5px] font-semibold px-1.5 py-0.5 rounded bg-danger-soft text-danger-fg border border-danger-border shrink-0">
          {t.v05.wipeBadge}
        </span>
      ) : isTauri && isToGoMode ? (
        <span className="text-[10.5px] font-semibold px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border shrink-0">
          {t.v05.toGoBadge}
        </span>
      ) : readiness.sectionStatus.flash === "error" ? (
        <StatusIndicator tone="danger" srPrefix={t.workbench.status.errorItems} />
      ) : null,
    },
  ];
  const navItems = sectionList
    .map((id) => allNavItems.find((item) => item.id === id))
    .filter((x): x is (typeof allNavItems)[number] => Boolean(x));

  const currentIdx = Math.max(0, sectionList.indexOf(section));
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

  const handleStepChange = (next: WorkbenchSection) => {
    setSection(next);
    setMobileDrawerOpen(false);
    const label = navItems.find((i) => i.id === next)?.title ?? next;
    announceStatus(label, "polite");
  };

  return (
    <div className="h-dvh w-full overflow-hidden flex bg-surface-1 text-fg-primary relative">
      {mobileDrawerOpen && (
        <div
          onClick={() => setMobileDrawerOpen(false)}
          aria-hidden="true"
          className="fixed inset-0 z-30 bg-overlay-backdrop backdrop-blur-[2px] md:hidden"
        />
      )}

      <aside
        id="gfl-workbench-sidebar"
        className={`fixed inset-y-0 left-0 z-40 w-[264px] shrink-0 h-full bg-surface-0 border-r border-border-subtle flex flex-col justify-between transition-all duration-200 ease-out md:static md:z-auto md:translate-x-0 md:visible select-none ${
          mobileDrawerOpen
            ? "translate-x-0 visible shadow-2xl"
            : "-translate-x-full invisible md:shadow-none"
        } ${desktopCollapsed ? "md:w-[62px]" : "md:w-[248px]"}`}
      >
        <div
          className={`border-b border-border-subtle ${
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
                className="gfl-touch-target w-10 h-9 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle flex items-center justify-center text-accent-fg transition cursor-pointer"
              >
                <PanelLeftOpen className="w-4 h-4" />
              </button>
              {isTauri && hostPreflight ? (
                <button
                  type="button"
                  onClick={() => setPreflightModalOpen(true)}
                  title={
                    actionableAdvisories.length > 0
                      ? `${actionableAdvisories.length} ${t.workbench.status.hardwareIssues}`
                      : t.workbench.status.hardwareOk
                  }
                  aria-label={t.v05.preflightModal.title}
                  className={`gfl-touch-target w-10 h-8 rounded-lg border flex items-center justify-center transition cursor-pointer ${
                    actionableAdvisories.length > 0
                      ? "bg-warning-soft border-warning-border text-warning-fg hover:opacity-90"
                      : "bg-surface-2 border-border-subtle text-success-fg hover:bg-surface-hover"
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
                    className="w-10 h-8 rounded-lg bg-accent-soft border border-accent-border flex items-center justify-center text-accent-fg"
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
                  <div className="w-7 h-7 rounded-lg bg-accent-solid flex items-center justify-center text-accent-on shrink-0 shadow-card">
                    <Compass className="w-4 h-4 stroke-[2.25]" />
                  </div>
                  <div className="min-w-0 flex items-center gap-1.5">
                    <span className="font-semibold text-[14px] tracking-tight text-fg-primary truncate">
                      GoForLinux
                    </span>
                    {!isTauri && (
                      <span className="text-[10.5px] font-medium px-1.5 py-0.5 rounded bg-accent-soft text-accent-fg border border-accent-border shrink-0">
                        {t.v05.webBadge}
                      </span>
                    )}
                  </div>
                </div>

                <div className="flex items-center gap-1 shrink-0">
                  <button
                    type="button"
                    onClick={() => setDesktopCollapsed(true)}
                    title={t.workbench.status.collapseSidebar}
                    aria-label={t.workbench.status.collapseSidebar}
                    className="hidden md:inline-flex h-7 w-7 rounded-md text-fg-muted hover:text-fg-primary hover:bg-surface-hover items-center justify-center transition cursor-pointer"
                  >
                    <PanelLeftClose className="w-4 h-4" />
                  </button>
                  <button
                    type="button"
                    onClick={() => setMobileDrawerOpen(false)}
                    title={t.workbench.status.closeNavMenu}
                    aria-label={t.workbench.status.closeNavMenu}
                    className="gfl-touch-target md:hidden inline-flex h-8 w-8 rounded-md text-fg-muted hover:text-fg-primary hover:bg-surface-hover items-center justify-center transition cursor-pointer"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>
              </div>

              {!isTauri ? (
                <div className="px-2.5 py-1.5 rounded-lg bg-accent-soft border border-accent-border flex items-center gap-1.5 text-xs text-accent-fg">
                  <Sparkles className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate font-medium">
                    {t.workbench.status.webWorkshopSidebarBadge}
                  </span>
                </div>
              ) : (
                hostPreflight && (
                  <button
                    type="button"
                    onClick={() => {
                      setMobileDrawerOpen(false);
                      setPreflightModalOpen(true);
                    }}
                    className={`gfl-touch-target w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg border text-xs transition cursor-pointer ${
                      actionableAdvisories.length > 0
                        ? "bg-warning-soft border-warning-border text-warning-fg hover:opacity-90"
                        : "bg-surface-2 border-border-subtle text-fg-secondary hover:bg-surface-hover"
                    }`}
                  >
                    <span className="inline-flex items-center gap-1.5 truncate">
                      {actionableAdvisories.length > 0 ? (
                        <AlertTriangle className="w-3.5 h-3.5 text-warning-fg shrink-0" />
                      ) : (
                        <ShieldCheck className="w-3.5 h-3.5 text-success-fg shrink-0" />
                      )}
                      <span className="truncate">
                        {actionableAdvisories.length > 0
                          ? `${actionableAdvisories.length} ${t.workbench.status.hardwareIssues}`
                          : t.workbench.status.hardwareOk}
                      </span>
                    </span>
                    <ArrowRight className="w-3.5 h-3.5 text-fg-muted shrink-0" />
                  </button>
                )
              )}
            </>
          )}
        </div>

        <nav
          aria-label={t.v05.navAriaLabel}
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
                  onClick={() => handleStepChange(item.id)}
                  className={`gfl-touch-target w-10 h-10 mx-auto rounded-lg relative flex items-center justify-center transition cursor-pointer ${
                    active
                      ? "bg-accent-soft text-accent-fg"
                      : "text-fg-muted hover:text-fg-primary hover:bg-surface-hover-soft"
                  }`}
                >
                  {active && (
                    <span className="absolute left-0 top-1/2 -translate-y-1/2 w-[3px] h-[18px] rounded-r bg-accent-solid" />
                  )}
                  {item.icon}
                  {item.railStatus && (
                    <span
                      aria-hidden="true"
                      className={`absolute top-1.5 right-1.5 w-2 h-2 rounded-full ${
                        item.railStatus === "danger"
                          ? "bg-danger-solid"
                          : item.railStatus === "warning"
                            ? "bg-warning-solid"
                            : "bg-success-solid"
                      }`}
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
                onClick={() => handleStepChange(item.id)}
                className={`gfl-touch-target w-full text-left px-3 py-2.5 rounded-lg relative transition cursor-pointer ${
                  active
                    ? "bg-surface-2 text-fg-primary shadow-card border border-border-subtle"
                    : "text-fg-muted hover:text-fg-primary hover:bg-surface-hover-soft border border-transparent"
                }`}
              >
                {active && (
                  <span className="absolute left-0 top-1/2 -translate-y-1/2 w-[3px] h-[20px] rounded-r bg-accent-solid" />
                )}
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-2 min-w-0">
                    <span
                      className={active ? "text-accent-fg" : "text-fg-muted"}
                    >
                      {item.icon}
                    </span>
                    <span className="text-[13px] font-medium truncate">
                      {item.title}
                    </span>
                  </span>
                  {item.badge}
                </div>
                <div className="text-xs text-fg-muted truncate pl-6 mt-0.5">
                  {item.subtitle}
                </div>
              </button>
            );
          })}
        </nav>

        <div
          className={`border-t border-border-subtle bg-surface-0 ${
            isRail ? "p-2 space-y-1.5" : "p-2.5 space-y-2"
          }`}
        >
          {!isRail && activeRecipeBanner && (
            <div className="rounded-lg bg-accent-soft border border-accent-border px-2.5 py-1.5 flex items-start justify-between gap-2 text-xs">
              <div className="min-w-0">
                <div className="flex items-center gap-1 text-accent-fg font-medium truncate">
                  <Sparkles className="w-3 h-3 shrink-0" />
                  <span className="truncate">{activeRecipeBanner.title}</span>
                </div>
                <div className="text-fg-muted truncate mt-0.5">
                  {activeRecipeBanner.distroName} ·{" "}
                  {activeRecipeBanner.itemCount} {t.recipes.bannerAppsSuffix}
                </div>
              </div>
              <button
                type="button"
                onClick={dismissRecipeBanner}
                aria-label={t.recipes.bannerDismiss}
                className="p-0.5 rounded text-fg-muted hover:text-fg-primary cursor-pointer shrink-0"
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
                onClick={() => setUiMode("guided")}
                disabled={isBusy}
                title={t.guided.modeSwitch.toGuidedTitle}
                aria-label={t.guided.modeSwitch.toGuided}
                className="gfl-touch-target w-10 h-8 rounded-lg bg-accent-soft hover:bg-accent-soft-strong disabled:opacity-40 disabled:pointer-events-none border border-accent-border flex items-center justify-center text-accent-fg transition cursor-pointer"
              >
                <Sparkles className="w-3.5 h-3.5" />
              </button>
              <ThemeToggle compact className="w-10" />
              {isTauri && (
                <button
                  type="button"
                  onClick={() => setToolsModalOpen(true)}
                  title={t.v05.toolsBtn}
                  aria-label={t.v05.toolsBtn}
                  className="gfl-touch-target w-10 h-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle flex items-center justify-center text-fg-secondary hover:text-fg-primary transition cursor-pointer"
                >
                  <Wrench className="w-3.5 h-3.5" />
                </button>
              )}
              <button
                type="button"
                onClick={() => setRecipeModalOpen(true)}
                disabled={isBusy}
                title={t.recipes.button}
                aria-label={t.recipes.button}
                className="gfl-touch-target w-10 h-8 rounded-lg bg-surface-2 hover:bg-surface-hover disabled:opacity-40 disabled:pointer-events-none border border-border-subtle flex items-center justify-center text-fg-secondary hover:text-fg-primary transition cursor-pointer"
              >
                <Share2 className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setPreviewOpen(true)}
                title={t.nav.previewConfig}
                aria-label={t.nav.previewConfig}
                className="gfl-touch-target w-10 h-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle flex items-center justify-center text-fg-secondary hover:text-fg-primary transition cursor-pointer"
              >
                <Eye className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setUiLang(nextUiLang(uiLang))}
                title={`${UI_LANG_LABELS[uiLang].full} → ${UI_LANG_LABELS[nextUiLang(uiLang)].full}`}
                className="gfl-touch-target w-10 h-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle flex items-center justify-center text-[11px] font-semibold text-fg-primary transition cursor-pointer"
              >
                {UI_LANG_LABELS[uiLang].short}
              </button>
            </div>
          ) : (
            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-1.5">
                <button
                  type="button"
                  disabled={isBusy}
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setUiMode("guided");
                  }}
                  title={t.guided.modeSwitch.toGuidedTitle}
                  className="gfl-touch-target flex-1 min-w-0 h-8 px-2.5 rounded-lg bg-accent-soft hover:bg-accent-soft-strong disabled:opacity-40 disabled:pointer-events-none border border-accent-border inline-flex items-center justify-center gap-1.5 text-xs font-medium text-accent-fg transition cursor-pointer"
                >
                  <Sparkles className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate">{t.guided.modeSwitch.toGuided}</span>
                </button>
                <ThemeToggle />
              </div>

              {isTauri && (
                <button
                  type="button"
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setToolsModalOpen(true);
                  }}
                  className="gfl-touch-target w-full h-8 px-2.5 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle inline-flex items-center justify-center gap-1.5 text-xs text-fg-secondary hover:text-fg-primary transition cursor-pointer"
                >
                  <Wrench className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                  <span className="truncate">{t.v05.toolsBtn}</span>
                </button>
              )}

              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setRecipeModalOpen(true);
                  }}
                  disabled={isBusy}
                  title={t.recipes.button}
                  className="gfl-touch-target flex-1 min-w-0 h-8 px-2 rounded-md bg-surface-2 hover:bg-surface-hover disabled:opacity-40 disabled:pointer-events-none border border-border-subtle inline-flex items-center justify-center gap-1 text-xs text-fg-secondary hover:text-fg-primary transition cursor-pointer"
                >
                  <Share2 className="w-3.5 h-3.5 text-fg-muted shrink-0" />
                  <span className="truncate">{t.recipes.button}</span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setMobileDrawerOpen(false);
                    setPreviewOpen(true);
                  }}
                  title={t.nav.previewConfig}
                  className="gfl-touch-target flex-1 min-w-0 h-8 px-2 rounded-md bg-surface-2 hover:bg-surface-hover border border-border-subtle inline-flex items-center justify-center gap-1 text-xs text-fg-secondary hover:text-fg-primary transition cursor-pointer"
                >
                  <Eye className="w-3.5 h-3.5 text-fg-muted shrink-0" />
                  <span className="truncate">{t.nav.previewConfig}</span>
                </button>
              </div>

              <div className="flex items-center gap-1.5">
                <div className="relative flex-1 min-w-0">
                  <Languages className="w-3.5 h-3.5 text-fg-muted absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
                  <select
                    aria-label="UI Language"
                    value={uiLang}
                    onChange={(e) => setUiLang(e.target.value as UiLang)}
                    className="gfl-touch-target w-full h-8 pl-7 pr-2 rounded-md bg-surface-2 hover:bg-surface-hover border border-border-subtle text-xs text-fg-primary cursor-pointer"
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
                  onClick={() => setResetModalOpen(true)}
                  disabled={isBusy}
                  title={t.workbench.status.resetPrefsTitle}
                  aria-label={t.workbench.status.resetPrefsTitle}
                  className="gfl-touch-target h-8 w-8 rounded-md bg-surface-2 hover:bg-surface-hover disabled:opacity-40 disabled:pointer-events-none border border-border-subtle inline-flex items-center justify-center text-fg-muted hover:text-fg-primary transition cursor-pointer shrink-0"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          )}
        </div>
      </aside>

      <div className="flex-1 min-w-0 h-full flex flex-col bg-surface-1">
        <header className="md:hidden min-h-12 shrink-0 px-3 bg-surface-0 border-b border-border-subtle flex items-center justify-between gap-2 select-none">
          <button
            type="button"
            onClick={() => setMobileDrawerOpen(true)}
            aria-expanded={mobileDrawerOpen}
            aria-controls="gfl-workbench-sidebar"
            className="gfl-touch-target min-w-0 h-9 px-2 -ml-1 rounded-md hover:bg-surface-hover inline-flex items-center gap-2 text-fg-primary transition cursor-pointer"
          >
            <Menu className="w-4 h-4 text-fg-secondary shrink-0" aria-hidden="true" />
            <span
              className="w-5 h-5 rounded-md bg-accent-solid flex items-center justify-center text-accent-on shrink-0"
              aria-hidden="true"
            >
              <Compass className="w-3 h-3 stroke-[2.25]" />
            </span>
            <span className="sr-only">{t.workbench.status.openNavMenu}: </span>
            <span className="text-xs font-semibold truncate">
              {currentIdx + 1}/{sectionList.length} · {currentNav.shortTitle}
            </span>
          </button>

          <div className="flex items-center gap-1.5 shrink-0">
            <ThemeToggle compact />
            <button
              type="button"
              onClick={() => setUiMode("guided")}
              disabled={isBusy}
              title={t.guided.modeSwitch.toGuidedTitle}
              aria-label={t.guided.modeSwitch.toGuided}
              className="gfl-touch-target h-8 px-2 rounded-lg bg-accent-soft hover:bg-accent-soft-strong disabled:opacity-40 border border-accent-border inline-flex items-center justify-center gap-1 text-xs font-medium text-accent-fg transition cursor-pointer"
            >
              <Sparkles className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => setRecipeModalOpen(true)}
              disabled={isBusy}
              title={t.recipes.button}
              aria-label={t.recipes.button}
              className="gfl-touch-target h-8 w-8 rounded-lg bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle inline-flex items-center justify-center text-fg-primary transition cursor-pointer"
            >
              <Share2 className="w-3.5 h-3.5" />
            </button>
            {isTauri && (
              <button
                type="button"
                onClick={() => setToolsModalOpen(true)}
                disabled={isBusy}
                title={t.v05.toolsBtn}
                aria-label={t.v05.toolsBtn}
                className="gfl-touch-target h-8 w-8 rounded-lg bg-surface-2 hover:bg-surface-hover disabled:opacity-40 border border-border-subtle inline-flex items-center justify-center text-fg-primary transition cursor-pointer"
              >
                <Wrench className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              onClick={() => setPreviewOpen(true)}
              title={t.nav.previewConfig}
              aria-label={t.nav.previewConfig}
              className="gfl-touch-target h-8 w-8 rounded-lg bg-surface-2 hover:bg-surface-hover border border-border-subtle inline-flex items-center justify-center text-fg-primary transition cursor-pointer"
            >
              <Eye className="w-3.5 h-3.5" />
            </button>
            <select
              aria-label="UI Language"
              value={uiLang}
              onChange={(e) => setUiLang(e.target.value as UiLang)}
              className="gfl-touch-target h-8 px-2 rounded-lg bg-surface-2 border border-border-subtle text-xs font-semibold text-fg-primary cursor-pointer"
            >
              {UI_LANG_ORDER.map((code) => (
                <option key={code} value={code}>
                  {UI_LANG_LABELS[code].short}
                </option>
              ))}
            </select>
          </div>
        </header>

        <AppUpdateBanner maxWidthClass="max-w-5xl" />

        {/* Slim Web Recipe Studio Banner (Download / OS Picker live cleanly in Step 3) */}
        {webLiveRecipe && (
          <div className="shrink-0 px-3.5 sm:px-6 py-2 bg-accent-soft border-b border-accent-border flex items-center justify-between gap-2 text-xs">
            <div className="hidden md:flex items-center gap-2 min-w-0">
              <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-accent-soft-strong text-accent-fg font-semibold shrink-0">
                <Sparkles className="w-3 h-3" />
                <span>{t.recipes.webHubBadge}</span>
              </span>
              <span className="text-fg-secondary truncate">
                {t.recipes.webHubSubtitle}
              </span>
            </div>

            <div className="flex md:hidden items-center justify-between gap-2 w-full min-w-0">
              <Button
                variant="primary"
                size="md"
                className="w-full min-h-11"
                onClick={() => {
                  void copyTextToClipboard(buildCurrentWebShareUrl());
                  setWebCopiedMobileLink(true);
                  announceStatus(t.flashExtras.webMobileCopiedLink, "polite");
                  window.setTimeout(() => setWebCopiedMobileLink(false), 2200);
                }}
                leftIcon={
                  webCopiedMobileLink ? (
                    <Check className="w-3.5 h-3.5 shrink-0" />
                  ) : (
                    <Copy className="w-3.5 h-3.5 shrink-0" />
                  )
                }
              >
                <span className="truncate">
                  {webCopiedMobileLink
                    ? t.flashExtras.webMobileCopiedLink
                    : t.flashExtras.webMobileCopyLinkBtn}
                </span>
              </Button>
            </div>

            {section !== "flash" && (
              <div className="hidden md:flex items-center shrink-0">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => handleStepChange("flash")}
                  rightIcon={<ArrowRight className="w-3.5 h-3.5" />}
                >
                  {t.workbench.status.webGoToExport}
                </Button>
              </div>
            )}
          </div>
        )}

        {isBusy && (
          <div className="min-h-8 shrink-0 px-3.5 sm:px-6 py-1 bg-warning-soft border-b border-warning-border flex items-center justify-between text-xs text-warning-fg">
            <span className="inline-flex items-center gap-1.5 truncate">
              <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">{t.workbench.status.buildingLocked}</span>
            </span>
          </div>
        )}

        <main className="flex-1 overflow-y-auto px-3.5 sm:px-6 py-4 sm:py-5">
          <div className="@container max-w-[880px] mx-auto w-full space-y-4">
            <EnvironmentBar mode="expert" />
            {children}
          </div>
        </main>

        <footer className="gfl-safe-bottom min-h-12 shrink-0 px-3.5 sm:px-6 py-2 border-t border-border-subtle bg-surface-1 flex items-center justify-between gap-2 sm:gap-3 select-none">
          <div className="min-w-0 flex items-center gap-2 text-xs">
            {firstPendingIssue ? (
              <button
                type="button"
                onClick={() =>
                  jumpToField(firstPendingIssue.section, firstPendingIssue.domId)
                }
                className="inline-flex items-center gap-1.5 min-w-0 truncate hover:underline cursor-pointer"
              >
                <StatusIndicator
                  tone={firstPendingIssue.kind === "invalid" ? "danger" : "warning"}
                  label={firstPendingIssue.message}
                  className="truncate"
                />
              </button>
            ) : (
              <StatusIndicator
                tone="success"
                label={
                  isTauri
                    ? t.workbench.status.readyToBuild
                    : t.workbench.status.webWorkshopReady
                }
                className="truncate"
              />
            )}
          </div>

          <div className="flex items-center gap-1.5 sm:gap-2 shrink-0">
            {currentIdx > 0 && (
              <Button
                variant="secondary"
                size="sm"
                onClick={() => handleStepChange(sectionList[currentIdx - 1])}
                leftIcon={<ArrowLeft className="w-3.5 h-3.5" />}
              >
                {t.workbench.status.prevSection}
              </Button>
            )}
            {currentIdx < sectionList.length - 1 && (
              <Button
                variant="primary"
                size="sm"
                onClick={() => handleStepChange(sectionList[currentIdx + 1])}
                rightIcon={<ArrowRight className="w-3.5 h-3.5" />}
              >
                {t.workbench.status.nextSection}
              </Button>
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
      {isTauri && (
        <ToolsModal
          open={toolsModalOpen}
          onClose={() => setToolsModalOpen(false)}
        />
      )}

      {/* Host Hardware Preflight Modal (replaces inline sidebar drawer that clipped nav at 920x640) */}
      <Modal
        open={Boolean(isTauri && preflightModalOpen && hostPreflight)}
        onClose={() => setPreflightModalOpen(false)}
        labelledBy={preflightTitleId}
        srTitle={t.v05.preflightModal.title}
        maxWidthClass="max-w-lg"
      >
        {hostPreflight && (
          <div className="rounded-2xl bg-surface-elevated border border-border-subtle p-5 space-y-4 shadow-elevated">
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2 text-[15px] font-semibold text-fg-primary">
                {actionableAdvisories.length > 0 ? (
                  <AlertTriangle className="w-4 h-4 text-warning-fg shrink-0" />
                ) : (
                  <ShieldCheck className="w-4 h-4 text-success-fg shrink-0" />
                )}
                <h2 id={preflightTitleId}>{t.v05.preflightModal.title}</h2>
              </div>
              <button
                type="button"
                onClick={() => setPreflightModalOpen(false)}
                aria-label={t.v05.preflightModal.closeBtn}
                className="p-1 rounded text-fg-muted hover:text-fg-primary cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="grid grid-cols-2 gap-2 text-xs">
              <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
                <div className="text-[11px] text-fg-muted">
                  {t.v05.preflightModal.firmwareLabel}
                </div>
                <div className="font-semibold text-fg-primary mt-0.5">
                  {hostPreflight.firmware === "uefi"
                    ? t.preflight.firmwareUefi
                    : hostPreflight.firmware === "legacy_bios"
                      ? t.preflight.firmwareLegacy
                      : t.preflight.firmwareUnknown}
                </div>
              </div>

              {hostPreflight.secure_boot !== null && (
                <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
                  <div className="text-[11px] text-fg-muted">Secure Boot</div>
                  <div className="font-semibold text-fg-primary mt-0.5">
                    {hostPreflight.secure_boot
                      ? t.preflight.secureBootOn
                      : t.preflight.secureBootOff}
                  </div>
                </div>
              )}

              {typeof hostPreflight.total_ram_bytes === "number" && (
                <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
                  <div className="text-[11px] text-fg-muted">
                    {t.v05.preflightModal.memoryLabel}
                  </div>
                  <div className="font-mono font-semibold text-fg-primary tabular-nums mt-0.5">
                    {(
                      hostPreflight.total_ram_bytes /
                      (1024 * 1024 * 1024)
                    ).toFixed(1)}{" "}
                    GiB
                  </div>
                </div>
              )}

              {hostPreflight.boot_menu_hotkey && (
                <div className="rounded-md bg-surface-well border border-border-subtle p-2.5">
                  <div className="text-[11px] text-fg-muted">
                    {t.v05.preflightModal.bootMenuLabel}
                  </div>
                  <div className="font-mono font-semibold text-accent-fg mt-0.5 truncate">
                    {hostPreflight.system_manufacturer
                      ? `${hostPreflight.system_manufacturer} · `
                      : ""}
                    {hostPreflight.boot_menu_hotkey}
                  </div>
                </div>
              )}

              {typeof hostPreflight.max_internal_unallocated_bytes ===
                "number" && (
                <div className="col-span-2 rounded-md bg-surface-well border border-border-subtle p-2.5 flex items-center justify-between gap-2">
                  <span className="text-fg-muted">
                    {t.v05.preflightModal.unallocatedLabel}
                  </span>
                  <span className="font-mono font-semibold text-fg-primary tabular-nums">
                    {(
                      hostPreflight.max_internal_unallocated_bytes /
                      (1024 * 1024 * 1024)
                    ).toFixed(1)}{" "}
                    GiB
                  </span>
                </div>
              )}
            </div>

            {hostPreflight.gpus[0] && (
              <div className="flex items-center gap-2 rounded-md bg-surface-well border border-border-subtle px-3 py-2 text-xs text-fg-secondary">
                <Cpu className="w-3.5 h-3.5 text-accent-fg shrink-0" />
                <span className="truncate">{hostPreflight.gpus[0].name}</span>
              </div>
            )}

            {hostPreflight.advisories.length === 0 ? (
              <StatusIndicator tone="success" label={t.preflight.allClear} />
            ) : (
              <div className="max-h-56 overflow-y-auto space-y-2 pr-1">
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
                      className="rounded-md bg-surface-well border border-border-subtle p-2.5 space-y-1 text-xs"
                    >
                      <StatusIndicator
                        tone={
                          adv.severity === "blocker"
                            ? "danger"
                            : adv.severity === "warning"
                              ? "warning"
                              : "info"
                        }
                        label={titleText}
                      />
                      {detailText && (
                        <p className="text-fg-secondary leading-relaxed pl-5">
                          {detailText}
                        </p>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            <div className="flex items-center justify-between gap-2 pt-1 border-t border-border-subtle">
              <Button
                variant="secondary"
                size="sm"
                loading={refreshingPreflight}
                onClick={() => void refreshHostPreflight()}
                leftIcon={<RefreshCw className="w-3.5 h-3.5" />}
              >
                {refreshingPreflight
                  ? t.v05.preflightModal.refreshingBtn
                  : t.v05.preflightModal.refreshBtn}
              </Button>
              <Button
                variant="primary"
                size="sm"
                onClick={() => setPreflightModalOpen(false)}
              >
                {t.v05.preflightModal.closeBtn}
              </Button>
            </div>
          </div>
        )}
      </Modal>

      <Modal
        open={resetModalOpen}
        onClose={() => setResetModalOpen(false)}
        labelledBy={resetTitleId}
        srTitle={t.studio.resetModalTitle}
        lockClose={isBusy}
      >
        <div className="rounded-2xl bg-surface-elevated border border-border-subtle p-5 space-y-3.5 shadow-elevated">
          <div className="flex items-center gap-2 text-fg-primary font-semibold text-sm">
            <RotateCcw className="w-4 h-4 text-warning-fg shrink-0" />
            <h3 id={resetTitleId}>{t.studio.resetModalTitle}</h3>
          </div>
          <p className="text-xs text-fg-secondary leading-relaxed">
            {t.studio.resetModalBody}
          </p>
          <div className="flex justify-end gap-2 pt-1">
            <Button
              variant="secondary"
              size="sm"
              onClick={() => setResetModalOpen(false)}
            >
              {t.step4.cancel}
            </Button>
            <Button
              variant="warning"
              size="sm"
              onClick={() => {
                resetSavedPreferences();
                setResetModalOpen(false);
              }}
            >
              {t.studio.resetModalConfirm}
            </Button>
          </div>
        </div>
      </Modal>
    </div>
  );
}
