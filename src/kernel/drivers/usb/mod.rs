pub mod descriptor;
pub mod device;
pub mod diagnostics;
pub mod dma;
pub mod enumerate;
pub mod error;
pub mod events;
pub mod hcd_ehci;
pub mod hcd_ohci;
pub mod hcd_uhci;
pub mod hcd_xhci;
pub mod hid;
pub mod host;
pub mod hotplug;
pub mod hub;
pub mod msc;
pub mod ohci_desc;
pub mod ohci_regs;
pub mod pool;
pub mod protocol;
pub mod regs;
pub mod trace;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::kernel::drivers::input::MouseBatch;
use crate::kernel::drivers::keys::Key;
use crate::kernel::drivers::pci::{read_config_u32, UsbController, UsbKind};
use crate::kernel::drivers::usb::device::UsbDevice;
use crate::kernel::drivers::usb::host::{PortLocation, UsbHost};
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::buildinfo;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

static HOSTS: SpinMutex<Vec<Box<dyn UsbHost>>> = SpinMutex::new(Vec::new());
static LAST_POLL_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_HOTPLUG_MS: AtomicU64 = AtomicU64::new(0);
static KEY_CALLS: AtomicU64 = AtomicU64::new(0);
static KEY_POLLS: AtomicU64 = AtomicU64::new(0);
static MOUSE_CALLS: AtomicU64 = AtomicU64::new(0);
static MOUSE_POLLS: AtomicU64 = AtomicU64::new(0);

const KEY_POLL_INTERVAL_MS: u64 = 10;
const HOST_SCAN_BUDGET_MS: u64 = 2_000;
const HOTPLUG_CONTROL_MS: u64 = 300;
const HID_BUDGET_MS: u64 = 2_000;
const STORAGE_BUDGET_MS: u64 = 5_000;
const STORAGE_TRANSFER_MS: u64 = 300;
const STORAGE_PROBE_BUDGET_MS: u64 = 1_200;
const STORAGE_PROBE_TRANSFER_MS: u64 = 300;
const STORAGE_PROBE_CONTROL_MS: u64 = 300;
const RESCAN_DELAY_MS: u64 = 300;
const HOTPLUG_INTERVAL_MS: u64 = 500;

#[derive(Clone, Copy)]
pub struct Budget {
    deadline: u64,
    transfer_cap_ms: Option<u64>,
    control_cap_ms: Option<u64>,
}

impl Budget {
    pub fn after(ms: u64) -> Self {
        Self {
            deadline: timer::deadline_ms(ms.max(1)),
            transfer_cap_ms: None,
            control_cap_ms: None,
        }
    }

    pub fn sliced(&self, ms: u64) -> Self {
        Self {
            deadline: self.deadline,
            transfer_cap_ms: Some(ms.max(1)),
            control_cap_ms: self.control_cap_ms,
        }
    }

    pub fn control_sliced(&self, ms: u64) -> Self {
        Self {
            deadline: self.deadline,
            transfer_cap_ms: self.transfer_cap_ms,
            control_cap_ms: Some(ms.max(1)),
        }
    }

    pub fn relaxed(&self) -> Self {
        Self {
            deadline: self.deadline,
            transfer_cap_ms: None,
            control_cap_ms: None,
        }
    }

    pub fn expired(&self) -> bool {
        timer::timeout_elapsed(self.deadline)
    }

    pub fn remaining_ms(&self) -> u64 {
        timer::remaining_ms(self.deadline)
    }

    pub fn transfer_timeout_ms(&self, floor_ms: u64, ceiling_ms: u64) -> u64 {
        let ceiling = self
            .transfer_cap_ms
            .map_or(ceiling_ms, |cap| cap.min(ceiling_ms));
        self.remaining_ms().clamp(floor_ms.min(ceiling), ceiling)
    }

    pub fn control_timeout_ms(&self, ceiling_ms: u64) -> u64 {
        let ceiling = self
            .control_cap_ms
            .map_or(ceiling_ms, |cap| cap.min(ceiling_ms));
        self.remaining_ms().max(1).min(ceiling)
    }
}

