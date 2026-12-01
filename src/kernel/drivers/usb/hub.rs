use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::device::{DeviceSpeed, HubRoute, TtRoute, UsbDevice, UsbTarget};
use crate::kernel::drivers::usb::enumerate::enumerate;
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::{PortEvent, PortLocation, UsbHost};
use crate::kernel::drivers::usb::protocol::{
    SetupPacket, DESCRIPTOR_HUB, REQUEST_CLEAR_FEATURE, REQUEST_GET_DESCRIPTOR, REQUEST_GET_STATUS,
    REQUEST_SET_FEATURE,
};
use crate::kernel::drivers::usb::Budget;
use crate::kernel::utils::bootlog;

const HUB_CLASS: u8 = 0x09;
const MAX_HUB_DEPTH: u8 = 6;

const HUB_DESCRIPTOR_REQUEST: usize = 9;
const HUB_DESCRIPTOR_MIN: usize = 7;
const HUB_DESCRIPTOR_NPORTS: usize = 2;
const HUB_DESCRIPTOR_CHARACTERISTICS: usize = 3;
const HUB_DESCRIPTOR_POWER_ON_DELAY: usize = 5;

const HUB_CHARACTERISTICS_POWER_MASK: u16 = 0x0003;
const HUB_CHARACTERISTICS_NONE: u16 = 0x0002;

const HUB_FEATURE_PORT_RESET: u16 = 4;
const HUB_FEATURE_PORT_POWER: u16 = 8;
const HUB_FEATURE_CHANGE_BASE: u16 = 16;

const PORT_STATUS_CONNECTION: u16 = 1 << 0;
const PORT_STATUS_ENABLE: u16 = 1 << 1;
const PORT_STATUS_SUSPEND: u16 = 1 << 2;
const PORT_STATUS_OVER_CURRENT: u16 = 1 << 3;
const PORT_STATUS_RESET: u16 = 1 << 4;
const PORT_STATUS_POWER: u16 = 1 << 8;
const PORT_STATUS_LOW_SPEED: u16 = 1 << 9;
const PORT_STATUS_HIGH_SPEED: u16 = 1 << 10;

const PORT_CHANGE_ALL: u16 = PORT_STATUS_CONNECTION
    | PORT_STATUS_ENABLE
    | PORT_STATUS_SUSPEND
    | PORT_STATUS_OVER_CURRENT
    | PORT_STATUS_RESET;

const PORT_STATUS_SIZE: usize = 4;

const PORT_RESET_HOLD_MS: u64 = 50;
const PORT_RESET_POLL_MS: u64 = 10;
const PORT_RESET_TIMEOUT_MS: u64 = 500;
const PORT_SETTLE_MS: u64 = 10;

struct HubInfo {
    ports: u8,
    power_on_delay_ms: u64,
    power_switching: bool,
}

impl HubInfo {
    fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < HUB_DESCRIPTOR_MIN
            || (data[0] as usize) < HUB_DESCRIPTOR_MIN
            || data[1] != DESCRIPTOR_HUB
        {
            return None;
        }
        let ports = data[HUB_DESCRIPTOR_NPORTS];
        if ports == 0 {
            return None;
        }
        let characteristics = u16::from_le_bytes([
            data[HUB_DESCRIPTOR_CHARACTERISTICS],
            data[HUB_DESCRIPTOR_CHARACTERISTICS + 1],
        ]);
        Some(Self {
            ports,
            power_on_delay_ms: data[HUB_DESCRIPTOR_POWER_ON_DELAY] as u64 * 2,
            power_switching: characteristics & HUB_CHARACTERISTICS_POWER_MASK
                < HUB_CHARACTERISTICS_NONE,
        })
    }
}

#[derive(Clone, Copy)]
struct PortStatus {
    current: u16,
    change: u16,
}

