// missed_fold_v2 — build ONCE, op-loop over a LARGE diverse input sample in PARALLEL,
// report the missed-fold count at growing sample sizes (the collapse curve).
//
// A CCX whose quantum control is empirically CONSTANT (always-0 / always-1) across the
// sample is a NOMINATED missed fold. N=1 (9024 shots) is a loose upper bound dominated by
// data-dependent rarely-firing controls; the count COLLAPSES as the sample grows. The decay
// rate tells us how many are plausibly *provably* constant (value-exact foldable) vs
// coincidental. Inputs are decoupled from the FS nonce (we only need diverse valid
// (target,offset) pairs for a constancy nomination, not eval-exact shots).
//
// env: SAMPLE=180480 (default, multiple of 64), CONSTPROP_MAX_ITERS honored by build().
use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, Op, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build;
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{
    digest::{ExtendableOutput, Update, XofReader},
    Shake256,
};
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

#[derive(Clone, Copy)]
struct St { c1_and: u64, c1_or: u64, c2_and: u64, c2_or: u64 }
impl St {
    #[inline] fn new() -> Self { St { c1_and: u64::MAX, c1_or: 0, c2_and: u64::MAX, c2_or: 0 } }
    #[inline] fn merge(&mut self, o: &St) {
        self.c1_and &= o.c1_and; self.c1_or |= o.c1_or; self.c2_and &= o.c2_and; self.c2_or |= o.c2_or;
    }
}

// deterministic diverse valid (target, offset) for global shot index i
fn gen_one(curve: &WeierstrassEllipticCurve, i: u64) -> ((U256, U256), (U256, U256)) {
    let mut ctr = 0u64;
    loop {
        let mut h = Shake256::default();
        h.update(b"mf-input-v2"); h.update(&i.to_le_bytes()); h.update(&ctr.to_le_bytes());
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
    let sample = (sample / BATCH) * BATCH; // multiple of 64
    let total_batches = sample / BATCH;
    let curve = secp();

    // ---- build ONCE ----
    std::env::set_var("DIALOG_TAIL_NONCE", "7000001200");
    let ops = build();
    let total_ops = ops.len();
    let total_ccx = ops.iter().filter(|o| o.kind == OperationType::CCX).count();
    let mut ccx_op_index: Vec<usize> = Vec::with_capacity(total_ccx);
    for (oi, op) in ops.iter().enumerate() { if op.kind == OperationType::CCX { ccx_op_index.push(oi); } }
    eprintln!("built once: ops={} ccx={} sample={} batches={}", total_ops, total_ccx, sample, total_batches);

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

    // ---- op-loop: process a batch-range on one thread, return merged St[total_ccx] ----
    let regs = &regs; let ops = &ops;
    let run_range = |b_lo: usize, b_hi: usize| -> Vec<St> {
        let mut acc = vec![St::new(); total_ccx];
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
            // independent RNG substream per batch (for Hmr/R measurement outcomes)
            let mut rng = { let mut h = Shake256::default(); h.update(b"mf-rng-v2"); h.update(&(b as u64).to_le_bytes()); h.finalize_xof() };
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
                        let s = &mut acc[ccx_slot];
                        s.c1_and &= q1; s.c2_and &= q2; s.c1_or |= q1; s.c2_or |= q2; // full batch => live=MAX
                        ccx_slot += 1;
                        qubits[op.q_target.0 as usize] ^= cond & q1 & q2;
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

    // ---- run segments in parallel, snapshot the collapse curve at thresholds ----
    let count_missed = |st: &[St]| -> (usize, usize) {
        let mut z = 0usize; let mut o = 0usize;
        for s in st.iter() {
            let c1z = s.c1_or == 0; let c2z = s.c2_or == 0;
            let c1o = s.c1_and == u64::MAX; let c2o = s.c2_and == u64::MAX;
            if c1z || c2z { z += 1; } else if c1o || c2o { o += 1; }
        }
        (z, o)
    };
    let region_of = |op_idx: usize| -> &'static str {
        let f = op_idx as f64 / total_ops as f64;
        match f { x if x < 0.06 => "presub", x if x < 0.40 => "GCD-inverse", x if x < 0.45 => "add3x",
                  x if x < 0.62 => "square", x if x < 0.95 => "GCD-forward", _ => "final" }
    };

    // cumulative batch thresholds = 9024,27072,81216,180480 shots (capped to sample)
    let thr_shots = [9024usize, 27072, 81216, 180480];
    let mut running = vec![St::new(); total_ccx];
    let mut prev_b = 0usize;
    let k = ncpu().min(64);
    println!("================ collapse curve (build-once, parallel) ================");
    for &ts in thr_shots.iter() {
        let b_hi = (ts / BATCH).min(total_batches);
        if b_hi <= prev_b { continue; }
        // parallelize batches [prev_b, b_hi) across k threads
        let seg = b_hi - prev_b; let chunk = (seg + k - 1) / k;
        let partials: Vec<Vec<St>> = thread::scope(|sc| {
            let mut handles = Vec::new();
            let mut lo = prev_b;
            while lo < b_hi { let hi = (lo + chunk).min(b_hi); handles.push(sc.spawn(move || run_range(lo, hi))); lo = hi; }
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for p in &partials { for k2 in 0..total_ccx { running[k2].merge(&p[k2]); } }
        prev_b = b_hi;
        let (z, o) = count_missed(&running);
        println!("shots={:>7}  missed={:>6}  (always0={:>6} always1={:>5})", b_hi * BATCH, z + o, z, o);
    }

    // final per-region breakdown at the largest sample
    use std::collections::BTreeMap;
    let mut by_region: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
    for k2 in 0..total_ccx {
        let s = &running[k2];
        let c1z = s.c1_or == 0; let c2z = s.c2_or == 0; let c1o = s.c1_and == u64::MAX; let c2o = s.c2_and == u64::MAX;
        let reg = region_of(ccx_op_index[k2]);
        let e = by_region.entry(reg).or_insert((0, 0));
        if c1z || c2z { e.0 += 1; } else if c1o || c2o { e.1 += 1; }
    }
    println!("  by region (always0, always1):");
    for (r, (z, o)) in &by_region { println!("    {:14} z={:6} o={:6}", r, z, o); }
    println!("baseline_total_ops={} baseline_CCX={}", total_ops, total_ccx);
}
