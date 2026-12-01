use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::drivers::usb::device::{
    DeviceKey, DevicePlacement, RoutePath, UsbDevice, UsbTarget,
};
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::protocol::SetupPacket;
use crate::kernel::drivers::usb::Budget;

pub const INTERRUPT_DRAIN_LIMIT: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PortLocation {
    pub root_port: u8,
    pub path: RoutePath,
}

impl PortLocation {
    pub const fn root(root_port: u8) -> Self {
        Self {
            root_port,
            path: RoutePath::EMPTY,
        }
    }

    pub fn child(self, port: u8) -> Self {
        Self {
            root_port: self.root_port,
            path: self.path.child(port),
        }
    }

    pub fn is_root(self) -> bool {
        self.path.is_empty()
    }

    pub fn label(self) -> String {
        let mut text = format!("port {}", self.root_port);
        for port in self.path.segments() {
            text.push('.');
            text.push_str(&format!("{}", port));
        }
        text
    }
}

pub enum PortEvent {
    Attached { location: PortLocation },
    Removed { location: PortLocation },
}

pub trait UsbHost: Send {
    fn name(&self) -> &'static str;

    fn location(&self) -> (u8, u8, u8);

    fn summary(&self) -> String {
        String::new()
    }

    fn diagnostics(&self, emit: &mut dyn FnMut(&str)) {
        let _ = emit;
    }

    fn log_interrupt_state(&self) {}

    fn devices(&self) -> &[UsbDevice];

    fn control_read(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        out: &mut [u8],
    ) -> Result<(), UsbError>;

    fn control_write(&mut self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError>;

    fn control_write_data(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        let _ = (target, setup, data);
        Err(UsbError::Unsupported)
    }

    fn open_interrupt(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
    ) -> Option<u8> {
        let _ = (target, endpoint, max_packet, interval);
        None
    }

    fn interrupt_in(
        &mut self,
        pipe: u8,
        toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        let _ = (pipe, toggle, out);
        Err(UsbError::Unsupported)
    }

    fn interrupt_drain(
        &mut self,
        pipe: u8,
        toggle: &mut bool,
        out: &mut [u8],
        visit: &mut dyn FnMut(&[u8]),
    ) -> Result<usize, UsbError> {
        let mut count = 0;
        while count < INTERRUPT_DRAIN_LIMIT {
            match self.interrupt_in(pipe, *toggle, out) {
                Ok(Some(length)) => {
                    *toggle = !*toggle;
                    visit(&out[..length]);
                    count += 1;
                }
                Ok(None) => break,
                Err(error) if count == 0 => return Err(error),
                Err(_) => break,
            }
        }
        Ok(count)
    }

    fn open_bulk(&mut self, target: UsbTarget, endpoint: u8, max_packet: u16) -> Option<u8> {
        let _ = (target, endpoint, max_packet);
        None
    }

    fn bulk_out(&mut self, pipe: u8, data: &[u8]) -> Result<usize, UsbError> {
        let _ = (pipe, data);
        Err(UsbError::Unsupported)
    }

    fn bulk_in(&mut self, pipe: u8, out: &mut [u8]) -> Result<usize, UsbError> {
        let _ = (pipe, out);
        Err(UsbError::Unsupported)
    }

    fn abort_pipe(&mut self, pipe: u8) -> Result<(), UsbError> {
        let _ = pipe;
        Ok(())
    }

    fn close_pipe(&mut self, pipe: u8) {
        let _ = pipe;
    }

    fn reset_toggle(&mut self, pipe: u8);

    fn set_budget(&mut self, budget: Budget) {
        let _ = budget;
    }

    fn max_transfer(&self) -> usize;

    fn bulk_limit(&self) -> usize {
        crate::kernel::drivers::block::SECTOR_SIZE
    }

    fn supports_split(&self) -> bool {
        false
    }

    fn sends_set_address(&self) -> bool {
        true
    }

    fn set_endpoint_zero_mps(&mut self, target: UsbTarget) -> Result<(), UsbError> {
        let _ = target;
        Ok(())
    }

    fn allocate_address(&mut self, placement: DevicePlacement) -> Result<u8, UsbError>;

    fn drop_address(&mut self, address: u8) {
        let _ = address;
    }

    fn register(&mut self, device: UsbDevice);

    fn rescan_ports(&mut self, progress: &mut dyn FnMut()) {
        let _ = progress;
    }

    fn poll_ports(&mut self, visit: &mut dyn FnMut(PortEvent)) {
        let _ = visit;
    }

    fn root_port_connected(&self, root_port: u8) -> bool {
        let _ = root_port;
        true
    }

    fn release_port(&mut self, location: PortLocation) -> Vec<DeviceKey> {
        let _ = location;
        Vec::new()
    }

    fn is_companion(&self) -> bool {
        false
    }

    fn companion_handovers(&self) -> usize {
        0
    }
}
