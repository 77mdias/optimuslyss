// Evaluates a simple SPDX expression: "A OR B" passes if any term passes, "A AND B" if all do.
export function passes(expr, ok) {
  const clean = expr.replace(/[()]/g, "").trim();
  if (/ OR /i.test(clean)) return clean.split(/ OR /i).some((t) => passes(t, ok));
  if (/ AND /i.test(clean)) return clean.split(/ AND /i).every((t) => passes(t, ok));
  return ok(clean);
}
