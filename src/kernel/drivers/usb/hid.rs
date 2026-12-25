use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::kernel::drivers::hid_core::{self, PointerState, ReportSet};
use crate::kernel::drivers::input::{MouseBatch, BUTTON_MASK};
use crate::kernel::drivers::keymap;
use crate::kernel::drivers::keys::{numpad_key, Key, Numpad};
use crate::kernel::drivers::led_state;
use crate::kernel::drivers::usb::descriptor::{
    parse_interfaces, read_config, EndpointDescriptor, InterfaceDescriptor,
};
use crate::kernel::drivers::usb::device::{DeviceKey, UsbDevice, UsbTarget};
use crate::kernel::drivers::usb::host::{UsbHost, INTERRUPT_DRAIN_LIMIT};
use crate::kernel::drivers::usb::protocol::{
    SetupPacket, DESCRIPTOR_HID_REPORT, ENDPOINT_DIR_IN, ENDPOINT_TRANSFER_INTERRUPT,
    REQUEST_GET_IDLE, REQUEST_SET_IDLE, REQUEST_SET_PROTOCOL,
};
use crate::kernel::drivers::usb::Budget;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

const HID_CLASS: u8 = 0x03;
const HID_SUBCLASS_BOOT: u8 = 0x01;
const HID_PROTOCOL_KEYBOARD: u8 = 0x01;
const HID_PROTOCOL_MOUSE: u8 = 0x02;
const HID_PROTOCOL_BOOT: u16 = 0;
const HID_PROTOCOL_REPORT: u16 = 1;

const KEYBOARD_REPORT_BYTES: usize = 8;
const MOUSE_REPORT_BYTES: usize = 3;
const MOUSE_LOG_REPORTS: u8 = 3;
const REPORT_BUFFER_BYTES: usize = 32;
const KEY_SLOTS: usize = 6;
const QUEUE_LIMIT: usize = 32;
const KEY_REPEAT_DELAY_MS: u64 = 500;
const KEY_REPEAT_PERIOD_MS: u64 = 40;
const KEYBOARD_IDLE_UNITS: u16 = 8;

const MODIFIER_CTRL_LEFT: u8 = 0x01;
const MODIFIER_CTRL_RIGHT: u8 = 0x10;
const MODIFIER_SHIFT: u8 = 0x02 | 0x20;
const MODIFIER_ALT: u8 = 0x04 | 0x40;

const USAGE_C: u8 = 0x06;
const USAGE_S: u8 = 0x16;
const USAGE_V: u8 = 0x19;
const USAGE_TAB: u8 = 0x2B;
const USAGE_CAPS_LOCK: u8 = 0x39;
const USAGE_SCROLL_LOCK: u8 = 0x47;
const USAGE_NUM_LOCK: u8 = 0x53;

const LED_REPORT_BYTES: usize = 1;
const MAX_LED_FAILURES: u8 = 3;

struct Keyboard {
    key: DeviceKey,
    host: usize,
    target: UsbTarget,
    interface: u8,
    address: u8,
    vendor_id: u16,
    product_id: u16,
    pipe: u8,
    toggle: bool,
    modifiers: u8,
    keys: [u8; KEY_SLOTS],
    queue: VecDeque<Key>,
    repeat_usage: u8,
    repeat_since: u64,
    repeat_last: u64,
    sent_leds: Option<u8>,
    led_target: Option<u8>,
    led_failures: u8,
    started: bool,
    errored: bool,
    logged: u8,
}

struct Mouse {
    key: DeviceKey,
    host: usize,
    address: u8,
    vendor_id: u16,
    product_id: u16,
    pipe: u8,
    toggle: bool,
    buttons: u8,
    started: bool,
    errored: bool,
    reports: Option<ReportSet>,
    state: PointerState,
    logged: u8,
}

static KEYBOARDS: SpinMutex<Vec<Keyboard>> = SpinMutex::new(Vec::new());
static MICE: SpinMutex<Vec<Mouse>> = SpinMutex::new(Vec::new());

