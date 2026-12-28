use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use super::abi::{errno, ECHILD, EFBIG, EINVAL, ENOMEM, EXIT_FAULT_BASE};
use super::cap::CapSet;
use super::edit::{self, Job};
use super::fault::{self, Fault};
use super::file::{self, FileTable};
use super::image;
use super::loader;
use super::pager;
use super::process::{Event, Process};
use super::space;
use super::syscall;
use super::table::{Claim, Next, Table, Wait, ROOT_PID};
use crate::kernel::cpu::{self, MAX_CPUS};
use crate::kernel::fs::{self, FsContext, VfsManager};
use crate::kernel::interrupts::{apic, gdt, preempt};
use crate::kernel::services::{console, input};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::i18n::{tr, Msg};
use crate::kernel::utils::sync::SpinMutex;
use mindos_common::style::Style;

pub struct Step {
    pub lines: Vec<console::Line>,
    pub finished: bool,
    pub exec: bool,
    pub exit: Option<u64>,
    pub fault: Option<Fault>,
}

struct RootState {
    exit: Option<u64>,
    fault: Option<Fault>,
    generation: u64,
}

enum WaitOutcome {
    Value(u64),
    Block(Option<u32>),
}

static TABLE: SpinMutex<Option<Table>> = SpinMutex::new(None);
static SELECTORS: SpinMutex<Option<gdt::Selectors>> = SpinMutex::new(None);
static ROOT: SpinMutex<RootState> = SpinMutex::new(RootState {
    exit: None,
    fault: None,
    generation: 0,
});
static OUTPUT: SpinMutex<Vec<console::Line>> = SpinMutex::new(Vec::new());
static EXECUTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static REPORTED_CPUS: AtomicU32 = AtomicU32::new(0);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static IDLE: [AtomicBool; MAX_CPUS] = [const { AtomicBool::new(false) }; MAX_CPUS];

pub fn start(selectors: gdt::Selectors, bytes: &[u8]) -> Result<(), loader::LoadError> {
    stop();
    let context = fs::shared()
        .map(|vfs| vfs.current_context())
        .unwrap_or_default();
    let process = Process::build_in(selectors, bytes, context, CapSet::all())?;
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    *SELECTORS.lock() = Some(selectors);
    {
        let mut root = ROOT.lock();
        root.exit = None;
        root.fault = None;
        root.generation = generation;
    }
    EXECUTED.store(false, Ordering::Release);
    OUTPUT.lock().clear();
    pager::clear();
    syscall::reset();
    console::reset();
    input::reset();
    fault::reset();
    *TABLE.lock() = Some(Table::new(process, generation));
    ACTIVE.store(true, Ordering::Release);
    notify();
    Ok(())
}

pub fn stop() {
    ACTIVE.store(false, Ordering::Release);
    let _ = TABLE.lock().take();
    edit::clear();
    pager::clear();
    OUTPUT.lock().clear();
}

pub fn finished() -> bool {
    let root = ROOT.lock();
    root.exit.is_some() || root.fault.is_some()
}

pub fn step() -> Step {
    let terminal = run();
    let mut lines = take_output();
    if finished() {
        lines.extend(console::flush_lines_all());
    } else if terminal {
        lines.extend(console::flush_lines());
    }
    let exec = EXECUTED.swap(false, Ordering::AcqRel);
    let (exit, fault) = {
        let root = ROOT.lock();
        (root.exit, root.fault)
    };
    Step {
        lines,
        finished: exit.is_some() || fault.is_some(),
        exec,
        exit,
        fault,
    }
}

pub fn run_ap() -> ! {
    let index = cpu::current();
    loop {
        if ACTIVE.load(Ordering::Acquire) {
            if run() {
                publish(console::flush_lines());
            }
            if ACTIVE.load(Ordering::Acquire) && has_work(false) {
                continue;
            }
        }
        idle(index);
    }
}

fn idle(index: usize) {
    x86_64::instructions::interrupts::disable();
    IDLE[index].store(true, Ordering::SeqCst);
    if ACTIVE.load(Ordering::Acquire) && has_work(false) {
        IDLE[index].store(false, Ordering::SeqCst);
        x86_64::instructions::interrupts::enable();
        return;
    }
    x86_64::instructions::interrupts::enable_and_hlt();
    IDLE[index].store(false, Ordering::SeqCst);
}

fn has_work(allow_root: bool) -> bool {
    TABLE
        .lock()
        .as_ref()
        .is_some_and(|table| table.has_ready(allow_root))
}

fn notify() {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    if !has_work(false) {
        return;
    }
    for index in 1..MAX_CPUS {
        if !IDLE[index].load(Ordering::SeqCst) {
            continue;
        }
        if let Some(id) = apic::cpu_id(index) {
            apic::send_reschedule(id);
        }
    }
}

