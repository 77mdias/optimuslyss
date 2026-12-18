import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState } from "react";
import { TriangleAlert } from "lucide-react";
import type { Agent, Instructions } from "../../api/bindings";
import { asApiError, findModel, useCore } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { fmtTokens } from "../../lib/format";
import { usePrefs } from "../../lib/prefs";
import { cn } from "../../lib/utils";
import { Button } from "../../components/ui/button";
import { inputClass } from "../../components/ui/field";
import { Banner, Skeleton } from "../../components/ui/misc";
import type { Guard } from "./AgentsPage";

// The chat's Markdown renderer, with its safety rules (M1 §5.6.7): same chunk, no extra weight.
const Markdown = lazy(() => import("../chat/Markdown").then((m) => ({ default: m.Markdown })));

const LIMIT = 64 * 1024;
const bytes = (s: string) => new TextEncoder().encode(s).length;
/** Local estimate while typing (bytes ÷ 4, to tens); the core's number after saving (also an estimate, D-M2-6). */
const estimate = (s: string) => Math.round(bytes(s) / 4 / 10) * 10;

/**
 * Design 5.5 with the plan's adjustments: the agent uses the copy confirmed in the app, so a file
 * changed outside the app (`needs_review`) shows the disk text and waits for Save (A-04); a save
 * against a changed file is `instructions_conflict` and the user picks which text wins.
 */
