import { Suspense, lazy } from "react";
import { PanelSystem } from "./components/PanelSystem";
import { WorkbenchShell } from "./components/WorkbenchShell";
import { WizardProvider, useIntentConfig } from "./state/wizardStore";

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
  const { section } = useIntentConfig();
  switch (section) {
    case "system":
      return <PanelSystem />;
    case "account":
      return (
        <Suspense fallback={null}>
          <PanelAccount />
        </Suspense>
      );
    case "network":
      return (
        <Suspense fallback={null}>
          <PanelNetwork />
        </Suspense>
      );
    case "apps":
      return (
        <Suspense fallback={null}>
          <PanelApps />
        </Suspense>
      );
    case "flash":
      return (
        <Suspense fallback={null}>
          <PanelFlash />
        </Suspense>
      );
  }
}

export function App() {
  return (
    <WizardProvider>
      <WorkbenchShell>
        <ActiveWorkbenchPanel />
      </WorkbenchShell>
    </WizardProvider>
  );
}

export default App;
