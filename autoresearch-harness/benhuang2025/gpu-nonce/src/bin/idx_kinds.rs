// idx_kinds — classify what op kinds the shipped dead .idx indices land on, in the
// drop-dead-OFF full stream. Clarifies whether the 299 non-CCX shipped indices are Swaps
// (Fredkin/cswap, Toffoli-charged) or genuine index drift.
use quantum_ecc::circuit::OperationType;
use quantum_ecc::point_add::build;
use std::collections::BTreeMap;

fn main() {
    std::env::set_var("DROP_DEAD_ROBUST_DISABLE", "1");
    std::env::set_var("DIALOG_TAIL_NONCE", "7000001200");
    let ops = build();
    let idx_path = std::env::var("DROP_DEAD_IDX_FILE")
        .unwrap_or_else(|_| "src/point_add/dead_coord3x_sched_notc.idx".to_string());
    let txt = std::fs::read_to_string(&idx_path).expect("idx");
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut oob = 0usize; let mut total = 0usize;
    for l in txt.lines() {
        let t = l.trim();
        if t.is_empty() || t.starts_with("idx") { continue; }
        let i: usize = match t.split('\t').next().unwrap_or(t).parse() { Ok(v) => v, Err(_) => continue };
        total += 1;
        if i >= ops.len() { oob += 1; continue; }
        *by_kind.entry(format!("{:?}", ops[i].kind)).or_insert(0) += 1;
    }
    println!("total_idx={} out_of_bounds={} ops_len={}", total, oob, ops.len());
    for (k, c) in &by_kind { println!("  {:16} {}", k, c); }
}
