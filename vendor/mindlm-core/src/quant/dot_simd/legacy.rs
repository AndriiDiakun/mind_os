use super::shared::{half_scale, high_mask, horizontal_sum, signed8};
use core::arch::x86_64::*;

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q4_0_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let eight = _mm256_set1_ps(8.0);
    let nibble = _mm_set1_epi8(0x0F);

    for (block, values) in src.chunks_exact(18).zip(input.chunks_exact(32)) {
        let scale = half_scale(u16::from_le_bytes([block[0], block[1]]));
        let offset = _mm256_mul_ps(scale, eight);
        let raw = _mm_loadu_si128(block[2..18].as_ptr() as *const __m128i);
        let low = _mm_and_si128(raw, nibble);
        let high = _mm_and_si128(_mm_srli_epi16(raw, 4), nibble);
        let values = values.as_ptr();
        let q0 = _mm256_fmsub_ps(_mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(low)), scale, offset);
        let q1 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_srli_si128(low, 8))),
            scale,
            offset,
        );
        let q2 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(high)),
            scale,
            offset,
        );
        let q3 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_srli_si128(high, 8))),
            scale,
            offset,
        );
        acc0 = _mm256_fmadd_ps(q0, _mm256_loadu_ps(values), acc0);
        acc1 = _mm256_fmadd_ps(q1, _mm256_loadu_ps(values.add(8)), acc1);
        acc2 = _mm256_fmadd_ps(q2, _mm256_loadu_ps(values.add(16)), acc2);
        acc3 = _mm256_fmadd_ps(q3, _mm256_loadu_ps(values.add(24)), acc3);
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_0_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let sixteen = _mm256_set1_ps(16.0);
    let nibble = _mm_set1_epi8(0x0F);

    for (block, values) in src.chunks_exact(22).zip(input.chunks_exact(32)) {
        let scale = half_scale(u16::from_le_bytes([block[0], block[1]]));
        let offset = _mm256_mul_ps(scale, sixteen);
        let bits = u32::from_le_bytes([block[2], block[3], block[4], block[5]]);
        let raw = _mm_loadu_si128(block[6..22].as_ptr() as *const __m128i);
        let low = _mm_or_si128(_mm_and_si128(raw, nibble), high_mask(bits, 0, 8));
        let high = _mm_or_si128(
            _mm_and_si128(_mm_srli_epi16(raw, 4), nibble),
            high_mask(bits, 16, 24),
        );
        let values = values.as_ptr();
        let q0 = _mm256_fmsub_ps(_mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(low)), scale, offset);
        let q1 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_srli_si128(low, 8))),
            scale,
            offset,
        );
        let q2 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(high)),
            scale,
            offset,
        );
        let q3 = _mm256_fmsub_ps(
            _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(_mm_srli_si128(high, 8))),
            scale,
            offset,
        );
        acc0 = _mm256_fmadd_ps(q0, _mm256_loadu_ps(values), acc0);
        acc1 = _mm256_fmadd_ps(q1, _mm256_loadu_ps(values.add(8)), acc1);
        acc2 = _mm256_fmadd_ps(q2, _mm256_loadu_ps(values.add(16)), acc2);
        acc3 = _mm256_fmadd_ps(q3, _mm256_loadu_ps(values.add(24)), acc3);
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q8_0_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();

    for (block, values) in src.chunks_exact(34).zip(input.chunks_exact(32)) {
        let scale = half_scale(u16::from_le_bytes([block[0], block[1]]));
        let quants = block[2..34].as_ptr();
        let values = values.as_ptr();
        let q0 = _mm256_cvtepi32_ps(signed8(quants));
        let q1 = _mm256_cvtepi32_ps(signed8(quants.add(8)));
        let q2 = _mm256_cvtepi32_ps(signed8(quants.add(16)));
        let q3 = _mm256_cvtepi32_ps(signed8(quants.add(24)));
        acc0 = _mm256_fmadd_ps(_mm256_mul_ps(q0, scale), _mm256_loadu_ps(values), acc0);
        acc1 = _mm256_fmadd_ps(
            _mm256_mul_ps(q1, scale),
            _mm256_loadu_ps(values.add(8)),
            acc1,
        );
        acc2 = _mm256_fmadd_ps(
            _mm256_mul_ps(q2, scale),
            _mm256_loadu_ps(values.add(16)),
            acc2,
        );
        acc3 = _mm256_fmadd_ps(
            _mm256_mul_ps(q3, scale),
            _mm256_loadu_ps(values.add(24)),
            acc3,
        );
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q8_0_pair(src: &[u8], first: &[f32], second: &[f32]) -> (f32, f32) {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let mut acc4 = _mm256_setzero_ps();
    let mut acc5 = _mm256_setzero_ps();
    let mut acc6 = _mm256_setzero_ps();
    let mut acc7 = _mm256_setzero_ps();

    for (block, (left, right)) in src
        .chunks_exact(34)
        .zip(first.chunks_exact(32).zip(second.chunks_exact(32)))
    {
        let scale = half_scale(u16::from_le_bytes([block[0], block[1]]));
        let quants = block[2..34].as_ptr();
        let left = left.as_ptr();
        let right = right.as_ptr();
        let q0 = _mm256_mul_ps(_mm256_cvtepi32_ps(signed8(quants)), scale);
        let q1 = _mm256_mul_ps(_mm256_cvtepi32_ps(signed8(quants.add(8))), scale);
        let q2 = _mm256_mul_ps(_mm256_cvtepi32_ps(signed8(quants.add(16))), scale);
        let q3 = _mm256_mul_ps(_mm256_cvtepi32_ps(signed8(quants.add(24))), scale);
        acc0 = _mm256_fmadd_ps(q0, _mm256_loadu_ps(left), acc0);
        acc1 = _mm256_fmadd_ps(q1, _mm256_loadu_ps(left.add(8)), acc1);
        acc2 = _mm256_fmadd_ps(q2, _mm256_loadu_ps(left.add(16)), acc2);
        acc3 = _mm256_fmadd_ps(q3, _mm256_loadu_ps(left.add(24)), acc3);
        acc4 = _mm256_fmadd_ps(q0, _mm256_loadu_ps(right), acc4);
        acc5 = _mm256_fmadd_ps(q1, _mm256_loadu_ps(right.add(8)), acc5);
        acc6 = _mm256_fmadd_ps(q2, _mm256_loadu_ps(right.add(16)), acc6);
        acc7 = _mm256_fmadd_ps(q3, _mm256_loadu_ps(right.add(24)), acc7);
    }

    (
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(acc0, acc1),
            _mm256_add_ps(acc2, acc3),
        )),
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(acc4, acc5),
            _mm256_add_ps(acc6, acc7),
        )),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q4_0_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q4_0_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q5_0_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q5_0_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q8_0_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q8_0_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q8_0_rows_batch(
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) {
    let row_len = row_bytes / 34 * 32;
    for (index, row) in weights.chunks_exact(row_bytes).enumerate() {
        let out_row = &mut out[index * tokens..(index + 1) * tokens];
        let mut token = 0;
        while token + 1 < tokens {
            let (first, second) = q8_0_pair(
                row,
                &inputs[token * row_len..(token + 1) * row_len],
                &inputs[(token + 1) * row_len..(token + 2) * row_len],
            );
            out_row[token] = first;
            out_row[token + 1] = second;
            token += 2;
        }
        if token < tokens {
            out_row[token] = q8_0_row(row, &inputs[token * row_len..(token + 1) * row_len]);
        }
    }
}
