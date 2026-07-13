// ============================================================================
// TRAILMIX jump-GCD per-shot CLASSICAL escape filter — GPU mirror of
//   src/point_add/trailmix_classical_filter.rs :: check_point_add_escape
// (the validated 86%-recall / 100%-precision escape model).
//
// filter validated bit-exact against the CPU reference (per-nonce hard-count agree=32/32).
// When the frontier changes the GCD schedule / apply / square, re-align the hardcoded
// schedule to the new circuit and re-validate against the CPU reference.
//
// A shot (one affine point-add input P=(px,py), Q=(qx,qy)) is CLASSICALLY HARD
// iff the truncated/width-limited ec_add replay diverges from the exact affine
// sum R = P+Q, OR a GCD inversion fails to converge. Bit-exact U256/U512 with
// the CPU filter. Default model only (strict_width/compare OFF, trunc square) —
// matches TrailmixGcdFilterConfig::from_env() with no env overrides.
//
// Constants (baked, NOT env): q = SECP256K1_P; f = 2^256-q = 2^32+977 = 0x1000003D1;
//   LSBS = arith::PAD(19) + F_BITLEN(33) = 52 (NOT 54 — that arith.rs comment is
//   stale; the filter imports arith::LSBS = 52). ITERS = 258. SCHED_J2/GAP_J2 are
//   the jump=2 width/comparator schedules from trailmix_ludicrous::schedule.
// ============================================================================
__device__ __constant__ uint64_t SECP_P[4] = {0xFFFFFFFEFFFFFC2FULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL};
__device__ __constant__ uint64_t FK[4] = {0x1000003D1ULL,0,0,0}; // f = 2^32 + 977
#define TLM_LSBS 52
#define TLM_ITERS 258

// jump=2 per-step active register width (clamped [1,256]).
__device__ __constant__ unsigned short SCHED_J2[258] = {
  256,256,256,256,256,256,256,256,256,256,256,255,254,253,252,251,250,249,248,
  247,246,245,244,243,242,241,240,239,238,237,236,235,234,233,232,231,230,229,
  228,227,226,225,224,223,222,221,220,219,218,217,216,215,214,213,212,211,210,
  209,208,207,206,205,204,203,202,201,200,199,198,197,196,195,194,193,192,191,
  190,189,188,187,186,185,184,183,182,181,180,179,178,177,176,175,174,173,173,
  172,170,169,168,167,166,166,164,164,163,162,160,160,159,157,157,156,155,154,
  153,152,151,149,148,147,146,145,145,144,143,141,141,140,139,138,137,136,135,
  134,133,131,130,129,128,127,126,126,125,124,122,122,120,119,118,117,116,115,
  114,113,112,111,110,109,108,107,106,105,104,103,102,101,100,99,98,97,96,95,
  94,93,92,91,90,89,88,87,86,85,84,83,82,81,80,79,78,77,76,75,74,73,72,71,
  70,69,68,67,66,65,64,63,62,61,60,59,58,57,56,55,54,53,52,51,50,49,48,47,
  46,45,44,43,42,41,40,39,38,37,36,35,34,33,32,31,30,29,28,27,26,25,24,23,
  23,22,22,21,20,19,19,18,18,18,16,16,14,13,
};
// jump=2 per-step truncated swap comparator window (top GAP_J2[i] MSBs).
__device__ __constant__ unsigned short GAP_J2[258] = {
  24,26,26,27,28,30,30,31,33,33,35,35,35,35,35,35,36,36,35,36,36,36,35,37,
  37,36,36,37,36,36,38,36,37,37,37,37,38,37,38,38,38,37,38,38,38,38,39,38,
  39,38,39,39,39,39,39,39,40,40,40,40,40,40,40,40,40,40,40,40,41,41,41,41,
  41,41,42,42,43,42,41,42,42,43,43,44,42,42,43,43,43,43,43,43,44,43,45,44,
  43,43,45,44,44,45,45,46,45,46,45,46,46,45,47,46,48,47,47,47,47,46,46,47,
  46,47,49,48,48,48,48,48,48,48,49,49,49,49,48,49,49,48,48,49,48,50,49,50,
  49,50,49,49,50,49,50,50,49,50,50,50,50,50,51,51,50,52,51,51,51,51,51,52,
  51,51,52,52,52,53,52,52,53,52,52,53,53,53,53,53,53,53,54,55,54,54,54,54,
  54,54,55,54,54,54,56,55,55,55,54,56,55,56,56,56,56,56,56,55,54,53,52,51,
  50,49,48,47,46,45,44,43,42,41,40,39,38,37,36,35,34,33,32,31,30,29,28,27,
  26,25,24,23,23,22,22,21,20,19,19,18,18,18,16,16,14,13,
};

