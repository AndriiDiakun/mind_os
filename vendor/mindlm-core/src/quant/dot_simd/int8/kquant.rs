use super::super::shared::{half_scalar, horizontal_sum};
use super::shared::{load_quants, madd_to_f32};
use crate::quant::kquant::{Q4_K_BLOCK_BYTES, Q5_K_BLOCK_BYTES, Q6_K_BLOCK_BYTES};
use crate::quant::prepared::PreparedInput;
use core::arch::x86_64::*;

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn accumulate_pair(
    low: __m256i,
    high: __m256i,
    q_low: *const i8,
    q_high: *const i8,
    factor0: f32,
    factor1: f32,
    acc: __m256,
) -> __m256 {
    let ones = _mm256_set1_epi16(1);
    let products0 = madd_to_f32(low, load_quants(q_low), ones);
    let acc = _mm256_fmadd_ps(products0, _mm256_set1_ps(factor0), acc);
    let products1 = madd_to_f32(high, load_quants(q_high), ones);
    _mm256_fmadd_ps(products1, _mm256_set1_ps(factor1), acc)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q4_k_group(
    packed: *const u8,
    q_low: *const i8,
    q_high: *const i8,
    factor0: f32,
    factor1: f32,
    acc: __m256,
) -> __m256 {
    let mask = _mm256_set1_epi8(0x0F);
    let raw = _mm256_loadu_si256(packed as *const __m256i);
    let low = _mm256_and_si256(raw, mask);
    let high = _mm256_and_si256(_mm256_srli_epi16(raw, 4), mask);
    accumulate_pair(low, high, q_low, q_high, factor0, factor1, acc)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q4_k_row(src: &[u8], act: &PreparedInput) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let mut correction = _mm256_setzero_ps();
    let blocks = src.len() / Q4_K_BLOCK_BYTES;
    let base = src.as_ptr();
    let values = act.values.as_ptr();
    let act_scales = act.scales.as_ptr();
    let scaled_sums = act.scaled_sums.as_ptr();

    for block_index in 0..blocks {
        let block = base.add(block_index * Q4_K_BLOCK_BYTES);
        let block_scale = half_scalar(u16::from_le((block as *const u16).read_unaligned()));
        let block_minimum =
            half_scalar(u16::from_le((block.add(2) as *const u16).read_unaligned()));
        let b03 = u32::from_le((block.add(4) as *const u32).read_unaligned());
        let b47 = u32::from_le((block.add(8) as *const u32).read_unaligned());
        let b8b = u32::from_le((block.add(12) as *const u32).read_unaligned());

        let scales_low = b03 & 0x3F3F_3F3F;
        let mins_low = b47 & 0x3F3F_3F3F;
        let scales_high = (b8b & 0x0F0F_0F0F) | (((b03 >> 6) & 0x0303_0303) << 4);
        let mins_high = ((b8b >> 4) & 0x0F0F_0F0F) | (((b47 >> 6) & 0x0303_0303) << 4);
        let scale_bytes = _mm_unpacklo_epi32(
            _mm_cvtsi32_si128(scales_low as i32),
            _mm_cvtsi32_si128(scales_high as i32),
        );
        let min_bytes = _mm_unpacklo_epi32(
            _mm_cvtsi32_si128(mins_low as i32),
            _mm_cvtsi32_si128(mins_high as i32),
        );
        let scale_values = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(scale_bytes));
        let min_values = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(min_bytes));

        let act_scale = _mm256_loadu_ps(act_scales.add(block_index * 8));
        let act_sum = _mm256_loadu_ps(scaled_sums.add(block_index * 8));
        let factors = _mm256_mul_ps(
            _mm256_mul_ps(scale_values, act_scale),
            _mm256_set1_ps(block_scale),
        );
        let corrections = _mm256_mul_ps(
            _mm256_mul_ps(min_values, act_sum),
            _mm256_set1_ps(block_minimum),
        );
        correction = _mm256_add_ps(correction, corrections);

        let mut factor_values = [0f32; 8];
        _mm256_storeu_ps(factor_values.as_mut_ptr(), factors);
        let packed = block.add(16);
        let block_values = values.add(block_index * 256);

        acc0 = q4_k_group(
            packed,
            block_values,
            block_values.add(32),
            factor_values[0],
            factor_values[1],
            acc0,
        );
        acc1 = q4_k_group(
            packed.add(32),
            block_values.add(64),
            block_values.add(96),
            factor_values[2],
            factor_values[3],
            acc1,
        );
        acc2 = q4_k_group(
            packed.add(64),
            block_values.add(128),
            block_values.add(160),
            factor_values[4],
            factor_values[5],
            acc2,
        );
        acc3 = q4_k_group(
            packed.add(96),
            block_values.add(192),
            block_values.add(224),
            factor_values[6],
            factor_values[7],
            acc3,
        );
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    )) - horizontal_sum(correction)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q5_k_row(src: &[u8], act: &PreparedInput) -> f32 {
    let mut acc = [_mm256_setzero_ps(); 4];
    let mut correction = _mm256_setzero_ps();
    let mask = _mm256_set1_epi8(0x0F);
    let high_bit = _mm256_set1_epi8(0x10);
    let masks_low = [1u8, 4, 16, 64];
    let masks_high = [2u8, 8, 32, 128];
    let blocks = src.len() / Q5_K_BLOCK_BYTES;
    let base = src.as_ptr();
    let values = act.values.as_ptr();
    let act_scales = act.scales.as_ptr();
    let scaled_sums = act.scaled_sums.as_ptr();

    for block_index in 0..blocks {
        let block = base.add(block_index * Q5_K_BLOCK_BYTES);
        let block_scale = half_scalar(u16::from_le((block as *const u16).read_unaligned()));
        let block_minimum =
            half_scalar(u16::from_le((block.add(2) as *const u16).read_unaligned()));
        let b03 = u32::from_le((block.add(4) as *const u32).read_unaligned());
        let b47 = u32::from_le((block.add(8) as *const u32).read_unaligned());
        let b8b = u32::from_le((block.add(12) as *const u32).read_unaligned());

        let scales_low = b03 & 0x3F3F_3F3F;
        let mins_low = b47 & 0x3F3F_3F3F;
        let scales_high = (b8b & 0x0F0F_0F0F) | (((b03 >> 6) & 0x0303_0303) << 4);
        let mins_high = ((b8b >> 4) & 0x0F0F_0F0F) | (((b47 >> 6) & 0x0303_0303) << 4);
        let scale_bytes = _mm_unpacklo_epi32(
            _mm_cvtsi32_si128(scales_low as i32),
            _mm_cvtsi32_si128(scales_high as i32),
        );
        let min_bytes = _mm_unpacklo_epi32(
            _mm_cvtsi32_si128(mins_low as i32),
            _mm_cvtsi32_si128(mins_high as i32),
        );
        let scale_values = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(scale_bytes));
        let min_values = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(min_bytes));

        let act_scale = _mm256_loadu_ps(act_scales.add(block_index * 8));
        let act_sum = _mm256_loadu_ps(scaled_sums.add(block_index * 8));
        let factors = _mm256_mul_ps(
            _mm256_mul_ps(scale_values, act_scale),
            _mm256_set1_ps(block_scale),
        );
        let corrections = _mm256_mul_ps(
            _mm256_mul_ps(min_values, act_sum),
            _mm256_set1_ps(block_minimum),
        );
        correction = _mm256_add_ps(correction, corrections);

        let mut factor_values = [0f32; 8];
        _mm256_storeu_ps(factor_values.as_mut_ptr(), factors);
        let high = _mm256_loadu_si256(block.add(16) as *const __m256i);
        let quants = block.add(48);
        let block_values = values.add(block_index * 256);

        for group in 0..4 {
            let raw = _mm256_loadu_si256(quants.add(group * 32) as *const __m256i);
            let bit_low = _mm256_set1_epi8(masks_low[group] as i8);
            let bit_high = _mm256_set1_epi8(masks_high[group] as i8);
            let selected_low = _mm256_cmpeq_epi8(_mm256_and_si256(high, bit_low), bit_low);
            let selected_high = _mm256_cmpeq_epi8(_mm256_and_si256(high, bit_high), bit_high);
            let low = _mm256_or_si256(
                _mm256_and_si256(raw, mask),
                _mm256_and_si256(selected_low, high_bit),
            );
            let high_quants = _mm256_or_si256(
                _mm256_and_si256(_mm256_srli_epi16(raw, 4), mask),
                _mm256_and_si256(selected_high, high_bit),
            );
            acc[group] = accumulate_pair(
                low,
                high_quants,
                block_values.add(group * 64),
                block_values.add(group * 64 + 32),
                factor_values[group * 2],
                factor_values[group * 2 + 1],
                acc[group],
            );
        }
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc[0], acc[1]),
        _mm256_add_ps(acc[2], acc[3]),
    )) - horizontal_sum(correction)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q6_accumulate(
    weights: __m256i,
    q: *const i8,
    correction: __m256,
    scales: __m256,
    permute: __m256i,
    scale: f32,
    acc: __m256,
) -> __m256 {
    let ones = _mm256_set1_epi16(1);
    let products = _mm256_add_ps(madd_to_f32(weights, load_quants(q), ones), correction);
    let permuted = _mm256_permutevar8x32_ps(scales, permute);
    let factor = _mm256_mul_ps(permuted, _mm256_set1_ps(scale));
    _mm256_fmadd_ps(products, factor, acc)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q6_k_row(src: &[u8], act: &PreparedInput) -> f32 {
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();
    let mask_low = _mm256_set1_epi8(0x0F);
    let mask_high = _mm256_set1_epi8(0x03);
    let permute0 = _mm256_setr_epi32(0, 0, 0, 0, 1, 1, 1, 1);
    let permute1 = _mm256_setr_epi32(2, 2, 2, 2, 3, 3, 3, 3);
    let permute2 = _mm256_setr_epi32(4, 4, 4, 4, 5, 5, 5, 5);
    let permute3 = _mm256_setr_epi32(6, 6, 6, 6, 7, 7, 7, 7);
    let blocks = src.len() / Q6_K_BLOCK_BYTES;
    let base = src.as_ptr();
    let values = act.values.as_ptr();
    let scales = act.scales.as_ptr();
    let corrections = act.corrections.as_ptr();

    for block_index in 0..blocks {
        let block = base.add(block_index * Q6_K_BLOCK_BYTES);
        let low_bytes = block;
        let high_bytes = block.add(128);
        let block_scales = block.add(192);
        let block_scale = half_scalar(u16::from_le(
            (block.add(208) as *const u16).read_unaligned(),
        ));
        let act_block = block_index * 8;

        for half in 0..2 {
            let low0 = _mm256_loadu_si256(low_bytes.add(half * 64) as *const __m256i);
            let low1 = _mm256_loadu_si256(low_bytes.add(half * 64 + 32) as *const __m256i);
            let high = _mm256_loadu_si256(high_bytes.add(half * 32) as *const __m256i);

            let nibble0_lo = _mm256_and_si256(low0, mask_low);
            let nibble0_hi = _mm256_and_si256(_mm256_srli_epi16(low0, 4), mask_low);
            let nibble1_lo = _mm256_and_si256(low1, mask_low);
            let nibble1_hi = _mm256_and_si256(_mm256_srli_epi16(low1, 4), mask_low);

            let bits0 = _mm256_slli_epi16(_mm256_and_si256(high, mask_high), 4);
            let bits2 =
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(high, 2), mask_high), 4);
            let bits4 =
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(high, 4), mask_high), 4);
            let bits6 =
                _mm256_slli_epi16(_mm256_and_si256(_mm256_srli_epi16(high, 6), mask_high), 4);

            let scale_bytes = _mm_loadl_epi64(block_scales.add(half * 8) as *const __m128i);
            let scale_values = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(scale_bytes));

            let q_base = values.add((act_block + half * 4) * 32);
            let corr_base = corrections.add((act_block + half * 4) * 8);
            let act_scales = scales.add(act_block + half * 4);

            let factor = block_scale * *act_scales;
            let correction = _mm256_loadu_ps(corr_base);
            acc0 = q6_accumulate(
                _mm256_or_si256(nibble0_lo, bits0),
                q_base,
                correction,
                scale_values,
                permute0,
                factor,
                acc0,
            );

            let factor = block_scale * *act_scales.add(1);
            let correction = _mm256_loadu_ps(corr_base.add(8));
            acc1 = q6_accumulate(
                _mm256_or_si256(nibble1_lo, bits2),
                q_base.add(32),
                correction,
                scale_values,
                permute1,
                factor,
                acc1,
            );

            let factor = block_scale * *act_scales.add(2);
            let correction = _mm256_loadu_ps(corr_base.add(16));
            acc2 = q6_accumulate(
                _mm256_or_si256(nibble0_hi, bits4),
                q_base.add(64),
                correction,
                scale_values,
                permute2,
                factor,
                acc2,
            );

            let factor = block_scale * *act_scales.add(3);
            let correction = _mm256_loadu_ps(corr_base.add(24));
            acc3 = q6_accumulate(
                _mm256_or_si256(nibble1_hi, bits6),
                q_base.add(96),
                correction,
                scale_values,
                permute3,
                factor,
                acc3,
            );
        }
    }

    horizontal_sum(_mm256_add_ps(
        _mm256_add_ps(acc0, acc1),
        _mm256_add_ps(acc2, acc3),
    ))
}
