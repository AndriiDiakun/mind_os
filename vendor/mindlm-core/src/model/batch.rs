use alloc::format;
use alloc::string::ToString;
use alloc::vec;
use alloc::vec::Vec;

use super::rope::rms_norm;
use super::{silu, Config, Model, ModelError};
use crate::quant::PreparedInput;
use crate::tensor::Weights;

const BATCH_TOKENS: usize = 64;

struct Scratch {
    x: Vec<f32>,
    norm: Vec<f32>,
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    attn: Vec<f32>,
    proj: Vec<f32>,
    up: Vec<f32>,
    mixed: Vec<f32>,
    prepared: Vec<PreparedInput>,
}

impl Scratch {
    fn new(config: &Config, tokens: usize) -> Self {
        let hidden = config.hidden;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;
        let width = feed_forward.max(hidden);
        Self {
            x: vec![0.0; tokens * hidden],
            norm: vec![0.0; tokens * hidden],
            query: vec![0.0; tokens * hidden],
            key: vec![0.0; tokens * kv_dim],
            value: vec![0.0; tokens * kv_dim],
            attn: vec![0.0; tokens * hidden],
            proj: vec![0.0; tokens * width],
            up: vec![0.0; tokens * feed_forward],
            mixed: vec![0.0; tokens * feed_forward],
            prepared: (0..tokens).map(|_| PreparedInput::default()).collect(),
        }
    }
}

impl<'a> Model<'a> {
    pub fn forward_batch(&mut self, tokens: &[u32]) -> Result<(), ModelError> {
        if tokens.is_empty() {
            return Ok(());
        }
        if self.position + tokens.len() > self.capacity {
            return Err(ModelError::Capacity(self.capacity));
        }
        for &token in tokens {
            if token as usize >= self.config.vocab {
                return Err(ModelError::Shape(format!("token {token}")));
            }
        }
        if self.abort.is_some_and(|hook| hook()) {
            return Err(ModelError::Cancelled);
        }

        let mut scratch = Scratch::new(&self.config, tokens.len().min(BATCH_TOKENS));
        let mut base = self.position;
        let mut rest = tokens;
        let mut last = 0;
        while !rest.is_empty() {
            let take = rest.len().min(BATCH_TOKENS);
            let (chunk, remaining) = rest.split_at(take);
            self.forward_chunk(chunk, base, &mut scratch)?;
            base += take;
            last = take;
            rest = remaining;
        }

        let hidden = self.config.hidden;
        let offset = (last - 1) * hidden;
        rms_norm(
            &scratch.x[offset..offset + hidden],
            &self.output_norm,
            self.config.rms_epsilon,
            &mut self.norm,
        );
        if crate::quant::prepared_active() {
            self.prepared.prepare(&self.norm);
        }
        self.position = base;
        Ok(())
    }