__device__ int tlm_active_width(int step){ int a=(int)SCHED_J2[step]; if(a>256)a=256; if(a<1)a=1; return a; }
__device__ int tlm_compare_bits(int step,int aw){ int c=(int)GAP_J2[step]; if(c>aw)c=aw; if(c<1)c=1; return c; }

// ---- 256-bit (uint64_t[4]) little-endian primitives ----
__device__ void g_cp(uint64_t*d,const uint64_t*s){d[0]=s[0];d[1]=s[1];d[2]=s[2];d[3]=s[3];}
__device__ void g_zero(uint64_t*d){d[0]=d[1]=d[2]=d[3]=0;}
__device__ void g_wmask(uint64_t*r,int w){ if(w>=256){r[0]=r[1]=r[2]=r[3]=~0ULL;return;} if(w<=0){r[0]=r[1]=r[2]=r[3]=0ULL;return;} int fw=w>>6,rem=w&63; for(int i=0;i<4;i++){ r[i]=(i<fw)?~0ULL:((i==fw)?(rem?((1ULL<<rem)-1ULL):0ULL):0ULL); } }
__device__ void g_and(uint64_t*r,const uint64_t*a,const uint64_t*b){for(int i=0;i<4;i++)r[i]=a[i]&b[i];}
__device__ void g_andn(uint64_t*r,const uint64_t*a,const uint64_t*m){for(int i=0;i<4;i++)r[i]=a[i]&~m[i];}
__device__ void g_or(uint64_t*r,const uint64_t*a,const uint64_t*b){for(int i=0;i<4;i++)r[i]=a[i]|b[i];}
__device__ int g_isone(const uint64_t*a){return a[0]==1ULL&&a[1]==0ULL&&a[2]==0ULL&&a[3]==0ULL;}
__device__ int g_iszero(const uint64_t*a){return (a[0]|a[1]|a[2]|a[3])==0ULL;}
__device__ int g_eq(const uint64_t*a,const uint64_t*b){return a[0]==b[0]&&a[1]==b[1]&&a[2]==b[2]&&a[3]==b[3];}
__device__ int g_bit(const uint64_t*x,int i){ if(i<0||i>=256) return 0; return (int)((x[i>>6]>>(i&63))&1ULL); }
__device__ void g_setbit(uint64_t*x,int i){ if(i>=0&&i<256) x[i>>6]|=(1ULL<<(i&63)); }
__device__ int g_bitlen(const uint64_t*x){for(int i=3;i>=0;i--) if(x[i]) return i*64+(64-__clzll(x[i])); return 0;}
__device__ int g_lt(const uint64_t*a,const uint64_t*b){for(int i=3;i>=0;i--){if(a[i]<b[i])return 1;if(a[i]>b[i])return 0;}return 0;}
__device__ uint64_t g_add(uint64_t*r,const uint64_t*a,const uint64_t*b){ // r=a+b wrapping, returns carry-out of bit255
  uint64_t carry=0;
  for(int i=0;i<4;i++){ uint64_t s=a[i]+b[i]; uint64_t c1=(s<a[i])?1ULL:0ULL; uint64_t s2=s+carry; uint64_t c2=(s2<s)?1ULL:0ULL; r[i]=s2; carry=c1|c2; }
  return carry;
}
__device__ void g_sub(uint64_t*r,const uint64_t*a,const uint64_t*b){ // r=a-b wrapping (256-bit)
  uint64_t borrow=0;
  for(int i=0;i<4;i++){ uint64_t ai=a[i],bi=b[i]; uint64_t t=ai-bi; uint64_t b1=(ai<bi)?1ULL:0ULL; uint64_t res=t-borrow; uint64_t b2=(t<borrow)?1ULL:0ULL; r[i]=res; borrow=b1|b2; }
}
__device__ void g_shr(uint64_t*r,const uint64_t*a,int s){ // r=a>>s, 0<=s<256
  if(s==0){g_cp(r,a);return;} int w=s>>6,b=s&63; uint64_t t[4]={0,0,0,0};
  for(int i=0;i<4;i++){int src=i+w; if(src<4){t[i]=a[src]>>b; if(b&&src+1<4)t[i]|=a[src+1]<<(64-b);}} g_cp(r,t);
}
__device__ void g_shl(uint64_t*r,const uint64_t*a,int s){ // r=a<<s mod 2^256, 0<=s<256
  if(s==0){g_cp(r,a);return;} int w=s>>6,b=s&63; uint64_t t[4]={0,0,0,0};
  for(int i=3;i>=0;i--){ int src=i-w; uint64_t val=0; if(src>=0){ val=(b?(a[src]<<b):a[src]); if(b&&src-1>=0) val|=a[src-1]>>(64-b);} t[i]=val; } g_cp(r,t);
}

