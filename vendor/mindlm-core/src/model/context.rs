use core::fmt;

use super::{context_per_token_bytes, context_scratch_bytes, Config};

pub const DEFAULT_CONTEXT_TOKENS: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CapacityError {
    Invalid,
    TooLarge { max: usize },
    NoMemory { needed: u64, available: u64 },
    Overflow,
}

impl fmt::Display for CapacityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => write!(f, "context must be at least 1 token"),
            Self::TooLarge { max } => write!(f, "the model supports at most {max} tokens"),
            Self::NoMemory { needed, available } => write!(
                f,
                "context needs {needed} bytes of memory, {available} bytes available"
            ),
            Self::Overflow => write!(f, "context size overflows"),
        }
    }
}

fn needed_bytes(capacity: usize, per_token: u64, overhead: u64) -> Result<u64, CapacityError> {
    u64::try_from(capacity)
        .ok()
        .and_then(|capacity| capacity.checked_mul(per_token))
        .and_then(|bytes| bytes.checked_add(overhead))
        .ok_or(CapacityError::Overflow)
}

pub fn resolve_capacity(
    config: &Config,
    requested: Option<usize>,
    available: u64,
) -> Result<usize, CapacityError> {
    if requested == Some(0) {
        return Err(CapacityError::Invalid);
    }
    let native = config.context_length;
    if let (Some(requested), Some(native)) = (requested, native) {
        if requested > native {
            return Err(CapacityError::TooLarge { max: native });
        }
    }
    let per_token = context_per_token_bytes(config).ok_or(CapacityError::Overflow)?;
    let overhead = context_scratch_bytes(config).ok_or(CapacityError::Overflow)?;
    if per_token == 0 {
        return Err(CapacityError::Overflow);
    }
    if let Some(requested) = requested {
        let needed = needed_bytes(requested, per_token, overhead)?;
        if needed > available {
            return Err(CapacityError::NoMemory { needed, available });
        }
        return Ok(requested);
    }
    let target = match native {
        Some(native) => native.min(DEFAULT_CONTEXT_TOKENS),
        None => DEFAULT_CONTEXT_TOKENS,
    };
    let fit_u64 = if available <= overhead {
        0
    } else {
        (available - overhead) / per_token
    };
    let fit = usize::try_from(fit_u64).unwrap_or(usize::MAX);
    let capacity = target.min(fit);
    if capacity == 0 {
        let needed = needed_bytes(1, per_token, overhead)?;
        return Err(CapacityError::NoMemory { needed, available });
    }
    let needed = needed_bytes(capacity, per_token, overhead)?;
    if needed > available {
        return Err(CapacityError::NoMemory { needed, available });
    }
    Ok(capacity)
}

