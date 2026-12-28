use alloc::format;
use alloc::string::String;

use crate::quant::PreparedInput;
use crate::tensor::Weights;

use super::layer::{activate, add_bias, Matrix};
use super::rope::{rms_norm, rms_norm_in_place};
use super::{Model, ModelError};

impl<'a> Model<'a> {
    pub fn forward(&mut self, token: u32) -> Result<(), ModelError> {
        let config = self.config;
        if self.position >= self.capacity {
            return Err(ModelError::Capacity(self.capacity));
        }
        let position = self.position;
        let token = token as usize;
        if token >= config.vocab {
            return Err(ModelError::Shape(format!("token {token}")));
        }

        let weights = &self.weights;
        weights
            .get(&self.embedding)?
            .dequantize_row(token, &mut self.x)?;
        if config.embedding_scale != 1.0 {
            for value in self.x.iter_mut() {
                *value *= config.embedding_scale;
            }
        }
        let abort = self.abort;

        for (index, layer) in self.layers.iter().enumerate() {
            if abort.is_some_and(|hook| hook()) {
                return Err(ModelError::Cancelled);
            }
            rms_norm(
                &self.x,
                &layer.attn_norm,
                config.rms_epsilon,
                &mut self.norm,
            );
            if crate::quant::prepared_active() {
                self.prepared
                    .prepare(&self.norm)
                    .map_err(|_| ModelError::Memory)?;
            }
            project_prepared(
                weights,
                &layer.attn_q,
                &self.norm,
                &self.prepared,
                &mut self.query,
            )?;
            add_bias(&mut self.query, &layer.attn_q_bias);
            project_prepared(
                weights,
                &layer.attn_k,
                &self.norm,
                &self.prepared,
                &mut self.key,
            )?;
            add_bias(&mut self.key, &layer.attn_k_bias);
            project_prepared(
                weights,
                &layer.attn_v,
                &self.norm,
                &self.prepared,
                &mut self.value,
            )?;
            add_bias(&mut self.value, &layer.attn_v_bias);

            if !layer.attn_q_norm.is_empty() {
                for head in 0..config.heads {
                    let start = head * config.head_dim;
                    rms_norm_in_place(
                        &mut self.query[start..start + config.head_dim],
                        &layer.attn_q_norm,
                        config.rms_epsilon,
                    );
                }
            }
            if !layer.attn_k_norm.is_empty() {
                for head in 0..config.heads_kv {
                    let start = head * config.head_dim;
                    rms_norm_in_place(
                        &mut self.key[start..start + config.head_dim],
                        &layer.attn_k_norm,
                        config.rms_epsilon,
                    );
                }
            }

            let sliding = config.layer_is_sliding(index);
            {
                let rope = match (&mut self.rope_local, sliding) {
                    (Some(local), true) => local,
                    _ => &mut self.rope,
                };
                rope.prepare(position);
                for head in 0..config.heads {
                    let start = head * config.head_dim;
                    rope.apply(&mut self.query[start..start + config.head_dim]);
                }
                for head in 0..config.heads_kv {
                    let start = head * config.head_dim;
                    rope.apply(&mut self.key[start..start + config.head_dim]);
                }
            }

            let window = if sliding { config.sliding_window } else { 0 };
            self.attention
                .store(index, position, &self.key, &self.value);
            self.attention.attend(
                index,
                position,
                &self.query,
                &mut self.attn_out,
                config.attention_scale,
                config.attn_logit_softcapping,
                window,
            );
            if crate::quant::prepared_active() {
                self.prepared
                    .prepare(&self.attn_out)
                    .map_err(|_| ModelError::Memory)?;
            }
            project_prepared(
                weights,
                &layer.attn_output,
                &self.attn_out,
                &self.prepared,
                &mut self.norm,
            )?;
            if !layer.post_attention_norm.is_empty() {
                rms_norm_in_place(
                    &mut self.norm,
                    &layer.post_attention_norm,
                    config.rms_epsilon,
                );
            }
            for (value, update) in self.x.iter_mut().zip(&self.norm) {
                *value += update;
            }

            rms_norm(&self.x, &layer.ffn_norm, config.rms_epsilon, &mut self.norm);
            if crate::quant::prepared_active() {
                self.prepared
                    .prepare(&self.norm)
                    .map_err(|_| ModelError::Memory)?;
            }
            project_prepared(
                weights,
                &layer.ffn_gate,
                &self.norm,
                &self.prepared,
                &mut self.gate,
            )?;
            project_prepared(
                weights,
                &layer.ffn_up,
                &self.norm,
                &self.prepared,
                &mut self.up,
            )?;
            for (gate, up) in self.gate.iter_mut().zip(&self.up) {
                *gate = activate(config.activation, *gate) * up;
            }
            if crate::quant::prepared_active() {
                self.prepared
                    .prepare(&self.gate)
                    .map_err(|_| ModelError::Memory)?;
            }
            project_prepared(
                weights,
                &layer.ffn_down,
                &self.gate,
                &self.prepared,
                &mut self.norm,
            )?;
            if !layer.post_ffn_norm.is_empty() {
                rms_norm_in_place(&mut self.norm, &layer.post_ffn_norm, config.rms_epsilon);
            }
            for (value, update) in self.x.iter_mut().zip(&self.norm) {
                *value += update;
            }
        }

        rms_norm(
            &self.x,
            &self.output_norm,
            config.rms_epsilon,
            &mut self.norm,
        );
        if crate::quant::prepared_active() {
            self.prepared
                .prepare(&self.norm)
                .map_err(|_| ModelError::Memory)?;
        }

        self.position += 1;
        Ok(())
    }

    pub fn logits(&self, out: &mut [f32]) -> Result<(), ModelError> {
        if out.len() != self.config.vocab {
            return Err(ModelError::Shape(String::from("logits")));
        }
        let output = self.weights.get(&self.output)?;
        output.dot_rows_prepared(&self.norm, &self.prepared, out)?;
        if let Some(cap) = self.config.final_logit_softcapping {
            for value in out.iter_mut() {
                *value = libm::tanhf(*value / cap) * cap;
            }
        }
        Ok(())
    }
}

fn project_prepared(
    weights: &Weights<'_>,
    matrix: &Matrix,
    input: &[f32],
    prepared: &PreparedInput,
    out: &mut [f32],
) -> Result<(), ModelError> {
    let tensor = weights.get(&matrix.name)?;
    if tensor.row_len() != input.len() || matrix.rows != out.len() {
        return Err(ModelError::Shape(matrix.name.clone()));
    }
    tensor.dot_rows_prepared_range(input, prepared, matrix.start_row, out)?;
    Ok(())
}