impl PortStatus {
    fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < PORT_STATUS_SIZE {
            return None;
        }
        Some(Self {
            current: u16::from_le_bytes([data[0], data[1]]),
            change: u16::from_le_bytes([data[2], data[3]]),
        })
    }

    fn connected(self) -> bool {
        self.current & PORT_STATUS_CONNECTION != 0
    }

    fn enabled(self) -> bool {
        self.current & PORT_STATUS_ENABLE != 0
    }

    fn powered(self) -> bool {
        self.current & PORT_STATUS_POWER != 0
    }

    fn resetting(self) -> bool {
        self.current & PORT_STATUS_RESET != 0
    }

    fn speed(self) -> DeviceSpeed {
        if self.current & PORT_STATUS_HIGH_SPEED != 0 {
            DeviceSpeed::High
        } else if self.current & PORT_STATUS_LOW_SPEED != 0 {
            DeviceSpeed::Low
        } else {
            DeviceSpeed::Full
        }
    }

    fn describe(self) -> String {
        let mut flags: Vec<&str> = Vec::new();
        if self.connected() {
            flags.push("connected");
        }
        if self.enabled() {
            flags.push("enabled");
        }
        if self.powered() {
            flags.push("powered");
        }
        if self.resetting() {
            flags.push("resetting");
        }
        if self.current & PORT_STATUS_SUSPEND != 0 {
            flags.push("suspended");
        }
        if self.current & PORT_STATUS_OVER_CURRENT != 0 {
            flags.push("over-current");
        }
        flags.push(self.speed().name());
        flags.join(", ")
    }
}

pub fn scan(host: &mut dyn UsbHost, budget: Budget, progress: &mut dyn FnMut()) {
    run(host, budget, progress, true);
}

pub fn rescan(host: &mut dyn UsbHost, budget: Budget, progress: &mut dyn FnMut()) {
    run(host, budget, progress, false);
}

pub fn poll(host: &mut dyn UsbHost, visit: &mut dyn FnMut(PortEvent)) {
    let hubs: Vec<UsbDevice> = host
        .devices()
        .iter()
        .copied()
        .filter(|device| device.device_class == HUB_CLASS)
        .collect();
    for hub in hubs {
        if !host.root_port_connected(hub.root_port) {
            continue;
        }
        let target = UsbTarget::of(&hub);
        let info = match read_hub_descriptor(host, target) {
            Ok(info) => info,
            Err(_) => continue,
        };
        let base = PortLocation {
            root_port: hub.root_port,
            path: hub.path(),
        };
        for port in 1..=info.ports {
            let status = match read_port_status(host, target, port) {
                Ok(status) => status,
                Err(_) => continue,
            };
            if status.change & PORT_STATUS_CONNECTION == 0 {
                continue;
            }
            let location = base.child(port);
            let connected = status.connected();
            if clear_port_changes(host, target, port, PORT_STATUS_CONNECTION).is_err() {
                continue;
            }
            if connected {
                let known = host.devices().iter().any(|device| {
                    device.route.map_or(false, |route| {
                        route.hub_address == hub.address && route.hub_port == port
                    })
                });
                if !known {
                    visit(PortEvent::Attached { location });
                }
            } else {
                visit(PortEvent::Removed { location });
            }
        }
    }
}

fn run(
    host: &mut dyn UsbHost,
    budget: Budget,
    progress: &mut dyn FnMut(),
    verbose: bool,
) {
    let mut queue: Vec<(u8, u8)> = host
        .devices()
        .iter()
        .filter(|device| device.device_class == HUB_CLASS)
        .map(|device| (device.address, 0))
        .collect();
    let mut cursor = 0;
    while cursor < queue.len() {
        if budget.expired() {
            bootlog::log(&format!(
                "USB: hub scan budget exhausted, {} hub(s) not scanned\n",
                queue.len() - cursor
            ));
            return;
        }
        let (address, depth) = queue[cursor];
        cursor += 1;
        let Some(hub) = host
            .devices()
            .iter()
            .find(|device| device.address == address)
            .copied()
        else {
            continue;
        };
        if depth >= MAX_HUB_DEPTH {
            bootlog::log(&format!(
                "USB: hub addr {}: nesting limit of {} hub levels reached, ports not scanned\n",
                address, MAX_HUB_DEPTH
            ));
            continue;
        }
        scan_hub(
            host,
            hub,
            depth + 1,
            &mut queue,
            budget,
            progress,
            verbose,
        );
    }
}

