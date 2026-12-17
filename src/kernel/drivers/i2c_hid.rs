use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, AtomicU8, Ordering};

use crate::kernel::drivers::hid_core::{self, Hidi2cDescriptor, PointerState, ReportSet};
use crate::kernel::drivers::i2c::{self, I2cBus, I2cError};
use crate::kernel::drivers::input::MouseBatch;
use crate::kernel::drivers::pci;
use crate::kernel::utils::acpi;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::{bootlog, timer};

const DESCRIPTOR_REGISTERS: [u16; 4] = [0x0001, 0x0003, 0x0020, 0x0010];
const DESCRIPTOR_BYTES: usize = 30;
const DESCRIPTOR_ATTEMPTS: u8 = 2;
const DESCRIPTOR_RETRY_TICKS: u64 = 1;
const RESET_RESPONSE_BYTES: usize = 2;
const ADDRESS_FIRST: u8 = 0x08;
const ADDRESS_LAST: u8 = 0x77;
const OPCODE_RESET: u8 = 0x01;
const OPCODE_SET_POWER: u8 = 0x08;
const POWER_ON: u8 = 0x00;
const POWER_ON_TICKS: u64 = 6;
const RESET_TIMEOUT_MS: u64 = 1_000;
const RESET_SPINS: u32 = 200;
const REPORT_RETRIES: u8 = 3;
const CONTROLLER_BUDGET_MS: u64 = 700;
const TOTAL_BUDGET_MS: u64 = 5_000;
const INPUT_CACHE_BYTES: usize = 128;
const MAX_INPUT_BYTES: usize = 8_192;
const MAX_FAILURES: u8 = 50;
const MAX_FAILURE_REPORTS: u8 = 3;
const POLL_INTERVAL_MS: u64 = 10;

static DEVICES: SpinMutex<Vec<Device>> = SpinMutex::new(Vec::new());
static PRESENT: AtomicBool = AtomicBool::new(false);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static LAST_POLL_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static BUTTONS: AtomicU8 = AtomicU8::new(0);
static REPORTS: AtomicU64 = AtomicU64::new(0);

struct Device {
    bus: Box<dyn I2cBus>,
    location: (u8, u8, u8),
    address: u8,
    reports: ReportSet,
    buffer: Vec<u8>,
    state: PointerState,
    screen: (i32, i32),
    last_input: [u8; INPUT_CACHE_BYTES],
    last_input_len: usize,
    started: bool,
    truncated: bool,
    failures: u8,
    failure_reports: u8,
    dead: bool,
}

struct Ready {
    reports: ReportSet,
    buffer_len: usize,
}

impl Device {
    fn label(&self) -> (u8, u8, u8) {
        self.location
    }

    fn poll(&mut self) -> MouseBatch {
        let mut batch = MouseBatch::new();
        batch.buttons = self.state.buttons();
        if self.dead {
            return batch;
        }
        if let Err(error) = self.bus.read(self.address, &mut self.buffer) {
            self.failures = self.failures.saturating_add(1);
            if self.failures == 1 && self.failure_reports < MAX_FAILURE_REPORTS {
                self.failure_reports += 1;
                let (bus, device, function) = self.label();
                bootlog::log(&format!(
                    "I2C: {}:{:02X}.{} address {:#04x} input read failed ({:?}, report {} of {})\n",
                    bus, device, function, self.address, error, self.failure_reports, MAX_FAILURE_REPORTS
                ));
            }
            if self.failures >= MAX_FAILURES {
                self.dead = true;
                self.state.reset();
                let (bus, device, function) = self.label();
                bootlog::log(&format!(
                    "I2C: {}:{:02X}.{} address {:#04x} disabled after {} failures\n",
                    bus, device, function, self.address, self.failures
                ));
            }
            return batch;
        }
        self.failures = 0;
        if self.buffer.len() < 2 {
            return batch;
        }
        let length = u16::from_le_bytes([self.buffer[0], self.buffer[1]]) as usize;
        if length <= 2 {
            return batch;
        }
        let total = self.buffer.len();
        if length > total && !self.truncated {
            self.truncated = true;
            let (bus, device, function) = self.label();
            bootlog::log(&format!(
                "I2C: {}:{:02X}.{} address {:#04x} report {} bytes exceeds {}\n",
                bus, device, function, self.address, length, total
            ));
        }
        let payload_len = length.saturating_sub(2).min(total - 2);
        if payload_len == 0 {
            return batch;
        }
        let duplicate = payload_len == self.last_input_len
            && payload_len <= INPUT_CACHE_BYTES
            && self.buffer[2..2 + payload_len] == self.last_input[..payload_len];
        if duplicate {
            return batch;
        }
        if payload_len <= INPUT_CACHE_BYTES {
            self.last_input[..payload_len].copy_from_slice(&self.buffer[2..2 + payload_len]);
            self.last_input_len = payload_len;
        } else {
            self.last_input_len = 0;
        }
        let screen = self.screen;
        let delta = self
            .reports
            .decode(&self.buffer[2..2 + payload_len], screen.0, screen.1, &mut self.state);
        batch.buttons = self.state.buttons();
        if delta.moved {
            batch.push_motion(delta.dx, delta.dy, delta.wheel);
        }
        if !self.started {
            self.started = true;
            let (bus, device, function) = self.label();
            bootlog::log(&format!(
                "I2C: {}:{:02X}.{} address {:#04x} first report ({} byte(s))\n",
                bus, device, function, self.address, payload_len
            ));
        }
        batch
    }

