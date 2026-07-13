// analyze_factors — for given (dx,c) factors, replay the trailmix truncated GCD and
// the full-precision GCD, and report: terminal_u (trunc), terminal_u (full), first
// step where trunc transcript diverges from full (comparator/width), and whether the
// full GCD converges within ITERS.
use alloy_primitives::U256;
use quantum_ecc::point_add::trailmix_classical_filter::{check_gcd_factor, TrailmixGcdFilterConfig};
use quantum_ecc::point_add::SECP256K1_P;
use quantum_ecc::point_add::trailmix_ludicrous::schedule::{GAP_J2, ITERS, SCHED_J2};

const N: usize = 256;
fn wmask(w: usize) -> U256 { if w >= N { U256::MAX } else { (U256::from(1u64) << w) - U256::from(1u64) } }
fn bit0(x: U256) -> bool { (x & U256::from(1u64)) != U256::ZERO }
fn bitlen(x: U256) -> usize { if x.is_zero() {0} else {N - x.leading_zeros()} }

// returns (terminal_u, first_width_overflow_step, first_cmp_mismatch_step, converged)
fn replay(factor: U256, truncated: bool) -> (U256, i32, i32, bool) {
    let mut u = SECP256K1_P; let mut v = factor;
    let mut wovf = -1i32; let mut cmm = -1i32;
    for i in 0..ITERS {
        let cn = (SCHED_J2[i] as usize).max(1);
        if (bitlen(u) > cn || bitlen(v) > cn) && wovf < 0 { wovf = i as i32; }
        if truncated { u &= wmask(cn); v &= wmask(cn); }
        let w = if truncated { cn } else { N };
        // shift first
        if i == 0 { if !bit0(v) { let x=v&wmask(w); v=(x>>1)|(v&!wmask(w)); } }
        else { let x=v&wmask(w); v=(x>>1)|(v&!wmask(w)); }
        if !bit0(v) { let x=v&wmask(w); v=(x>>1)|(v&!wmask(w)); }
        let sub = bit0(v);
        let swap = if i == 0 { sub } else {
            // full v<u over window
            let lt_full = (v & wmask(w)) < (u & wmask(w));
            if truncated {
                let k = (GAP_J2[i] as usize).min(cn).max(1);
                let lo = cn - k; let m = wmask(k);
                let lt_tr = ((v>>lo)&m) < ((u>>lo)&m);
                if lt_tr != lt_full && cmm < 0 { cmm = i as i32; }
                sub && lt_tr
            } else { sub && lt_full }
        };
        if swap {
            let mlo = U256::from(1u64); let mhi = wmask(w) & !mlo;
            let uh = u & mhi; let vh = v & mhi;
            u = (u & !mhi) | vh; v = (v & !mhi) | uh;
        }
        if sub { let m=wmask(w); let d=(v&m).wrapping_sub(u&m)&m; v=(v&!m)|d; }
    }
    let fw = if truncated { (SCHED_J2[ITERS-1] as usize).max(1) } else { N };
    let uf = u & wmask(fw);
    (uf, wovf, cmm, uf == U256::from(1u64))
}

fn main() {
    let cfg = TrailmixGcdFilterConfig::from_env();
    let args: Vec<String> = std::env::args().collect();
    // read pairs from stdin: "dx c" hex per line, OR from args
    let lines: Vec<(U256,U256)> = if args.len() > 2 {
        vec![(U256::from_str_radix(args[1].trim_start_matches("0x"),16).unwrap(),
              U256::from_str_radix(args[2].trim_start_matches("0x"),16).unwrap())]
    } else {
        use std::io::BufRead;
        std::io::stdin().lock().lines().filter_map(|l| {
            let l=l.ok()?; let p:Vec<&str>=l.split_whitespace().collect();
            if p.len()<2 {return None;}
            Some((U256::from_str_radix(p[0].trim_start_matches("0x"),16).ok()?,
                  U256::from_str_radix(p[1].trim_start_matches("0x"),16).ok()?))
        }).collect()
    };
    let mut both_conv_trunc = 0; let mut full_div = 0; let mut trunc_div = 0;
    for (dx, c) in &lines {
        for (name, f) in [("dx", *dx), ("c", *c)] {
            let (ut, wovf, cmm, convt) = replay(f, true);
            let (uf, _, _, convf) = replay(f, false);
            let filt = check_gcd_factor(f, &cfg).is_err();
            println!("{} f={:#x}", name, f);
            println!("   trunc: term_u_bitlen={} conv={} first_wovf_step={} first_cmp_mismatch_step={} filter_err={}",
                bitlen(ut), convt, wovf, cmm, filt);
            println!("   full : term_u={:#x} conv={}", uf, convf);
            if !convf { full_div += 1; }
            if !convt { trunc_div += 1; }
            if convt { both_conv_trunc += 1; }
        }
    }
    eprintln!("factors={} trunc_converged={} trunc_diverged={} full_diverged={}",
        lines.len()*2, both_conv_trunc, trunc_div, full_div);
}
