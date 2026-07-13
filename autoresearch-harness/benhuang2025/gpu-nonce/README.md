# gpu-nonce — self-rolled GPU nonce hunt + CPU analyzers

This crate has two independent parts:

1. A **self-rolled two-stage GPU clean-nonce hunt** (the kernels and hunt driver).
2. A set of **CPU analyzers** that profile or statically check the emitted op-stream.

## The two GPU-filter options

The nonce hunt (RUNBOOK Phase 6) prefilters candidate nonces on the GPU. There are two
interchangeable stage-1 filters; both feed the same CPU/GPU stage-2 validation.

- **Toolkit filter (`ecdsafail_gpu_toolkit`, external).** The current default. Its `island.sh
  dump` reads the schedule straight from the live circuit, so it re-aligns automatically after
  every frontier change. See `../AGENT_RUNBOOK.md` Phase 5/6.
- **Self-rolled filter (this crate).** A hand-written CUDA prefilter, `gcd.cu`, that mirrors
  the circuit's own classical escape filter
  (`src/point_add/trailmix_classical_filter.rs::check_point_add_escape`), validated bit-exact
  against the CPU reference. It is fast (config-dependent, roughly 6k–24k nonce/s/card,
  ~40× a full op-loop), but it hardcodes the circuit's schedule, so it goes stale when the frontier
  changes the GCD schedule and must be re-aligned by hand. Kept here as an independent,
  self-contained implementation.

### Self-rolled hunt layout

- `src/main.rs` — stage-1 hunt driver: SHAKE → kG (Jacobian) → batch-inverse → affine-add →
  factors → GCD escape filter. Batched per-nonce kernel, early-exit at first hard shot.
- `src/gcd.cu` — the classical escape-filter kernel (the core of the self-rolled prefilter).
- `src/points.cu` — Jacobian point ops + double-and-add scalar mult on secp256k1.
- `src/keccak.cu` / `src/keccak.rs` — device + host Keccak-f[1600]/SHAKE256, the Fiat-Shamir
  derivation, bit-for-bit matched.
- `src/gtable.rs` — fixed-base comb table for the scalar mult.
- `src/hunt.cu` — stage-1 hunt kernel; `src/hunt_phase.cu` + `src/bin/verify_dual.rs` — the
  stage-2 fused phase kernel run on stage-1 survivors; `src/bin/circuit_prep.rs` dumps the
  op-stream for stage-2 to replay.

### Field-arithmetic backend (required, not included)

The kernels call a generic secp256k1 field interface (`_ModMult`, `_ModSqr`, `_ModAdd256`,
`_ModSub256`, `_ModInv` and the `UADDO1`/`UMult`/… carry-chain macros). **This crate does not
ship a field implementation** — `src/field_backend.cuh` is a stub documenting the interface,
and the GPU binaries will not compile until you supply one. Any secp256k1 field backend works;
`field_backend.cuh` lists options (e.g. bitcoin-core/secp256k1, MIT). The CPU analyzers below
need no backend and build as-is.

## CPU analyzers (no GPU required)

Replay or statically analyze the emitted op-stream:

- `toffoli_profile` — attribute the executed-Toffoli budget to circuit regions/phases.
- `idle_ancilla` — static liveness scan for persistently idle ancilla qubits (peak-reduction).
- `validate_trailmix` / `validate_escape` — check the classical prefilter's escape replay
  against the real op-loop (miss-rate diagnosis).
- `dead_ccx_rescreen` — re-screen dead-CCX candidates at higher shot counts.
- `phase_attrib` / `phase_ref` / `phase_prep` — phase-error attribution over the op-stream.
- `drift_check` / `groundtruth` / `deep_miss` / `stage_diag` / `idx_kinds` / `analyze_factors`
  / `missed_fold_v2` — one-off diagnosis tools kept for reference.

## Build

The crate depends on `quantum_ecc` (the challenge repo) via `path = "../.."`, i.e. it is meant
to live at `<challenge-repo>/temp/ecdsafail-agent/gpu-nonce`. Clone the challenge repo, place
this directory there, then:

```bash
# CPU analyzers (no GPU, no field backend needed):
cargo build --release --bin toffoli_profile      # etc.

# GPU hunt (needs CUDA + a field backend in src/field_backend.cuh):
cargo build --release --bin gpu-nonce
```
