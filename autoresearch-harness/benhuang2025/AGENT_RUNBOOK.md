# ecdsafail — Agent Optimization Runbook

The complete flow for one optimization iteration. Every new session starts from Step 0; if you are already synced and have candidates, start from Step 2.

## ⭐ Core philosophy (drives the entire ideation direction)

**Only look for optimizations that are sub-cliff AND fast to nonce-search. It doesn't matter how small the gain is — as long as it beats the current frontier, submit it.**

Why this direction:
- **The bottleneck is verify throughput, not idea size.** hunt time = (winner nonce × candidate rate) ÷ verify throughput. A big −10M optimization that is over-cliff (λ_cand far above baseline) has a winner nonce so large it takes days to years to hunt → effectively 0 points. A small −200k optimization that is sub-cliff (λ_cand ≈ baseline) yields a small nonce in tens of minutes → genuinely submittable.
- **"Small but huntable" always beats "big but unhuntable."** The small nonces on the frontier weren't found by luck — that's survivorship bias: maintainers only submit sub-cliff ones; over-cliff ones are abandoned on the spot and never committed.
- **Only two classes of candidate are worth doing:**
  1. **value-exact** (Levers B/C/F/G/H: measured-uncompute, exact-adder, measured-fast non-peak adder, NAF, phase-conditioned replay) — zero new hard inputs → λ_cand = baseline → fastest to hunt. The gain is usually small but stable.
  2. **gentle truncation-class candidates** (carry-truncation / compare-bits width, e.g. `KAL_FOLD_CARRY_TRUNC_W` / `SQUARE_ROW_WINDOW_CLEAN_COMPARE_BITS`; **the knob names are whatever Phase 2's grep says**) — huntable if the measured λ_cand ≈ baseline.
- **Explicitly avoid:** any truncation that pushes λ_cand noticeably above baseline (cutting a whole GCD iteration in one shot, cutting square cleanup too hard, cutting WIDTH_MARGIN too much). Their phase-axis filter does not enrich → SQWIN-class slow hunt, or over-cliff and infeasible. **Screening out score-negative is not enough; you must Step-0 measure λ_cand and confirm sub-cliff before you can hunt.**

**Basic info**
- Control node `machine3`; after SSH, `cd ~/temp/ecdsafail-challenge && export PATH=$HOME/.cargo/bin:$PATH`
- Edit permissions: you may only touch `src/point_add/`; you may NOT touch main.rs / circuit.rs / sim.rs / weierstrass / bin/* / Cargo* / rust-toolchain
- **Never `git push`**
- **Own agent tooling** (this repo, `ecdsafail-agent/`, untracked in the challenge repo):
  - `skills/` — the optimization skills: [`ecdsafail-peak-reduction`](./skills/ecdsafail-peak-reduction/SKILL.md), [`ecdsafail-toffoli-reduction`](./skills/ecdsafail-toffoli-reduction/SKILL.md), [`ecdsafail-clean-nonce`](./skills/ecdsafail-clean-nonce/SKILL.md), [`ecdsafail-nonce-time`](./skills/ecdsafail-nonce-time/SKILL.md).
  - `gpu-nonce/` — the self-rolled GPU nonce filter (`gpu-nonce` + `verify_dual`) and the CPU op-stream analyzers; `fast-screen/` — the stage-2 validator; `workflows/` — the Phase 0–3 automation.
- **hunt stage-1 = either GPU filter** (interchangeable, see Phase 6 / Appendix A): the self-rolled `gpu-nonce/` filter, or the external toolkit [`ecdsafail_gpu_toolkit`](https://github.com/jieyilong/ecdsafail_gpu_toolkit)`/island.sh` ludicrous scan. Both feed the same `-P112` validate loop (see Phase 6). The toolkit is the default because its `dump` auto-aligns.
- toolkit paths: machine3 `~/temp/ecdsafail_gpu_toolkit`, local `~/temp/ecdsafail_gpu_toolkit`. External methodology skills also live in [`ecdsafail_skills`](https://github.com/jieyilong/ecdsafail_skills): `ecdsafail-island-hunting` (repair gate + per-channel 0-reachability; **before declaring a config "unhuntable," re-measure landability with the toolkit `ludicrous` first — don't trust an old verdict**), `-circuit-optimization` / `-peak-qubit-reduction` / `-toffoli-reduction`.
- **LAN fleet (3 reliable machines, all hunting uses them):**
  - `machine3` local, GPU 0,1, 124 cores (2×62 NUMA)
  - `machine4` = LAN machine, shared GPU (use `GPULIST` to pick an idle card), 124 cores (2×62 NUMA)
  - `machine5` = LAN machine, 8× RTX5090, 124 cores
  - machine3 SSHes over the LAN to machine4/machine5. **Do not use vast.ai/container machines** (xargs -P runs serially, consumer-grade GPU scan is extremely slow — been burned before).

---

## Phase 0 — Sync to the latest frontier

```bash
git fetch origin
git log origin/main --oneline -5          # look at the latest few commits
git diff HEAD origin/main -- src/point_add/mod.rs | grep set_default_env  # check for any new knob
```

If the frontier has updates, sync (`ecdsafail-agent/` is untracked; pull/checkout won't touch it, safe):
```bash
git checkout -- src/point_add/mod.rs   # first discard last round's candidate changes
git pull origin main                   # or git fetch + git reset --hard origin/main
```
> ⚠️ Once the frontier advances (especially structural changes that rewrite fold/apply/compressed), last round's candidates on the old base are **void**. Filter alignment is handled automatically by the toolkit `dump` (confirmed by the Phase 5 CLEAN-check), but the enrichment self-check still has to be redone. **After syncing you must re-run Phase 1→2→5 once**; you cannot take old candidates straight to hunt.

Confirm the baseline eval passes (0/0/0):
```bash
cargo run --release --quiet --bin eval_circuit 2>&1 | tail -15
```

If FAIL: the frontier's nonce may be stale because of a local modification — first `git checkout -- src/point_add/mod.rs` to restore, then rerun.

Record the current frontier score: `score = avg_toffoli × qubits`; this is the target to beat next.

---

## Phase 1 — Understand the current peak binder

```bash
TRACE_PEAK=1 \
  cargo run --release --quiet --bin build_circuit 2>&1 \
  | grep -E 'peak_qubits=|near_peak' | head -20
```

Key questions:
- `peak_qubits=<N>` — the current peak
- How many phases have `active=<N>` (equal to the peak value)? (1 = can tighten directly; multiple co-binders = you must co-descend all of them to lower the peak)
- Bottleneck judgment: each 1q drop in peak ≈ −avg_toffoli score (~1,400,000); each 1T drop in Toffoli ≈ −peak score (~1,215). break-even ≈ 1,150 T/q

---

## Phase 2 — Find candidate optimizations from the skill library

**Priority (by huntability, not by gain size):**
1. **Look for value-exact first** ([ecdsafail-toffoli-reduction](./skills/ecdsafail-toffoli-reduction/SKILL.md) Levers B/C/F/G/H) — zero new hard inputs, λ_cand=baseline, fastest to hunt. Prioritize it even if it's only −100k.
2. **Then look for gentle truncation** (carry-truncation / compare-bits class) — one step is usually sub-cliff.
3. **Don't touch** hard-cut truncation (a whole iteration, margin cut too much) — the phase axis is un-enriched, most likely over-cliff.

> ⚠️ **Knob names and values change with every frontier — do not copy any hardcoded list.**
> - The old `DIALOG_GCD_*` knobs are **all dead** (the dialog path is dead; `build()` goes through `trailmix_ludicrous::build_trailmix_ludicrous_ops()`).
> - `CONSTPROP_MAX_ITERS` is a **no-op** (constprop naturally converges in a few rounds, well below the baked default).
> - **The only reliable way to get the current live knobs:**
>   ```
>   grep set_default_env src/point_add/mod.rs                              # the baked route knobs + current values
>   grep -rhoE 'env::var\("[A-Z_]+"\)' src/point_add/trailmix_ludicrous/   # the knobs build actually reads
>   ```
> - On a mature frontier, single-knob sub-cliff wins get rarer and rarer; a frontier advance reopens gaps → **the first thing to do after syncing is grep out the current knobs with the two lines above and re-screen.**

Some example live knobs on the current base (fed64cf) (values may already have changed, **trust the grep**):

**If peak has room** (see [ecdsafail-peak-reduction](./skills/ecdsafail-peak-reduction/SKILL.md)):
- `SQUARE_ROW_MAX_SEG` (baked 141) — square segment width; lower it to compress peak
- `LUD_EXTRA_FOLD_VENTS` / `LUD_EXTRA_FOLD_MIN_G` (baked 1 / 24) — fold-vent, the peak↔Toffoli trade-off dial
- Lever A: find a new idle ancilla to free+recompute; Lever G: comparator/cadd/csub borrowed-carry

**If Toffoli has room** (see [ecdsafail-toffoli-reduction](./skills/ecdsafail-toffoli-reduction/SKILL.md)):
- `KAL_FOLD_CARRY_TRUNC_W` (18) / `KAL_DOUBLE_CARRY_TRUNC_W` (19) — carry truncation
- `SQUARE_ROW_WINDOW_CLEAN_COMPARE_BITS` (18/21) — cleanup comparator width
- Levers B/F/H: measured-uncompute / measured-fast adder / phase-conditioned replay
- ⚠️ Don't try `CONSTPROP_MAX_ITERS` (no-op, already tapped)

**For each candidate** generate a hypothesis:
```
Candidate N: change <ENV_VAR> <old>→<new>
Expected: Toffoli ±X (estimated from the frontier commit diff), peak ±Y
Type: value-exact (adds no hard inputs) | island-exact (adds λ, needs re-hunt)
```

---

## Phase 3 — Quickly screen candidates (FAIL rows have value too)

The Phase 2 candidates are **batch-screened, now run automatically by the Workflow** (no more manually spawning a subagent):

```
Workflow({ scriptPath: ".../workflows/optimize_pipeline.js",
           args: { candidates: [ {label:"...", env:{VAR:"val"}}, ... ] } })
```

It screens in parallel (each candidate in its own git worktree, its own ops.bin) → build+eval → structured results →
sorted by score + huntability. See [workflows/README.md](./workflows/README.md) for the mechanism.

For interpreting results (KEEP/DROP) see **[candidate_screen.md](./candidate_screen.md)**:
- Only keep candidates with `Δscore < 0` and `classical_mismatches ≤ 35` for Phase 4
- DROP the rest. ⚠️ mismatch is only a DROP gate and **does not predict hunt time** — feasibility is decided in Phase 5.5

---

## Phase 4 — Pick the best candidate + bundle decision

1. **Single knob or bundle**: if multiple candidates each beat the frontier and their `N_cls + N_phase` (measured for each candidate alone) are all ≤25, consider bundling (stack all the changes, hunt once). After bundling, the total displacement ≈ the sum of the individual candidates; as long as it's ≤35 it's still huntable (see the Phase 5.5 table).

2. **island-exact vs value-exact**: value-exact candidates (Levers B/C/F/H) add no λ, so they can be bundled with island-exact candidates at no extra cost.

3. **Final selection**: write all the chosen `set_default_env` changes into `src/point_add/mod.rs` (keep `DIALOG_TAIL_NONCE` at the old value for now; change it once the hunt yields a winner).

Confirm the changes:
```bash
git diff -- src/point_add/mod.rs | grep '^[+-].*set_default_env'
```

---

## Phase 5 — Rebuild fast-screen + align the stage-1 filter (toolkit)

> Phases 5–6 are the clean-nonce re-hunt — the gate on every op-stream change. The why and the
> feasibility model are in **[ecdsafail-clean-nonce](./skills/ecdsafail-clean-nonce/SKILL.md)**.

**Mandatory after every change to `src/point_add/`** (otherwise the stage-2 validator runs the old route):

```bash
REPO=~/temp/ecdsafail-challenge
TOOLKIT=~/temp/ecdsafail_gpu_toolkit
# 1) rebuild fast-screen (the stage-2 validator)
(cd $REPO/temp/fast-screen && cargo clean -p quantum_ecc && cargo build --release)
# 2) toolkit setup (first time / new machine)
cd $TOOLKIT
./island.sh init-local $REPO && ./island.sh install
(cd $REPO && ecdsafail run | tail -3)        # stale-binary self-check: should print the leaderboard score
```

**Alignment verification = CLEAN-check.** The toolkit's `dump` grabs the
jump=2 schedule straight from the current circuit → the filter auto-aligns; verify it isn't misaligned for this base:

```bash
# The current baked nonce = the constant Q1153_SECOND512_SUBMISSION_NONCE (mod.rs:1088), not the vestigial 2430844 on line 2153
NONCE=$(grep -oE 'SUBMISSION_NONCE="[0-9]+"' $REPO/src/point_add/mod.rs | grep -oE '[0-9]+')
./island.sh dump "" /tmp/base.bin && GPU_FILTER=ludicrous ./island.sh search /tmp/base.bin $NONCE 1
# Must print CLEAN nonce=$NONCE. Not CLEAN = dump/filter doesn't match this base → stop, don't hunt.
```

> The toolkit dump auto-aligns every time; no need to hand-copy the schedule.
> **The default filter = dialog-GCD (wrong for trailmix); when hunting trailmix_ludicrous always use `GPU_FILTER=ludicrous`.**
> The enrichment self-check ([nonce_time_estimation.md](./nonce_time_estimation.md) Step-0: ~40 GPU-clean candidates'
> `NS_EARLY_EXIT=0` mean_cls vs ~10 random nonces) still has to be done.

---

## Phase 6 — Deploy the hunt (toolkit ludicrous scan + `-P112` validate loop)

There are two interchangeable stage-1 GPU filters (see **Appendix A** for the trade-off):
- **self-rolled** — the hand-written CUDA prefilter in `ecdsafail-agent/gpu-nonce/` (`gpu-nonce` +
  `verify_dual`); faster raw scan, but hardcodes the schedule so it must be re-aligned by hand on a
  frontier move.
- **toolkit** — `GPU_FILTER=ludicrous ./island.sh search`; auto-aligns via `dump`, so it is the
  default for the steps below.

Either way: stage-1 enriches the **classical** axis; stage-2 = CPU validate. **stage-1 only enriches
classical, it doesn't touch phase** → phase=0 is still a brute-force search (neither filter has a phase
filter, deliberately: fast-reject CPU eval is the apply pre-scan). So feasibility is decided by
Phase 5.5's **near-miss `failbatch/141` gate**, not by the mean.

### 6a. dump the current config's schedule
```bash
./island.sh dump "<CFG>" /tmp/cfg.bin    # CFG = space-separated env assignments (env-knob / value-exact config)
# For a config changed in source (SCHED_J2 / GAP / LSBS / cswap…): first apply the edit in the repo (or clone), then
./island.sh dump "" /tmp/cfg.bin
```

### 6b. (island-exact / dd-ON config only) regenerate the dead `.idx`
truncation / cswap class is **island-exact**: the dd-ON dead-CCX `.idx` is pinned to the old op-stream, so any source change misaligns it
(dd-ON on a shifted stream will falsely report `classical=9024`). Regenerate it so dd-ON validate is value-neutral:
```bash
OUT=/tmp/cfg.idx SAMPLE=9024000 <dead_ccx_regen>   # dead-CCX regen tool (local to the hunt machine)
# Verify: run dd-ON on a few random nonces; cls should be normal (~11-18), not 9024
```
> value-exact config (Levers B/C/F/G/H) **skip this step** (no island shift, no idx regen needed).
> ⚠️ For index-shifting config the **landability self-check must be dd-OFF**: `DROP_DEAD_ROBUST_DISABLE=1
> DROP_DEAD_ROBUST_SECOND=0`. dd-ON on a shifted stream with a stale .idx will falsely report value-broken (a wasted round).

### 6c. stage-1 search loop (streams out candidates in chunks)
```bash
cd $TOOLKIT
setsid bash -c '
  start=<START>; step=5000000
  while [ ! -s /tmp/WINNER ]; do
    GPU_FILTER=ludicrous ./island.sh search /tmp/cfg.bin $start $step 1000000 2>/dev/null \
      | grep -oE "nonce=[0-9]+" | cut -d= -f2 >> /tmp/cands.txt
    start=$((start+step))
  done' </dev/null &
```

### 6d. stage-2 validate loop
**value-exact config** — use the toolkit validate directly (with build-cache + fast-reject):
```bash
EVAL_FAST_REJECT=1 VALIDATE_REUSE_OPS=1 ./island.sh validate "<CFG>" <nonce...>
```
**dd-ON / island-exact config** — a custom fast-screen `-P112` loop (with config env + DROP_DEAD_FILE):
```bash
export LC_ALL=C    # ⚠️ comm goes by lexicographic order; sort -un (numeric order) makes comm misjudge the dedup → must use LC_ALL=C + sort -u
FS=$REPO/temp/fast-screen/target/release/fast-screen
vone(){ local n="$1" r; r=$(cd $REPO && \
    <CFG env, e.g. TLM_APPLY_INV_CSWAP_SKIP_LAST=2> DROP_DEAD_FILE=/tmp/cfg.idx DROP_DEAD_ROBUST_SECOND=0 \
    NS_EARLY_EXIT=1 NS_SHOTS=9024 DIALOG_TAIL_NONCE="$n" "$FS" 2>/dev/null | grep RESULT)
  echo "$n | $r" >> /tmp/vlog.txt
  echo "$r" | grep -q "classical=0 phase=0 ancilla=0" && echo "$n" >> /tmp/WINNER; }
export -f vone; export REPO FS         # ⚠️ `export -f vone FS` would error treating FS as a function → write them separately
while [ ! -s /tmp/WINNER ]; do
  sort -u /tmp/cands.txt > /tmp/all.txt
  comm -23 /tmp/all.txt <(sort -u /tmp/seen.txt 2>/dev/null) > /tmp/new.txt
  cat /tmp/new.txt >> /tmp/seen.txt
  [ -s /tmp/new.txt ] && xargs -P112 -I{} bash -c 'vone "$@"' _ {} < /tmp/new.txt
  sleep 4
done
```
> **`-P112` does not bind numactl** (uses all 124 cores; validate is the bottleneck, ~1.8× faster than binding NUMA0, see machine constraints).
> per-candidate ≈ 4.1s build + 1.3ms/shot; `NS_EARLY_EXIT=1` exits on the first bad 64-shot batch (classical / phase /
> ancilla, whichever).

### 6e. fleet
Run one copy each on machine3 + machine4, with **disjoint START** (e.g. machine3 `765M`, machine4 `2B`; leave a big gap so the two machines don't collide).
**Don't re-search ranges already searched** (look at the min/max of `cands.txt` to continue from the last round).

### 6f. patrol / stop
- Candidate count being 0 for the first ~200s is normal (the first GPU scan batch is host-bound).
- **Stop**: first kill the search sub-loop by pid (its process name is `bash`, which doesn't match the script name, so `pkill -f` won't catch it) + the validate loop,
  **then** `pkill -9 -x gpu_island2; pkill -9 -x fast-screen` (`-x` = exact name, to avoid `pkill -f` self-matching and killing your own shell → SSH drops).
- winner = the nonce in `/tmp/WINNER`; only bake (Phase 7) after CPU `eval_circuit` re-confirms 0/0/0.

---

## Phase 7 — On WINNER: bake, eval, commit, submit

For the detailed flow, the HARD STOP gate at each step, the commit format, and the Mac-side submit, see:

**[winner_bake.md](./winner_bake.md)**

Flow summary (any step that fails must stop immediately, do not proceed):
1. §1 Confirm the `/tmp/WINNER` nonce is genuinely 0/0/0 in verify.log
2. §2 sed the baked nonce into `src/point_add/mod.rs`, confirm the replacement succeeded
3. §3 Official eval: classical=0 / phase-garbage=0 / ancilla-garbage=0 / OK / score < frontier — **all must hold before continuing**
4. §4 fetch origin, confirm the frontier wasn't beaten during the hunt
5. §5 local `git commit` (**never push**), report the commit hash and the final score
6. §6 The user manually runs `ecdsafail submit` on the Mac side

---

## Quick reference: score conversion

```
score = avg_executed_toffoli × peak_qubits

score saved by dropping peak 1q ≈ avg_toffoli
score saved by dropping Toffoli 1T ≈ peak_qubits
break-even ≈ avg_toffoli / peak_qubits (T/q)
→ dropping peak usually has higher ROI than dropping Toffoli, but peak keeps getting harder to drop
```
> Use the Phase 0 measured baseline for the actual numbers (they change with every frontier advance).

---

## Common failure modes

| Symptom | Cause | Fix |
|---|---|---|
| eval FAIL but fast-screen says 0/0/0 | the fast-screen binary is stale | `cargo clean -p quantum_ecc && cargo build --release` in agent/fast-screen |
| toolkit `search` doesn't print CLEAN (for the current baked nonce) | dump/filter doesn't match this base, or `GPU_FILTER=ludicrous` wasn't added (default dialog is wrong for trailmix) | re-`dump` + confirm `GPU_FILTER=ludicrous`; if still not CLEAN, stop, don't hunt |
| hunt has candidates but verify all FAIL | dump misaligned / didn't use ludicrous → the filter is screening candidates for a different circuit | re-`dump` + run the CLEAN-check with `GPU_FILTER=ludicrous` (Phase 5) to confirm alignment |
| process disappears after SSH disconnect | SIGHUP | launch with `setsid ... &` |
| eval FAIL 25 classical + 16 phase | stale nonce (code changed but nonce didn't) | re-hunt |
| git diff has unexpected changes | leftover working tree from a previous session | check `git diff HEAD`, restore with `git checkout -- <file>` |
| official eval passes but submit is rejected | the frontier was updated by someone else during the hunt | `git fetch` to check the new frontier, re-evaluate with the new score whether it still beats |
| candidates ≈ random, no enrichment (mean_cls ≈ random) | filter not aligned, or the default dialog filter wasn't swapped for ludicrous | toolkit `dump` + `GPU_FILTER=ludicrous` (auto-aligns); Step-0 self-check that mean_cls << random |
| hunt "stopped" but is still burning GPU | killed the script but the setsid search sub-loop (process name `bash`) + `gpu_island2` are still alive and respawning | kill the search sub-loop by pid (`pkill -f` won't catch it), **then** `pkill -9 -x gpu_island2; pkill -9 -x fast-screen` (`-x` = exact name, don't use `pkill -f` self-matching) |
| dd-ON validate falsely reports classical=9024 (every nonce bad) | index-shifting config (SCHED/GAP/LSBS/cswap) changed source but the dead `.idx` wasn't regenerated → the stale .idx misjudges on the shifted stream | regenerate the `.idx` (Phase 6b `dead_ccx_regen`); switch the landability self-check to **dd-OFF** |
| validate only uses ~62 cores / load stuck at ~104 | still using `numactl --cpunodebind=0` (binding a single NUMA node) | remove numactl, `-P112` unbound (see machine constraints, ~1.8×) |
| comm dedup not working (validate starving, candidates not consumed) | `sort -un` (numeric order) and `comm` (lexicographic order) disagree | `export LC_ALL=C` throughout + `sort -u` |

---

## Machine constraints quick reference (LAN fleet)

Deployment = run the two-stage hunt (Phase 6) on each machine, `GPULIST` picks the card. For manual single-machine operation:

| Machine | host | GPU | Cores | Notes |
|---|---|---|---|---|
| machine3 | local | 0,1 (8 cards total, 0/1 for the hunt) | 124 (2×62 NUMA) | control node |
| machine4 | `ubuntu@<machine4-LAN-IP>` | shared, pick an idle card with mem<2G | 124 (2×62 NUMA) | others use it too, don't kill their processes |
| machine5 | `ubuntu@<machine5-LAN-IP>` | 8× RTX5090 | 124 | dedicated, use freely |

> **🚫 Do not `numactl --cpunodebind=0 --membind=0` (deprecated 2026-06-24).** These machines are 2 NUMA nodes × 62 cores;
> binding to node0 crams validate onto 62 cores and idles node1's 62 cores — **stage-2 validate is the bottleneck**, so this halves throughput.
> On a dedicated hunt machine, run validate **`-P112` unbound** (saturating all 124 cores, measured ~1.8× throughput; 920G RAM fits
> 112×1.76G). `numactl` is a leftover from the shared-machine era of "leave node1 for others"; every `numactl --cpunodebind=0 --membind=0`
> in this repo is now vestigial, just remove it. If any Phase command below still has a leftover `numactl ...`, delete that prefix directly.

- machine3 SSHes over the LAN to machine4/machine5 (key auth). On the Mac side use `ssh machine3 '...'` to drive everything.
- **For manual cross-machine commands always "write a script file → scp → run with setsid," never inline a nested ssh heredoc** (quotes get eaten, PATH gets lost → silent failure, been burned countless times).
- A pure-CPU scratch verify machine needs no GPU/CUDA: just scp the `fast-screen` binary over to feed it candidates.

---

## Appendix A — the two stage-1 GPU filters

The nonce hunt needs a stage-1 that classically pre-screens ~99.9% of nonces without running the
full op-loop. Two implementations exist; they are interchangeable at the pipeline level.

### A.1 Self-rolled filter (`ecdsafail-agent/gpu-nonce/`)

A hand-written CUDA two-stage pipeline:

- **stage-1** (`gpu-nonce`, `hunt.cu` + `gcd.cu`): SHAKE256 → kG (Jacobian) → batch modular inverse
  → affine point-add → GCD factors → the classical **escape filter** — a bit-exact GPU mirror of the
  circuit's own `check_point_add_escape` (`src/point_add/trailmix_classical_filter.rs`), validated
  per-nonce hard-count-exact against the CPU reference. No op-loop; early-exits at the first hard shot.
  Config- and GPU-dependent, roughly 6k–24k nonce/s/card on the trailmix GCD (the earlier dialog-era
  filter measured ~23–47k), ≈40× a fused op-loop.
- **stage-2** (`verify_dual`, `hunt_phase.cu`): a fused GPU phase kernel run only on stage-1
  survivors, mirroring `eval_circuit`'s order to reject phase-dirty nonces before the CPU validate.
- The kernels call a generic secp256k1 field backend that the repo does not ship (`field_backend.cuh`
  is a documented stub) — supply one to build (see `gpu-nonce/README.md`).

**Trade-off:** fastest raw scan, and fully self-contained. But `gcd.cu` hardcodes the circuit's
GCD/apply/square schedule, so when the frontier changes that schedule the filter goes stale and must
be re-aligned by hand (copy the new `SCHED_J2`/`GAP_J2` tables + width constants, then re-validate
bit-exact against the CPU reference). A stale-but-passing filter yields random-looking candidates, so
always re-validate after a frontier move.

### A.2 Toolkit filter (`ecdsafail_gpu_toolkit`, external)

Same role, but its `island.sh dump` reads the schedule straight from the live circuit, so it
re-aligns automatically on every frontier move — which is why Phase 5/6 above use it by default. No
hand-maintenance, at the cost of the external dependency.

**When to use which:** default to the toolkit (zero re-alignment). Reach for the self-rolled filter
when you want a self-contained hunt with no external dependency, or the fastest possible raw scan on a
frontier whose schedule you've already aligned.
