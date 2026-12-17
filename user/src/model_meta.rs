use alloc::format;
use alloc::string::String;
use core::fmt;

use mindlm_core::gguf::Gguf;
use mindlm_core::model::Config;
use mindlm_core::source::TensorSource;
use mindlm_core::tokenizer::Tokenizer;
use mindos_common::progress;

use crate::shell::file_source::{FileSource, ProgressSource};

pub struct ModelMetadata {
    pub architecture: Option<String>,
    pub context: Option<u64>,
    pub config: Config,
    pub tokenizer: Tokenizer,
}

pub enum MetadataError {
    File(i64),
    Gguf(String),
    Unsupported(String),
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(code) => write!(f, "file error ({code})"),
            Self::Gguf(message) | Self::Unsupported(message) => write!(f, "{message}"),
        }
    }
}

fn metadata_fields<S: TensorSource>(gguf: &Gguf<S>) -> (Option<String>, Option<u64>) {
    let architecture = gguf.find_str("general.architecture").map(String::from);
    let context = gguf.find_u64(&format!(
        "{}.context_length",
        architecture.as_deref().unwrap_or("?")
    ));
    (architecture, context)
}

pub fn check_model(path: &str) -> Result<Config, MetadataError> {
    let source = FileSource::open(path).map_err(MetadataError::File)?;
    let gguf = Gguf::open(source).map_err(|error| MetadataError::Gguf(format!("{error}")))?;
    let config = Config::from_gguf(&gguf)
        .map_err(|error| MetadataError::Unsupported(format!("{error}")))?;
    Tokenizer::check_gguf(&gguf)
        .map_err(|error| MetadataError::Unsupported(format!("{error}")))?;
    Ok(config)
}

pub fn read_model_metadata(path: &str) -> Result<ModelMetadata, MetadataError> {
    let source = FileSource::open(path).map_err(MetadataError::File)?;
    let result = (|| {
        let gguf = Gguf::open(ProgressSource::new(source, progress::LOAD))
            .map_err(|error| MetadataError::Gguf(format!("{error}")))?;
        let config = Config::from_gguf(&gguf)
            .map_err(|error| MetadataError::Unsupported(format!("{error}")))?;
        let tokenizer = Tokenizer::from_gguf(&gguf)
            .map_err(|error| MetadataError::Unsupported(format!("{error}")))?;
        let (architecture, context) = metadata_fields(&gguf);
        Ok(ModelMetadata {
            architecture,
            context,
            config,
            tokenizer,
        })
    })();
    let _ = crate::progress(0, 0, progress::LOAD);
    result
}
