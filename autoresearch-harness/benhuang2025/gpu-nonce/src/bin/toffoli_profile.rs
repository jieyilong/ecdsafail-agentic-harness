// toffoli_profile — Toffoli-axis analyzer for the trailmix point-add circuit.
//
// Score = avg_executed_Toffoli x peak_qubits. Peak is a provable-negative for value-exact
// reduction (see idle_ancilla / peak-bound-by-binder-phase memory), so this attacks the
// Toffoli factor. It answers two questions, measurement-first:
//   (1) WHERE does the Toffoli budget concentrate? -> emitted CCX/CCZ aggregated by phase
//       NAME (summed across all 2279+ occurrences of each phase type).
//   (2) WHICH ancillae carry coherent compute+uncompute CCX that a measured uncompute
//       (Hmr + classical fixup, Lever B/H) could vent to ~0 Toffoli, value-exact?
//
// Index space: build() with CONSTPROP_DISABLE=1 + SINGLE_CCX_FANOUT_DISABLE=1 +
// TRACE_LIVENESS=1 => the returned Vec<Op>, /tmp/phase_transitions.tsv and
// /tmp/live_intervals.tsv all share the pre-constprop, pre-fanout index space.
// Counts are EMITTED CCX (a static proxy for the scored EXECUTED average; conditionally
// gated CCX inflate emitted vs executed — treat the ranking as directional).

use quantum_ecc::circuit::{Op, OperationType, NO_QUBIT};
use quantum_ecc::point_add::build;
use std::collections::HashMap;
use std::io::Read;

const N_DATA: u64 = 512;

fn read_file(path: &str) -> String {
    let mut s = String::new();
    std::fs::File::open(path)
        .unwrap_or_else(|_| panic!("{} missing — TRACE_LIVENESS dump failed", path))
        .read_to_string(&mut s)
        .unwrap();
    s
}

fn main() {
    std::env::set_var("SINGLE_CCX_FANOUT_DISABLE", "1");
    std::env::set_var("CONSTPROP_DISABLE", "1");
    std::env::set_var("TRACE_LIVENESS", "1");
    let _ = std::fs::remove_file("/tmp/phase_transitions.tsv");
    let _ = std::fs::remove_file("/tmp/live_intervals.tsv");

    eprintln!("toffoli_profile: building circuit (pre-constprop, fanout disabled)...");
    let ops: Vec<Op> = build();
    eprintln!("toffoli_profile: build returned {} ops", ops.len());

    // ---- phase transitions ----
    let mut trans: Vec<(usize, String)> = Vec::new();
    for line in read_file("/tmp/phase_transitions.tsv").lines() {
        if line.starts_with("op_idx") || line.is_empty() {
            continue;
        }
        let mut it = line.split('\t');
        let idx: usize = it.next().unwrap().parse().unwrap();
        let phase = it.next().unwrap_or("").to_string();
        trans.push((idx, phase));
    }
    trans.sort_by_key(|t| t.0);
    let trans_idx: Vec<usize> = trans.iter().map(|t| t.0).collect();
    eprintln!("toffoli_profile: {} phase transitions", trans.len());

    // ---- walk ops, attribute CCX/CCZ to phase NAME (aggregated) ----
    struct PhaseAgg {
        ccx: u64,
        ccz: u64,
        ops: u64,
        occurrences: u64,
    }
    let mut by_phase: HashMap<String, PhaseAgg> = HashMap::new();
    // per-ancilla CCX-as-target count (uncompute-candidate signal)
    let mut ccx_target: HashMap<u64, u64> = HashMap::new();
    let mut total_ccx = 0u64;
    let mut total_ccz = 0u64;

    // count phase-name occurrences (number of transition entries per name)
    let mut occ: HashMap<String, u64> = HashMap::new();
    for (_, p) in &trans {
        *occ.entry(p.clone()).or_insert(0) += 1;
    }

    for (j, op) in ops.iter().enumerate() {
        let p = trans_idx.partition_point(|&x| x <= j);
        let phase = if p == 0 { "<pre>" } else { trans[p - 1].1.as_str() };
        let e = by_phase.entry(phase.to_string()).or_insert(PhaseAgg {
            ccx: 0,
            ccz: 0,
            ops: 0,
            occurrences: *occ.get(phase).unwrap_or(&0),
        });
        e.ops += 1;
        match op.kind {
            OperationType::CCX => {
                e.ccx += 1;
                total_ccx += 1;
                if op.q_target != NO_QUBIT && op.q_target.0 >= N_DATA {
                    *ccx_target.entry(op.q_target.0).or_insert(0) += 1;
                }
            }
            OperationType::CCZ => {
                e.ccz += 1;
                total_ccz += 1;
            }
            _ => {}
        }
    }

    eprintln!(
        "\n================ TOFFOLI PROFILE (emitted, pre-constprop) ================"
    );
    eprintln!(
        "total emitted CCX={}  CCZ={}  (scored metric is avg EXECUTED Toffoli ~1.36M; this is the static proxy)",
        total_ccx, total_ccz
    );
    let mut phases: Vec<(&String, &PhaseAgg)> = by_phase.iter().collect();
    phases.sort_by(|a, b| (b.1.ccx + b.1.ccz).cmp(&(a.1.ccx + a.1.ccz)));
    eprintln!("\ntop 30 phase TYPES by emitted CCX+CCZ (summed across all occurrences):");
    eprintln!(
        "{:>10} {:>10} {:>10} {:>8}  {:<10} {}",
        "CCX", "CCZ", "ops", "occurs", "ccx/occ", "phase"
    );
    for (name, a) in phases.iter().take(30) {
        let per = if a.occurrences > 0 {
            a.ccx / a.occurrences
        } else {
            a.ccx
        };
        eprintln!(
            "{:>10} {:>10} {:>10} {:>8}  {:<10} {}",
            a.ccx, a.ccz, a.ops, a.occurrences, per, name
        );
    }

    // ---- uncompute candidates: ancillae that are CCX targets many times within a
    // lifetime (compute + uncompute) => coherent uncompute that Hmr/measured-vent could
    // remove. Recycled ids aggregate across lifetimes, so this ranks by total. ----
    let mut cand: Vec<(u64, u64)> = ccx_target.into_iter().collect();
    cand.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("\ntop 25 ancilla ids by CCX-as-target count (coherent compute+uncompute; measured-vent candidates):");
    eprintln!("{:>8} {:>12}", "qid", "ccx_target");
    for (id, c) in cand.iter().take(25) {
        eprintln!("{:>8} {:>12}", id, c);
    }

    // ---- JSON ----
    println!("{{");
    println!("  \"analyzer\": \"toffoli_profile\",");
    println!(
        "  \"baseline\": {{ \"total_emitted_ccx\": {}, \"total_emitted_ccz\": {}, \"total_ops\": {} }},",
        total_ccx, total_ccz, ops.len()
    );
    println!("  \"top_phases\": [");
    for (i, (name, a)) in phases.iter().take(15).enumerate() {
        let comma = if i < 14 && i + 1 < phases.len().min(15) {
            ","
        } else {
            ""
        };
        println!(
            "    {{ \"phase\": \"{}\", \"emitted_ccx\": {}, \"emitted_ccz\": {}, \"occurrences\": {} }}{}",
            name, a.ccx, a.ccz, a.occurrences, comma
        );
    }
    println!("  ]");
    println!("}}");
}
