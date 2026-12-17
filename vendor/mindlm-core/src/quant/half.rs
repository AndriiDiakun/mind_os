#[inline(always)]
pub fn f16(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exponent = ((bits >> 10) & 0x1F) as u32;
    let mantissa = (bits & 0x03FF) as u32;

    let raw = match exponent {
        0 => {
            if mantissa == 0 {
                sign
            } else {
                let mut value = mantissa;
                let mut shift = 113u32;
                while value & 0x0400 == 0 {
                    value <<= 1;
                    shift -= 1;
                }
                sign | (shift << 23) | ((value & 0x03FF) << 13)
            }
        }
        0x1F => sign | 0x7F80_0000 | (mantissa << 13),
        _ => sign | ((exponent + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(raw)
}

#[inline(always)]
pub fn bf16(bits: u16) -> f32 {
    f32::from_bits((bits as u32) << 16)
}

#[inline(always)]
pub fn encode_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xFF) as i32;
    let mantissa = bits & 0x007F_FFFF;
    if exponent == 0xFF {
        return if mantissa == 0 {
            sign | 0x7C00
        } else {
            sign | 0x7E00
        };
    }
    let half_exp = exponent - 112;
    if half_exp >= 31 {
        return sign | 0x7BFF;
    }
    if half_exp <= -11 {
        return sign;
    }
    if half_exp > 0 {
        let mut mant = mantissa >> 13;
        let remainder = mantissa & 0x1FFF;
        if remainder > 0x1000 || (remainder == 0x1000 && (mant & 1) != 0) {
            mant += 1;
            if mant == 0x400 {
                let next = half_exp + 1;
                if next >= 31 {
                    return sign | 0x7BFF;
                }
                return sign | ((next as u16) << 10);
            }
        }
        return sign | ((half_exp as u16) << 10) | (mant as u16);
    }
    let shift = (14 - half_exp) as u32;
    let full = mantissa | 0x0080_0000;
    let mut mant = full >> shift;
    let remainder = full & ((1u32 << shift) - 1);
    let halfway = 1u32 << (shift - 1);
    if remainder > halfway || (remainder == halfway && (mant & 1) != 0) {
        mant += 1;
    }
    sign | (mant as u16)
}

#[inline(always)]
fn read_u16(src: &[u8]) -> u16 {
    u16::from_le_bytes([src[0], src[1]])
}

pub fn f16_rows(src: &[u8], out: &mut [f32]) {
    for (chunk, value) in src.chunks_exact(2).zip(out.iter_mut()) {
        *value = f16(read_u16(chunk));
    }
}

pub fn bf16_rows(src: &[u8], out: &mut [f32]) {
    for (chunk, value) in src.chunks_exact(2).zip(out.iter_mut()) {
        *value = bf16(read_u16(chunk));
    }
}

#[inline(always)]
pub fn read_f16(src: &[u8]) -> f32 {
    f16(read_u16(src))
}

#[inline(always)]
pub fn read_bf16(src: &[u8]) -> f32 {
    bf16(read_u16(src))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_f16_specials_and_normals() {
        assert_eq!(f16(0x0000), 0.0);
        assert_eq!(f16(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(f16(0x3C00), 1.0);
        assert_eq!(f16(0xBC00), -1.0);
        assert_eq!(f16(0x4000), 2.0);
        assert_eq!(f16(0x3800), 0.5);
        assert_eq!(f16(0x7BFF), 65504.0);
        assert_eq!(f16(0xFBFF), -65504.0);
        assert_eq!(f16(0x0400), 1.0 / 16_384.0);
        assert_eq!(f16(0x3555), 1365.0 / 4096.0);
        assert!(f16(0x7C00).is_infinite() && f16(0x7C00) > 0.0);
        assert!(f16(0xFC00).is_infinite() && f16(0xFC00) < 0.0);
        assert!(f16(0x7E00).is_nan());
    }

    #[test]
    fn decodes_f16_subnormals() {
        assert_eq!(f16(0x0001), 1.0 / 16_777_216.0);
        assert_eq!(f16(0x03FF), 1023.0 / 16_777_216.0);
        assert_eq!(f16(0x8001), -1.0 / 16_777_216.0);
    }

    #[test]
    fn decodes_bf16() {
        assert_eq!(bf16(0x0000), 0.0);
        assert_eq!(bf16(0x8000).to_bits(), 0x8000_0000);
        assert_eq!(bf16(0x3F80), 1.0);
        assert_eq!(bf16(0x3F00), 0.5);
        assert_eq!(bf16(0x4049), 3.140625);
        assert_eq!(bf16(0xBF80), -1.0);
        assert!(bf16(0x7F80).is_infinite());
        assert!(bf16(0x7FC0).is_nan());
    }

    #[test]
    fn encodes_f16_round_trip() {
        assert_eq!(encode_f16(0.0), 0x0000);
        assert_eq!(encode_f16(-0.0), 0x8000);
        assert_eq!(encode_f16(1.0), 0x3C00);
        assert_eq!(encode_f16(-1.0), 0xBC00);
        assert_eq!(encode_f16(2.0), 0x4000);
        assert_eq!(encode_f16(0.5), 0x3800);
        assert_eq!(encode_f16(65504.0), 0x7BFF);
        assert_eq!(encode_f16(1.0 / 16_384.0), 0x0400);
        for value in [0.0f32, 1.0, -2.5, 0.0625, 1234.5] {
            let decoded = f16(encode_f16(value));
            assert!((decoded - value).abs() <= value.abs() * 0.001 + 1e-4);
        }
    }

    #[test]
    fn converts_whole_rows() {
        let mut out = [0f32; 2];
        f16_rows(&[0x00, 0x3C, 0x00, 0x40], &mut out);
        assert_eq!(out, [1.0, 2.0]);
        bf16_rows(&[0x80, 0x3F, 0x00, 0x40], &mut out);
        assert_eq!(out, [1.0, 2.0]);
    }
}
