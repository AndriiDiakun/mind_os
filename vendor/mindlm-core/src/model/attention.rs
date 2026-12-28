use alloc::vec::Vec;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use crate::quant::Level;

use super::zeroed_f32;

mod kv;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod simd;
mod softmax;

use kv::{add_scaled_half, dot_f32, dot_half, KvCache};
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use simd::*;
use softmax::softmax;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use softmax::softmax_avx2;

#[derive(Clone, Copy)]
struct Geometry {
    heads: usize,
    heads_kv: usize,
    head_dim: usize,
    kv_dim: usize,
    capacity: usize,
    start: usize,
    len: usize,
    scale: f32,
    softcap: Option<f32>,
}

pub struct Attention {
    cache: KvCache,
    scores: Vec<f32>,
    kv_dim: usize,
    heads: usize,
    heads_kv: usize,
    head_dim: usize,
    capacity: usize,
}

impl Attention {
    pub fn new(
        layers: usize,
        heads: usize,
        heads_kv: usize,
        head_dim: usize,
        capacity: usize,
    ) -> Option<Self> {
        Self::new_with_half(layers, heads, heads_kv, head_dim, capacity, avx2_enabled())
    }

    fn new_with_half(
        layers: usize,
        heads: usize,
        heads_kv: usize,
        head_dim: usize,
        capacity: usize,
        half: bool,
    ) -> Option<Self> {
        let kv_dim = heads_kv.checked_mul(head_dim)?;
        let scores_len = capacity.checked_mul(heads)?;
        let cache = KvCache::new(layers, capacity, kv_dim, half)?;
        let scores = zeroed_f32(scores_len)?;
        Some(Self {
            cache,
            scores,
            kv_dim,
            heads,
            heads_kv,
            head_dim,
            capacity,
        })
    }

    pub fn store(&mut self, layer: usize, position: usize, key: &[f32], value: &[f32]) {
        let kv_dim = self.kv_dim;
        self.cache.store(layer, position, kv_dim, key, value);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attend(
        &mut self,
        layer: usize,
        position: usize,
        query: &[f32],
        out: &mut [f32],
        scale: f32,
        softcap: Option<f32>,
        window: usize,
    ) {
        let len = position + 1;
        let start = if window > 0 && window < len {
            len - window
        } else {
            0
        };
        let geometry = Geometry {
            heads: self.heads,
            heads_kv: self.heads_kv,
            head_dim: self.head_dim,
            kv_dim: self.kv_dim,
            capacity: self.capacity,
            start,
            len,
            scale,
            softcap,
        };
        let Self { cache, scores, .. } = self;
        let avx2 = avx2_enabled();
        match cache {
            KvCache::Half { keys, values } => attend_half(
                query,
                out,
                &keys[layer],
                &values[layer],
                scores,
                geometry,
                avx2,
            ),
            KvCache::Full { keys, values } => {
                attend_full(query, out, &keys[layer], &values[layer], scores, geometry)
            }
        }
    }
}

fn apply_softcap(values: &mut [f32], softcap: Option<f32>) {
    let Some(cap) = softcap else {
        return;
    };
    for value in values.iter_mut() {
        *value = libm::tanhf(*value / cap) * cap;
    }
}

fn attend_half(
    query: &[f32],
    out: &mut [f32],
    keys: &[u16],
    values: &[u16],
    scores: &mut [f32],
    geometry: Geometry,
    avx2: bool,
) {
    let group = geometry.heads / geometry.heads_kv;
    let head_dim = geometry.head_dim;
    let kv_dim = geometry.kv_dim;
    let capacity = geometry.capacity;
    let start = geometry.start;
    let len = geometry.len;
    let scale = geometry.scale;
    let softcap = geometry.softcap;

    for kv_head in 0..geometry.heads_kv {
        let first_head = kv_head * group;
        let group_heads = group.min(geometry.heads - first_head);

        #[cfg(all(feature = "simd", target_arch = "x86_64"))]
        if avx2 && group_heads == 7 && head_dim.is_multiple_of(8) {
            unsafe {
                scores_group7_avx2(
                    query,
                    first_head,
                    head_dim,
                    keys,
                    kv_head * head_dim,
                    kv_dim,
                    start,
                    len,
                    capacity,
                    scores,
                    scale,
                );
                for offset in 0..7 {
                    let head = first_head + offset;
                    let row = &mut scores[head * capacity + start..head * capacity + len];
                    apply_softcap(row, softcap);
                    softmax_avx2(row);
                }
                accumulate_group7_avx2(
                    out,
                    first_head,
                    head_dim,
                    values,
                    kv_head * head_dim,
                    kv_dim,
                    start,
                    len,
                    capacity,
                    scores,
                );
            }
            continue;
        }

        for token in start..len {
            let key_start = token * kv_dim + kv_head * head_dim;
            let key = &keys[key_start..key_start + head_dim];
            for offset in 0..group_heads {
                let head = first_head + offset;
                let query_head = &query[head * head_dim..head * head_dim + head_dim];
                let score = if avx2 {
                    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                    unsafe {
                        dot_half_avx2(query_head, key)
                    }
                    #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
                    {
                        dot_half(query_head, key)
                    }
                } else {
                    dot_half(query_head, key)
                };
                scores[head * capacity + token] = score * scale;
            }
        }

        for offset in 0..group_heads {
            let head = first_head + offset;
            let row = &mut scores[head * capacity + start..head * capacity + len];
            apply_softcap(row, softcap);
            if avx2 {
                #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                unsafe {
                    softmax_avx2(row);
                }
            } else {
                softmax(row);
            }
            let out_head = &mut out[head * head_dim..head * head_dim + head_dim];
            out_head.fill(0.0);
        }

        for token in start..len {
            let value_start = token * kv_dim + kv_head * head_dim;
            let value = &values[value_start..value_start + head_dim];
            for offset in 0..group_heads {
                let head = first_head + offset;
                let weight = scores[head * capacity + token];
                let out_head = &mut out[head * head_dim..head * head_dim + head_dim];
                if avx2 {
                    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
                    unsafe {
                        add_scaled_half_avx2(out_head, value, weight);
                    }
                } else {
                    add_scaled_half(out_head, value, weight);
                }
            }
        }
    }
}

