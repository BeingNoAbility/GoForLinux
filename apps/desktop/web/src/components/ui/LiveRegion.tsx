import { create } from "zustand";

interface LiveAnnouncementState {
  politeMessage: string;
  assertiveMessage: string;
  seq: number;
  announce: (message: string, politeness?: "polite" | "assertive") => void;
}

export const useLiveAnnouncementStore = create<LiveAnnouncementState>(
  (set) => ({
    politeMessage: "",
    assertiveMessage: "",
    seq: 0,
    announce: (message, politeness = "polite") =>
      set((state) => ({
        seq: state.seq + 1,
        politeMessage: politeness === "polite" ? message : state.politeMessage,
        assertiveMessage:
          politeness === "assertive" ? message : state.assertiveMessage,
      })),
  }),
);

export function announceStatus(
  message: string,
  politeness: "polite" | "assertive" = "polite",
) {
  useLiveAnnouncementStore.getState().announce(message, politeness);
}

/**
 * Global visually-hidden ARIA live regions mounted once at app root so dynamic actions
 * (recipe import, clipboard copy, step switch, search result count, build finish) are
 * announced cleanly to screen readers.
 */
export function LiveRegion() {
  const polite = useLiveAnnouncementStore((s) => s.politeMessage);
  const assertive = useLiveAnnouncementStore((s) => s.assertiveMessage);
  const seq = useLiveAnnouncementStore((s) => s.seq);

  return (
    <>
      <div
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-seq={seq}
        className="sr-only"
      >
        {polite}
      </div>
      <div
        role="alert"
        aria-live="assertive"
        aria-atomic="true"
        data-seq={seq}
        className="sr-only"
      >
        {assertive}
      </div>
    </>
  );
}
