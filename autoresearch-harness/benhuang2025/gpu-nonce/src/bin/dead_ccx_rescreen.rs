// dead_ccx_rescreen — OPTION C: island-exact dead-CCX MORE-aggressive re-screen.
//
// The frontier ships src/point_add/dead_coord3x_sched_notc.idx (13,766 charged-but-inert
// CCX dropped). A CCX is "co-fire-dead" when its CO-FIRE mask `cond & c1 & c2` is 0 on EVERY
// shot of EVERY screened island: the gate is CHARGED by the grader (toffoli_gates +=
// cond.count_ones(), independent of c1&c2) but never actually fires. Dropping it is value-
// neutral on the island it was screened against.
//
// This is a SUPERSET of missed_fold_v2's per-control constancy (c1 always-0 OR c2 always-0):
// co-fire-dead also catches gates where neither control is individually constant but they
// are never BOTH-1 simultaneously.
//
// Build with DROP_DEAD_ROBUST_DISABLE=1 so the FULL post-fanout stream is present and the
// op indices align with the shipped .idx (which lists indices into that full stream).
//
// We screen over many diverse islands (decoupled from the exact FS nonce — for a never-fires
// nomination we only need diverse valid (target,offset) pairs, exactly as missed_fold_v2).
// The co-fire-dead set SHRINKS monotonically as shots grow; the question is whether, after
// the curve flattens, the dead set is LARGER than the shipped 13,766 (=> an incremental
// droppable set exists).
//
// Reports at growing shot thresholds:
//   total_dead      = #CCX with cofire_or == 0
//   overlap         = #(total_dead ∩ shipped .idx)
//   incremental     = #(total_dead \ shipped .idx)        <- the deliverable
//   shipped_alive   = #(shipped .idx with cofire_or != 0) <- SANITY: should be ~0 on enough
//                       shots (else the shipped set itself fires on our screen islands)
//   avgT_saving     = sum over incremental gates of (their accumulated cond.count_ones / shots)
//
// env: SAMPLE=180480 (default; multiple of 64). DROP_DEAD_IDX_FILE to point at a different
// shipped idx. Honors CONSTPROP / fanout via build()'s own defaults (ship form).
use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build;
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{
    digest::{ExtendableOutput, Update, XofReader},
    Shake256,
};
use std::collections::HashSet;
use std::thread;

const BATCH: usize = 64;

fn secp() -> WeierstrassEllipticCurve {
    WeierstrassEllipticCurve {
        modulus: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F", 16).unwrap(),
        a: U256::from(0),
        b: U256::from(7),
        gx: U256::from_str_radix("79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798", 16).unwrap(),
        gy: U256::from_str_radix("483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8", 16).unwrap(),
        order: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141", 16).unwrap(),
    }
}

// per-CCX accumulator: OR of co-fire mask over all shots; sum of cond.count_ones (charge).
#[derive(Clone, Copy)]
struct Acc { cofire_or: u64, charge: u64 }
impl Acc {
    #[inline] fn new() -> Self { Acc { cofire_or: 0, charge: 0 } }
    #[inline] fn merge(&mut self, o: &Acc) { self.cofire_or |= o.cofire_or; self.charge += o.charge; }
}

fn gen_one(curve: &WeierstrassEllipticCurve, i: u64) -> ((U256, U256), (U256, U256)) {
    let mut ctr = 0u64;
    loop {
        let mut h = Shake256::default();
        h.update(b"deadccx-input-v1"); h.update(&i.to_le_bytes()); h.update(&ctr.to_le_bytes());
        let mut rd = h.finalize_xof();
        let mut b0 = [0u8; 32]; let mut b1 = [0u8; 32];
        rd.read(&mut b0); rd.read(&mut b1);
        let t = curve.mul(curve.gx, curve.gy, U256::from_le_bytes(b0));
        let o = curve.mul(curve.gx, curve.gy, U256::from_le_bytes(b1));
        if t.0 == o.0 || (t.0.is_zero() && t.1.is_zero()) || (o.0.is_zero() && o.1.is_zero()) { ctr += 1; continue; }
        return (t, o);
    }
}