fn attend_full(
    query: &[f32],
    out: &mut [f32],
    keys: &[f32],
    values: &[f32],
    scores: &mut [f32],
    geometry: Geometry,
) {
    let group = geometry.heads / geometry.heads_kv;
    let head_dim = geometry.head_dim;
    let kv_dim = geometry.kv_dim;
    let capacity = geometry.capacity;
    let start = geometry.start;
    let len = geometry.len;
    let scale = geometry.scale;
    let softcap = geometry.softcap;

    for kv_head in 0..geometry.heads_kv {
        let first_head = kv_head * group;
        let group_heads = group.min(geometry.heads - first_head);
        for token in start..len {
            let key_start = token * kv_dim + kv_head * head_dim;
            let key = &keys[key_start..key_start + head_dim];
            for offset in 0..group_heads {
                let head = first_head + offset;
                let query_head = &query[head * head_dim..head * head_dim + head_dim];
                scores[head * capacity + token] = dot_f32(query_head, key) * scale;
            }
        }
        for offset in 0..group_heads {
            let head = first_head + offset;
            let row = &mut scores[head * capacity + start..head * capacity + len];
            apply_softcap(row, softcap);
            softmax(row);
            let out_head = &mut out[head * head_dim..head * head_dim + head_dim];
            out_head.fill(0.0);
        }
        for token in start..len {
            let value_start = token * kv_dim + kv_head * head_dim;
            let value = &values[value_start..value_start + head_dim];
            for offset in 0..group_heads {
                let head = first_head + offset;
                let weight = scores[head * capacity + token];
                let out_head = &mut out[head * head_dim..head * head_dim + head_dim];
                for (slot, &item) in out_head.iter_mut().zip(value) {
                    *slot += weight * item;
                }
            }
        }
    }
}

pub(super) fn cache_bytes(layers: usize, capacity: usize, kv_dim: usize) -> Option<u64> {
    let element = if avx2_enabled() { 2u64 } else { 4u64 };
    u64::try_from(layers)
        .ok()?
        .checked_mul(u64::try_from(capacity).ok()?)?
        .checked_mul(u64::try_from(kv_dim).ok()?)?
        .checked_mul(2)?
        .checked_mul(element)
}

