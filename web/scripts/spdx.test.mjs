import { expect, test } from "vitest";
import { passes } from "./spdx.mjs";

const ok = (l) => l === "MIT" || l === "Apache-2.0";

test("simple, OR and AND expressions", () => {
  expect(passes("MIT", ok)).toBe(true);
  expect(passes("BUSL-1.1", ok)).toBe(false);
  expect(passes("(MIT OR BUSL-1.1)", ok)).toBe(true);
  expect(passes("MIT AND BUSL-1.1", ok)).toBe(false);
  expect(passes("MIT AND Apache-2.0", ok)).toBe(true);
});
