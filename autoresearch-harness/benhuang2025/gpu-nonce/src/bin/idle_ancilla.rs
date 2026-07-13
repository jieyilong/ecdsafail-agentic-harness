// idle_ancilla — STATIC def-use liveness analyzer for the trailmix point-add circuit.
//
// Goal (autoresearch analyzer #2): find ancilla qubits that are LIVE across the peak
// high-water op but IDLE (untouched) through the peak plateau => free-and-recompute
// peak-reduction candidates. Such a free+recompute is VALUE-EXACT by construction (it
// adds no new hard inputs => lambda_cand = baseline => fastest to hunt), so it is the
// right first analyzer per AGENT_RUNBOOK Phase 2 priority.
//
// Index space: we run build() with SINGLE_CCX_FANOUT_DISABLE=1 + CONSTPROP_DISABLE=1 so
// the returned Vec<Op> indices match the /tmp/live_intervals.tsv that the gated
// TRACE_LIVENESS dump writes inside build_trailmix_ludicrous_ops() (both pre-constprop,
// pre-fanout). The peak is a build-time property (alloc/free), unaffected by constprop
// (which only drops/folds CCX gates, never reallocates qubits) — so q1159 is the real peak.
//
// Verdict (first run): count of qubits idle across the ENTIRE peak plateau. >0 => peak
// slack remains (a value-exact peak-1 candidate exists). 0 => peak genuinely bound at
// the binder => pivot to a Toffoli analyzer.

use quantum_ecc::circuit::{Op, NO_QUBIT};
use quantum_ecc::point_add::build;
use std::collections::{HashMap, HashSet};
use std::io::Read;

const N_DATA: u64 = 512; // reg0 (P.x, ids 0..255) + reg1 (P.y, ids 256..511): input/output, not freeable.

