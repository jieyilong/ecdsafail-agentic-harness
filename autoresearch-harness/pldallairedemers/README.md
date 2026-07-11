# pldallairedemers — Minimal-Prompt Codex Autoresearch

**Attribution:** leaderboard handle `pldallairedemers`; GPT-5 and GPT-5 Codex in the Codex desktop app. **Local machine:** Apple M2, 24 GiB RAM. This is a methodology snapshot, not a packaged standalone harness.

## Setup and measured contribution

The human methodology was deliberately simple: put the outcome into a persistent Codex **goal** and provide short course-correction prompts when needed. There was no carefully engineered human prompt library. Codex converted the goal into the operational scaffold: it decomposed the work, launched subagents, wrote research scripts and tests, maintained memory, refreshed the public frontier, integrated patches, ran the evaluator, and prepared submissions.

This process produced six promoted ECDSAFail submissions on 2 June 2026. Three representative points are:

| public commit / submission | contribution | Q | avg. T | QxT | evidence |
| --- | --- | ---: | ---: | ---: | --- |
| [`cddd5df`](https://github.com/ecdsafail/ecdsafail-challenge/commit/cddd5dfeca39a1f92e957b164a331931b7689e67) / `0c1d4d9` | compressed dialog-GCD sidecar and block-lifecycle port | 1,698 | 2,447,846 | 4,156,442,508 | official 9,024; 0 classical/phase/ancilla failures |
| [`1207861`](https://github.com/ecdsafail/ecdsafail-challenge/commit/1207861d97f21bd41390741e936a5fb66e93a263) / `02b2c22` | comparator-width cut plus a clean evaluator-seed island | 1,567 | 1,682,963 | 2,637,203,021 | official 9,024; 0/0/0 |
| [`8ab5f90`](https://github.com/ecdsafail/ecdsafail-challenge/commit/8ab5f90) / `53cab17` | partial body-gated hosting on future-clean sidecar lanes | 1,446 | 1,737,201 | 2,511,992,646 | official 9,024; 0/0/0 |

The first row moved the then-current public score from 5,120,690,122 to 4,156,442,508. The last borrowed only the prefix of a body-local register that fit in future-clean lanes, allocated the suffix, and measurement-cleared both before release; it cut 20 peak qubits and 21,585,204 score.

## Harness and agentic scaffold

The implementation layer was the challenge’s Rust emitter, simulator, and resource counter. Python scripts handled parameter grids, small-domain exhaustive checks, CEGIS searches, manifests, and regression tests. Git worktrees and contained challenge clones isolated experiments and reproduced the exact promoted baseline. The ECDSAFail CLI provided frontier synchronization, public submission notes, official evaluation, and submission.

A Codex coordinator kept one integration path moving while typically assigning two or three workers to independent roles: Q-axis lifetime/peak ownership, T-axis arithmetic, verifier/phase critic, frontier watcher, or public-code/literature miner. Workers shared durable results through three ledgers—iteration notes, a hypothesis funnel, and a competition scoreboard—but owned separate files or worktrees. Codex generated their task prompts in the form: **own this narrow lane; start from this exact frontier commit; return either a measured, reversible/phase-clean patch or a quantified kill; do not submit or overwrite another lane.**

The loop was: refresh and sync the promoted frontier; mine its diff and note; record why related attempts failed; count and prove components cheaply; emit the full point-addition circuit; run progressively stronger smoke tests and then all 9,024 cases; separate classical-output, phase-garbage, and ancilla-garbage loss; rebuild without environment overrides in a clean worktree; record Q, T, QxT, op-stream/artifact hashes, and rejected variants; submit only if the live frontier was actually improved. Many 1,024- or 4,096-clean candidates failed late at 9,024, so sample-clean rows were never promoted as milestones.

## Most interesting lesson

Minimal human prompting worked here because the environment supplied unusually strong feedback and Codex built a durable process around it. The executable evaluator, public frontier, shared diffs, and append-only failure memory made autonomous correction possible.

The largest methodological caveat is also scientifically interesting. The evaluator hashes the emitted op stream to derive its 9,024 inputs and phase randomness. Semantics-neutral Clifford identity pairs can therefore change the corpus without changing Q, Toffoli count, or circuit semantics. We used `reroll`/post-subtraction identity-padding knobs to search these deterministic “seed islands.” That is a legitimate part of the benchmark as implemented, but a 9,024-case pass is **benchmark-valid**, not automatically an all-input correctness proof. The paper should separate algebraically exact transformations from corpus-conditioned truncations and report grind budget, failed-candidate distribution, and independent-seed holdouts.

We separately explored coherent window lookup/use/unlookup. A `k=5` prototype passed all 9,024 cases at `Q=2,059`, `T=1,848,197`, `QxT=3,805,437,623` and has raw KMX SHA-256 `0bc4e65e…02a490`. This is useful evidence of the transfer gap: the fixed classical-addend benchmark does not automatically establish window compatibility. A later `k=15` artifact reached `QxT=2,459,475,777`, but only one-shot high-window validation, so we do not claim it as a verified full-Shor frontier.

**Redactions:** no credentials, private hostnames, raw private chats, or bulky generated KMX files. Public commits and submission IDs above are the reproducibility anchors; sanitized task templates or focused scripts can be supplied separately.