// ---- truncated / vented mod-ops (mirror trailmix_classical_filter.rs) ----
// add `addend` into low w-bit window of y mod 2^w (carry past bit w-1 dropped).
__device__ void fold_add_low(uint64_t*r,const uint64_t*y,const uint64_t*addend,int w){
  uint64_t mask[4],ya[4],aa[4],lo[4],hi[4]; g_wmask(mask,w); g_and(ya,y,mask); g_and(aa,addend,mask);
  g_add(lo,ya,aa); g_and(lo,lo,mask); g_andn(hi,y,mask); g_or(r,hi,lo);
}
__device__ void fold_sub_low(uint64_t*r,const uint64_t*y,const uint64_t*addend,int w){
  uint64_t mask[4],ya[4],aa[4],lo[4],hi[4]; g_wmask(mask,w); g_and(ya,y,mask); g_and(aa,addend,mask);
  g_sub(lo,ya,aa); g_and(lo,lo,mask); g_andn(hi,y,mask); g_or(r,hi,lo);
}
// ms_sub_vented(x,y) => y - x : exact 256-bit sub, -f fold on borrow.
__device__ void ms_sub_vented(uint64_t*r,const uint64_t*x,const uint64_t*y){
  uint64_t diff[4]; g_sub(diff,y,x); if(g_lt(y,x)) fold_sub_low(r,diff,FK,TLM_LSBS); else g_cp(r,diff);
}
// ms_add(x,y) => y + x : exact 256-bit add, +f fold on overflow.
__device__ void ms_add(uint64_t*r,const uint64_t*x,const uint64_t*y){
  uint64_t sum[4]; uint64_t ovf=g_add(sum,y,x); if(ovf) fold_add_low(r,sum,FK,TLM_LSBS); else g_cp(r,sum);
}
// ms_add_exact(x,y) => y + x : full-width +f fold (exact mod q on a <2q sum).
__device__ void ms_add_exact(uint64_t*r,const uint64_t*x,const uint64_t*y){
  uint64_t sum[4]; uint64_t ovf=g_add(sum,y,x); if(ovf){ g_add(r,sum,FK); } else g_cp(r,sum);
}
// ms_neg(x) => q - x (exact). 0 -> 0.
__device__ void ms_neg(uint64_t*r,const uint64_t*x){ if(g_iszero(x)) g_zero(r); else g_sub(r,SECP_P,x); }
// FK * e for small e in {0,1,2,3}
__device__ void fk_times(uint64_t*r,unsigned e){ g_zero(r); for(unsigned i=0;i<e;i++){ uint64_t t[4]; g_add(t,r,FK); g_cp(r,t);} }

