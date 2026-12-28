use alloc::format;
use alloc::vec::Vec;

use super::layer::Matrix;
use super::rope::{rms_norm, rms_norm_in_place};
use super::{activate, zeroed_f32, Config, Model, ModelError};
use crate::quant::PreparedInput;
use crate::tensor::Weights;

pub(super) const BATCH_TOKENS: usize = 64;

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
    fn new(config: &Config, tokens: usize) -> Option<Self> {
        let hidden = config.hidden;
        let q_dim = config.q_dim;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;
        let width = feed_forward.max(hidden).max(q_dim).max(kv_dim);
        let token_hidden = tokens.checked_mul(hidden)?;
        let token_q = tokens.checked_mul(q_dim)?;
        let token_kv = tokens.checked_mul(kv_dim)?;
        let token_width = tokens.checked_mul(width)?;
        let token_ff = tokens.checked_mul(feed_forward)?;
        let mut prepared = Vec::new();
        prepared.try_reserve_exact(tokens).ok()?;
        for _ in 0..tokens {
            prepared.push(PreparedInput::default());
        }
        Some(Self {
            x: zeroed_f32(token_hidden)?,
            norm: zeroed_f32(token_hidden)?,
            query: zeroed_f32(token_q)?,
            key: zeroed_f32(token_kv)?,
            value: zeroed_f32(token_kv)?,
            attn: zeroed_f32(token_q)?,
            proj: zeroed_f32(token_width)?,
            up: zeroed_f32(token_ff)?,
            mixed: zeroed_f32(token_ff)?,
            prepared,
        })
    }
}

