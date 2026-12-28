use super::dot_scalar;
use super::dot_simd;
use super::prepared::PreparedInput;
use super::QuantError;
use crate::gguf::TensorType;

pub fn dot(kind: TensorType, weights: &[u8], input: &[f32]) -> Result<f32, QuantError> {
    let layout = kind.layout();
    let block = layout.bytes as usize;
    let elements = layout.elements as usize;

    if !weights.len().is_multiple_of(block) {
        return Err(QuantError::NotWholeBlocks {
            bytes: weights.len(),
            block,
        });
    }
    let expected = weights.len() / block * elements;
    if input.len() != expected {
        return Err(QuantError::InputMismatch {
            expected,
            found: input.len(),
        });
    }

    if let Some(value) = dot_simd::dot(kind, weights, input) {
        return Ok(value);
    }
    dot_scalar::dot(kind, weights, input)
}

pub fn dot_rows(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    out: &mut [f32],
) -> Result<(), QuantError> {
    validate_rows(kind, weights, row_bytes, input, out)?;
    run_rows(kind, weights, row_bytes, input, out)
}

pub(crate) fn dot_rows_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    prepared: &PreparedInput,
    out: &mut [f32],
) -> Result<(), QuantError> {
    let row_elements = validate_rows(kind, weights, row_bytes, input, out)?;
    if dot_simd::prepared_enabled(kind) {
        if prepared.len() != row_elements {
            return Err(QuantError::PreparedMismatch {
                expected: row_elements,
                found: prepared.len(),
            });
        }
        if dot_simd::dot_rows_prepared(kind, weights, row_bytes, prepared, out).is_some() {
            return Ok(());
        }
    }
    run_rows(kind, weights, row_bytes, input, out)
}

fn validate_rows(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    out: &mut [f32],
) -> Result<usize, QuantError> {
    let layout = kind.layout();
    let block = layout.bytes as usize;
    let elements = layout.elements as usize;

    if row_bytes == 0 || !row_bytes.is_multiple_of(block) {
        return Err(QuantError::RowShape { row_bytes, block });
    }
    if !weights.len().is_multiple_of(row_bytes) {
        return Err(QuantError::NotWholeBlocks {
            bytes: weights.len(),
            block: row_bytes,
        });
    }
    let row_elements = row_bytes / block * elements;
    if input.len() != row_elements {
        return Err(QuantError::InputMismatch {
            expected: row_elements,
            found: input.len(),
        });
    }
    let rows = weights.len() / row_bytes;
    if out.len() != rows {
        return Err(QuantError::OutputMismatch {
            expected: rows,
            found: out.len(),
        });
    }
    Ok(row_elements)
}

fn run_rows(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    out: &mut [f32],
) -> Result<(), QuantError> {
    if dot_simd::dot_rows(kind, weights, row_bytes, input, out).is_some() {
        return Ok(());
    }
    for (row, slot) in weights.chunks_exact(row_bytes).zip(out.iter_mut()) {
        *slot = dot_scalar::dot(kind, row, input)?;
    }
    Ok(())
}

pub fn dot_rows_batch(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) -> Result<(), QuantError> {
    let row_len = validate_batch(kind, weights, row_bytes, inputs, tokens, out)?;
    if tokens == 1 {
        return run_rows(kind, weights, row_bytes, inputs, out);
    }
    run_batch(kind, weights, row_bytes, inputs, tokens, row_len, out)
}

pub(crate) fn dot_rows_batch_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    prepared: &[PreparedInput],
    tokens: usize,
    out: &mut [f32],
) -> Result<(), QuantError> {
    let row_len = validate_batch(kind, weights, row_bytes, inputs, tokens, out)?;
    if dot_simd::prepared_enabled(kind) {
        if prepared.len() != tokens {
            return Err(QuantError::PreparedMismatch {
                expected: tokens,
                found: prepared.len(),
            });
        }
        for entry in prepared {
            if entry.len() != row_len {
                return Err(QuantError::PreparedMismatch {
                    expected: row_len,
                    found: entry.len(),
                });
            }
        }
        if tokens == 1 {
            if dot_simd::dot_rows_prepared(kind, weights, row_bytes, &prepared[0], out).is_some() {
                return Ok(());
            }
        } else if dot_simd::dot_rows_batch_prepared(kind, weights, row_bytes, prepared, tokens, out)
            .is_some()
        {
            return Ok(());
        }
    }
    if tokens == 1 {
        return run_rows(kind, weights, row_bytes, inputs, out);
    }
    run_batch(kind, weights, row_bytes, inputs, tokens, row_len, out)
}

