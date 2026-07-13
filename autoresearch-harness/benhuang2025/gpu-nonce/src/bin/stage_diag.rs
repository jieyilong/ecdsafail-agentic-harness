// stage_diag — per-MISS-shot stage isolation. For each shot where the REAL op-loop
// diverges from affine but the filter ACCEPTS it (a MISS), sweep the 16 per-stage
// exact/trunc choices and record which trunc-stage combination reproduces the REAL
// (gx,gy). This pinpoints which stage's truncation model is incomplete WITHOUT
// reading mid-circuit qubits.
//
// env: NSTART(1), N(8), MAXSHOTS(9024).
use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build;
use quantum_ecc::point_add::trailmix_classical_filter::{check_point_add_escape, replay_stage_choice, TrailmixGcdFilterConfig};
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{digest::{ExtendableOutput, Update, XofReader}, Shake256};
use std::sync::{Arc, Mutex};
use std::thread;

const BATCH: usize = 64;
const NONCE_BITS: u64 = 48;
const TARGET_SHOTS: usize = 9024;

fn curve() -> WeierstrassEllipticCurve {
    WeierstrassEllipticCurve {
        modulus: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F", 16).unwrap(),
        a: U256::from(0u64), b: U256::from(7u64),
        gx: U256::from_str_radix("79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798", 16).unwrap(),
        gy: U256::from_str_radix("483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8", 16).unwrap(),
        order: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141", 16).unwrap(),
    }
}
fn ncpu() -> usize { thread::available_parallelism().map(|n| n.get()).unwrap_or(8) }

const STAGE_NAMES: [&str; 16] = [
    "EXACT(none)", "inv", "sq", "inv+sq", "fwd", "inv+fwd", "sq+fwd", "inv+sq+fwd",
    "coord", "inv+coord", "sq+coord", "inv+sq+coord", "fwd+coord", "inv+fwd+coord", "sq+fwd+coord", "ALL",
];

