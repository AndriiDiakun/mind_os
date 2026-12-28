#![no_std]
#![no_main]

use mindos_user::{exit, print, println, read, write, yield_now};

fn is_exit(bytes: &[u8]) -> bool {
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    bytes[start..end].eq_ignore_ascii_case(b"exit")
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    println!(
        "{}",
        mindos_common::version::label("session", mindos_user::versions::SESSION)
    );
    println!("user session ready");
    println!("type text and press Enter to echo it");
    println!("type exit or press Esc to stop");
    let mut buffer = [0u8; 256];
    loop {
        let count = read(0, &mut buffer);
        if count > 0 {
            let slice = &buffer[..count as usize];
            print!("echo: ");
            write(1, slice);
            if is_exit(slice) {
                break;
            }
        }
        yield_now();
    }
    println!("user session closed");
    exit(0)
}
