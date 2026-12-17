use super::half::read_f16;

pub fn q4_0(src: &[u8], out: &mut [f32]) {
    for (block, values) in src.chunks_exact(18).zip(out.chunks_exact_mut(32)) {
        let scale = read_f16(&block[0..2]);
        let quants = &block[2..18];
        for (index, &byte) in quants.iter().enumerate() {
            let low = (byte & 0x0F) as i32 - 8;
            let high = ((byte >> 4) as i32) - 8;
            values[index] = scale * low as f32;
            values[index + 16] = scale * high as f32;
        }
    }
}

pub fn q5_0(src: &[u8], out: &mut [f32]) {
    for (block, values) in src.chunks_exact(22).zip(out.chunks_exact_mut(32)) {
        let scale = read_f16(&block[0..2]);
        let high_bits = u32::from_le_bytes([block[2], block[3], block[4], block[5]]);
        let quants = &block[6..22];
        for index in 0..16 {
            let byte = quants[index];
            let high0 = (((high_bits >> index) & 1) as u8) << 4;
            let high1 = (((high_bits >> (index + 16)) & 1) as u8) << 4;
            let low = ((byte & 0x0F) | high0) as i32 - 16;
            let high = ((byte >> 4) | high1) as i32 - 16;
            values[index] = scale * low as f32;
            values[index + 16] = scale * high as f32;
        }
    }
}

pub fn q8_0(src: &[u8], out: &mut [f32]) {
    for (block, values) in src.chunks_exact(34).zip(out.chunks_exact_mut(32)) {
        let scale = read_f16(&block[0..2]);
        for (index, &raw) in block[2..34].iter().enumerate() {
            values[index] = scale * (raw as i8) as f32;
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
    fn decodes_q4_0_nibbles() {
        let mut block = [0u8; 18];
        block[0..2].copy_from_slice(&f16_bytes(0x3C00));
        block[2] = 0x98;
        block[3] = 0x76;
        for byte in &mut block[4..18] {
            *byte = 0x88;
        }
        let mut out = [0f32; 32];
        q4_0(&block, &mut out);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[16], 1.0);
        assert_eq!(out[1], -2.0);
        assert_eq!(out[17], -1.0);
        assert_eq!(out[2], 0.0);
    }

    #[test]
    fn decodes_q5_0_high_bits() {
        let mut block = [0u8; 22];
        block[0..2].copy_from_slice(&f16_bytes(0x3C00));
        block[2] = 0x01;
        block[4] = 0x01;
        block[7] = 0xFF;
        let mut out = [0f32; 32];
        q5_0(&block, &mut out);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[16], 0.0);
        assert_eq!(out[1], -1.0);
        assert_eq!(out[17], -1.0);
        assert_eq!(out[2], -16.0);
        assert_eq!(out[18], -16.0);
    }

    #[test]
    fn decodes_q8_0_signed_bytes() {
        let mut block = [0u8; 34];
        block[0..2].copy_from_slice(&f16_bytes(0x3800));
        let quants = [0u8, 0x01, 0xFF, 0x7F];
        block[2..6].copy_from_slice(&quants);
        let mut out = [0f32; 32];
        q8_0(&block, &mut out);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[1], 0.5);
        assert_eq!(out[2], -0.5);
        assert_eq!(out[3], 63.5);
    }
}