pub(super) fn avx2_enabled() -> bool {
    #[cfg(all(feature = "simd", target_arch = "x86_64"))]
    {
        crate::quant::level() == Level::Avx2
    }
    #[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::softmax::softmax;
    use super::*;

    fn attend_default(
        attention: &mut Attention,
        layer: usize,
        position: usize,
        query: &[f32],
        out: &mut [f32],
    ) {
        let scale = libm::sqrtf(attention.head_dim as f32).recip();
        attention.attend(layer, position, query, out, scale, None, 0);
    }

    #[test]
    fn rejects_overflowing_allocation_sizes() {
        assert!(Attention::new(1, usize::MAX, 1, 2, 2).is_none());
        assert!(Attention::new(1, 1, 1, 2, usize::MAX).is_none());
    }

    #[test]
    fn averages_values_when_scores_are_equal() {
        let mut attention = Attention::new(1, 1, 1, 2, 2).expect("attention");
        attention.store(0, 0, &[1.0, 0.0], &[1.0, 2.0]);
        attention.store(0, 1, &[1.0, 0.0], &[3.0, 4.0]);

        let mut out = [0f32; 2];
        attend_default(&mut attention, 0, 1, &[1.0, 0.0], &mut out);
        assert!((out[0] - 2.0).abs() < 1e-6);
        assert!((out[1] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn picks_the_nearest_value() {
        let mut attention = Attention::new(1, 1, 1, 2, 2).expect("attention");
        attention.store(0, 0, &[1.0, 0.0], &[1.0, 0.0]);
        attention.store(0, 1, &[0.0, 1.0], &[0.0, 1.0]);

        let mut out = [0f32; 2];
        attend_default(&mut attention, 0, 1, &[10.0, 0.0], &mut out);
        assert!(out[0] > 0.999);
        assert!(out[1] < 1e-3);
    }

    #[test]
    fn grouped_heads_share_keys() {
        let mut attention = Attention::new(1, 2, 1, 2, 1).expect("attention");
        attention.store(0, 0, &[1.0, 1.0], &[5.0, 7.0]);

        let mut out = [0f32; 4];
        attend_default(&mut attention, 0, 0, &[1.0, 1.0, 1.0, 1.0], &mut out);
        assert!((out[0] - 5.0).abs() < 1e-6);
        assert!((out[1] - 7.0).abs() < 1e-6);
        assert!((out[2] - 5.0).abs() < 1e-6);
        assert!((out[3] - 7.0).abs() < 1e-6);
    }

    #[test]
    fn sliding_window_ignores_older_tokens() {
        let mut attention = Attention::new(1, 1, 1, 2, 4).expect("attention");
        for position in 0..4usize {
            attention.store(
                0,
                position,
                &[1.0, 0.0],
                &[(position + 1) as f32, 0.0],
            );
        }
        let mut out = [0f32; 2];
        let scale = 0.5;
        attention.attend(0, 3, &[1.0, 0.0], &mut out, scale, None, 2);
        assert!((out[0] - 3.5).abs() < 1e-6);
        attention.attend(0, 3, &[1.0, 0.0], &mut out, scale, None, 0);
        assert!((out[0] - 2.5).abs() < 1e-6);
    }

    #[test]
    fn softmax_of_a_single_value_is_one() {
        let mut values = [3.5];
        softmax(&mut values);
        assert!((values[0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn half_cache_matches_full_cache() {
        let mut half = Attention::new_with_half(2, 4, 2, 8, 3, true).expect("attention");
        let mut full = Attention::new_with_half(2, 4, 2, 8, 3, false).expect("attention");
        for layer in 0..2 {
            for position in 0..3 {
                let base = (layer * 3 + position) as f32 * 0.1;
                let key: Vec<f32> = (0..16)
                    .map(|index| ((index % 7) as f32 - 3.0) * 0.25 + base)
                    .collect();
                let value: Vec<f32> = (0..16)
                    .map(|index| ((index % 5) as f32 - 2.0) * 0.5 - base)
                    .collect();
                half.store(layer, position, &key, &value);
                full.store(layer, position, &key, &value);
            }
        }
        let query: Vec<f32> = (0..32)
            .map(|index| ((index % 9) as f32 - 4.0) * 0.125)
            .collect();
        for layer in 0..2 {
            for position in 0..3 {
                let mut half_out = [0f32; 32];
                let mut full_out = [0f32; 32];
                attend_default(&mut half, layer, position, &query, &mut half_out);
                attend_default(&mut full, layer, position, &query, &mut full_out);
                for index in 0..32 {
                    assert!((half_out[index] - full_out[index]).abs() < 5e-3);
                }
            }
        }
    }

    #[test]
    fn windowed_half_cache_matches_full_cache() {
        let mut half = Attention::new_with_half(1, 2, 1, 8, 5, true).expect("attention");
        let mut full = Attention::new_with_half(1, 2, 1, 8, 5, false).expect("attention");
        for position in 0..5usize {
            let base = position as f32 * 0.1;
            let key: Vec<f32> = (0..8)
                .map(|index| ((index % 5) as f32 - 2.0) * 0.25 + base)
                .collect();
            let value: Vec<f32> = (0..8)
                .map(|index| ((index % 3) as f32 - 1.0) * 0.5 - base)
                .collect();
            half.store(0, position, &key, &value);
            full.store(0, position, &key, &value);
        }
        let query: Vec<f32> = (0..16)
            .map(|index| ((index % 7) as f32 - 3.0) * 0.125)
            .collect();
        let mut half_out = [0f32; 16];
        let mut full_out = [0f32; 16];
        half.attend(0, 4, &query, &mut half_out, 0.25, Some(30.0), 2);
        full.attend(0, 4, &query, &mut full_out, 0.25, Some(30.0), 2);
        for index in 0..16 {
            assert!((half_out[index] - full_out[index]).abs() < 5e-3);
        }
    }
}
