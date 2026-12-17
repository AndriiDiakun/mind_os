use mindos_common::lm::{scan_source, Scan};

use super::error::LmError;
use super::source::VfsSource;
use crate::kernel::fs::VfsManager;
use crate::kernel::utils::timer;

pub fn scan_with_progress(
    vfs: &VfsManager,
    target: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Scan, LmError> {
    let source = VfsSource::open(vfs, target).map_err(LmError::Fs)?;
    scan_source(&source, timer::uptime_ms, Some(progress)).map_err(|_| LmError::Source)
}
