use mindlm_core::gguf::GgufError;

use crate::kernel::fs::FsError;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LmError {
    Fs(FsError),
    Gguf(GgufError),
    Source,
}