    fn forward_chunk(
        &mut self,
        tokens: &[u32],
        base: usize,
        scratch: &mut Scratch,
    ) -> Result<(), ModelError> {
        let config = self.config;
        let hidden = config.hidden;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;
        let count = tokens.len();
        let weights = &self.weights;
        let abort = self.abort;

        let embedding = weights.get(&self.embedding)?;
        for (index, &token) in tokens.iter().enumerate() {
            embedding.dequantize_row(
                token as usize,
                &mut scratch.x[index * hidden..(index + 1) * hidden],
            )?;
        }

        for (layer_index, layer) in self.layers.iter().enumerate() {
            if abort.is_some_and(|hook| hook()) {
                return Err(ModelError::Cancelled);
            }
            norm_rows(
                &scratch.x,
                &layer.attn_norm,
                config.rms_epsilon,
                count,
                hidden,
                &mut scratch.norm,
            );
            prepare_batch(&mut scratch.prepared, &scratch.norm, count, hidden);
            matmul_prepared(
                weights,
                &layer.attn_q,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..hidden * count],
            )?;
            columns(
                &scratch.proj[..hidden * count],
                hidden,
                count,
                &layer.attn_q_bias,
                &mut scratch.query[..hidden * count],
            );
            matmul_prepared(
                weights,
                &layer.attn_k,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..kv_dim * count],
            )?;
            columns(
                &scratch.proj[..kv_dim * count],
                kv_dim,
                count,
                &layer.attn_k_bias,
                &mut scratch.key[..kv_dim * count],
            );
            matmul_prepared(
                weights,
                &layer.attn_v,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..kv_dim * count],
            )?;
            columns(
                &scratch.proj[..kv_dim * count],
                kv_dim,
                count,
                &layer.attn_v_bias,
                &mut scratch.value[..kv_dim * count],
            );

            for index in 0..count {
                let position = base + index;
                self.rope.prepare(position);
                let query = &mut scratch.query[index * hidden..(index + 1) * hidden];
                for head in 0..config.heads {
                    let start = head * config.head_dim;
                    self.rope.apply(&mut query[start..start + config.head_dim]);
                }
                let key = &mut scratch.key[index * kv_dim..(index + 1) * kv_dim];
                for head in 0..config.heads_kv {
                    let start = head * config.head_dim;
                    self.rope.apply(&mut key[start..start + config.head_dim]);
                }
                self.attention.store(
                    layer_index,
                    position,
                    key,
                    &scratch.value[index * kv_dim..(index + 1) * kv_dim],
                );
            }

            for index in 0..count {
                let position = base + index;
                self.attention.attend(
                    layer_index,
                    position,
                    &scratch.query[index * hidden..(index + 1) * hidden],
                    &mut scratch.attn[index * hidden..(index + 1) * hidden],
                );
            }

            prepare_batch(&mut scratch.prepared, &scratch.attn, count, hidden);
            matmul_prepared(
                weights,
                &layer.attn_output,
                &scratch.attn[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..hidden * count],
            )?;
            accumulate(
                &scratch.proj[..hidden * count],
                hidden,
                count,
                &mut scratch.x,
            );

            norm_rows(
                &scratch.x,
                &layer.ffn_norm,
                config.rms_epsilon,
                count,
                hidden,
                &mut scratch.norm,
            );
            prepare_batch(&mut scratch.prepared, &scratch.norm, count, hidden);
            matmul_prepared(
                weights,
                &layer.ffn_gate,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..feed_forward * count],
            )?;
            matmul_prepared(
                weights,
                &layer.ffn_up,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.up[..feed_forward * count],
            )?;
            combine(
                &scratch.proj[..feed_forward * count],
                &scratch.up[..feed_forward * count],
                feed_forward,
                count,
                &mut scratch.mixed[..feed_forward * count],
            );
            prepare_batch(&mut scratch.prepared, &scratch.mixed, count, feed_forward);
            matmul_prepared(
                weights,
                &layer.ffn_down,
                &scratch.mixed[..feed_forward * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..hidden * count],
            )?;
            accumulate(
                &scratch.proj[..hidden * count],
                hidden,
                count,
                &mut scratch.x,
            );
        }
        Ok(())
    }
}

fn norm_rows(
    input: &[f32],
    gain: &[f32],
    epsilon: f32,
    count: usize,
    width: usize,
    out: &mut [f32],
) {
    for index in 0..count {
        let start = index * width;
        let range = start..start + width;
        rms_norm(&input[range.clone()], gain, epsilon, &mut out[range]);
    }
}

fn prepare_batch(prepared: &mut [PreparedInput], input: &[f32], count: usize, width: usize) {
    if !crate::quant::prepared_active() {
        return;
    }
    for (index, entry) in prepared.iter_mut().take(count).enumerate() {
        let start = index * width;
        entry.prepare(&input[start..start + width]);
    }
}

fn matmul_prepared(
    weights: &Weights,
    name: &str,
    input: &[f32],
    prepared: &[PreparedInput],
    count: usize,
    out: &mut [f32],
) -> Result<(), ModelError> {
    let tensor = weights.get(name)?;
    if tensor.row_len() * count != input.len() || tensor.rows() * count != out.len() {
        return Err(ModelError::Shape(name.to_string()));
    }
    tensor.dot_rows_batch_prepared(input, prepared, count, out)?;
    Ok(())
}

fn columns(source: &[f32], rows: usize, count: usize, bias: &[f32], out: &mut [f32]) {
    if bias.is_empty() {
        for row in 0..rows {
            for index in 0..count {
                out[index * rows + row] = source[row * count + index];
            }
        }
        return;
    }
    for row in 0..rows {
        let offset = bias[row];
        for index in 0..count {
            out[index * rows + row] = source[row * count + index] + offset;
        }
    }
}

fn accumulate(source: &[f32], rows: usize, count: usize, out: &mut [f32]) {
    for row in 0..rows {
        for index in 0..count {
            out[index * rows + row] += source[row * count + index];
        }
    }
}

fn combine(gate: &[f32], up: &[f32], rows: usize, count: usize, out: &mut [f32]) {
    for row in 0..rows {
        for index in 0..count {
            out[index * rows + row] = silu(gate[row * count + index]) * up[row * count + index];
        }
    }
}
