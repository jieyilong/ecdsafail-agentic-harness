// ============================================================================
// field_backend.cuh — REQUIRED secp256k1 GPU field-arithmetic backend (STUB).
//
// The CUDA kernels in this crate (points.cu, gcd.cu, hunt.cu, hunt_phase.cu)
// call a generic secp256k1 field-arithmetic interface. This crate deliberately
// does NOT ship an implementation, so it carries no third-party license.
//
// To build the GPU hunt, supply a backend that defines the symbols below and
// put it in this file (or make this file #include yours). Any implementation
// works — the kernels depend on the interface, not on a specific library:
//   - bitcoin-core/secp256k1   (MIT)     https://github.com/bitcoin-core/secp256k1
//   - VanitySearch  GPUMath.h  (GPL-3.0) https://github.com/JeanLucPons/VanitySearch
//     (note: GPL-3.0 is copyleft — using it makes your built binary GPL.)
//
// Operands are 256-bit little-endian, uint64_t[4] (products use [5]/[8]).
// All modular ops are mod p = the secp256k1 field prime (which equals mod q
// for the values this filter handles).
//
// Required device functions:
//   __device__ void _ModMult (uint64_t* r, const uint64_t* a, const uint64_t* b); // r = a*b mod p
//   __device__ void _ModSqr  (uint64_t* r, const uint64_t* a);                    // r = a^2 mod p
//   __device__ void _ModAdd256(uint64_t* r, const uint64_t* a, const uint64_t* b);// r = a+b mod p
//   __device__ void _ModSub256(uint64_t* r, const uint64_t* a, const uint64_t* b);// r = a-b mod p
//   __device__ void _ModInv  (uint64_t* r);                                       // r = r^-1 mod p (in place)
//
// Required carry-chain / wide-multiply macros:
//   UADDO1/UADDC1/UADD1   — 64-bit add with carry-out / carry-in / final
//   USUBO1/USUBC1/USUB1   — 64-bit subtract with borrow-out / borrow-in / final
//   UMult(r, a, b)        — r[0..4] = a[0..3] * b  (256x64 -> 320-bit)
// ============================================================================

#error "Provide a secp256k1 GPU field backend: fill in src/field_backend.cuh (see gpu-nonce/README.md)."
