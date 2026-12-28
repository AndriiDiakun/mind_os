pub(super) mod activation;
mod kquant;
mod legacy;
mod shared;

use core::sync::atomic::{AtomicU32, Ordering};

use crate::gguf::TensorType;
use crate::quant::prepared::PreparedInput;

static MASK: AtomicU32 = AtomicU32::new(0);

fn bit(kind: TensorType) -> u32 {
    match kind {
        TensorType::Q4_0 => 1,
        TensorType::Q5_0 => 2,
        TensorType::Q8_0 => 4,
        TensorType::Q4K => 8,
        TensorType::Q5K => 16,
        TensorType::Q6K => 32,
        _ => 0,
    }
}

pub fn set_kinds(kinds: &[TensorType]) {
    let mut mask = 0u32;
    for &kind in kinds {
        mask |= bit(kind);
    }
    MASK.store(mask, Ordering::Relaxed);
}

pub(super) fn enabled(kind: TensorType) -> bool {
    MASK.load(Ordering::Relaxed) & bit(kind) != 0
}

pub(super) fn any_enabled() -> bool {
    MASK.load(Ordering::Relaxed) != 0
}

type RowFn = unsafe fn(&[u8], &PreparedInput) -> f32;

fn row_fn(kind: TensorType) -> Option<RowFn> {
    Some(match kind {
        TensorType::Q4_0 => legacy::q4_0_row,
        TensorType::Q5_0 => legacy::q5_0_row,
        TensorType::Q8_0 => legacy::q8_0_row,
        TensorType::Q4K => kquant::q4_k_row,
        TensorType::Q5K => kquant::q5_k_row,
        TensorType::Q6K => kquant::q6_k_row,
        _ => return None,
    })
}

type RowsFn = unsafe fn(&[u8], usize, &PreparedInput, &mut [f32], usize);

fn rows_fn(kind: TensorType) -> Option<RowsFn> {
    Some(match kind {
        TensorType::Q4_0 => legacy::q4_0_rows,
        TensorType::Q8_0 => legacy::q8_0_rows,
        _ => return None,
    })
}

unsafe fn write_rows(
    kind: TensorType,
    row: RowFn,
    weights: &[u8],
    row_bytes: usize,
    prepared: &PreparedInput,
    out: &mut [f32],
    stride: usize,
) {
    if let Some(rows) = rows_fn(kind) {
        rows(weights, row_bytes, prepared, out, stride);
        return;
    }
    for (index, src) in weights.chunks_exact(row_bytes).enumerate() {
        out[index * stride] = row(src, prepared);
    }
}

pub(super) fn dot_rows_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    prepared: &PreparedInput,
    out: &mut [f32],
) -> Option<()> {
    let row = row_fn(kind)?;
    unsafe { write_rows(kind, row, weights, row_bytes, prepared, out, 1) };
    Some(())
}

pub(super) fn dot_rows(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    out: &mut [f32],
) -> Option<()> {
    let row = row_fn(kind)?;
    let mut prepared = PreparedInput::default();
    prepared.prepare(input).ok()?;
    unsafe { write_rows(kind, row, weights, row_bytes, &prepared, out, 1) };
    Some(())
}

pub(super) fn dot_rows_batch_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    prepared: &[PreparedInput],
    tokens: usize,
    out: &mut [f32],
) -> Option<()> {
    let row = row_fn(kind)?;
    for (token, entry) in prepared.iter().take(tokens).enumerate() {
        unsafe {
            write_rows(
                kind,
                row,
                weights,
                row_bytes,
                entry,
                &mut out[token..],
                tokens,
            )
        };
    }
    Some(())
}

