use alloc::string::String;
use core::fmt;

use crate::gguf::GgufError;
use crate::tensor::TensorError;

use super::config::ConfigError;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ModelError {
    Config(ConfigError),
    Tensor(TensorError),
    Gguf(GgufError),
    Capacity(usize),
    Shape(String),
    Memory,
    Cancelled,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => write!(f, "{error}"),
            Self::Tensor(error) => write!(f, "{error}"),
            Self::Gguf(error) => write!(f, "{error}"),
            Self::Capacity(capacity) => {
                write!(f, "the context window of {capacity} tokens is full")
            }
            Self::Shape(name) => write!(f, "invalid shape of {name}"),
            Self::Memory => write!(f, "not enough memory for the model"),
            Self::Cancelled => write!(f, "the inference was cancelled"),
        }
    }
}

impl From<GgufError> for ModelError {
    fn from(error: GgufError) -> Self {
        Self::Gguf(error)
    }
}

impl From<ConfigError> for ModelError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

impl From<TensorError> for ModelError {
    fn from(error: TensorError) -> Self {
        Self::Tensor(error)
    }
}