// controlled_mod_double(y) [fired] => 2y mod q (truncated +f fold).
__device__ void ms_cdouble(uint64_t*r,const uint64_t*y){
  int ovf=g_bit(y,255); uint64_t sh[4]; g_shl(sh,y,1); if(ovf) fold_add_low(r,sh,FK,TLM_LSBS); else g_cp(r,sh);
}
// deterministic gate-inverse of ms_cdouble (drift-preserving).
__device__ void ms_cdouble_rev(uint64_t*r,const uint64_t*y){
  int ovf=g_bit(y,0); uint64_t after[4]; if(ovf) fold_sub_low(after,y,FK,TLM_LSBS); else g_cp(after,y);
  uint64_t y0[4]; g_shr(y0,after,1); if(ovf) g_setbit(y0,255); g_cp(r,y0);
}
// fused_double_cdouble(s2,y) => 2*(1+s2)*y mod q (combined (e+2d)*f fold).
__device__ void ms_fused_dcd(uint64_t*r,int s2,const uint64_t*y){
  int sh=1+(s2?1:0);
  int e=g_bit(y,256-sh);
  int d=g_bit(y,257-sh);  // 257-sh: sh=1->256 (out of range ->0); sh=2->255
  uint64_t shifted[4]; g_shl(shifted,y,sh);
  unsigned efold=(unsigned)e+((unsigned)d<<1);
  if(efold){ uint64_t add[4]; fk_times(add,efold); fold_add_low(r,shifted,add,TLM_LSBS); } else g_cp(r,shifted);
}
// deterministic gate-inverse of ms_fused_dcd (drift-preserving).
__device__ void ms_fused_dcd_rev(uint64_t*r,int s2,const uint64_t*y){
  int sh=1+(s2?1:0);
  int e=g_bit(y,0);
  int d=(s2 && g_bit(y,1))?1:0;
  unsigned efold=(unsigned)e+((unsigned)d<<1);
  uint64_t shifted[4]; if(efold){ uint64_t sub[4]; fk_times(sub,efold); fold_sub_low(shifted,y,sub,TLM_LSBS);} else g_cp(shifted,y);
  uint64_t y0[4]; g_shr(y0,shifted,sh); if(e) g_setbit(y0,256-sh); if(d) g_setbit(y0,257-sh); g_cp(r,y0);
}
// exact 3*coord mod q (classical_times3_mod_q).
__device__ void times3_mod_q(uint64_t*r,const uint64_t*coord){
  uint64_t s0[4]; uint64_t c0=g_add(s0,coord,coord);
  uint64_t s1[4]; uint64_t c1=g_add(s1,s0,coord);
  unsigned hi=(unsigned)c0+(unsigned)c1; // 0..2
  uint64_t fhi[4]; fk_times(fhi,hi);
  uint64_t rr[4]; g_add(rr,s1,fhi);
  int overflowed=g_lt(rr,s1); // wrapping add overflowed
  if(overflowed || !g_lt(rr,SECP_P)){ uint64_t t[4]; g_sub(t,rr,SECP_P); g_cp(rr,t);} g_cp(r,rr);
}

// ---- 512-bit (uint64_t[8]) helpers for the square pieces ----
__device__ void g_mul256(uint64_t r[8],const uint64_t a[4],const uint64_t b[4]){ // full 256x256 -> 512
  // Same schoolbook as _ModMult's first half (pre-reduction), via the carry-correct
  // UMult macro. NVRTC has no __int128, so use mad.hi chains. Value-exact integer mul.
  uint64_t t[NBBLOCK];
  r[5]=0; r[6]=0; r[7]=0;
  UMult(r, a, b[0]);                                            // r[0..4]
  UMult(t, a, b[1]); UADDO1(r[1],t[0]); UADDC1(r[2],t[1]); UADDC1(r[3],t[2]); UADDC1(r[4],t[3]); UADD1(r[5],t[4]);
  UMult(t, a, b[2]); UADDO1(r[2],t[0]); UADDC1(r[3],t[1]); UADDC1(r[4],t[2]); UADDC1(r[5],t[3]); UADD1(r[6],t[4]);
  UMult(t, a, b[3]); UADDO1(r[3],t[0]); UADDC1(r[4],t[1]); UADDC1(r[5],t[2]); UADDC1(r[6],t[3]); UADD1(r[7],t[4]);
}
__device__ void lo256(uint64_t r[4],const uint64_t a[8]){ r[0]=a[0];r[1]=a[1];r[2]=a[2];r[3]=a[3]; }
__device__ int g_iszero512(const uint64_t a[8]){ uint64_t o=0; for(int i=0;i<8;i++)o|=a[i]; return o==0ULL; }
__device__ int g_bitlen512(const uint64_t a[8]){ for(int i=7;i>=0;i--) if(a[i]) return i*64+(64-__clzll(a[i])); return 0; }
__device__ void g_shr512_128(uint64_t r[8],const uint64_t a[8]){ for(int i=0;i<6;i++) r[i]=a[i+2]; r[6]=0; r[7]=0; }

