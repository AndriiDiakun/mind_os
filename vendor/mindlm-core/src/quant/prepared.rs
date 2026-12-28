use alloc::vec::Vec;

use super::QuantError;

#[derive(Default)]
pub(crate) struct PreparedInput {
    pub(crate) values: Vec<i8>,
    pub(crate) scales: Vec<f32>,
    pub(crate) scaled_sums: Vec<f32>,
    pub(crate) corrections: Vec<f32>,
    pub(crate) offsets: Vec<i32>,
}

impl PreparedInput {
    pub(crate) fn prepare(&mut self, input: &[f32]) -> Result<(), QuantError> {
        if !input.len().is_multiple_of(32) {
            self.clear();
            return Ok(());
        }
        if let Some(result) = super::dot_simd::prepare_input_avx2(input, self) {
            return result;
        }
        self.prepare_scalar(input)
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    pub(crate) fn reset_output(&mut self, blocks: usize) -> Result<(), QuantError> {
        let values_len = blocks.checked_mul(32).ok_or(QuantError::OutOfMemory)?;
        let offsets_len = blocks.checked_mul(8).ok_or(QuantError::OutOfMemory)?;
        resize_zeroed(&mut self.values, values_len, 0i8)?;
        self.scales.clear();
        self.scaled_sums.clear();
        self.corrections.clear();
        self.offsets.clear();
        self.scales
            .try_reserve_exact(blocks)
            .map_err(|_| QuantError::OutOfMemory)?;
        self.scaled_sums
            .try_reserve_exact(blocks)
            .map_err(|_| QuantError::OutOfMemory)?;
        self.corrections
            .try_reserve_exact(offsets_len)
            .map_err(|_| QuantError::OutOfMemory)?;
        resize_zeroed(&mut self.offsets, offsets_len, 0)
    }

    pub(crate) fn push_meta(
        &mut self,
        scale: f32,
        left: i32,
        right: i32,
    ) -> Result<(), QuantError> {
        self.scales
            .try_reserve_exact(1)
            .map_err(|_| QuantError::OutOfMemory)?;
        self.scaled_sums
            .try_reserve_exact(1)
            .map_err(|_| QuantError::OutOfMemory)?;
        self.corrections
            .try_reserve_exact(8)
            .map_err(|_| QuantError::OutOfMemory)?;
        self.scales.push(scale);
        self.scaled_sums.push(scale * (left + right) as f32);
        self.corrections.extend_from_slice(&[
            -32.0 * left as f32,
            0.0,
            0.0,
            0.0,
            -32.0 * right as f32,
            0.0,
            0.0,
            0.0,
        ]);
        Ok(())
    }

    fn clear(&mut self) {
        self.values.clear();
        self.scales.clear();
        self.scaled_sums.clear();
        self.corrections.clear();
        self.offsets.clear();
    }

    fn prepare_scalar(&mut self, input: &[f32]) -> Result<(), QuantError> {
        let blocks = input.len() / 32;
        self.reset_output(blocks)?;
        for (block, chunk) in input.chunks_exact(32).enumerate() {
            let mut max = 0f32;
            for &value in chunk {
                let abs = if value < 0.0 { -value } else { value };
                if abs > max {
                    max = abs;
                }
            }
            let mut left = 0i32;
            let mut right = 0i32;
            let start = block * 32;
            let scale = if max > 0.0 {
                let scale = max / 127.0;
                let inv = 127.0 / max;
                for (offset, &value) in chunk.iter().enumerate() {
                    let rounded = libm::roundf(value * inv) as i32;
                    let q = rounded.clamp(-127, 127) as i8;
                    self.values[start + offset] = q;
                    if offset < 16 {
                        left += q as i32;
                    } else {
                        right += q as i32;
                    }
                }
                scale
            } else {
                self.values[start..start + 32].fill(0);
                0.0
            };
            for group in 0..8 {
                let base = start + group * 4;
                let sum = (self.values[base] as i32)
                    + (self.values[base + 1] as i32)
                    + (self.values[base + 2] as i32)
                    + (self.values[base + 3] as i32);
                self.offsets[block * 8 + group] = sum * 16;
            }
            self.push_meta(scale, left, right)?;
        }
        Ok(())
    }
}

fn resize_zeroed<T: Clone>(values: &mut Vec<T>, len: usize, value: T) -> Result<(), QuantError> {
    if len > values.len() {
        values
            .try_reserve_exact(len - values.len())
            .map_err(|_| QuantError::OutOfMemory)?;
    }
    values.resize(len, value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn zero_input_has_zero_scale_and_quants() {
        let mut prepared = PreparedInput::default();
        prepared.prepare(&[0f32; 64]).expect("prepare");
        assert_eq!(prepared.values, vec![0i8; 64]);
        assert_eq!(prepared.scales, vec![0f32; 2]);
        assert_eq!(prepared.scaled_sums, vec![0f32; 2]);
        assert_eq!(prepared.corrections, vec![0f32; 16]);
        assert_eq!(prepared.offsets, vec![0i32; 16]);
    }

    #[test]
    fn quantizes_to_signed_range_with_block_scale() {
        let mut input = vec![0f32; 32];
        input[0] = 2.0;
        input[1] = -1.0;
        input[16] = 0.5;
        let mut prepared = PreparedInput::default();
        prepared.prepare(&input).expect("prepare");
        assert_eq!(prepared.values[0], 127);
        assert_eq!(prepared.values[1], -64);
        assert_eq!(prepared.values[16], 32);
        assert!((prepared.scales[0] - 2.0 / 127.0).abs() < 1e-9);
        assert!((prepared.scaled_sums[0] - prepared.scales[0] * 95.0).abs() < 1e-9);
        assert_eq!(prepared.corrections[0], -32.0 * 63.0);
        assert_eq!(prepared.corrections[4], -32.0 * 32.0);
        assert_eq!(prepared.corrections[1], 0.0);
        assert_eq!(prepared.offsets[0], 16 * 63);
        assert_eq!(prepared.offsets[4], 16 * 32);
        assert_eq!(prepared.offsets[1], 0);
    }

    #[test]
    fn negative_extreme_is_clamped() {
        let mut input = vec![0f32; 32];
        input[0] = -1.0;
        input[1] = 1.0;
        let mut prepared = PreparedInput::default();
        prepared.prepare(&input).expect("prepare");
        assert_eq!(prepared.values[0], -127);
        assert_eq!(prepared.values[1], 127);
    }

    #[test]
    fn blocks_are_quantized_independently() {
        let mut input = vec![0f32; 64];
        input[0] = 1.0;
        input[32] = 10.0;
        let mut prepared = PreparedInput::default();
        prepared.prepare(&input).expect("prepare");
        assert_eq!(prepared.values[0], 127);
        assert_eq!(prepared.values[32], 127);
        assert!((prepared.scales[0] - 1.0 / 127.0).abs() < 1e-9);
        assert!((prepared.scales[1] - 10.0 / 127.0).abs() < 1e-9);
    }

    #[test]
    fn prepare_reuses_buffers_for_repeated_and_smaller_inputs() {
        let small = vec![1f32; 64];
        let large = vec![2f32; 256];
        let mut prepared = PreparedInput::default();
        prepared.prepare(&small).expect("prepare");
        prepared.prepare(&large).expect("prepare");
        assert_eq!(prepared.len(), 256);
        assert_eq!(prepared.values[0], 127);
        assert_eq!(prepared.scales.len(), 8);
        let values_capacity = prepared.values.capacity();
        let scales_capacity = prepared.scales.capacity();
        let corrections_capacity = prepared.corrections.capacity();
        prepared.prepare(&large).expect("prepare");
        assert_eq!(prepared.values.capacity(), values_capacity);
        assert_eq!(prepared.scales.capacity(), scales_capacity);
        assert_eq!(prepared.corrections.capacity(), corrections_capacity);
        prepared.prepare(&small).expect("prepare");
        assert_eq!(prepared.len(), 64);
        assert_eq!(prepared.scales.len(), 2);
        prepared.prepare(&vec![0f32; 64]).expect("prepare");
        assert_eq!(prepared.values, vec![0i8; 64]);
        assert_eq!(prepared.offsets, vec![0i32; 16]);
    }

    #[test]
    fn rejects_overflowing_prepared_buffer_size() {
        let mut prepared = PreparedInput::default();
        assert!(prepared.reset_output(usize::MAX / 32 + 1).is_err());
    }

    #[test]
    fn allocations_match_accounted_capacity() {
        let mut prepared = PreparedInput::default();
        prepared.reset_output(1).expect("reset");
        assert_eq!(prepared.values.capacity(), 32);
        assert_eq!(prepared.scales.capacity(), 1);
        assert_eq!(prepared.scaled_sums.capacity(), 1);
        assert_eq!(prepared.corrections.capacity(), 8);
        assert_eq!(prepared.offsets.capacity(), 8);
        prepared.prepare(&[0f32; 64]).expect("prepare");
        assert_eq!(prepared.values.capacity(), 64);
        assert_eq!(prepared.scales.capacity(), 2);
        assert_eq!(prepared.scaled_sums.capacity(), 2);
        assert_eq!(prepared.corrections.capacity(), 16);
        assert_eq!(prepared.offsets.capacity(), 16);
    }
}
