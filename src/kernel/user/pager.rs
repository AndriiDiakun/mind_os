use alloc::string::String;
use alloc::vec::Vec;

use super::file;
use crate::kernel::fs::{FsContext, OpenFile, VfsManager};
use crate::kernel::utils::sync::SpinMutex;

pub struct Job {
    pub pid: u32,
    pub generation: u64,
    pub path: String,
    pub handle: OpenFile,
}

static PENDING: SpinMutex<Vec<Job>> = SpinMutex::new(Vec::new());

pub fn prepare(
    vfs: &VfsManager,
    pid: u32,
    generation: u64,
    context: &FsContext,
    path: String,
) -> Result<Job, u64> {
    let (_, handle) = vfs
        .open_handle_in(context, &path)
        .map_err(file::fs_errno)?;
    Ok(Job {
        pid,
        generation,
        path,
        handle,
    })
}

pub fn queue(job: Job) {
    PENDING.lock().push(job);
}

pub fn take() -> Option<Job> {
    PENDING.lock().pop()
}

pub fn clear() {
    PENDING.lock().clear();
}
