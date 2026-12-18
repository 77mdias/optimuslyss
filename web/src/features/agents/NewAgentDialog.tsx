import { lazy, Suspense, useId, useRef, useState } from "react";
import { FolderLock } from "lucide-react";
import type { AgentIcon, ModelRef } from "../../api/bindings";
import { asApiError, findModel, useCore, usableModels } from "../../core/core";
import { errorText, useT } from "../../i18n";
import { navigate } from "../../lib/router";
import { Button } from "../../components/ui/button";
import { Dialog } from "../../components/ui/dialog";
import { Banner } from "../../components/ui/misc";
import { AgentAvatar } from "../../components/agent-avatar";
import { ModelPicker } from "../chat/ModelPicker";
import { getLastModel } from "../chat/session";
import type { AvatarChoice } from "./AvatarPicker";
import { NameField, RoleField, suggestedIcon } from "./fields";

const AvatarPicker = lazy(() => import("./AvatarPicker").then((m) => ({ default: m.AvatarPicker })));

/** Design 5.2: create with the minimum in under 30 s; the rest is tuned later. */
export function NewAgentDialog({ open, onOpenChange, onCreated }: { open: boolean; onOpenChange: (o: boolean) => void; onCreated: (name: string) => void }) {
  return open ? <NewAgentForm onOpenChange={onOpenChange} onCreated={onCreated} /> : null;
}

function NewAgentForm({ onOpenChange, onCreated }: { onOpenChange: (o: boolean) => void; onCreated: (name: string) => void }) {
  const t = useT();
  const core = useCore();
  const nameId = useId();
  const nameRef = useRef<HTMLInputElement>(null);
  const usable = usableModels(core);
  const initialModel = (): ModelRef | null => {
    const ok = (r?: ModelRef | null) => !!r && usable.some((u) => u.provider.id === r.provider_id && u.model.id === r.model_id);
    const last = [getLastModel(), core.threads?.[0]?.last_model].find(ok);
    const first = usable[0];
    return last ?? (first ? { provider_id: first.provider.id, model_id: first.model.id } : null);
  };
  const [name, setName] = useState("");
  const [role, setRole] = useState("");
  const [icon, setIcon] = useState<AgentIcon>(() => suggestedIcon(t, ""));
  const [handPicked, setHandPicked] = useState(false);
  const [upload, setUpload] = useState<{ base64: string; preview: string }>();
  const [model, setModel] = useState<ModelRef | null>(initialModel);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [avatarOpen, setAvatarOpen] = useState(false);
  const [nameError, setNameError] = useState<string>();
  const [error, setError] = useState<ReturnType<typeof asApiError>>();
  const [busy, setBusy] = useState(false);
  const taken = !!name.trim() && !!core.agents?.some((a) => a.name.trim().toLowerCase() === name.trim().toLowerCase());

  async function create() {
    if (busy) return;
    if (!name.trim()) {
      setNameError(t("agents.new.nameRequired"));
      nameRef.current?.focus();
      return;
    }
    setBusy(true);
    setError(undefined);
    try {
      const found = findModel(core, model)?.model;
      const agent = await core.api.agentCreate({ name: name.trim(), role: role.trim() || null, description: null, icon, model, reasoning: found?.default_reasoning ?? null });
      // An image goes up after creation (contract: `agent.icon_upload` needs the agent).
      if (upload) await core.api.agentIconUpload({ agent_id: agent.id, image_base64: upload.base64 }).catch(() => {});
      await core.reloadAgents();
      onOpenChange(false);
      navigate({ page: "agents", id: agent.id, tab: "instructions" });
      onCreated(agent.name);
    } catch (e) {
      setError(asApiError(e));
    } finally {
      setBusy(false);
    }
  }

  const onPick = (c: AvatarChoice) => {
    setHandPicked(true);
    if ("icon" in c) {
      setIcon(c.icon);
      setUpload(undefined);
    } else setUpload(c.upload);
  };

  return (
    <Dialog open onOpenChange={onOpenChange} title={t("agents.new.title")} busy={busy} className="max-w-[560px]">
      <form
        className="flex flex-col gap-4"
        noValidate
        onSubmit={(e) => {
          e.preventDefault();
          void create();
        }}
      >
        {error && <Banner tone="danger">{errorText(t, error)}</Banner>}
        <div className="flex items-center gap-3">
          {upload ? <img src={upload.preview} alt="" width={64} height={64} className="rounded-md border border-border" /> : <AgentAvatar icon={icon} name={name} size={64} />}
          <Button onClick={() => setAvatarOpen(true)}>{t("agents.avatar.change")}</Button>
        </div>
        <NameField
          id={nameId}
          inputRef={nameRef}
          value={name}
          onChange={(v) => {
            setName(v);
            if (v.trim()) setNameError(undefined);
          }}
          error={nameError}
          taken={taken}
          onEnter={() => void create()}
        />
        <RoleField
          value={role}
          onChange={(v) => {
            setRole(v);
            // The role suggests the avatar only until the user picks one by hand (5.2).
            if (!handPicked) setIcon(suggestedIcon(t, v));
          }}
        />
        <div className="flex flex-col gap-1">
          <span className="text-sm font-medium">{t("agents.new.model")}</span>
          {usable.length ? (
            <div>
              <ModelPicker value={model} onChange={setModel} open={pickerOpen} onOpenChange={setPickerOpen} side="bottom" />
            </div>
          ) : (
            <p className="text-sm">
              {t("agents.new.noProvider")}{" "}
              <a
                href="#/providers"
                className="text-primary underline"
                onClick={() => onOpenChange(false)}
              >
                {t("agents.new.goProviders")}
              </a>
            </p>
          )}
        </div>
        <p className="flex items-start gap-2 text-sm text-muted">
          <FolderLock aria-hidden className="mt-0.5 size-4 shrink-0" />
          {t("agents.new.safeDefault")}
        </p>
        <div className="flex justify-end gap-2">
          <Button onClick={() => onOpenChange(false)} disabled={busy}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" variant="primary" loading={busy}>
            {t("agents.new.create")}
          </Button>
        </div>
      </form>
      {avatarOpen && (
        <Suspense>
          <AvatarPicker open={avatarOpen} onOpenChange={setAvatarOpen} name={name} value={icon} onPick={onPick} />
        </Suspense>
      )}
    </Dialog>
  );
}
