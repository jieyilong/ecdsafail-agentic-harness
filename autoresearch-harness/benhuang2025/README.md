# ecdsafail-agent — benhuang2025

## Attribution

Attribution for the paper: **benhuang2025** (leaderboard handle).

Agent workflow and tooling for optimizing the [ecdsa.fail](https://ecdsa.fail) challenge: a
reversible quantum circuit that adds a quantum elliptic-curve point to a classical one on
secp256k1. The objective is to minimize `score = peak_qubits × average_executed_Toffoli`
(lower is better). The circuit is validated on 9,024 SHAKE256-derived shots and must be
perfectly reversible (`0 classical / 0 phase / 0 ancilla`). A free 96-gate identity tail
(`DIALOG_TAIL_NONCE`) reseeds those shots, so any op-stream change requires re-hunting a
clean "island" nonce.

The workflow is measurement-driven rather than brainstorm-driven:

- Profile before picking a lever. Every task starts by running measurement tools (peak binder
  via `TRACE_PEAK`, Toffoli attribution via the op-loop harness) and acts on what they show.
- A value-exact change must hold on all inputs, so it is certified by static reasoning
  (def-use liveness, algebraic identity), not by sampling shots.
- Candidates are ranked by huntability first: nonce-search feasibility (`λ_cand`) is the
  bottleneck, not idea size. Value-exact changes keep `λ_cand = baseline`; truncation-style
  changes must pass a measured λ-gate before any hunt.

One optimization iteration follows `AGENT_RUNBOOK.md`: sync to the frontier → profile →
screen candidates → λ-gate → hunt a clean nonce → bake → submit.

## GPU filter options

The nonce hunt prefilters candidates on the GPU, and there are two interchangeable stage-1
filters:

- **Self-rolled** — the CUDA prefilter in `gpu-nonce/` (this repo). Fast and self-contained,
  but hardcodes the circuit schedule and must be re-aligned by hand when the frontier changes.
- **Toolkit** — [`ecdsafail_gpu_toolkit`](https://github.com/jieyilong/ecdsafail_gpu_toolkit)
  (external). Its `island.sh dump` reads the schedule from the live circuit, so it re-aligns
  automatically; it is the current default the runbook drives (Phase 5/6).

## External dependencies

Two external repositories, both by Jieyi Long, are referenced by the docs:

- [`ecdsafail_gpu_toolkit`](https://github.com/jieyilong/ecdsafail_gpu_toolkit) — the toolkit
  GPU filter above (`island.sh dump / search / validate`).
- [`ecdsafail_skills`](https://github.com/jieyilong/ecdsafail_skills) — a companion
  methodology skill collection (island hunting, circuit optimization, validation). The
  hunt-feasibility gates in `nonce_time_estimation.md` were merged from its
  `ecdsafail-island-hunting` skill.

## Layout

### `skills/`

The optimization techniques, written as standard
[Agent Skills](https://docs.claude.com) (`SKILL.md` with `name`/`description` frontmatter,
auto-routed by description match). Each opens with a mandatory "profile first" step.

- `ecdsafail-peak-reduction/` — levers for cutting peak qubits: free-and-recompute of idle
  ancillas, segmentation, borrowed carries, guard-bit analysis. Includes
  `references/profiling.md` (how to find the peak binder) and `evals/`.
- `ecdsafail-toffoli-reduction/` — levers for cutting average executed Toffoli while keeping
  peak flat: measured-uncompute (Hmr), exact adders, truncated comparators, constant
  propagation. Also with `references/` and `evals/`.
- `ecdsafail-clean-nonce/` — the gating workflow after any op-stream change: why the baked
  nonce goes stale, the truncation↔hard-input (λ) cliff, filter re-alignment, and how to
  re-hunt and validate a fresh clean nonce.
- `ecdsafail-nonce-time/` — how to estimate hunt wall-clock (exponential waiting times,
  enrichment self-checks, report p50/p90/p99 instead of the mean). Same content as
  `nonce_time_estimation.md`, in skill form.

For general, transferable qubit/Toffoli reduction techniques, see the primer in Jieyi Long's
[`ecdsafail_skills`](https://github.com/jieyilong/ecdsafail_skills) (compiled from techniques
contributed by the ecdsa.fail challenge participants).

### `workflows/`

Automation of RUNBOOK Phases 0–3 using the Claude Code `Workflow` primitive.
`optimize_pipeline.js` chains sync → profile → parallel candidate screening (one isolated git
worktree per candidate so `ops.bin` artifacts don't collide) → a ranked report. Control flow
is code; the LLM only runs the leaf build/eval agents, whose outputs are schema-validated.
The hunt and the submit are intentionally not automated. See `workflows/README.md`.

### `gpu-nonce/`

Two things: a **self-rolled two-stage GPU clean-nonce hunt** and a set of **CPU analyzers**.

The GPU hunt is a hand-written CUDA prefilter (`gcd.cu`) that mirrors the circuit's own
classical escape filter, validated bit-exact against the CPU reference — an alternative to the
external toolkit filter (see "GPU filter options" below). Its kernels depend on a generic
secp256k1 field backend that this crate deliberately does not ship (`field_backend.cuh` is a
documented stub); the GPU binaries won't build until you supply one, but the code is here as a
self-contained implementation.

The CPU analyzers replay or statically analyze the emitted op-stream and need no GPU:
`toffoli_profile` attributes the Toffoli budget to circuit regions; `idle_ancilla` does static
liveness for peak-reduction candidates; `validate_trailmix` / `validate_escape` diagnose the
classical prefilter's miss rate; `dead_ccx_rescreen` re-screens dead-gate candidates at high
shot counts. Builds inside a checkout of the challenge repo (depends on `quantum_ecc` via
`path = "../.."`). See `gpu-nonce/README.md`.

### `fast-screen/`

The stage-2 nonce validator used in the hunt loop. For each GPU-prefiltered candidate nonce
it rebuilds the test island and runs the 9,024 shots with early exit (`NS_EARLY_EXIT`),
printing a `classical/phase/ancilla` RESULT line. It is run in parallel (`xargs -P112`); a
winner is any nonce that hits `0/0/0`, then re-certified by the official `eval_circuit`.
Same build convention as `gpu-nonce/`.

### Top-level docs

- `AGENT_RUNBOOK.md` — the end-to-end optimization loop; the entry point for a new session.
- `LESSONS.md` — the reusable lessons (methodology, filter feasibility, experiment hygiene,
  generalizable dead-ends) collected in one place.
- `candidate_screen.md` — how to read the screening output and make KEEP/DROP calls.
- `nonce_time_estimation.md` — the math and self-checks for predicting hunt duration, and the
  common mistakes (unaligned filters, mean-only estimates, flag-vs-count traps).
- `winner_bake.md` — the checklist after a winner nonce is found: bake, re-run the official
  eval, verify the frontier didn't move, commit, submit. Every step is a hard stop gate.

## Using the skills

Symlink each skill dir into the agent's skill dir (symlink, not copy, so they track this
repo):

```bash
SKILLS="$(pwd)/skills"
for d in "$SKILLS"/*/; do
  ln -sfn "${d%/}" ~/.claude/skills/"$(basename "$d")"
  ln -sfn "${d%/}" ~/.codex/skills/"$(basename "$d")" 2>/dev/null || true
done
```

Then describe the task — "cut the T-count of this phase" routes to
`ecdsafail-toffoli-reduction`; "drop the peak qubit by 1" routes to
`ecdsafail-peak-reduction`.

Some internal references (e.g. `HANDOFF_trailmix_hunt.md`) point to frontier-specific
strategy notes that are kept private and are not part of this repository.

## Redactions

Intentionally omitted from this contribution:

- **Infrastructure identifiers** — real hostnames are replaced by `machine3`/`machine4`/`machine5`,
  LAN IPs by `<machineN-LAN-IP>` placeholders, and absolute home paths by `~/temp/...`.
- **The GPU field-arithmetic backend** — the self-rolled GPU filter's kernels call a generic
  secp256k1 field interface, but no implementation is shipped: `gpu-nonce/src/field_backend.cuh`
  is a documented stub. The original code reused a GPL-3.0 backend (VanitySearch's `GPUMath.h`),
  which is deliberately not distributed here; supply any secp256k1 field backend to build.
- **Frontier-specific competitive state** — the private working notes (current-frontier commit
  hashes, which optimization bundle to ship next, baked winner nonces, per-config λ measurements,
  competitor names) are not included. Only the durable, reusable techniques and lessons are here
  (see `LESSONS.md`).
- **No secrets** — no API keys, SSH keys, passwords, or credentials appear in this folder.