fn scan_hub(
    host: &mut dyn UsbHost,
    hub: UsbDevice,
    child_depth: u8,
    queue: &mut Vec<(u8, u8)>,
    budget: Budget,
    progress: &mut dyn FnMut(),
    verbose: bool,
) {
    let target = UsbTarget::of(&hub);
    let info = match read_hub_descriptor(host, target) {
        Ok(info) => info,
        Err(error) => {
            bootlog::log(&format!(
                "USB: hub addr {}: descriptor read failed: {:?}\n",
                hub.address, error
            ));
            return;
        }
    };
    if verbose {
        bootlog::log(&format!(
            "USB: hub addr {}: {} port(s), {} ms power-on delay\n",
            hub.address, info.ports, info.power_on_delay_ms
        ));
    }

    power_ports(host, target, hub.address, &info);
    let mut attached = false;
    let mut trace = String::new();
    for port in 1..=info.ports {
        attached |= scan_port(host, target, hub, &info, port, child_depth, queue, &mut trace, budget);
        progress();
    }
    if !verbose {
        return;
    }
    bootlog::log(&format!(
        "USB: hub addr {}: port status{}\n",
        hub.address, trace
    ));
    if !attached {
        bootlog::log(&format!(
            "USB: hub addr {}: no devices on {} port(s)\n",
            hub.address, info.ports
        ));
    }
}

fn power_ports(host: &mut dyn UsbHost, target: UsbTarget, address: u8, info: &HubInfo) {
    if !info.power_switching {
        return;
    }
    for port in 1..=info.ports {
        let setup =
            SetupPacket::class_out_other(REQUEST_SET_FEATURE, HUB_FEATURE_PORT_POWER, port as u16);
        if let Err(error) = host.control_write(target, setup) {
            log_port_error(address, port, "power on", error);
        }
    }
    delay_ms(info.power_on_delay_ms);
}

fn scan_port(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    hub: UsbDevice,
    info: &HubInfo,
    port: u8,
    child_depth: u8,
    queue: &mut Vec<(u8, u8)>,
    trace: &mut String,
    budget: Budget,
) -> bool {
    if budget.expired() {
        trace.push_str(" budget");
        return false;
    }
    let attached = host.devices().iter().any(|device| {
        device.route.map_or(false, |route| {
            route.hub_address == hub.address && route.hub_port == port
        })
    });
    if attached {
        trace.push_str(" attached");
        return true;
    }
    let Some(mut status) = read_status_or_log(host, target, hub.address, port) else {
        trace.push_str(" err");
        return false;
    };
    trace.push_str(&format!(" {:#06x}/{:#06x}", status.current, status.change));
    if !status.powered() && info.power_switching {
        if let Err(error) = power_port(host, target, port) {
            log_port_error(hub.address, port, "power on", error);
            return false;
        }
        delay_ms(info.power_on_delay_ms);
        let Some(updated) = read_status_or_log(host, target, hub.address, port) else {
            return false;
        };
        status = updated;
    }
    if !status.connected() {
        return false;
    }
    bootlog::log(&format!(
        "USB: hub addr {} port {}: {} (status {:#06x})\n",
        hub.address,
        port,
        status.describe(),
        status.current
    ));
    if let Err(error) = clear_port_changes(host, target, port, PORT_CHANGE_ALL) {
        log_port_error(hub.address, port, "change clear", error);
        return true;
    }

    let status = match reset_port(host, target, port) {
        Ok(status) => status,
        Err(error) => {
            log_port_error(hub.address, port, "reset", error);
            return true;
        }
    };
    if !status.connected() {
        bootlog::log(&format!(
            "USB: hub addr {} port {}: device left during reset\n",
            hub.address, port
        ));
        return true;
    }
    if !status.enabled() {
        bootlog::log(&format!(
            "USB: hub addr {} port {}: port not enabled after reset, status {:#06x}\n",
            hub.address, port, status.current
        ));
        return true;
    }

    let speed = status.speed();
    let tt = if speed == DeviceSpeed::High {
        None
    } else if hub.speed == DeviceSpeed::High {
        Some(TtRoute {
            hub_address: hub.address,
            port,
        })
    } else {
        hub.route.and_then(|route| route.tt)
    };
    let path = hub
        .route
        .map(|route| route.path)
        .unwrap_or_default()
        .child(port);
    let route = HubRoute {
        hub_address: hub.address,
        hub_port: port,
        tt,
        path,
    };
    if route.needs_split(speed) && !host.supports_split() {
        bootlog::log(&format!(
            "USB: hub addr {} port {}: {}-speed device behind high-speed hub needs split transactions, unsupported\n",
            hub.address,
            port,
            speed.name()
        ));
        return true;
    }
    bootlog::log(&format!(
        "USB: hub addr {} port {}: {}-speed device connected\n",
        hub.address,
        port,
        speed.name()
    ));
    match enumerate(host, speed, Some(route), hub.root_port) {
        Ok(device) => {
            if device.device_class == HUB_CLASS {
                queue.push((device.address, child_depth));
            }
        }
        Err(error) => log_port_error(hub.address, port, "enumeration", error),
    }
    true
}

