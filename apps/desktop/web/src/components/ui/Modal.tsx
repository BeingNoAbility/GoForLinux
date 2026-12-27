import * as Dialog from "@radix-ui/react-dialog";
import { useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";

export interface ModalProps {
  open: boolean;
  onClose: () => void;
  labelledBy: string;
  describedBy?: string;
  /** Optional fallback screen-reader title if children render a custom heading id. */
  srTitle?: string;
  /** Optional element to focus on initial dialog open (never re-runs on re-render). */
  initialFocusRef?: RefObject<HTMLElement | null>;
  /** Optional custom Radix onOpenAutoFocus handler (e.g. to focus a specific field by DOM id). */
  onOpenAutoFocus?: (event: Event) => void;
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
  onOpenAutoFocus,
  lockClose = false,
  maxWidthClass = "max-w-md",
  children,
}: ModalProps) {
  const contentRef = useRef<HTMLDivElement | null>(null);
  const previouslyFocusedRef = useRef<HTMLElement | null>(null);
  const isOpenRef = useRef(open);
  isOpenRef.current = open;

  // Capture the trigger element before Radix FocusScope's useEffect moves focus into the dialog.
  // Controlled Dialog.Root without Dialog.Trigger leaves Radix's internal triggerRef null, which
  // otherwise drops keyboard focus onto document.body on close.
  useLayoutEffect(() => {
    if (!open) {
      isOpenRef.current = false;
      return;
    }
    isOpenRef.current = true;
    const active = document.activeElement;
    if (!contentRef.current?.contains(active)) {
      previouslyFocusedRef.current =
        active instanceof HTMLElement &&
        active !== document.body &&
        active !== document.documentElement
          ? active
          : null;
    }
    return () => {
      isOpenRef.current = false;
    };
  }, [open]);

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
        <div className="fixed inset-0 z-50 flex items-center justify-center p-4 sm:p-6 pointer-events-none">
          <Dialog.Content
            ref={contentRef}
            aria-modal="true"
            aria-labelledby={labelledBy}
            aria-describedby={describedBy}
            onOpenAutoFocus={(event) => {
              if (onOpenAutoFocus) {
                onOpenAutoFocus(event);
                return;
              }
              if (initialFocusRef?.current) {
                event.preventDefault();
                initialFocusRef.current.focus();
              }
            }}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              if (isOpenRef.current) return;
              const prevEl = previouslyFocusedRef.current;
              previouslyFocusedRef.current = null;
              if (!prevEl || !prevEl.isConnected) return;
              if (
                "disabled" in prevEl &&
                Boolean((prevEl as HTMLButtonElement).disabled)
              ) {
                return;
              }
              const active = document.activeElement;
              const canRestore =
                active === null ||
                active === document.body ||
                active === document.documentElement ||
                Boolean(contentRef.current?.contains(active));
              if (canRestore) {
                prevEl.focus();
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
            className={`${maxWidthClass} w-full outline-none pointer-events-auto max-h-[calc(100dvh-3rem)] rounded-2xl overflow-y-auto shadow-elevated`}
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