impl<'a> Model<'a> {
    pub fn forward_batch(&mut self, tokens: &[u32]) -> Result<(), ModelError> {
        if tokens.is_empty() {
            return Ok(());
        }
        if self
            .position
            .checked_add(tokens.len())
            .is_none_or(|end| end > self.capacity)
        {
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

        let mut scratch = Scratch::new(&self.config, tokens.len().min(BATCH_TOKENS))
            .ok_or(ModelError::Memory)?;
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
            self.prepared
                .prepare(&self.norm)
                .map_err(|_| ModelError::Memory)?;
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
        let head_dim = config.head_dim;
        let q_dim = config.q_dim;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;
        let count = tokens.len();
        let weights = &self.weights;
        let abort = self.abort;

        let embedding = weights.get(&self.embedding)?;
        for (index, &token) in tokens.iter().enumerate() {
            let row = &mut scratch.x[index * hidden..(index + 1) * hidden];
            embedding.dequantize_row(token as usize, row)?;
            if config.embedding_scale != 1.0 {
                for value in row.iter_mut() {
                    *value *= config.embedding_scale;
                }
            }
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
            prepare_batch(&mut scratch.prepared, &scratch.norm, count, hidden)?;
            matmul_prepared(
                weights,
                &layer.attn_q,
                &scratch.norm[..hidden * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..q_dim * count],
            )?;
            columns(
                &scratch.proj[..q_dim * count],
                q_dim,
                count,
                &layer.attn_q_bias,
                &mut scratch.query[..q_dim * count],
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

            let sliding = config.layer_is_sliding(layer_index);
            for index in 0..count {
                let position = base + index;
                let query = &mut scratch.query[index * q_dim..(index + 1) * q_dim];
                let key = &mut scratch.key[index * kv_dim..(index + 1) * kv_dim];
                if !layer.attn_q_norm.is_empty() {
                    for head in 0..config.heads {
                        let start = head * head_dim;
                        rms_norm_in_place(
                            &mut query[start..start + head_dim],
                            &layer.attn_q_norm,
                            config.rms_epsilon,
                        );
                    }
                }
                if !layer.attn_k_norm.is_empty() {
                    for head in 0..config.heads_kv {
                        let start = head * head_dim;
                        rms_norm_in_place(
                            &mut key[start..start + head_dim],
                            &layer.attn_k_norm,
                            config.rms_epsilon,
                        );
                    }
                }
                {
                    let rope = match (&mut self.rope_local, sliding) {
                        (Some(local), true) => local,
                        _ => &mut self.rope,
                    };
                    rope.prepare(position);
                    for head in 0..config.heads {
                        let start = head * head_dim;
                        rope.apply(&mut query[start..start + head_dim]);
                    }
                    for head in 0..config.heads_kv {
                        let start = head * head_dim;
                        rope.apply(&mut key[start..start + head_dim]);
                    }
                }
                self.attention.store(
                    layer_index,
                    position,
                    &scratch.key[index * kv_dim..(index + 1) * kv_dim],
                    &scratch.value[index * kv_dim..(index + 1) * kv_dim],
                );
            }

            let window = if sliding { config.sliding_window } else { 0 };
            for index in 0..count {
                let position = base + index;
                self.attention.attend(
                    layer_index,
                    position,
                    &scratch.query[index * q_dim..(index + 1) * q_dim],
                    &mut scratch.attn[index * q_dim..(index + 1) * q_dim],
                    config.attention_scale,
                    config.attn_logit_softcapping,
                    window,
                );
            }

            prepare_batch(&mut scratch.prepared, &scratch.attn, count, q_dim)?;
            matmul_prepared(
                weights,
                &layer.attn_output,
                &scratch.attn[..q_dim * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..hidden * count],
            )?;
            if !layer.post_attention_norm.is_empty() {
                columns(
                    &scratch.proj[..hidden * count],
                    hidden,
                    count,
                    &[],
                    &mut scratch.norm[..hidden * count],
                );
                for index in 0..count {
                    let start = index * hidden;
                    rms_norm_in_place(
                        &mut scratch.norm[start..start + hidden],
                        &layer.post_attention_norm,
                        config.rms_epsilon,
                    );
                }
                add_token_major(
                    &scratch.norm[..hidden * count],
                    &mut scratch.x[..hidden * count],
                );
            } else {
                accumulate(
                    &scratch.proj[..hidden * count],
                    hidden,
                    count,
                    &mut scratch.x[..hidden * count],
                );
            }

            norm_rows(
                &scratch.x,
                &layer.ffn_norm,
                config.rms_epsilon,
                count,
                hidden,
                &mut scratch.norm,
            );
            prepare_batch(&mut scratch.prepared, &scratch.norm, count, hidden)?;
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
                config.activation,
                &mut scratch.mixed[..feed_forward * count],
            );
            prepare_batch(
                &mut scratch.prepared,
                &scratch.mixed,
                count,
                feed_forward,
            )?;
            matmul_prepared(
                weights,
                &layer.ffn_down,
                &scratch.mixed[..feed_forward * count],
                &scratch.prepared[..count],
                count,
                &mut scratch.proj[..hidden * count],
            )?;
            if !layer.post_ffn_norm.is_empty() {
                columns(
                    &scratch.proj[..hidden * count],
                    hidden,
                    count,
                    &[],
                    &mut scratch.norm[..hidden * count],
                );
                for index in 0..count {
                    let start = index * hidden;
                    rms_norm_in_place(
                        &mut scratch.norm[start..start + hidden],
                        &layer.post_ffn_norm,
                        config.rms_epsilon,
                    );
                }
                add_token_major(
                    &scratch.norm[..hidden * count],
                    &mut scratch.x[..hidden * count],
                );
            } else {
                accumulate(
                    &scratch.proj[..hidden * count],
                    hidden,
                    count,
                    &mut scratch.x[..hidden * count],
                );
            }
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

fn prepare_batch(
    prepared: &mut [PreparedInput],
    input: &[f32],
    count: usize,
    width: usize,
) -> Result<(), ModelError> {
    if !crate::quant::prepared_active() {
        return Ok(());
    }
    for (index, entry) in prepared.iter_mut().take(count).enumerate() {
        let start = index * width;
        entry
            .prepare(&input[start..start + width])
            .map_err(|_| ModelError::Memory)?;
    }
    Ok(())
}

fn matmul_prepared(
    weights: &Weights,
    matrix: &Matrix,
    input: &[f32],
    prepared: &[PreparedInput],
    count: usize,
    out: &mut [f32],
) -> Result<(), ModelError> {
    let tensor = weights.get(&matrix.name)?;
    if tensor.row_len() * count != input.len() || matrix.rows * count != out.len() {
        return Err(ModelError::Shape(matrix.name.clone()));
    }
    tensor.dot_rows_batch_prepared_range(
        input,
        prepared,
        count,
        matrix.start_row,
        out,
    )?;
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

fn add_token_major(source: &[f32], out: &mut [f32]) {
    for (value, update) in out.iter_mut().zip(source) {
        *value += update;
    }
}

fn combine(
    gate: &[f32],
    up: &[f32],
    rows: usize,
    count: usize,
    activation: super::Activation,
    out: &mut [f32],
) {
    for row in 0..rows {
        for index in 0..count {
            out[index * rows + row] =
                activate(activation, gate[row * count + index]) * up[row * count + index];
        }
    }
}
