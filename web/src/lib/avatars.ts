import type { AgentIcon } from "../api/bindings";

/**
 * The 16 built-in avatars (design 6.3, `web/public/avatars/`): white figures on a transparent
 * background, painted with the agent's colour. `color` is the starting colour of a new agent
 * (plan §3.5); the user may pick any `#rrggbb`.
 */
export const PRESETS = [
  { id: "generalist", pt: "Generalista", en: "Generalist", color: "#0f8a8a" },
  { id: "architect", pt: "Arquitetura", en: "Architecture", color: "#3b6fd4" },
  { id: "developer", pt: "Programação", en: "Development", color: "#3d8b37" },
  { id: "reviewer", pt: "Revisão", en: "Review", color: "#9b4dca" },
  { id: "researcher", pt: "Pesquisa", en: "Research", color: "#6b7a8c" },
  { id: "writer", pt: "Escrita", en: "Writing", color: "#c2408f" },
  { id: "designer", pt: "Design", en: "Design", color: "#d64545" },
  { id: "analyst", pt: "Análise de dados", en: "Data analysis", color: "#a0643c" },
  { id: "tester", pt: "Testes", en: "Testing", color: "#3d8b37" },
  { id: "coordinator", pt: "Coordenação", en: "Coordination", color: "#0f8a8a" },
  { id: "translator", pt: "Tradução", en: "Translation", color: "#c2408f" },
  { id: "support", pt: "Atendimento", en: "Support", color: "#d64545" },
  { id: "security", pt: "Segurança", en: "Security", color: "#9b4dca" },
  { id: "ops", pt: "Operações", en: "Operations", color: "#3b6fd4" },
  { id: "teacher", pt: "Ensino", en: "Teaching", color: "#6b7a8c" },
  { id: "assistant", pt: "Agenda", en: "Scheduling", color: "#0f8a8a" },
] as const;

export type PresetId = (typeof PRESETS)[number]["id"];

/** Suggested roles under the Role field (design 5.2): the first 8 are shown, the rest filter in. */
export const ROLES: { key: string; avatar: PresetId }[] = [
  { key: "developer", avatar: "developer" },
  { key: "reviewer", avatar: "reviewer" },
  { key: "architect", avatar: "architect" },
  { key: "researcher", avatar: "researcher" },
  { key: "writer", avatar: "writer" },
  { key: "designer", avatar: "designer" },
  { key: "analyst", avatar: "analyst" },
  { key: "tester", avatar: "tester" },
  { key: "generalist", avatar: "generalist" },
  { key: "coordinator", avatar: "coordinator" },
  { key: "translator", avatar: "translator" },
  { key: "support", avatar: "support" },
  { key: "security", avatar: "security" },
  { key: "ops", avatar: "ops" },
  { key: "teacher", avatar: "teacher" },
  { key: "assistant", avatar: "assistant" },
];

export function presetIcon(id: string): AgentIcon {
  const p = PRESETS.find((x) => x.id === id) ?? PRESETS[0];
  return { kind: "preset", id: p.id, color: p.color };
}

export const isHexColor = (c: string) => /^#[0-9a-f]{6}$/i.test(c);

/** Fold case and accents for local search ("revisao" finds "Revisão"). */
export function fold(s: string) {
  return s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}
