pub mod abi;
pub mod audit;
pub mod cap;
pub mod config;
pub mod context;
pub mod edit;
pub mod elf;
pub mod entry;
pub mod fault;
pub mod file;
mod file_buffer;
pub mod fsops;
pub mod image;
pub mod layout;
pub mod loader;
pub mod mem;
pub mod memory;
pub mod pager;
pub mod pid;
pub mod process;
pub mod sched;
pub mod session;
pub mod space;
pub mod syscall;
pub mod table;

use alloc::format;
use alloc::vec::Vec;
use x86_64::registers::rflags::{self, RFlags};

use crate::kernel::fs::VfsManager;
use crate::kernel::interrupts::gdt;
use crate::kernel::services::{console, input};
use crate::kernel::utils::bootlog;

pub use process::{Event, Process};
pub use session::{Session, StartError};

pub struct SmokeResult {
    pub ok: bool,
    pub exit: u64,
    pub wrote: u64,
    pub read: u64,
    pub faults: u64,
    pub lines: usize,
    pub entry: u64,
    pub base: u64,
    pub pages: usize,
    pub bytes: u64,
    pub relocations: usize,
    pub interrupts_restored: bool,
    pub fault: Option<fault::Fault>,
    pub fault_recovered: bool,
    pub error: Option<&'static str>,
}

#[allow(dead_code)]
pub struct ProgramResult {
    pub ok: bool,
    pub exit: u64,
    pub wrote: u64,
    pub read: u64,
    pub output: Vec<console::Line>,
    pub interrupts_restored: bool,
    pub fault: Option<fault::Fault>,
    pub error: Option<&'static str>,
}

fn interrupts_enabled() -> bool {
    rflags::read().contains(RFlags::INTERRUPT_FLAG)
}

struct Execution {
    exit: u64,
    wrote: u64,
    read: u64,
    output: Vec<console::Line>,
    fault: Option<fault::Fault>,
    interrupts_before: bool,
    interrupts_after: bool,
}

impl Execution {
    fn interrupts_restored(&self) -> bool {
        self.interrupts_before == self.interrupts_after
    }
}

fn execute(mut process: Process, vfs: Option<&VfsManager>) -> Execution {
    let mut files = file::FileTable::new();
    let _guard = file::bind(&mut files, vfs);
    syscall::set_caps(process.caps());
    let interrupts_before = interrupts_enabled();
    let mut output = Vec::new();
    let mut steps = 0usize;
    loop {
        let step = process.step();
        output.extend(step.lines);
        match step.event {
            Event::Yielded => {
                steps += 1;
                if steps >= process::STEP_LIMIT {
                    break;
                }
            }
            Event::Exec(_) | Event::Edit(_) | Event::Pager(_) | Event::Spawn { .. } | Event::Wait(_) | Event::Exited(_) | Event::Faulted(_) => break,
        }
    }
    output.extend(console::flush_lines());
    file::flush();
    Execution {
        exit: syscall::exit_code(),
        wrote: syscall::wrote_bytes(),
        read: syscall::read_bytes(),
        output,
        fault: fault::last(),
        interrupts_before,
        interrupts_after: interrupts_enabled(),
    }
}

fn run_fault_probe(selectors: gdt::Selectors) -> Option<Execution> {
    syscall::reset();
    console::reset();
    input::reset();
    fault::reset();
    let process = Process::build(selectors, space::FAULT_PROGRAM).ok()?;
    Some(execute(process, None))
}

