use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use crate::kernel::drivers::pci::UsbController;
use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::dma::{write_dword_at, DmaMemory, DMA_PAGE_BYTES};
use crate::kernel::drivers::usb::device::{
    DeviceKey, DevicePlacement, DeviceSpeed, Pipe, PipeKind, UsbDevice, UsbTarget, MAX_PIPES,
};
use crate::kernel::drivers::usb::enumerate::enumerate;
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::{PortEvent, PortLocation, UsbHost};
use crate::kernel::drivers::usb::hub;
use crate::kernel::drivers::usb::pool::{open_slot, AddressPool};
use crate::kernel::drivers::usb::protocol::{SetupPacket, MAX_DEVICE_ADDRESS, SETUP_PACKET_SIZE};
use crate::kernel::drivers::usb::regs::*;
use crate::kernel::drivers::usb::Budget;
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::{
    bootlog,
    port::{inw, outw},
};

const PAGE_FRAME_LIST: usize = 0;
const PAGE_SCHEDULE: usize = 1;
const PAGE_COUNT: usize = 2;

const QH_EL_LINK: usize = 4;

const TD_SETUP_OFFSET: usize = 16;
const TD_DATA_OFFSET: usize = 32;
const TD_STATUS_OFFSET: usize = 48;

const SETUP_BUF_OFFSET: usize = 192;
const DESCRIPTOR_BUF_OFFSET: usize = 256;
const DESCRIPTOR_BUF_SIZE: usize = DMA_PAGE_BYTES - DESCRIPTOR_BUF_OFFSET;
const MAX_TD_BYTES: usize = 1024;

const TD_ERROR_MASK: u32 = UHCI_TD_STALL
    | UHCI_TD_BABBLE
    | UHCI_TD_BUF_ERR
    | UHCI_TD_CRC_TIMEOUT
    | UHCI_TD_NAK;

const HALT_TIMEOUT_MS: u64 = 500;
const TRANSFER_TIMEOUT_MS: u64 = 1000;
const BULK_TIMEOUT_MS: u64 = 2000;
const INTERRUPT_TIMEOUT_MS: u64 = 10;
const PORT_RESET_HOLD_MS: u64 = 50;
const PORT_SETTLE_MS: u64 = 20;
const PORT_RETRY_DELAY_MS: u64 = 150;

pub struct UhciHost {
    io_base: u16,
    location: (u8, u8, u8),
    mem: DmaMemory,
    addresses: AddressPool,
    devices: Vec<UsbDevice>,
    pipes: Vec<Pipe>,
    claimed: u16,
    attach_reported: u16,
    budget: Budget,
}

impl UhciHost {
    fn label(&self) -> String {
        format!(
            "{}:{:02X}.{}",
            self.location.0, self.location.1, self.location.2
        )
    }
}

