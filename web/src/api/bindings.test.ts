import { describe, expect, it } from "vitest";
import ts from "./bindings.ts?raw";

// Threat model M1, S-18: no command returns a secret. Only inputs (`*Params`, UI to
// core, once) may carry one: the pasted key and the vault password.
describe("generated bindings", () => {
  it("have no secret-looking field outside the *Params inputs", () => {
    const offenders: string[] = [];
    let type = "";
    for (const line of ts.split("\n")) {
      type = /^export type (\w+)/.exec(line)?.[1] ?? type;
      const field = /^\t(\w+)\??:/.exec(line)?.[1];
      if (field && /^(key|secret|api_key|apikey|token|password)$/i.test(field) && !type.endsWith("Params")) {
        offenders.push(`${type}.${field}`);
      }
    }
    expect(offenders).toEqual([]);
  });
});
