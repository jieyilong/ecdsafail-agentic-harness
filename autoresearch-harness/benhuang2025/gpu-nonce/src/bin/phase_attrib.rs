// phase_attrib.rs — per-region phase-failure attribution (CPU, bit-identical to eval_circuit phase).
//
// For each nonce:
//   - build_builder() with DIALOG_TAIL_NONCE=N  -> ops (incl. 96-op nonce tail) + phase_transitions
//   - derive 9024 Fiat-Shamir shots (t=k1 G, o=k2 G, e = t (+) o), skipping degenerate
//   - bit-sliced op-loop (64 shots/u64) tracking the GLOBAL phase parity EXACTLY as src/sim.rs,
//     AND a per-circuit-region phase delta (XOR of that region's phase-gate contributions).
//   - a shot is phase-FAIL iff its final phase bit == 1 (this is exactly eval_circuit's check).
//   - attribute: for each region r, count failing shots with region_delta[r]==1 (fail_set) and
//     clean (live, non-failing) shots with region_delta[r]==1 (clean_set). The causal signal is
//     EXCESS = fail_rate - clean_rate: a region whose off-support residual DRIVES failures has
//     fail_rate ~ 1, clean_rate ~ 0 (excess ~ +1); a region that always cancels has both ~0;
//     a region uncorrelated with failure has fail_rate ~ clean_rate (excess ~ 0).
//
// Verdict: CONCENTRATED (few regions carry excess ~ +1) vs SPREAD (many tiny positive excess).
//
// env: NONCES=comma,sep  OR  START=.. COUNT=..   (default START=1 COUNT=20)
// Output: human summary on stderr; machine-readable ATTRIB/TOTALS/NONCE lines on stdout for aggregation.

use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build_builder;
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{
    digest::{ExtendableOutput, Update, XofReader},
    Shake256,
};
use std::collections::HashMap;

const NUM_TESTS: usize = 9024;
const BATCH: usize = 64;

fn secp() -> WeierstrassEllipticCurve {
    WeierstrassEllipticCurve {
        modulus: U256::from_str_radix(
            "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F",
            16,
        )
        .unwrap(),
        a: U256::from(0),
        b: U256::from(7),
        gx: U256::from_str_radix(
            "79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798",
            16,
        )
        .unwrap(),
        gy: U256::from_str_radix(
            "483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8",
            16,
        )
        .unwrap(),
        order: U256::from_str_radix(
            "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141",
            16,
        )
        .unwrap(),
    }
}

fn fs_seed(ops: &[quantum_ecc::circuit::Op]) -> sha3::Shake256Reader {
    let mut h = Shake256::default();
    h.update(b"quantum_ecc-fiat-shamir-v2");
    h.update(&(ops.len() as u64).to_le_bytes());
    for op in ops {
        h.update(&[op.kind as u8]);
        h.update(&op.q_control2.0.to_le_bytes());
        h.update(&op.q_control1.0.to_le_bytes());
        h.update(&op.q_target.0.to_le_bytes());
        h.update(&op.c_target.0.to_le_bytes());
        h.update(&op.c_condition.0.to_le_bytes());
        h.update(&op.r_target.0.to_le_bytes());
    }
    h.finalize_xof()
}

