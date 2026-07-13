// drift_check — over all shots of N nonces, count how often my apply outputs carry
// drift (>=q), split by clean vs real-hard vs miss.
use alloy_primitives::U256;
use quantum_ecc::circuit::{analyze_ops, OperationType, QubitOrBit, NO_BIT};
use quantum_ecc::point_add::build;
use quantum_ecc::point_add::trailmix_classical_filter::{check_point_add_escape, drift_probe, TrailmixGcdFilterConfig};
use quantum_ecc::weierstrass_elliptic_curve::WeierstrassEllipticCurve;
use sha3::{digest::{ExtendableOutput, Update, XofReader}, Shake256};
const BATCH: usize = 64; const NONCE_BITS: u64 = 48; const TARGET_SHOTS: usize = 9024;
fn curve() -> WeierstrassEllipticCurve { WeierstrassEllipticCurve {
    modulus: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F", 16).unwrap(),
    a: U256::from(0u64), b: U256::from(7u64),
    gx: U256::from_str_radix("79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798", 16).unwrap(),
    gy: U256::from_str_radix("483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8", 16).unwrap(),
    order: U256::from_str_radix("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141", 16).unwrap(),
}}
fn main(){
    let nnonce: usize = std::env::var("N").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let cv = curve();
    std::env::set_var("DIALOG_TAIL_NONCE", "none"); std::env::set_var("SINGLE_CCX_FANOUT_DISABLE", "1");
    let ops = build(); let total_ops = ops.len();
    let (nq, nb, nregs, regs) = analyze_ops(ops.iter()); assert_eq!(nregs, 4);
    let num_qubits = nq as usize; let num_bits = nb as usize;
    let fcfg = TrailmixGcdFilterConfig::from_env();
    let full_len = total_ops as u64 + 2 * NONCE_BITS;
    let mut sref = Shake256::default();
    Update::update(&mut sref, b"quantum_ecc-fiat-shamir-v2"); Update::update(&mut sref, &full_len.to_le_bytes());
    for op in &ops { Update::update(&mut sref, &[op.kind as u8]); Update::update(&mut sref, &op.q_control2.0.to_le_bytes());
        Update::update(&mut sref, &op.q_control1.0.to_le_bytes()); Update::update(&mut sref, &op.q_target.0.to_le_bytes());
        Update::update(&mut sref, &op.c_target.0.to_le_bytes()); Update::update(&mut sref, &op.c_condition.0.to_le_bytes());
        Update::update(&mut sref, &op.r_target.0.to_le_bytes()); }
    let gen=|nonce:u64|->(Vec<(U256,U256)>,Vec<(U256,U256)>,Vec<(U256,U256)>){
        let mut h=sref.clone();
        for i in 0..NONCE_BITS { let q:u64=if (nonce>>i)&1==1{1}else{0};
            for _ in 0..2 { Update::update(&mut h,&[OperationType::X as u8]); Update::update(&mut h,&u64::MAX.to_le_bytes());
                Update::update(&mut h,&u64::MAX.to_le_bytes()); Update::update(&mut h,&q.to_le_bytes());
                Update::update(&mut h,&u64::MAX.to_le_bytes()); Update::update(&mut h,&u64::MAX.to_le_bytes());
                Update::update(&mut h,&u64::MAX.to_le_bytes()); } }
        let mut xof=h.finalize_xof(); let mut rb=[[0u8;32];2];
        let (mut tv,mut ov,mut ev)=(Vec::new(),Vec::new(),Vec::new());
        for _ in 0..TARGET_SHOTS { xof.read(&mut rb[0]); xof.read(&mut rb[1]);
            let k1=U256::from_le_bytes(rb[0]); let k2=U256::from_le_bytes(rb[1]);
            let t=cv.mul(cv.gx,cv.gy,k1); let o=cv.mul(cv.gx,cv.gy,k2);
            if t.0==o.0||(t.0.is_zero()&&t.1.is_zero())||(o.0.is_zero()&&o.1.is_zero()){continue;}
            let e=cv.add(t.0,t.1,o.0,o.1); tv.push(t);ov.push(o);ev.push(e); }
        (tv,ov,ev)
    };
    let (mut clean_drift,mut clean_tot,mut miss_drift,mut miss_tot)=(0u64,0u64,0u64,0u64);
    for ni in 0..nnonce {
        let nonce=1+ni as u64; let (tv,ov,ev)=gen(nonce); let nshots=tv.len();
        let mut qubits=vec![0u64;num_qubits]; let mut bits=vec![0u64;num_bits];
        let nbatches=(nshots+BATCH-1)/BATCH;
        for b in 0..nbatches {
            let lo=b*BATCH; if lo>=nshots {break;} let hi=(lo+BATCH).min(nshots);
            for e in qubits.iter_mut(){*e=0;} for e in bits.iter_mut(){*e=0;}
            let set=|qb:&mut[u64],bt:&mut[u64],reg:&[QubitOrBit],val:U256,shot:usize|{
                for (i,item) in reg.iter().enumerate(){ let bv=val.bit(i);
                    match item{ QubitOrBit::Qubit(id)=>{if bv{qb[id.0 as usize]|=1u64<<shot;}else{qb[id.0 as usize]&=!(1u64<<shot);}}
                        QubitOrBit::Bit(id)=>{if bv{bt[id.0 as usize]|=1u64<<shot;}else{bt[id.0 as usize]&=!(1u64<<shot);}} } } };
            for (shot,i) in (lo..hi).enumerate(){ set(&mut qubits,&mut bits,&regs[0],tv[i].0,shot);
                set(&mut qubits,&mut bits,&regs[1],tv[i].1,shot); set(&mut qubits,&mut bits,&regs[2],ov[i].0,shot);
                set(&mut qubits,&mut bits,&regs[3],ov[i].1,shot); }
            let mut rng={let mut hh=Shake256::default(); hh.update(b"gt-rng"); hh.update(&(b as u64).to_le_bytes()); hh.finalize_xof()};
            let mut cond_stack:Vec<u64>=Vec::new(); let mut base_cond:u64=u64::MAX;
            for op in ops.iter(){ let mut cond=base_cond;
                if op.c_condition!=NO_BIT{cond&=bits[op.c_condition.0 as usize];}
                match op.kind{
                    OperationType::CCX=>{qubits[op.q_target.0 as usize]^=cond&qubits[op.q_control1.0 as usize]&qubits[op.q_control2.0 as usize];}
                    OperationType::CX=>{qubits[op.q_target.0 as usize]^=cond&qubits[op.q_control1.0 as usize];}
                    OperationType::Swap=>{let mut a=qubits[op.q_control1.0 as usize];let mut bb=qubits[op.q_target.0 as usize];
                        a^=bb;bb^=cond&a;a^=bb; qubits[op.q_control1.0 as usize]=a;qubits[op.q_target.0 as usize]=bb;}
                    OperationType::X=>{qubits[op.q_target.0 as usize]^=cond;}
                    OperationType::Hmr=>{let mut buf=[0u8;8];rng.read(&mut buf);let r=u64::from_le_bytes(buf);
                        let ct=op.c_target.0 as usize;bits[ct]&=!cond;bits[ct]^=r&cond;qubits[op.q_target.0 as usize]&=!cond;}
                    OperationType::R=>{let mut buf=[0u8;8];rng.read(&mut buf);let _=buf;qubits[op.q_target.0 as usize]&=!cond;}
                    OperationType::BitInvert=>{bits[op.c_target.0 as usize]^=cond;}
                    OperationType::BitStore0=>{bits[op.c_target.0 as usize]&=!cond;}
                    OperationType::BitStore1=>{bits[op.c_target.0 as usize]|=cond;}
                    OperationType::PushCondition=>{cond_stack.push(base_cond);base_cond&=bits[op.c_condition.0 as usize];}
                    OperationType::PopCondition=>{if let Some(v)=cond_stack.pop(){base_cond=v;}}
                    _=>{}
                } }
            let read=|qb:&[u64],bt:&[u64],reg:&[QubitOrBit],shot:usize|->U256{ let mut v=U256::ZERO;
                for (i,item) in reg.iter().enumerate(){ let bit=match item{
                    QubitOrBit::Qubit(id)=>(qb[id.0 as usize]>>shot)&1, QubitOrBit::Bit(id)=>(bt[id.0 as usize]>>shot)&1,};
                    if bit==1{v|=U256::from(1u64)<<i;} } v };
            for (shot,i) in (lo..hi).enumerate(){
                let gx=read(&qubits,&bits,&regs[0],shot); let gy=read(&qubits,&bits,&regs[1],shot);
                let real_hard=gx!=ev[i].0||gy!=ev[i].1;
                let (drift,_,_)=drift_probe(tv[i].0,tv[i].1,ov[i].0,ov[i].1,&fcfg);
                if real_hard {
                    let filt=check_point_add_escape(tv[i].0,tv[i].1,ov[i].0,ov[i].1,&fcfg);
                    if !filt { miss_tot+=1; if drift {miss_drift+=1;} }
                } else { clean_tot+=1; if drift {clean_drift+=1;} }
            }
        }
    }
    println!("CLEAN: {}/{} carry my-apply drift(>=q)", clean_drift, clean_tot);
    println!("MISS:  {}/{} carry my-apply drift(>=q)", miss_drift, miss_tot);
}
