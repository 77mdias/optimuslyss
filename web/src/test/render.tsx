import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import axe from "axe-core";
import { expect } from "vitest";
import { commands } from "../api/bindings";
import { MockTransport, type MockOptions } from "../api/mock";
import { App } from "../App";
import { resetSession } from "../features/chat/session";
import { resetPrefs, setPrefs } from "../lib/prefs";
import { showNotice } from "../lib/notice";

/** Renders the whole app against a fresh simulated core, with fast timings. */
export function renderApp(options: MockOptions & { route?: string } = {}) {
  const { route = "/chat", ...mockOptions } = options;
  resetPrefs();
  setPrefs({ lang: "pt-BR" }); // jsdom reports en-US; the spec texts are pt-BR
  showNotice(undefined);
  resetSession();
  history.replaceState(null, "", `#${route}`);
  const mock = new MockTransport({ firstDeltaMs: 5, batchMs: [1, 3], ...mockOptions });
  const user = userEvent.setup();
  const utils = render(<App core={commands(mock)} />);
  return { mock, user, ...utils };
}

/** WCAG 2.1 AA checks axe can run in jsdom (contrast needs real layout, so it is checked in §11.1). */
export async function expectAccessible(node: Element = document.body) {
  const result = await axe.run(node, {
    runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] },
    rules: { "color-contrast": { enabled: false } },
  });
  expect(result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`)).toEqual([]);
}

/** Waits for the shell to be past boot (rail visible). */
export async function ready() {
  await screen.findByRole("navigation", { name: /Principal|Main/ });
}
