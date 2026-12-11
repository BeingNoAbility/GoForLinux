import { PanelAccount } from "./components/PanelAccount";
import { PanelApps } from "./components/PanelApps";
import { PanelFlash } from "./components/PanelFlash";
import { PanelNetwork } from "./components/PanelNetwork";
import { PanelSystem } from "./components/PanelSystem";
import { WorkbenchShell } from "./components/WorkbenchShell";
import { WizardProvider, useIntentConfig } from "./state/wizardStore";

function ActiveWorkbenchPanel() {
  const { section } = useIntentConfig();
  switch (section) {
    case "system":
      return <PanelSystem />;
    case "account":
      return <PanelAccount />;
    case "network":
      return <PanelNetwork />;
    case "apps":
      return <PanelApps />;
    case "flash":
      return <PanelFlash />;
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