fn main() {
    let nonces: Vec<u64> = if let Ok(s) = std::env::var("NONCES") {
        s.split(',').filter_map(|x| x.trim().parse().ok()).collect()
    } else {
        let start: u64 = std::env::var("START").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
        let count: u64 = std::env::var("COUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(20);
        (start..start + count).collect()
    };
    eprintln!("phase_attrib over {} nonces", nonces.len());

    let curve = secp();

    // GCD-set partition: a region is in the "GCD-walk replayable" set iff its name
    // contains any of these substrings. Used to model a GCD-walk-only phase prefilter.
    let gcd_substrs: Vec<String> = std::env::var("GCD_SUBSTR")
        .unwrap_or_else(|_| "tobitvector".to_string())
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    eprintln!("GCD-set substrings: {:?}", gcd_substrs);
    // derisk: if set, Hmr/R contribute ZERO phase (but still consume xof + zero the qubit,
    // so the classical state stays bit-identical). Lets us test whether the GCD-walk phase
    // failures are coherent-CZ (deterministic, analytically replayable) or Hmr-rng-driven.
    let hmr_phase_off = std::env::var("HMR_PHASE_OFF").is_ok();
    if hmr_phase_off {
        eprintln!("HMR_PHASE_OFF: Hmr/R phase contributions disabled");
    }

    // global accumulators keyed by region name id
    let mut name_to_id: HashMap<&'static str, usize> = HashMap::new();
    let mut name_list: Vec<&'static str> = Vec::new();
    let mut set_on_fail: Vec<u64> = Vec::new();
    let mut set_on_clean: Vec<u64> = Vec::new();
    let mut gcd_member: Vec<bool> = Vec::new();
    let mut fail_total: u64 = 0;
    let mut clean_total: u64 = 0;
    // GCD-walk-only prefilter confusion (shot-level)
    let mut fail_caught: u64 = 0; // phase_full=1 & phase_gcd=1  (correctly flagged dirty)
    let mut fail_missed: u64 = 0; // phase_full=1 & phase_gcd=0  (missed; op-loop must catch)
    let mut false_reject: u64 = 0; // phase_full=0 & phase_gcd=1  (FATAL: rejects a clean shot)
    // island-level
    let mut isl_dirty: u64 = 0;
    let mut isl_caught: u64 = 0;
    let mut isl_false_reject: u64 = 0;
    // per-TRANSITION (region,step) attribution — finer than region. The op stream
    // (body) is identical across nonces, so transition index is stable.
    let site_level = std::env::var("SITE_LEVEL").is_ok();
    let mut site_label: Vec<String> = Vec::new(); // "<name>#<occurrence>"
    let mut site_opstart: Vec<usize> = Vec::new();
    let mut site_fail: Vec<u64> = Vec::new();
    let mut site_clean: Vec<u64> = Vec::new();

    let gcd_substrs_ref = &gcd_substrs;
    let mut get_or_add = |nm: &'static str,
                          nl: &mut Vec<&'static str>,
                          map: &mut HashMap<&'static str, usize>,
                          sf: &mut Vec<u64>,
                          sc: &mut Vec<u64>,
                          gm: &mut Vec<bool>|
     -> usize {
        if let Some(&id) = map.get(nm) {
            id
        } else {
            let id = nl.len();
            map.insert(nm, id);
            nl.push(nm);
            sf.push(0);
            sc.push(0);
            gm.push(gcd_substrs_ref.iter().any(|s| nm.contains(s.as_str())));
            id
        }
    };

    for &nonce in &nonces {
        std::env::set_var("DIALOG_TAIL_NONCE", nonce.to_string());
        let builder = build_builder();
        let ops = &builder.ops;
        let trans = &builder.phase_transitions; // (start_op_idx, name), monotonically appended

        // region boundary arrays, guaranteeing a start at op 0
        let pre_id = get_or_add("<preamble>", &mut name_list, &mut name_to_id, &mut set_on_fail, &mut set_on_clean, &mut gcd_member);
        let mut tstart: Vec<usize> = Vec::with_capacity(trans.len() + 1);
        let mut trid: Vec<usize> = Vec::with_capacity(trans.len() + 1);
        if trans.is_empty() || trans[0].0 > 0 {
            tstart.push(0);
            trid.push(pre_id);
        }
        for &(s, nm) in trans.iter() {
            let id = get_or_add(nm, &mut name_list, &mut name_to_id, &mut set_on_fail, &mut set_on_clean, &mut gcd_member);
            tstart.push(s);
            trid.push(id);
        }
        // per-transition site arrays (init once; op stream is stable across nonces)
        if site_level && site_fail.is_empty() {
            let mut occ: HashMap<&'static str, usize> = HashMap::new();
            for ti in 0..tstart.len() {
                let nm = name_list[trid[ti]];
                let k = occ.entry(nm).or_insert(0);
                site_label.push(format!("{}#{}", nm, *k));
                *k += 1;
                site_opstart.push(tstart[ti]);
            }
            site_fail = vec![0u64; tstart.len()];
            site_clean = vec![0u64; tstart.len()];
        }

        let (num_qubits, num_bits, num_regs, regs) = analyze_ops(ops.iter());
        assert_eq!(num_regs, 4, "expected 4 registers");
        let num_qubits = num_qubits as usize;
        let num_bits = num_bits as usize;

        // derive 9024 shots
        let mut xof = fs_seed(ops);
        let mut targets = Vec::with_capacity(NUM_TESTS);
        let mut offsets = Vec::with_capacity(NUM_TESTS);
        let mut expected = Vec::with_capacity(NUM_TESTS);
        for _ in 0..NUM_TESTS {
            let mut rb = [[0u8; 32]; 2];
            xof.read(&mut rb[0]);
            xof.read(&mut rb[1]);
            let k1 = U256::from_le_bytes(rb[0]);
            let k2v = U256::from_le_bytes(rb[1]);
            let t = curve.mul(curve.gx, curve.gy, k1);
            let o = curve.mul(curve.gx, curve.gy, k2v);
            if t.0 == o.0 {
                continue;
            }
            if t.0.is_zero() && t.1.is_zero() {
                continue;
            }
            if o.0.is_zero() && o.1.is_zero() {
                continue;
            }
            let e = curve.add(t.0, t.1, o.0, o.1);
            targets.push(t);
            offsets.push(o);
            expected.push(e);
        }
        let n = targets.len();
        let num_batches = (n + BATCH - 1) / BATCH;

        let set_reg = |qubits: &mut [u64], bits: &mut [u64], reg: &[QubitOrBit], val: U256, shot: usize| {
            for (i, item) in reg.iter().enumerate() {
                let bv = val.bit(i);
                match item {
                    QubitOrBit::Qubit(id) => {
                        if bv {
                            qubits[id.0 as usize] |= 1u64 << shot;
                        } else {
                            qubits[id.0 as usize] &= !(1u64 << shot);
                        }
                    }
                    QubitOrBit::Bit(id) => {
                        if bv {
                            bits[id.0 as usize] |= 1u64 << shot;
                        } else {
                            bits[id.0 as usize] &= !(1u64 << shot);
                        }
                    }
                }
            }
        };

        let n_regions = name_list.len();
        let mut qubits = vec![0u64; num_qubits];
        let mut bits = vec![0u64; num_bits];
        let mut region_delta = vec![0u64; n_regions];
        let mut trans_delta = vec![0u64; tstart.len()];
        let mut nonce_fail_shots: u64 = 0;
        let mut nonce_fail_batches: u64 = 0;
        let mut nonce_gcdflag = false;

        for batch in 0..num_batches {
            let bs2 = BATCH.min(n - batch * BATCH);
            for e in qubits.iter_mut() {
                *e = 0;
            }
            for e in bits.iter_mut() {
                *e = 0;
            }
            for e in region_delta.iter_mut() {
                *e = 0;
            }
            if site_level {
                for e in trans_delta.iter_mut() {
                    *e = 0;
                }
            }
            for shot in 0..bs2 {
                let i = batch * BATCH + shot;
                set_reg(&mut qubits, &mut bits, &regs[0], targets[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[1], targets[i].1, shot);
                set_reg(&mut qubits, &mut bits, &regs[2], offsets[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[3], offsets[i].1, shot);
            }

            let mut phase: u64 = 0;
            let mut cond_stack: Vec<u64> = Vec::new();
            let mut base_cond: u64 = u64::MAX;
            let mut ti: usize = 0;

            for (oi, op) in ops.iter().enumerate() {
                while ti + 1 < tstart.len() && tstart[ti + 1] <= oi {
                    ti += 1;
                }
                let rid = trid[ti];

                let mut cond = base_cond;
                if op.c_condition != NO_BIT {
                    cond &= bits[op.c_condition.0 as usize];
                }
                let mut pc: u64 = 0;
                match op.kind {
                    OperationType::CCX => {
                        let v = cond & qubits[op.q_control1.0 as usize] & qubits[op.q_control2.0 as usize];
                        qubits[op.q_target.0 as usize] ^= v;
                    }
                    OperationType::CX => {
                        let v = cond & qubits[op.q_control1.0 as usize];
                        qubits[op.q_target.0 as usize] ^= v;
                    }
                    OperationType::Swap => {
                        let mut a = qubits[op.q_control1.0 as usize];
                        let mut b = qubits[op.q_target.0 as usize];
                        a ^= b;
                        b ^= cond & a;
                        a ^= b;
                        qubits[op.q_control1.0 as usize] = a;
                        qubits[op.q_target.0 as usize] = b;
                    }
                    OperationType::X => {
                        qubits[op.q_target.0 as usize] ^= cond;
                    }
                    OperationType::CCZ => {
                        pc = cond
                            & qubits[op.q_target.0 as usize]
                            & qubits[op.q_control1.0 as usize]
                            & qubits[op.q_control2.0 as usize];
                    }
                    OperationType::CZ => {
                        pc = cond & qubits[op.q_target.0 as usize] & qubits[op.q_control1.0 as usize];
                    }
                    OperationType::Z => {
                        pc = cond & qubits[op.q_target.0 as usize];
                    }
                    OperationType::Neg => {
                        pc = cond;
                    }
                    OperationType::Hmr => {
                        let mut buf = [0u8; 8];
                        xof.read(&mut buf);
                        let rng = u64::from_le_bytes(buf);
                        let ct = op.c_target.0 as usize;
                        let qt = qubits[op.q_target.0 as usize];
                        bits[ct] &= !cond;
                        bits[ct] ^= rng & cond;
                        pc = if hmr_phase_off { 0 } else { qt & rng & cond };
                        qubits[op.q_target.0 as usize] &= !cond;
                    }
                    OperationType::R => {
                        let mut buf = [0u8; 8];
                        xof.read(&mut buf);
                        let rng = u64::from_le_bytes(buf);
                        let qt = qubits[op.q_target.0 as usize];
                        pc = if hmr_phase_off { 0 } else { qt & rng & cond };
                        qubits[op.q_target.0 as usize] &= !cond;
                    }
                    OperationType::BitInvert => {
                        bits[op.c_target.0 as usize] ^= cond;
                    }
                    OperationType::BitStore0 => {
                        bits[op.c_target.0 as usize] &= !cond;
                    }
                    OperationType::BitStore1 => {
                        bits[op.c_target.0 as usize] |= cond;
                    }
                    OperationType::AppendToRegister
                    | OperationType::Register
                    | OperationType::DebugPrint => {}
                    OperationType::PushCondition => {
                        cond_stack.push(base_cond);
                        base_cond &= bits[op.c_condition.0 as usize];
                    }
                    OperationType::PopCondition => {
                        if let Some(v) = cond_stack.pop() {
                            base_cond = v;
                        }
                    }
                }
                if pc != 0 {
                    phase ^= pc;
                    region_delta[rid] ^= pc;
                    if site_level {
                        trans_delta[ti] ^= pc;
                    }
                }
            }

            let cond_mask: u64 = if bs2 >= 64 { u64::MAX } else { (1u64 << bs2) - 1 };
            let fail = phase & cond_mask;
            let clean = cond_mask & !fail;
            if fail != 0 {
                nonce_fail_batches += 1;
            }
            nonce_fail_shots += fail.count_ones() as u64;
            fail_total += fail.count_ones() as u64;
            clean_total += clean.count_ones() as u64;
            for r in 0..n_regions {
                let d = region_delta[r];
                if d != 0 {
                    set_on_fail[r] += (d & fail).count_ones() as u64;
                    set_on_clean[r] += (d & clean).count_ones() as u64;
                }
            }
            if site_level {
                for ti2 in 0..trans_delta.len() {
                    let d = trans_delta[ti2];
                    if d != 0 {
                        site_fail[ti2] += (d & fail).count_ones() as u64;
                        site_clean[ti2] += (d & clean).count_ones() as u64;
                    }
                }
            }
            // GCD-walk-only prefilter model: phase_gcd = XOR of GCD-set region deltas
            let mut phase_gcd: u64 = 0;
            for r in 0..n_regions {
                if gcd_member[r] {
                    phase_gcd ^= region_delta[r];
                }
            }
            phase_gcd &= cond_mask;
            if phase_gcd != 0 {
                nonce_gcdflag = true;
            }
            fail_caught += (fail & phase_gcd).count_ones() as u64;
            fail_missed += (fail & !phase_gcd & cond_mask).count_ones() as u64;
            false_reject += (clean & phase_gcd).count_ones() as u64;
        }

        eprintln!(
            "nonce {} : fail_shots={} fail_batches={}/{}",
            nonce, nonce_fail_shots, nonce_fail_batches, num_batches
        );
        println!("NONCE\t{}\t{}\t{}", nonce, nonce_fail_shots, nonce_fail_batches);
        if nonce_fail_shots > 0 {
            isl_dirty += 1;
            if nonce_gcdflag {
                isl_caught += 1;
            }
        }
        if nonce_gcdflag && nonce_fail_shots == 0 {
            isl_false_reject += 1;
        }
    }

    // ---- machine-readable per-region tallies (for cross-process aggregation) ----
    for r in 0..name_list.len() {
        if set_on_fail[r] == 0 && set_on_clean[r] == 0 {
            continue;
        }
        println!("ATTRIB\t{}\t{}\t{}", name_list[r], set_on_fail[r], set_on_clean[r]);
    }
    println!("TOTALS\t{}\t{}\t{}", fail_total, clean_total, nonces.len());
    // GCD-walk-only prefilter confusion (shot-level) + island-level
    println!("GCDSET\t{}\t{}\t{}", fail_caught, fail_missed, false_reject);
    println!("ISLAND\t{}\t{}\t{}\t{}", isl_dirty, isl_caught, isl_false_reject, nonces.len());
    if site_level {
        // machine-readable per-(region,step) site tallies for cross-process aggregation
        for i in 0..site_label.len() {
            if site_fail[i] == 0 && site_clean[i] == 0 {
                continue;
            }
            println!("SITE\t{}\t{}\t{}\t{}", site_label[i], site_opstart[i], site_fail[i], site_clean[i]);
        }
    }
    eprintln!("--- GCD-walk-only prefilter (set={:?}) ---", gcd_substrs);
    eprintln!(
        "shot-level: fail_caught={} fail_missed={} FALSE_REJECT={}  (of {} fail / {} clean shots)",
        fail_caught, fail_missed, false_reject, fail_total, clean_total
    );
    eprintln!(
        "island-level: dirty={} caught={} FALSE_REJECT_islands={}  / {} nonces",
        isl_dirty, isl_caught, isl_false_reject, nonces.len()
    );

    // ---- human summary ----
    eprintln!("=== PHASE ATTRIBUTION SUMMARY (this process) ===");
    eprintln!(
        "nonces={} fail_shots_total={} clean_shots_total={} lambda/nonce={:.2}",
        nonces.len(),
        fail_total,
        clean_total,
        fail_total as f64 / nonces.len().max(1) as f64
    );
    let mut idx: Vec<usize> = (0..name_list.len()).collect();
    idx.sort_by(|&a, &b| {
        let ea = set_on_fail[a] as f64 / fail_total.max(1) as f64
            - set_on_clean[a] as f64 / clean_total.max(1) as f64;
        let eb = set_on_fail[b] as f64 / fail_total.max(1) as f64
            - set_on_clean[b] as f64 / clean_total.max(1) as f64;
        eb.partial_cmp(&ea).unwrap()
    });
    eprintln!(
        "{:<54} {:>10} {:>9} {:>10} {:>9} {:>9}",
        "region", "fail_set", "fail_r", "clean_set", "clean_r", "EXCESS"
    );
    for &r in idx.iter().take(25) {
        let fr = set_on_fail[r] as f64 / fail_total.max(1) as f64;
        let cr = set_on_clean[r] as f64 / clean_total.max(1) as f64;
        if set_on_fail[r] == 0 && set_on_clean[r] == 0 {
            continue;
        }
        eprintln!(
            "{:<54} {:>10} {:>9.3} {:>10} {:>9.3} {:>+9.3}",
            name_list[r], set_on_fail[r], fr, set_on_clean[r], cr, fr - cr
        );
    }
}