    fn flush(&mut self) {
        self.state.reset();
        self.last_input_len = 0;
    }
}

pub fn init(
    screen_w: i32,
    screen_h: i32,
    acpi_info: &acpi::I2cHidInfo,
    progress: &mut dyn FnMut(),
) -> usize {
    let started = timer::uptime_ms();
    bootlog::log("I2C: scan start\n");
    progress();
    let controllers = pci::find_i2c_controllers(&acpi_info.sources, progress);
    let acpi_candidates = candidate_addresses(&acpi_info.addresses, false);
    let full_candidates = candidate_addresses(&acpi_info.addresses, true);
    bootlog::log(&format!(
        "I2C: init, {} controller(s), {} ACPI candidate(s)\n",
        controllers.len(),
        acpi_candidates.len()
    ));
    progress();
    let overall = timer::deadline_ms(TOTAL_BUDGET_MS);
    let mut devices = probe_controllers(
        &controllers,
        &acpi_candidates,
        &full_candidates,
        false,
        (screen_w, screen_h),
        overall,
        progress,
    );
    if devices.is_empty() && !controllers.is_empty() {
        if acpi_candidates.is_empty() {
            bootlog::log("I2C: no ACPI address candidates, fallback address scan\n");
            devices = probe_controllers(
                &controllers,
                &acpi_candidates,
                &full_candidates,
                true,
                (screen_w, screen_h),
                overall,
                progress,
            );
        } else {
            bootlog::log("I2C: ACPI address candidates did not yield a HID device\n");
        }
    }
    let count = devices.len();
    *DEVICES.lock() = devices;
    COUNT.store(count, Ordering::Relaxed);
    PRESENT.store(count > 0, Ordering::Relaxed);
    let elapsed = timer::uptime_ms().wrapping_sub(started);
    bootlog::log(&format!(
        "I2C: digest | pointer device(s) {}, {} ms\n",
        count, elapsed
    ));
    progress();
    count
}

fn probe_controllers(
    controllers: &[pci::I2cController],
    acpi_candidates: &[u8],
    full_candidates: &[u8],
    full: bool,
    screen: (i32, i32),
    overall: u64,
    progress: &mut dyn FnMut(),
) -> Vec<Device> {
    let mut devices = Vec::new();
    for controller in controllers {
        if timer::timeout_elapsed(overall) {
            bootlog::log("I2C: probe budget exhausted\n");
            break;
        }
        let candidates: &[u8] = if full {
            full_candidates
        } else if !controller.addresses.is_empty() {
            &controller.addresses
        } else {
            acpi_candidates
        };
        if candidates.is_empty() {
            continue;
        }
        let location = (controller.bus, controller.device, controller.function);
        let bus = match i2c::open(controller) {
            Ok(bus) => bus,
            Err(error) => {
                bootlog::log(&format!(
                    "I2C: {}:{:02X}.{} open failed ({:?})\n",
                    location.0, location.1, location.2, error
                ));
                progress();
                continue;
            }
        };
        let deadline = timer::deadline_ms(CONTROLLER_BUDGET_MS).min(overall);
        match probe_controller(bus, location, screen, candidates, deadline) {
            Some(device) => devices.push(device),
            None => bootlog::log(&format!(
                "I2C: {}:{:02X}.{} no HID pointer found\n",
                location.0, location.1, location.2
            )),
        }
        progress();
    }
    devices
}

