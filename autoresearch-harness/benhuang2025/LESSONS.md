# Lessons

Hard-won, reusable lessons from optimizing the ecdsa.fail point-add circuit — the principles
that survive frontier changes, collected in one place. Each skill still carries the applied
detail at its point of use; this file is the consolidated read. Nothing here is tied to a
specific frontier commit, nonce, or competitor.

## Methodology

- **Measure before picking a lever.** Never guess where the Toffolis are or which phase binds
  the peak. Profile first (`TRACE_PEAK=1 build_circuit` for the peak binder; the op-loop region
  attribution for Toffoli), then act on what the measurement shows. Every skill opens with this
  as STEP 0.
- **Certify value-exactness statically, not by sampling.** A change that must hold on all inputs
  cannot be proven by empirical constancy over a shot sample: a control that fires 1 in 10^6
  passes a 10^6-shot sample yet still adds hard inputs and breaks the hunt. Require a static
  proof (def-use liveness, algebraic identity). The sampling "missed_fold" analyzer is a
  documented dead-end for exactly this reason — its constant-control count never plateaus.
- **Huntability ranks first, not idea size.** Hunt time = (winner nonce × candidate rate) ÷
  verify throughput. A big optimization that pushes λ far above baseline can be effectively
  unhuntable (winner nonce days-to-years away = zero points), while a small sub-cliff one lands
  in minutes. "Small but huntable" beats "big but unhuntable." The small nonces on the frontier
  are survivorship bias — maintainers only submit sub-cliff wins.
- **"I ran a measurement" is not "I have an estimate."** If zero classical-clean nonces have
  been observed yet, you have a lower bound, not a point estimate — it is not honest to conclude
  "feasible, a few hours." Keep accumulating until at least one `cls=0` appears, or report
  "possibly infeasible" from the bound.
- **Always report p50/p90/p99, never the mean alone.** Nonce-search waiting time is exponential
  and heavy-tailed; p99 ≈ 4.6× the mean. "Expected 4h" routinely means "1-in-100 chance of
  >18h."

## Filters and feasibility

- **λ / displacement is not P(winner).** A stale-nonce mismatch count or λ is only a rough proxy,
  and only meaningful when the GPU filter is actually enriching. The trustworthy `E[time]` comes
  from the empirical `P(cls=0)` measured on the *current* op-stream, not from a formula.
- **"Conservative" is not "selective."** Passing the filter-alignment check (GPU mean ≤ CPU mean)
  only proves the filter never drops a true winner. It does not prove the filter enriches — a
  filter can be safe but useless, letting almost every nonce through. Before a long hunt, confirm
  the candidate λ is clearly below the random λ; if they match, the filter is not enriching —
  realign it first.
- **The early-exit `classical` is a flag, not a count.** With `NS_EARLY_EXIT=1` (the default hunt
  mode) the value is 0/1 (clean / at-least-one-mismatch, exited early), not the true mismatch
  count. To measure the real λ, re-run with `NS_EARLY_EXIT=0`. Mistaking the flag for a count
  makes a stuck hunt look feasible.
- **Never reuse a historical λ constant.** A λ that held on one circuit is invalid after any
  structural change (which can throw the filter out of alignment). Re-measure on the current
  circuit every time.

## Experiment hygiene

- **Disable drop-dead for any index-shifting experiment.** The dead-gate `.idx` is keyed to exact
  op-stream indices; any gate-changing edit shifts them, so drop-dead removes the wrong gates and
  eval reports total garbage (`classical 9024`). This has manufactured phantom "fundamental
  walls" that burned days. Set `DROP_DEAD_ROBUST_DISABLE=1` while experimenting; re-enable and
  regenerate the `.idx` only when shipping.
- **A staged-funnel or dd-OFF winner proves feasibility, not shippability.** Screen candidates
  cheaply (e.g. 512 → 2048 → 9024 shots; most die at the cheap tier), but a winner found with
  drop-dead off still needs a dd-ON re-verify on the regenerated `.idx` before it can ship. The
  candidate nonces themselves are drop-dead-independent and reusable.
- **Rebuild tools after any source edit.** The screen/analyzer binaries link the circuit crate;
  a stale binary silently evaluates the old circuit. `cargo clean` + rebuild, then re-run the
  filter alignment check.

## Circuit-optimization facts (generalizable negatives)

- **A CCX folds cheaper only when its inputs are affine-related** (equal, complementary, or
  constant). All three are already exploited; there is no sound fourth linear relation, and
  degree-2 terms are genuinely unfoldable. Don't hunt for a richer algebraic fold.
- **A mature peak is a multi-binder floor.** When several phases sit at the peak value, cutting
  one drops nothing — you must co-descend every co-binder (or remove/share a persistent qubit)
  to move the global peak.
- **Free only provably-dead ancilla.** Prove a qubit is uncomputed / dead across the whole window
  by def-use liveness before freeing it — "it looks idle" is not enough, and only a provable free
  is value-exact (cheapest to re-hunt).
- **Truncation trades score for hard inputs (the λ cliff).** Narrowing a carry/comparator width
  saves gates but adds hard inputs, making clean nonces rarer. Gentle truncation can stay
  sub-cliff; a hard cut (e.g. dropping a whole GCD iteration) goes over the cliff and is
  effectively unhuntable. Screening score-negative is not enough — measure λ and confirm
  sub-cliff first.
- **A wider-jump (jump=4) GCD rewrite is refuted.** It is value-correct in-circuit but
  structurally ~32% more Toffoli (controlled-shift cswaps = inherent data-dependent gates a
  wide comparator can't remove). Don't re-attempt it as a Toffoli win.
- **mod-q-correct is not circuit-correct.** Circuit ops produce specific (sometimes non-canonical,
  "drifted") representatives that downstream consumes bit-exactly. A gadget that is correct
  mod q but yields a different representative breaks the circuit. Swaps must be screened on the
  real op-stream, not just checked for modular correctness.

## Infrastructure

- **Don't NUMA-pin on a dedicated hunt box.** Stage-2 validate is the bottleneck; binding to one
  NUMA node crams it onto half the cores and idles the rest. Run `-P112` unbound across all cores
  (measured ~1.8× throughput).
- **For cross-machine commands, write a script file → scp → run with setsid.** Never inline a
  nested SSH heredoc — quotes get eaten and PATH gets lost, producing silent failures.
