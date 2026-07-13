# ecdsafail — Candidate Screen (how to read it + KEEP/DROP judgment)

The mechanical screen — build per candidate, eval, parse `avg_tof`/`qubits`/mismatches —
is now **automated** by [`workflows/optimize_pipeline.js`](./workflows/optimize_pipeline.js)
(Screen phase: one isolated machine3 worktree per candidate, parallel, schema-validated). This
doc is no longer the runbook for *doing* a screen; it's how to **interpret** the pipeline's
output and decide KEEP/DROP. (For the mechanics, see `workflows/README.md`.)

## What the pipeline gives you per candidate

```
{ label, qubits, avg_t, score = qubits×avg_t, delta_vs_baseline, classical_mismatches, clean }
```

- `delta_vs_baseline` — `score − frontier_score`; **negative = better**.
- `classical_mismatches` — mismatches against the stale baked nonce. A **λ proxy**, used
  ONLY as a DROP gate (see caveat). `clean` = candidate's own 0/0/0 on its island.

## KEEP / DROP (this is a SCORE + sanity gate, not a feasibility verdict)

| condition | action |
|---|---|
| `delta_vs_baseline ≥ 0` | **DROP** — no score improvement |
| `delta < 0` and `classical_mismatches ≤ 35` | **KEEP** — feasibility decided later (Phase 5.5) |
| `classical_mismatches > 35` | **DROP** — too many hard inputs, almost certainly unhuntable |

## ⚠️ The one caveat that matters

`classical_mismatches` is a **DROP gate only — it does NOT predict hunt time.** It's a
single-island mean; hunting depends on the distribution *tail*. So **score-negative + ≤35
≠ huntable.** Whether a KEEP candidate is actually worth hunting is decided in
**Phase 5.5** (Step-0 measured `λ_cand ≈ baseline`, near-miss `max failbatch/141`,
per-channel-zero cls/pha/anc, failure-shot overlap test) — see
[AGENT_RUNBOOK.md](./AGENT_RUNBOOK.md) Phase 5.5 and
[nonce_time_estimation.md](./nonce_time_estimation.md).

A value-exact candidate (no new hard inputs) keeps `λ_cand = baseline` → fastest to hunt;
an island-exact truncation raises it → may be over-cliff. Prefer value-exact.
