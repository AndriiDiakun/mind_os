use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::TensorType;

const Q5_0_BLOCK_BYTES: usize = 22;
const Q8_0_BLOCK_BYTES: usize = 34;

pub fn apply(kind: TensorType, src: &[u8]) -> Option<(TensorType, Vec<u8>)> {
    match kind {
        TensorType::Q5_0 => Some((TensorType::Q8_0, q5_0_to_q8_0(src)?)),
        _ => None,
    }
}

fn q5_0_to_q8_0(src: &[u8]) -> Option<Vec<u8>> {
    if !src.len().is_multiple_of(Q5_0_BLOCK_BYTES) {
        return None;
    }
    let mut out = vec![0u8; src.len() / Q5_0_BLOCK_BYTES * Q8_0_BLOCK_BYTES];
    for (block, target) in src
        .chunks_exact(Q5_0_BLOCK_BYTES)
        .zip(out.chunks_exact_mut(Q8_0_BLOCK_BYTES))
    {
        target[0] = block[0];
        target[1] = block[1];
        let high_bits = u32::from_le_bytes([block[2], block[3], block[4], block[5]]);
        let quants = &block[6..22];
        for index in 0..16 {
            let byte = quants[index];
            let low = ((byte & 0x0F) as i32 | (((high_bits >> index) & 1) as i32) << 4) - 16;
            let high = ((byte >> 4) as i32 | (((high_bits >> (index + 16)) & 1) as i32) << 4) - 16;
            target[2 + index] = low as i8 as u8;
            target[18 + index] = high as i8 as u8;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::{dequantize, dot};

    fn q5_0_block(scale: u16, quants: &[u8; 16], high_bits: u32) -> Vec<u8> {
        let mut block = vec![0u8; Q5_0_BLOCK_BYTES];
        block[0..2].copy_from_slice(&scale.to_le_bytes());
        block[2..6].copy_from_slice(&high_bits.to_le_bytes());
        block[6..22].copy_from_slice(quants);
        block
    }

    fn all_five_bit_values() -> Vec<u8> {
        let mut quants = [0u8; 16];
        let mut high_bits = 0u32;
        for index in 0..16u32 {
            let low = index as u8;
            let high = index as u8 + 16;
            quants[index as usize] = (low & 0x0F) | ((high & 0x0F) << 4);
            high_bits |= ((low as u32 >> 4) & 1) << index;
            high_bits |= ((high as u32 >> 4) & 1) << (index + 16);
        }
        q5_0_block(0x3C00, &quants, high_bits)
    }

    #[test]
    fn keeps_every_weight_bit_identical() {
        let src = all_five_bit_values();
        let (kind, packed) = apply(TensorType::Q5_0, &src).expect("repack");
        assert_eq!(kind, TensorType::Q8_0);

        let mut before = [0f32; 32];
        let mut after = [0f32; 32];
        dequantize(TensorType::Q5_0, &src, &mut before).expect("before");
        dequantize(TensorType::Q8_0, &packed, &mut after).expect("after");
        assert_eq!(before.map(f32::to_bits), after.map(f32::to_bits));
    }

    #[test]
    fn keeps_signed_scales_and_dots() {
        let input: Vec<f32> = (0..32)
            .map(|index| ((index % 17) as f32 - 8.0) * 0.125)
            .collect();
        for scale in [0x3C00u16, 0xB800, 0x0B00, 0x7BFF] {
            let src = q5_0_block(scale, &[0xF5; 16], 0xA5C3_5A3C);
            let (_, packed) = apply(TensorType::Q5_0, &src).expect("repack");
            let raw = dot(TensorType::Q5_0, &src, &input).expect("raw");
            let widened = dot(TensorType::Q8_0, &packed, &input).expect("widened");
            assert_eq!(raw.to_bits(), widened.to_bits(), "scale {scale}");
        }
    }

    #[test]
    fn keeps_the_scale_bytes() {
        let src = q5_0_block(0x7BFF, &[0x00; 16], 0);
        let (_, packed) = apply(TensorType::Q5_0, &src).expect("repack");
        assert_eq!(packed[0], 0xFF);
        assert_eq!(packed[1], 0x7B);
    }

    #[test]
    fn rejects_partial_blocks() {
        assert!(apply(TensorType::Q5_0, &[0u8; 23]).is_none());
    }

    #[test]
    fn leaves_other_types_alone() {
        assert!(apply(TensorType::Q8_0, &[0u8; 34]).is_none());
        assert!(apply(TensorType::Q4_0, &[0u8; 18]).is_none());
    }
}
