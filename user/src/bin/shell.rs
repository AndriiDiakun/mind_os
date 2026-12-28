#![no_std]
#![no_main]

use mindos_user::{shell, versions};

#[no_mangle]
pub extern "C" fn _start() -> ! {
    shell::run(true, "shell", versions::SHELL)
}
