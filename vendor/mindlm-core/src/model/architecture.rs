use alloc::format;
use alloc::string::String;

use super::rope::RopeLayout;
use super::scaling::RopeScaling;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Architecture {
    Qwen2,
    Qwen3,
    Llama,
    Gemma3,
    Phi3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Activation {
    Silu,
    GeluTanh,
}

impl Architecture {
    pub const ALL: [Self; 5] = [
        Self::Qwen2,
        Self::Qwen3,
        Self::Llama,
        Self::Gemma3,
        Self::Phi3,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|architecture| architecture.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Qwen2 => "qwen2",
            Self::Qwen3 => "qwen3",
            Self::Llama => "llama",
            Self::Gemma3 => "gemma3",
            Self::Phi3 => "phi3",
        }
    }

    pub fn key(self, suffix: &str) -> String {
        format!("{}.{suffix}", self.name())
    }

    pub fn rope_layout(self) -> RopeLayout {
        match self {
            Self::Qwen2 | Self::Qwen3 => RopeLayout::Half,
            Self::Llama => RopeLayout::Pairs,
            Self::Gemma3 | Self::Phi3 => RopeLayout::Half,
        }
    }

    pub fn activation(self) -> Activation {
        match self {
            Self::Qwen2 | Self::Qwen3 | Self::Llama | Self::Phi3 => Activation::Silu,
            Self::Gemma3 => Activation::GeluTanh,
        }
    }

    pub fn embedding_scale(self, hidden: usize) -> f32 {
        match self {
            Self::Qwen2 | Self::Qwen3 | Self::Llama | Self::Phi3 => 1.0,
            Self::Gemma3 => libm::sqrtf(hidden as f32),
        }
    }

    pub fn qk_norm(self) -> bool {
        matches!(self, Self::Gemma3 | Self::Qwen3)
    }

    pub fn post_norms(self) -> bool {
        matches!(self, Self::Gemma3)
    }

    pub fn default_rms_epsilon(self) -> Option<f32> {
        match self {
            Self::Gemma3 | Self::Qwen3 => Some(1e-6),
            Self::Qwen2 | Self::Llama | Self::Phi3 => None,
        }
    }

    pub fn default_rope_theta(self) -> Option<f32> {
        match self {
            Self::Gemma3 | Self::Qwen3 => Some(1_000_000.0),
            Self::Qwen2 | Self::Llama | Self::Phi3 => None,
        }
    }

    pub fn default_rope_theta_swa(self) -> Option<f32> {
        match self {
            Self::Gemma3 => Some(10_000.0),
            Self::Qwen2 | Self::Qwen3 | Self::Llama | Self::Phi3 => None,
        }
    }

    pub fn default_rope_scaling(self) -> Option<RopeScaling> {
        match self {
            Self::Gemma3 => Some(RopeScaling::Linear { factor: 8.0 }),
            Self::Qwen2 | Self::Qwen3 | Self::Llama | Self::Phi3 => None,
        }
    }

    pub fn default_sliding_pattern(self) -> usize {
        match self {
            Self::Gemma3 => 6,
            Self::Qwen2 | Self::Qwen3 | Self::Llama | Self::Phi3 => 0,
        }
    }
}