impl UsbHost for UhciHost {
    fn name(&self) -> &'static str {
        "UHCI"
    }

    fn location(&self) -> (u8, u8, u8) {
        self.location
    }

    fn devices(&self) -> &[UsbDevice] {
        &self.devices
    }

    fn control_read(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        out: &mut [u8],
    ) -> Result<(), UsbError> {
        self.transfer_read(target, setup, out)
    }

    fn control_write(&mut self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError> {
        self.transfer_write(target, setup)
    }

    fn control_write_data(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        self.transfer_write_data(target, setup, data)
    }

    fn interrupt_in(
        &mut self,
        pipe: u8,
        toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        let pipe = self.pipes.get(pipe as usize).ok_or(UsbError::NoDevice)?;
        if !pipe.active {
            return Err(UsbError::NoDevice);
        }
        self.poll_interrupt(pipe.target, pipe.endpoint, toggle, out)
    }

    fn max_transfer(&self) -> usize {
        MAX_TD_BYTES
    }

    fn bulk_limit(&self) -> usize {
        MAX_TD_BYTES
    }

    fn reset_toggle(&mut self, pipe: u8) {
        if let Some(entry) = self.pipes.get_mut(pipe as usize) {
            entry.toggle = false;
        }
    }

    fn allocate_address(&mut self, placement: DevicePlacement) -> Result<u8, UsbError> {
        let _ = placement;
        self.addresses.allocate().ok_or(UsbError::NoAddress)
    }

    fn drop_address(&mut self, address: u8) {
        self.addresses.release(address);
    }

    fn register(&mut self, device: UsbDevice) {
        super::log_device(self, &device);
        self.devices.push(device);
    }

    fn rescan_ports(&mut self, progress: &mut dyn FnMut()) {
        self.scan_ports(progress);
    }

    fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    fn poll_ports(&mut self, visit: &mut dyn FnMut(PortEvent)) {
        for port in 0..UHCI_PORTS {
            let bit = 1u16 << port;
            let connected = self.read_port(port) & UHCI_PORT_CCS != 0;
            let claimed = self.claimed & bit != 0;
            if connected {
                if !claimed && self.attach_reported & bit == 0 {
                    self.attach_reported |= bit;
                    visit(PortEvent::Attached {
                        location: PortLocation::root(port as u8 + 1),
                    });
                }
            } else {
                self.attach_reported &= !bit;
                if claimed {
                    visit(PortEvent::Removed {
                        location: PortLocation::root(port as u8 + 1),
                    });
                }
            }
            if claimed {
                self.attach_reported &= !bit;
            }
        }
        hub::poll(self, visit);
    }

    fn root_port_connected(&self, root_port: u8) -> bool {
        let port = root_port.saturating_sub(1) as usize;
        port < UHCI_PORTS && self.read_port(port) & UHCI_PORT_CCS != 0
    }

    fn release_port(&mut self, location: PortLocation) -> Vec<DeviceKey> {
        if location.is_root() {
            let port = location.root_port.saturating_sub(1) as usize;
            if port < UHCI_PORTS {
                self.claimed &= !(1 << port);
            }
        }
        let released: Vec<UsbDevice> = self
            .devices
            .iter()
            .copied()
            .filter(|device| {
                device.root_port == location.root_port
                    && location.path.is_prefix_of(device.path())
            })
            .collect();
        if released.is_empty() {
            return Vec::new();
        }
        for device in &released {
            for pipe in self.pipes.iter_mut() {
                if pipe.target.address == device.address {
                    pipe.active = false;
                }
            }
            self.drop_address(device.address);
        }
        self.devices.retain(|device| {
            !(device.root_port == location.root_port
                && location.path.is_prefix_of(device.path()))
        });
        released
            .iter()
            .map(|device| DeviceKey::new(self.location, device))
            .collect()
    }

    fn is_companion(&self) -> bool {
        true
    }

    fn open_interrupt(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
    ) -> Option<u8> {
        let pipe = Pipe {
            target,
            endpoint: endpoint & 0x0f,
            max_packet,
            interval,
            kind: PipeKind::Interrupt,
            toggle: false,
            active: true,
        };
        open_slot(&mut self.pipes, MAX_PIPES, |entry| !entry.active, pipe)
    }

    fn open_bulk(&mut self, target: UsbTarget, endpoint: u8, max_packet: u16) -> Option<u8> {
        let pipe = Pipe {
            target,
            endpoint: endpoint & 0x0f,
            max_packet,
            interval: 0,
            kind: PipeKind::Bulk,
            toggle: false,
            active: true,
        };
        open_slot(&mut self.pipes, MAX_PIPES, |entry| !entry.active, pipe)
    }

    fn close_pipe(&mut self, pipe: u8) {
        if let Some(entry) = self.pipes.get_mut(pipe as usize) {
            entry.active = false;
        }
    }

    fn bulk_out(&mut self, pipe: u8, data: &[u8]) -> Result<usize, UsbError> {
        if data.len() > MAX_TD_BYTES || data.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let buffer = self.mem.page(PAGE_SCHEDULE) + DESCRIPTOR_BUF_OFFSET;
        for (offset, byte) in data.iter().enumerate() {
            unsafe { write_volatile((buffer + offset) as *mut u8, *byte) };
        }
        self.bulk_transfer(pipe, UHCI_PID_OUT, data.len())
    }

    fn bulk_in(&mut self, pipe: u8, out: &mut [u8]) -> Result<usize, UsbError> {
        if out.is_empty() || out.len() > MAX_TD_BYTES || out.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let transferred = self.bulk_transfer(pipe, UHCI_PID_IN, out.len())?;
        let buffer = self.mem.page(PAGE_SCHEDULE) + DESCRIPTOR_BUF_OFFSET;
        for (offset, byte) in out.iter_mut().take(transferred).enumerate() {
            *byte = unsafe { read_volatile((buffer + offset) as *const u8) };
        }
        Ok(transferred)
    }
}

