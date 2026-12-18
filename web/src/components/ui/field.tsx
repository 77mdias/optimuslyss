import { useId, type ComponentProps, type ReactNode } from "react";
import { cn } from "../../lib/utils";

export const inputClass =
  "h-control w-full rounded-md border border-border-strong bg-surface px-2 text-base placeholder:text-muted read-only:bg-sunken disabled:opacity-50 aria-invalid:border-destructive";

/** `inputClass` without the fixed height (tailwind-merge does not see `h-control` as a height). */
export const textareaClass = `${inputClass.replace("h-control ", "")} py-1.5`;

export function Input({ className, ...props }: ComponentProps<"input">) {
  return <input className={cn(inputClass, className)} {...props} />;
}

/**
 * Label, control, hint and error wired together: the error is linked by
 * `aria-describedby` and sets `aria-invalid` (design §8, "Adicionar provedor").
 */
export function Field({
  id: fixedId,
  label,
  hint,
  error,
  errorRole,
  className,
  children,
}: {
  /** A stable id for the control, when other code needs to find it. */
  id?: string;
  label: ReactNode;
  hint?: ReactNode;
  error?: ReactNode;
  /** `alert` when the error appears without the user leaving the field. */
  errorRole?: "alert";
  className?: string;
  children: (props: { id: string; "aria-describedby"?: string; "aria-invalid"?: true }) => ReactNode;
}) {
  const generated = useId();
  const id = fixedId ?? generated;
  const hintId = hint ? `${id}-hint` : undefined;
  const errorId = error ? `${id}-error` : undefined;
  const describedBy = [errorId, hintId].filter(Boolean).join(" ") || undefined;
  return (
    <div className={cn("flex flex-col gap-1", className)}>
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      {children({ id, "aria-describedby": describedBy, "aria-invalid": error ? true : undefined })}
      {error && (
        <p id={errorId} role={errorRole} className="text-sm text-destructive">
          {error}
        </p>
      )}
      {hint && (
        <p id={hintId} className="text-xs text-muted">
          {hint}
        </p>
      )}
    </div>
  );
}
