import { Suspense, lazy } from "react";
import { PanelSystem } from "./components/PanelSystem";
import { WorkbenchShell } from "./components/WorkbenchShell";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { PanelSkeleton } from "./components/ui/PanelSkeleton";
import {
  WizardProvider,
  useEnvironment,
  useIntentConfig,
} from "./state/wizardStore";

const PanelAccount = lazy(() =>
  import("./components/PanelAccount").then((m) => ({
    default: m.PanelAccount,
  })),
);
const PanelNetwork = lazy(() =>
  import("./components/PanelNetwork").then((m) => ({
    default: m.PanelNetwork,
  })),
);
const PanelApps = lazy(() =>
  import("./components/PanelApps").then((m) => ({ default: m.PanelApps })),
);
const PanelFlash = lazy(() =>
  import("./components/PanelFlash").then((m) => ({ default: m.PanelFlash })),
);

function ActiveWorkbenchPanel() {
  const { isTauri } = useEnvironment();
  const { section } = useIntentConfig();

  // In Web Recipe Studio mode, restrict navigation strictly to the 3 zero-secret steps.
  const effectiveSection =
    !isTauri && (section === "account" || section === "network")
      ? "system"
      : section;

  switch (effectiveSection) {
    case "system":
      return <PanelSystem />;
    case "account":
      return (
        <Suspense fallback={<PanelSkeleton />}>
          <PanelAccount />
        </Suspense>
      );
    case "network":
      return (
        <Suspense fallback={<PanelSkeleton />}>
          <PanelNetwork />
        </Suspense>
      );
    case "apps":
      return (
        <Suspense fallback={<PanelSkeleton />}>
          <PanelApps />
        </Suspense>
      );
    case "flash":
      return (
        <Suspense fallback={<PanelSkeleton />}>
          <PanelFlash />
        </Suspense>
      );
  }
}

function AppBoundary() {
  const { t } = useEnvironment();
  const { setSection } = useIntentConfig();

  return (
    <ErrorBoundary
      title={t.studio.errorBoundaryTitle}
      reloadLabel={t.studio.errorBoundaryReload}
      onReset={() => setSection("system")}
    >
      <WorkbenchShell>
        <ActiveWorkbenchPanel />
      </WorkbenchShell>
    </ErrorBoundary>
  );
}

export function App() {
  return (
    <WizardProvider>
      <AppBoundary />
    </WizardProvider>
  );
}

export default App;
