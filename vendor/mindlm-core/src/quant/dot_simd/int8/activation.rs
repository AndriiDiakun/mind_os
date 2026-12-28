use crate::quant::prepared::PreparedInput;
use crate::quant::QuantError;
use core::arch::x86_64::*;

#[target_feature(enable = "avx2")]
unsafe fn sum16(first: __m256i, second: __m256i) -> i32 {
    let sum = _mm256_add_epi32(first, second);
    let low = _mm256_castsi256_si128(sum);
    let high = _mm256_extracti128_si256(sum, 1);
    let reduced = _mm_add_epi32(low, high);
    let reduced = _mm_hadd_epi32(reduced, reduced);
    let reduced = _mm_hadd_epi32(reduced, reduced);
    _mm_cvtsi128_si32(reduced)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn pack_quants(value: __m256, lower: __m256, upper: __m256) -> __m256i {
    let clamped = _mm256_max_ps(lower, _mm256_min_ps(upper, value));
    _mm256_cvtps_epi32(clamped)
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn store8(destination: *mut i8, value: __m256i) {
    let low = _mm256_castsi256_si128(value);
    let high = _mm256_extracti128_si256(value, 1);
    let packed16 = _mm_packs_epi32(low, high);
    let packed8 = _mm_packs_epi16(packed16, packed16);
    _mm_storel_epi64(destination as *mut __m128i, packed8);
}

#[target_feature(enable = "avx2")]
pub(crate) unsafe fn prepare_avx2(
    input: &[f32],
    prepared: &mut PreparedInput,
) -> Result<(), QuantError> {
    let blocks = input.len() / 32;
    prepared.reset_output(blocks)?;
    let sign_mask = _mm256_set1_ps(-0.0);
    let lower = _mm256_set1_ps(-127.0);
    let upper = _mm256_set1_ps(127.0);
    let ones = _mm256_set1_epi16(1);
    let ones8 = _mm256_set1_epi8(1);

    for block in 0..blocks {
        let source = input.as_ptr().add(block * 32);
        let v0 = _mm256_loadu_ps(source);
        let v1 = _mm256_loadu_ps(source.add(8));
        let v2 = _mm256_loadu_ps(source.add(16));
        let v3 = _mm256_loadu_ps(source.add(24));

        let a0 = _mm256_andnot_ps(sign_mask, v0);
        let a1 = _mm256_andnot_ps(sign_mask, v1);
        let a2 = _mm256_andnot_ps(sign_mask, v2);
        let a3 = _mm256_andnot_ps(sign_mask, v3);
        let max_vector = _mm256_max_ps(_mm256_max_ps(a0, a1), _mm256_max_ps(a2, a3));
        let mut max_values = [0f32; 8];
        _mm256_storeu_ps(max_values.as_mut_ptr(), max_vector);
        let mut max = 0f32;
        for &value in &max_values {
            if value > max {
                max = value;
            }
        }

        let (scale, inv) = if max > 0.0 {
            (max / 127.0, 127.0 / max)
        } else {
            (0.0, 0.0)
        };
        let inv_vector = _mm256_set1_ps(inv);
        let q0 = pack_quants(_mm256_mul_ps(v0, inv_vector), lower, upper);
        let q1 = pack_quants(_mm256_mul_ps(v1, inv_vector), lower, upper);
        let q2 = pack_quants(_mm256_mul_ps(v2, inv_vector), lower, upper);
        let q3 = pack_quants(_mm256_mul_ps(v3, inv_vector), lower, upper);

        let destination = prepared.values.as_mut_ptr().add(block * 32);
        store8(destination, q0);
        store8(destination.add(8), q1);
        store8(destination.add(16), q2);
        store8(destination.add(24), q3);

        let quants = _mm256_loadu_si256(destination as *const __m256i);
        let pairs = _mm256_maddubs_epi16(ones8, quants);
        let sums = _mm256_madd_epi16(pairs, ones);
        let offset = _mm256_slli_epi32(sums, 4);
        _mm256_storeu_si256(
            prepared.offsets.as_mut_ptr().add(block * 8) as *mut __m256i,
            offset,
        );

        let left = sum16(q0, q1);
        let right = sum16(q2, q3);
        prepared.push_meta(scale, left, right)?;
    }
    Ok(())
}
