use core::arch::x86_64::*;

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn madd_to_f32(weights: __m256i, quants: __m256i, ones: __m256i) -> __m256 {
    let pairs = _mm256_maddubs_epi16(weights, quants);
    let sums = _mm256_madd_epi16(pairs, ones);
    _mm256_cvtepi32_ps(sums)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn load_quants(ptr: *const i8) -> __m256i {
    _mm256_loadu_si256(ptr as *const __m256i)
}