pub fn attached() -> bool {
    !KEYBOARDS.lock().is_empty()
}

pub fn shift_held() -> bool {
    KEYBOARDS
        .lock()
        .iter()
        .any(|keyboard| keyboard.modifiers & MODIFIER_SHIFT != 0)
}

static KEY_REPORTS: AtomicU64 = AtomicU64::new(0);
static MOUSE_REPORTS: AtomicU64 = AtomicU64::new(0);

pub fn counts() -> (usize, usize) {
    (KEYBOARDS.lock().len(), MICE.lock().len())
}

pub fn reports() -> (u64, u64) {
    (
        KEY_REPORTS.load(Ordering::Relaxed),
        MOUSE_REPORTS.load(Ordering::Relaxed),
    )
}

fn knows(key: DeviceKey) -> bool {
    KEYBOARDS.lock().iter().any(|keyboard| keyboard.key == key)
        || MICE.lock().iter().any(|mouse| mouse.key == key)
}

pub fn detach(hosts: &mut [Box<dyn UsbHost>], keys: &[DeviceKey]) {
    if keys.is_empty() {
        return;
    }
    let mut removed: Vec<(usize, u8)> = Vec::new();
    KEYBOARDS.lock().retain(|keyboard| {
        let gone = keys.contains(&keyboard.key);
        if gone {
            removed.push((keyboard.host, keyboard.pipe));
            bootlog::log(&format!(
                "USB: HID keyboard addr {} (vid {:#06x} pid {:#06x}): detached\n",
                keyboard.address, keyboard.vendor_id, keyboard.product_id
            ));
        }
        !gone
    });
    MICE.lock().retain(|mouse| {
        let gone = keys.contains(&mouse.key);
        if gone {
            removed.push((mouse.host, mouse.pipe));
            bootlog::log(&format!(
                "USB: HID mouse addr {} (vid {:#06x} pid {:#06x}): detached\n",
                mouse.address, mouse.vendor_id, mouse.product_id
            ));
        }
        !gone
    });
    for (host_index, pipe) in removed {
        if let Some(host) = hosts.get_mut(host_index) {
            host.close_pipe(pipe);
        }
    }
}

pub fn sync(hosts: &mut [Box<dyn UsbHost>]) -> bool {
    let mut missing: Vec<DeviceKey> = Vec::new();
    {
        let keyboards = KEYBOARDS.lock();
        for keyboard in keyboards.iter() {
            if !present(hosts, keyboard.host, keyboard.key) {
                missing.push(keyboard.key);
            }
        }
        let mice = MICE.lock();
        for mouse in mice.iter() {
            if !present(hosts, mouse.host, mouse.key) {
                missing.push(mouse.key);
            }
        }
    }
    let removed = !missing.is_empty();
    detach(hosts, &missing);
    removed
}

fn present(hosts: &[Box<dyn UsbHost>], host_index: usize, key: DeviceKey) -> bool {
    hosts.get(host_index).map_or(false, |host| {
        let location = host.location();
        host.devices()
            .iter()
            .any(|device| DeviceKey::new(location, device) == key)
    })
}

pub fn probe(hosts: &mut [Box<dyn UsbHost>], budget: Budget, progress: &mut dyn FnMut()) {
    for host_index in 0..hosts.len() {
        let devices: Vec<UsbDevice> = hosts[host_index].devices().to_vec();
        for device in devices {
            if budget.expired() {
                bootlog::log("USB: HID probe budget exhausted\n");
                return;
            }
            attach(hosts, host_index, device);
            progress();
        }
    }
}

