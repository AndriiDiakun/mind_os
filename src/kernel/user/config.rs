#[allow(dead_code)]
pub const PROGRAM_PATH: &str = match option_env!("MINDOS_USER_PROGRAM") {
    Some(path) => path,
    None => "SMOKE.ELF",
};

#[allow(dead_code)]
pub const APPS_DIR: &str = "APPS";

#[allow(dead_code)]
pub const PROGRAM_SIZE_LIMIT: u64 = 2 * 1024 * 1024;
pub const PROGRAM_PAGE_LIMIT: usize = 8192;
pub const OPEN_BUFFER_BUDGET: usize = 512 * 1024;

pub const HEAP_MAX_BYTES: u64 = 32 * 1024 * 1024 * 1024;
pub const MMAP_MAX_BYTES: u64 = 256 * 1024 * 1024 * 1024;
pub const MMAP_LARGE_MIN: u64 = 2 * 1024 * 1024;
pub const MMAP_REGION_LIMIT: usize = 64;
pub const PROCESS_LIMIT: usize = 16;
pub const SCHED_QUANTUM_TICKS: u64 = 2;
pub const FD_LIMIT: usize = 16;
pub const PATH_LIMIT: usize = 1024;
pub const FILE_SIZE_LIMIT: u64 = 1 * 1024 * 1024;
pub const IO_CHUNK: usize = 16 * 1024;
pub const DIR_ENTRY_LIMIT: usize = 4096;
pub const DIRENT_MAX: usize = 1024;