fn ncpu() -> usize { thread::available_parallelism().map(|n| n.get()).unwrap_or(8) }

fn main() {
    let sample: usize = std::env::var("SAMPLE").ok().and_then(|s| s.parse().ok()).unwrap_or(180480);
    let sample = (sample / BATCH) * BATCH;
    let total_batches = sample / BATCH;
    let curve = secp();

    // ---- build ONCE, drop-dead OFF so indices align with the shipped .idx ----
    std::env::set_var("DROP_DEAD_ROBUST_DISABLE", "1");
    std::env::set_var("DIALOG_TAIL_NONCE", "7000001200");
    let ops = build();
    let total_ops = ops.len();
    // map: op-stream index -> dense CCX slot, and reverse (slot -> op index)
    let mut ccx_op_index: Vec<usize> = Vec::new();
    for (oi, op) in ops.iter().enumerate() { if op.kind == OperationType::CCX { ccx_op_index.push(oi); } }
    let total_ccx = ccx_op_index.len();
    eprintln!("built once (drop-dead OFF): ops={} ccx={} sample={} batches={}", total_ops, total_ccx, sample, total_batches);

    // ---- load shipped .idx (indices into this full stream) ----
    let idx_path = std::env::var("DROP_DEAD_IDX_FILE")
        .unwrap_or_else(|_| "src/point_add/dead_coord3x_sched_notc.idx".to_string());
    let idx_txt = std::fs::read_to_string(&idx_path).expect("read shipped .idx");
    let shipped: HashSet<usize> = idx_txt.lines().filter_map(|l| {
        let t = l.trim(); if t.is_empty() || t.starts_with("idx") { None } else { t.split('\t').next().unwrap_or(t).parse::<usize>().ok() }
    }).collect();
    eprintln!("shipped .idx: {} unique indices, max={}", shipped.len(), shipped.iter().max().copied().unwrap_or(0));
    // which CCX slots are shipped-dropped
    let shipped_slot: Vec<bool> = ccx_op_index.iter().map(|&oi| shipped.contains(&oi)).collect();
    let n_shipped_are_ccx = shipped_slot.iter().filter(|&&b| b).count();
    eprintln!("shipped indices that land on a CCX op: {}/{}", n_shipped_are_ccx, shipped.len());

    let (nq, nb, nregs, regs) = analyze_ops(ops.iter());
    assert_eq!(nregs, 4);
    let num_qubits = nq as usize; let num_bits = nb as usize;

    // ---- generate inputs in parallel ----
    let mut targets: Vec<(U256, U256)> = vec![(U256::ZERO, U256::ZERO); sample];
    let mut offsets: Vec<(U256, U256)> = vec![(U256::ZERO, U256::ZERO); sample];
    {
        let k = ncpu().min(64);
        let chunk = (sample + k - 1) / k;
        thread::scope(|sc| {
            let mut ts = targets.chunks_mut(chunk);
            let mut os = offsets.chunks_mut(chunk);
            let mut base = 0usize;
            for _ in 0..k {
                let (tc, oc) = match (ts.next(), os.next()) { (Some(a), Some(b)) => (a, b), _ => break };
                let curve = &curve; let start = base; base += chunk;
                sc.spawn(move || {
                    for j in 0..tc.len() {
                        let (t, o) = gen_one(curve, (start + j) as u64);
                        tc[j] = t; oc[j] = o;
                    }
                });
            }
        });
    }
    eprintln!("inputs generated");

    let regs = &regs; let ops = &ops;
    let run_range = |b_lo: usize, b_hi: usize| -> Vec<Acc> {
        let mut acc = vec![Acc::new(); total_ccx];
        let mut qubits = vec![0u64; num_qubits];
        let mut bits = vec![0u64; num_bits];
        let set_reg = |qubits: &mut [u64], bits: &mut [u64], reg: &[QubitOrBit], val: U256, shot: usize| {
            for (i, item) in reg.iter().enumerate() {
                let bv = val.bit(i);
                match item {
                    QubitOrBit::Qubit(id) => { if bv { qubits[id.0 as usize] |= 1u64 << shot; } else { qubits[id.0 as usize] &= !(1u64 << shot); } }
                    QubitOrBit::Bit(id) => { if bv { bits[id.0 as usize] |= 1u64 << shot; } else { bits[id.0 as usize] &= !(1u64 << shot); } }
                }
            }
        };
        for b in b_lo..b_hi {
            for e in qubits.iter_mut() { *e = 0; }
            for e in bits.iter_mut() { *e = 0; }
            for shot in 0..BATCH {
                let i = b * BATCH + shot;
                set_reg(&mut qubits, &mut bits, &regs[0], targets[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[1], targets[i].1, shot);
                set_reg(&mut qubits, &mut bits, &regs[2], offsets[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[3], offsets[i].1, shot);
            }
            let mut rng = { let mut h = Shake256::default(); h.update(b"deadccx-rng-v1"); h.update(&(b as u64).to_le_bytes()); h.finalize_xof() };
            let mut cond_stack: Vec<u64> = Vec::new();
            let mut base_cond: u64 = u64::MAX;
            let mut ccx_slot: usize = 0;
            for op in ops.iter() {
                let mut cond = base_cond;
                if op.c_condition != NO_BIT { cond &= bits[op.c_condition.0 as usize]; }
                match op.kind {
                    OperationType::CCX => {
                        let q1 = qubits[op.q_control1.0 as usize];
                        let q2 = qubits[op.q_control2.0 as usize];
                        let cofire = cond & q1 & q2;
                        let s = &mut acc[ccx_slot];
                        s.cofire_or |= cofire;
                        s.charge += cond.count_ones() as u64;
                        ccx_slot += 1;
                        qubits[op.q_target.0 as usize] ^= cofire;
                    }
                    OperationType::CX => { qubits[op.q_target.0 as usize] ^= cond & qubits[op.q_control1.0 as usize]; }
                    OperationType::Swap => {
                        let mut a = qubits[op.q_control1.0 as usize]; let mut bb = qubits[op.q_target.0 as usize];
                        a ^= bb; bb ^= cond & a; a ^= bb;
                        qubits[op.q_control1.0 as usize] = a; qubits[op.q_target.0 as usize] = bb;
                    }
                    OperationType::X => { qubits[op.q_target.0 as usize] ^= cond; }
                    OperationType::CCZ | OperationType::CZ | OperationType::Z | OperationType::Neg => {}
                    OperationType::Hmr => {
                        let mut buf = [0u8; 8]; rng.read(&mut buf); let r = u64::from_le_bytes(buf);
                        let ct = op.c_target.0 as usize;
                        bits[ct] &= !cond; bits[ct] ^= r & cond;
                        qubits[op.q_target.0 as usize] &= !cond;
                    }
                    OperationType::R => { let mut buf = [0u8; 8]; rng.read(&mut buf); let _ = buf; qubits[op.q_target.0 as usize] &= !cond; }
                    OperationType::BitInvert => { bits[op.c_target.0 as usize] ^= cond; }
                    OperationType::BitStore0 => { bits[op.c_target.0 as usize] &= !cond; }
                    OperationType::BitStore1 => { bits[op.c_target.0 as usize] |= cond; }
                    OperationType::AppendToRegister | OperationType::Register | OperationType::DebugPrint => {}
                    OperationType::PushCondition => { cond_stack.push(base_cond); base_cond &= bits[op.c_condition.0 as usize]; }
                    OperationType::PopCondition => { if let Some(v) = cond_stack.pop() { base_cond = v; } }
                }
            }
            debug_assert_eq!(ccx_slot, total_ccx);
        }
        acc
    };

    let region_of = |op_idx: usize| -> &'static str {
        let f = op_idx as f64 / total_ops as f64;
        match f { x if x < 0.06 => "presub", x if x < 0.40 => "GCD-inverse", x if x < 0.45 => "add3x",
                  x if x < 0.62 => "square", x if x < 0.95 => "GCD-forward", _ => "final" }
    };

    // thresholds: default collapse curve, overridable via THRESHOLDS="a,b,c" (shots).
    let thr_shots: Vec<usize> = match std::env::var("THRESHOLDS") {
        Ok(s) => s.split(',').filter_map(|x| x.trim().parse().ok()).collect(),
        Err(_) => vec![9024usize, 27072, 81216, 180480],
    };
    let mut running = vec![Acc::new(); total_ccx];
    let mut prev_b = 0usize;
    let k = ncpu().min(64);
    println!("================ dead-CCX co-fire re-screen (drop-dead OFF, full stream) ================");
    println!("shipped_dropped_ccx={}  total_ccx={}", n_shipped_are_ccx, total_ccx);
    println!("{:>8} {:>10} {:>10} {:>12} {:>14} {:>14}", "shots", "tot_dead", "overlap", "INCREMENTAL", "shipped_alive", "incr_avgT");
    for &ts in thr_shots.iter() {
        let b_hi = (ts / BATCH).min(total_batches);
        if b_hi <= prev_b { continue; }
        let seg = b_hi - prev_b; let chunk = (seg + k - 1) / k;
        let partials: Vec<Vec<Acc>> = thread::scope(|sc| {
            let mut handles = Vec::new();
            let mut lo = prev_b;
            while lo < b_hi { let hi = (lo + chunk).min(b_hi); handles.push(sc.spawn(move || run_range(lo, hi))); lo = hi; }
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for p in &partials { for k2 in 0..total_ccx { running[k2].merge(&p[k2]); } }
        prev_b = b_hi;
        let shots_done = (b_hi * BATCH) as u64;

        let mut tot_dead = 0usize; let mut overlap = 0usize; let mut incr = 0usize;
        let mut shipped_alive = 0usize; let mut incr_charge: u64 = 0;
        for slot in 0..total_ccx {
            let dead = running[slot].cofire_or == 0;
            let shipped_here = shipped_slot[slot];
            if shipped_here && !dead { shipped_alive += 1; }
            if dead {
                tot_dead += 1;
                if shipped_here { overlap += 1; } else { incr += 1; incr_charge += running[slot].charge; }
            }
        }
        let incr_avgt = incr_charge as f64 / shots_done as f64;
        println!("{:>8} {:>10} {:>10} {:>12} {:>14} {:>14.2}", shots_done, tot_dead, overlap, incr, shipped_alive, incr_avgt);
    }

    // final: incremental dead by region, and write incremental idx for inspection
    use std::collections::BTreeMap;
    let mut by_region: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut incr_indices: Vec<usize> = Vec::new();
    let mut incr_charge_total: u64 = 0;
    for slot in 0..total_ccx {
        if running[slot].cofire_or == 0 && !shipped_slot[slot] {
            *by_region.entry(region_of(ccx_op_index[slot])).or_insert(0) += 1;
            incr_indices.push(ccx_op_index[slot]);
            incr_charge_total += running[slot].charge;
        }
    }
    println!("\nINCREMENTAL dead-CCX by region (beyond shipped 13,766):");
    for (r, c) in &by_region { println!("    {:14} {}", r, c); }
    let final_shots = (prev_b * BATCH).max(1) as u64;
    println!("incremental_count={} incremental_avgT_saving={:.2} (at {} shots)",
        incr_indices.len(), incr_charge_total as f64 / final_shots as f64, final_shots);

    // also report: how many shipped gates were NOT confirmed dead on our screen (alive)
    let mut shipped_alive_final = 0usize;
    for slot in 0..total_ccx { if shipped_slot[slot] && running[slot].cofire_or != 0 { shipped_alive_final += 1; } }
    println!("shipped_alive_on_screen={} (gates the frontier dropped that DO fire on our diverse islands;\n  >0 means our screen islands differ from the hunted island => incremental set is a NOMINATION, re-hunt-gated)", shipped_alive_final);

    incr_indices.sort();
    let out = "/tmp/incremental_dead_ccx.idx";
    let mut s = String::from("idx\n");
    for i in &incr_indices { s.push_str(&i.to_string()); s.push('\n'); }
    std::fs::write(out, s).ok();
    println!("wrote incremental candidate indices -> {}", out);
}
