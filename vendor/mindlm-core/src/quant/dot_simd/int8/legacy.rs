use super::super::shared::{half_scalar, half_scale, horizontal_sum};
use super::shared::{load_quants, madd_to_f32};
use crate::quant::prepared::PreparedInput;
use core::arch::x86_64::*;

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q4_0_block(block: *const u8, q: __m256i, ones: __m256i) -> (__m256, f32) {
    let scale = half_scalar(u16::from_le((block as *const u16).read_unaligned()));
    let nibble = _mm_set1_epi8(0x0F);
    let raw = _mm_loadu_si128(block.add(2) as *const __m128i);
    let low = _mm_and_si128(raw, nibble);
    let high = _mm_and_si128(_mm_srli_epi16(raw, 4), nibble);
    let weights = _mm256_inserti128_si256(_mm256_castsi128_si256(low), high, 1);
    (madd_to_f32(weights, q, ones), scale)
}

struct Q5Masks {
    ones: __m256i,
    nibble: __m128i,
    shuffle_mask: __m256i,
    bit_mask: __m256i,
    high_bit: __m256i,
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_0_masks() -> Q5Masks {
    Q5Masks {
        ones: _mm256_set1_epi16(1),
        nibble: _mm_set1_epi8(0x0F),
        shuffle_mask: _mm256_setr_epi8(
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3,
            3, 3, 3,
        ),
        bit_mask: _mm256_setr_epi8(
            1, 2, 4, 8, 16, 32, 64, -128, 1, 2, 4, 8, 16, 32, 64, -128, 1, 2, 4, 8, 16, 32, 64,
            -128, 1, 2, 4, 8, 16, 32, 64, -128,
        ),
        high_bit: _mm256_set1_epi8(0x10),
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_0_high_bits(bits: u32, masks: &Q5Masks) -> __m256i {
    let repeated = _mm256_set1_epi32(bits as i32);
    let spread = _mm256_shuffle_epi8(repeated, masks.shuffle_mask);
    let selected = _mm256_and_si256(spread, masks.bit_mask);
    let equal = _mm256_cmpeq_epi8(selected, masks.bit_mask);
    _mm256_and_si256(equal, masks.high_bit)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_0_products(block: *const u8, q: __m256i, offset: __m256i, masks: &Q5Masks) -> __m256 {
    let bits = u32::from_le((block.add(2) as *const u32).read_unaligned());
    let raw = _mm_loadu_si128(block.add(6) as *const __m128i);
    let low = _mm_and_si128(raw, masks.nibble);
    let high = _mm_and_si128(_mm_srli_epi16(raw, 4), masks.nibble);
    let nibbles = _mm256_inserti128_si256(_mm256_castsi128_si256(low), high, 1);
    let bits_mask = q5_0_high_bits(bits, masks);
    let weights = _mm256_or_si256(nibbles, bits_mask);
    let pairs = _mm256_maddubs_epi16(weights, q);
    let sums = _mm256_sub_epi32(_mm256_madd_epi16(pairs, masks.ones), offset);
    _mm256_cvtepi32_ps(sums)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q8_0_block(block: *const u8, q: __m256i, ones: __m256i) -> (__m256, f32) {
    let scale = half_scalar(u16::from_le((block as *const u16).read_unaligned()));
    let weights = _mm256_loadu_si256(block.add(2) as *const __m256i);
    let sign_q = _mm256_sign_epi8(q, weights);
    let abs_weights = _mm256_abs_epi8(weights);
    (madd_to_f32(abs_weights, sign_q, ones), scale)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q4_0_row(src: &[u8], act: &PreparedInput) -> f32 {
    let mut acc = _mm256_setzero_ps();
    let mut correction = 0f32;
    let ones = _mm256_set1_epi16(1);
    let blocks = src.len() / 18;
    let base = src.as_ptr();
    let values = act.values.as_ptr();
    let scales = act.scales.as_ptr();
    let scaled_sums = act.scaled_sums.as_ptr();
    for block in 0..blocks {
        let q = load_quants(values.add(block * 32));
        let (products, scale) = q4_0_block(base.add(block * 18), q, ones);
        let factor = scale * *scales.add(block);
        acc = _mm256_fmadd_ps(products, _mm256_set1_ps(factor), acc);
        correction += scale * 8.0 * *scaled_sums.add(block);
    }
    horizontal_sum(acc) - correction
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
unsafe fn q5_0_accumulate(
    base: *const u8,
    act: &PreparedInput,
    block: usize,
    masks: &Q5Masks,
    acc: __m256,
) -> __m256 {
    let q = load_quants(act.values.as_ptr().add(block * 32));
    let offset = _mm256_loadu_si256(act.offsets.as_ptr().add(block * 8) as *const __m256i);
    let ptr = base.add(block * 22);
    let scale = half_scale(u16::from_le((ptr as *const u16).read_unaligned()));
    let products = q5_0_products(ptr, q, offset, masks);
    let factor = _mm256_mul_ps(scale, _mm256_set1_ps(*act.scales.as_ptr().add(block)));
    _mm256_fmadd_ps(products, factor, acc)
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q5_0_row(src: &[u8], act: &PreparedInput) -> f32 {
    let masks = q5_0_masks();
    let blocks = src.len() / 22;
    let base = src.as_ptr();
    let mut acc = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut block = 0usize;
    while block + 2 <= blocks {
        acc = q5_0_accumulate(base, act, block, &masks, acc);
        acc1 = q5_0_accumulate(base, act, block + 1, &masks, acc1);
        block += 2;
    }
    if block < blocks {
        acc = q5_0_accumulate(base, act, block, &masks, acc);
    }
    horizontal_sum(_mm256_add_ps(acc, acc1))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn q8_0_row(src: &[u8], act: &PreparedInput) -> f32 {
    let mut acc = _mm256_setzero_ps();
    let ones = _mm256_set1_epi16(1);
    let blocks = src.len() / 34;
    let base = src.as_ptr();
    let values = act.values.as_ptr();
    let scales = act.scales.as_ptr();
    for block in 0..blocks {
        let q = load_quants(values.add(block * 32));
        let (products, scale) = q8_0_block(base.add(block * 34), q, ones);
        let factor = scale * *scales.add(block);
        acc = _mm256_fmadd_ps(products, _mm256_set1_ps(factor), acc);
    }
    horizontal_sum(acc)
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q4_0_rows(
    weights: &[u8],
    row_bytes: usize,
    act: &PreparedInput,
    out: &mut [f32],
    stride: usize,
) {
    let row_count = weights.len() / row_bytes;
    let blocks = row_bytes / 18;
    let ones = _mm256_set1_epi16(1);
    let values = act.values.as_ptr();
    let scales = act.scales.as_ptr();
    let scaled_sums = act.scaled_sums.as_ptr();
    let base = weights.as_ptr();
    let mut row = 0usize;
    while row + 4 <= row_count {
        let rows = [
            base.add(row * row_bytes),
            base.add((row + 1) * row_bytes),
            base.add((row + 2) * row_bytes),
            base.add((row + 3) * row_bytes),
        ];
        let mut acc = [_mm256_setzero_ps(); 4];
        let mut correction = [0f32; 4];
        for block in 0..blocks {
            let q = load_quants(values.add(block * 32));
            let scale_act = *scales.add(block);
            let weighted_sum = 8.0 * *scaled_sums.add(block);
            for index in 0..4 {
                let (products, scale) = q4_0_block(rows[index].add(block * 18), q, ones);
                let factor = scale * scale_act;
                acc[index] = _mm256_fmadd_ps(products, _mm256_set1_ps(factor), acc[index]);
                correction[index] += scale * weighted_sum;
            }
        }
        for index in 0..4 {
            out[(row + index) * stride] = horizontal_sum(acc[index]) - correction[index];
        }
        row += 4;
    }
    while row < row_count {
        let src = &weights[row * row_bytes..(row + 1) * row_bytes];
        out[row * stride] = q4_0_row(src, act);
        row += 1;
    }
}

#[target_feature(enable = "avx2,fma,f16c")]
pub(super) unsafe fn q8_0_rows(
    weights: &[u8],
    row_bytes: usize,
    act: &PreparedInput,
    out: &mut [f32],
    stride: usize,
) {
    let row_count = weights.len() / row_bytes;
    let blocks = row_bytes / 34;
    let ones = _mm256_set1_epi16(1);
    let values = act.values.as_ptr();
    let scales = act.scales.as_ptr();
    let base = weights.as_ptr();
    let mut row = 0usize;
    while row + 4 <= row_count {
        let rows = [
            base.add(row * row_bytes),
            base.add((row + 1) * row_bytes),
            base.add((row + 2) * row_bytes),
            base.add((row + 3) * row_bytes),
        ];
        let mut acc = [_mm256_setzero_ps(); 4];
        for block in 0..blocks {
            let q = load_quants(values.add(block * 32));
            let scale_act = *scales.add(block);
            for index in 0..4 {
                let (products, scale) = q8_0_block(rows[index].add(block * 34), q, ones);
                let factor = scale * scale_act;
                acc[index] = _mm256_fmadd_ps(products, _mm256_set1_ps(factor), acc[index]);
            }
        }
        for index in 0..4 {
            out[(row + index) * stride] = horizontal_sum(acc[index]);
        }
        row += 4;
    }
    while row < row_count {
        let src = &weights[row * row_bytes..(row + 1) * row_bytes];
        out[row * stride] = q8_0_row(src, act);
        row += 1;
    }
}
