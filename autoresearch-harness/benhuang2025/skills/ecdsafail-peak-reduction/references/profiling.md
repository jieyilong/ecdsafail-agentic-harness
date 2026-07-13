# Profiling tools for peak-qubit reduction (measurement-driven)

This skill is **measurement-backed**: profile BEFORE picking a lever. Tools run on **machine3**
(`cd ~/temp/ecdsafail-challenge`, `export PATH=$HOME/.cargo/bin:$PATH`).

## 1. Score
```
cargo run --release --quiet --bin build_circuit   # regenerates ops.bin, honors env/route
cargo run --release --quiet --bin eval_circuit     # IGNORES env — build FIRST
```
Read `qubits`, `avg executed Toffoli`, 0/0/0. `score = avg_executed_Toffoli × qubits`;
peak −1q ≈ −avg_Toffoli (~0.08% of score) — a large win.

## 2. Peak binder — WHERE the high-water is
```
TRACE_PEAK=1 cargo run --release --quiet --bin build_circuit 2>&1 | grep -i 'peak\|binder\|active='
```
- `peak_phase` names the binding phase; `active=<N>` is the current peak qubit count.
- `peak_log` records every phase within ~10 of peak; `TRACE_EACH_PEAK=1` logs each new peak.

**⚠️ STALE ON THE CURRENT FRONTIER (verified 2026-06):** TRACE_PEAK instrumentation lives
only on the legacy `build_point_add_circuit` path. The active circuit is built by
`trailmix_ludicrous::build_trailmix_ludicrous_ops()`, which tracks `active_qubits` but emits
NO peak/binder trace and honors no peak env var → the command above prints nothing.
`eval_circuit` still gives the realized peak (`qubits`). To get a live binder name you must
first add a peak-trace dump to the trailmix builder. Until then, binder attribution comes from
source annotations (the GCD/apply region is named the global high-water in ec_add.rs/gcd.rs).

**KEY READ:** on a mature base the peak is a **MULTI-binder floor** — several phases tied at
N (e.g. apply ripple, double_y/halve_y, square fold). A single-phase cut then drops NOTHING;
you must **co-descend ALL co-binders** (or remove/share a persistent qubit). The measurement
tells you whether it's ONE binder (tighten it) or a CLUSTER (co-descend all). This is the #1
reason a "peak fix" lands 0 qubits — verify binder cardinality FIRST.

## 3. Provable liveness, not "looks idle"
Only free an ancilla you can PROVE is dead across the window (def-use: last read before the
window, next def after — e.g. a high-bit control whose fold index ≤ tail start). Then:
free → wide region reuses the slot (peak −1) → reacquire + re-derive (CX-only /
self-uncomputing, ~0 net Toffoli), byte-identical arithmetic, env-gated default OFF.
**Verify:** `eval_circuit` qubits = N−1, 0/0/0, and `TRACE_PEAK` floor moved to N−1.
Provable ⇒ value-exact ⇒ cheapest re-hunt (op bytes unchanged on tested inputs ⇒ baked
nonce may even survive). If you can't prove it dead, freeing it is data corruption / new
hard inputs — don't.

## 4. Live trailmix-era peak knobs (for STEP 2 after profiling) — VERIFY against source
> ⚠️ Knob names/values change every frontier. Get the current set with
> `grep set_default_env src/point_add/mod.rs` +
> `grep -rhoE 'env::var\("[A-Z_]+"\)' src/point_add/trailmix_ludicrous/`.
> (Older `TLM_PARK_*` / `TLM_GCD_K_ADJUST` knobs from earlier frontiers no longer exist.)

Current (fed64cf) live peak-axis knobs (values as baked — re-grep to confirm):
- `SQUARE_ROW_MAX_SEG` (141) — square segmentation width; lower = lower peak.
- `LUD_EXTRA_FOLD_VENTS` (1) / `LUD_EXTRA_FOLD_MIN_G` (24) — fold-vent dial, peak↔Toffoli trade.
- `TLM_COUT_LAYOUT_MARGIN` / `TLM_GCD_ADAPTIVE_LAYOUT_MARGIN` / `TLM_GCD_RESELECT_LAYOUT` — layout margins.
All island-exact (each toggle re-rolls the FS island ⇒ fresh `DIALOG_TAIL_NONCE`). The
`DIALOG_GCD_*` knobs are vestigial (dialog path dead). See SKILL.md body for the method.