impl UhciHost {
    fn read_reg(&self, reg: u16) -> u16 {
        unsafe { inw(self.io_base + reg) }
    }

    fn write_reg(&self, reg: u16, value: u16) {
        unsafe { outw(self.io_base + reg, value) }
    }

    fn wait_for<F: FnMut() -> bool + core::marker::Unpin>(
        &self,
        timeout_ms: u64,
        mut check: F,
    ) -> bool {
        block_on(wait_until(timeout_ms, move || if check() { Some(true) } else { None }))
    }

    fn read_port(&self, port: usize) -> u16 {
        self.read_reg(UHCI_USBPORTSC1 + 2 * port as u16)
    }

    fn write_port(&self, port: usize, value: u16) {
        self.write_reg(UHCI_USBPORTSC1 + 2 * port as u16, value);
    }

    fn reset(&self) {
        self.write_reg(UHCI_USBCMD, 0);
        self.write_reg(UHCI_USBCMD, UHCI_CMD_HCRESET);
        if !self.wait_for(HALT_TIMEOUT_MS, || {
            self.read_reg(UHCI_USBCMD) & UHCI_CMD_HCRESET == 0
        }) {
            bootlog::log("USB: UHCI controller reset timed out\n");
        }
    }

    fn init_schedule(&self) {
        let schedule = self.mem.page(PAGE_SCHEDULE) as u32;
        let frame_list = self.mem.page(PAGE_FRAME_LIST) as u32;
        for frame in 0..1024usize {
            self.mem
                .write_dword(PAGE_FRAME_LIST, frame * 4, schedule | UHCI_LINK_QH);
        }
        write_dword_at(schedule as usize, schedule | UHCI_LINK_QH);
        write_dword_at(schedule as usize + QH_EL_LINK, UHCI_LINK_TERMINATE);

        self.write_reg(UHCI_USBFRNUM, 0);
        self.write_reg(UHCI_USBINTR, 0);
        self.write_reg(UHCI_SOFMOD, 0x40);
        self.write_reg(UHCI_USBFLBASEADD, (frame_list & 0xffff) as u16);
        self.write_reg(UHCI_USBFLBASEADD + 2, (frame_list >> 16) as u16);
    }

    fn start(&self) {
        self.write_reg(UHCI_USBCMD, UHCI_CMD_RS | UHCI_CMD_CF | UHCI_CMD_MAXP);
        if !self.wait_for(HALT_TIMEOUT_MS, || {
            self.read_reg(UHCI_USBSTS) & UHCI_STS_HCHALTED == 0
        }) {
            bootlog::log("USB: UHCI schedule did not start in time\n");
        }
    }

