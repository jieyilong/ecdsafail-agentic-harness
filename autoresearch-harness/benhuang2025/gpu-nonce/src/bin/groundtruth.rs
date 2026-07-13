// groundtruth — per-nonce CLASSICAL-hard count from the REAL op-loop (the eval anchor).
//
// For each nonce in NSTART..NSTART+N:
//   - derive the 9024 Fiat-Shamir shots exactly as eval_circuit:
//     absorb base_ops + the 2*NONCE_BITS X-tail (each nonce bit twice), squeeze (k1,k2),
//     skip degenerate, compute expected e = t + o.
//   - run the REAL emitted ops bit-sliced (64 shots/word) and read back reg0/reg1.
//   - a shot is CLASSICALLY HARD iff (reg0,reg1) != (e.x, e.y).
// Prints per-nonce hard count. This is the ground truth the CPU prefilter must match.
//
// Classical pass is deterministic (Hmr/R only zero a qubit; their RNG only affects phase,
// which we do NOT check here). So the count is reproducible and nonce-deterministic.
//
// env: NSTART (default 1), N (default 32), MAXSHOTS (default 9024 — cap for speed).
use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build;
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{digest::{ExtendableOutput, Update, XofReader}, Shake256};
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

fn main() {
    let nstart: u64 = std::env::var("NSTART").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let nnonce: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(32);
    let maxshots: usize = std::env::var("MAXSHOTS").ok().and_then(|s| s.parse().ok()).unwrap_or(TARGET_SHOTS);
    let cv = curve();

    // ---- build the nonce-free model ONCE (matches eval_circuit FS prefix) ----
    std::env::set_var("DIALOG_TAIL_NONCE", "none");
    std::env::set_var("SINGLE_CCX_FANOUT_DISABLE", "1");
    eprintln!("build() ...");
    let ops = build();
    let total_ops = ops.len();
    let (nq, nb, nregs, regs) = analyze_ops(ops.iter());
    assert_eq!(nregs, 4);
    let num_qubits = nq as usize; let num_bits = nb as usize;
    eprintln!("built: ops={} qubits={} bits={}", total_ops, num_qubits, num_bits);

    // ---- FS prefix: absorb domain + full_len + every base op (sha3, cloned per nonce) ----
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

    // derive shot inputs (t, o, e) for one nonce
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
        let mut tv = Vec::with_capacity(maxshots);
        let mut ov = Vec::with_capacity(maxshots);
        let mut ev = Vec::with_capacity(maxshots);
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

    let regs = &regs; let ops = &ops;
    // run a batch range, return classical-hard count over those shots
    let run_range = |tv: &[(U256, U256)], ov: &[(U256, U256)], ev: &[(U256, U256)], b_lo: usize, b_hi: usize| -> u64 {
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
        let mut hard = 0u64;
        let nshots = tv.len();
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
            // measured-gate RNG: independent substream per batch (only affects phase; we set
            // it deterministically so the classical pass is reproducible — value irrelevant).
            let mut rng = { let mut h = Shake256::default(); h.update(b"gt-rng"); h.update(&(b as u64).to_le_bytes()); h.finalize_xof() };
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
            // classical check: reg0,reg1 read back == e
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
            for (shot, i) in (lo..hi).enumerate() {
                let gx = read_reg(&qubits, &bits, &regs[0], shot);
                let gy = read_reg(&qubits, &bits, &regs[1], shot);
                if gx != ev[i].0 || gy != ev[i].1 { hard += 1; }
            }
        }
        hard
    };

    let k = ncpu().min(64);
    println!("nonce,hard,shots");
    let mut sum = 0u64; let mut cnt = 0u64;
    for ni in 0..nnonce {
        let nonce = nstart + ni as u64;
        let (tv, ov, ev) = gen_shots(nonce);
        let nshots = tv.len();
        let nbatches = (nshots + BATCH - 1) / BATCH;
        let chunk = (nbatches + k - 1) / k;
        let hard: u64 = thread::scope(|sc| {
            let tv = &tv; let ov = &ov; let ev = &ev;
            let mut handles = Vec::new();
            let mut lo = 0usize;
            while lo < nbatches { let hi = (lo + chunk).min(nbatches); handles.push(sc.spawn(move || run_range(tv, ov, ev, lo, hi))); lo = hi; }
            handles.into_iter().map(|h| h.join().unwrap()).sum()
        });
        println!("{},{},{}", nonce, hard, nshots);
        sum += hard; cnt += 1;
    }
    eprintln!("mean hard/nonce = {:.3} over {} nonces", sum as f64 / cnt as f64, cnt);
}
