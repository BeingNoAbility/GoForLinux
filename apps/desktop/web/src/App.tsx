import { StepApps } from "./components/StepApps";
import { StepFlash } from "./components/StepFlash";
import { StepSetup } from "./components/StepSetup";
import { StepSystem } from "./components/StepSystem";
import { WizardShell } from "./components/WizardShell";
import { WizardProvider, useWizard } from "./state/wizardStore";

function ActiveWizardStep() {
  const { step } = useWizard();
  switch (step) {
    case 0:
      return <StepSystem />;
    case 1:
      return <StepSetup />;
    case 2:
      return <StepApps />;
    case 3:
      return <StepFlash />;
  }
}

export function App() {
  return (
    <WizardProvider>
      <WizardShell>
        <ActiveWizardStep />
      </WizardShell>
    </WizardProvider>
  );
}

export default App;