export function InstructionsTab({ agent, onGuard, announce }: { agent: Agent; onGuard: (g: Guard | null) => void; announce: (s: string) => void }) {
  const t = useT();
  const { lang } = usePrefs();
  const core = useCore();
  const id = useId();
  const editorRef = useRef<HTMLTextAreaElement>(null);
  const escaped = useRef(false);
  const [loaded, setLoaded] = useState<Instructions>();
  const [text, setText] = useState("");
  const [mode, setMode] = useState<"edit" | "preview">("edit");
  const [started, setStarted] = useState(false);
  const [loadError, setLoadError] = useState<ReturnType<typeof asApiError>>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [conflict, setConflict] = useState<Instructions>();
  const [saving, setSaving] = useState(false);
  const readOnly = !!agent.archived_at;
  const dirty = !!loaded && text !== loaded.text;
  const textRef = useRef(text);
  const loadedRef = useRef(loaded);
  useEffect(() => {
    textRef.current = text;
    loadedRef.current = loaded;
  });

  const load = useCallback(async () => {
    try {
      const got = await core.api.agentInstructionsGet({ agent_id: agent.id });
      const prev = loadedRef.current;
      const localEdit = !!prev && textRef.current !== prev.text;
      if (prev && got.sha256 !== prev.sha256) {
        // Changed on disk: reload by itself unless the user is editing (then the conflict banner).
        if (localEdit) return setConflict(got);
        announce(t("instructions.reloaded"));
      }
      setLoaded(got);
      if (!localEdit) setText(got.text);
      setLoadError(undefined);
    } catch (e) {
      setLoadError(asApiError(e));
    }
  }, [core.api, agent.id, announce, t]);

  // Checked when the tab opens and when the window comes back to focus (D-M2-5: no file watcher).
  useEffect(() => {
    const timer = setTimeout(() => void load(), 0);
    const onFocus = () => void load();
    addEventListener("focus", onFocus);
    return () => {
      clearTimeout(timer);
      removeEventListener("focus", onFocus);
    };
  }, [load]);

  const save = useCallback(
    async (base = loadedRef.current?.sha256) => {
      if (!base || bytes(textRef.current) > LIMIT) return false;
      setSaving(true);
      setError(undefined);
      try {
        const saved = await core.api.agentInstructionsPut({ agent_id: agent.id, text: textRef.current, base_sha256: base });
        setLoaded(saved);
        setConflict(undefined);
        announce(t("instructions.saved"));
        return true;
      } catch (e) {
        const ae = asApiError(e);
        if (ae.code === "instructions_conflict") {
          core.api.agentInstructionsGet({ agent_id: agent.id }).then(setConflict, () => {});
        } else setError(ae);
        return false;
      } finally {
        setSaving(false);
      }
    },
    [core.api, agent.id, announce, t],
  );
  const discard = useCallback(() => setText(loadedRef.current?.text ?? ""), []);

  useEffect(() => {
    onGuard({ dirty, what: "instructions", save: () => save(), discard });
  }, [dirty, save, discard, onGuard]);
  useEffect(() => () => onGuard(null), [onGuard]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && !e.shiftKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if ((dirty || loadedRef.current?.needs_review) && !readOnly) void save();
      } else if (ctrl && e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        setMode((m) => (m === "edit" ? "preview" : "edit"));
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [dirty, readOnly, save]);

  if (loadError && !loaded)
    return (
      <Banner tone="danger" actions={<Button size="sm" onClick={() => void load()}>{t("common.retry")}</Button>}>
        {errorText(t, loadError, { path: "AGENTS.md" })}
      </Banner>
    );
  if (!loaded)
    return (
      <div aria-hidden className="flex flex-col gap-2">
        {Array.from({ length: 8 }, (_, i) => (
          <Skeleton key={i} className="h-4" />
        ))}
      </div>
    );

  const tooLarge = bytes(text) > LIMIT;
  const model = findModel(core, agent.model)?.model;
  const window = loaded.window ?? model?.context_window ?? null;
  const tokens = dirty ? estimate(text) : loaded.tokens;
  const share = window ? tokens / window : 0;
  const percent = new Intl.NumberFormat(lang, { style: "percent", maximumFractionDigits: 1 }).format(share);
  const tokenText = window && model ? t("instructions.tokens", { tokens: fmtTokens(tokens, lang), percent, model: model.label, window: fmtTokens(window, lang) }) : t("instructions.tokens.noModel", { tokens: fmtTokens(tokens, lang) });
  const empty = !loaded.text && !text && !started;
  const canSave = !readOnly && !tooLarge && (dirty || loaded.needs_review);

  return (
    <div className="flex flex-col gap-3 pb-16">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold">{t("instructions.title")}</h2>
        {!empty && (
          <fieldset className="flex overflow-hidden rounded-md border border-border-strong">
            <legend className="sr-only">{t("instructions.mode")}</legend>
            {(["edit", "preview"] as const).map((m) => (
              <label key={m} className="flex h-control-sm cursor-pointer items-center px-3 text-sm has-[:checked]:bg-accent-soft has-[:checked]:font-medium has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-ring">
                <input type="radio" name={`${id}-mode`} checked={mode === m} onChange={() => setMode(m)} className="sr-only" />
                {t(m === "edit" ? "instructions.edit" : "instructions.preview")}
              </label>
            ))}
          </fieldset>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <code title={loaded.path} className="min-w-0 break-all font-mono text-sm text-muted">
          {loaded.path}
        </code>
        <Button size="sm" variant="ghost" onClick={() => void core.api.appRevealFolder({ path: agent.workdir.replace(/\/work$/, "") }).catch((e) => setError(asApiError(e)))}>
          {t("agents.profile.reveal")}
        </Button>
      </div>

      {loaded.needs_review && !conflict && <Banner tone="warning">{t("instructions.needsReview")}</Banner>}
      {conflict && (
        <Banner
          tone="warning"
          actions={
            <>
              <Button
                size="sm"
                onClick={() => {
                  setLoaded(conflict);
                  setText(conflict.text);
                  setConflict(undefined);
                }}
              >
                {t("instructions.conflict.useDisk")}
              </Button>
              <Button size="sm" onClick={() => void save(conflict.sha256)}>
                {t("instructions.conflict.keepMine")}
              </Button>
            </>
          }
        >
          {t("instructions.conflict.body")}
        </Banner>
      )}
      {error && <Banner tone="danger">{errorText(t, error, { path: loaded.path })}</Banner>}

      {empty ? (
        <div className="flex flex-col items-start gap-3 rounded-md border border-dashed border-border-strong p-4">
          <p>{t("instructions.empty.body")}</p>
          {!readOnly && (
            <div className="flex flex-wrap gap-2">
              <Button
                onClick={() => {
                  setStarted(true);
                  setTimeout(() => editorRef.current?.focus(), 0);
                }}
              >
                {t("instructions.empty.blank")}
              </Button>
              <Button
                onClick={() => {
                  setStarted(true);
                  setText(t("instructions.template"));
                  setTimeout(() => editorRef.current?.focus(), 0);
                }}
              >
                {t("instructions.empty.template")}
              </Button>
            </div>
          )}
        </div>
      ) : mode === "edit" ? (
        <div className="flex flex-col gap-1">
          <label htmlFor={`${id}-editor`} className="sr-only">
            {t("instructions.editor.label")}
          </label>
          <textarea
            ref={editorRef}
            id={`${id}-editor`}
            value={text}
            readOnly={readOnly}
            spellCheck
            wrap="soft"
            aria-describedby={`${id}-a11y`}
            aria-invalid={tooLarge || undefined}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              // Tab inserts two spaces; Esc then Tab leaves the editor (5.5).
              if (e.key === "Escape") {
                escaped.current = true;
                return;
              }
              if (e.key === "Tab" && !escaped.current && !e.shiftKey && !readOnly) {
                e.preventDefault();
                const el = e.currentTarget;
                const { selectionStart: a, selectionEnd: b } = el;
                setText(`${text.slice(0, a)}  ${text.slice(b)}`);
                requestAnimationFrame(() => el.setSelectionRange(a + 2, a + 2));
                return;
              }
              escaped.current = false;
            }}
            className={cn(inputClass, "field-sizing-content h-auto max-h-[60vh] min-h-64 resize-y py-2 font-mono text-sm")}
          />
          <p id={`${id}-a11y`} className="sr-only">
            {t("instructions.editor.a11yHint")}
          </p>
        </div>
      ) : (
        <div className="min-h-64 rounded-md border border-border p-4">
          <Suspense fallback={<p className="whitespace-pre-wrap">{text}</p>}>
            <Markdown text={text} />
          </Suspense>
        </div>
      )}

      {!empty && (
        <p className={cn("flex items-start gap-1 text-sm text-muted", share > 0.1 && "text-foreground")}>
          {share > 0.1 && <TriangleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-warning" />}
          <span>
            <span className="tabular">{tokenText}</span>
            {share > 0.1 && <span className="block">{t("instructions.tokens.heavy")}</span>}
          </span>
        </p>
      )}
      {tooLarge && (
        <p role="alert" className="text-sm text-destructive">
          {t("instructions.tooLarge")}
        </p>
      )}

      {canSave && (
        <div className="sticky bottom-0 -mx-6 flex justify-end gap-2 border-t border-border bg-background px-6 py-3">
          {dirty && (
            <Button variant="ghost" onClick={discard}>
              {t("common.discard")}
            </Button>
          )}
          <Button variant="primary" loading={saving} onClick={() => void save()}>
            {t("common.save")}
          </Button>
        </div>
      )}
    </div>
  );
}