fn probe_hid(hosts: &mut [Box<dyn UsbHost>], progress: &mut dyn FnMut()) {
    hid::probe(hosts, Budget::after(HID_BUDGET_MS), progress);
}

fn probe_storage(hosts: &mut [Box<dyn UsbHost>], progress: &mut dyn FnMut()) {
    let budget = Budget::after(STORAGE_BUDGET_MS);
    for host in hosts.iter_mut() {
        host.set_budget(budget.sliced(STORAGE_TRANSFER_MS));
    }
    msc::probe(hosts, budget, progress);
    for host in hosts.iter_mut() {
        host.set_budget(budget.relaxed());
    }
}

pub fn probe_storage_at(
    hosts: &mut [Box<dyn UsbHost>],
    host_index: usize,
    location: PortLocation,
) -> msc::AttachOutcome {
    let budget = Budget::after(STORAGE_PROBE_BUDGET_MS);
    if let Some(host) = hosts.get_mut(host_index) {
        host.set_budget(
            budget
                .sliced(STORAGE_PROBE_TRANSFER_MS)
                .control_sliced(STORAGE_PROBE_CONTROL_MS),
        );
    }
    let outcome = msc::attach_location(hosts, host_index, location, budget);
    if let Some(host) = hosts.get_mut(host_index) {
        host.set_budget(budget.relaxed());
    }
    outcome
}

fn scan_hosts(hosts: &mut [Box<dyn UsbHost>], progress: &mut dyn FnMut()) {
    for host in hosts.iter_mut() {
        let budget = Budget::after(HOST_SCAN_BUDGET_MS);
        host.set_budget(budget);
        hub::scan(host.as_mut(), budget, progress);
        progress();
    }
}

pub fn delay_ms(ms: u64) {
    if ms == 0 {
        return;
    }
    block_on(wait_until(ms, || None::<bool>));
}

fn log_device(host: &dyn UsbHost, device: &UsbDevice) {
    let via = match device.route {
        Some(route) => format!(", via hub {} port {}", route.hub_address, route.hub_port),
        None => String::new(),
    };
    let (bus, device_number, function) = host.location();
    bootlog::log(&format!(
        "USB: {} {:02x}:{:02x}.{} device addr {}: {}-speed, vid {:#06x} pid {:#06x} class {:#04x}, max packet {}, config {} with {} interface(s){}\n",
        host.name(),
        bus,
        device_number,
        function,
        device.address,
        device.speed.name(),
        device.vendor_id,
        device.product_id,
        device.device_class,
        device.max_packet_size0,
        device.config_value,
        device.num_interfaces,
        via
    ));
}

fn log_digests() {
    let hosts = HOSTS.lock();
    for host in hosts.iter() {
        let (bus, device, function) = host.location();
        let summary = host.summary();
        if summary.is_empty() {
            bootlog::log(&format!(
                "USB: digest {} {:02x}:{:02x}.{} | {} device(s)\n",
                host.name(),
                bus,
                device,
                function,
                host.devices().len()
            ));
        } else {
            bootlog::log(&format!(
                "USB: digest {} {:02x}:{:02x}.{} | {} | {} device(s)\n",
                host.name(),
                bus,
                device,
                function,
                summary,
                host.devices().len()
            ));
        }
    }
    drop(hosts);
    let (keyboards, mice) = hid::counts();
    bootlog::log(&format!(
        "USB: digest input | keyboard {}, mouse {}\n",
        keyboards, mice
    ));
}

pub fn poll_key() -> Option<Key> {
    KEY_CALLS.fetch_add(1, Ordering::Relaxed);
    let now = timer::uptime_ms();
    let last = LAST_POLL_MS.load(Ordering::Relaxed);
    if last != u64::MAX && now.saturating_sub(last) < KEY_POLL_INTERVAL_MS {
        return None;
    }
    LAST_POLL_MS.store(now, Ordering::Relaxed);
    KEY_POLLS.fetch_add(1, Ordering::Relaxed);
    let Some(mut hosts) = HOSTS.try_lock() else {
        return None;
    };
    let key = hid::poll(&mut hosts);
    drop(hosts);
    if let Some(key) = key {
        note_usb_key(key, now);
    }
    key
}

