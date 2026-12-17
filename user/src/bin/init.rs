#![no_std]
#![no_main]

use mindos_user::shell;

#[no_mangle]
pub extern "C" fn _start() -> ! {
    shell::run(false)
}
