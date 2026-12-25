pub mod boot_gfx;
pub mod boot_screen;
pub mod cpu;
pub mod diagnostics;
pub mod drivers;
pub mod fpu;
pub mod fs;
pub mod image;
pub mod install;
pub mod interrupts;
pub mod kpti;
pub mod lm;
pub mod memory;
pub mod pointer;
pub mod services;
pub mod sysinfo;
pub mod task;
pub mod terminal;
pub mod ui;
pub mod user;
pub mod utils;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use core::fmt::Write;
use embedded_graphics::pixelcolor::Rgb888;
use uefi::table::boot::MemoryMap;
use uefi::table::runtime::RuntimeServices;

pub use drivers::cpu::CpuInfo;
pub use drivers::display::{FrameBufferConfig, KernelDisplay, KernelPixelFormat};
pub use drivers::keyboard;
pub use fs::{BootVolume, VfsManager};
pub use terminal::KernelTerminal;
use terminal::{ConsoleMode, SessionEnd};
pub use utils::math::format_u32;
use boot_screen::{BootScreen, STAGE_RATIO};
use pointer::{Cursor, Pointer};
use terminal::dashboard;
use utils::cmos;
use utils::i18n::{tr, Msg};
use utils::text::StackText;
pub use utils::timer::{delay_cycles, is_ticking, ticks, uptime_ms};
use drivers::block::BlockDevice;
use drivers::pci;
use drivers::keys::Key;
use drivers::{i2c_hid, ps2, ps2_mouse};
use drivers::usb;
use crate::kernel::interrupts::exceptions;
use crate::kernel::utils::{acpi, bootlog, buildinfo, events, reboot, serial};
use crate::kernel::utils::events::EventText;

const DIAGNOSTICS_PAGE_TICKS: u64 = 400;
const DIAGNOSTICS_PAGE_ITERATIONS: u32 = 200;
const HID_POLL_FRAMES: u32 = 8;
const LATE_LOG_INTERVAL_MS: u64 = 30_000;
const LATE_LOG_REPEATS: u8 = 3;
const LOG_IDLE_MS: u64 = 2_000;
const LOG_DUMP_INTERVAL_MS: u64 = 5_000;
const HEARTBEAT_MS: u64 = 10_000;
const LOG_TRACE: bool = false;
const MEM_TRACE_WINDOW_MS: u64 = 5_000;
const MEM_TRACE_STEP_MS: u64 = 500;
const BOOT_ANIMATION_MS: u64 = 1500;
const BOOT_FINAL_STAGE_MS: u64 = 2500;
const CARET_BLINK_MS: u64 = 500;
const FORCE_BOOT_LOG: bool = false;
const SESSION_FAILURE_WINDOW_MS: u64 = 10_000;
const SESSION_FAILURE_LIMIT: u32 = 3;

struct SessionGuard {
    failures: u32,
    first_failure: u64,
}

impl SessionGuard {
    const fn new() -> Self {
        Self {
            failures: 0,
            first_failure: 0,
        }
    }

    fn reset(&mut self) {
        self.failures = 0;
        self.first_failure = 0;
    }

    fn record(&mut self, now: u64) -> bool {
        if self.failures == 0
            || now.saturating_sub(self.first_failure) > SESSION_FAILURE_WINDOW_MS
        {
            self.failures = 1;
            self.first_failure = now;
        } else {
            self.failures += 1;
        }
        self.failures >= SESSION_FAILURE_LIMIT
    }
}

pub struct BootInfo {
    pub fb: FrameBufferConfig,
    pub backbuffer: Option<*mut u8>,
    pub total_memory_bytes: u64,
    pub usable_memory_bytes: u64,
    pub phys_top: u64,
    pub memory_regions_count: usize,
    pub memory_map: MemoryMap<'static>,
    pub acpi_rsdp: u64,
    pub boot_volume: Option<BootVolume>,
    pub secure_boot: Option<bool>,
    pub setup_mode: Option<bool>,
    pub recovery: bool,
    pub runtime: Option<&'static RuntimeServices>,
    pub image_path: &'static str,
    pub image_base: u64,
    pub image_size: u64,
}

pub fn bool_state_label(state: Option<bool>) -> &'static str {
    match state {
        Some(true) => "on",
        Some(false) => "off",
        None => "unknown",
    }
}

#[derive(PartialEq)]
enum KernelState {
    BootLoading,
    Terminal,
}

