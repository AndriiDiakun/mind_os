use core::arch::x86_64::*;

use crate::quant::half::{encode_f16, f16};

#[target_feature(enable = "avx2,f16c")]
pub(super) unsafe fn encode_half_avx2(src: &[f32], dst: &mut [u16]) {
    let len = src.len();
    let mut index = 0usize;
    while index + 8 <= len {
        let floats = _mm256_loadu_ps(src.as_ptr().add(index));
        let halves = _mm256_cvtps_ph(floats, 0);
        _mm_storeu_si128(dst.as_mut_ptr().add(index) as *mut __m128i, halves);
        index += 8;
    }
    while index < len {
        dst[index] = encode_f16(src[index]);
        index += 1;
    }
}

#[inline]
#[target_feature(enable = "f16c")]
unsafe fn load_half8(ptr: *const u16) -> __m256 {
    _mm256_cvtph_ps(_mm_loadu_si128(ptr as *const __m128i))
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn dot_half_avx2(query: &[f32], key: &[u16]) -> f32 {
    let len = query.len().min(key.len());
    let mut acc = _mm256_setzero_ps();
    let mut index = 0usize;
    while index + 8 <= len {
        let q = _mm256_loadu_ps(query.as_ptr().add(index));
        let k = load_half8(key.as_ptr().add(index));
        acc = _mm256_fmadd_ps(q, k, acc);
        index += 8;
    }
    let mut sum = horizontal_sum(acc);
    while index < len {
        sum += *query.get_unchecked(index) * f16(*key.get_unchecked(index));
        index += 1;
    }
    sum
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn add_scaled_half_avx2(out: &mut [f32], value: &[u16], weight: f32) {
    let len = out.len().min(value.len());
    let scale = _mm256_set1_ps(weight);
    let mut index = 0usize;
    while index + 8 <= len {
        let current = _mm256_loadu_ps(out.as_ptr().add(index));
        let item = load_half8(value.as_ptr().add(index));
        let result = _mm256_fmadd_ps(scale, item, current);
        _mm256_storeu_ps(out.as_mut_ptr().add(index), result);
        index += 8;
    }
    while index < len {
        *out.get_unchecked_mut(index) += weight * f16(*value.get_unchecked(index));
        index += 1;
    }
}

#[allow(clippy::too_many_arguments)]
#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn scores_group7_avx2(
    query: &[f32],
    first_head: usize,
    head_dim: usize,
    keys: &[u16],
    key_offset: usize,
    kv_dim: usize,
    start: usize,
    len: usize,
    capacity: usize,
    scores: &mut [f32],
    scale: f32,
) {
    let q0 = query.as_ptr().add(first_head * head_dim);
    let q1 = q0.add(head_dim);
    let q2 = q1.add(head_dim);
    let q3 = q2.add(head_dim);
    let q4 = q3.add(head_dim);
    let q5 = q4.add(head_dim);
    let q6 = q5.add(head_dim);
    for token in start..len {
        let key_ptr = keys.as_ptr().add(token * kv_dim + key_offset);
        let mut s0 = _mm256_setzero_ps();
        let mut s1 = _mm256_setzero_ps();
        let mut s2 = _mm256_setzero_ps();
        let mut s3 = _mm256_setzero_ps();
        let mut s4 = _mm256_setzero_ps();
        let mut s5 = _mm256_setzero_ps();
        let mut s6 = _mm256_setzero_ps();
        let mut chunk = 0usize;
        while chunk < head_dim {
            let key = load_half8(key_ptr.add(chunk));
            s0 = _mm256_fmadd_ps(_mm256_loadu_ps(q0.add(chunk)), key, s0);
            s1 = _mm256_fmadd_ps(_mm256_loadu_ps(q1.add(chunk)), key, s1);
            s2 = _mm256_fmadd_ps(_mm256_loadu_ps(q2.add(chunk)), key, s2);
            s3 = _mm256_fmadd_ps(_mm256_loadu_ps(q3.add(chunk)), key, s3);
            s4 = _mm256_fmadd_ps(_mm256_loadu_ps(q4.add(chunk)), key, s4);
            s5 = _mm256_fmadd_ps(_mm256_loadu_ps(q5.add(chunk)), key, s5);
            s6 = _mm256_fmadd_ps(_mm256_loadu_ps(q6.add(chunk)), key, s6);
            chunk += 8;
        }
        let base = first_head * capacity + token;
        scores[base] = horizontal_sum(s0) * scale;
        scores[base + capacity] = horizontal_sum(s1) * scale;
        scores[base + capacity * 2] = horizontal_sum(s2) * scale;
        scores[base + capacity * 3] = horizontal_sum(s3) * scale;
        scores[base + capacity * 4] = horizontal_sum(s4) * scale;
        scores[base + capacity * 5] = horizontal_sum(s5) * scale;
        scores[base + capacity * 6] = horizontal_sum(s6) * scale;
    }
}

#[allow(clippy::too_many_arguments)]
#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn accumulate_group7_avx2(
    out: &mut [f32],
    first_head: usize,
    head_dim: usize,
    values: &[u16],
    value_offset: usize,
    kv_dim: usize,
    start: usize,
    len: usize,
    capacity: usize,
    scores: &[f32],
) {
    let mut chunk = 0usize;
    while chunk < head_dim {
        let value_base = values.as_ptr().add(value_offset + chunk);
        let mut a0 = _mm256_setzero_ps();
        let mut a1 = _mm256_setzero_ps();
        let mut a2 = _mm256_setzero_ps();
        let mut a3 = _mm256_setzero_ps();
        let mut a4 = _mm256_setzero_ps();
        let mut a5 = _mm256_setzero_ps();
        let mut a6 = _mm256_setzero_ps();
        for token in start..len {
            let value = load_half8(value_base.add(token * kv_dim));
            let base = first_head * capacity + token;
            a0 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base]), value, a0);
            a1 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity]), value, a1);
            a2 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity * 2]), value, a2);
            a3 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity * 3]), value, a3);
            a4 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity * 4]), value, a4);
            a5 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity * 5]), value, a5);
            a6 = _mm256_fmadd_ps(_mm256_set1_ps(scores[base + capacity * 6]), value, a6);
        }
        let out_base = out.as_mut_ptr().add(first_head * head_dim + chunk);
        _mm256_storeu_ps(out_base, a0);
        _mm256_storeu_ps(out_base.add(head_dim), a1);
        _mm256_storeu_ps(out_base.add(head_dim * 2), a2);
        _mm256_storeu_ps(out_base.add(head_dim * 3), a3);
        _mm256_storeu_ps(out_base.add(head_dim * 4), a4);
        _mm256_storeu_ps(out_base.add(head_dim * 5), a5);
        _mm256_storeu_ps(out_base.add(head_dim * 6), a6);
        chunk += 8;
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn horizontal_sum(value: __m256) -> f32 {
    let low = _mm256_castps256_ps128(value);
    let high = _mm256_extractf128_ps(value, 1);
    let sum = _mm_add_ps(low, high);
    let sum = _mm_hadd_ps(sum, sum);
    let sum = _mm_hadd_ps(sum, sum);
    _mm_cvtss_f32(sum)
}
