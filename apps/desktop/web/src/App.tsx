import { useEffect } from "react";
import { AppShell } from "./components/AppShell";
import { StepAccount } from "./components/StepAccount";
import { StepApps } from "./components/StepApps";
import { StepFlash } from "./components/StepFlash";
import { StepSystem } from "./components/StepSystem";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { LiveRegion } from "./components/ui/LiveRegion";
import { subscribeDeepLinkRecipe } from "./lib/ipc";
import { subscribeSystemTheme } from "./lib/theme";
import { useAppStore } from "./store/appStore";

function ActiveStep() {
  const isTauri = useAppStore((s) => s.isTauri);
  const step = useAppStore((s) => s.step);
  const effective = !isTauri && step === "account" ? "system" : step;

  switch (effective) {
    case "system":
      return <StepSystem />;
    case "apps":
      return <StepApps />;
    case "account":
      return <StepAccount />;
    case "flash":
      return <StepFlash />;
  }
}

export function App() {
  const t = useAppStore((s) => s.t);
  const bootstrap = useAppStore((s) => s.bootstrap);
  const setStep = useAppStore((s) => s.setStep);
  const applyRecipe = useAppStore((s) => s.applyRecipe);
  const themePreference = useAppStore((s) => s.themePreference);
  const setResolvedTheme = useAppStore((s) => s.setResolvedTheme);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void subscribeDeepLinkRecipe((rec) => applyRecipe(rec)).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, [applyRecipe]);

  useEffect(() => {
    if (themePreference !== "system") return;
    return subscribeSystemTheme((isDark) => {
      const next = isDark ? "dark" : "light";
      document.documentElement.dataset.theme = next;
      document.documentElement.style.colorScheme = next;
      setResolvedTheme(next);
    });
  }, [themePreference, setResolvedTheme]);

  return (
    <ErrorBoundary
      title={t.nav.errorTitle}
      reloadLabel={t.nav.errorReload}
      onReset={() => setStep("system")}
    >
      <LiveRegion />
      <AppShell>
        <ActiveStep />
      </AppShell>
    </ErrorBoundary>
  );
}

export default App;