fn candidate_addresses(acpi_addresses: &[u8], full: bool) -> Vec<u8> {
    let mut candidates = Vec::new();
    for &address in acpi_addresses {
        if (ADDRESS_FIRST..=ADDRESS_LAST).contains(&address) && !candidates.contains(&address) {
            candidates.push(address);
        }
    }
    if full {
        for address in ADDRESS_FIRST..=ADDRESS_LAST {
            if !candidates.contains(&address) {
                candidates.push(address);
            }
        }
    }
    candidates
}

fn probe_controller(
    mut bus: Box<dyn I2cBus>,
    location: (u8, u8, u8),
    screen: (i32, i32),
    candidates: &[u8],
    deadline: u64,
) -> Option<Device> {
    for &address in candidates {
        if timer::timeout_elapsed(deadline) {
            bootlog::log(&format!(
                "I2C: {}:{:02X}.{} probe budget exhausted at address {:#04x}\n",
                location.0, location.1, location.2, address
            ));
            return None;
        }
        let Some((descriptor, register)) =
            locate_descriptor(&mut *bus, location, address, deadline)
        else {
            continue;
        };
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} HID device at {:#04x}, descriptor {:#06x}: bcd {:#06x}, version {:#06x}, vendor {:#06x}, product {:#06x}, report {:#06x}/{} B, input {:#06x}/{} B, output {:#06x}/{} B, command {:#06x}, data {:#06x}\n",
            location.0,
            location.1,
            location.2,
            address,
            register,
            descriptor.version,
            descriptor.version_id,
            descriptor.vendor_id,
            descriptor.product_id,
            descriptor.report_register,
            descriptor.report_length,
            descriptor.input_register,
            descriptor.max_input,
            descriptor.output_register,
            descriptor.max_output,
            descriptor.command_register,
            descriptor.data_register
        ));
        if let Some(ready) = bring_up(&mut *bus, location, address, descriptor, deadline) {
            return Some(Device {
                bus,
                location,
                address,
                reports: ready.reports,
                buffer: alloc::vec![0u8; ready.buffer_len],
                state: PointerState::new(),
                screen,
                last_input: [0u8; INPUT_CACHE_BYTES],
                last_input_len: 0,
                started: false,
                truncated: false,
                failures: 0,
                failure_reports: 0,
                dead: false,
            });
        }
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} bring-up failed, continuing\n",
            location.0, location.1, location.2, address
        ));
    }
    None
}

fn locate_descriptor(
    bus: &mut dyn I2cBus,
    location: (u8, u8, u8),
    address: u8,
    deadline: u64,
) -> Option<(Hidi2cDescriptor, u16)> {
    let mut responded = false;
    let mut first_error: Option<I2cError> = None;
    for register in DESCRIPTOR_REGISTERS {
        if timer::timeout_elapsed(deadline) {
            bootlog::log(&format!(
                "I2C: {}:{:02X}.{} address {:#04x} descriptor budget exhausted at register {:#06x}\n",
                location.0, location.1, location.2, address, register
            ));
            break;
        }
        let raw = match read_register(bus, location, address, register, deadline) {
            Ok(raw) => raw,
            Err(error) => {
                if !responded && error.address_nack() {
                    bootlog::log(&format!(
                        "I2C: {}:{:02X}.{} address {:#04x} not acknowledged\n",
                        location.0, location.1, location.2, address
                    ));
                    return None;
                }
                if first_error.is_none() {
                    first_error = Some(error);
                }
                continue;
            }
        };
        responded = true;
        if u16::from_le_bytes([raw[0], raw[1]]) != DESCRIPTOR_BYTES as u16 {
            continue;
        }
        if let Some(descriptor) = Hidi2cDescriptor::parse(&raw) {
            return Some((descriptor, register));
        }
    }
    if responded {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} responded but no HID descriptor\n",
            location.0, location.1, location.2, address
        ));
    } else if let Some(error) = first_error {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} no descriptor response ({:?})\n",
            location.0, location.1, location.2, address, error
        ));
    }
    None
}