// f NAF terms (square.rs F_NAF_TERMS): (shift, naf_is_sub_under_Sub_op).
#define SQ_NAF_N 5
__device__ __constant__ int SQ_NAF_SHIFT[5] = {0,4,6,10,32};
__device__ __constant__ int SQ_NAF_SUB[5]   = {1,1,0,1,1};

// sq_apply_full: output -= operand (sub) or += operand (add), via vented mod ops.
__device__ void sq_apply_full(uint64_t*out,const uint64_t*operand,int sub){
  uint64_t r[4]; if(sub) ms_sub_vented(r,operand,out); else ms_add(r,operand,out); g_cp(out,r);
}
// sq_apply_shifted_low: out -/+ (value << shift). value occupies < (256-shift) bits.
__device__ void sq_apply_shifted_low(uint64_t*out,const uint64_t*value,int shift,int sub){
  uint64_t op[4]; g_shl(op,value,shift); sq_apply_full(out,op,sub);
}
// apply_f_times_value, shifted-low path (value.len()+32 <= 256).
__device__ void sq_apply_f_times_shifted(uint64_t*out,const uint64_t*value,int op_sub){
  for(int k=0;k<SQ_NAF_N;k++){ int term_sub = op_sub ? SQ_NAF_SUB[k] : !SQ_NAF_SUB[k]; sq_apply_shifted_low(out,value,SQ_NAF_SHIFT[k],term_sub); }
}
// apply_f_times_value, mod_double-ramp path (B piece, b_prod=256 bit).
__device__ void sq_apply_f_times_ramp(uint64_t*out,const uint64_t*value,int op_sub){
  uint64_t ext[4]; g_cp(ext,value); int shifted=0;
  for(int k=0;k<SQ_NAF_N;k++){ while(shifted<SQ_NAF_SHIFT[k]){ uint64_t t[4]; ms_cdouble(t,ext); g_cp(ext,t); shifted++; }
    int term_sub = op_sub ? SQ_NAF_SUB[k] : !SQ_NAF_SUB[k]; sq_apply_full(out,ext,term_sub); }
}
// apply_f_times_value: dispatch on the SAME width gate the circuit uses.
__device__ void sq_apply_f_times(uint64_t*out,const uint64_t value8[8],int op_sub){
  int vl=g_bitlen512(value8); uint64_t v4[4]; lo256(v4,value8);
  if(vl+32<=256) sq_apply_f_times_shifted(out,v4,op_sub); else sq_apply_f_times_ramp(out,v4,op_sub);
}
// apply_shifted_128: low128<<128 via apply_full, then (value>>128)*f.
__device__ void sq_apply_shifted_128(uint64_t*out,const uint64_t value8[8],int op_sub){
  uint64_t low[4]; low[0]=value8[0]; low[1]=value8[1]; low[2]=0; low[3]=0;
  uint64_t op[4]; g_shl(op,low,128); sq_apply_full(out,op,op_sub);
  uint64_t high[8]; g_shr512_128(high,value8);
  if(!g_iszero512(high)) sq_apply_f_times(out,high,op_sub);
}
// faithful square-sub: output -= lam^2 mod q (Karatsuba C/A/B; integer products exact).
__device__ void square_sub_pieces_real(uint64_t*r,const uint64_t*lam,const uint64_t*output){
  uint64_t out[4]; g_cp(out,output);
  uint64_t lo[4]; lo[0]=lam[0]; lo[1]=lam[1]; lo[2]=0; lo[3]=0;       // lam & low128
  uint64_t hi[4]; hi[0]=lam[2]; hi[1]=lam[3]; hi[2]=0; hi[3]=0;       // lam >> 128
  uint64_t sum[4]; g_add(sum,lo,hi);                                  // 129-bit exact
  // C: c_prod = sum^2 ; apply_shifted_128 Sub.
  uint64_t cprod[8]; g_mul256(cprod,sum,sum); sq_apply_shifted_128(out,cprod,1);
  // A: a_prod = lo^2 ; apply_unshifted Sub, then apply_shifted_128 Add.
  uint64_t aprod[8]; g_mul256(aprod,lo,lo); uint64_t alo[4]; lo256(alo,aprod);
  sq_apply_full(out,alo,1); sq_apply_shifted_128(out,aprod,0);
  // B: b_prod = hi^2 ; apply_shifted_128 Add, then apply_f_times Sub.
  uint64_t bprod[8]; g_mul256(bprod,hi,hi);
  sq_apply_shifted_128(out,bprod,0); sq_apply_f_times(out,bprod,1);
  g_cp(r,out);
}

