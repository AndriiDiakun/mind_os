use super::half::read_f16;

pub const Q4_K_BLOCK_BYTES: usize = 144;
pub const Q5_K_BLOCK_BYTES: usize = 176;
pub const Q6_K_BLOCK_BYTES: usize = 210;
pub const BLOCK_ELEMENTS: usize = 256;

pub(crate) fn scale_min(scales: &[u8], index: usize) -> (u8, u8) {
    if index < 4 {
        (scales[index] & 63, scales[index + 4] & 63)
    } else {
        (
            (scales[index + 4] & 0x0F) | ((scales[index - 4] >> 6) << 4),
            (scales[index + 4] >> 4) | ((scales[index] >> 6) << 4),
        )
    }
}

pub fn q4_k(src: &[u8], out: &mut [f32]) {
    for (block, values) in src
        .chunks_exact(Q4_K_BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMENTS))
    {
        let scale = read_f16(&block[0..2]);
        let minimum = read_f16(&block[2..4]);
        let scales = &block[4..16];
        let quants = &block[16..144];

        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, group * 2);
            let (scale1, min1) = scale_min(scales, group * 2 + 1);
            let factor0 = scale * scale0 as f32;
            let offset0 = minimum * min0 as f32;
            let factor1 = scale * scale1 as f32;
            let offset1 = minimum * min1 as f32;
            let chunk = &quants[group * 32..group * 32 + 32];
            let base = group * 64;

            for index in 0..32 {
                values[base + index] = factor0 * (chunk[index] & 0x0F) as f32 - offset0;
                values[base + 32 + index] = factor1 * (chunk[index] >> 4) as f32 - offset1;
            }
        }
    }
}

pub fn q5_k(src: &[u8], out: &mut [f32]) {
    for (block, values) in src
        .chunks_exact(Q5_K_BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMENTS))
    {
        let scale = read_f16(&block[0..2]);
        let minimum = read_f16(&block[2..4]);
        let scales = &block[4..16];
        let qh = &block[16..48];
        let quants = &block[48..176];

        let mut is = 0;
        let mut u1 = 1u8;
        let mut u2 = 2u8;
        for group in 0..4 {
            let (scale0, min0) = scale_min(scales, is);
            let (scale1, min1) = scale_min(scales, is + 1);
            let factor0 = scale * scale0 as f32;
            let offset0 = minimum * min0 as f32;
            let factor1 = scale * scale1 as f32;
            let offset1 = minimum * min1 as f32;
            let chunk = &quants[group * 32..group * 32 + 32];
            let high = &qh[..32];
            let base = group * 64;

            for index in 0..32 {
                let high0 = if high[index] & u1 != 0 { 16 } else { 0 };
                let high1 = if high[index] & u2 != 0 { 16 } else { 0 };
                values[base + index] =
                    factor0 * ((chunk[index] & 0x0F) as f32 + high0 as f32) - offset0;
                values[base + 32 + index] =
                    factor1 * ((chunk[index] >> 4) as f32 + high1 as f32) - offset1;
            }
            is += 2;
            u1 <<= 2;
            u2 <<= 2;
        }
    }
}