fn read_register(
    bus: &mut dyn I2cBus,
    location: (u8, u8, u8),
    address: u8,
    register: u16,
    deadline: u64,
) -> Result<[u8; DESCRIPTOR_BYTES], I2cError> {
    let frame = [register as u8, (register >> 8) as u8];
    for attempt in 1..=DESCRIPTOR_ATTEMPTS {
        if attempt > 1 && timer::timeout_elapsed(deadline) {
            return Err(I2cError::Timeout);
        }
        let mut raw = [0u8; DESCRIPTOR_BYTES];
        let before = bus.state();
        let outcome = bus.write_read(address, &frame, &mut raw);
        let after = bus.state();
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} register {:#06x} attempt {}/{}: {} -> {}, header {:#06x}, raw {:02x?}\n",
            location.0,
            location.1,
            location.2,
            address,
            register,
            attempt,
            DESCRIPTOR_ATTEMPTS,
            state_label(before),
            state_label(after),
            u16::from_le_bytes([raw[0], raw[1]]),
            &raw[..8]
        ));
        match outcome {
            Ok(()) => return Ok(raw),
            Err(error) => {
                if attempt == DESCRIPTOR_ATTEMPTS {
                    return Err(error);
                }
                delay_ticks(DESCRIPTOR_RETRY_TICKS);
            }
        }
    }
    Err(I2cError::Invalid)
}

fn state_label(state: Option<i2c::I2cState>) -> alloc::string::String {
    match state {
        Some(state) => format!("[{}]", state),
        None => alloc::string::String::from("[unavailable]"),
    }
}

fn bring_up(
    bus: &mut dyn I2cBus,
    location: (u8, u8, u8),
    address: u8,
    descriptor: Hidi2cDescriptor,
    deadline: u64,
) -> Option<Ready> {
    let mut powered = false;
    for attempt in 0..2u8 {
        match command(bus, address, &descriptor, OPCODE_SET_POWER, POWER_ON) {
            Ok(()) => {
                powered = true;
                break;
            }
            Err(error) => {
                if attempt == 0 {
                    delay_ticks(1);
                } else {
                    bootlog::log(&format!(
                        "I2C: {}:{:02X}.{} address {:#04x} power on failed ({:?})\n",
                        location.0, location.1, location.2, address, error
                    ));
                }
            }
        }
    }
    if !powered {
        return None;
    }
    delay_ticks(POWER_ON_TICKS);
    if let Err(error) = command(bus, address, &descriptor, OPCODE_RESET, 0) {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} reset failed ({:?})\n",
            location.0, location.1, location.2, address, error
        ));
        return None;
    }
    wait_reset(bus, location, address, deadline);
    if let Err(error) = command(bus, address, &descriptor, OPCODE_SET_POWER, POWER_ON) {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} wake after reset failed ({:?})\n",
            location.0, location.1, location.2, address, error
        ));
    }
    delay_ticks(1);

    let register = descriptor.report_register;
    let frame = [register as u8, (register >> 8) as u8];
    let mut raw = alloc::vec![0u8; descriptor.report_length as usize];
    let mut read_ok = false;
    for attempt in 0..REPORT_RETRIES {
        match bus.write_read(address, &frame, &mut raw) {
            Ok(()) => {
                read_ok = true;
                break;
            }
            Err(error) => {
                if attempt + 1 == REPORT_RETRIES {
                    bootlog::log(&format!(
                        "I2C: {}:{:02X}.{} address {:#04x} report descriptor read failed ({:?})\n",
                        location.0, location.1, location.2, address, error
                    ));
                } else {
                    delay_ticks(1);
                }
            }
        }
    }
    if !read_ok {
        return None;
    }
    let reports = hid_core::parse(&raw);
    if !reports.has_pointer() {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} report descriptor has no pointer usage\n",
            location.0, location.1, location.2, address
        ));
        return None;
    }
    let buffer_len = (descriptor.max_input as usize).clamp(3, MAX_INPUT_BYTES);
    let needed = 2 + reports.max_input_bytes();
    if needed > buffer_len {
        bootlog::log(&format!(
            "I2C: {}:{:02X}.{} address {:#04x} input register {} B smaller than {} B report, truncating\n",
            location.0, location.1, location.2, address, buffer_len, needed
        ));
    }
    let reports_count = reports.layouts().len();
    let buttons: u16 = reports
        .layouts()
        .iter()
        .map(|layout| layout.button_count as u16)
        .sum();
    let absolute = reports
        .layouts()
        .iter()
        .any(|layout| layout.x.is_some_and(|field| !field.relative));
    bootlog::log(&format!(
        "I2C: {}:{:02X}.{} address {:#04x} pointer ready: {} report(s), {} button(s), {}, input {} B\n",
        location.0,
        location.1,
        location.2,
        address,
        reports_count,
        buttons,
        if absolute { "absolute" } else { "relative" },
        buffer_len
    ));
    Some(Ready {
        reports,
        buffer_len,
    })
}

