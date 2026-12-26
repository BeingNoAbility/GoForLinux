import { describe, expect, it } from "vitest";
import { buildOfflineCheatSheetText, renderQrSvgPath } from "../src/lib/qr";
import { useAppStore } from "../src/store/appStore";

describe("GoForLinux v2 Clean Store & QR Cheat-Sheet", () => {
  it("generates zero-secret offline QR cheat-sheet <= 220 UTF-8 bytes", () => {
    const text = buildOfflineCheatSheetText({
      distroName: "Ubuntu 26.04 LTS",
      username: "alex",
      hostname: "alex-pc",
      safetyMode: "interactive_storage",
      oemBrand: "Lenovo",
      bootHotkey: "F12",
      biosSetupKey: "F2",
      vmdTip: "F2 -> Configuration -> Storage -> AHCI",
      uiLang: "zh-CN",
    });
    expect(new TextEncoder().encode(text).length).toBeLessThanOrEqual(220);
    expect(text).toContain("alex@alex-pc");
    expect(renderQrSvgPath(text, "M")).not.toBeNull();
  });

  it("derives username & hostname cleanly from display name and toggles presets", () => {
    useAppStore.setState({
      displayName: "",
      username: "",
      usernameTouched: false,
      hostname: "",
      hostnameTouched: false,
    });
    useAppStore.getState().setDisplayName("Alex Chen");
    expect(useAppStore.getState().username).toBe("alexchen");
    expect(useAppStore.getState().hostname).toBe("alexchen-pc");

    useAppStore.getState().clearSelectedApps();
    useAppStore.getState().togglePreset("gaming");
    expect(useAppStore.getState().software.curated_ids).toContain("steam");
    expect(useAppStore.getState().experience.gaming_ready).toBe(true);
  });
});
