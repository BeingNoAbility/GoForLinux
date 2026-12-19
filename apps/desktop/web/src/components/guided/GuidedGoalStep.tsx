import { useEffect, useState } from "react";
import * as RadioGroup from "@radix-ui/react-radio-group";
import {
  Check,
  Disc,
  HardDrive,
  SlidersHorizontal,
  Sparkles,
  Usb,
} from "lucide-react";
import { useEnvironment, useIntentConfig } from "../../state/wizardStore";
import type { OutputMode } from "../../types/gfl";
import { Button } from "../ui/Button";
import { Disclosure } from "../ui/Disclosure";
import { RadioCards } from "../ui/RadioCards";

const ADVANCED_MODES: OutputMode[] = [
  "ventoy_bundle",
  "vm_seed",
  "virtual_usb_image",
];

export function GuidedGoalStep() {
  const { setUiMode, t } = useEnvironment();
  const { isBusy, output, setOutput, setSafetyMode } = useIntentConfig();

  const isAdvancedModeSelected = ADVANCED_MODES.includes(output.mode);
  const [advancedOpen, setAdvancedOpen] = useState(
    () => isAdvancedModeSelected,
  );

  useEffect(() => {
    if (isAdvancedModeSelected) {
      setAdvancedOpen(true);
    }
  }, [isAdvancedModeSelected]);

  const handleSelectPrimary = (mode: "linux_to_go" | "usb_uefi") => {
    setOutput({ mode });
    setSafetyMode("interactive_storage");
  };

  return (
    <fieldset
      disabled={isBusy}
      className="space-y-6 border-0 p-0 m-0 min-w-0 disabled:opacity-75"
    >
      <div className="space-y-1.5 text-center sm:text-left">
        <h1 className="text-xl sm:text-2xl font-bold text-fg-primary tracking-tight">
          {t.guided.goalStep.title}
        </h1>
        <p className="text-sm text-fg-secondary leading-relaxed">
          {t.guided.goalStep.subtitle}
        </p>
      </div>

      {/* Primary Two Big Visual Goal Cards */}
      <RadioGroup.Root
        value={isAdvancedModeSelected ? "" : output.mode}
        onValueChange={(v) => {
          if (v === "linux_to_go" || v === "usb_uefi") {
            handleSelectPrimary(v);
          }
        }}
        aria-label={t.guided.goalStep.title}
        className="grid grid-cols-1 sm:grid-cols-2 gap-4"
      >
        {(
          [
            {
              value: "linux_to_go" as const,
              icon: HardDrive,
              badge: t.guided.goalStep.togoBadge,
              title: t.guided.goalStep.togoTitle,
              desc: t.guided.goalStep.togoDesc,
              tip: t.guided.goalStep.togoTip,
            },
            {
              value: "usb_uefi" as const,
              icon: Usb,
              badge: t.guided.goalStep.usbBadge,
              title: t.guided.goalStep.usbTitle,
              desc: t.guided.goalStep.usbDesc,
              tip: t.guided.goalStep.usbTip,
            },
          ] as const
        ).map((opt) => {
          const Icon = opt.icon;
          const selected = output.mode === opt.value;
          return (
            <RadioGroup.Item
              key={opt.value}
              value={opt.value}
              className={`group text-left rounded-2xl p-5 border-2 transition flex flex-col justify-between gap-4 cursor-pointer select-none shadow-card ${
                selected
                  ? "bg-accent-soft border-accent-solid"
                  : "bg-surface-2 hover:bg-surface-hover-soft border-border-subtle hover:border-border-control"
              }`}
            >
              <div className="space-y-3.5">
                <div className="flex items-start justify-between gap-3">
                  <div
                    className={`w-11 h-11 rounded-xl flex items-center justify-center border transition shrink-0 ${
                      selected
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-well border-border-subtle text-accent-fg"
                    }`}
                  >
                    <Icon className="w-5 h-5" aria-hidden="true" />
                  </div>
                  <span
                    aria-hidden="true"
                    className={`w-5 h-5 rounded-full border flex items-center justify-center shrink-0 transition ${
                      selected
                        ? "bg-accent-solid border-accent-solid text-accent-on"
                        : "bg-surface-well border-border-control text-transparent"
                    }`}
                  >
                    <Check className="w-3 h-3 stroke-[3]" />
                  </span>
                </div>

                <span className="inline-block text-[11px] font-semibold px-2.5 py-0.5 rounded-full bg-accent-soft text-accent-fg border border-accent-border">
                  {opt.badge}
                </span>

                <div className="space-y-1.5">
                  <div className="text-[15px] sm:text-base font-bold text-fg-primary leading-snug">
                    {opt.title}
                  </div>
                  <p className="text-xs sm:text-[13px] text-fg-secondary leading-relaxed">
                    {opt.desc}
                  </p>
                </div>
              </div>

              <div className="pt-3 border-t border-border-subtle text-xs text-fg-muted">
                {opt.tip}
              </div>
            </RadioGroup.Item>
          );
        })}
      </RadioGroup.Root>

      {/* Low-Key Collapsible Advanced Modes Fallback */}
      <Disclosure
        open={advancedOpen}
        onOpenChange={setAdvancedOpen}
        title={t.guided.goalStep.advancedToggle}
        summary={t.guided.goalStep.advancedSummary}
        className="bg-surface-2"
      >
        <RadioCards
          value={isAdvancedModeSelected ? output.mode : ""}
          onValueChange={(nextMode) => {
            if (nextMode) setOutput({ mode: nextMode as OutputMode });
          }}
          ariaLabel={t.v05.modes.advancedTitle}
          gridClassName="grid grid-cols-1 sm:grid-cols-3 gap-2.5"
          options={[
            {
              value: "ventoy_bundle",
              title: t.studio.modeCards.ventoy_bundle.title,
              description: t.studio.modeCards.ventoy_bundle.desc,
              badge: t.guided.goalStep.betaBadge,
              icon: (
                <Sparkles
                  className="w-3.5 h-3.5 text-accent-fg shrink-0"
                  aria-hidden="true"
                />
              ),
            },
            {
              value: "vm_seed",
              title: t.studio.modeCards.vm_seed.title,
              description: t.studio.modeCards.vm_seed.desc,
              badge: t.guided.goalStep.betaBadge,
              icon: (
                <Disc
                  className="w-3.5 h-3.5 text-accent-fg shrink-0"
                  aria-hidden="true"
                />
              ),
            },
            {
              value: "virtual_usb_image",
              title: t.v05.modes.virtualUsbTitle,
              description: t.v05.modes.virtualUsbDesc,
              badge: t.guided.goalStep.betaBadge,
              icon: (
                <HardDrive
                  className="w-3.5 h-3.5 text-accent-fg shrink-0"
                  aria-hidden="true"
                />
              ),
            },
          ]}
        />

        <div className="pt-2 border-t border-border-subtle flex justify-end">
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setUiMode("expert")}
            leftIcon={<SlidersHorizontal className="w-3.5 h-3.5" />}
          >
            {t.guided.goalStep.advancedSwitchExpert}
          </Button>
        </div>
      </Disclosure>
    </fieldset>
  );
}
