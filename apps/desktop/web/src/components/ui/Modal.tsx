import * as Dialog from "@radix-ui/react-dialog";
import type { ReactNode, RefObject } from "react";

export interface ModalProps {
  open: boolean;
  onClose: () => void;
  labelledBy: string;
  describedBy?: string;
  /** Optional fallback screen-reader title if children render a custom heading id. */
  srTitle?: string;
  /** Optional element to focus on initial dialog open (never re-runs on re-render). */
  initialFocusRef?: RefObject<HTMLElement | null>;
  lockClose?: boolean;
  maxWidthClass?: string;
  children: ReactNode;
}

/**
 * Accessible modal dialog built on `@radix-ui/react-dialog`:
 * - Portals to `document.body` and applies `inert` / `aria-hidden` to background content
 * - Stable focus trap that NEVER steals focus when `onClose` identity changes on re-render
 * - Native nested Escape stack and focus restoration to trigger on close
 * - Honors `lockClose` while destructive flash/restore operations are running
 */
export function Modal({
  open,
  onClose,
  labelledBy,
  describedBy,
  srTitle,
  initialFocusRef,
  lockClose = false,
  maxWidthClass = "max-w-md",
  children,
}: ModalProps) {
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen && !lockClose) {
          onClose();
        }
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-overlay-backdrop backdrop-blur-xs" />
        <div className="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-4 pointer-events-none">
          <Dialog.Content
            aria-modal="true"
            aria-labelledby={labelledBy}
            aria-describedby={describedBy}
            onOpenAutoFocus={(event) => {
              if (initialFocusRef?.current) {
                event.preventDefault();
                initialFocusRef.current.focus();
              }
            }}
            onEscapeKeyDown={(event) => {
              if (lockClose) {
                event.preventDefault();
              }
            }}
            onPointerDownOutside={(event) => {
              if (lockClose) {
                event.preventDefault();
              }
            }}
            onInteractOutside={(event) => {
              if (lockClose) {
                event.preventDefault();
              }
            }}
            className={`${maxWidthClass} w-full outline-none pointer-events-auto max-h-[92vh] overflow-y-auto`}
          >
            {/* Visually hidden Radix Title ensures Radix's dev a11y check is always satisfied while
                `aria-labelledby={labelledBy}` points assistive tech to the visible heading. */}
            <Dialog.Title className="sr-only">
              {srTitle ?? "Dialog"}
            </Dialog.Title>
            {children}
          </Dialog.Content>
        </div>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