pub fn poll(hosts: &mut [Box<dyn UsbHost>]) -> Option<Key> {
    let mut keyboards = KEYBOARDS.lock();
    for keyboard in keyboards.iter_mut() {
        let Some(host) = hosts.get_mut(keyboard.host) else {
            continue;
        };
        keyboard.service(host.as_mut());
    }
    for keyboard in keyboards.iter_mut() {
        if let Some(key) = keyboard.queue.pop_front() {
            return Some(key);
        }
    }
    None
}

pub fn poll_mouse(hosts: &mut [Box<dyn UsbHost>], screen_w: i32, screen_h: i32) -> MouseBatch {
    let mut batch = MouseBatch::new();
    let mut mice = MICE.lock();
    for mouse in mice.iter_mut() {
        let Some(host) = hosts.get_mut(mouse.host) else {
            continue;
        };
        mouse.service(host.as_mut(), &mut batch, screen_w, screen_h);
    }
    batch
}

fn attach(hosts: &mut [Box<dyn UsbHost>], host_index: usize, device: UsbDevice) {
    let key = DeviceKey::new(hosts[host_index].location(), &device);
    if knows(key) {
        return;
    }
    let target = UsbTarget::of(&device);
    let raw = match read_config(hosts[host_index].as_mut(), target) {
        Ok(raw) => raw,
        Err(error) => {
            bootlog::log(&format!(
                "USB: HID at addr {}: configuration descriptor unavailable ({:?})\n",
                device.address, error
            ));
            return;
        }
    };
    let interfaces = parse_interfaces(&raw);
    let descriptor_count = interfaces.len();
    let interface_count = count_interfaces(&interfaces);
    let mut keyboard = None;
    let mut mouse = None;
    let mut hid_interfaces = 0;
    for interface in interfaces {
        if interface.class != HID_CLASS {
            continue;
        }
        hid_interfaces += 1;
        let role = hid_role(&interface);
        let mut take = false;
        let outcome = match role {
            HidRole::Keyboard if keyboard.is_none() => {
                if interface.endpoints.iter().copied().any(keyboard_endpoint) {
                    take = true;
                    "taken"
                } else {
                    "skipped: no interrupt IN endpoint"
                }
            }
            HidRole::Keyboard => "skipped: keyboard already taken",
            HidRole::Mouse if mouse.is_none() => {
                if interface.endpoints.iter().copied().any(mouse_endpoint) {
                    take = true;
                    "taken"
                } else {
                    "skipped: no interrupt IN endpoint"
                }
            }
            HidRole::Mouse => "skipped: mouse already taken",
            HidRole::Boot => "skipped: boot protocol not supported",
            HidRole::NonBoot => "skipped: not supported",
        };
        bootlog::log(&format!(
            "USB: HID at addr {}: iface {} {:#04x}/{:#04x}/{:#04x} {}, {}\n",
            device.address,
            interface.number,
            interface.class,
            interface.subclass,
            interface.protocol,
            role_label(role),
            outcome
        ));
        if take {
            match role {
                HidRole::Keyboard => keyboard = Some(interface),
                HidRole::Mouse => mouse = Some(interface),
                _ => {}
            }
        }
    }
    if hid_interfaces == 0 {
        bootlog::log(&format!(
            "USB: HID at addr {}: {} interface(s), {} descriptor(s), none of class {:#04x}\n",
            device.address, interface_count, descriptor_count, HID_CLASS
        ));
    }

    let host = hosts[host_index].as_mut();
    if let Some(interface) = keyboard {
        attach_keyboard(
            host,
            key,
            host_index,
            target,
            device.address,
            device.vendor_id,
            device.product_id,
            interface,
        );
    }
    if let Some(interface) = mouse {
        attach_mouse(
            host,
            key,
            host_index,
            target,
            device.address,
            device.vendor_id,
            device.product_id,
            interface,
        );
    }
}

