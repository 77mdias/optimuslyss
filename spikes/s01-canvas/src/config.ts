const q = new URLSearchParams(location.search);

// ladder = how many ADR-02 fallback steps are on (cumulative): 0 none, 1 LOD, 2 +visible-only, 3 +canvas edges.
export const config = {
  ladder: Number(q.get("ladder") ?? 0),
  scenarioMs: Number(q.get("seconds") ?? 10) * 1000,
  label: q.get("label") ?? "",
};
