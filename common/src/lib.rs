#![no_std]

extern crate alloc;

pub const USER_HEAP_MAX_BYTES: u64 = 32 * 1024 * 1024 * 1024;

pub mod budget;
pub mod chat_log;
pub mod command;
pub mod credits;
pub mod display;
pub mod errno;
pub mod format;
pub mod i18n;
pub mod listing;
pub mod lm;
pub mod math;
pub mod palette;
pub mod progress;
pub mod theme;
pub mod report;
pub mod style;
pub mod version;