// ---- GCD truncation primitives (mirror check_gcd_factor's trailmix_gcd_step) ----
__device__ void shift_right_window(uint64_t*v,int width){
  uint64_t mask[4],x[4],xs[4],hi[4]; g_wmask(mask,width); g_and(x,v,mask); g_shr(xs,x,1); g_andn(hi,v,mask); g_or(v,hi,xs);
}
// [v_top < u_top] over top k MSBs of the width window == (u_top > v_top).
__device__ int v_lt_u_trunc(const uint64_t*v,const uint64_t*u,int width,int k){
  int cb=k; if(cb>width)cb=width; if(cb<1)cb=1; int lo=width-cb;
  uint64_t mask[4]; g_wmask(mask,cb);
  uint64_t vs[4],us[4],vt[4],ut[4]; g_shr(vs,v,lo); g_shr(us,u,lo); g_and(vt,vs,mask); g_and(ut,us,mask);
  return g_lt(vt,ut);
}
// cswap of active-width windows of u,v EXCLUDING bit 0.
__device__ void cswap_except_bit0(uint64_t*u,uint64_t*v,int width){
  uint64_t mask[4],mh[4]; g_wmask(mask,width); mh[0]=mask[0]&~1ULL; mh[1]=mask[1]; mh[2]=mask[2]; mh[3]=mask[3];
  uint64_t uh[4],vh[4]; g_and(uh,u,mh); g_and(vh,v,mh);
  uint64_t nu[4],nv[4]; nu[0]=(u[0]&1ULL)|vh[0]; nu[1]=vh[1]; nu[2]=vh[2]; nu[3]=vh[3];
  nv[0]=(v[0]&1ULL)|uh[0]; nv[1]=uh[1]; nv[2]=uh[2]; nv[3]=uh[3]; g_cp(u,nu); g_cp(v,nv);
}
// v -= u over low width-bit window, mod 2^width.
__device__ void sub_window(uint64_t*r,const uint64_t*v,const uint64_t*u,int width){
  uint64_t mask[4],vm[4],um[4],diff[4],hi[4]; g_wmask(mask,width); g_and(vm,v,mask); g_and(um,u,mask);
  g_sub(diff,vm,um); g_and(diff,diff,mask); g_andn(hi,v,mask); g_or(r,hi,diff);
}

