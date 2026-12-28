use alloc::vec::Vec;

use crate::model::{zeroed_f32, zeroed_u16};
use crate::quant::half::{encode_f16, f16};

pub(super) enum KvCache {
    Half {
        keys: Vec<Vec<u16>>,
        values: Vec<Vec<u16>>,
    },
    Full {
        keys: Vec<Vec<f32>>,
        values: Vec<Vec<f32>>,
    },
}

impl KvCache {
    pub(super) fn new(layers: usize, capacity: usize, kv_dim: usize, half: bool) -> Option<Self> {
        let len = capacity.checked_mul(kv_dim)?;
        if half {
            let mut keys = Vec::new();
            let mut values = Vec::new();
            keys.try_reserve_exact(layers).ok()?;
            values.try_reserve_exact(layers).ok()?;
            for _ in 0..layers {
                keys.push(zeroed_u16(len)?);
                values.push(zeroed_u16(len)?);
            }
            Some(Self::Half { keys, values })
        } else {
            let mut keys = Vec::new();
            let mut values = Vec::new();
            keys.try_reserve_exact(layers).ok()?;
            values.try_reserve_exact(layers).ok()?;
            for _ in 0..layers {
                keys.push(zeroed_f32(len)?);
                values.push(zeroed_f32(len)?);
            }
            Some(Self::Full { keys, values })
        }
    }

    pub(super) fn store(
        &mut self,
        layer: usize,
        position: usize,
        kv_dim: usize,
        key: &[f32],
        value: &[f32],
    ) {
        let start = position * kv_dim;
        match self {
            Self::Half { keys, values } => {
                encode_half_row(key, &mut keys[layer][start..start + kv_dim]);
                encode_half_row(value, &mut values[layer][start..start + kv_dim]);
            }
            Self::Full { keys, values } => {
                keys[layer][start..start + kv_dim].copy_from_slice(key);
                values[layer][start..start + kv_dim].copy_from_slice(value);
            }
        }
    }
}

fn encode_half_row(src: &[f32], dst: &mut [u16]) {
    let len = src.len().min(dst.len());
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    if super::avx2_enabled() {
        unsafe {
            super::simd::encode_half_avx2(&src[..len], &mut dst[..len]);
        }
        return;
    }
    for index in 0..len {
        dst[index] = encode_f16(src[index]);
    }
}

pub(super) fn dot_f32(left: &[f32], right: &[f32]) -> f32 {
    let len = left.len().min(right.len());
    let mut sum = 0f32;
    for index in 0..len {
        sum += left[index] * right[index];
    }
    sum
}

pub(super) fn dot_half(query: &[f32], key: &[u16]) -> f32 {
    let len = query.len().min(key.len());
    let mut sum = 0f32;
    for index in 0..len {
        sum += query[index] * f16(key[index]);
    }
    sum
}

pub(super) fn add_scaled_half(out: &mut [f32], value: &[u16], weight: f32) {
    let len = out.len().min(value.len());
    for index in 0..len {
        out[index] += weight * f16(value[index]);
    }
}