pub fn panic_report(info: &core::panic::PanicInfo) -> ! {
    let (file, line) = match info.location() {
        Some(loc) => (loc.file(), loc.line()),
        None => ("unknown", 0),
    };
    let message = info.message().as_str();

    serial::write_str("PANIC: ");
    if let Some(msg) = message {
        serial::write_str(msg);
    }
    serial::write_str(" at ");
    serial::write_str(file);
    serial::write_str(":");
    let mut line_buf = [0u8; 10];
    serial::write_str(format_u32(line, &mut line_buf));
    serial::write_str("\n");

    if exceptions::framebuffer_present() {
        let mut buffer = [0u8; 512];
        let detail = memory::heap_detail(&mut buffer);
        exceptions::panic_screen(message, detail, file, line);
    }

    exceptions::halt_forever()
}

const EVENT_TEXT: Rgb888 = Rgb888::new(166, 173, 200);
const EVENT_OK: Rgb888 = Rgb888::new(166, 227, 161);

fn note_event(terminal: &mut KernelTerminal, text: EventText, color: Rgb888) {
    let line = text.resolve();
    events::record_event(text);
    terminal.close_menu();
    if terminal.dashboard_visible() {
        terminal.invalidate();
    } else {
        terminal.push_line(line, color);
    }
}

fn log_heap_event(label: &str, before: usize) {
    let snapshot = memory::heap_stats();
    let mut buffer = [0u8; 256];
    let mut text = StackText::new(&mut buffer);
    let delta = snapshot.live_bytes as i64 - before as i64;
    let _ = write!(
        text,
        "MEM {}: live {} -> {} ({:+}) | walk {} free, {} nodes{} | lost {}{}\n",
        label,
        before,
        snapshot.live_bytes,
        delta,
        snapshot.walk_free,
        snapshot.walk_nodes,
        if snapshot.walk_ok { "" } else { " (cycle)" },
        snapshot.lost_bytes,
        if snapshot.corrupt { " | corrupt" } else { "" }
    );
    bootlog::log(text.as_str());
    let mut detail_buffer = [0u8; 384];
    let mut detail = StackText::new(&mut detail_buffer);
    let _ = write!(detail, "MEM classes: ");
    let _ = memory::write_heap_detail(&mut detail, &snapshot);
    let _ = write!(detail, "\n");
    serial::write_str(detail.as_str());
}

fn log_heap_trace() {
    let snapshot = memory::heap_stats();
    let mut buffer = [0u8; 128];
    let mut text = StackText::new(&mut buffer);
    let _ = write!(
        text,
        "MEM trace: live {} | walk {} free, {} nodes{} | lost {}{}\n",
        snapshot.live_bytes,
        snapshot.walk_free,
        snapshot.walk_nodes,
        if snapshot.walk_ok { "" } else { " (cycle)" },
        snapshot.lost_bytes,
        if snapshot.corrupt { " | corrupt" } else { "" }
    );
    serial::write_str(text.as_str());
}

fn handle_reboot(vfs: &VfsManager) -> ! {
    if reboot::take_recovery_requested() {
        if let Err(error) = vfs.write_recovery_marker() {
            bootlog::log(&format!("REBOOT: recovery marker failed: {:?}\n", error));
        }
    }
    bootlog::log("REBOOT: reset requested from terminal\n");
    reboot::reset(|| {
        let data = bootlog::snapshot();
        let _ = vfs.write_boot_log(&data);
    });
}

fn handle_shutdown(vfs: &VfsManager) -> ! {
    bootlog::log("SHUTDOWN: requested from terminal\n");
    reboot::power_off(|| {
        let data = bootlog::snapshot();
        let _ = vfs.write_boot_log(&data);
    });
}