fn attach_keyboard(
    host: &mut dyn UsbHost,
    key: DeviceKey,
    host_index: usize,
    target: UsbTarget,
    address: u8,
    vendor_id: u16,
    product_id: u16,
    interface: InterfaceDescriptor,
) {
    let Some(endpoint) = interface
        .endpoints
        .iter()
        .copied()
        .find(|endpoint| keyboard_endpoint(*endpoint))
    else {
        return;
    };
    let setup = SetupPacket::class_out_interface(
        REQUEST_SET_PROTOCOL,
        HID_PROTOCOL_BOOT,
        interface.number as u16,
    );
    if let Err(error) = host.control_write(target, setup) {
        bootlog::log(&format!(
            "USB: HID keyboard at addr {} (vid {:#06x} pid {:#06x}): boot protocol failed: {:?}\n",
            address, vendor_id, product_id, error
        ));
        return;
    }
    let idle = host.control_write(
        target,
        SetupPacket::class_out_interface(
            REQUEST_SET_IDLE,
            KEYBOARD_IDLE_UNITS << 8,
            interface.number as u16,
        ),
    );
    let mut idle_now = [0u8; 1];
    let idle_read = host.control_read(
        target,
        SetupPacket::class_in_interface(REQUEST_GET_IDLE, 0, interface.number as u16, 1),
        &mut idle_now,
    );
    bootlog::log(&format!(
        "USB: HID keyboard at addr {} (vid {:#06x} pid {:#06x}): SET_PROTOCOL=ok, SET_IDLE={} ({} ms), GET_IDLE={}\n",
        address,
        vendor_id,
        product_id,
        setup_result(&idle),
        KEYBOARD_IDLE_UNITS as u32 * 4,
        if idle_read.is_ok() {
            format!("{}", idle_now[0])
        } else {
            "failed".into()
        }
    ));
    let Some(pipe) = host.open_interrupt(
        target,
        endpoint.address,
        endpoint.max_packet,
        endpoint.interval,
    ) else {
        bootlog::log(&format!(
            "USB: HID keyboard at addr {} (vid {:#06x} pid {:#06x}): no free interrupt pipe\n",
            address, vendor_id, product_id
        ));
        return;
    };
    bootlog::log(&format!(
        "USB: HID keyboard at addr {} (vid {:#06x} pid {:#06x}): endpoint {:#04x}, {} byte report, max packet {}, {} ms interval\n",
        address, vendor_id, product_id, endpoint.address, KEYBOARD_REPORT_BYTES, endpoint.max_packet, endpoint.interval
    ));
    let mut keyboard = Keyboard {
        key,
        host: host_index,
        target,
        interface: interface.number,
        address,
        vendor_id,
        product_id,
        pipe,
        toggle: false,
        modifiers: 0,
        keys: [0; KEY_SLOTS],
        queue: VecDeque::new(),
        repeat_usage: 0,
        repeat_since: 0,
        repeat_last: 0,
        sent_leds: None,
        led_target: None,
        led_failures: 0,
        started: false,
        errored: false,
        logged: 0,
    };
    keyboard.sync_leds(host);
    KEYBOARDS.lock().push(keyboard);
}