fn note_usb_key(key: Key, now: u64) {
    static SEEN: AtomicU32 = AtomicU32::new(0);
    let count = SEEN.fetch_add(1, Ordering::Relaxed);
    if count < 16 {
        bootlog::log(&format!(
            "USB: key {} {} at {} ms\n",
            count + 1,
            key_name(key),
            now
        ));
    }
}

fn key_name(key: Key) -> &'static str {
    match key {
        Key::Char(_) => "char",
        Key::Backspace => "backspace",
        Key::Enter => "enter",
        Key::Up => "up",
        Key::Down => "down",
        Key::Left => "left",
        Key::Right => "right",
        Key::Home => "home",
        Key::End => "end",
        Key::PageUp => "page-up",
        Key::PageDown => "page-down",
        Key::Delete => "delete",
        Key::Escape => "escape",
        Key::Tab => "tab",
        Key::Save => "save",
        Key::Layout => "layout",
        Key::Copy => "copy",
        Key::Paste => "paste",
        Key::F11 => "f11",
    }
}

pub fn poll_mouse(screen_w: i32, screen_h: i32) -> MouseBatch {
    MOUSE_CALLS.fetch_add(1, Ordering::Relaxed);
    let Some(mut hosts) = HOSTS.try_lock() else {
        return MouseBatch::new();
    };
    let batch = hid::poll_mouse(&mut hosts, screen_w, screen_h);
    drop(hosts);
    MOUSE_POLLS.fetch_add(1, Ordering::Relaxed);
    batch
}

pub fn keyboard_ready() -> bool {
    hid::attached()
}

pub struct DashboardStats {
    pub controllers: Vec<&'static str>,
    pub devices: usize,
    pub keyboards: usize,
    pub mice: usize,
    pub hubs: usize,
}

pub fn dashboard_stats() -> DashboardStats {
    let hosts = HOSTS.lock();
    let mut controllers: Vec<&'static str> = Vec::new();
    let mut devices = 0usize;
    let mut hubs = 0usize;
    for host in hosts.iter() {
        let name = host.name();
        if !controllers.contains(&name) {
            controllers.push(name);
        }
        devices += host.devices().len();
        hubs += host
            .devices()
            .iter()
            .filter(|device| device.device_class == 0x09)
            .count();
    }
    drop(hosts);
    let (keyboards, mice) = hid::counts();
    DashboardStats {
        controllers,
        devices,
        keyboards,
        mice,
        hubs,
    }
}

pub fn poll_hotplug() -> bool {
    let now = timer::uptime_ms();
    let last = LAST_HOTPLUG_MS.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < HOTPLUG_INTERVAL_MS {
        return false;
    }
    LAST_HOTPLUG_MS.store(now, Ordering::Relaxed);
    hotplug::poll(&mut HOSTS.lock())
}

pub fn log_interrupt_state() {
    let hosts = HOSTS.lock();
    for host in hosts.iter() {
        host.log_interrupt_state();
    }
    let (keyboards, mice) = hid::counts();
    let (key_reports, mouse_reports) = hid::reports();
    bootlog::log(&format!(
        "USB: input: key calls {}, polls {}, reports {}, mouse calls {}, polls {}, reports {}, keyboards {}, mice {}, ticks {}, uptime {} ms\n",
        KEY_CALLS.load(Ordering::Relaxed),
        KEY_POLLS.load(Ordering::Relaxed),
        key_reports,
        MOUSE_CALLS.load(Ordering::Relaxed),
        MOUSE_POLLS.load(Ordering::Relaxed),
        mouse_reports,
        keyboards,
        mice,
        timer::ticks(),
        timer::uptime_ms()
    ));
}

pub fn shift_held() -> bool {
    if !hid::attached() {
        return false;
    }
    let _ = poll_key();
    hid::shift_held()
}

fn is_companion_controller(kind: UsbKind) -> bool {
    matches!(kind, UsbKind::Uhci | UsbKind::Ohci)
}

fn log_stage(name: &str, started: u64) {
    bootlog::log(&format!(
        "USB: {} at {} ms\n",
        name,
        timer::uptime_ms().wrapping_sub(started)
    ));
}