pub fn run_smoke_test() -> SmokeResult {
    syscall::reset();
    console::reset();
    input::reset();
    fault::reset();
    input::push_bytes(b"smoke\n");

    let mut result = SmokeResult {
        ok: false,
        exit: 0,
        wrote: 0,
        read: 0,
        faults: 0,
        lines: 0,
        entry: 0,
        base: 0,
        pages: 0,
        bytes: 0,
        relocations: 0,
        interrupts_restored: false,
        fault: None,
        fault_recovered: false,
        error: None,
    };

    let Some(selectors) = gdt::selectors() else {
        result.error = Some("GDT selectors are not ready");
        return result;
    };
    if !syscall::ready() {
        result.error = Some("syscall entry is not configured");
        return result;
    }
    let process = match Process::build(selectors, space::EMBEDDED_PROGRAM) {
        Ok(process) => process,
        Err(error) => {
            result.error = Some(error.as_str());
            return result;
        }
    };

    result.entry = process.entry();
    result.base = process.base();
    result.pages = process.pages();
    result.bytes = process.bytes();
    result.relocations = process.relocations();

    let execution = execute(process, None);
    result.exit = execution.exit;
    result.wrote = execution.wrote;
    result.read = execution.read;
    result.faults = syscall::faults();
    result.lines = execution.output.len();
    result.interrupts_restored = execution.interrupts_restored();
    result.fault = execution.fault;
    if !result.interrupts_restored {
        bootlog::log(&format!(
            "USER: IF before {}, after {}\n",
            execution.interrupts_before, execution.interrupts_after
        ));
    }

    if result.fault.is_none() {
        let probe = run_fault_probe(selectors);
        result.fault_recovered = probe.as_ref().is_some_and(|probe| {
            probe.interrupts_restored()
                && probe
                    .fault
                    .is_some_and(|fault| fault.kind == fault::KIND_INVALID_OPCODE)
        });
        result.fault = probe.and_then(|probe| probe.fault);
    }

    result.ok = result.exit == syscall::EXIT_OK
        && result.wrote > 0
        && result.read >= 6
        && result.faults >= 6
        && result.interrupts_restored
        && result.fault_recovered;
    result
}

#[allow(dead_code)]
pub fn run_program(vfs: &VfsManager, path: &str) -> ProgramResult {
    match image::load(vfs, &crate::kernel::fs::FsContext::default(), path) {
        Ok(bytes) => run_bound(&bytes, Some(vfs)),
        Err(error) => failed_program(error.as_str()),
    }
}

#[allow(dead_code)]
fn failed_program(error: &'static str) -> ProgramResult {
    ProgramResult {
        ok: false,
        exit: 0,
        wrote: 0,
        read: 0,
        output: Vec::new(),
        interrupts_restored: false,
        fault: None,
        error: Some(error),
    }
}

#[allow(dead_code)]
pub fn run_image_with_vfs(vfs: &VfsManager, bytes: &[u8]) -> ProgramResult {
    run_bound(bytes, Some(vfs))
}

#[allow(dead_code)]
fn run_bound(bytes: &[u8], vfs: Option<&VfsManager>) -> ProgramResult {
    syscall::reset();
    console::reset();
    input::reset();
    fault::reset();

    let Some(selectors) = gdt::selectors() else {
        return failed_program("GDT selectors are not ready");
    };
    if !syscall::ready() {
        return failed_program("syscall entry is not configured");
    }
    let process = match Process::build(selectors, bytes) {
        Ok(process) => process,
        Err(error) => return failed_program(error.as_str()),
    };

    let mut result = ProgramResult {
        ok: false,
        exit: 0,
        wrote: 0,
        read: 0,
        output: Vec::new(),
        interrupts_restored: false,
        fault: None,
        error: None,
    };

    let execution = execute(process, vfs);
    result.exit = execution.exit;
    result.wrote = execution.wrote;
    result.read = execution.read;
    result.interrupts_restored = execution.interrupts_restored();
    result.fault = execution.fault;
    result.output = execution.output;

    result.ok = result.exit == syscall::EXIT_OK
        && result.fault.is_none()
        && result.interrupts_restored;
    result
}

pub fn start_session(bytes: &[u8]) -> Result<Session, StartError> {
    let selectors = gdt::selectors().ok_or(StartError::Gdt)?;
    if !syscall::ready() {
        return Err(StartError::Syscall);
    }
    Session::start(selectors, bytes).map_err(StartError::Load)
}

#[allow(dead_code)]
pub fn embedded_session() -> &'static [u8] {
    space::SESSION_PROGRAM
}

#[allow(dead_code)]
pub fn embedded_hello() -> &'static [u8] {
    space::HELLO_PROGRAM
}

pub fn embedded_init() -> &'static [u8] {
    space::INIT_PROGRAM
}

#[allow(dead_code)]
pub fn embedded_shell() -> &'static [u8] {
    space::SHELL_PROGRAM
}