pub fn q6_k(src: &[u8], out: &mut [f32]) {
    for (block, values) in src
        .chunks_exact(Q6_K_BLOCK_BYTES)
        .zip(out.chunks_exact_mut(BLOCK_ELEMENTS))
    {
        let quants = &block[0..128];
        let high_bits = &block[128..192];
        let scales = &block[192..208];
        let scale = read_f16(&block[208..210]);

        for half in 0..2 {
            let low0 = &quants[half * 64..half * 64 + 32];
            let low1 = &quants[half * 64 + 32..half * 64 + 64];
            let high = &high_bits[half * 32..half * 32 + 32];
            let block_scales = &scales[half * 8..half * 8 + 8];
            let base = half * 128;

            for index in 0..32 {
                let is = index / 16;
                let high_byte = high[index];
                let q1 = (((low0[index] & 0x0F) | ((high_byte & 0x03) << 4)) as i32 - 32) as f32;
                let q2 =
                    (((low1[index] & 0x0F) | (((high_byte >> 2) & 0x03) << 4)) as i32 - 32) as f32;
                let q3 =
                    (((low0[index] >> 4) | (((high_byte >> 4) & 0x03) << 4)) as i32 - 32) as f32;
                let q4 =
                    (((low1[index] >> 4) | (((high_byte >> 6) & 0x03) << 4)) as i32 - 32) as f32;
                values[base + index] = scale * (block_scales[is] as i8) as f32 * q1;
                values[base + 32 + index] = scale * (block_scales[is + 2] as i8) as f32 * q2;
                values[base + 64 + index] = scale * (block_scales[is + 4] as i8) as f32 * q3;
                values[base + 96 + index] = scale * (block_scales[is + 6] as i8) as f32 * q4;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f16_bytes(value: u16) -> [u8; 2] {
        value.to_le_bytes()
    }

    #[test]
    fn decodes_q4_k_scales_and_mins() {
        let mut block = [0u8; Q4_K_BLOCK_BYTES];
        block[0..2].copy_from_slice(&f16_bytes(0x3C00));
        block[2..4].copy_from_slice(&f16_bytes(0x3C00));
        let scales = [1u8, 3, 5, 7, 2, 4, 6, 8, 0, 0, 0, 0];
        block[4..16].copy_from_slice(&scales);
        block[16] = 0x21;
        block[16 + 32] = 0x43;

        let mut out = [0f32; BLOCK_ELEMENTS];
        q4_k(&block, &mut out);

        assert_eq!(out[0], -1.0);
        assert_eq!(out[32], 2.0);
        assert_eq!(out[64], 9.0);
        assert_eq!(out[96], 20.0);
        assert_eq!(out[128], 0.0);
        assert_eq!(out[255], 0.0);
    }

    #[test]
    fn decodes_q4_k_packed_scale_group() {
        let mut block = [0u8; Q4_K_BLOCK_BYTES];
        block[0..2].copy_from_slice(&f16_bytes(0x3C00));
        block[2..4].copy_from_slice(&f16_bytes(0x3C00));
        block[4] = 0b1100_0001;
        block[8] = 0b1100_0101;
        block[12] = 0b0011_0110;
        block[16 + 64] = 0x01;

        let mut out = [0f32; BLOCK_ELEMENTS];
        q4_k(&block, &mut out);

        let (scale, minimum) = scale_min(&block[4..16], 4);
        assert_eq!(scale, 54);
        assert_eq!(minimum, 51);
        assert_eq!(out[128], 3.0);
    }

    #[test]
    fn decodes_q5_k_high_bits_and_min() {
        let mut block = [0u8; Q5_K_BLOCK_BYTES];
        block[0..2].copy_from_slice(&f16_bytes(0x3C00));
        block[2..4].copy_from_slice(&f16_bytes(0x3C00));
        block[4] = 1;
        block[8] = 1;
        block[16] = 1;
        block[48] = 0x21;
        block[49] = 0x04;

        let mut out = [0f32; BLOCK_ELEMENTS];
        q5_k(&block, &mut out);

        assert_eq!(out[0], 16.0);
        assert_eq!(out[1], 3.0);
        assert!(out[2..32].iter().all(|&value| value == -1.0));
        assert!(out[32..].iter().all(|&value| value == 0.0));
    }

    #[test]
    fn decodes_q6_k_scaled_quants() {
        let mut block = [0u8; Q6_K_BLOCK_BYTES];
        block[208..210].copy_from_slice(&f16_bytes(0x3C00));
        block[192] = 1;
        block[193] = 5;
        block[194] = 2;
        block[196] = 3;
        block[198] = 4;
        block[200] = 2;
        block[0] = 0x51;
        block[16] = 0x01;
        block[32] = 0x72;
        block[64] = 0x01;

        let mut out = [0f32; BLOCK_ELEMENTS];
        q6_k(&block, &mut out);

        assert_eq!(out[0], -31.0);
        assert_eq!(out[16], -155.0);
        assert_eq!(out[32], -60.0);
        assert_eq!(out[64], -81.0);
        assert_eq!(out[96], -100.0);
        assert_eq!(out[128], -62.0);
        assert_eq!(out[1], -32.0);
        assert_eq!(out[33], -64.0);
    }
}