fn attach_mouse(
    host: &mut dyn UsbHost,
    key: DeviceKey,
    host_index: usize,
    target: UsbTarget,
    address: u8,
    vendor_id: u16,
    product_id: u16,
    interface: InterfaceDescriptor,
) {
    let Some(endpoint) = interface
        .endpoints
        .iter()
        .copied()
        .find(|endpoint| mouse_endpoint(*endpoint))
    else {
        return;
    };
    let reports = read_mouse_descriptor(host, target, &interface);
    let report_bytes = reports
        .as_ref()
        .map(|set| set.max_input_bytes())
        .unwrap_or(MOUSE_REPORT_BYTES);
    let protocol_value = if reports.is_some() {
        HID_PROTOCOL_REPORT
    } else {
        HID_PROTOCOL_BOOT
    };
    let protocol = host.control_write(
        target,
        SetupPacket::class_out_interface(
            REQUEST_SET_PROTOCOL,
            protocol_value,
            interface.number as u16,
        ),
    );
    let idle = host.control_write(
        target,
        SetupPacket::class_out_interface(REQUEST_SET_IDLE, 0, interface.number as u16),
    );
    if let Some(set) = &reports {
        let wheel = set.layouts().iter().any(|layout| layout.wheel.is_some());
        bootlog::log(&format!(
            "USB: HID mouse at addr {} (vid {:#06x} pid {:#06x}): report descriptor ok, {} report(s), {} byte report, wheel {}, SET_PROTOCOL(report)={}, SET_IDLE={}\n",
            address,
            vendor_id,
            product_id,
            set.layouts().len(),
            report_bytes,
            wheel,
            setup_result(&protocol),
            setup_result(&idle)
        ));
    } else {
        bootlog::log(&format!(
            "USB: HID mouse at addr {} (vid {:#06x} pid {:#06x}): SET_PROTOCOL={}, SET_IDLE={}\n",
            address,
            vendor_id,
            product_id,
            setup_result(&protocol),
            setup_result(&idle)
        ));
    }
    let Some(pipe) = host.open_interrupt(
        target,
        endpoint.address,
        endpoint.max_packet,
        endpoint.interval,
    ) else {
        bootlog::log(&format!(
            "USB: HID mouse at addr {} (vid {:#06x} pid {:#06x}): no free interrupt pipe\n",
            address, vendor_id, product_id
        ));
        return;
    };
    bootlog::log(&format!(
        "USB: HID mouse at addr {} (vid {:#06x} pid {:#06x}): endpoint {:#04x}, {} byte report, max packet {}, {} ms interval\n",
        address,
        vendor_id,
        product_id,
        endpoint.address,
        report_bytes,
        endpoint.max_packet,
        endpoint.interval
    ));
    MICE.lock().push(Mouse {
        key,
        host: host_index,
        address,
        vendor_id,
        product_id,
        pipe,
        toggle: false,
        buttons: 0,
        started: false,
        errored: false,
        reports,
        state: PointerState::new(),
        logged: 0,
    });
}

fn read_mouse_descriptor(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    interface: &InterfaceDescriptor,
) -> Option<ReportSet> {
    let requested = interface.report_descriptor_len as usize;
    if requested == 0 || requested > hid_core::MAX_REPORT_DESCRIPTOR {
        bootlog::log(&format!(
            "USB: HID mouse at addr {}: report descriptor length {} unavailable\n",
            target.address, requested
        ));
        return None;
    }
    let length = requested.min(host.max_transfer());
    if length == 0 {
        return None;
    }
    let mut raw = alloc::vec![0u8; length];
    if let Err(error) = host.control_read(
        target,
        SetupPacket::get_descriptor(DESCRIPTOR_HID_REPORT, interface.number, length as u16),
        &mut raw,
    ) {
        bootlog::log(&format!(
            "USB: HID mouse at addr {}: report descriptor read failed ({:?})\n",
            target.address, error
        ));
        return None;
    }
    let reports = hid_core::parse(&raw);
    if !reports.has_pointer() {
        bootlog::log(&format!(
            "USB: HID mouse at addr {}: report descriptor has no pointer\n",
            target.address
        ));
        return None;
    }
    if reports.max_input_bytes() > REPORT_BUFFER_BYTES {
        bootlog::log(&format!(
            "USB: HID mouse at addr {}: report {} bytes exceeds {} byte buffer\n",
            target.address,
            reports.max_input_bytes(),
            REPORT_BUFFER_BYTES
        ));
        return None;
    }
    Some(reports)
}

fn setup_result(result: &Result<(), crate::kernel::drivers::usb::error::UsbError>) -> &'static str {
    if result.is_ok() {
        "ok"
    } else {
        "failed"
    }
}

fn keyboard_endpoint(endpoint: EndpointDescriptor) -> bool {
    endpoint.address & ENDPOINT_DIR_IN != 0
        && endpoint.transfer_type == ENDPOINT_TRANSFER_INTERRUPT
        && endpoint.max_packet >= KEYBOARD_REPORT_BYTES as u16
}

