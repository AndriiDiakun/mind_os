extern crate alloc;

use alloc::string::String;

pub use mindos_common::format::{format_u32, format_u32_padded};
pub use mindos_common::math::{cos_q16, sin_q16, weekday};

pub fn format_size(bytes: u64) -> String {
    let mut buffer = [0u8; 32];
    String::from(mindos_common::format::format_size_into(bytes, &mut buffer))
}