fn main() {
    std::env::set_var("SINGLE_CCX_FANOUT_DISABLE", "1");
    std::env::set_var("CONSTPROP_DISABLE", "1");
    std::env::set_var("TRACE_LIVENESS", "1");
    let path = std::env::var("LIVE_INTERVALS_PATH")
        .unwrap_or_else(|_| "/tmp/live_intervals.tsv".to_string());
    let _ = std::fs::remove_file(&path); // force fresh dump

    eprintln!("idle_ancilla: building circuit (pre-constprop, fanout disabled, TRACE_LIVENESS)...");
    let ops: Vec<Op> = build();
    eprintln!("idle_ancilla: build returned {} ops", ops.len());

    // ---- read liveness intervals ----
    let mut s = String::new();
    std::fs::File::open(&path)
        .expect("live_intervals.tsv missing — TRACE_LIVENESS dump failed (rebuild quantum_ecc?)")
        .read_to_string(&mut s)
        .unwrap();
    let mut peak_qubits = 0usize;
    let mut peak_ops_idx = 0usize;
    let mut final_ops = ops.len();
    let mut peak_phase = String::new();
    let mut intervals: Vec<(u64, usize, usize)> = Vec::new();
    for line in s.lines() {
        if let Some(r) = line.strip_prefix("# peak_qubits\t") {
            peak_qubits = r.trim().parse().unwrap();
        } else if let Some(r) = line.strip_prefix("# peak_ops_idx\t") {
            peak_ops_idx = r.trim().parse().unwrap();
        } else if let Some(r) = line.strip_prefix("# peak_phase\t") {
            peak_phase = r.trim().to_string();
        } else if let Some(r) = line.strip_prefix("# final_ops\t") {
            final_ops = r.trim().parse().unwrap();
        } else if line.starts_with('#') || line.starts_with("qubit_id") || line.is_empty() {
            continue;
        } else {
            let mut it = line.split('\t');
            let id: u64 = it.next().unwrap().parse().unwrap();
            let st: usize = it.next().unwrap().parse().unwrap();
            let en: usize = it.next().unwrap().parse().unwrap();
            intervals.push((id, st, en));
        }
    }
    eprintln!(
        "idle_ancilla: {} intervals, peak_qubits={} peak_ops_idx={} peak_phase={} final_ops={}",
        intervals.len(),
        peak_qubits,
        peak_ops_idx,
        peak_phase,
        final_ops
    );

    // ---- sweep-line active(op): verify peak + find plateau span [plat_lo, plat_hi] ----
    let mut ev: Vec<(usize, i32)> = Vec::with_capacity(intervals.len() * 2);
    for &(_, st, en) in &intervals {
        ev.push((st, 1));
        ev.push((en, -1));
    }
    ev.sort_unstable();
    // Collect maximal contiguous segments where active >= peak_qubits (the high-water
    // segments). The global peak is reduced to peak-1 only if EVERY segment can shed a
    // qubit; if the segments are all the same per-iteration phase, one structural
    // free+recompute (Lever A) handles them all.
    let mut active = 0i64;
    let mut maxa = 0i64;
    let mut plateau_width = 0usize;
    let mut plat_lo = usize::MAX;
    let mut plat_hi = 0usize;
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut seg_open: Option<usize> = None;
    let mut k = 0;
    while k < ev.len() {
        let pos = ev[k].0;
        let mut delta = 0i64;
        while k < ev.len() && ev[k].0 == pos {
            delta += ev[k].1 as i64;
            k += 1;
        }
        active += delta;
        if active > maxa {
            maxa = active;
        }
        let nextpos = if k < ev.len() { ev[k].0 } else { pos };
        if active as usize >= peak_qubits {
            plateau_width += nextpos.saturating_sub(pos);
            if pos < plat_lo {
                plat_lo = pos;
            }
            if nextpos > plat_hi {
                plat_hi = nextpos;
            }
            if seg_open.is_none() {
                seg_open = Some(pos);
            }
        } else if let Some(lo) = seg_open.take() {
            segments.push((lo, pos));
        }
    }
    if let Some(lo) = seg_open.take() {
        segments.push((lo, plat_hi));
    }
    if maxa as usize != peak_qubits {
        eprintln!(
            "WARN: sweep max active {} != dumped peak_qubits {} (interval/index mismatch)",
            maxa, peak_qubits
        );
    }
    // segment width stats
    let seg_widths: Vec<usize> = segments.iter().map(|&(lo, hi)| hi - lo).collect();
    let seg_max = seg_widths.iter().copied().max().unwrap_or(0);
    let seg_min = seg_widths.iter().copied().min().unwrap_or(0);
    eprintln!(
        "idle_ancilla: plateau span=[{}, {}] total_width={} across {} segments (width min={} max={}), peak_ops_idx={}",
        plat_lo, plat_hi, plateau_width, segments.len(), seg_min, seg_max, peak_ops_idx
    );
    // the segment containing the global peak op
    let peak_seg = segments
        .iter()
        .copied()
        .find(|&(lo, hi)| lo <= peak_ops_idx && peak_ops_idx < hi)
        .unwrap_or((peak_ops_idx, peak_ops_idx + 1));
    eprintln!(
        "idle_ancilla: peak segment containing op {} = [{}, {}] (width {})",
        peak_ops_idx, peak_seg.0, peak_seg.1, peak_seg.1 - peak_seg.0
    );

    // ---- peak-crossing qubits: the specific interval covering peak_ops_idx ----
    // (id may recur with multiple intervals; we key on the one straddling the peak.)
    let mut cross: HashMap<u64, (usize, usize)> = HashMap::new(); // id -> (st, en)
    for &(id, st, en) in &intervals {
        if st <= peak_ops_idx && peak_ops_idx < en {
            cross.insert(id, (st, en));
        }
    }
    let cross_ids: HashSet<u64> = cross.keys().copied().collect();
    eprintln!("idle_ancilla: {} qubits live across peak_ops_idx", cross_ids.len());

    // ---- single pass over ops: last touch < peak and first touch > peak, within the
    // crossing interval, per crossing qubit ----
    let mut last_before: HashMap<u64, usize> = HashMap::new(); // touch idx in [st, peak)
    let mut first_after: HashMap<u64, usize> = HashMap::new(); // touch idx in (peak, en)
    let mut touch = |id: u64, j: usize| {
        if let Some(&(st, en)) = cross.get(&id) {
            if j < st || j >= en {
                return; // touch belongs to a different lifetime of this recycled id
            }
            if j < peak_ops_idx {
                let e = last_before.entry(id).or_insert(0);
                if j > *e {
                    *e = j;
                }
            } else if j > peak_ops_idx {
                let e = first_after.entry(id).or_insert(usize::MAX);
                if j < *e {
                    *e = j;
                }
            }
        }
    };
    for (j, op) in ops.iter().enumerate() {
        for q in [op.q_control2, op.q_control1, op.q_target] {
            if q != NO_QUBIT {
                touch(q.0, j);
            }
        }
    }

    // ---- DECISIVE: persistent-floor qubits idle across EVERY peak segment ----
    // A *global* peak-1 needs a qubit that occupies a floor slot at every one of the
    // 2279 peak segments yet is touched only in the valleys between them — then a
    // structural free+recompute (free at each peak segment, reacquire in the valley)
    // drops the global peak by 1. This is the only shape that generalizes; the local
    // per-segment candidates do not (they are different qubits each segment).
    let mut persistent: HashSet<u64> = HashSet::new();
    for &(id, st, en) in &intervals {
        if st <= plat_lo && en >= plat_hi {
            persistent.insert(id);
        }
    }
    let seg_lo: Vec<usize> = segments.iter().map(|s| s.0).collect();
    let mut seg_touch_count: HashMap<u64, usize> = HashMap::new();
    let mut last_seg_for_id: HashMap<u64, usize> = HashMap::new();
    for (j, op) in ops.iter().enumerate() {
        for q in [op.q_control2, op.q_control1, op.q_target] {
            if q == NO_QUBIT {
                continue;
            }
            let id = q.0;
            if !persistent.contains(&id) {
                continue;
            }
            let p = seg_lo.partition_point(|&lo| lo <= j);
            if p == 0 {
                continue;
            }
            let (lo, hi) = segments[p - 1];
            if j >= lo && j < hi {
                let last = last_seg_for_id.entry(id).or_insert(usize::MAX);
                if *last != p - 1 {
                    *last = p - 1;
                    *seg_touch_count.entry(id).or_insert(0) += 1;
                }
            }
        }
    }
    let total_segs = segments.len();
    let mut idle_all: Vec<u64> = persistent
        .iter()
        .copied()
        .filter(|id| *id >= N_DATA && *seg_touch_count.get(id).unwrap_or(&0) == 0)
        .collect();
    idle_all.sort_unstable();
    let mut pers_rank: Vec<(u64, usize)> = persistent
        .iter()
        .copied()
        .filter(|id| *id >= N_DATA)
        .map(|id| (id, *seg_touch_count.get(&id).unwrap_or(&0)))
        .collect();
    pers_rank.sort_by_key(|&(_, c)| c);
    let pers_anc = persistent.iter().filter(|&&i| i >= N_DATA).count();
    let pers_data = persistent.len() - pers_anc;
    eprintln!("\n---- persistent-floor analysis ----");
    eprintln!(
        "persistent qubits (live across whole span [{},{}]): {} (data {}, ancilla {})",
        plat_lo,
        plat_hi,
        persistent.len(),
        pers_data,
        pers_anc
    );
    eprintln!(
        "persistent ANCILLAE idle across ALL {} peak segments (GLOBAL peak-1 candidates): {}",
        total_segs,
        idle_all.len()
    );
    if !idle_all.is_empty() {
        eprintln!("  candidate ids: {:?}", &idle_all[..idle_all.len().min(40)]);
    }
    eprintln!("fewest-touched-segment persistent ancillae (top 20):");
    for (id, c) in pers_rank.iter().take(20) {
        eprintln!("  q{:<6} touched in {:>5}/{} peak segments", id, c, total_segs);
    }

    // ---- classify crossing qubits ----
    // idle window = [lb, fa] where lb = last touch before peak (or interval start if none),
    //               fa = first touch after peak (or interval end if none).
    // candidate (peak-1 across whole plateau) iff lb <= plat_lo && fa >= plat_hi and id is
    // not an input/output data qubit.
    struct Cand {
        id: u64,
        st: usize,
        en: usize,
        lb: usize,
        fa: usize,
        idle_w: usize,
        covers_seg: bool,   // idle across the local peak segment => drops peak in THIS segment
        covers_span: bool,  // idle across the whole [plat_lo, plat_hi] span (global, rare)
        is_data: bool,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (&id, &(st, en)) in &cross {
        let lb = *last_before.get(&id).unwrap_or(&st);
        let fa = *first_after.get(&id).unwrap_or(&en);
        let idle_w = fa.saturating_sub(lb);
        let is_data = id < N_DATA;
        cands.push(Cand {
            id,
            st,
            en,
            lb,
            fa,
            idle_w,
            covers_seg: lb <= peak_seg.0 && fa >= peak_seg.1,
            covers_span: lb <= plat_lo && fa >= plat_hi,
            is_data,
        });
    }
    cands.sort_by(|a, b| b.idle_w.cmp(&a.idle_w));

    // LOCAL candidates: idle across the peak segment => drop peak within that segment.
    // To drop the GLOBAL peak the same free must apply to all segments; if the segments
    // are the same per-iteration binder phase, one structural free+recompute (Lever A)
    // generalizes. These are the candidates to hand to the peak-reduction skill.
    let local: Vec<&Cand> = cands
        .iter()
        .filter(|c| c.covers_seg && !c.is_data)
        .collect();
    let global: Vec<&Cand> = cands
        .iter()
        .filter(|c| c.covers_span && !c.is_data)
        .collect();
    let n_ancilla = cross_ids.iter().filter(|&&i| i >= N_DATA).count();
    let n_data = cross_ids.len() - n_ancilla;

    eprintln!("\n================ idle_ancilla VERDICT ================");
    eprintln!(
        "peak_phase={}  peak_qubits={}  segments={}  total_plateau_width={}",
        peak_phase, peak_qubits, segments.len(), plateau_width
    );
    eprintln!(
        "peak segment [{}, {}] (width {})",
        peak_seg.0,
        peak_seg.1,
        peak_seg.1 - peak_seg.0
    );
    eprintln!(
        "peak-crossing qubits: {}  (data/IO: {}, ancilla: {})",
        cross_ids.len(),
        n_data,
        n_ancilla
    );
    eprintln!(
        "LOCAL idle ancillae (idle across the peak segment => peak-1 in that segment): {}",
        local.len()
    );
    eprintln!(
        "GLOBAL idle ancillae (idle across the whole span): {}",
        global.len()
    );
    eprintln!("\ntop 25 crossing qubits by idle-window width:");
    eprintln!(
        "{:>8}  {:>10} {:>10}  {:>10} {:>10}  {:>10}  {:>5} {:>5} {:>5}",
        "qid", "iv_start", "iv_end", "last_bef", "first_aft", "idle_w", "seg?", "span?", "data?"
    );
    for c in cands.iter().take(25) {
        eprintln!(
            "{:>8}  {:>10} {:>10}  {:>10} {:>10}  {:>10}  {:>5} {:>5} {:>5}",
            c.id,
            c.st,
            c.en,
            c.lb,
            c.fa,
            c.idle_w,
            if c.covers_seg { "YES" } else { "no" },
            if c.covers_span { "YES" } else { "no" },
            if c.is_data { "DATA" } else { "" }
        );
    }

    // ---- JSON per the analyzer contract ----
    println!("{{");
    println!("  \"analyzer\": \"idle_ancilla\",");
    println!("  \"baseline\": {{ \"peak_qubits\": {}, \"peak_phase\": \"{}\", \"peak_ops_idx\": {}, \"segments\": {}, \"peak_seg_lo\": {}, \"peak_seg_hi\": {}, \"plateau_width\": {}, \"total_ops\": {} }},", peak_qubits, peak_phase, peak_ops_idx, segments.len(), peak_seg.0, peak_seg.1, plateau_width, final_ops);
    println!("  \"local_seg_candidates\": {},", local.len());
    println!("  \"global_span_candidates\": {},", global.len());
    println!("  \"opportunities\": [");
    for (i, c) in local.iter().enumerate() {
        let comma = if i + 1 < local.len() { "," } else { "" };
        println!(
            "    {{ \"id\": \"idle_ancilla:q{}\", \"type\": \"free_recompute_ancilla\", \"site\": {{ \"qubit_id\": {}, \"iv_start\": {}, \"iv_end\": {}, \"region\": \"{}\" }}, \"est_delta_peak\": -1, \"est_delta_toffoli\": 0, \"value_exact\": true, \"confidence\": \"local_segment\", \"idle_window\": [{}, {}], \"how_to_apply\": \"q{} is live across the peak segment [{},{}] but untouched in [{}, {}]; free it before the segment and recompute after => peak-1 in this segment (generalizes to global peak-1 iff the same per-iteration phase scratch is freeable in every segment)\" }}{}",
            c.id, c.id, c.st, c.en, peak_phase, c.lb, c.fa, c.id, peak_seg.0, peak_seg.1, c.lb, c.fa, comma
        );
    }
    println!("  ]");
    println!("}}");
}
