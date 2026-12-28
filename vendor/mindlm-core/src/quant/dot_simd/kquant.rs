use super::shared::{half_scalar, half_scale, horizontal_sum, nibbles8};
use crate::quant::kquant::{
    scale_min, BLOCK_ELEMENTS, Q4_K_BLOCK_BYTES, Q5_K_BLOCK_BYTES, Q6_K_BLOCK_BYTES,
};
use core::arch::x86_64::*;

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q4_k_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = [_mm256_setzero_ps(); 4];

    for (block, values) in src
        .chunks_exact(Q4_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
    {
        let scale = half_scalar(u16::from_le_bytes([block[0], block[1]]));
        let minimum = half_scalar(u16::from_le_bytes([block[2], block[3]]));
        let scales = &block[4..16];
        let quants = block[16..144].as_ptr();
        let values = values.as_ptr();

        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, group * 2);
            let (scale1, min1) = scale_min(scales, group * 2 + 1);
            let factor0 = _mm256_set1_ps(scale * scale0 as f32);
            let offset0 = _mm256_set1_ps(minimum * min0 as f32);
            let factor1 = _mm256_set1_ps(scale * scale1 as f32);
            let offset1 = _mm256_set1_ps(minimum * min1 as f32);
            let chunk = quants.add(group * 32);
            let base = group * 64;

            for (sub, slot) in acc.iter_mut().enumerate() {
                let low = _mm256_cvtepi32_ps(nibbles8(chunk.add(sub * 8), false));
                let low = _mm256_fmsub_ps(low, factor0, offset0);
                *slot = _mm256_fmadd_ps(low, _mm256_loadu_ps(values.add(base + sub * 8)), *slot);

                let high = _mm256_cvtepi32_ps(nibbles8(chunk.add(sub * 8), true));
                let high = _mm256_fmsub_ps(high, factor1, offset1);
                *slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(values.add(base + 32 + sub * 8)),
                    *slot,
                );
            }
        }
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc[0], acc[1]),
        _mm256_add_ps(acc[2], acc[3]),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q4_k_pair(src: &[u8], first: &[f32], second: &[f32]) -> (f32, f32) {
    let mut acc = [_mm256_setzero_ps(); 4];
    let mut other = [_mm256_setzero_ps(); 4];

    for (block, (left, right)) in src.chunks_exact(Q4_K_BLOCK_BYTES).zip(
        first
            .chunks_exact(BLOCK_ELEMENTS)
            .zip(second.chunks_exact(BLOCK_ELEMENTS)),
    ) {
        let scale = half_scalar(u16::from_le_bytes([block[0], block[1]]));
        let minimum = half_scalar(u16::from_le_bytes([block[2], block[3]]));
        let scales = &block[4..16];
        let quants = block[16..144].as_ptr();
        let left = left.as_ptr();
        let right = right.as_ptr();

        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, group * 2);
            let (scale1, min1) = scale_min(scales, group * 2 + 1);
            let factor0 = _mm256_set1_ps(scale * scale0 as f32);
            let offset0 = _mm256_set1_ps(minimum * min0 as f32);
            let factor1 = _mm256_set1_ps(scale * scale1 as f32);
            let offset1 = _mm256_set1_ps(minimum * min1 as f32);
            let chunk = quants.add(group * 32);
            let base = group * 64;

            for (sub, (first_slot, second_slot)) in acc.iter_mut().zip(other.iter_mut()).enumerate()
            {
                let low = _mm256_cvtepi32_ps(nibbles8(chunk.add(sub * 8), false));
                let low = _mm256_fmsub_ps(low, factor0, offset0);
                *first_slot =
                    _mm256_fmadd_ps(low, _mm256_loadu_ps(left.add(base + sub * 8)), *first_slot);
                *second_slot = _mm256_fmadd_ps(
                    low,
                    _mm256_loadu_ps(right.add(base + sub * 8)),
                    *second_slot,
                );

                let high = _mm256_cvtepi32_ps(nibbles8(chunk.add(sub * 8), true));
                let high = _mm256_fmsub_ps(high, factor1, offset1);
                *first_slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(left.add(base + 32 + sub * 8)),
                    *first_slot,
                );
                *second_slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(right.add(base + 32 + sub * 8)),
                    *second_slot,
                );
            }
        }
    }

    (
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(acc[0], acc[1]),
            _mm256_add_ps(acc[2], acc[3]),
        )),
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(other[0], other[1]),
            _mm256_add_ps(other[2], other[3]),
        )),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q4_k_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q4_k_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q4_k_rows_batch(
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) {
    let row_len = row_bytes / Q4_K_BLOCK_BYTES * BLOCK_ELEMENTS;
    for (index, row) in weights.chunks_exact(row_bytes).enumerate() {
        let out_row = &mut out[index * tokens..(index + 1) * tokens];
        let mut token = 0;
        while token + 1 < tokens {
            let (first, second) = q4_k_pair(
                row,
                &inputs[token * row_len..(token + 1) * row_len],
                &inputs[(token + 1) * row_len..(token + 2) * row_len],
            );
            out_row[token] = first;
            out_row[token + 1] = second;
            token += 2;
        }
        if token < tokens {
            out_row[token] = q4_k_row(row, &inputs[token * row_len..(token + 1) * row_len]);
        }
    }
}

