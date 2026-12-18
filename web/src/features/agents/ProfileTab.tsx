import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState } from "react";
import type { Agent, AgentIcon, ModelRef, ReasoningEffort } from "../../api/bindings";
import { asApiError, findModel, useCore } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { Button } from "../../components/ui/button";
import { textareaClass } from "../../components/ui/field";
import { Banner } from "../../components/ui/misc";
import { AgentAvatar } from "../../components/agent-avatar";
import { ModelPicker, ReasoningPicker } from "../chat/ModelPicker";
import type { AvatarChoice } from "./AvatarPicker";
import type { Guard } from "./AgentsPage";
import { NameField, RoleField } from "./fields";

const AvatarPicker = lazy(() => import("./AvatarPicker").then((m) => ({ default: m.AvatarPicker })));
const DESC_MAX = 280;
const DESC_COUNT_FROM = 240;

type Draft = { name: string; role: string; description: string; icon: AgentIcon; model: ModelRef | null; reasoning: ReasoningEffort | null };
const draftOf = (a: Agent): Draft => ({ name: a.name, role: a.role ?? "", description: a.description ?? "", icon: a.icon, model: a.model, reasoning: a.reasoning });

/** Design 5.4: who the agent is, in a short form; a save bar appears only with changes. */
export function ProfileTab({ agent, onGuard, announce, rename }: { agent: Agent; onGuard: (g: Guard | null) => void; announce: (s: string) => void; rename?: boolean }) {
  const t = useT();
  const core = useCore();
  const nameId = useId();
  const descId = useId();
  const nameRef = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState<Draft>(() => draftOf(agent));
  const [nameError, setNameError] = useState<string>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [saving, setSaving] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [avatarOpen, setAvatarOpen] = useState(false);
  const readOnly = !!agent.archived_at;
  const dirty = JSON.stringify(draft) !== JSON.stringify(draftOf(agent));
  const levels = findModel(core, draft.model)?.model?.reasoning_levels ?? [];
  const taken = draft.name.trim() !== agent.name && !!core.agents?.some((a) => a.id !== agent.id && a.name.trim().toLowerCase() === draft.name.trim().toLowerCase());
  const set = (patch: Partial<Draft>) => setDraft((d) => ({ ...d, ...patch }));

  // A fresh copy opens with the name selected to rename it (5.3).
  useEffect(() => {
    if (rename) nameRef.current?.select();
  }, [rename]);

  const save = useCallback(async () => {
    if (!draft.name.trim()) {
      setNameError(t("agents.new.nameRequired"));
      nameRef.current?.focus();
      return false;
    }
    setSaving(true);
    setError(undefined);
    try {
      await core.api.agentUpdate({
        agent_id: agent.id,
        name: draft.name.trim(),
        role: draft.role.trim() || null,
        description: draft.description.trim() || null,
        icon: draft.icon,
        model: draft.model,
        reasoning: levels.length ? draft.reasoning : null,
        memory_budget_tokens: agent.memory_budget_tokens,
      });
      await core.reloadAgents();
      announce(t("a11y.agents.saved"));
      return true;
    } catch (e) {
      setError(asApiError(e));
      return false;
    } finally {
      setSaving(false);
    }
  }, [core, agent, draft, levels.length, announce, t]);

  const discard = useCallback(() => setDraft(draftOf(agent)), [agent]);

  useEffect(() => {
    onGuard({ dirty, what: "profile", save, discard });
  }, [dirty, save, discard, onGuard]);
  useEffect(() => () => onGuard(null), [onGuard]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "s") {
        e.preventDefault();
        if (dirty && !readOnly) void save();
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [dirty, readOnly, save]);

  async function onPick(c: AvatarChoice) {
    if ("icon" in c) return set({ icon: c.icon });
    try {
      const updated = await core.api.agentIconUpload({ agent_id: agent.id, image_base64: c.upload.base64 });
      await core.reloadAgents();
      set({ icon: updated.icon });
    } catch (e) {
      setError(asApiError(e));
    }
  }

  const count = [...draft.description].length;

  return (
    <form
      className="flex flex-col gap-5 pb-16"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      {error && <Banner tone="danger">{errorText(t, error, { agent: agent.name })}</Banner>}
      <div className="flex flex-col gap-1">
        <span className="text-sm font-medium">{t("agents.profile.avatar")}</span>
        <div className="flex items-center gap-3">
          <AgentAvatar agent={{ ...agent, icon: draft.icon }} size={64} />
          {!readOnly && <Button onClick={() => setAvatarOpen(true)}>{t("agents.avatar.change")}</Button>}
        </div>
      </div>
      <NameField
        id={nameId}
        inputRef={nameRef}
        value={draft.name}
        readOnly={readOnly}
        error={nameError}
        taken={taken}
        onChange={(v) => {
          set({ name: v });
          if (v.trim()) setNameError(undefined);
        }}
      />
      <RoleField value={draft.role} readOnly={readOnly} onChange={(v) => set({ role: v })} />
      <div className="flex flex-col gap-1">
        <label htmlFor={descId} className="text-sm font-medium">
          {t("agents.profile.description")}
        </label>
        <textarea
          id={descId}
          rows={3}
          maxLength={DESC_MAX}
          readOnly={readOnly}
          value={draft.description}
          aria-describedby={`${descId}-hint`}
          onChange={(e) => set({ description: e.target.value })}
          className={textareaClass}
        />
        <div className="flex justify-between gap-2 text-xs text-muted">
          <p id={`${descId}-hint`}>{t("agents.profile.description.hint")}</p>
          {/* Shown from 240; read out only past 90 % (design §8). */}
          <span aria-live={count >= DESC_MAX * 0.9 ? "polite" : "off"} className="tabular shrink-0">
            {count >= DESC_COUNT_FROM ? t("agents.profile.description.count", { n: count }) : ""}
          </span>
        </div>
      </div>
      <div className="flex flex-col gap-1">
        <span className="text-sm font-medium">{t("agents.new.model")}</span>
        <div className="flex flex-wrap items-center gap-1">
          <ModelPicker value={draft.model} disabled={readOnly} onChange={(m) => set({ model: m, reasoning: findModel(core, m)?.model?.default_reasoning ?? null })} open={pickerOpen} onOpenChange={setPickerOpen} side="bottom" />
          {!readOnly && <ReasoningPicker levels={levels} value={draft.reasoning ?? findModel(core, draft.model)?.model?.default_reasoning ?? null} onChange={(r) => set({ reasoning: r })} />}
        </div>
        <p className="text-xs text-muted">{t("agents.profile.model.hint")}</p>
      </div>
      <div className="flex flex-col gap-1">
        <span className="text-sm font-medium">{t("agents.profile.workdir.label")}</span>
        <div className="flex flex-wrap items-center gap-2">
          <code title={agent.workdir} className="min-w-0 break-all rounded-sm bg-sunken px-2 py-1 font-mono text-sm">
            {agent.workdir}
          </code>
          <Button size="sm" variant="ghost" onClick={() => void core.api.appRevealFolder({ path: agent.workdir }).catch((e) => setError(asApiError(e)))}>
            {t("agents.profile.reveal")}
          </Button>
        </div>
        <p className="text-xs text-muted">{t("agents.profile.workdir.hint")}</p>
      </div>
      {dirty && !readOnly && (
        <div className="sticky bottom-0 -mx-6 flex justify-end gap-2 border-t border-border bg-background px-6 py-3">
          <Button variant="ghost" onClick={discard}>
            {t("common.discard")}
          </Button>
          <Button type="submit" variant="primary" loading={saving}>
            {t("common.save")}
          </Button>
        </div>
      )}
      {avatarOpen && (
        <Suspense>
          <AvatarPicker open={avatarOpen} onOpenChange={setAvatarOpen} name={draft.name} agentId={agent.id} value={draft.icon} onPick={(c) => void onPick(c)} />
        </Suspense>
      )}
    </form>
  );
}