pub(super) fn dot_rows_batch(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) -> Option<()> {
    let row = row_fn(kind)?;
    let layout = kind.layout();
    let row_len = row_bytes / layout.bytes as usize * layout.elements as usize;
    let mut prepared = PreparedInput::default();
    for token in 0..tokens {
        let input = &inputs[token * row_len..(token + 1) * row_len];
        prepared.prepare(input).ok()?;
        unsafe {
            write_rows(
                kind,
                row,
                weights,
                row_bytes,
                &prepared,
                &mut out[token..],
                tokens,
            )
        };
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::{dequantize, level, Level};
    use alloc::vec;
    use alloc::vec::Vec;

    const KINDS: [TensorType; 6] = [
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ];

    fn next_byte(state: &mut u32) -> u8 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 16) as u8
    }

    fn put_scale(block: &mut [u8], offset: usize, bits: u16) {
        block[offset..offset + 2].copy_from_slice(&bits.to_le_bytes());
    }

    fn build(kind: TensorType, blocks: usize) -> Vec<u8> {
        let layout = kind.layout();
        let size = layout.bytes as usize;
        let mut src = vec![0u8; size * blocks];
        let mut state = 0x1234_5678u32;
        for (index, block) in src.chunks_exact_mut(size).enumerate() {
            for byte in block.iter_mut() {
                *byte = next_byte(&mut state);
            }
            match kind {
                TensorType::Q4_0 => put_scale(block, 0, 0x3800),
                TensorType::Q5_0 => put_scale(block, 0, 0x3A00),
                TensorType::Q8_0 => put_scale(block, 0, 0x3C00),
                TensorType::Q4K => {
                    put_scale(block, 0, 0x3C00);
                    put_scale(block, 2, 0x3800);
                }
                TensorType::Q5K => {
                    put_scale(block, 0, 0x3C00);
                    put_scale(block, 2, 0x3800);
                }
                TensorType::Q6K => put_scale(block, 208, 0x3C00),
                _ => panic!("unsupported"),
            }
            if index == blocks - 1 {
                match kind {
                    TensorType::Q4_0 => {
                        for byte in &mut block[2..18] {
                            *byte = 0xFF;
                        }
                    }
                    TensorType::Q5_0 => {
                        for byte in &mut block[2..6] {
                            *byte = 0xFF;
                        }
                        for byte in &mut block[6..22] {
                            *byte = 0x00;
                        }
                    }
                    TensorType::Q8_0 => {
                        for (offset, byte) in block[2..34].iter_mut().enumerate() {
                            *byte = if offset % 2 == 0 { 0x80 } else { 0x7F };
                        }
                    }
                    TensorType::Q4K => {
                        for byte in &mut block[4..16] {
                            *byte = 0xE1;
                        }
                        for (offset, byte) in block[16..144].iter_mut().enumerate() {
                            *byte = if offset % 2 == 0 { 0x0F } else { 0xF0 };
                        }
                    }
                    TensorType::Q5K => {
                        for byte in &mut block[4..16] {
                            *byte = 0xE1;
                        }
                        for (offset, byte) in block[16..48].iter_mut().enumerate() {
                            *byte = if offset % 2 == 0 { 0xFF } else { 0x00 };
                        }
                        for (offset, byte) in block[48..176].iter_mut().enumerate() {
                            *byte = if offset % 2 == 0 { 0x0F } else { 0xF0 };
                        }
                    }
                    TensorType::Q6K => {
                        block[192] = 0x80;
                        block[193] = 0x7F;
                        block[194] = 0xFF;
                        block[195] = 0x01;
                        for (offset, byte) in block[0..192].iter_mut().enumerate() {
                            *byte = if offset % 3 == 0 { 0xFF } else { 0x00 };
                        }
                    }
                    _ => {}
                }
            }
        }
        src
    }

    fn make_input(len: usize) -> Vec<f32> {
        (0..len)
            .map(|index| {
                let block = index / 32;
                let scale = ((block * 37 + 11) % 13) as f32 + 0.5;
                let raw = ((index * 17 + block * 5) % 41) as f32 - 20.0;
                raw * 0.07 * scale
            })
            .collect()
    }

    fn reference(kind: TensorType, row: &[u8], act: &PreparedInput) -> (f64, f64) {
        let layout = kind.layout();
        let row_len = row.len() / layout.bytes as usize * layout.elements as usize;
        let mut decoded = vec![0f32; row_len];
        dequantize(kind, row, &mut decoded).expect("decode");
        let mut sum = 0f64;
        let mut magnitude = 0f64;
        for (index, &weight) in decoded.iter().enumerate() {
            let value = act.values[index] as f32 * act.scales[index / 32];
            let term = weight * value;
            sum += term as f64;
            magnitude += (term as f64).abs();
        }
        (sum, magnitude)
    }

    #[test]
    fn int8_rows_match_reference() {
        if level() != Level::Avx2 {
            return;
        }
        for kind in KINDS {
            let layout = kind.layout();
            let elements = layout.elements as usize;
            let blocks_per_row = if elements == 256 { 2 } else { 3 };
            let rows = 3usize;
            let row_bytes = layout.bytes as usize * blocks_per_row;
            let row_len = elements * blocks_per_row;
            let src = build(kind, blocks_per_row * rows);
            let input = make_input(row_len);
            let mut act = PreparedInput::default();
            act.prepare(&input).expect("prepare");
            let mut got = vec![0f32; rows];
            dot_rows(kind, &src, row_bytes, &input, &mut got).expect("rows");
            for (index, value) in got.iter().enumerate() {
                let row = &src[index * row_bytes..(index + 1) * row_bytes];
                let (expected, magnitude) = reference(kind, row, &act);
                let diff = (*value as f64 - expected).abs();
                assert!(
                    diff <= 1e-4 * (1.0 + magnitude),
                    "{} row {index}: {value} vs {expected}, diff {diff:.3e}",
                    kind.name()
                );
            }
        }
    }

    #[test]
    fn int8_batch_matches_single_token() {
        if level() != Level::Avx2 {
            return;
        }
        for kind in KINDS {
            let layout = kind.layout();
            let elements = layout.elements as usize;
            let blocks_per_row = if elements == 256 { 1 } else { 2 };
            let rows = 2usize;
            let row_bytes = layout.bytes as usize * blocks_per_row;
            let row_len = elements * blocks_per_row;
            let src = build(kind, blocks_per_row * rows);
            for tokens in [1usize, 2, 3] {
                let inputs: Vec<f32> = (0..tokens * row_len)
                    .map(|index| ((index % 19) as f32 - 9.0) * 0.11)
                    .collect();
                let mut batch = vec![0f32; rows * tokens];
                dot_rows_batch(kind, &src, row_bytes, &inputs, tokens, &mut batch).expect("batch");
                for token in 0..tokens {
                    let input = &inputs[token * row_len..(token + 1) * row_len];
                    let mut single = vec![0f32; rows];
                    dot_rows(kind, &src, row_bytes, input, &mut single).expect("single");
                    for row in 0..rows {
                        assert_eq!(
                            batch[row * tokens + token].to_bits(),
                            single[row].to_bits(),
                            "{} token {token} row {row}",
                            kind.name()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn prepared_rows_match_the_input_path() {
        if level() != Level::Avx2 {
            return;
        }
        for kind in KINDS {
            let layout = kind.layout();
            let elements = layout.elements as usize;
            let blocks_per_row = if elements == 256 { 1 } else { 2 };
            let rows = 3usize;
            let row_bytes = layout.bytes as usize * blocks_per_row;
            let row_len = elements * blocks_per_row;
            let src = build(kind, blocks_per_row * rows);
            let input = make_input(row_len);
            let mut prepared = PreparedInput::default();
            prepared.prepare(&input).expect("prepare");
            let mut direct = vec![0f32; rows];
            let mut from_prepared = vec![0f32; rows];
            dot_rows(kind, &src, row_bytes, &input, &mut direct).expect("direct");
            dot_rows_prepared(kind, &src, row_bytes, &prepared, &mut from_prepared)
                .expect("prepared");
            for index in 0..rows {
                assert_eq!(
                    direct[index].to_bits(),
                    from_prepared[index].to_bits(),
                    "{} row {index}",
                    kind.name()
                );
            }
        }
    }

    #[test]
    fn int8_zero_input_gives_zero() {
        if level() != Level::Avx2 {
            return;
        }
        for kind in KINDS {
            let layout = kind.layout();
            let blocks_per_row = if layout.elements == 256 { 1 } else { 2 };
            let row_bytes = layout.bytes as usize * blocks_per_row;
            let src = build(kind, blocks_per_row * 2);
            let input = vec![0f32; layout.elements as usize * blocks_per_row];
            let mut out = vec![1f32; 2];
            dot_rows(kind, &src, row_bytes, &input, &mut out).expect("rows");
            assert!(out.iter().all(|&value| value == 0.0), "{}", kind.name());
        }
    }
}