pub fn kernel_main(boot_info: BootInfo) -> ! {
    x86_64::instructions::interrupts::disable();
    sysinfo::set_memory(boot_info.usable_memory_bytes, boot_info.total_memory_bytes);
    if let Err(message) = memory::init_memory(&boot_info.memory_map) {
        serial::write_str("PANIC: ");
        serial::write_str(message);
        serial::write_str("\n");
        panic!("memory initialisation failed")
    }
    let exec_regions = memory::regions::executable(
        &boot_info.memory_map,
        boot_info.image_base,
        boot_info.image_size,
    );
    let mmio_regions = memory::regions::mmio(&boot_info.memory_map);
    if let Err(message) = memory::paging::init(
        boot_info.phys_top,
        &exec_regions,
        &mmio_regions,
        boot_info.fb.base as u64,
        boot_info.fb.size as u64,
        boot_info.acpi_rsdp,
    ) {
        serial::write_str("PANIC: ");
        serial::write_str(message);
        serial::write_str("\n");
        panic!("paging initialisation failed")
    }
    utils::timer::init();
    match utils::timer::tsc_hz() {
        Some(hz) => bootlog::log(&format!(
            "TIMER: monotonic TSC clock at {} MHz\n",
            hz / 1_000_000
        )),
        None => bootlog::log("TIMER: TSC calibration unavailable, tick clock in use\n"),
    }
    memory::paging::log_state();
    let xsave = drivers::cpu::enable_float();
    let protections = drivers::cpu::enable_protections();
    if xsave {
        bootlog::log(&format!(
            "FPU: XSAVE/AVX enabled (mask {:#x})\n",
            crate::kernel::fpu::mask()
        ));
    } else {
        bootlog::log("FPU: FXSAVE only\n");
    }
    bootlog::log(&format!(
        "CPU: SMEP {}, SMAP {}\n",
        if protections.smep { "on" } else { "unavailable" },
        if protections.smap { "on" } else { "unavailable" }
    ));
    bootlog::log(&format!("BUILD: mind_os {}\n", buildinfo::STAMP));
    match cmos::now() {
        Some(now) => bootlog::log(&format!(
            "SESSION: {:04}-{:02}-{:02} {:02}:{:02}:{:02} (RTC local)\n",
            now.year, now.month, now.day, now.hour, now.minute, now.second
        )),
        None => bootlog::log("SESSION: RTC unavailable\n"),
    }
    interrupts::init(boot_info.fb, boot_info.acpi_rsdp);
    if let Err(message) = user::entry::init() {
        serial::write_str("PANIC: ");
        serial::write_str(message);
        serial::write_str("\n");
        panic!("user entry initialisation failed")
    }
    ps2::init_irq();
    match kpti::init(boot_info.image_base, boot_info.image_size) {
        Ok(()) => {}
        Err(message) => bootlog::log(&format!("KPTI: disabled ({})\n", message)),
    }
    interrupts::smp::init(boot_info.acpi_rsdp);
    if cfg!(debug_assertions) {
        let ring3 = user::run_smoke_test();
        if ring3.ok {
            bootlog::log(&format!(
                "USER: ring 3 smoke test passed (exit {:#x}, wrote {}, read {}, faults {}, lines {}, ELF base {:#x}, {} pages, {} bytes, {} relocation(s), IF restored)\n",
                ring3.exit,
                ring3.wrote,
                ring3.read,
                ring3.faults,
                ring3.lines,
                ring3.base,
                ring3.pages,
                ring3.bytes,
                ring3.relocations
            ));
        } else {
            bootlog::log(&format!(
                "USER: ring 3 smoke test failed ({}), exit {:#x}, wrote {}, read {}, faults {}, entry {:#x}, IF {}\n",
                ring3.error.unwrap_or("unexpected result"),
                ring3.exit,
                ring3.wrote,
                ring3.read,
                ring3.faults,
                ring3.entry,
                if ring3.interrupts_restored {
                    "restored"
                } else {
                    "mismatch"
                }
            ));
        }
        if let Some(fault) = ring3.fault {
            bootlog::log(&format!(
                "USER: recovered {} at RIP {:#x} (error {:#x}, address {:#x})\n",
                user::fault::name(fault.kind),
                fault.rip,
                fault.error,
                fault.address
            ));
        }
    }
    bootlog::log("SCHED: task executor ready (work queue + block_on)\n");

    let performance = drivers::cpu::enable_performance();
    bootlog::log(&format!(
        "CPU: HWP {}, turbo {}\n",
        performance.hwp as u8, performance.turbo as u8
    ));

    let mut display = KernelDisplay::new(boot_info.fb, boot_info.backbuffer);

    let bg_color = Rgb888::new(17, 17, 27);

    display.clear(bg_color);

    let screen_w = boot_info.fb.width as i32;
    let screen_h = boot_info.fb.height as i32;
    let ui = ui::Metrics::compute(screen_w, screen_h);
    let term_capacity = terminal::capacity_for(ui, screen_h);
    let mut terminal = KernelTerminal::new(term_capacity, ui, screen_w, screen_h);
    let cpu_info = CpuInfo::detect();
    sysinfo::set_cpu_brand(cpu_info.brand_str());
    let mut pointer = Pointer::new(screen_w, screen_h);
    let mut cursor = Cursor::new();

    let usable_mb = (boot_info.usable_memory_bytes / (1024 * 1024)) as u32;
    let total_mb = (boot_info.total_memory_bytes / (1024 * 1024)) as u32;
    let setup_note = if boot_info.setup_mode == Some(true) {
        ", setup mode"
    } else {
        ""
    };
    bootlog::log(&format!(
        "MACHINE: {} | RAM {} MB total, {} MB usable | {} memory descriptors | GOP {}x{} {} | secure boot {}{}\n",
        cpu_info.brand_str(),
        total_mb,
        usable_mb,
        boot_info.memory_regions_count,
        boot_info.fb.width,
        boot_info.fb.height,
        boot_info.fb.format.label(),
        bool_state_label(boot_info.secure_boot),
        setup_note
    ));

    let legacy_keyboard = keyboard::present();
    let legacy_mouse = ps2_mouse::enabled();
    bootlog::log(&format!(
        "BOOT: journal enabled, legacy keyboard {}\n",
        legacy_keyboard as u8
    ));

    let shift_verbose = keyboard::shift_held();
    let mut verbose = FORCE_BOOT_LOG || shift_verbose;
    if shift_verbose {
        bootlog::log("VERBOSE: enabled by Shift during boot\n");
    }
    if FORCE_BOOT_LOG {
        bootlog::log("VERBOSE: forced by build flag\n");
    }

    let mut screen = BootScreen::new(ui, screen_w, screen_h, verbose);

    let mut frame_angle: u8 = 0;
    let mut boot_tick: u32 = 0;
    let mut boot_ratio = STAGE_RATIO[0];
    let boot_anim_start = uptime_ms();
    screen.draw(&mut display, boot_ratio, frame_angle);

    bootlog::log(&format!(
        "CLOCK: tsc {} Hz, ticking {}, recent {}, ticks {}, uptime {} ms\n",
        utils::timer::tsc_hz().unwrap_or(0),
        is_ticking() as u8,
        utils::timer::ticks_recent() as u8,
        ticks(),
        uptime_ms()
    ));
    bootlog::log(&format!(
        "BOOT: usb stage at {} ms\n",
        uptime_ms()
    ));
    let pci_controllers = pci::find_usb_controllers();
    bootlog::log(&format!(
        "BOOT: PCI scan done at {} ms, {} USB controller(s)\n",
        uptime_ms(),
        pci_controllers.len()
    ));
    let i2c_info = acpi::log_i2c_hid_devices();
    bootlog::log(&format!("BOOT: ACPI scan done at {} ms\n", uptime_ms()));
    {
        let mut progress = || {
            screen.draw(&mut display, boot_ratio, frame_angle);
            frame_angle = frame_angle.wrapping_add(4);
        };
        usb::init(&pci_controllers, &mut progress);
        bootlog::log(&format!("BOOT: usb done at {} ms\n", uptime_ms()));
        progress();
        i2c_hid::init(screen_w, screen_h, &i2c_info, &mut progress);
    }
    bootlog::log(&format!("BOOT: input drivers ready at {} ms\n", uptime_ms()));

    boot_ratio = STAGE_RATIO[1];
    let usb_keyboard = usb::keyboard_ready();
    let i2c_pointers = i2c_hid::count();
    let auto_diagnostics = !legacy_keyboard && !usb_keyboard;
    if auto_diagnostics && !verbose {
        verbose = true;
        screen.set_verbose(true);
        bootlog::log("VERBOSE: no keyboard detected, diagnostics enabled\n");
    }
    bootlog::log(&format!(
        "INPUT: legacy keyboard {}, legacy mouse {}, USB keyboard {}, I2C pointer {}, diagnostics {}\n",
        legacy_keyboard as u8, legacy_mouse as u8, usb_keyboard as u8, i2c_pointers, auto_diagnostics as u8
    ));
    if !verbose && (keyboard::shift_held() || usb::shift_held()) {
        verbose = true;
        screen.set_verbose(true);
        bootlog::log("VERBOSE: enabled by Shift during boot\n");
    }
    screen.draw(&mut display, boot_ratio, frame_angle);
    frame_angle = frame_angle.wrapping_add(4);

    let vfs: &'static VfsManager = {
        let mut progress = || {
            if !verbose && (keyboard::shift_held() || usb::shift_held()) {
                verbose = true;
                screen.set_verbose(true);
                bootlog::log("VERBOSE: enabled by Shift during boot\n");
            }
            screen.draw(&mut display, boot_ratio, frame_angle);
            frame_angle = frame_angle.wrapping_add(4);
        };
        Box::leak(Box::new(VfsManager::init(
            boot_info.boot_volume,
            &mut progress,
        )))
    };
    fs::install(vfs);
    let marker_recovery = vfs.take_recovery_marker();
    if marker_recovery {
        bootlog::log("BOOT: recovery requested by marker\n");
    }
    boot_ratio = STAGE_RATIO[2];
    bootlog::log(&alloc::format!(
        "VFS: {} drives detected, current: {}\n",
        vfs.drives().len(),
        vfs.current_path()
    ));
    let (heap_used, heap_total) = {
        let snapshot = memory::heap_stats();
        (snapshot.live_bytes, snapshot.total_bytes)
    };
    bootlog::log(&alloc::format!(
        "MEM: kernel memory pool {} of {} bytes in use\n",
        heap_used, heap_total
    ));
    bootlog::log(&alloc::format!(
        "BOOT: storage ready at {} ms\n",
        uptime_ms()
    ));
    screen.draw(&mut display, boot_ratio, frame_angle);
    frame_angle = frame_angle.wrapping_add(4);

    boot_ratio = STAGE_RATIO[3];
    let final_stage_tick = uptime_ms();

    let mut state = KernelState::BootLoading;
    let mut recovery = boot_info.recovery || marker_recovery;
    let mut auto_start = !recovery;
    let mut guard = SessionGuard::new();
    let mut last_blink = false;
    let mut drawn_at: Option<(i32, i32)> = None;
    let mut last_minute: u32 = u32::MAX;
    let mut wrote_boot_log = false;
    let mut boot_log_saved = false;
    let mut late_logs: u8 = 0;
    let mut last_input = 0u64;
    let mut last_mouse_reports = 0u32;
    let mut log_deferred = false;
    let mut terminal_ready = 0u64;
    let mut log_dump_at = 0u64;
    let mut log_dump_rev = bootlog::revision();
    let mut first_key_logged = false;
    let mut heartbeat_at = 0u64;
    let mut diag_page_timer: u32 = 0;
    let mut diag_page_tick: u64 = ticks();
    let mut known_online = vfs.online_ids();
    let mut mem_trace_until = 0u64;
    let mut mem_trace_next = 0u64;
    let mut active_theme = terminal::theme::active_kind();

    loop {
        task::drain(task::WORK_BUDGET);
        match state {
            KernelState::BootLoading => {
                let mut pressed = keyboard::poll();
                if pressed.is_none() && boot_tick % HID_POLL_FRAMES == 0 {
                    pressed = usb::poll_key();
                }
                if pressed == Some(Key::F11) && !recovery {
                    recovery = true;
                    bootlog::log("BOOT: recovery requested by F11\n");
                }
                if !verbose && (keyboard::shift_held() || usb::shift_held()) {
                    verbose = true;
                    screen.set_verbose(true);
                    bootlog::log("VERBOSE: enabled by Shift during boot\n");
                }

                screen.draw(&mut display, boot_ratio, frame_angle);

                boot_tick += 1;
                frame_angle = frame_angle.wrapping_add(2);

                let boot_elapsed = uptime_ms().saturating_sub(boot_anim_start);
                let final_elapsed = uptime_ms().saturating_sub(final_stage_tick);
                if boot_elapsed >= BOOT_ANIMATION_MS && final_elapsed >= BOOT_FINAL_STAGE_MS {
                    let ready_at = uptime_ms();
                    bootlog::log(&format!(
                        "BOOT: terminal ready at {} ms\n",
                        ready_at
                    ));
                    state = KernelState::Terminal;
                    terminal_ready = ready_at;
                    terminal.set_mode(if recovery {
                        ConsoleMode::Recovery
                    } else {
                        ConsoleMode::User
                    });
                    auto_start = !recovery;
                    known_online = vfs.online_ids();
                    display.fill_background();
                    keyboard::flush();
                    ps2_mouse::flush();
                    i2c_hid::flush();

                    if !wrote_boot_log {
                        wrote_boot_log = true;
                        usb::log_interrupt_state();
                        i2c_hid::log_state();
                        let data = bootlog::snapshot();
                        let result = vfs.write_boot_log(&data);

                        events::record_msg(Msg::BootOk);
                        for drive in vfs.drives().iter().filter(|drive| drive.is_online()) {
                            events::record_event(EventText::DriveModel {
                                id: drive.id(),
                                model: String::from(drive.model()),
                            });
                        }
                        match &result {
                            Ok(()) => {
                                boot_log_saved = true;
                                events::record_msg(Msg::EventLogSaved);
                            }
                            Err(error) => {
                                bootlog::log(&format!("BOOT: log save failed: {:?}\n", error));
                                let mut msg = String::from(tr(Msg::EventLogFailed));
                                msg.push_str(&format!(" ({:?})", error));
                                events::warn(msg);
                            }
                        }
                        events::record_msg(Msg::EventTerminalReady);
                    }

                    let lines = bootlog::freeze();
                    if verbose && !lines.is_empty() {
                        terminal.push_line(String::from(tr(Msg::BootDiagTitle)), Rgb888::new(137, 220, 235));
                        terminal.start_log_pager(lines, auto_diagnostics, vfs);
                        diag_page_tick = ticks();
                    }
                }
            }

            KernelState::Terminal => {
                if reboot::take_shutdown_requested() {
                    handle_shutdown(vfs);
                }
                if reboot::take_requested() {
                    handle_reboot(vfs);
                }
                let hotplug_now = uptime_ms();
                let live_before = memory::live_bytes();
                if !terminal.session_busy() && usb::poll_hotplug() {
                    log_heap_event("hotplug", live_before);
                    vfs.rescan_usb();
                    let online = vfs.online_ids();
                    for id in known_online.iter().filter(|id| !online.contains(id)) {
                        note_event(
                            &mut terminal,
                            EventText::Drive {
                                id: *id,
                                suffix: Msg::DriveRemovedSuffix,
                            },
                            EVENT_TEXT,
                        );
                    }
                    for id in online.iter().filter(|id| !known_online.contains(id)) {
                        note_event(
                            &mut terminal,
                            EventText::Drive {
                                id: *id,
                                suffix: Msg::DriveAttachedSuffix,
                            },
                            EVENT_OK,
                        );
                    }
                    known_online = online;
                    mem_trace_until = hotplug_now.saturating_add(MEM_TRACE_WINDOW_MS);
                    mem_trace_next = hotplug_now.saturating_add(MEM_TRACE_STEP_MS);
                }
                if mem_trace_next != 0 && hotplug_now >= mem_trace_next {
                    log_heap_trace();
                    mem_trace_next = if hotplug_now >= mem_trace_until {
                        0
                    } else {
                        hotplug_now.saturating_add(MEM_TRACE_STEP_MS)
                    };
                }
                let mut mouse = usb::poll_mouse(screen_w, screen_h);
                mouse.absorb(ps2_mouse::poll());
                mouse.absorb(i2c_hid::poll());
                if mouse.reports != last_mouse_reports {
                    last_mouse_reports = mouse.reports;
                    last_input = uptime_ms();
                }
                pointer.apply(mouse.dx, mouse.dy, mouse.wheel);
                pointer.note(mouse.reports, mouse.saturated);
                pointer.set_buttons(mouse.buttons);
                let wheel = pointer.take_wheel();
                if wheel != 0 {
                    terminal.scroll_by(wheel, vfs);
                }
                terminal.pointer(
                    pointer.x(),
                    pointer.y(),
                    pointer.buttons(),
                    screen_h,
                    &cpu_info,
                    &boot_info,
                    vfs,
                    &mut display,
                );
                if let Some(log) = pointer.take_log(uptime_ms()) {
                    bootlog::log(&format!(
                        "INPUT: mouse dx {} dy {} wheel {} reports {} saturated {}\n",
                        log.dx, log.dy, log.wheel, log.reports, log.saturated
                    ));
                }

                if auto_start && !terminal.session_active() && !terminal.pager_active() {
                    auto_start = false;
                    match terminal.start_user_session(user::embedded_init(), "") {
                        Ok(()) => bootlog::log("USER: session started\n"),
                        Err(err) => {
                            bootlog::log(&format!(
                                "USER: session start failed: {}\n",
                                err
                            ));
                            terminal.push_line(
                                format!("{} {}", tr(Msg::UserFailed), err),
                                terminal::theme::red(),
                            );
                            terminal.enter_recovery();
                        }
                    }
                }

                let position = (pointer.x(), pointer.y());
                let moved = drawn_at != Some(position);

                let mut ended: Option<SessionEnd> = None;
                loop {
                    let Some(key) = keyboard::poll().or_else(usb::poll_key) else {
                        break;
                    };
                    last_input = uptime_ms();
                    if terminal.session_active() {
                        if terminal.text_editor_active() || terminal.pager_active() {
                            terminal.handle_key(key, &cpu_info, &boot_info, vfs, &mut display);
                        } else if key == Key::Escape {
                            if terminal.chat_session() {
                                terminal.request_chat_cancel();
                            } else if terminal.session_busy() {
                                terminal.request_copy_cancel();
                            } else {
                                terminal.cancel_input();
                            }
                        } else if !terminal.session_busy() {
                            terminal.handle_session_key(key);
                        }
                    } else {
                        terminal.handle_key(key, &cpu_info, &boot_info, vfs, &mut display);
                    }
                    if !first_key_logged {
                        first_key_logged = true;
                        bootlog::log(&format!("BOOT: first key at {} ms\n", uptime_ms()));
                        let data = bootlog::snapshot();
                        let _ = vfs.write_boot_log(&data);
                    }
                }
                if terminal.session_active() {
                    ended = terminal.tick_session();
                    if let Some(job) = user::sched::take_edit_job() {
                        terminal.start_user_edit(job);
                    }
                    if let Some(job) = user::sched::take_pager_job() {
                        terminal.start_user_pager(job, vfs);
                    }
                    if ended.is_none() && terminal.watchdog_expired() {
                        bootlog::log("USER: chat watchdog forced exit\n");
                        if terminal.close_session() {
                            ended = Some(SessionEnd::Exit(0));
                        }
                    }
                }
                if let Some(end) = ended {
                    if terminal.mode() == ConsoleMode::User || terminal.session_executed() {
                        if end.failed() {
                            if guard.record(uptime_ms()) {
                                bootlog::log("USER: crash loop, entering recovery\n");
                                terminal.enter_recovery();
                                terminal.push_line(
                                    String::from(tr(Msg::RecoveryAfterFailures)),
                                    terminal::theme::red(),
                                );
                                auto_start = false;
                            } else {
                                terminal.push_line(
                                    String::from(tr(Msg::ShellRestarting)),
                                    terminal::theme::overlay(),
                                );
                                auto_start = true;
                            }
                        } else {
                            guard.reset();
                            terminal.push_line(
                                String::from(tr(Msg::ShellRestarting)),
                                terminal::theme::overlay(),
                            );
                            auto_start = true;
                        }
                    } else {
                        auto_start = false;
                    }
                }

                let now = uptime_ms();
                let log_due = late_logs < LATE_LOG_REPEATS
                    && now.saturating_sub(terminal_ready)
                        >= LATE_LOG_INTERVAL_MS * (late_logs as u64 + 1);
                let quiet = now.saturating_sub(last_input) >= LOG_IDLE_MS;                if log_due && !quiet && !log_deferred {
                    log_deferred = true;
                    bootlog::log(&format!(
                        "BOOT: late log {} waits for input idle\n",
                        late_logs + 1
                    ));
                }
                if log_due && quiet && !reboot::requested() {
                    log_deferred = false;
                    let elapsed = uptime_ms().saturating_sub(terminal_ready);
                    let slot = (elapsed / LATE_LOG_INTERVAL_MS) as u8;
                    late_logs = slot.min(LATE_LOG_REPEATS).max(late_logs + 1);
                    bootlog::log(&format!(
                        "BOOT: late log {} at {} ms\n",
                        late_logs,
                        uptime_ms()
                    ));
                    usb::log_interrupt_state();
                    i2c_hid::log_state();
                    let data = bootlog::snapshot();
                    match vfs.write_boot_log(&data) {
                        Ok(()) => {
                            if !boot_log_saved {
                                boot_log_saved = true;
                                events::record_msg(Msg::EventLogSaved);
                            }
                        }
                        Err(error) => {
                            bootlog::log(&format!("BOOT: late log save failed: {:?}\n", error));
                            if !boot_log_saved {
                                events::warn_msg(Msg::EventLogFailed);
                            }
                            terminal.invalidate();
                        }
                    }
                }

                if LOG_TRACE && now.saturating_sub(heartbeat_at) >= HEARTBEAT_MS {
                    heartbeat_at = now;
                    bootlog::log(&format!(
                        "BOOT: alive {} ms, last input {} ms\n",
                        now, last_input
                    ));
                }

                if LOG_TRACE
                    && !terminal.session_busy()
                    && now.saturating_sub(log_dump_at) >= LOG_DUMP_INTERVAL_MS
                    && bootlog::revision() != log_dump_rev
                    && !reboot::requested()
                {
                    log_dump_at = now;
                    log_dump_rev = bootlog::revision();
                    let data = bootlog::snapshot();
                    let _ = vfs.write_boot_log(&data);
                }

                if terminal.auto_pager_active() {
                    let advance = if is_ticking() {
                        let now = ticks();
                        let ready = now.wrapping_sub(diag_page_tick) >= DIAGNOSTICS_PAGE_TICKS;
                        if ready {
                            diag_page_tick = now;
                        }
                        ready
                    } else {
                        diag_page_timer += 1;
                        let ready = diag_page_timer >= DIAGNOSTICS_PAGE_ITERATIONS;
                        if ready {
                            diag_page_timer = 0;
                        }
                        ready
                    };
                    if advance {
                        terminal.advance_pager(vfs);
                    }
                }

                let current_theme = terminal::theme::active_kind();
                if current_theme != active_theme {
                    active_theme = current_theme;
                    terminal.invalidate();
                }

                let cursor_visible = (uptime_ms() / CARET_BLINK_MS) % 2 == 0;
                let blink_toggled = cursor_visible != last_blink;
                if blink_toggled {
                    terminal.blink_editor();
                }
                terminal.poll_ram();
                let dirty = terminal.take_dirty();
                let minute = cmos::seconds_of_day() / 60;
                let minute_changed = minute != last_minute;
                let header_due = dirty.header || minute_changed;
                let mut touched = terminal
                    .repaint_rect(&dirty, screen_h, screen_w, blink_toggled)
                    .map_or(false, |(x, y, w, h)| cursor.intersects(x, y, w, h));
                if minute_changed && !dirty.full {
                    let height = dashboard::header_height(ui);
                    touched |= cursor.intersects(0, 0, screen_w, height);
                }
                let hide_pointer = terminal.progress_active();
                let restore_pointer = hide_pointer || moved || touched;
                let old_pointer = if restore_pointer {
                    cursor.restore(&mut display)
                } else {
                    None
                };
                if hide_pointer {
                    drawn_at = None;
                }

                if dirty.full {
                    display.fill_background();
                    terminal.paint_header(&mut display, screen_w);
                    last_minute = minute;
                    terminal.render(
                        &mut display,
                        screen_h,
                        cursor_visible,
                        &cpu_info,
                        &boot_info,
                        vfs,
                    );
                    display.flush_all();
                } else {
                    if header_due {
                        terminal.redraw_header(&mut display, screen_w);
                        last_minute = minute;
                    }
                    if let Some(region) = dirty.chips {
                        terminal.redraw_chips(&mut display, region);
                    }
                    if let Some(region) = dirty.menu {
                        terminal.redraw_menu(&mut display, region);
                    }
                    if let Some(region) = dirty.editor {
                        terminal.redraw_editor(&mut display, screen_h, region, cursor_visible);
                    }
                    if let Some(from) = dirty.lines_from {
                        terminal.redraw_history_from(&mut display, screen_h, from);
                    }
                    if dirty.input {
                        terminal.redraw_input_row(&mut display, screen_h, cursor_visible);
                    } else if blink_toggled {
                        terminal.redraw_caret(&mut display, screen_h, cursor_visible);
                    }
                }
                if let Some((x, y, w, h)) = old_pointer {
                    if hide_pointer || moved {
                        display.flush_rect(x, y, w, h);
                    }
                }
                last_blink = cursor_visible;
                if !hide_pointer && (moved || touched) {
                    cursor.draw(&mut display, pointer.x(), pointer.y());
                    drawn_at = Some(position);
                }
            }
        }

        if state == KernelState::Terminal {
            if reboot::take_shutdown_requested() {
                handle_shutdown(vfs);
            }
            if reboot::take_requested() {
                handle_reboot(vfs);
            }
            if utils::timer::ticks_recent() && task::pending() == 0 {
                x86_64::instructions::hlt();
            } else {
                delay_cycles(35_000_000);
            }
        } else {
            delay_cycles(35_000_000);
        }
    }
}