fn run() -> bool {
    if !ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    let Some(vfs) = fs::shared() else {
        return false;
    };
    let cpu = cpu::current();
    let allow_user = cpu != 0 || crate::kernel::interrupts::smp::ap_count() == 0;
    let Some(claim) = claim(cpu == 0, allow_user) else {
        return false;
    };
    preempt::reset_quantum();
    let Claim {
        pid,
        mut process,
        mut files,
        generation,
    } = claim;
    syscall::set_current_pid(pid);
    syscall::set_caps(process.caps());
    syscall::set_args(process.args());
    fault::reset();
    if cpu != 0 {
        let bit = 1u32 << cpu;
        if REPORTED_CPUS.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            bootlog::log(&format!("USER: pid {} ring 3 on cpu {}\n", pid, cpu));
        }
    }

    let (event, lines) = {
        let _guard = file::bind(&mut files, Some(vfs));
        let step = process.step();
        if terminal_event(&step.event) {
            file::flush();
        }
        (step.event, step.lines)
    };
    process.set_caps(syscall::caps());
    publish(lines);
    let terminal = terminal_event(&event);

    match event {
        Event::Yielded => put(pid, process, files, Next::Ready(None), generation),
        Event::Spawn { path, args } => {
            let context = process.fs().clone();
            let caps = process.caps();
            let value = spawn(pid, &path, &args, &context, caps, vfs, generation);
            put(pid, process, files, Next::Ready(Some(value)), generation);
        }
        Event::Wait(target) => match wait(pid, target, generation) {
            WaitOutcome::Value(value) => {
                put(pid, process, files, Next::Ready(Some(value)), generation)
            }
            WaitOutcome::Block(target) => {
                put(pid, process, files, Next::Waiting(target), generation)
            }
        },
        Event::Exec(path) => exec(pid, process, files, &path, vfs, generation),
        Event::Edit(path) => {
            let context = process.fs().clone();
            match edit::prepare(vfs, pid, generation, &context, path) {
                Ok(job) => {
                    edit::queue(job);
                    put(pid, process, files, Next::Editing, generation);
                }
                Err(code) => {
                    put(pid, process, files, Next::Ready(Some(errno(code))), generation)
                }
            }
        }
        Event::Pager(path) => {
            let context = process.fs().clone();
            match pager::prepare(vfs, pid, generation, &context, path) {
                Ok(job) => {
                    pager::queue(job);
                    put(pid, process, files, Next::Paging, generation);
                }
                Err(code) => {
                    put(pid, process, files, Next::Ready(Some(errno(code))), generation)
                }
            }
        }
        Event::Exited(code) => {
            console::clear_session_text();
            drop(process);
            drop(files);
            exit(pid, code, generation);
        }
        Event::Faulted(info) => {
            console::clear_session_text();
            drop(process);
            drop(files);
            fault_exit(pid, info, generation);
        }
    }
    terminal
}

fn exec(
    pid: u32,
    mut process: Process,
    mut files: FileTable,
    path: &str,
    vfs: &VfsManager,
    generation: u64,
) {
    let context = process.fs().clone();
    let prepared = image::load(vfs, &context, path)
        .map_err(image_errno)
        .and_then(|bytes| space::prepare(selectors(), &bytes, context).map_err(load_errno));
    match prepared {
        Ok(prepared) => match prepared.commit() {
            Ok(space) => {
                {
                    let _guard = file::bind(&mut files, Some(vfs));
                    file::flush();
                }
                process.replace(space);
                files = FileTable::new();
                syscall::reset();
                console::reset();
                fault::reset();
                EXECUTED.store(true, Ordering::Release);
                put(pid, process, files, Next::Ready(None), generation);
            }
            Err(error) => {
                publish(vec![console::Line {
                    text: format!("{} {}", tr(Msg::UserFailed), error.as_str()),
                    style: Style::Error,
                }]);
                drop(process);
                drop(files);
                exit(pid, 1, generation);
            }
        },
        Err(code) => put(pid, process, files, Next::Ready(Some(code)), generation),
    }
}

fn spawn(
    parent: u32,
    path: &str,
    args: &str,
    context: &FsContext,
    caps: CapSet,
    vfs: &VfsManager,
    generation: u64,
) -> u64 {
    let result = image::load(vfs, context, path)
        .map_err(image_errno)
        .and_then(|bytes| {
            let mut process = Process::build_in(selectors(), &bytes, context.clone(), caps)
                .map_err(load_errno)?;
            process.set_args(String::from(args));
            Ok(process)
        });
    let (value, created) = {
        let mut table = TABLE.lock();
        let Some(table) = table.as_mut() else {
            return errno(ENOMEM);
        };
        match result {
            Ok(process) => match table.spawn(parent, process, generation) {
                Ok(pid) => {
                    bootlog::log(&format!("USER: pid {} spawned pid {}\n", parent, pid));
                    (pid as u64, true)
                }
                Err(code) => (code, false),
            },
            Err(code) => (code, false),
        }
    };
    if created {
        notify();
    }
    value
}