fn main() {
    let nstart: u64 = std::env::var("NSTART").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let nnonce: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
    let maxshots: usize = std::env::var("MAXSHOTS").ok().and_then(|s| s.parse().ok()).unwrap_or(TARGET_SHOTS);
    let cv = curve();

    std::env::set_var("DIALOG_TAIL_NONCE", "none");
    std::env::set_var("SINGLE_CCX_FANOUT_DISABLE", "1");
    eprintln!("build() ...");
    let ops = build();
    let total_ops = ops.len();
    let (nq, nb, nregs, regs) = analyze_ops(ops.iter());
    assert_eq!(nregs, 4);
    let num_qubits = nq as usize; let num_bits = nb as usize;
    let fcfg = TrailmixGcdFilterConfig::from_env();
    eprintln!("built: ops={} qubits={} bits={} iters={}", total_ops, num_qubits, num_bits, fcfg.active_iterations);

    let full_len = total_ops as u64 + 2 * NONCE_BITS;
    let mut sref = Shake256::default();
    Update::update(&mut sref, b"quantum_ecc-fiat-shamir-v2");
    Update::update(&mut sref, &full_len.to_le_bytes());
    for op in &ops {
        Update::update(&mut sref, &[op.kind as u8]);
        Update::update(&mut sref, &op.q_control2.0.to_le_bytes());
        Update::update(&mut sref, &op.q_control1.0.to_le_bytes());
        Update::update(&mut sref, &op.q_target.0.to_le_bytes());
        Update::update(&mut sref, &op.c_target.0.to_le_bytes());
        Update::update(&mut sref, &op.c_condition.0.to_le_bytes());
        Update::update(&mut sref, &op.r_target.0.to_le_bytes());
    }

    let gen_shots = |nonce: u64| -> (Vec<(U256, U256)>, Vec<(U256, U256)>, Vec<(U256, U256)>) {
        let mut h = sref.clone();
        for i in 0..NONCE_BITS {
            let q: u64 = if (nonce >> i) & 1 == 1 { 1 } else { 0 };
            for _ in 0..2 {
                Update::update(&mut h, &[OperationType::X as u8]);
                Update::update(&mut h, &u64::MAX.to_le_bytes());
                Update::update(&mut h, &u64::MAX.to_le_bytes());
                Update::update(&mut h, &q.to_le_bytes());
                Update::update(&mut h, &u64::MAX.to_le_bytes());
                Update::update(&mut h, &u64::MAX.to_le_bytes());
                Update::update(&mut h, &u64::MAX.to_le_bytes());
            }
        }
        let mut xof = h.finalize_xof();
        let mut rb = [[0u8; 32]; 2];
        let (mut tv, mut ov, mut ev) = (Vec::new(), Vec::new(), Vec::new());
        let mut produced = 0usize;
        for _ in 0..TARGET_SHOTS {
            if produced >= maxshots { break; }
            xof.read(&mut rb[0]); xof.read(&mut rb[1]);
            let k1 = U256::from_le_bytes(rb[0]); let k2 = U256::from_le_bytes(rb[1]);
            let t = cv.mul(cv.gx, cv.gy, k1); let o = cv.mul(cv.gx, cv.gy, k2);
            if t.0 == o.0 || (t.0.is_zero() && t.1.is_zero()) || (o.0.is_zero() && o.1.is_zero()) { continue; }
            let e = cv.add(t.0, t.1, o.0, o.1);
            tv.push(t); ov.push(o); ev.push(e); produced += 1;
        }
        (tv, ov, ev)
    };

    // shared histogram: for each MISS shot, find the minimal-weight choice that
    // reproduces (gx,gy). Tally by which stage(s).
    let hist = Arc::new(Mutex::new([0u64; 16]));
    let unexplained = Arc::new(Mutex::new(0u64));
    let total_miss = Arc::new(Mutex::new(0u64));
    let single_stage = Arc::new(Mutex::new([0u64; 4])); // inv, sq, fwd, coord exclusively
    let clean_total = Arc::new(Mutex::new(0u64));
    let clean_bad = Arc::new(Mutex::new(0u64));

    let regs = &regs; let ops = &ops; let fcfg = &fcfg;
    let run_range = |tv: &[(U256, U256)], ov: &[(U256, U256)], ev: &[(U256, U256)], b_lo: usize, b_hi: usize| {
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
        let read_reg = |qubits: &[u64], bits: &[u64], reg: &[QubitOrBit], shot: usize| -> U256 {
            let mut v = U256::ZERO;
            for (i, item) in reg.iter().enumerate() {
                let bit = match item {
                    QubitOrBit::Qubit(id) => (qubits[id.0 as usize] >> shot) & 1,
                    QubitOrBit::Bit(id) => (bits[id.0 as usize] >> shot) & 1,
                };
                if bit == 1 { v |= U256::from(1u64) << i; }
            }
            v
        };
        let mut lhist = [0u64; 16];
        let mut lunexp = 0u64;
        let mut lmiss = 0u64;
        let mut lsingle = [0u64; 4];
        let mut lclean = 0u64;
        let mut lclean_bad = 0u64;
        let nshots = tv.len();
        let popcount = |c: u8| -> u32 { c.count_ones() };
        for b in b_lo..b_hi {
            let lo = b * BATCH; if lo >= nshots { break; }
            let hi = (lo + BATCH).min(nshots);
            for e in qubits.iter_mut() { *e = 0; }
            for e in bits.iter_mut() { *e = 0; }
            for (shot, i) in (lo..hi).enumerate() {
                set_reg(&mut qubits, &mut bits, &regs[0], tv[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[1], tv[i].1, shot);
                set_reg(&mut qubits, &mut bits, &regs[2], ov[i].0, shot);
                set_reg(&mut qubits, &mut bits, &regs[3], ov[i].1, shot);
            }
            let mut rng = { let mut hh = Shake256::default(); hh.update(b"gt-rng"); hh.update(&(b as u64).to_le_bytes()); hh.finalize_xof() };
            let mut cond_stack: Vec<u64> = Vec::new();
            let mut base_cond: u64 = u64::MAX;
            for op in ops.iter() {
                let mut cond = base_cond;
                if op.c_condition != NO_BIT { cond &= bits[op.c_condition.0 as usize]; }
                match op.kind {
                    OperationType::CCX => { qubits[op.q_target.0 as usize] ^= cond & qubits[op.q_control1.0 as usize] & qubits[op.q_control2.0 as usize]; }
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
                        let ct = op.c_target.0 as usize; bits[ct] &= !cond; bits[ct] ^= r & cond;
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
            for (shot, i) in (lo..hi).enumerate() {
                let gx = read_reg(&qubits, &bits, &regs[0], shot);
                let gy = read_reg(&qubits, &bits, &regs[1], shot);
                let real_hard = gx != ev[i].0 || gy != ev[i].1;
                // sanity: on CLEAN shots, does my ALL-trunc replay reproduce affine?
                if !real_hard {
                    let (rx, ry, _) = replay_stage_choice(tv[i].0, tv[i].1, ov[i].0, ov[i].1, 15, fcfg);
                    if rx != ev[i].0 || ry != ev[i].1 { lclean_bad += 1; }
                    lclean += 1;
                    continue;
                }
                let filt_hard = check_point_add_escape(tv[i].0, tv[i].1, ov[i].0, ov[i].1, fcfg);
                if filt_hard { continue; } // only MISSES
                lmiss += 1;
                // sweep the 16 choices; find the minimal-popcount choice reproducing (gx,gy).
                let mut best: Option<u8> = None;
                for choice in 0u8..16 {
                    let (rx, ry, _) = replay_stage_choice(tv[i].0, tv[i].1, ov[i].0, ov[i].1, choice, fcfg);
                    if rx == gx && ry == gy {
                        match best {
                            None => best = Some(choice),
                            Some(bc) => if popcount(choice) < popcount(bc) { best = Some(choice); },
                        }
                    }
                }
                match best {
                    Some(c) => {
                        lhist[c as usize] += 1;
                        // record single-stage exclusivity
                        match c { 1 => lsingle[0]+=1, 2 => lsingle[1]+=1, 4 => lsingle[2]+=1, 8 => lsingle[3]+=1, _=>{} }
                    }
                    None => lunexp += 1,
                }
            }
        }
        (lhist, lunexp, lmiss, lsingle, lclean, lclean_bad)
    };

    let k = ncpu().min(64);
    for ni in 0..nnonce {
        let nonce = nstart + ni as u64;
        let (tv, ov, ev) = gen_shots(nonce);
        let nshots = tv.len();
        let nbatches = (nshots + BATCH - 1) / BATCH;
        let chunk = (nbatches + k - 1) / k;
        let (lh, lu, lm, ls, lc, lcb): ([u64;16], u64, u64, [u64;4], u64, u64) = thread::scope(|sc| {
            let (tv, ov, ev) = (&tv, &ov, &ev);
            let mut handles = Vec::new();
            let mut lo = 0usize;
            while lo < nbatches { let hi = (lo + chunk).min(nbatches); handles.push(sc.spawn(move || run_range(tv, ov, ev, lo, hi))); lo = hi; }
            handles.into_iter().map(|h| h.join().unwrap()).fold(([0u64;16],0,0,[0u64;4],0,0), |a, b| {
                let mut h=a.0; for j in 0..16 { h[j]+=b.0[j]; }
                let mut s=a.3; for j in 0..4 { s[j]+=b.3[j]; }
                (h, a.1+b.1, a.2+b.2, s, a.4+b.4, a.5+b.5)
            })
        });
        { let mut g = hist.lock().unwrap(); for j in 0..16 { g[j]+=lh[j]; } }
        { *unexplained.lock().unwrap() += lu; }
        { *total_miss.lock().unwrap() += lm; }
        { let mut g = single_stage.lock().unwrap(); for j in 0..4 { g[j]+=ls[j]; } }
        { *clean_total.lock().unwrap() += lc; }
        { *clean_bad.lock().unwrap() += lcb; }
        eprintln!("nonce {} done: miss={} unexplained={} clean={} clean_replay_bad={}", nonce, lm, lu, lc, lcb);
    }

    let g = hist.lock().unwrap();
    let tm = *total_miss.lock().unwrap();
    let un = *unexplained.lock().unwrap();
    let ss = single_stage.lock().unwrap();
    println!("==== STAGE DIAGNOSIS over {} nonces ====", nnonce);
    println!("CLEAN shots = {}, my ALL-trunc replay WRONG on clean = {}", *clean_total.lock().unwrap(), *clean_bad.lock().unwrap());
    println!("total MISSES = {}", tm);
    println!("UNEXPLAINED (no choice reproduces real) = {}", un);
    println!("-- minimal-weight choice that reproduces real (gx,gy):");
    for j in 0..16 {
        if g[j] > 0 { println!("  {:>16} = {}", STAGE_NAMES[j], g[j]); }
    }
    println!("-- single-stage-attributable: inv={} sq={} fwd={} coord={}", ss[0], ss[1], ss[2], ss[3]);
}
