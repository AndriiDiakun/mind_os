use alloc::format;
use alloc::vec::Vec;

use crate::kernel::drivers::keys::Key;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;

const INPUT_LIMIT: usize = 4096;

struct InputState {
    buffer: Vec<u8>,
}

static INPUT: SpinMutex<InputState> = SpinMutex::new(InputState { buffer: Vec::new() });

pub fn push_bytes(bytes: &[u8]) {
    let mut state = INPUT.lock();
    let room = INPUT_LIMIT.saturating_sub(state.buffer.len());
    let accepted = core::cmp::min(room, bytes.len());
    state.buffer.extend_from_slice(&bytes[..accepted]);
}

pub fn read_line(out: &mut [u8]) -> usize {
    if out.is_empty() {
        return 0;
    }
    let mut state = INPUT.lock();
    let Some(index) = state.buffer.iter().position(|byte| *byte == b'\n') else {
        return 0;
    };
    let count = core::cmp::min(out.len(), index + 1);
    out[..count].copy_from_slice(&state.buffer[..count]);
    state.buffer.drain(..count);
    count
}

pub fn replace_line(text: &str) {
    let mut state = INPUT.lock();
    state.buffer.clear();
    let bytes = text.as_bytes();
    let accepted = core::cmp::min(INPUT_LIMIT, bytes.len());
    state.buffer.extend_from_slice(&bytes[..accepted]);
}

pub fn reset() {
    INPUT.lock().buffer.clear();
}

pub fn push_key(key: Key) {
    if key == Key::Backspace {
        erase_last();
        return;
    }
    if let Some(encoded) = key.encode() {
        note_session_key(encoded.as_bytes().len());
        push_bytes(encoded.as_bytes());
    }
}

fn note_session_key(len: usize) {
    use core::sync::atomic::{AtomicU32, Ordering};
    static SEEN: AtomicU32 = AtomicU32::new(0);
    let count = SEEN.fetch_add(1, Ordering::Relaxed);
    if count < 16 {
        bootlog::log(&format!(
            "INPUT: session key {} ({} byte(s))\n",
            count + 1,
            len
        ));
    }
}

fn erase_last() {
    let mut state = INPUT.lock();
    let Some(last) = state.buffer.last().copied() else {
        return;
    };
    if last == b'\n' {
        return;
    }
    while let Some(byte) = state.buffer.pop() {
        if byte & 0xC0 != 0x80 {
            break;
        }
    }
}
