import { describe, expect, it } from "vitest";
import ts from "./bindings.ts?raw";

// Threat model M1, S-18: no command returns a secret. The only field allowed to
// carry one is the key the owner pastes, in `AddApiKeyParams` (UI to core, once).
describe("generated bindings", () => {
  it("have no secret-looking field outside AddApiKeyParams", () => {
    const offenders: string[] = [];
    let type = "";
    for (const line of ts.split("\n")) {
      type = /^export type (\w+)/.exec(line)?.[1] ?? type;
      const field = /^\t(\w+)\??:/.exec(line)?.[1];
      if (field && /^(key|secret|api_key|apikey|token|password)$/i.test(field) && type !== "AddApiKeyParams") {
        offenders.push(`${type}.${field}`);
      }
    }
    expect(offenders).toEqual([]);
  });
});
