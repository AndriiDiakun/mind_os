use crate::kernel::utils::serial;
use crate::kernel::utils::sync::SpinMutex;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

const RING_CAP: usize = 512;

pub const CAPACITY: usize = RING_CAP;

struct BootLog {
    ring: Vec<String>,
}

static LOG: SpinMutex<BootLog> = SpinMutex::new(BootLog { ring: Vec::new() });
static REPORT: SpinMutex<Vec<String>> = SpinMutex::new(Vec::new());
static REVISION: AtomicU32 = AtomicU32::new(0);

fn push_line(log: &mut BootLog, line: &str) {
    if log.ring.len() >= RING_CAP {
        log.ring.remove(0);
    }
    log.ring.push(String::from(line));
    REVISION.fetch_add(1, Ordering::Relaxed);
}

pub fn revision() -> u32 {
    REVISION.load(Ordering::Relaxed)
}

pub fn log(text: &str) {
    let mut rest = text;
    while let Some(pos) = rest.find('\n') {
        let (line, tail) = rest.split_at(pos);
        if !line.is_empty() {
            if let Some(mut guard) = LOG.try_lock() {
                push_line(&mut guard, line);
            }
        }
        rest = &tail[1..];
    }
    if !rest.is_empty() {
        if let Some(mut guard) = LOG.try_lock() {
            push_line(&mut guard, rest);
        }
    }
    serial::write_str(text);
}

pub fn tail(count: usize, mut emit: impl FnMut(&str)) {
    let Some(guard) = LOG.try_lock() else {
        return;
    };
    let start = guard.ring.len().saturating_sub(count);
    for line in &guard.ring[start..] {
        emit(line);
    }
}

pub fn recent(count: usize) -> Vec<String> {
    let Some(guard) = LOG.try_lock() else {
        return Vec::new();
    };
    let start = guard.ring.len().saturating_sub(count);
    guard.ring[start..].to_vec()
}

pub fn all() -> Vec<String> {
    match LOG.try_lock() {
        Some(guard) => guard.ring.clone(),
        None => Vec::new(),
    }
}

pub fn freeze() -> Vec<String> {
    let lines = match LOG.try_lock() {
        Some(guard) => guard.ring.clone(),
        None => return report(),
    };
    if lines.is_empty() {
        return lines;
    }
    *REPORT.lock() = lines.clone();
    lines
}

pub fn report() -> Vec<String> {
    match REPORT.try_lock() {
        Some(guard) if !guard.is_empty() => guard.clone(),
        _ => all(),
    }
}

pub fn snapshot() -> Vec<u8> {
    match LOG.try_lock() {
        Some(guard) => {
            let mut bytes = Vec::new();
            for line in &guard.ring {
                bytes.extend_from_slice(line.as_bytes());
                bytes.push(b'\n');
            }
            bytes
        }
        None => Vec::new(),
    }
}