fn log_pci_config(controller: &UsbController) {
    let mut offset: u16 = 0x40;
    while offset < 0x100 {
        let start = offset;
        let mut line = String::new();
        for _ in 0..8 {
            line.push_str(&format!(
                " {:08x}",
                read_config_u32(
                    controller.bus,
                    controller.device,
                    controller.function,
                    offset as u8
                )
            ));
            offset += 4;
        }
        bootlog::log(&format!(
            "USB: {} {:02x}:{:02x}.{} config {:02x}:{}\n",
            controller.kind.name(),
            controller.bus,
            controller.device,
            controller.function,
            start,
            line
        ));
    }
}

pub fn init(controllers: &[UsbController], progress: &mut dyn FnMut()) {
    bootlog::log(&format!(
        "USB: init start, build {}, {} controller(s)\n",
        buildinfo::STAMP,
        controllers.len()
    ));
    let started = timer::uptime_ms();
    let mut hosts: Vec<Box<dyn UsbHost>> = Vec::with_capacity(controllers.len());
    let ordered = controllers
        .iter()
        .filter(|controller| !is_companion_controller(controller.kind))
        .chain(
            controllers
                .iter()
                .filter(|controller| is_companion_controller(controller.kind)),
        );
    for controller in ordered {
        if matches!(controller.kind, UsbKind::Ehci | UsbKind::Xhci) {
            log_pci_config(controller);
        }
        let budget = Budget::after(HOST_SCAN_BUDGET_MS);
        let host: Option<Box<dyn UsbHost>> = match controller.kind {
            UsbKind::Uhci => hcd_uhci::init(controller, budget, &mut *progress)
                .map(|host| Box::new(host) as Box<dyn UsbHost>),
            UsbKind::Ohci => hcd_ohci::init(controller, budget, &mut *progress)
                .map(|host| Box::new(host) as Box<dyn UsbHost>),
            UsbKind::Ehci => hcd_ehci::init(controller, budget, &mut *progress)
                .map(|host| Box::new(host) as Box<dyn UsbHost>),
            UsbKind::Xhci => hcd_xhci::init(controller, budget, &mut *progress)
                .map(|host| Box::new(host) as Box<dyn UsbHost>),
        };
        if let Some(host) = host {
            hosts.push(host);
        } else {
            bootlog::log(&format!(
                "USB: {} {}:{:02X}.{} init failed\n",
                controller.kind.name(),
                controller.bus,
                controller.device,
                controller.function
            ));
        }
        progress();
    }
    log_stage("controllers ready", started);
    progress();

    let handovers: usize = hosts
        .iter()
        .map(|host| host.companion_handovers())
        .sum();
    if handovers > 0 {
        bootlog::log(&format!(
            "USB: {} companion handover(s), rescanning ports\n",
            handovers
        ));
    }
    for host in hosts.iter_mut() {
        if handovers > 0 || host.is_companion() {
            host.set_budget(Budget::after(HOST_SCAN_BUDGET_MS));
            host.rescan_ports(progress);
        }
    }

    scan_hosts(&mut hosts, progress);
    log_stage("hub scan done", started);
    progress();

    if !hosts.is_empty() {
        delay_ms(RESCAN_DELAY_MS);
        for host in hosts.iter_mut() {
            host.set_budget(Budget::after(HOST_SCAN_BUDGET_MS));
            host.rescan_ports(progress);
        }
        scan_hosts(&mut hosts, progress);
        log_stage("hub rescan done", started);
        progress();
    }

    let host_count = hosts.len();
    let device_count: usize = hosts.iter().map(|host| host.devices().len()).sum();
    HOSTS.lock().extend(hosts);
    probe_hid(&mut HOSTS.lock(), progress);
    log_stage("hid probe done", started);
    progress();
    probe_storage(&mut HOSTS.lock(), progress);
    log_stage("storage probe done", started);
    progress();
    log_digests();
    bootlog::log(&format!(
        "USB: init done, {} host(s), {} device(s) in {} ms\n",
        host_count,
        device_count,
        timer::uptime_ms().wrapping_sub(started)
    ));
    progress();
}