pub fn maximum_capacity(config: &Config, available: u64) -> Result<usize, CapacityError> {
    let per_token = context_per_token_bytes(config).ok_or(CapacityError::Overflow)?;
    let overhead = context_scratch_bytes(config).ok_or(CapacityError::Overflow)?;
    if per_token == 0 {
        return Err(CapacityError::Overflow);
    }
    let fit_u64 = if available <= overhead {
        0
    } else {
        (available - overhead) / per_token
    };
    let fit = usize::try_from(fit_u64).unwrap_or(usize::MAX);
    let capacity = match config.context_length {
        Some(native) => native.min(fit),
        None => fit,
    };
    if capacity == 0 {
        let needed = needed_bytes(1, per_token, overhead)?;
        return Err(CapacityError::NoMemory { needed, available });
    }
    Ok(capacity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        context_memory_bytes, kv_cache_bytes, Activation, Architecture, Config, RopeScaling,
    };

    fn make_config(context_length: Option<usize>, layers: usize, kv_dim: usize) -> Config {
        Config {
            architecture: Architecture::Llama,
            layers,
            hidden: 4,
            context_length,
            feed_forward: 8,
            heads: 2,
            heads_kv: kv_dim / 2,
            head_dim: 2,
            q_dim: 4,
            vocab: 8,
            rms_epsilon: 1e-6,
            rope_theta: 10_000.0,
            rope_scaling: RopeScaling::None,
            rope_local_theta: 10_000.0,
            rope_local_scaling: RopeScaling::None,
            activation: Activation::Silu,
            embedding_scale: 1.0,
            attention_scale: 0.5,
            qk_norm: false,
            post_norms: false,
            sliding_window: 0,
            sliding_pattern: 0,
            attn_logit_softcapping: None,
            final_logit_softcapping: None,
        }
    }

    fn memory(config: &Config) -> (u64, u64) {
        (
            context_per_token_bytes(config).expect("per token"),
            context_scratch_bytes(config).expect("scratch"),
        )
    }

    #[test]
    fn defaults_to_a_small_fast_context_for_large_models() {
        let model = make_config(Some(32768), 1, 2);
        let (per_token, scratch) = memory(&model);
        let available = scratch + per_token * 32768;
        assert_eq!(
            resolve_capacity(&model, None, available),
            Ok(DEFAULT_CONTEXT_TOKENS)
        );
        assert_eq!(resolve_capacity(&model, Some(32768), available), Ok(32768));
        assert_eq!(maximum_capacity(&model, available), Ok(32768));
    }

    #[test]
    fn uses_smaller_native_contexts_and_shrinks_for_memory() {
        let model = make_config(Some(1024), 1, 2);
        let (per_token, scratch) = memory(&model);
        assert_eq!(
            resolve_capacity(&model, None, scratch + per_token * 2048),
            Ok(1024)
        );
        assert_eq!(
            resolve_capacity(&model, None, scratch + per_token * 10 + 1),
            Ok(10)
        );
        let available = scratch + per_token - 1;
        assert_eq!(
            resolve_capacity(&model, None, available),
            Err(CapacityError::NoMemory {
                needed: scratch + per_token,
                available,
            })
        );
        let large = make_config(Some(32768), 1, 2);
        let (large_per_token, large_scratch) = memory(&large);
        assert_eq!(
            maximum_capacity(&large, large_scratch + large_per_token * 1000),
            Ok(1000)
        );
    }

    #[test]
    fn honours_a_manual_limit_and_validates_it() {
        let model = make_config(Some(64), 1, 2);
        let (per_token, scratch) = memory(&model);
        let available = scratch + per_token * 64;
        assert_eq!(resolve_capacity(&model, Some(8), available), Ok(8));
        assert_eq!(
            resolve_capacity(&model, Some(65), available),
            Err(CapacityError::TooLarge { max: 64 })
        );
        assert_eq!(
            resolve_capacity(&model, Some(0), available),
            Err(CapacityError::Invalid)
        );
        let available = scratch + per_token * 10;
        assert_eq!(
            resolve_capacity(&model, Some(16), available),
            Err(CapacityError::NoMemory {
                needed: scratch + per_token * 16,
                available,
            })
        );
    }

    #[test]
    fn without_metadata_uses_the_default_or_available_memory() {
        let model = make_config(None, 1, 2);
        let (per_token, scratch) = memory(&model);
        assert_eq!(
            resolve_capacity(&model, None, scratch + per_token * 4096),
            Ok(DEFAULT_CONTEXT_TOKENS)
        );
        assert_eq!(
            resolve_capacity(&model, None, scratch + per_token * 7),
            Ok(7)
        );
        assert_eq!(
            resolve_capacity(&model, Some(9), scratch + per_token * 10),
            Ok(9)
        );
    }

    #[test]
    fn context_memory_includes_scores_and_checks_overflow() {
        let model = make_config(Some(8), 1, 2);
        let (per_token, scratch) = memory(&model);
        let kv = kv_cache_bytes(&model, 1).expect("kv");
        assert_eq!(per_token, kv + u64::try_from(model.heads).expect("heads") * 4);
        assert_eq!(
            context_memory_bytes(&model, 8),
            Some(scratch + per_token * 8)
        );
        let mut huge = model;
        huge.heads = usize::MAX;
        assert_eq!(context_memory_bytes(&huge, 2), None);
    }

    #[test]
    fn accounts_for_batch_scratch_and_logits() {
        let mut model = make_config(Some(4_000_000_000), 1, 2);
        model.hidden = 1;
        model.feed_forward = 35840;
        model.heads = 1;
        model.heads_kv = 1;
        model.head_dim = 2;
        model.q_dim = 2;
        model.vocab = 1;
        assert!(context_memory_bytes(&model, 1).expect("memory") > 33 << 20);
        let available = 32 << 20;
        assert!(resolve_capacity(&model, None, available).is_err());
        assert!(resolve_capacity(&model, Some(1_000_000), available).is_err());
    }

    #[test]
    fn rejects_disproportionate_attention_heads() {
        let mut model = make_config(Some(1_000_000), 1, 2);
        model.hidden = 1;
        model.feed_forward = 1;
        model.heads = 1_000_000;
        model.heads_kv = 1;
        model.head_dim = 2;
        model.q_dim = 2_000_000;
        let available = 64 << 20;
        assert!(matches!(
            resolve_capacity(&model, Some(1_000_000), available),
            Err(CapacityError::NoMemory { .. }) | Err(CapacityError::Overflow)
        ));
        match resolve_capacity(&model, None, available) {
            Ok(capacity) => assert!(capacity < DEFAULT_CONTEXT_TOKENS),
            Err(CapacityError::NoMemory { .. }) | Err(CapacityError::Overflow) => {}
            Err(other) => panic!("unexpected error: {other:?}"),
        }
        match maximum_capacity(&model, available) {
            Ok(capacity) => assert!(capacity < DEFAULT_CONTEXT_TOKENS),
            Err(CapacityError::NoMemory { .. }) | Err(CapacityError::Overflow) => {}
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }
}
