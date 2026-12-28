use super::half::{read_bf16, read_f16};
use super::kquant::{
    scale_min, BLOCK_ELEMENTS, Q4_K_BLOCK_BYTES, Q5_K_BLOCK_BYTES, Q6_K_BLOCK_BYTES,
};
use super::QuantError;
use crate::gguf::TensorType;

pub(super) fn dot(kind: TensorType, weights: &[u8], input: &[f32]) -> Result<f32, QuantError> {
    Ok(match kind {
        TensorType::F32 => f32_dot(weights, input),
        TensorType::F16 => f16_dot(weights, input),
        TensorType::Bf16 => bf16_dot(weights, input),
        TensorType::Q4_0 => q4_0_dot(weights, input),
        TensorType::Q5_0 => q5_0_dot(weights, input),
        TensorType::Q8_0 => q8_0_dot(weights, input),
        TensorType::Q4K => q4_k_dot(weights, input),
        TensorType::Q5K => q5_k_dot(weights, input),
        TensorType::Q6K => q6_k_dot(weights, input),
        other => return Err(QuantError::Unsupported(other)),
    })
}

fn f32_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (bytes, &value) in src.chunks_exact(4).zip(input) {
        let weight = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        acc += weight * value;
    }
    acc
}

fn f16_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (bytes, &value) in src.chunks_exact(2).zip(input) {
        acc += read_f16(bytes) * value;
    }
    acc
}

fn bf16_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (bytes, &value) in src.chunks_exact(2).zip(input) {
        acc += read_bf16(bytes) * value;
    }
    acc
}

fn q4_0_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src.chunks_exact(18).zip(input.chunks_exact(32)) {
        let scale = read_f16(&block[0..2]);
        let quants = &block[2..18];
        for (index, &byte) in quants.iter().enumerate() {
            acc += scale * ((byte & 0x0F) as i32 - 8) as f32 * values[index];
        }
        for (index, &byte) in quants.iter().enumerate() {
            acc += scale * ((byte >> 4) as i32 - 8) as f32 * values[index + 16];
        }
    }
    acc
}

fn q5_0_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src.chunks_exact(22).zip(input.chunks_exact(32)) {
        let scale = read_f16(&block[0..2]);
        let high_bits = u32::from_le_bytes([block[2], block[3], block[4], block[5]]);
        let quants = &block[6..22];
        for (index, &byte) in quants.iter().enumerate() {
            let high = (((high_bits >> index) & 1) as u8) << 4;
            let q = ((byte & 0x0F) | high) as i32 - 16;
            acc += scale * q as f32 * values[index];
        }
        for (index, &byte) in quants.iter().enumerate() {
            let high = (((high_bits >> (index + 16)) & 1) as u8) << 4;
            let q = ((byte >> 4) | high) as i32 - 16;
            acc += scale * q as f32 * values[index + 16];
        }
    }
    acc
}

fn q8_0_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src.chunks_exact(34).zip(input.chunks_exact(32)) {
        let scale = read_f16(&block[0..2]);
        for (index, &raw) in block[2..34].iter().enumerate() {
            acc += scale * (raw as i8) as f32 * values[index];
        }
    }
    acc
}

fn q4_k_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src
        .chunks_exact(Q4_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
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

            for (index, &byte) in chunk.iter().enumerate() {
                acc += (factor0 * (byte & 0x0F) as f32 - offset0) * values[base + index];
            }
            for (index, &byte) in chunk.iter().enumerate() {
                acc += (factor1 * (byte >> 4) as f32 - offset1) * values[base + 32 + index];
            }
        }
    }
    acc
}

fn q5_k_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src
        .chunks_exact(Q5_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
    {
        let scale = read_f16(&block[0..2]);
        let minimum = read_f16(&block[2..4]);
        let scales = &block[4..16];
        let high = &block[16..48];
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
            let base = group * 64;

            for (index, &byte) in chunk.iter().enumerate() {
                let high0 = if high[index] & u1 != 0 { 16 } else { 0 };
                let q = (byte & 0x0F) as f32 + high0 as f32;
                acc += (factor0 * q - offset0) * values[base + index];
            }
            for (index, &byte) in chunk.iter().enumerate() {
                let high1 = if high[index] & u2 != 0 { 16 } else { 0 };
                let q = (byte >> 4) as f32 + high1 as f32;
                acc += (factor1 * q - offset1) * values[base + 32 + index];
            }
            is += 2;
            u1 <<= 2;
            u2 <<= 2;
        }
    }
    acc
}

fn q6_k_dot(src: &[u8], input: &[f32]) -> f32 {
    let mut acc = 0f32;
    for (block, values) in src
        .chunks_exact(Q6_K_BLOCK_BYTES)
        .zip(input.chunks_exact(BLOCK_ELEMENTS))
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

            for (index, &byte) in high.iter().enumerate() {
                let is = index / 16;
                let q = ((low0[index] & 0x0F) | ((byte & 0x03) << 4)) as i32 - 32;
                acc += scale * (block_scales[is] as i8) as f32 * q as f32 * values[base + index];
            }
            for (index, &byte) in high.iter().enumerate() {
                let is = index / 16;
                let q = ((low1[index] & 0x0F) | (((byte >> 2) & 0x03) << 4)) as i32 - 32;
                acc += scale
                    * (block_scales[is + 2] as i8) as f32
                    * q as f32
                    * values[base + 32 + index];
            }
            for (index, &byte) in high.iter().enumerate() {
                let is = index / 16;
                let q = ((low0[index] >> 4) | (((byte >> 4) & 0x03) << 4)) as i32 - 32;
                acc += scale
                    * (block_scales[is + 4] as i8) as f32
                    * q as f32
                    * values[base + 64 + index];
            }
            for (index, &byte) in high.iter().enumerate() {
                let is = index / 16;
                let q = ((low1[index] >> 4) | (((byte >> 6) & 0x03) << 4)) as i32 - 32;
                acc += scale
                    * (block_scales[is + 6] as i8) as f32
                    * q as f32
                    * values[base + 96 + index];
            }
        }
    }
    acc
}
