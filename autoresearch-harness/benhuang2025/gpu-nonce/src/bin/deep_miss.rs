// deep_miss — read MISS lines (validate_escape DUMP_MISMATCH=1) from stdin and
// for each report whether my truncated replay's lambda matches exact lambda, and
// classify where the model diverges. Helps decide if the apply (GCD) is the
// unmodeled escape source.
use alloy_primitives::U256;
use quantum_ecc::point_add::trailmix_classical_filter::{deep_stage_values, drift_square_search, TrailmixGcdFilterConfig};
use quantum_ecc::point_add::dialog_gcd_classical_filter::point_add_gcd_factors;
use quantum_ecc::point_add::SECP256K1_P;
use quantum_ecc::point_add::trailmix_ludicrous::schedule::{GAP_J2, ITERS, SCHED_J2};
use std::io::BufRead;
fn parse_hex(s:&str)->U256{ U256::from_str_radix(s.trim_start_matches("0x"),16).unwrap() }
const N:usize=256;
fn wmask(w:usize)->U256{ if w>=N {U256::MAX} else {(U256::from(1u64)<<w)-U256::from(1u64)} }
fn bit0(x:U256)->bool{ (x&U256::from(1u64))!=U256::ZERO }
fn bitlen(x:U256)->usize{ if x.is_zero(){0}else{N-x.leading_zeros()} }
// returns (converged, first_width_overflow_step) for the schedule-width truncated GCD.
fn gcd_width_overflow(factor:U256)->(bool,i32){
    let mut u=SECP256K1_P; let mut v=factor; let mut wovf=-1i32;
    for i in 0..ITERS {
        let cn=(SCHED_J2[i] as usize).max(1);
        if (bitlen(u)>cn || bitlen(v)>cn) && wovf<0 { wovf=i as i32; }
        u&=wmask(cn); v&=wmask(cn);
        let w=cn;
        if i==0 { if !bit0(v){let x=v&wmask(w);v=(x>>1)|(v&!wmask(w));} }
        else { let x=v&wmask(w);v=(x>>1)|(v&!wmask(w)); }
        if !bit0(v){let x=v&wmask(w);v=(x>>1)|(v&!wmask(w));}
        let sub=bit0(v);
        let swap=if i==0 {sub} else {
            let k=(GAP_J2[i] as usize).min(cn).max(1);
            let lo=cn-k; let m=wmask(k);
            let lt=((v>>lo)&m)<((u>>lo)&m);
            sub&&lt
        };
        if swap { let mlo=U256::from(1u64); let mhi=wmask(w)&!mlo; let uh=u&mhi; let vh=v&mhi; u=(u&!mhi)|vh; v=(v&!mhi)|uh; }
        if sub { let m=wmask(w); let d=(v&m).wrapping_sub(u&m)&m; v=(v&!m)|d; }
    }
    let fw=(SCHED_J2[ITERS-1] as usize).max(1);
    let uf=u&wmask(fw);
    (uf==U256::from(1u64), wovf)
}
fn main(){
    let fcfg=TrailmixGcdFilterConfig::from_env();
    let mut n=0u32;
    let (mut lam_ne,mut sq_ne,mut prod_ne,mut gcd_bad,mut any_wovf,mut drift_hit)=(0u32,0u32,0u32,0u32,0u32,0u32);
    let stdin=std::io::stdin();
    for line in stdin.lock().lines(){
        let line=line.unwrap();
        if !line.starts_with("MISS"){continue;}
        let mut px=U256::ZERO;let mut py=U256::ZERO;let mut qx=U256::ZERO;let mut qy=U256::ZERO;
        let mut affx=U256::ZERO; let mut regx=U256::ZERO; let mut regy=U256::ZERO;
        for tok in line.split_whitespace(){
            if let Some(v)=tok.strip_prefix("px="){px=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("py="){py=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("qx="){qx=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("qy="){qy=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("affx="){affx=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("regx="){regx=parse_hex(v);}
            if let Some(v)=tok.strip_prefix("regy="){regy=parse_hex(v);}
        }
        let (mlam,elam,ok1,mx2,ex2,mprod,eprod,ok2)=deep_stage_values(px,py,qx,qy,&fcfg);
        // GCD factors of this point-add (dx, c) and their schedule-width overflow.
        let (dx,c)=point_add_gcd_factors(px,qx,affx);
        let (cv_dx,wovf_dx)=gcd_width_overflow(dx);
        let (cv_c,wovf_c)=gcd_width_overflow(c);
        n+=1;
        let lne=mlam!=elam; let sne=mx2!=ex2; let pne=mprod!=eprod;
        if lne {lam_ne+=1;} if sne {sq_ne+=1;} if pne {prod_ne+=1;}
        if !ok1||!ok2 {gcd_bad+=1;}
        let wovf = wovf_dx>=0 || wovf_c>=0;
        if wovf {any_wovf+=1;}
        let drift_k = drift_square_search(px,py,qx,qy,regx,regy,&fcfg);
        if drift_k!=255 {any_wovf=any_wovf;} // keep separate below
        if drift_k!=255 {drift_hit+=1;}
        if n<=16 {
            println!("MISS#{}: lam_div={} sq_div={} prod_div={} dx_wovf={} c_wovf={} DRIFT_K={}",
                n, lne, sne, pne, wovf_dx, wovf_c, if drift_k==255 {-1i32} else {drift_k as i32});
        }
    }
    eprintln!("==== over {} misses: lam_div={} sq_div={} prod_div={} gcd_nonconv={} width_ovf={} DRIFT_SQUARE_HITS={}",
        n, lam_ne, sq_ne, prod_ne, gcd_bad, any_wovf, drift_hit);
}
