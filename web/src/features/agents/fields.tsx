import { useId } from "react";
import { useT, type T } from "../../i18n";
import { fold, presetIcon, ROLES } from "../../lib/avatars";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { inputClass } from "../../components/ui/field";
import type { AgentIcon } from "../../api/bindings";

const roleName = (t: T, key: string) => t(`agents.roles.${key}` as Parameters<T>[0]);

/** The avatar a role suggests (design 6.3): a known role name picks its avatar, anything else the generalist. */
export function suggestedIcon(t: T, role: string): AgentIcon {
  const r = ROLES.find((x) => fold(roleName(t, x.key)) === fold(role.trim()));
  return presetIcon(r?.avatar ?? "generalist");
}

/**
 * Role (design 5.2): free text up to 60 characters, with up to 8 suggestions as buttons under it
 * (not a datalist, which WebKitGTK shows badly). Empty field: the first 8; typing filters all of them.
 */
export function RoleField({ value, onChange, readOnly }: { value: string; onChange: (v: string) => void; readOnly?: boolean }) {
  const t = useT();
  const id = useId();
  const q = fold(value.trim());
  const names = ROLES.map((r) => roleName(t, r.key));
  const shown = (q ? names.filter((n) => fold(n).includes(q) && fold(n) !== q) : names).slice(0, 8);
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-sm font-medium">
        {t("agents.new.role")}
      </label>
      <input id={id} value={value} maxLength={60} readOnly={readOnly} onChange={(e) => onChange(e.target.value)} className={inputClass} />
      {!readOnly && shown.length > 0 && (
        <div role="group" aria-label={t("agents.roles.label")} className="flex flex-wrap gap-1 pt-1">
          {shown.map((n) => (
            <Button key={n} size="sm" aria-label={t("agents.roles.use", { role: n })} onClick={() => onChange(n)}>
              {n}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}

/** Name (design 5.2): required, 1–60 characters after trimming; a repeated name only warns. */
export function NameField({
  id,
  value,
  onChange,
  error,
  taken,
  readOnly,
  onEnter,
  inputRef,
}: {
  id: string;
  value: string;
  onChange: (v: string) => void;
  error?: string;
  taken?: boolean;
  readOnly?: boolean;
  onEnter?: () => void;
  inputRef?: React.Ref<HTMLInputElement>;
}) {
  const t = useT();
  const errorId = `${id}-error`;
  const takenId = `${id}-taken`;
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-sm font-medium">
        {t("agents.new.name")} <span aria-hidden>*</span>
      </label>
      <input
        ref={inputRef}
        id={id}
        value={value}
        required
        maxLength={60}
        readOnly={readOnly}
        aria-invalid={error ? true : undefined}
        aria-describedby={cn(error && errorId, taken && takenId) || undefined}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && onEnter) {
            e.preventDefault();
            onEnter();
          }
        }}
        className={inputClass}
      />
      {error && (
        <p id={errorId} className="text-sm text-destructive">
          {error}
        </p>
      )}
      {taken && !error && (
        <p id={takenId} className="text-sm text-muted">
          {t("agents.new.nameTaken")}
        </p>
      )}
    </div>
  );
}
