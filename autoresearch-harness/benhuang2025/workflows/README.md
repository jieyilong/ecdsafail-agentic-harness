# workflows/ — the automation layer (standard, deterministic)

Standard **Workflow** orchestration scripts (the Claude Code `Workflow` primitive:
deterministic `phase`/`parallel`/`pipeline`, schema-validated agent output, resumable).
They turn the manual steps of `AGENT_RUNBOOK.md` into reproducible, parallel, hands-off
runs.

This is **deliberately NOT** the "paste a kickoff prompt + 15-min heartbeat" pattern
(that loop lives in an LLM and drifts). Here the control flow is **code**; the LLM is
invoked only at the leaf agents that do the actual build/eval work.

## Execution model: local brain, machine3 muscle

The Workflow and every agent it spawns run **locally** (machine3 cannot reach Claude). Each
agent does its heavy work **on machine3 over SSH**. Orchestration is local; all
builds/evals execute on machine3.

## optimize_pipeline.js — the end-to-end pipeline (automates RUNBOOK Phase 0–3)

```
// candidates are passed via args; with NONE, the run is profile-only (no hardcoded default).
Workflow({ scriptPath: ".../workflows/optimize_pipeline.js",
           args: { candidates: [ { label: "seg-140", env: { SQUARE_ROW_MAX_SEG: "140" } } ] } })
```

Pick candidates from the **current** live knobs — they change every frontier, so don't trust
a hardcoded list. Find them with:
`grep set_default_env src/point_add/mod.rs` (baked route knobs) and
`grep -rhoE 'env::var\("[A-Z_]+"\)' src/point_add/trailmix_ludicrous/` (what the build reads)
— e.g. `SQUARE_ROW_MAX_SEG`, `LUD_EXTRA_FOLD_VENTS`/`MIN_G`, `KAL_FOLD_CARRY_TRUNC_W`, `TLM_*`.

Four phases, chained:

1. **Sync** — git fetch; detect if origin/main moved past the current base. Auto-sync if the
   editable tree is clean, else flag `needs-manual-sync`. (Note: the auto `git checkout` is
   blocked by the auto-mode safety classifier, so in practice Sync **detects + flags** and a
   human applies the checkout.)
2. **Profile** — one agent on machine3: `build_circuit` + `eval_circuit` → baseline
   `score = qubits × avgT` and 0/0/0. Does NOT use `TRACE_PEAK` (binder attribution is stale
   on the trailmix path); `eval` gives the realized peak.
3. **Screen** (parallel) — each candidate runs in its **own isolated machine3 git worktree**
   (`git worktree add --detach`), so the per-candidate `ops.bin` never collides. Each agent:
   worktree → `<env> build_circuit` → `eval_circuit` → parse qubits/avgT/classical → remove
   worktree. Schema-validated return.
4. **Report** — `score = qubits × avgT` vs baseline, ranked **huntability-first**
   (score-negative AND low classical-mismatch λ-proxy first), plus a recommendation.

**Out of scope by design:** the **hunt** (Phase 6, the toolkit GPU nonce hunt) is a
multi-hour cross-machine job — launched + polled separately, not inside a Workflow; and
**submit** (Phase 7) is outward-facing and stays human-gated. The pipeline automates the
repetitive middle (sync→profile→screen→rank); the long/irreversible ends stay manual.

**Cost (measured):** Sync + Profile + a 1-candidate screen ran end-to-end in **~3 min**. Each
candidate is a real build+eval in a fresh worktree that compiles into its own `target/` (no
shared cargo cache) and writes its own ~570 MB `ops.bin` — so N parallel candidates cost
roughly N full recompiles + N×570 MB disk. Fine for a few candidates; cap the batch for many.

**Status:** validated end-to-end on real runs (local agents → ssh machine3 → isolated worktrees →
build+eval → structured rank). Findings the pipeline surfaced and the fixes applied:
- `args` is delivered to the script as a JSON **string** → the script now parses it defensively
  (custom `candidates` previously fell back to defaults silently). Verified fixed.
- Profile must NOT chase `TRACE_PEAK` (stale on trailmix) — doing so once stalled a run ~30 min;
  the prompt now does one build + one eval, no source spelunking. Re-run completes in ~3 min.
- `CONSTPROP_MAX_ITERS` is **tapped** — constprop converges on its own in a few iterations
  (well under the baked default), so raising the cap is a no-op. Do NOT use it as a lever.
- `TRACE_PEAK` binder instrumentation is stale (only on the dead legacy path). Profile-first
  caught this broken tool; `eval` still gives the realized peak.
