# Profiling tools for Toffoli reduction (measurement-driven)

This skill is **measurement-backed**: profile BEFORE picking a lever. All tools run on
**machine3** (`cd ~/temp/ecdsafail-challenge`, `export PATH=$HOME/.cargo/bin:$PATH`;
do not pin cores with numactl — on a dedicated box use all 124 cores; validate is the bottleneck, run `-P112` unpinned).

## 1. Score (the scored term)
```
cargo run --release --quiet --bin build_circuit
cargo run --release --quiet --bin eval_circuit
```
Read `avg executed Toffoli` (the SCORED term), `qubits`, and classical/phase/ancilla = 0/0/0.
**GOTCHA:** `eval_circuit` reads a pre-built `ops.bin` and IGNORES env/source — ALWAYS run
`build_circuit` first, or you measure a stale circuit (this is what produced a bogus q1168
reading once). `score = avg_executed_Toffoli × qubits`.

## 2. Toffoli hotspot — WHERE the CCX are (region attribution)
Tool: `ecdsafail-agent/gpu-nonce/src/bin/missed_fold_v2.rs` — a build-once + parallel
bit-sliced op-loop over diverse inputs. Its "by region" output attributes CCX to
`presub / GCD-inverse / add3x / square / GCD-forward / final`.
```
cd ecdsafail-agent/gpu-nonce
SAMPLE=27072 cargo run --release --quiet --bin missed_fold_v2
```
Spend Toffoli-reduction effort on the measured-hot region, not a guessed one.

**This bin is also the reusable op-loop HARNESS** — copy it for any per-op / per-region
measurement. Two rules baked in from hard experience:
- **build() ONCE**, never per-nonce: rebuilding per nonce re-runs the constprop fixpoint
  each call for no reason (the circuit is identical across nonces — only the tail differs).
- **parallel op-loop** via `std::thread::scope` over ~64 cores: the dominant cost was the
  SINGLE-THREADED op-loop (9024 shots × many nonces), NOT build_circuit (which is only a
  a few minutes — constprop converges on its own in just a few iterations).

## 3. Certification — provable, NOT sampling (the hard rule)
A value-exact lever must hold on **all** inputs. Empirical constancy over a shot sample
NEVER certifies it: a control firing 1/1e6 passes a 1e6-shot sample, yet folding it adds
hard inputs → λ jumps → over-cliff → winner nonce unhuntable → 0 score.
- **DEAD approach:** the sampling-based "missed_fold" analyzer (constancy mode of
  `missed_fold_v2.rs` / `ccx_constprop.rs`). Measured collapse curve on d2643bc
  (9k→27k→81k→180k shots: 52,644 → 44,517 → 38,369 → 34,275) **never plateaus** ⇒ the
  residual is rare-firing data-dependent controls, uncertifiable by sampling.
- **LIVE approach:** STATIC proof (def-use liveness, algebraic identity), constprop run to
  fixpoint (it only folds PROVABLE controls — basic folds already exhausted on d2643bc,
  ~3 affine/iter), `single_ccx_fanout` (commuting identity, provable), or constprop's own
  `CONSTPROP_VERIFY=<n>` self-check (runs the unmodified stream through the real Simulator).

## 4. Huntability gate (Step-0, before ANY hunt)
Screening score-negative is NOT enough. MEASURE λ_cand: a value-exact change keeps
λ_cand = baseline (fastest hunt); an island-exact truncation raises it (may be over-cliff
→ unhuntable). See `../../AGENT_RUNBOOK.md` Phase 5.5. Rule of thumb on the proxy
`classical mismatches`: ~0–20 easy, 20–40 medium, >50 likely infeasible.
