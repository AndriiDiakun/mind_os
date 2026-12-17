use mindos_common::lm::{summarize, Summary};

use super::error::LmError;
use super::source::VfsSource;
use crate::kernel::fs::VfsManager;

pub fn describe(vfs: &VfsManager, target: &str) -> Result<Summary, LmError> {
    let source = VfsSource::open(vfs, target).map_err(LmError::Fs)?;
    summarize(source).map_err(LmError::Gguf)
}