// Run the truncated jump=2 divstep on (u=q, v=factor), recording per-step symbol
// bits into sub[]/swp[]/s2a[]/t1a[]. Returns converged (terminal u==1).
__device__ int gcd_transcript(const uint64_t*factor,int iters,
    unsigned char*sub,unsigned char*swp,unsigned char*s2a,unsigned char*t1a){
  uint64_t u[4],v[4]; g_cp(u,SECP_P); g_cp(v,factor);
  for(int step=0; step<iters; step++){
    int cn=tlm_active_width(step);
    uint64_t wmask[4]; g_wmask(wmask,cn); g_and(u,u,wmask); g_and(v,v,wmask);
    int t1=0;
    // 1) shift-first: step0 gated on v even; step>=1 unconditional.
    if(step==0){ t1=!g_bit(v,0); if(t1) shift_right_window(v,cn); }
    else { shift_right_window(v,cn); }
    // 2) s2: shift again while still even.
    int s2=!g_bit(v,0); if(s2) shift_right_window(v,cn);
    // 3) subtracted = v[0].
    int subtracted=g_bit(v,0);
    // 4) swap decision.
    int swap;
    if(step==0){ swap=subtracted; }
    else { int cb=tlm_compare_bits(step,cn); swap = subtracted && v_lt_u_trunc(v,u,cn,cb); }
    // 5) cswap(u,v) except bit0.
    if(swap) cswap_except_bit0(u,v,cn);
    // 6) if subtracted: v -= u (mod 2^cn).
    if(subtracted){ uint64_t r[4]; sub_window(r,v,u,cn); g_cp(v,r); }
    sub[step]=(unsigned char)subtracted; swp[step]=(unsigned char)swap; s2a[step]=(unsigned char)s2; t1a[step]=(unsigned char)t1;
  }
  int fw=tlm_active_width(iters-1); uint64_t fmask[4]; g_wmask(fmask,fw); uint64_t uf[4]; g_and(uf,u,fmask);
  return g_isone(uf);
}

// inverse modular multiply via fused apply replay: returns dy*dx^-1 (circuit value).
__device__ int apply_inverse(uint64_t*outy,const uint64_t*dx,const uint64_t*dy,int iters,
    unsigned char*sub,unsigned char*swp,unsigned char*s2a,unsigned char*t1a){
  int conv=gcd_transcript(dx,iters,sub,swp,s2a,t1a);
  uint64_t y[4],tmp[4]; g_zero(y); g_cp(tmp,dy);
  for(int i=0;i<iters;i++){
    // inverse of 3): halve tmp.
    if(i==0){ if(s2a[i]){uint64_t t[4]; ms_cdouble_rev(t,tmp); g_cp(tmp,t);} if(t1a[i]){uint64_t t[4]; ms_cdouble_rev(t,tmp); g_cp(tmp,t);} }
    else { uint64_t t[4]; ms_fused_dcd_rev(t,s2a[i],tmp); g_cp(tmp,t); }
    // inverse of 2): if swap, swap(y,tmp).
    if(swp[i]){ uint64_t t[4]; g_cp(t,y); g_cp(y,tmp); g_cp(tmp,t); }
    // inverse of 1): if sub, tmp -= y (vented).
    if(sub[i]){ uint64_t t[4]; ms_sub_vented(t,y,tmp); g_cp(tmp,t); }
  }
  g_cp(outy,y); return conv;
}
// forward modular multiply via fused apply replay: returns lam*xv (circuit value).
__device__ int apply_forward(uint64_t*outy,const uint64_t*xv,const uint64_t*lam,int iters,
    unsigned char*sub,unsigned char*swp,unsigned char*s2a,unsigned char*t1a){
  int conv=gcd_transcript(xv,iters,sub,swp,s2a,t1a);
  uint64_t x[4],y[4]; g_cp(x,lam); g_zero(y);
  for(int i=iters-1;i>=0;i--){
    // 1) if sub: y += x (vented).
    if(sub[i]){ uint64_t t[4]; ms_add(t,x,y); g_cp(y,t); }
    // 2) if swap: swap(x,y).
    if(swp[i]){ uint64_t t[4]; g_cp(t,x); g_cp(x,y); g_cp(y,t); }
    // 3) y := 2*(1+s2)*y.
    if(i==0){ if(t1a[i]){uint64_t t[4]; ms_cdouble(t,y); g_cp(y,t);} if(s2a[i]){uint64_t t[4]; ms_cdouble(t,y); g_cp(y,t);} }
    else { uint64_t t[4]; ms_fused_dcd(t,s2a[i],y); g_cp(y,t); }
  }
  g_cp(outy,y); return conv;
}

