use alloc::string::String;
use alloc::vec::Vec;

use super::file;
use crate::kernel::fs::{FsContext, VfsManager};
use crate::kernel::terminal::editor::EDITOR_MAX_BYTES;
use crate::kernel::utils::sync::SpinMutex;

pub struct Job {
    pub pid: u32,
    pub generation: u64,
    pub path: String,
    pub context: FsContext,
    pub content: Vec<u8>,
}

static PENDING: SpinMutex<Vec<Job>> = SpinMutex::new(Vec::new());

pub fn prepare(
    vfs: &VfsManager,
    pid: u32,
    generation: u64,
    context: &FsContext,
    path: String,
) -> Result<Job, u64> {
    let content = vfs
        .read_file_in(context, &path, EDITOR_MAX_BYTES as u64)
        .map(|(_, data)| data)
        .map_err(file::fs_errno)?;
    Ok(Job {
        pid,
        generation,
        path,
        context: context.clone(),
        content,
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