fn mouse_endpoint(endpoint: EndpointDescriptor) -> bool {
    endpoint.address & ENDPOINT_DIR_IN != 0
        && endpoint.transfer_type == ENDPOINT_TRANSFER_INTERRUPT
        && endpoint.max_packet >= MOUSE_REPORT_BYTES as u16
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HidRole {
    Keyboard,
    Mouse,
    Boot,
    NonBoot,
}

fn hid_role(interface: &InterfaceDescriptor) -> HidRole {
    if interface.subclass != HID_SUBCLASS_BOOT {
        return HidRole::NonBoot;
    }
    match interface.protocol {
        HID_PROTOCOL_KEYBOARD => HidRole::Keyboard,
        HID_PROTOCOL_MOUSE => HidRole::Mouse,
        _ => HidRole::Boot,
    }
}

fn role_label(role: HidRole) -> &'static str {
    match role {
        HidRole::Keyboard => "boot keyboard",
        HidRole::Mouse => "boot mouse",
        HidRole::Boot => "boot, unknown protocol",
        HidRole::NonBoot => "non-boot HID",
    }
}

fn count_interfaces(interfaces: &[InterfaceDescriptor]) -> usize {
    let mut count = 0;
    let mut previous = None;
    for interface in interfaces {
        if previous != Some(interface.number) {
            count += 1;
            previous = Some(interface.number);
        }
    }
    count
}

impl Keyboard {
    fn service(&mut self, host: &mut dyn UsbHost) {
        let mut buffer = [0u8; REPORT_BUFFER_BYTES];
        let mut reports = [[0u8; KEYBOARD_REPORT_BYTES]; INTERRUPT_DRAIN_LIMIT];
        let mut count = 0;
        let pipe = self.pipe;
        let toggle = &mut self.toggle;
        let result = host.interrupt_drain(pipe, toggle, &mut buffer, &mut |report| {
            if report.len() < KEYBOARD_REPORT_BYTES {
                return;
            }
            if count < INTERRUPT_DRAIN_LIMIT {
                reports[count].copy_from_slice(&report[..KEYBOARD_REPORT_BYTES]);
                count += 1;
            }
        });
        if let Err(error) = result {
            if !self.errored {
                self.errored = true;
                bootlog::log(&format!(
                    "USB: HID keyboard addr {} (vid {:#06x} pid {:#06x}): drain error {:?}\n",
                    self.address, self.vendor_id, self.product_id, error
                ));
            }
        } else {
            self.errored = false;
        }
        KEY_REPORTS.fetch_add(count as u64, Ordering::Relaxed);
        for report in reports.iter().take(count) {
            self.apply(report);
        }
        self.repeat();
        self.sync_leds(host);
    }

    fn sync_leds(&mut self, host: &mut dyn UsbHost) {
        let want = led_state::usb_byte();
        if self.sent_leds == Some(want) {
            return;
        }
        if self.led_target != Some(want) {
            self.led_target = Some(want);
            self.led_failures = 0;
        }
        if self.led_failures >= MAX_LED_FAILURES {
            return;
        }
        let setup = SetupPacket::set_report(self.interface as u16, LED_REPORT_BYTES as u16);
        match host.control_write_data(self.target, setup, &[want]) {
            Ok(()) => {
                self.sent_leds = Some(want);
                self.led_failures = 0;
                bootlog::log(&format!(
                    "USB: HID keyboard addr {} (vid {:#06x} pid {:#06x}): LEDs {:#04x}\n",
                    self.address, self.vendor_id, self.product_id, want
                ));
            }
            Err(error) => {
                self.led_failures += 1;
                if self.led_failures == MAX_LED_FAILURES {
                    bootlog::log(&format!(
                        "USB: HID keyboard addr {} (vid {:#06x} pid {:#06x}): LEDs {:#04x} not accepted: {:?}\n",
                        self.address, self.vendor_id, self.product_id, want, error
                    ));
                }
            }
        }
    }