// full ec_add classical replay with truncation; returns (rx,ry) and gcd_ok.
__device__ int replay_ec_add(const uint64_t*px,const uint64_t*py,const uint64_t*qx,const uint64_t*qy,
    int iters,uint64_t*rx,uint64_t*ry,
    unsigned char*sub,unsigned char*swp,unsigned char*s2a,unsigned char*t1a){
  uint64_t x2[4],y2[4];
  ms_sub_vented(x2,qx,px);     // dx = px - qx (vented)
  ms_sub_vented(y2,qy,py);     // dy = py - qy (vented)
  uint64_t dx[4]; g_cp(dx,x2);
  uint64_t lam[4]; int ok1=apply_inverse(lam,dx,y2,iters,sub,swp,s2a,t1a);
  g_cp(y2,lam);                // y2 = lambda
  g_cp(x2,dx);                 // x2 = dx restored
  uint64_t t3[4]; times3_mod_q(t3,qx); uint64_t tmpx[4]; ms_add_exact(tmpx,t3,x2); g_cp(x2,tmpx); // x2 += 3*qx (exact)
  uint64_t sq[4]; square_sub_pieces_real(sq,y2,x2); g_cp(x2,sq);   // x2 -= lambda^2 (trunc)
  uint64_t prod[4]; int ok2=apply_forward(prod,x2,y2,iters,sub,swp,s2a,t1a);
  g_cp(y2,prod);
  uint64_t ty[4]; ms_sub_vented(ty,qy,y2); g_cp(y2,ty);            // y2 = prod - qy
  uint64_t tx[4]; ms_sub_vented(tx,qx,x2); ms_neg(x2,tx);          // x2 = q - (x2 - qx)
  g_cp(rx,x2); g_cp(ry,y2);
  return ok1 && ok2;
}

// exact affine point sum R = P + Q (ground truth), canonical in [0,p).
// uses field.cuh modular inverse/mul/sqr (mod p == mod q). dx must be nonzero.
__device__ void affine_add_exact(const uint64_t*px,const uint64_t*py,const uint64_t*qx,const uint64_t*qy,
    uint64_t*ex,uint64_t*ey){
  uint64_t dx[4],dy[4]; _ModSub256(dx,(uint64_t*)px,(uint64_t*)qx); _ModSub256(dy,(uint64_t*)py,(uint64_t*)qy);
  uint64_t inv[5]; inv[0]=dx[0];inv[1]=dx[1];inv[2]=dx[2];inv[3]=dx[3];inv[4]=0; _ModInv(inv);
  uint64_t lam[4]; _ModMult(lam,dy,inv); canon(lam);
  uint64_t lam2[4]; _ModSqr(lam2,lam); canon(lam2);
  uint64_t rx[4]; _ModSub256(rx,lam2,(uint64_t*)px); _ModSub256(rx,rx,(uint64_t*)qx); canon(rx);   // lam^2 - px - qx
  uint64_t pmr[4],m[4]; _ModSub256(pmr,(uint64_t*)px,rx); _ModMult(m,lam,pmr); canon(m);
  uint64_t ry[4]; _ModSub256(ry,m,(uint64_t*)py); canon(ry);                                      // lam*(px-rx) - py
  g_cp(ex,rx); g_cp(ey,ry);
}

// PUBLIC: is this shot CLASSICALLY HARD under the trailmix escape model?
// returns 1 if HARD, 0 if clean. P=(px,py), Q=(qx,qy); assumes px!=qx, both finite.
__device__ int check_point_add_escape(const uint64_t*px,const uint64_t*py,const uint64_t*qx,const uint64_t*qy,int iters){
  unsigned char sub[TLM_ITERS],swp[TLM_ITERS],s2a[TLM_ITERS],t1a[TLM_ITERS];
  uint64_t rx[4],ry[4];
  int gcd_ok=replay_ec_add(px,py,qx,qy,iters,rx,ry,sub,swp,s2a,t1a);
  if(!gcd_ok) return 1;
  uint64_t ex[4],ey[4]; affine_add_exact(px,py,qx,qy,ex,ey);
  return (!g_eq(rx,ex) || !g_eq(ry,ey)) ? 1 : 0;
}

// validation kernel: per-input (px,py,qx,qy) hard flag (mirrors check_point_add_escape).
extern "C" __global__ void test_escape(const uint64_t*pts,int iters,int n,int*outhard){
  int i=blockIdx.x*blockDim.x+threadIdx.x; if(i>=n)return;
  const uint64_t*b=pts+(size_t)i*16;
  outhard[i]=check_point_add_escape(b,b+4,b+8,b+12,iters);
}
