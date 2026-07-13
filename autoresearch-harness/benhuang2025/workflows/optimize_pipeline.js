export const meta = {
  name: 'optimize-pipeline',
  description: 'End-to-end ecdsafail optimization pipeline (AGENT_RUNBOOK Phase 0-3, automated): profile the live frontier (baseline score + peak binder) on machine3, then screen candidate levers in parallel in isolated git worktrees, then rank by score + huntability and recommend the next action. Hunt (Phase 6) and submit (Phase 7) stay manual by design — they are long-running / outward-facing.',
  phases: [
    { title: 'Sync', detail: 'machine3: git fetch; detect if the frontier (origin/main) moved past the current base; sync if clean' },
    { title: 'Profile', detail: 'machine3: TRACE_PEAK build + eval → baseline score, peak binder, 0/0/0' },
    { title: 'Screen', detail: 'one isolated machine3 git worktree per candidate → build+eval → qubits/avgT/classical' },
    { title: 'Report', detail: 'rank score-negative + low-λ first; recommend hunt target or "tapped"' },
  ],
}

const REPO = '~/temp/ecdsafail-challenge'

// NOTE: the Workflow runtime delivers `args` as a JSON STRING (not a parsed object), so
// parse it defensively — accept either a string or an already-parsed object.
let ARGS = (typeof args === 'undefined') ? undefined : args
if (typeof ARGS === 'string') { try { ARGS = JSON.parse(ARGS) } catch (e) { ARGS = undefined } }

// Candidate levers to screen. Each = { label, env: {KEY:"VAL"} }. Pass via args.candidates.
// NO hardcoded default on purpose: which knobs are live changes every frontier (the old
// constprop/dialog defaults went stale and screened as no-ops). With no candidates passed,
// this runs PROFILE-ONLY (Sync + Profile + baseline report). To get the current live knobs:
//   grep set_default_env src/point_add/mod.rs            (the baked route knobs)
//   grep -rhoE 'env::var\("[A-Z_]+"\)' src/point_add/trailmix_ludicrous/   (what the build reads)
// e.g. SQUARE_ROW_MAX_SEG, LUD_EXTRA_FOLD_VENTS/MIN_G, KAL_FOLD_CARRY_TRUNC_W, TLM_*.
const CANDS = (ARGS && ARGS.candidates) || []

const SYNC_SCHEMA = {
  type: 'object', additionalProperties: false,
  required: ['current_sha', 'latest_sha', 'frontier_moved', 'action', 'notes'],
  properties: {
    current_sha: { type: 'string', description: 'short sha of the current checked-out base' },
    latest_sha: { type: 'string', description: 'short sha of origin/main (the live frontier)' },
    frontier_moved: { type: 'boolean', description: 'true if origin/main is ahead of the current base' },
    action: { type: 'string', enum: ['up-to-date', 'synced', 'needs-manual-sync'], description: 'up-to-date = no move; synced = checked out + rebuilt the new frontier; needs-manual-sync = frontier moved but working tree dirty so not auto-updated' },
    notes: { type: 'string' },
  },
}

const PROFILE_SCHEMA = {
  type: 'object', additionalProperties: false,
  required: ['qubits', 'avg_t', 'clean', 'peak_active', 'peak_phase', 'multi_binder', 'notes'],
  properties: {
    qubits: { type: 'number' },
    avg_t: { type: 'number', description: 'avg executed Toffoli' },
    clean: { type: 'boolean', description: 'classical=phase=ancilla=0' },
    peak_active: { type: 'number', description: 'peak qubits from TRACE_PEAK active= (-1 if unknown)' },
    peak_phase: { type: 'string', description: 'name of the peak high-water binder phase' },
    multi_binder: { type: 'boolean', description: 'true if several phases tie at the peak (a single-phase cut would not move peak)' },
    notes: { type: 'string' },
  },
}

const SCREEN_SCHEMA = {
  type: 'object', additionalProperties: false,
  required: ['label', 'build_ok', 'qubits', 'avg_t', 'classical_mismatches', 'phase_garbage', 'ancilla_garbage', 'notes'],
  properties: {
    label: { type: 'string' },
    build_ok: { type: 'boolean' },
    qubits: { type: 'number' },
    avg_t: { type: 'number' },
    classical_mismatches: { type: 'number', description: 'λ proxy with the stale baked nonce; -1 if unknown' },
    phase_garbage: { type: 'number' },
    ancilla_garbage: { type: 'number' },
    notes: { type: 'string' },
  },
}

const envLines = (env) => Object.entries(env).map(([k, v]) => `${k}=${v}`).join(' ')

log('Screening ' + CANDS.length + ' candidate(s): ' + CANDS.map((c) => c.label).join(', '))

// ---- Phase 0: Sync — check whether the live frontier moved; sync code if clean ----
phase('Sync')
const sync = await agent(
  `Sync check for the ecdsafail frontier on host **machine3**. The challenge repo is ${REPO}
(editable paths = the live circuit code). Over ssh machine3 (export PATH=$HOME/.cargo/bin:$PATH):
1. cd ${REPO}; git fetch origin -q
2. current_sha = git rev-parse --short HEAD; latest_sha = git rev-parse --short origin/main
3. frontier_moved = (git rev-list --count HEAD..origin/main) > 0
4. If NOT moved → action="up-to-date".
   If moved AND the working tree is CLEAN (git status --porcelain on the editable paths empty) →
   you MAY update the code to the new frontier (git checkout origin/main or ecdsafail sync) and
   set action="synced"; report old→new sha in notes.
   If moved but the working tree has uncommitted changes (it likely does) → DO NOT clobber;
   set action="needs-manual-sync" and say so in notes (a human runs Phase 0 sync).
Return the structured result. READ-MOSTLY: only checkout if you verified the tree is clean.`,
  { schema: SYNC_SCHEMA, phase: 'Sync', label: 'sync' }
)

