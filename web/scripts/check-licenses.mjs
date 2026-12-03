// npm license audit (RNF-OSS-08, SRS §13).
// Production deps ship in the signed bundle: they must match the allow list.
// Dev deps never ship: they only must not use a blocked license.
import { execFileSync } from "node:child_process";
import { passes } from "./spdx.mjs";

const ALLOWED = new Set([
  "Apache-2.0", "MIT", "MIT-0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "0BSD",
  "Zlib", "Unicode-3.0", "MPL-2.0", "OFL-1.1", "CC0-1.0", "BlueOak-1.0.0",
]);
const BLOCKED = /polyform|busl|business source|sspl|commons clause|unknown|unlicensed|^none$/i;

function list(prod) {
  const args = ["licenses", "list", "--json", ...(prod ? ["--prod"] : [])];
  return JSON.parse(execFileSync("pnpm", args, { encoding: "utf8" }) || "{}");
}

const failures = [];
for (const [prod, ok] of [
  [true, (l) => ALLOWED.has(l)],
  [false, (l) => !BLOCKED.test(l)],
]) {
  for (const [license, pkgs] of Object.entries(list(prod))) {
    if (!passes(license, ok)) {
      for (const p of pkgs) failures.push(`${prod ? "prod" : "dev"}: ${p.name}@${p.versions.join(",")} (${license})`);
    }
  }
}

if (failures.length) {
  console.error("Licenses not allowed:\n" + failures.join("\n"));
  process.exit(1);
}
console.log("npm licenses ok");