fn wait(parent: u32, target: Option<u32>, generation: u64) -> WaitOutcome {
    let mut table = TABLE.lock();
    let Some(table) = table.as_mut() else {
        return WaitOutcome::Value(errno(ECHILD));
    };
    match table.wait(parent, target, generation) {
        Wait::Ready { pid, code } => {
            bootlog::log(&format!(
                "USER: pid {} reaped pid {} ({:#x})\n",
                parent, pid, code
            ));
            WaitOutcome::Value(code)
        }
        Wait::Blocked => WaitOutcome::Block(target),
        Wait::NoChild => WaitOutcome::Value(errno(ECHILD)),
    }
}

fn exit(pid: u32, code: u64, generation: u64) {
    bootlog::log(&format!("USER: pid {} exited {:#x}\n", pid, code));
    console::clear_session_text();
    console::set_input_hold(true);
    if pid == ROOT_PID {
        let mut root = ROOT.lock();
        if root.generation == generation {
            root.exit = Some(code);
        }
    }
    let reaped = TABLE
        .lock()
        .as_mut()
        .and_then(|table| table.finish(pid, code, generation));
    if let Some(parent) = reaped {
        bootlog::log(&format!(
            "USER: pid {} reaped pid {} ({:#x})\n",
            parent, pid, code
        ));
        notify();
    }
}

fn fault_exit(pid: u32, info: Fault, generation: u64) {
    bootlog::log(&format!(
        "USER: pid {} fault {} at RIP {:#x}\n",
        pid,
        fault::name(info.kind),
        info.rip
    ));
    console::clear_session_text();
    console::set_input_hold(true);
    let code = EXIT_FAULT_BASE | info.kind;
    if pid == ROOT_PID {
        let mut root = ROOT.lock();
        if root.generation == generation {
            root.fault = Some(info);
        }
    }
    let reaped = TABLE
        .lock()
        .as_mut()
        .and_then(|table| table.finish(pid, code, generation));
    if let Some(parent) = reaped {
        bootlog::log(&format!(
            "USER: pid {} reaped pid {} ({:#x})\n",
            parent, pid, code
        ));
        notify();
    }
}

fn claim(allow_root: bool, allow_user: bool) -> Option<Claim> {
    TABLE.lock().as_mut()?.claim(allow_root, allow_user)
}

fn put(pid: u32, process: Process, files: FileTable, next: Next, generation: u64) {
    let ready = match &next {
        Next::Ready(_) => true,
        Next::Waiting(_) | Next::Editing | Next::Paging => false,
    };
    if let Some(table) = TABLE.lock().as_mut() {
        table.put(pid, process, files, next, generation);
    }
    if ready {
        notify();
    }
}

pub fn take_edit_job() -> Option<Job> {
    edit::take()
}

pub fn wake_edit(pid: u32, code: u64, generation: u64) {
    let woken = TABLE
        .lock()
        .as_mut()
        .is_some_and(|table| table.wake_edit(pid, code, generation));
    if woken {
        notify();
    }
}

pub fn take_pager_job() -> Option<pager::Job> {
    pager::take()
}

pub fn wake_pager(pid: u32, code: u64, generation: u64) {
    let woken = TABLE
        .lock()
        .as_mut()
        .is_some_and(|table| table.wake_pager(pid, code, generation));
    if woken {
        notify();
    }
}

fn publish(lines: Vec<console::Line>) {
    if !lines.is_empty() {
        OUTPUT.lock().extend(lines);
    }
}

fn take_output() -> Vec<console::Line> {
    core::mem::take(&mut *OUTPUT.lock())
}

fn terminal_event(event: &Event) -> bool {
    matches!(event, Event::Exited(_) | Event::Faulted(_))
}

fn selectors() -> gdt::Selectors {
    (*SELECTORS.lock()).expect("session selectors")
}

fn image_errno(error: image::ImageError) -> u64 {
    errno(match error {
        image::ImageError::Fs(code) => file::fs_errno(code),
        image::ImageError::Empty => EINVAL,
        image::ImageError::TooLarge => EFBIG,
    })
}

fn load_errno(error: loader::LoadError) -> u64 {
    errno(match error {
        loader::LoadError::OutOfMemory | loader::LoadError::MapFailed => ENOMEM,
        loader::LoadError::TooManyPages => EFBIG,
        _ => EINVAL,
    })
}