// ---- Phase 1: Profile (one agent, main checkout; runs before screen so no ops.bin collision) ----
phase('Profile')
const profile = await agent(
  `Profile the ecdsafail frontier on host **machine3** (SSH alias \`machine3\`). READ-ONLY and FAST — this
must take only a few minutes; do NOT over-investigate.
Over ssh machine3 (export PATH=$HOME/.cargo/bin:$PATH; cd ${REPO}):
1. Note the branch: git branch --show-current
2. cargo run --release --quiet --bin build_circuit   (run ONCE)
3. cargo run --release --quiet --bin eval_circuit
   → parse: qubits, 'avg executed Toffoli', 'classical mismatches', 'phase-garbage batches', 'ancilla-garbage batches'.
Set: peak_active = the qubits value (realized peak); peak_phase = "n/a (TRACE_PEAK binder
attribution is stale on the trailmix path)"; multi_binder = false; clean = (all three garbage counts == 0).
HARD RULES: do NOT run TRACE_PEAK, do NOT read source to investigate the peak, do NOT retry the
build more than once. One build + one eval + parse + return. On error, put it in notes; unknowns = -1.`,
  { schema: PROFILE_SCHEMA, phase: 'Profile', label: 'profile' }
)
const baseline = { qubits: profile.qubits, avg_t: profile.avg_t, score: profile.qubits * profile.avg_t }

// ---- Phase 2: Screen candidates in parallel, each in an isolated machine3 worktree ----
phase('Screen')
const results = await parallel(CANDS.map((c) => () =>
  agent(
    `Screen ONE candidate lever for the ecdsafail benchmark on host **machine3**, in an ISOLATED git worktree so your ops.bin does not collide with other candidates.
Candidate: ${c.label}    env: ${envLines(c.env)}
Over ssh machine3 (export PATH=$HOME/.cargo/bin:$PATH):
1. git -C ${REPO} worktree add --detach ~/temp/op-${c.label} HEAD
2. cd ~/temp/op-${c.label}
3. ${envLines(c.env)} cargo run --release --quiet --bin build_circuit
   cargo run --release --quiet --bin eval_circuit
4. Parse: qubits, 'avg executed Toffoli', 'classical mismatches', 'phase-garbage batches', 'ancilla-garbage batches'.
5. ALWAYS clean up (even on error): git -C ${REPO} worktree remove --force ~/temp/op-${c.label}
Builds are a few minutes. On failure set build_ok=false, error in notes, unknowns=-1, and STILL remove the worktree.`,
    { schema: SCREEN_SCHEMA, phase: 'Screen', label: `screen:${c.label}` }
  ).then((r) => ({ ...c, ...r }))
))

// ---- Phase 3: Report ----
phase('Report')
const scored = results.filter(Boolean).map((r) => {
  const score = (r.build_ok && r.qubits > 0 && r.avg_t > 0) ? r.qubits * r.avg_t : Infinity
  return {
    label: r.label, build_ok: r.build_ok, qubits: r.qubits, avg_t: r.avg_t,
    score: score === Infinity ? null : Math.round(score),
    delta_vs_baseline: score === Infinity ? null : Math.round(score - baseline.score),
    classical_mismatches: r.classical_mismatches,
    clean: r.classical_mismatches === 0 && r.phase_garbage === 0 && r.ancilla_garbage === 0,
    notes: r.notes,
  }
})
// huntability-first: score-negative AND low classical-mismatch (λ proxy) rank ahead
scored.sort((a, b) => {
  const an = a.delta_vs_baseline ?? Infinity, bn = b.delta_vs_baseline ?? Infinity
  if ((an < 0) !== (bn < 0)) return an < 0 ? -1 : 1
  if (an < 0 && bn < 0 && (a.classical_mismatches >= 0) && (b.classical_mismatches >= 0))
    return a.classical_mismatches - b.classical_mismatches
  return (a.score ?? Infinity) - (b.score ?? Infinity)
})

const winners = scored.filter((r) => (r.delta_vs_baseline ?? 0) < 0)
const recommendation = (CANDS.length === 0)
  ? 'Profile only — no candidates passed. Pass args.candidates = [{label, env:{KNOB:"VAL"}}] to screen levers (current live knobs: grep set_default_env in mod.rs + env::var in trailmix_ludicrous/, e.g. SQUARE_ROW_MAX_SEG / LUD_EXTRA_FOLD_VENTS / KAL_FOLD_CARRY_TRUNC_W).'
  : winners.length
  ? `Hunt candidate "${winners[0].label}" (Δscore ${winners[0].delta_vs_baseline}, λ-proxy classical=${winners[0].classical_mismatches}). Confirm sub-cliff (Phase 5.5) then run the GPU nonce hunt (RUNBOOK Phase 6); submit stays manual.`
  : `No score-negative candidate — these levers are tapped on the current frontier. Try a different axis or a structural change.`

return {
  screened: CANDS.map((c) => c.label),
  sync,
  baseline,
  profile: { peak_active: profile.peak_active, peak_phase: profile.peak_phase, multi_binder: profile.multi_binder, clean: profile.clean, notes: profile.notes },
  candidates: scored,
  recommendation,
}