    fn apply(&mut self, report: &[u8; KEYBOARD_REPORT_BYTES]) {
        let now = timer::uptime_ms();
        if self.logged < 6 {
            self.logged += 1;
            bootlog::log(&format!(
                "USB: HID report addr {} (vid {:#06x}): {:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x}\n",
                self.address,
                self.vendor_id,
                report[0],
                report[1],
                report[2],
                report[3],
                report[4],
                report[5],
                report[6],
                report[7]
            ));
        }
        let previous = self.modifiers;
        self.modifiers = report[0];
        let alt_shift = report[0] & MODIFIER_ALT != 0 && report[0] & MODIFIER_SHIFT != 0;
        let alt_shift_before = previous & MODIFIER_ALT != 0 && previous & MODIFIER_SHIFT != 0;
        if alt_shift && !alt_shift_before {
            keymap::cycle_layout();
            self.push(Key::Layout);
        }
        let ctrl =
            report[0] & (MODIFIER_CTRL_LEFT | MODIFIER_CTRL_RIGHT) != 0;
        let alt = report[0] & MODIFIER_ALT != 0;
        let mut current = [0u8; KEY_SLOTS];
        current.copy_from_slice(&report[2..KEYBOARD_REPORT_BYTES]);
        if !self.started {
            bootlog::log(&format!(
                "USB: HID keyboard addr {} (vid {:#06x} pid {:#06x}): first report received\n",
                self.address, self.vendor_id, self.product_id
            ));
        }
        for usage in current {
            if usage == 0 || self.keys.contains(&usage) {
                continue;
            }
            let key = if ctrl {
                match usage {
                    USAGE_C => Some(Key::Copy),
                    USAGE_S => Some(Key::Save),
                    USAGE_V => Some(Key::Paste),
                    0x52 => Some(Key::PageUp),
                    0x51 => Some(Key::PageDown),
                    _ => None,
                }
            } else if alt && usage == USAGE_TAB {
                None
            } else {
                match usage {
                    USAGE_CAPS_LOCK => {
                        led_state::toggle_caps();
                        None
                    }
                    USAGE_NUM_LOCK => {
                        led_state::toggle_num();
                        None
                    }
                    USAGE_SCROLL_LOCK => {
                        led_state::toggle_scroll();
                        None
                    }
                    _ => key_for_usage(
                        usage,
                        self.modifiers & MODIFIER_SHIFT != 0,
                        led_state::caps(),
                    ),
                }
            };
            if let Some(key) = key {
                self.push(key);
                self.repeat_usage = usage;
                self.repeat_since = now;
                self.repeat_last = now;
            }
        }
        if self.repeat_usage != 0 && !current.contains(&self.repeat_usage) {
            self.repeat_usage = 0;
        }
        self.started = true;
        self.keys = current;
    }

    fn repeat(&mut self) {
        let usage = self.repeat_usage;
        if usage == 0 || !self.keys.contains(&usage) {
            return;
        }
        let now = timer::uptime_ms();
        if now.saturating_sub(self.repeat_since) < KEY_REPEAT_DELAY_MS
            || now.saturating_sub(self.repeat_last) < KEY_REPEAT_PERIOD_MS
        {
            return;
        }
        self.repeat_last = now;
        if let Some(key) = key_for_usage(
            usage,
            self.modifiers & MODIFIER_SHIFT != 0,
            led_state::caps(),
        ) {
            self.push(key);
        }
    }

    fn push(&mut self, key: Key) {
        if self.queue.len() < QUEUE_LIMIT {
            self.queue.push_back(key);
        }
    }
}