#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn q5_quants8(ql: *const u8, qh: *const u8, mask: u8, high_nibble: bool) -> __m256 {
    let raw = _mm_loadl_epi64(ql as *const __m128i);
    let nibble = if high_nibble {
        _mm_and_si128(_mm_srli_epi16(raw, 4), _mm_set1_epi8(0x0F))
    } else {
        _mm_and_si128(raw, _mm_set1_epi8(0x0F))
    };
    let raw_high = _mm_loadl_epi64(qh as *const __m128i);
    let bit = _mm_set1_epi8(mask as i8);
    let selected = _mm_cmpeq_epi8(_mm_and_si128(raw_high, bit), bit);
    let high = _mm_and_si128(selected, _mm_set1_epi8(0x10));
    let quant = _mm_or_si128(nibble, high);
    _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(quant))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_k_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = [_mm256_setzero_ps(); 4];

    for (block, values) in src
        .chunks_exact(Q5_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
    {
        let scale = half_scalar(u16::from_le_bytes([block[0], block[1]]));
        let minimum = half_scalar(u16::from_le_bytes([block[2], block[3]]));
        let scales = &block[4..16];
        let qh = block[16..48].as_ptr();
        let quants = block[48..176].as_ptr();
        let values = values.as_ptr();
        let mut u1 = 1u8;
        let mut u2 = 2u8;

        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, group * 2);
            let (scale1, min1) = scale_min(scales, group * 2 + 1);
            let factor0 = _mm256_set1_ps(scale * scale0 as f32);
            let offset0 = _mm256_set1_ps(minimum * min0 as f32);
            let factor1 = _mm256_set1_ps(scale * scale1 as f32);
            let offset1 = _mm256_set1_ps(minimum * min1 as f32);
            let chunk = quants.add(group * 32);
            let base = group * 64;

            for (sub, slot) in acc.iter_mut().enumerate() {
                let low = q5_quants8(chunk.add(sub * 8), qh.add(sub * 8), u1, false);
                let low = _mm256_fmsub_ps(low, factor0, offset0);
                *slot = _mm256_fmadd_ps(low, _mm256_loadu_ps(values.add(base + sub * 8)), *slot);

                let high = q5_quants8(chunk.add(sub * 8), qh.add(sub * 8), u2, true);
                let high = _mm256_fmsub_ps(high, factor1, offset1);
                *slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(values.add(base + 32 + sub * 8)),
                    *slot,
                );
            }
            u1 <<= 2;
            u2 <<= 2;
        }
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc[0], acc[1]),
        _mm256_add_ps(acc[2], acc[3]),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_k_pair(src: &[u8], first: &[f32], second: &[f32]) -> (f32, f32) {
    let mut acc = [_mm256_setzero_ps(); 4];
    let mut other = [_mm256_setzero_ps(); 4];

    for (block, (left, right)) in src.chunks_exact(Q5_K_BLOCK_BYTES).zip(
        first
            .chunks_exact(BLOCK_ELEMENTS)
            .zip(second.chunks_exact(BLOCK_ELEMENTS)),
    ) {
        let scale = half_scalar(u16::from_le_bytes([block[0], block[1]]));
        let minimum = half_scalar(u16::from_le_bytes([block[2], block[3]]));
        let scales = &block[4..16];
        let qh = block[16..48].as_ptr();
        let quants = block[48..176].as_ptr();
        let left = left.as_ptr();
        let right = right.as_ptr();
        let mut u1 = 1u8;
        let mut u2 = 2u8;

        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, group * 2);
            let (scale1, min1) = scale_min(scales, group * 2 + 1);
            let factor0 = _mm256_set1_ps(scale * scale0 as f32);
            let offset0 = _mm256_set1_ps(minimum * min0 as f32);
            let factor1 = _mm256_set1_ps(scale * scale1 as f32);
            let offset1 = _mm256_set1_ps(minimum * min1 as f32);
            let chunk = quants.add(group * 32);
            let base = group * 64;

            for (sub, (first_slot, second_slot)) in acc.iter_mut().zip(other.iter_mut()).enumerate()
            {
                let low = q5_quants8(chunk.add(sub * 8), qh.add(sub * 8), u1, false);
                let low = _mm256_fmsub_ps(low, factor0, offset0);
                *first_slot =
                    _mm256_fmadd_ps(low, _mm256_loadu_ps(left.add(base + sub * 8)), *first_slot);
                *second_slot = _mm256_fmadd_ps(
                    low,
                    _mm256_loadu_ps(right.add(base + sub * 8)),
                    *second_slot,
                );

                let high = q5_quants8(chunk.add(sub * 8), qh.add(sub * 8), u2, true);
                let high = _mm256_fmsub_ps(high, factor1, offset1);
                *first_slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(left.add(base + 32 + sub * 8)),
                    *first_slot,
                );
                *second_slot = _mm256_fmadd_ps(
                    high,
                    _mm256_loadu_ps(right.add(base + 32 + sub * 8)),
                    *second_slot,
                );
            }
            u1 <<= 2;
            u2 <<= 2;
        }
    }

    (
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(acc[0], acc[1]),
            _mm256_add_ps(acc[2], acc[3]),
        )),
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(other[0], other[1]),
            _mm256_add_ps(other[2], other[3]),
        )),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q5_k_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q5_k_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q5_k_rows_batch(
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) {
    let row_len = row_bytes / Q5_K_BLOCK_BYTES * BLOCK_ELEMENTS;
    for (index, row) in weights.chunks_exact(row_bytes).enumerate() {
        let out_row = &mut out[index * tokens..(index + 1) * tokens];
        let mut token = 0;
        while token + 1 < tokens {
            let (first, second) = q5_k_pair(
                row,
                &inputs[token * row_len..(token + 1) * row_len],
                &inputs[(token + 1) * row_len..(token + 2) * row_len],
            );
            out_row[token] = first;
            out_row[token + 1] = second;
            token += 2;
        }
        if token < tokens {
            out_row[token] = q5_k_row(row, &inputs[token * row_len..(token + 1) * row_len]);
        }
    }
}