fn wait_reset(
    bus: &mut dyn I2cBus,
    location: (u8, u8, u8),
    address: u8,
    deadline: u64,
) -> bool {
    let mut buffer = [0u8; RESET_RESPONSE_BYTES];
    let limit = timer::deadline_ms(RESET_TIMEOUT_MS).min(deadline);
    let mut spins = 0u32;
    while !timer::timeout_elapsed(limit) && spins < RESET_SPINS {
        if bus.read(address, &mut buffer).is_ok() && buffer[0] == 0 && buffer[1] == 0 {
            return true;
        }
        spins = spins.saturating_add(1);
        delay_ticks(1);
    }
    bootlog::log(&format!(
        "I2C: {}:{:02X}.{} address {:#04x} reset not acknowledged, continuing\n",
        location.0, location.1, location.2, address
    ));
    false
}

fn command(
    bus: &mut dyn I2cBus,
    address: u8,
    descriptor: &Hidi2cDescriptor,
    opcode: u8,
    param: u8,
) -> Result<(), i2c::I2cError> {
    let register = descriptor.command_register;
    let frame = [
        register as u8,
        (register >> 8) as u8,
        opcode,
        param,
    ];
    bus.write(address, &frame)
}

fn delay_ticks(count: u64) {
    timer::delay_ms(count.saturating_mul(1000 / timer::TICK_HZ));
}

pub fn poll() -> MouseBatch {
    if !PRESENT.load(Ordering::Relaxed) {
        return MouseBatch::new();
    }
    let now = timer::uptime_ms();
    let last = LAST_POLL_MS.load(Ordering::Relaxed);
    if last != u64::MAX && now.saturating_sub(last) < POLL_INTERVAL_MS {
        let mut batch = MouseBatch::new();
        batch.buttons = BUTTONS.load(Ordering::Relaxed);
        return batch;
    }
    LAST_POLL_MS.store(now, Ordering::Relaxed);
    let mut batch = MouseBatch::new();
    {
        let mut devices = DEVICES.lock();
        for device in devices.iter_mut() {
            batch.absorb(device.poll());
        }
    }
    BUTTONS.store(batch.buttons, Ordering::Relaxed);
    if batch.reports > 0 {
        REPORTS.fetch_add(batch.reports as u64, Ordering::Relaxed);
    }
    batch
}

pub fn flush() {
    for device in DEVICES.lock().iter_mut() {
        device.flush();
    }
    BUTTONS.store(0, Ordering::Relaxed);
    LAST_POLL_MS.store(u64::MAX, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

pub fn count() -> usize {
    COUNT.load(Ordering::Relaxed)
}

pub fn log_state() {
    if !enabled() {
        return;
    }
    bootlog::log(&format!(
        "I2C: input: pointer(s) {}, reports {}\n",
        count(),
        reports()
    ));
}

fn reports() -> u64 {
    REPORTS.load(Ordering::Relaxed)
}