fn log_port_error(address: u8, port: u8, action: &str, error: UsbError) {
    bootlog::log(&format!(
        "USB: hub addr {} port {}: {} failed: {:?}\n",
        address, port, action, error
    ));
}

fn read_status_or_log(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    address: u8,
    port: u8,
) -> Option<PortStatus> {
    match read_port_status(host, target, port) {
        Ok(status) => Some(status),
        Err(error) => {
            log_port_error(address, port, "status read", error);
            None
        }
    }
}

fn read_hub_descriptor(host: &mut dyn UsbHost, target: UsbTarget) -> Result<HubInfo, UsbError> {
    let mut raw = [0u8; HUB_DESCRIPTOR_REQUEST];
    host.control_read(
        target,
        SetupPacket::class_in_device(
            REQUEST_GET_DESCRIPTOR,
            (DESCRIPTOR_HUB as u16) << 8,
            0,
            HUB_DESCRIPTOR_REQUEST as u16,
        ),
        &mut raw,
    )?;
    HubInfo::parse(&raw).ok_or(UsbError::Buffer)
}

fn read_port_status(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    port: u8,
) -> Result<PortStatus, UsbError> {
    let mut raw = [0u8; PORT_STATUS_SIZE];
    host.control_read(
        target,
        SetupPacket::class_in_other(
            REQUEST_GET_STATUS,
            0,
            port as u16,
            PORT_STATUS_SIZE as u16,
        ),
        &mut raw,
    )?;
    PortStatus::parse(&raw).ok_or(UsbError::Buffer)
}

fn power_port(host: &mut dyn UsbHost, target: UsbTarget, port: u8) -> Result<(), UsbError> {
    host.control_write(
        target,
        SetupPacket::class_out_other(REQUEST_SET_FEATURE, HUB_FEATURE_PORT_POWER, port as u16),
    )
}

fn reset_port(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    port: u8,
) -> Result<PortStatus, UsbError> {
    host.control_write(
        target,
        SetupPacket::class_out_other(REQUEST_SET_FEATURE, HUB_FEATURE_PORT_RESET, port as u16),
    )?;
    delay_ms(PORT_RESET_HOLD_MS);
    let status = wait_port_reset(host, target, port)?;
    clear_port_changes(host, target, port, status.change)?;
    delay_ms(PORT_SETTLE_MS);
    read_port_status(host, target, port)
}

fn wait_port_reset(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    port: u8,
) -> Result<PortStatus, UsbError> {
    let polls = PORT_RESET_TIMEOUT_MS / PORT_RESET_POLL_MS;
    for _ in 0..polls {
        delay_ms(PORT_RESET_POLL_MS);
        let status = read_port_status(host, target, port)?;
        if !status.resetting() {
            return Ok(status);
        }
    }
    Err(UsbError::Timeout)
}

fn clear_port_changes(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    port: u8,
    changes: u16,
) -> Result<(), UsbError> {
    for bit in 0..16u16 {
        if changes & (1 << bit) == 0 {
            continue;
        }
        host.control_write(
            target,
            SetupPacket::class_out_other(
                REQUEST_CLEAR_FEATURE,
                HUB_FEATURE_CHANGE_BASE + bit,
                port as u16,
            ),
        )?;
    }
    Ok(())
}