    fn fill_td(
        &self,
        offset: usize,
        pid: u32,
        address: u8,
        endpoint: u8,
        length: usize,
        data1: bool,
        low_speed: bool,
        buffer: Option<usize>,
    ) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let td = schedule + offset;
        let mut ctrl = UHCI_TD_ACTIVE | UHCI_TD_CERR;
        if low_speed {
            ctrl |= UHCI_TD_LS;
        }
        let mut token = pid | (address as u32) << 8 | (endpoint as u32) << 15;
        if data1 {
            token |= 1 << 19;
        }
        token |= ((length as u32).wrapping_sub(1) & 0x7ff) << 21;
        write_dword_at(td, UHCI_LINK_TERMINATE);
        write_dword_at(td + 4, ctrl);
        write_dword_at(td + 8, token);
        write_dword_at(td + 12, buffer.unwrap_or(0) as u32);
    }

    fn link_td(&self, offset: usize, next_offset: usize) {
        let schedule = self.mem.page(PAGE_SCHEDULE) as u32;
        write_dword_at(
            self.mem.page(PAGE_SCHEDULE) + offset,
            (schedule + next_offset as u32) | UHCI_LINK_DEPTH_FIRST,
        );
    }

    fn arm_control(&self) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        self.mem
            .write_dword(PAGE_SCHEDULE, QH_EL_LINK, (schedule + TD_SETUP_OFFSET) as u32);
    }

    fn disarm_control(&self) {
        self.mem.write_dword(PAGE_SCHEDULE, QH_EL_LINK, UHCI_LINK_TERMINATE);
    }

    fn td_error(&self, offset: usize) -> Option<UsbError> {
        let ctrl = self.mem.read_dword(PAGE_SCHEDULE, offset + 4);
        if ctrl & UHCI_TD_ACTIVE != 0 || ctrl & TD_ERROR_MASK == 0 {
            return None;
        }
        if ctrl & UHCI_TD_STALL != 0 {
            return Some(UsbError::Halted);
        }
        if ctrl & UHCI_TD_BABBLE != 0 {
            return Some(UsbError::Babble);
        }
        if ctrl & UHCI_TD_BUF_ERR != 0 {
            return Some(UsbError::Buffer);
        }
        Some(UsbError::Transaction)
    }

    fn await_completion(&self) -> Result<(), UsbError> {
        let timeout = self.budget.control_timeout_ms(TRANSFER_TIMEOUT_MS);
        let completed = self.wait_for(timeout, || {
            let status = self.mem.read_dword(PAGE_SCHEDULE, TD_STATUS_OFFSET + 4);
            status & UHCI_TD_ACTIVE == 0
                || self.td_error(TD_SETUP_OFFSET).is_some()
                || self.td_error(TD_DATA_OFFSET).is_some()
        });
        if !completed {
            self.dump_tds();
            return Err(UsbError::Timeout);
        }
        let error = self
            .td_error(TD_SETUP_OFFSET)
            .or_else(|| self.td_error(TD_DATA_OFFSET))
            .or_else(|| self.td_error(TD_STATUS_OFFSET));
        if let Some(error) = error {
            self.dump_tds();
            return Err(error);
        }
        Ok(())
    }

    fn dump_tds(&self) {
        let base = self.mem.page(PAGE_SCHEDULE) + SETUP_BUF_OFFSET;
        let mut setup = [0u8; SETUP_PACKET_SIZE];
        for (index, byte) in setup.iter_mut().enumerate() {
            *byte = unsafe { read_volatile((base + index) as *const u8) };
        }
        bootlog::log(&format!(
            "USB: UHCI TD state: {} | {}\n",
            self.td_dump("setup", TD_SETUP_OFFSET),
            self.td_dump("data", TD_DATA_OFFSET),
        ));
        bootlog::log(&format!(
            "USB: UHCI TD status: {}, USBCMD {:#06x}, USBSTS {:#06x}\n",
            self.td_dump("status", TD_STATUS_OFFSET),
            self.read_reg(UHCI_USBCMD),
            self.read_reg(UHCI_USBSTS),
        ));
        bootlog::log(&format!(
            "USB: UHCI setup packet: {:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x}\n",
            setup[0],
            setup[1],
            setup[2],
            setup[3],
            setup[4],
            setup[5],
            setup[6],
            setup[7]
        ));
    }

    fn td_dump(&self, name: &str, offset: usize) -> String {
        let ctrl = self.mem.read_dword(PAGE_SCHEDULE, offset + 4);
        let token = self.mem.read_dword(PAGE_SCHEDULE, offset + 8);
        let buffer = self.mem.read_dword(PAGE_SCHEDULE, offset + 12);
        format!(
            "{} ctrl {:#010x} token {:#010x} buf {:#010x}",
            name, ctrl, token, buffer
        )
    }

    fn write_setup(&self, setup: SetupPacket) {
        self.write_buffer(SETUP_BUF_OFFSET, &setup.encode());
    }

    fn write_buffer(&self, offset: usize, bytes: &[u8]) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        for (index, byte) in bytes.iter().enumerate() {
            unsafe { write_volatile((schedule + offset + index) as *mut u8, *byte) };
        }
    }

    fn transfer_read(
        &self,
        target: UsbTarget,
        setup: SetupPacket,
        out: &mut [u8],
    ) -> Result<(), UsbError> {
        if out.len() > DESCRIPTOR_BUF_SIZE || out.len() > MAX_TD_BYTES {
            return Err(UsbError::Buffer);
        }
        self.write_setup(setup);
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let low_speed = target.speed == DeviceSpeed::Low;
        self.fill_td(
            TD_SETUP_OFFSET,
            UHCI_PID_SETUP,
            target.address,
            0,
            SETUP_PACKET_SIZE,
            false,
            low_speed,
            Some(schedule + SETUP_BUF_OFFSET),
        );
        self.fill_td(
            TD_STATUS_OFFSET,
            UHCI_PID_OUT,
            target.address,
            0,
            0,
            true,
            low_speed,
            None,
        );
        if out.is_empty() {
            self.link_td(TD_SETUP_OFFSET, TD_STATUS_OFFSET);
        } else {
            self.fill_td(
                TD_DATA_OFFSET,
                UHCI_PID_IN,
                target.address,
                0,
                out.len(),
                true,
                low_speed,
                Some(schedule + DESCRIPTOR_BUF_OFFSET),
            );
            self.link_td(TD_SETUP_OFFSET, TD_DATA_OFFSET);
            self.link_td(TD_DATA_OFFSET, TD_STATUS_OFFSET);
        }
        self.arm_control();
        let result = self.await_completion();
        self.disarm_control();
        result?;
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = unsafe {
                read_volatile((schedule + DESCRIPTOR_BUF_OFFSET + index) as *const u8)
            };
        }
        Ok(())
    }

    fn transfer_write(&self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError> {
        self.write_setup(setup);
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let low_speed = target.speed == DeviceSpeed::Low;
        self.fill_td(
            TD_SETUP_OFFSET,
            UHCI_PID_SETUP,
            target.address,
            0,
            SETUP_PACKET_SIZE,
            false,
            low_speed,
            Some(schedule + SETUP_BUF_OFFSET),
        );
        self.fill_td(
            TD_STATUS_OFFSET,
            UHCI_PID_IN,
            target.address,
            0,
            0,
            true,
            low_speed,
            None,
        );
        self.link_td(TD_SETUP_OFFSET, TD_STATUS_OFFSET);
        self.arm_control();
        let result = self.await_completion();
        self.disarm_control();
        result
    }

    fn transfer_write_data(
        &self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        if data.len() > MAX_TD_BYTES {
            return Err(UsbError::Buffer);
        }
        if data.is_empty() {
            return self.transfer_write(target, setup);
        }
        self.write_setup(setup);
        self.write_buffer(DESCRIPTOR_BUF_OFFSET, data);
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let low_speed = target.speed == DeviceSpeed::Low;
        self.fill_td(
            TD_SETUP_OFFSET,
            UHCI_PID_SETUP,
            target.address,
            0,
            SETUP_PACKET_SIZE,
            false,
            low_speed,
            Some(schedule + SETUP_BUF_OFFSET),
        );
        self.fill_td(
            TD_DATA_OFFSET,
            UHCI_PID_OUT,
            target.address,
            0,
            data.len(),
            true,
            low_speed,
            Some(schedule + DESCRIPTOR_BUF_OFFSET),
        );
        self.fill_td(
            TD_STATUS_OFFSET,
            UHCI_PID_IN,
            target.address,
            0,
            0,
            true,
            low_speed,
            None,
        );
        self.link_td(TD_SETUP_OFFSET, TD_DATA_OFFSET);
        self.link_td(TD_DATA_OFFSET, TD_STATUS_OFFSET);
        self.arm_control();
        let result = self.await_completion();
        self.disarm_control();
        result
    }

    fn poll_interrupt(
        &self,
        target: UsbTarget,
        endpoint: u8,
        toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        if out.is_empty() || out.len() > MAX_TD_BYTES || out.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let schedule = self.mem.page(PAGE_SCHEDULE);
        self.fill_td(
            TD_SETUP_OFFSET,
            UHCI_PID_IN,
            target.address,
            endpoint,
            out.len(),
            toggle,
            target.speed == DeviceSpeed::Low,
            Some(schedule + DESCRIPTOR_BUF_OFFSET),
        );
        self.arm_control();
        let completed = self.wait_for(INTERRUPT_TIMEOUT_MS, || {
            let status = self.mem.read_dword(PAGE_SCHEDULE, TD_SETUP_OFFSET + 4);
            status & UHCI_TD_ACTIVE == 0 || status & UHCI_TD_NAK != 0
        });
        self.disarm_control();
        let status = self.mem.read_dword(PAGE_SCHEDULE, TD_SETUP_OFFSET + 4);
        if status & UHCI_TD_NAK != 0 {
            return Ok(None);
        }
        if !completed {
            return Err(UsbError::Timeout);
        }
        if let Some(error) = self.td_error(TD_SETUP_OFFSET) {
            return Err(error);
        }
        let transferred = ((status & 0x7ff) as usize + 1).min(out.len());
        for (index, byte) in out.iter_mut().take(transferred).enumerate() {
            *byte =
                unsafe { read_volatile((schedule + DESCRIPTOR_BUF_OFFSET + index) as *const u8) };
        }
        Ok(Some(transferred))
    }

    fn bulk_error(&self, offset: usize) -> Option<UsbError> {
        let ctrl = self.mem.read_dword(PAGE_SCHEDULE, offset + 4);
        if ctrl & UHCI_TD_ACTIVE != 0 {
            return None;
        }
        if ctrl & UHCI_TD_STALL != 0 {
            return Some(UsbError::Halted);
        }
        if ctrl & UHCI_TD_BABBLE != 0 {
            return Some(UsbError::Babble);
        }
        if ctrl & UHCI_TD_BUF_ERR != 0 {
            return Some(UsbError::Buffer);
        }
        if ctrl & UHCI_TD_CRC_TIMEOUT != 0 {
            return Some(UsbError::Transaction);
        }
        None
    }

    fn bulk_transfer(&mut self, index: u8, pid: u32, length: usize) -> Result<usize, UsbError> {
        let pipe_index = index as usize;
        let pipe = *self.pipes.get(pipe_index).ok_or(UsbError::NoDevice)?;
        if !pipe.active {
            return Err(UsbError::NoDevice);
        }
        if length > MAX_TD_BYTES || length > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let schedule = self.mem.page(PAGE_SCHEDULE);
        self.fill_td(
            TD_SETUP_OFFSET,
            pid,
            pipe.target.address,
            pipe.endpoint,
            length,
            pipe.toggle,
            pipe.target.speed == DeviceSpeed::Low,
            Some(schedule + DESCRIPTOR_BUF_OFFSET),
        );
        self.arm_control();
        let completed = self.wait_for(BULK_TIMEOUT_MS, || {
            self.mem.read_dword(PAGE_SCHEDULE, TD_SETUP_OFFSET + 4) & UHCI_TD_ACTIVE == 0
        });
        self.disarm_control();
        if !completed {
            self.reset_toggle(index);
            return Err(UsbError::Timeout);
        }
        if let Some(error) = self.bulk_error(TD_SETUP_OFFSET) {
            return Err(error);
        }
        let status = self.mem.read_dword(PAGE_SCHEDULE, TD_SETUP_OFFSET + 4);
        let transferred = if pid == UHCI_PID_IN {
            ((status & 0x7ff) as usize + 1).min(length)
        } else {
            length
        };
        if transferred > 0 {
            let packet = pipe.max_packet.max(1) as usize;
            let packets = transferred.div_ceil(packet);
            if packets % 2 == 1 {
                self.pipes[pipe_index].toggle = !pipe.toggle;
            }
        }
        Ok(transferred)
    }

    fn reset_port(&self, port: usize) -> Option<(DeviceSpeed, u16)> {
        let status = self.read_port(port);
        self.write_port(
            port,
            (status & !(UHCI_PORT_CSC | UHCI_PORT_ENC)) | UHCI_PORT_RESET,
        );
        delay_ms(PORT_RESET_HOLD_MS);
        let status = self.read_port(port);
        self.write_port(
            port,
            status & !(UHCI_PORT_RESET | UHCI_PORT_CSC | UHCI_PORT_ENC),
        );
        delay_ms(PORT_SETTLE_MS);
        let mut status = self.read_port(port);
        if status & UHCI_PORT_CCS == 0 {
            return None;
        }
        if status & UHCI_PORT_EN == 0 {
            self.write_port(
                port,
                (status & !(UHCI_PORT_CSC | UHCI_PORT_ENC)) | UHCI_PORT_EN,
            );
            delay_ms(PORT_SETTLE_MS);
            status = self.read_port(port);
        }
        let speed = if status & UHCI_PORT_LSDA != 0 {
            DeviceSpeed::Low
        } else {
            DeviceSpeed::Full
        };
        Some((speed, status))
    }

    fn trace_ports(&self) {
        let label = self.label();
        let mut snapshot = String::new();
        let mut connected = 0usize;
        for port in 0..UHCI_PORTS {
            let status = self.read_port(port);
            if status & UHCI_PORT_CCS != 0 {
                connected += 1;
            }
            if port > 0 {
                snapshot.push(' ');
            }
            snapshot.push_str(&format!("{:04x}", status));
        }
        bootlog::log(&format!(
            "USB: UHCI {} ports: {}, {} connected\n",
            label, snapshot, connected
        ));
    }

    fn scan_ports(&mut self, progress: &mut dyn FnMut()) {
        let label = self.label();
        for port in 0..UHCI_PORTS {
            if self.budget.expired() {
                bootlog::log(&format!(
                    "USB: UHCI {} scan budget exhausted, {} port(s) not scanned\n",
                    label,
                    UHCI_PORTS - port
                ));
                break;
            }
            let status = self.read_port(port);
            if status & UHCI_PORT_CCS == 0 {
                self.claimed &= !(1 << port);
                continue;
            }
            if self.claimed & (1 << port) != 0 {
                continue;
            }
            let Some((speed, status)) = self.reset_port(port) else {
                bootlog::log(&format!(
                    "USB: UHCI {} port {}: device left during reset\n",
                    label, port
                ));
                continue;
            };
            bootlog::log(&format!(
                "USB: UHCI {} port {}: {}-speed device connected, PORTSC {:#06x}\n",
                label,
                port,
                speed.name(),
                status
            ));
            match enumerate(self, speed, None, port as u8 + 1) {
                Ok(_) => self.claimed |= 1 << port,
                Err(error) => {
                    bootlog::log(&format!(
                        "USB: UHCI {} port {}: enumeration failed: {:?}, PORTSC {:#06x}\n",
                        label,
                        port,
                        error,
                        self.read_port(port)
                    ));
                    delay_ms(PORT_RETRY_DELAY_MS);
                    progress();
                    if let Some((speed, _)) = self.reset_port(port) {
                        delay_ms(PORT_SETTLE_MS);
                        match enumerate(self, speed, None, port as u8 + 1) {
                            Ok(_) => self.claimed |= 1 << port,
                            Err(error) => {
                                bootlog::log(&format!(
                                    "USB: UHCI {} port {}: enumeration retry failed: {:?}, PORTSC {:#06x}\n",
                                    label,
                                    port,
                                    error,
                                    self.read_port(port)
                                ));
                            }
                        }
                    }
                }
            }
            progress();
        }
    }
}

pub fn init(controller: &UsbController, budget: Budget, progress: &mut dyn FnMut()) -> Option<UhciHost> {
    let io_base = controller.base as u16;
    bootlog::log(&format!(
        "USB: UHCI {}:{:02X}.{} I/O {:#x}, {} port(s)\n",
        controller.bus, controller.device, controller.function, io_base, UHCI_PORTS
    ));

    let mem = match DmaMemory::new(PAGE_COUNT) {
        Some(mem) => mem,
        None => {
            bootlog::log("USB: UHCI failed to allocate schedule memory\n");
            return None;
        }
    };
    let mut host = UhciHost {
        io_base,
        location: (controller.bus, controller.device, controller.function),
        mem,
        addresses: AddressPool::new(MAX_DEVICE_ADDRESS),
        devices: Vec::new(),
        pipes: Vec::new(),
        claimed: 0,
        attach_reported: 0,
        budget,
    };

    host.reset();
    host.init_schedule();
    host.start();
    host.trace_ports();
    host.scan_ports(progress);

    Some(host)
}
