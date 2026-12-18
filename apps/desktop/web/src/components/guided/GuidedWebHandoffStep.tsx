import { useState } from "react";
import { useEnvironment, useIntentConfig } from "../../state/wizardStore";
import { WebWorkshopHandoffPanel } from "../flash/WebWorkshopHandoffPanel";

export function GuidedWebHandoffStep() {
  const { t, catalog } = useEnvironment();
  const {
    distroId,
    includeLiveEntry,
    setIncludeLiveEntry,
    username,
    localization,
    experience,
    software,
    activeRecipeBanner,
  } = useIntentConfig();

  const [webCopiedKind, setWebCopiedKind] = useState<
    "pcDownload" | "mobileLink" | "link" | "cli" | null
  >(null);

  const currentDistro =
    catalog?.distros.find((d) => d.id === distroId) ?? catalog?.distros[0];

  return (
    <div className="space-y-5">
      <div className="space-y-1.5 text-center sm:text-left">
        <h1 className="text-xl sm:text-2xl font-bold text-fg-primary tracking-tight">
          {t.guided.setupStep.webHandoffTitle}
        </h1>
        <p className="text-sm text-fg-secondary leading-relaxed">
          {t.guided.setupStep.webHandoffSubtitle}
        </p>
      </div>

      <WebWorkshopHandoffPanel
        distroId={distroId}
        distroName={currentDistro?.name ?? distroId}
        includeLiveEntry={includeLiveEntry}
        setIncludeLiveEntry={setIncludeLiveEntry}
        localization={localization}
        experience={experience}
        software={software}
        recipeTitle={activeRecipeBanner?.title}
        username={username}
        webCopiedKind={webCopiedKind}
        setWebCopiedKind={setWebCopiedKind}
        t={t}
      />
    </div>
  );
}