#[derive(Clone, Copy)]
struct Weighting {
    factor: __m256,
    offset: __m256,
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_quants(
    low: *const u8,
    high: *const u8,
    shift: i32,
    upper: bool,
    weighting: Weighting,
) -> __m256 {
    let raw_low = _mm_loadl_epi64(low as *const __m128i);
    let raw_high = _mm_loadl_epi64(high as *const __m128i);
    let low_nibble = if upper {
        _mm_and_si128(_mm_srli_epi16(raw_low, 4), _mm_set1_epi8(0x0F))
    } else {
        _mm_and_si128(raw_low, _mm_set1_epi8(0x0F))
    };
    let high_bits = _mm_and_si128(
        _mm_srl_epi16(raw_high, _mm_cvtsi32_si128(shift)),
        _mm_set1_epi8(0x03),
    );
    let q = _mm_or_si128(low_nibble, _mm_slli_epi16(high_bits, 4));
    let q = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(q));
    _mm256_fmsub_ps(q, weighting.factor, weighting.offset)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_vector(
    low: *const u8,
    high: *const u8,
    shift: i32,
    upper: bool,
    weighting: Weighting,
    values: *const f32,
    acc: __m256,
) -> __m256 {
    let q = q6_quants(low, high, shift, upper, weighting);
    _mm256_fmadd_ps(q, _mm256_loadu_ps(values), acc)
}

struct Stream {
    low: *const u8,
    high: *const u8,
    values: *const f32,
    shift: i32,
    upper: bool,
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_stream(
    stream: Stream,
    factors: &[f32; 16],
    index: usize,
    acc0: __m256,
    acc1: __m256,
) -> (__m256, __m256) {
    let mut acc0 = acc0;
    let mut acc1 = acc1;
    let thirty_two = _mm256_set1_ps(32.0);
    for seg in 0..2 {
        let factor = _mm256_broadcast_ss(&factors[index * 2 + seg]);
        let weighting = Weighting {
            factor,
            offset: _mm256_mul_ps(factor, thirty_two),
        };
        let base = seg * 16;
        acc0 = q6_vector(
            stream.low.add(base),
            stream.high.add(base),
            stream.shift,
            stream.upper,
            weighting,
            stream.values.add(base),
            acc0,
        );
        acc1 = q6_vector(
            stream.low.add(base + 8),
            stream.high.add(base + 8),
            stream.shift,
            stream.upper,
            weighting,
            stream.values.add(base + 8),
            acc1,
        );
    }
    (acc0, acc1)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_pair_vector(
    stream: Stream,
    right: *const f32,
    weighting: Weighting,
    acc_left: __m256,
    acc_right: __m256,
) -> (__m256, __m256) {
    let q = q6_quants(
        stream.low,
        stream.high,
        stream.shift,
        stream.upper,
        weighting,
    );
    (
        _mm256_fmadd_ps(q, _mm256_loadu_ps(stream.values), acc_left),
        _mm256_fmadd_ps(q, _mm256_loadu_ps(right), acc_right),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_pair_stream(
    stream: Stream,
    right: *const f32,
    factors: &[f32],
    acc_left0: __m256,
    acc_left1: __m256,
    acc_right0: __m256,
    acc_right1: __m256,
) -> (__m256, __m256, __m256, __m256) {
    let mut acc_left0 = acc_left0;
    let mut acc_left1 = acc_left1;
    let mut acc_right0 = acc_right0;
    let mut acc_right1 = acc_right1;
    let thirty_two = _mm256_set1_ps(32.0);
    for (seg, &factor) in factors.iter().enumerate() {
        let factor = _mm256_set1_ps(factor);
        let weighting = Weighting {
            factor,
            offset: _mm256_mul_ps(factor, thirty_two),
        };
        let base = seg * 16;
        (acc_left0, acc_right0) = q6_pair_vector(
            Stream {
                low: stream.low.add(base),
                high: stream.high.add(base),
                values: stream.values.add(base),
                shift: stream.shift,
                upper: stream.upper,
            },
            right.add(base),
            weighting,
            acc_left0,
            acc_right0,
        );
        (acc_left1, acc_right1) = q6_pair_vector(
            Stream {
                low: stream.low.add(base + 8),
                high: stream.high.add(base + 8),
                values: stream.values.add(base + 8),
                shift: stream.shift,
                upper: stream.upper,
            },
            right.add(base + 8),
            weighting,
            acc_left1,
            acc_right1,
        );
    }
    (acc_left0, acc_left1, acc_right0, acc_right1)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_factors(scales: *const u8, scale: __m256) -> [f32; 16] {
    let raw = _mm_loadu_si128(scales as *const __m128i);
    let low = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(raw));
    let high = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_srli_si128(raw, 8)));
    let mut factors = [0f32; 16];
    let out = factors.as_mut_ptr();
    _mm256_storeu_ps(out, _mm256_mul_ps(low, scale));
    _mm256_storeu_ps(out.add(8), _mm256_mul_ps(high, scale));
    factors
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_k_row(src: &[u8], input: &[f32]) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();

    for (block, values) in src
        .chunks_exact(Q6_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
    {
        let quants = block[0..128].as_ptr();
        let high = block[128..192].as_ptr();
        let scale = half_scale(u16::from_le_bytes([block[208], block[209]]));
        let factors = q6_factors(block[192..208].as_ptr(), scale);
        let values = values.as_ptr();

        for half in 0..2 {
            let low0 = quants.add(half * 64);
            let low1 = low0.add(32);
            let high_h = high.add(half * 32);
            let base = values.add(half * 128);

            (acc0, acc1) = q6_stream(
                Stream {
                    low: low0,
                    high: high_h,
                    values: base,
                    shift: 0,
                    upper: false,
                },
                &factors,
                half * 4,
                acc0,
                acc1,
            );
            (acc2, acc3) = q6_stream(
                Stream {
                    low: low1,
                    high: high_h,
                    values: base.add(32),
                    shift: 2,
                    upper: false,
                },
                &factors,
                half * 4 + 1,
                acc2,
                acc3,
            );
            (acc0, acc1) = q6_stream(
                Stream {
                    low: low0,
                    high: high_h,
                    values: base.add(64),
                    shift: 4,
                    upper: true,
                },
                &factors,
                half * 4 + 2,
                acc0,
                acc1,
            );
            (acc2, acc3) = q6_stream(
                Stream {
                    low: low1,
                    high: high_h,
                    values: base.add(96),
                    shift: 6,
                    upper: true,
                },
                &factors,
                half * 4 + 3,
                acc2,
                acc3,
            );
        }
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    ))
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q6_k_rows(weights: &[u8], row_bytes: usize, input: &[f32], out: &mut [f32]) {
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = q6_k_row(row, input);
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_k_pair(src: &[u8], first: &[f32], second: &[f32]) -> (f32, f32) {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let mut other0 = _mm256_setzero_ps();
    let mut other1 = _mm256_setzero_ps();
    let mut other2 = _mm256_setzero_ps();
    let mut other3 = _mm256_setzero_ps();

    for (block, (left, right)) in src.chunks_exact(Q6_K_BLOCK_BYTES).zip(
        first
            .chunks_exact(BLOCK_ELEMENTS)
            .zip(second.chunks_exact(BLOCK_ELEMENTS)),
    ) {
        let quants = block[0..128].as_ptr();
        let high = block[128..192].as_ptr();
        let scale = half_scale(u16::from_le_bytes([block[208], block[209]]));
        let factors = q6_factors(block[192..208].as_ptr(), scale);
        let left = left.as_ptr();
        let right = right.as_ptr();

        for half in 0..2 {
            let low0 = quants.add(half * 64);
            let low1 = low0.add(32);
            let high_h = high.add(half * 32);
            let base = half * 128;

            (acc0, acc1, other0, other1) = q6_pair_stream(
                Stream {
                    low: low0,
                    high: high_h,
                    values: left.add(base),
                    shift: 0,
                    upper: false,
                },
                right.add(base),
                &factors[half * 8..half * 8 + 2],
                acc0,
                acc1,
                other0,
                other1,
            );
            (acc2, acc3, other2, other3) = q6_pair_stream(
                Stream {
                    low: low1,
                    high: high_h,
                    values: left.add(base + 32),
                    shift: 2,
                    upper: false,
                },
                right.add(base + 32),
                &factors[half * 8 + 2..half * 8 + 4],
                acc2,
                acc3,
                other2,
                other3,
            );
            (acc0, acc1, other0, other1) = q6_pair_stream(
                Stream {
                    low: low0,
                    high: high_h,
                    values: left.add(base + 64),
                    shift: 4,
                    upper: true,
                },
                right.add(base + 64),
                &factors[half * 8 + 4..half * 8 + 6],
                acc0,
                acc1,
                other0,
                other1,
            );
            (acc2, acc3, other2, other3) = q6_pair_stream(
                Stream {
                    low: low1,
                    high: high_h,
                    values: left.add(base + 96),
                    shift: 6,
                    upper: true,
                },
                right.add(base + 96),
                &factors[half * 8 + 6..half * 8 + 8],
                acc2,
                acc3,
                other2,
                other3,
            );
        }
    }

    (
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(acc0, acc1),
            _mm256_add_ps(acc2, acc3),
        )),
        horizontal_sum(_mm256_add_ps(
            _mm256_add_ps(other0, other1),
            _mm256_add_ps(other2, other3),
        )),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q6_k_rows_batch(
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) {
    let row_len = row_bytes / Q6_K_BLOCK_BYTES * BLOCK_ELEMENTS;
    for (index, row) in weights.chunks_exact(row_bytes).enumerate() {
        let out_row = &mut out[index * tokens..(index + 1) * tokens];
        let mut token = 0;
        while token + 1 < tokens {
            let (first, second) = q6_k_pair(
                row,
                &inputs[token * row_len..(token + 1) * row_len],
                &inputs[(token + 1) * row_len..(token + 2) * row_len],
            );
            out_row[token] = first;
            out_row[token + 1] = second;
            token += 2;
        }
        if token < tokens {
            out_row[token] = q6_k_row(row, &inputs[token * row_len..(token + 1) * row_len]);
        }
    }
}
