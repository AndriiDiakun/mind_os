use core::arch::x86_64::*;

const fn build_high_masks() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut bits = 0usize;
    while bits < 256 {
        let mut mask = 0u64;
        let mut bit = 0usize;
        while bit < 8 {
            if (bits >> bit) & 1 == 1 {
                mask |= 0x10u64 << (bit * 8);
            }
            bit += 1;
        }
        table[bits] = mask;
        bits += 1;
    }
    table
}

static HIGH_MASKS: [u64; 256] = build_high_masks();

#[target_feature(enable = "sse2")]
#[inline]
pub(super) unsafe fn high_mask(bits: u32, low_shift: u32, high_shift: u32) -> __m128i {
    let table = HIGH_MASKS.as_ptr();
    _mm_unpacklo_epi64(
        _mm_loadl_epi64(table.add(((bits >> low_shift) & 0xFF) as usize) as *const __m128i),
        _mm_loadl_epi64(table.add(((bits >> high_shift) & 0xFF) as usize) as *const __m128i),
    )
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn half_scale(bits: u16) -> __m256 {
    _mm256_cvtph_ps(_mm_set1_epi16(bits as i16))
}

#[target_feature(enable = "avx2,fma,f16c")]
#[inline]
pub(super) unsafe fn half_scalar(bits: u16) -> f32 {
    _mm_cvtss_f32(_mm_cvtph_ps(_mm_set1_epi16(bits as i16)))
}

#[target_feature(enable = "avx")]
#[inline]
pub(super) unsafe fn horizontal_sum(value: __m256) -> f32 {
    let low = _mm256_castps256_ps128(value);
    let high = _mm256_extractf128_ps(value, 1);
    let sum = _mm_add_ps(low, high);
    let sum = _mm_hadd_ps(sum, sum);
    let sum = _mm_hadd_ps(sum, sum);
    _mm_cvtss_f32(sum)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
pub(super) unsafe fn nibbles8(bytes: *const u8, high: bool) -> __m256i {
    let raw = _mm_loadl_epi64(bytes as *const __m128i);
    let masked = if high {
        _mm_and_si128(_mm_srli_epi16(raw, 4), _mm_set1_epi8(0x0F))
    } else {
        _mm_and_si128(raw, _mm_set1_epi8(0x0F))
    };
    _mm256_cvtepu8_epi32(masked)
}

#[target_feature(enable = "avx2,fma")]
#[inline]
pub(super) unsafe fn signed8(bytes: *const u8) -> __m256i {
    let raw = _mm_loadl_epi64(bytes as *const __m128i);
    _mm256_cvtepi8_epi32(raw)
}