fn validate_batch(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) -> Result<usize, QuantError> {
    let layout = kind.layout();
    let block = layout.bytes as usize;
    let elements = layout.elements as usize;

    if row_bytes == 0 || !row_bytes.is_multiple_of(block) {
        return Err(QuantError::RowShape { row_bytes, block });
    }
    if !weights.len().is_multiple_of(row_bytes) {
        return Err(QuantError::NotWholeBlocks {
            bytes: weights.len(),
            block: row_bytes,
        });
    }
    let row_len = row_bytes / block * elements;
    let expected = tokens * row_len;
    if inputs.len() != expected {
        return Err(QuantError::InputMismatch {
            expected,
            found: inputs.len(),
        });
    }
    let rows = weights.len() / row_bytes;
    let expected = rows * tokens;
    if out.len() != expected {
        return Err(QuantError::OutputMismatch {
            expected,
            found: out.len(),
        });
    }
    Ok(row_len)
}

fn run_batch(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    row_len: usize,
    out: &mut [f32],
) -> Result<(), QuantError> {
    if dot_simd::dot_rows_batch(kind, weights, row_bytes, inputs, tokens, out).is_some() {
        return Ok(());
    }
    for token in 0..tokens {
        let input = &inputs[token * row_len..(token + 1) * row_len];
        for (index, row) in weights.chunks_exact(row_bytes).enumerate() {
            out[index * tokens + token] = dot(kind, row, input)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::dequantize;
    use alloc::vec;
    use alloc::vec::Vec;

    const SUPPORTED: [TensorType; 9] = [
        TensorType::F32,
        TensorType::F16,
        TensorType::Bf16,
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ];

    const VECTORIZED: [TensorType; 6] = [
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ];

    const ROWS: usize = 4;

    fn next_byte(state: &mut u32) -> u8 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 16) as u8
    }

    fn set_scale(src: &mut [u8], block: usize, offset: usize, bits: u16) {
        for start in (0..src.len()).step_by(block) {
            src[start + offset..start + offset + 2].copy_from_slice(&bits.to_le_bytes());
        }
    }

    fn weights(kind: TensorType, blocks: usize) -> Vec<u8> {
        let layout = kind.layout();
        let block = layout.bytes as usize;
        let mut src = vec![0u8; block * blocks];
        let mut state = 0x1234_5678u32;
        for byte in src.iter_mut() {
            *byte = next_byte(&mut state);
        }
        match kind {
            TensorType::F32 => {
                for (index, chunk) in src.chunks_exact_mut(4).enumerate() {
                    let value = (index % 9) as f32 * 0.5 - 2.0;
                    chunk.copy_from_slice(&value.to_le_bytes());
                }
            }
            TensorType::F16 => {
                for chunk in src.chunks_exact_mut(2) {
                    let bits = 0x3C00 | (u16::from_le_bytes([chunk[0], chunk[1]]) & 0x03FF);
                    chunk.copy_from_slice(&bits.to_le_bytes());
                }
            }
            TensorType::Bf16 => {
                for chunk in src.chunks_exact_mut(2) {
                    let bits = 0x3F80 | (u16::from_le_bytes([chunk[0], chunk[1]]) & 0x007F);
                    chunk.copy_from_slice(&bits.to_le_bytes());
                }
            }
            TensorType::Q4_0 | TensorType::Q5_0 | TensorType::Q8_0 => {
                set_scale(&mut src, block, 0, 0x3C00);
            }
            TensorType::Q4K => {
                set_scale(&mut src, block, 0, 0x3C00);
                set_scale(&mut src, block, 2, 0x3800);
            }
            TensorType::Q5K => {
                set_scale(&mut src, block, 0, 0x3C00);
                set_scale(&mut src, block, 2, 0x3800);
            }
            TensorType::Q6K => set_scale(&mut src, block, 208, 0x3C00),
            other => panic!("no generator for {}", other.name()),
        }
        src
    }

    fn input(len: usize) -> Vec<f32> {
        (0..len)
            .map(|index| ((index % 13) as f32 - 6.0) * 0.25)
            .collect()
    }

    fn element_count(kind: TensorType, bytes: usize) -> usize {
        let layout = kind.layout();
        bytes / layout.bytes as usize * layout.elements as usize
    }

    fn magnitude(kind: TensorType, src: &[u8], values: &[f32]) -> f32 {
        let mut decoded = vec![0f32; values.len()];
        dequantize(kind, src, &mut decoded).expect("decode");
        decoded
            .iter()
            .zip(values)
            .map(|(weight, value)| (weight * value).abs())
            .sum()
    }

    fn layered(kind: TensorType) -> (Vec<u8>, usize) {
        let layout = kind.layout();
        let row_bytes = layout.bytes as usize * 2;
        let src = weights(kind, 2 * ROWS);
        (src, row_bytes)
    }

    fn assert_close(found: f32, expected: f32, scale: f32, label: &str) {
        let diff = (found - expected).abs();
        assert!(
            diff <= 1e-4 * (1.0 + scale),
            "{label}: {found:.9e} vs {expected:.9e}, diff {diff:.3e}"
        );
    }

    #[test]
    fn scalar_matches_dequantize_then_sum() {
        for kind in SUPPORTED {
            let src = weights(kind, 5);
            let len = element_count(kind, src.len());
            let values_in = input(len);
            let mut values = vec![0f32; len];
            dequantize(kind, &src, &mut values).expect("decode");
            let expected = values
                .iter()
                .zip(&values_in)
                .fold(0f32, |acc, (weight, value)| acc + weight * value);
            let found = dot_scalar::dot(kind, &src, &values_in).expect("dot");
            assert_eq!(found.to_bits(), expected.to_bits(), "{}", kind.name());
            assert!(found.is_finite(), "{}", kind.name());
        }
    }

    #[test]
    fn dispatcher_matches_scalar() {
        for kind in SUPPORTED {
            let src = weights(kind, 5);
            let len = element_count(kind, src.len());
            let values_in = input(len);
            let expected = dot_scalar::dot(kind, &src, &values_in).expect("scalar");
            let found = dot(kind, &src, &values_in).expect("dot");
            assert_close(
                found,
                expected,
                magnitude(kind, &src, &values_in),
                kind.name(),
            );
        }
    }

    #[test]
    fn simd_matches_scalar() {
        if !dot_simd::supported() {
            return;
        }
        for kind in VECTORIZED {
            let src = weights(kind, 5);
            let len = element_count(kind, src.len());
            let values_in = input(len);
            let expected = dot_scalar::dot(kind, &src, &values_in).expect("scalar");
            let found = dot_simd::dot(kind, &src, &values_in).expect("simd");
            assert_close(
                found,
                expected,
                magnitude(kind, &src, &values_in),
                kind.name(),
            );
        }
    }

    #[test]
    fn rows_match_single_row_dots() {
        for kind in SUPPORTED {
            let (src, row_bytes) = layered(kind);
            let row_elements = element_count(kind, row_bytes);
            let values_in = input(row_elements);
            let mut got = vec![0f32; ROWS];
            dot_rows(kind, &src, row_bytes, &values_in, &mut got).expect("rows");

            for (index, found) in got.iter().enumerate() {
                let row = &src[index * row_bytes..(index + 1) * row_bytes];
                let expected = dot(kind, row, &values_in).expect("dot");
                assert_close(
                    *found,
                    expected,
                    magnitude(kind, row, &values_in),
                    kind.name(),
                );
            }
        }
    }

    #[test]
    fn zero_weights_give_zero() {
        for kind in SUPPORTED {
            let src = vec![0u8; kind.layout().bytes as usize * 3];
            let len = element_count(kind, src.len());
            let found = dot(kind, &src, &input(len)).expect("dot");
            assert_eq!(found, 0.0, "{}", kind.name());
        }
    }

    #[test]
    fn rejects_partial_blocks() {
        assert_eq!(
            dot(TensorType::Q4_0, &[0u8; 17], &[0f32; 32]),
            Err(QuantError::NotWholeBlocks {
                bytes: 17,
                block: 18
            })
        );
    }

    #[test]
    fn rejects_wrong_input_length() {
        assert_eq!(
            dot(TensorType::Q8_0, &[0u8; 34], &[0f32; 31]),
            Err(QuantError::InputMismatch {
                expected: 32,
                found: 31
            })
        );
    }

    #[test]
    fn rejects_unsupported_types() {
        assert_eq!(
            dot(TensorType::Q3K, &[0u8; 110], &[0f32; 256]),
            Err(QuantError::Unsupported(TensorType::Q3K))
        );
    }

    #[test]
    fn rows_reject_broken_row_shape() {
        assert_eq!(
            dot_rows(
                TensorType::Q4_0,
                &[0u8; 36],
                17,
                &[0f32; 32],
                &mut [0f32; 2]
            ),
            Err(QuantError::RowShape {
                row_bytes: 17,
                block: 18
            })
        );
        assert_eq!(
            dot_rows(TensorType::Q4_0, &[0u8; 36], 0, &[0f32; 32], &mut [0f32; 2]),
            Err(QuantError::RowShape {
                row_bytes: 0,
                block: 18
            })
        );
    }

    #[test]
    fn rows_reject_partial_rows() {
        assert_eq!(
            dot_rows(
                TensorType::Q4_0,
                &[0u8; 56],
                18,
                &[0f32; 32],
                &mut [0f32; 4]
            ),
            Err(QuantError::NotWholeBlocks {
                bytes: 56,
                block: 18
            })
        );
    }

    #[test]
    fn rows_reject_wrong_output_length() {
        assert_eq!(
            dot_rows(
                TensorType::Q4_0,
                &[0u8; 36],
                18,
                &[0f32; 32],
                &mut [0f32; 3]
            ),
            Err(QuantError::OutputMismatch {
                expected: 2,
                found: 3
            })
        );
    }

    #[test]
    fn rows_reject_wrong_input_length() {
        assert_eq!(
            dot_rows(
                TensorType::Q4_0,
                &[0u8; 36],
                18,
                &[0f32; 31],
                &mut [0f32; 2]
            ),
            Err(QuantError::InputMismatch {
                expected: 32,
                found: 31
            })
        );
    }

    fn row_length(kind: TensorType, row_bytes: usize) -> usize {
        row_bytes / kind.layout().bytes as usize * kind.layout().elements as usize
    }

    #[test]
    fn batch_matches_one_token_at_a_time() {
        for kind in SUPPORTED {
            let (src, row_bytes) = layered(kind);
            let rows = src.len() / row_bytes;
            let row_len = row_length(kind, row_bytes);
            for tokens in [1usize, 2, 3, 4, 5] {
                let inputs: Vec<f32> = (0..tokens * row_len)
                    .map(|index| ((index % 11) as f32 - 5.0) * 0.125)
                    .collect();
                let mut out = vec![0f32; rows * tokens];
                dot_rows_batch(kind, &src, row_bytes, &inputs, tokens, &mut out).expect("batch");
                for row in 0..rows {
                    let weights = &src[row * row_bytes..(row + 1) * row_bytes];
                    for token in 0..tokens {
                        let input = &inputs[token * row_len..(token + 1) * row_len];
                        let expected = dot(kind, weights, input).expect("single");
                        assert_eq!(
                            out[row * tokens + token].to_bits(),
                            expected.to_bits(),
                            "{} row {row} token {token}",
                            kind.name()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn batch_of_no_tokens_does_nothing() {
        let (src, row_bytes) = layered(TensorType::Q4_0);
        let mut out = Vec::new();
        dot_rows_batch(TensorType::Q4_0, &src, row_bytes, &[], 0, &mut out).expect("batch");
        assert!(out.is_empty());
    }

    #[test]
    fn batch_rejects_wrong_input_length() {
        let (src, row_bytes) = layered(TensorType::Q4_0);
        let row_len = row_length(TensorType::Q4_0, row_bytes);
        let inputs = vec![0f32; 2 * row_len - 1];
        let mut out = vec![0f32; 2 * ROWS];
        assert_eq!(
            dot_rows_batch(TensorType::Q4_0, &src, row_bytes, &inputs, 2, &mut out),
            Err(QuantError::InputMismatch {
                expected: 2 * row_len,
                found: 2 * row_len - 1
            })
        );
    }

    #[test]
    fn batch_rejects_wrong_output_length() {
        let (src, row_bytes) = layered(TensorType::Q4_0);
        let row_len = row_length(TensorType::Q4_0, row_bytes);
        let inputs = vec![0f32; 2 * row_len];
        let mut out = vec![0f32; 2 * ROWS - 1];
        assert_eq!(
            dot_rows_batch(TensorType::Q4_0, &src, row_bytes, &inputs, 2, &mut out),
            Err(QuantError::OutputMismatch {
                expected: 2 * ROWS,
                found: 2 * ROWS - 1
            })
        );
    }
}