impl Mouse {
    fn service(
        &mut self,
        host: &mut dyn UsbHost,
        batch: &mut MouseBatch,
        screen_w: i32,
        screen_h: i32,
    ) {
        let pipe = self.pipe;
        let address = self.address;
        let vendor_id = self.vendor_id;
        let product_id = self.product_id;
        let started = self.started;
        let before = batch.reports;
        let mut buffer = [0u8; REPORT_BUFFER_BYTES];
        let toggle = &mut self.toggle;
        let buttons = &mut self.buttons;
        let reports = self.reports;
        let mut state = self.state;
        let mut logged = self.logged;
        let result = host.interrupt_drain(pipe, toggle, &mut buffer, &mut |report| {
            if let Some(set) = reports {
                let delta = set.decode(report, screen_w, screen_h, &mut state);
                batch.buttons |= delta.buttons;
                *buttons = state.buttons();
                batch.push_motion(delta.dx, delta.dy, delta.wheel);
            } else if report.len() >= MOUSE_REPORT_BYTES {
                batch.push_boot_report(report);
                *buttons = report[0] & BUTTON_MASK;
            } else {
                return;
            }
            if logged < MOUSE_LOG_REPORTS {
                logged += 1;
                let count = report.len().min(8);
                let mut bytes = alloc::string::String::new();
                for index in 0..count {
                    if index > 0 {
                        bytes.push(' ');
                    }
                    bytes.push_str(&format!("{:02x}", report[index]));
                }
                bootlog::log(&format!(
                    "USB: HID mouse report addr {} ({} byte(s)): {}\n",
                    address,
                    report.len(),
                    bytes
                ));
            }
        });
        self.state = state;
        self.logged = logged;
        if let Err(error) = result {
            if !self.errored {
                self.errored = true;
                bootlog::log(&format!(
                    "USB: HID mouse addr {} (vid {:#06x} pid {:#06x}): drain error {:?}\n",
                    address, vendor_id, product_id, error
                ));
            }
        } else {
            self.errored = false;
        }
        MOUSE_REPORTS.fetch_add((batch.reports - before) as u64, Ordering::Relaxed);
        batch.buttons |= *buttons;
        if !started && batch.reports > before {
            bootlog::log(&format!(
                "USB: HID mouse addr {} (vid {:#06x} pid {:#06x}): first report received\n",
                address, vendor_id, product_id
            ));
            self.started = true;
        }
    }
}

fn numpad_usage(usage: u8) -> Option<Numpad> {
    Some(match usage {
        0x54 => Numpad::Slash,
        0x55 => Numpad::Star,
        0x56 => Numpad::Minus,
        0x57 => Numpad::Plus,
        0x58 => Numpad::Enter,
        0x59 => Numpad::Num1,
        0x5A => Numpad::Num2,
        0x5B => Numpad::Num3,
        0x5C => Numpad::Num4,
        0x5D => Numpad::Num5,
        0x5E => Numpad::Num6,
        0x5F => Numpad::Num7,
        0x60 => Numpad::Num8,
        0x61 => Numpad::Num9,
        0x62 => Numpad::Num0,
        0x63 => Numpad::Dot,
        _ => return None,
    })
}

fn key_for_usage(usage: u8, shift: bool, caps: bool) -> Option<Key> {
    Some(match usage {
        0x28 => Key::Enter,
        0x29 => Key::Escape,
        0x2A => Key::Backspace,
        0x2B => Key::Tab,
        0x54..=0x63 => return numpad_key(numpad_usage(usage)?, led_state::num()),
        0x4F => Key::Right,
        0x50 => Key::Left,
        0x51 => Key::Down,
        0x52 => Key::Up,
        0x4A => Key::Home,
        0x4D => Key::End,
        0x4B => Key::PageUp,
        0x4E => Key::PageDown,
        0x4C => Key::Delete,
        0x44 => Key::F11,
        other => {
            let physical = keymap::hid_physical(other)?;
            Key::Char(keymap::char_for(keymap::layout(), physical, shift, caps))
        }
    })
}
