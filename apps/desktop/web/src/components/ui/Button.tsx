import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { Loader2 } from "lucide-react";

export type ButtonVariant =
  | "primary"
  | "secondary"
  | "ghost"
  | "danger"
  | "warning";
export type ButtonSize = "sm" | "md" | "lg";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  loading?: boolean;
  leftIcon?: ReactNode;
  rightIcon?: ReactNode;
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    "bg-accent-solid hover:bg-accent-hover active:bg-accent-active text-accent-on font-semibold border border-accent-solid shadow-card active:scale-[0.99]",
  secondary:
    "bg-surface-2 hover:bg-surface-hover active:bg-surface-hover-strong text-fg-primary font-medium border border-border-control shadow-card",
  ghost:
    "bg-transparent hover:bg-surface-hover/80 text-fg-secondary hover:text-fg-primary font-medium border border-transparent",
  danger:
    "bg-danger-solid hover:bg-danger-hover active:opacity-95 text-danger-on font-semibold border border-danger-solid shadow-card active:scale-[0.99]",
  warning:
    "bg-warning-solid hover:bg-warning-hover active:opacity-95 text-warning-on font-semibold border border-warning-border shadow-card active:scale-[0.99]",
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: "h-8 px-2.5 text-xs gap-1.5 rounded-lg",
  md: "h-9 px-3.5 text-[13px] gap-2 rounded-lg",
  lg: "h-10 px-4.5 text-sm gap-2 rounded-xl",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = "secondary",
    size = "md",
    loading = false,
    leftIcon,
    rightIcon,
    disabled,
    type = "button",
    className = "",
    children,
    ...rest
  },
  ref,
) {
  const isDisabled = disabled || loading;
  return (
    <button
      ref={ref}
      type={type}
      disabled={isDisabled}
      className={`gfl-touch-target inline-flex items-center justify-center whitespace-nowrap select-none transition cursor-pointer disabled:opacity-45 disabled:cursor-not-allowed ${VARIANT_CLASSES[variant]} ${SIZE_CLASSES[size]} ${className}`}
      {...rest}
    >
      {loading ? (
        <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" aria-hidden="true" />
      ) : (
        leftIcon
      )}
      {children}
      {!loading && rightIcon}
    </button>
  );
});
