import {
  forwardRef,
  useId,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from "react";

export interface FieldProps {
  label: string;
  htmlFor?: string;
  hint?: string;
  error?: string | null;
  required?: boolean;
  optionalBadge?: string;
  className?: string;
  children: (ids: {
    inputId: string;
    describedBy: string | undefined;
    invalid: boolean;
  }) => ReactNode;
}

/**
 * Accessible form field wrapper linking `<label>`, hint text, and `role="alert"` validation error
 * via deterministic `useId()` bindings.
 */
export function Field({
  label,
  htmlFor,
  hint,
  error,
  required = false,
  optionalBadge,
  className = "",
  children,
}: FieldProps) {
  const generatedId = useId();
  const inputId = htmlFor ?? generatedId;
  const hintId = hint ? `${inputId}-hint` : undefined;
  const errorId = error ? `${inputId}-error` : undefined;
  const describedBy =
    [errorId, hintId].filter(Boolean).join(" ") || undefined;
  const invalid = Boolean(error);

  return (
    <div className={`space-y-1.5 ${className}`}>
      <div className="flex items-center justify-between gap-2">
        <label
          htmlFor={inputId}
          className="text-xs font-medium text-fg-secondary flex items-center gap-1"
        >
          <span>{label}</span>
          {required && (
            <span className="text-danger-fg" aria-hidden="true">
              *
            </span>
          )}
        </label>
        {optionalBadge && (
          <span className="text-[11px] text-fg-muted">{optionalBadge}</span>
        )}
      </div>

      {children({ inputId, describedBy, invalid })}

      {error && (
        <p
          id={errorId}
          role="alert"
          className="text-[11.5px] text-danger-fg leading-snug"
        >
          {error}
        </p>
      )}
      {hint && (
        <p id={hintId} className="text-[11.5px] text-fg-muted leading-snug">
          {hint}
        </p>
      )}
    </div>
  );
}

const BASE_CONTROL_CLASSES =
  "w-full rounded-lg bg-surface-well text-[13px] text-fg-primary placeholder:text-fg-muted/80 border transition select-text disabled:cursor-not-allowed";

function controlBorder(invalid?: boolean): string {
  return invalid
    ? "border-danger-solid focus:border-danger-solid"
    : "border-border-control hover:border-fg-muted focus:border-accent-solid";
}

export interface TextInputProps extends InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
}

export const TextInput = forwardRef<HTMLInputElement, TextInputProps>(
  function TextInput({ invalid = false, className = "", ...rest }, ref) {
    return (
      <input
        ref={ref}
        aria-invalid={invalid || undefined}
        className={`h-9 px-3 ${BASE_CONTROL_CLASSES} ${controlBorder(invalid)} ${className}`}
        {...rest}
      />
    );
  },
);

export interface SelectInputProps
  extends SelectHTMLAttributes<HTMLSelectElement> {
  invalid?: boolean;
}

export const SelectInput = forwardRef<HTMLSelectElement, SelectInputProps>(
  function SelectInput({ invalid = false, className = "", ...rest }, ref) {
    return (
      <select
        ref={ref}
        aria-invalid={invalid || undefined}
        className={`h-9 px-2.5 cursor-pointer ${BASE_CONTROL_CLASSES} ${controlBorder(invalid)} ${className}`}
        {...rest}
      />
    );
  },
);

export interface TextAreaProps
  extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
}

export const TextArea = forwardRef<HTMLTextAreaElement, TextAreaProps>(
  function TextArea({ invalid = false, className = "", ...rest }, ref) {
    return (
      <textarea
        ref={ref}
        aria-invalid={invalid || undefined}
        className={`p-2.5 ${BASE_CONTROL_CLASSES} ${controlBorder(invalid)} ${className}`}
        {...rest}
      />
    );
  },
);
