export function PanelSkeleton({ label = "Loading..." }: { label?: string }) {
  return (
    <div
      role="status"
      aria-busy="true"
      aria-live="polite"
      className="space-y-4 animate-pulse motion-reduce:animate-none"
    >
      <span className="sr-only">{label}</span>
      <div className="space-y-2">
        <div className="h-5 w-48 rounded bg-surface-2" />
        <div className="h-3.5 w-80 max-w-full rounded bg-surface-2/80" />
      </div>
      <div className="rounded-lg bg-surface-2 border border-border-subtle p-4 space-y-3">
        <div className="h-4 w-36 rounded bg-surface-well" />
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <div className="h-24 rounded-md bg-surface-well" />
          <div className="h-24 rounded-md bg-surface-well" />
        </div>
      </div>
    </div>
  );
}
