#![no_std]
#![no_main]

use mindos_user::{
    brk, cap_drop, cap_get, chdir, close, exit, getcwd, mkdir, mmap, munmap, open, print,
    println, read, reboot, write, yield_now, CAP_SYS_BOOT, EPERM, O_CREAT, O_RDONLY, O_RDWR,
    O_TRUNC, PROT_READ, PROT_WRITE,
};

fn probe_heap() {
    let base = brk(0);
    if base <= 0 {
        println!("brk failed: {}", base);
        return;
    }
    let grown = brk(base as u64 + 4096);
    if grown <= 0 {
        println!("brk grow failed: {}", grown);
        return;
    }
    unsafe {
        (base as *mut u8).write_volatile(0x5a);
    }
    let shrunk = brk(base as u64);
    if shrunk == base {
        println!("brk ok: {:#x} grow, shrink", base);
    } else {
        println!("brk shrink failed: {}", shrunk);
    }
}

fn probe_mmap() {
    let page = mmap(0, 4096, PROT_READ | PROT_WRITE);
    if page <= 0 {
        println!("mmap failed: {}", page);
        return;
    }
    unsafe {
        (page as *mut u8).write_volatile(0x5a);
    }
    let released = munmap(page as u64, 4096);
    if released == 0 {
        println!("mmap ok: {:#x}", page);
    } else {
        println!("munmap failed: {}", released);
    }
}

fn probe_file() {
    let payload = b"mind os file io\n";
    let fd = open("USER.TXT", O_CREAT | O_RDWR | O_TRUNC);
    if fd < 0 {
        println!("file open failed: {}", fd);
        return;
    }
    let written = write(fd as u64, payload);
    let _ = close(fd as u64);
    if written != payload.len() as i64 {
        println!("file write failed: {}", written);
        return;
    }
    let fd = open("USER.TXT", O_RDONLY);
    if fd < 0 {
        println!("file reopen failed: {}", fd);
        return;
    }
    let mut buffer = [0u8; 64];
    let count = read(fd as u64, &mut buffer);
    let _ = close(fd as u64);
    if count > 0 {
        print!("file read: ");
        write(1, &buffer[..count as usize]);
    } else {
        println!("file read failed: {}", count);
    }
}

fn probe_cwd() {
    let mut buffer = [0u8; 128];
    let count = getcwd(&mut buffer);
    if count > 0 {
        print!("cwd inherited: ");
        write(1, &buffer[..count as usize]);
        println!();
    } else {
        println!("cwd read failed: {}", count);
        return;
    }
    let _ = mkdir("HELLO_DIR");
    if chdir("HELLO_DIR") != 0 {
        println!("cwd change failed");
        return;
    }
    let count = getcwd(&mut buffer);
    if count > 0 {
        print!("cwd child: ");
        write(1, &buffer[..count as usize]);
        println!();
    }
    let _ = chdir("..");
}

fn probe_caps() {
    let before = cap_get();
    println!("capabilities: {:#x}", before);
    if cap_drop(1 << 63) == 0 {
        println!("unknown capability accepted");
    }
    if cap_drop(CAP_SYS_BOOT) != 0 {
        println!("capability drop failed");
        return;
    }
    let after = cap_get();
    if before & CAP_SYS_BOOT == 0 || after & CAP_SYS_BOOT != 0 {
        println!("capability state unexpected: {:#x}", after);
        return;
    }
    let denied = reboot(0);
    if denied == -EPERM {
        println!("reboot denied after dropping CAP_SYS_BOOT");
    } else {
        println!("reboot not denied: {}", denied);
    }
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    println!(
        "{}",
        mindos_common::version::label("hello", mindos_user::versions::HELLO)
    );
    println!("hello from user mode");
    for step in 0..3 {
        println!("step {}", step);
        yield_now();
    }
    probe_heap();
    probe_mmap();
    probe_file();
    probe_cwd();
    probe_caps();
    exit(0)
}
