use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use crate::kernel::drivers::pci::UsbController;
use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::device::{
    DeviceKey, DevicePlacement, DeviceSpeed, PipeKind, UsbDevice, UsbTarget, MAX_PIPES,
};
use crate::kernel::drivers::usb::dma::{read_dword_at, write_dword_at, DmaMemory, DMA_PAGE_BYTES};
use crate::kernel::drivers::usb::enumerate::enumerate;
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::{PortEvent, PortLocation, UsbHost};
use crate::kernel::drivers::usb::hub;
use crate::kernel::drivers::usb::pool::AddressPool;
use crate::kernel::drivers::usb::ohci_desc::{
    condition_code, data_info, endpoint_info, is_success, periodic_interval, setup_info,
    status_info, transfer_info, transferred, Direction, CC_BUFFER_OVERRUN, CC_BUFFER_UNDERRUN,
    CC_DATA_OVERRUN, CC_DEVICE_NOT_RESPONDING, CC_NOT_ACCESSED, CC_STALL, ED_HALTED, ED_TOGGLE,
    PERIODIC_SLOTS,
};
use crate::kernel::drivers::usb::ohci_regs::*;
use crate::kernel::drivers::usb::protocol::{SetupPacket, MAX_DEVICE_ADDRESS, SETUP_PACKET_SIZE};
use crate::kernel::drivers::usb::Budget;
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::bootlog;

const PAGE_HCCA: usize = 0;
const PAGE_CONTROL: usize = 1;
const PAGE_PIPES: usize = 2;
const PAGE_BULK: usize = 3;
const PAGE_COUNT: usize = 4;

const CONTROL_ED: usize = 0;
const CONTROL_TD_SETUP: usize = 16;
const CONTROL_TD_DATA: usize = 32;
const CONTROL_TD_STATUS: usize = 48;
const CONTROL_TD_TAIL: usize = 64;
const CONTROL_SETUP_BUF: usize = 128;
const CONTROL_DATA_BUF: usize = 256;
const CONTROL_DATA_BYTES: usize = DMA_PAGE_BYTES - CONTROL_DATA_BUF;

const PIPE_TD_BASE: usize = 128;
const PIPE_TD_STRIDE: usize = 32;
const PIPE_BUF_BASE: usize = 512;
const PIPE_BUF_BYTES: usize = 256;

const RESET_TIMEOUT_MS: u64 = 500;
const CONTROL_TIMEOUT_MS: u64 = 1000;
const BULK_TIMEOUT_MS: u64 = 2000;
const PORT_RESET_HOLD_MS: u64 = 50;
const PORT_RESET_TIMEOUT_MS: u64 = 300;
const PORT_SETTLE_MS: u64 = 20;
const PORT_RETRY_DELAY_MS: u64 = 150;

#[derive(Clone, Copy)]
struct OhciEndpoint {
    address: u8,
    kind: PipeKind,
    ed: usize,
    td: usize,
    tail: usize,
    buffer: usize,
    length: usize,
    interval: usize,
    direction: Direction,
    active: bool,
}

pub struct OhciHost {
    base: usize,
    location: (u8, u8, u8),
    mem: DmaMemory,
    addresses: AddressPool,
    devices: Vec<UsbDevice>,
    endpoints: Vec<OhciEndpoint>,
    claimed: u16,
    attach_reported: u16,
    ports: usize,
    budget: Budget,
}

impl OhciHost {
    fn label(&self) -> String {
        format!(
            "{}:{:02X}.{}",
            self.location.0, self.location.1, self.location.2
        )
    }

    fn read(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.base + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.base + offset) as *mut u32, value) }
    }

    fn wait_for<F: FnMut() -> bool + core::marker::Unpin>(
        &self,
        timeout_ms: u64,
        mut check: F,
    ) -> bool {
        block_on(wait_until(timeout_ms, move || {
            if check() {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn hcca(&self) -> usize {
        self.mem.page(PAGE_HCCA)
    }

    fn control_page(&self) -> usize {
        self.mem.page(PAGE_CONTROL)
    }

    fn pipe_page(&self) -> usize {
        self.mem.page(PAGE_PIPES)
    }

    fn bulk_page(&self) -> usize {
        self.mem.page(PAGE_BULK)
    }

    fn clear_done(&self) {
        write_dword_at(self.hcca() + HCCA_DONE_HEAD, 0);
        self.write(REG_INTERRUPT_STATUS, INTERRUPT_WDH);
    }

    fn td_info(&self, td: usize) -> u32 {
        read_dword_at(td + TD_INFO)
    }

    fn td_current_buffer(&self, td: usize) -> u32 {
        read_dword_at(td + TD_CURRENT_BUFFER)
    }

    fn write_td(&self, td: usize, info: u32, buffer: usize, length: usize, next: usize) {
        let (current, end) = if length == 0 {
            (0, 0)
        } else {
            (buffer as u32, (buffer + length - 1) as u32)
        };
        write_dword_at(td + TD_INFO, info);
        write_dword_at(td + TD_CURRENT_BUFFER, current);
        write_dword_at(td + TD_NEXT, next as u32);
        write_dword_at(td + TD_BUFFER_END, end);
    }

    fn write_ed(&self, ed: usize, info: u32, head: usize, tail: usize, next: usize) {
        write_dword_at(ed + ED_TAIL, tail as u32);
        write_dword_at(ed + ED_NEXT, next as u32);
        write_dword_at(ed + ED_INFO, info);
        write_dword_at(ed + ED_HEAD, head as u32);
    }

    fn arm_endpoint(&self, endpoint: OhciEndpoint, info: u32, buffer: usize, length: usize) {
        write_dword_at(endpoint.tail + TD_INFO, 0);
        write_dword_at(endpoint.tail + TD_CURRENT_BUFFER, 0);
        write_dword_at(endpoint.tail + TD_NEXT, 0);
        write_dword_at(endpoint.tail + TD_BUFFER_END, 0);
        self.write_td(endpoint.td, info, buffer, length, endpoint.tail);
        let head = read_dword_at(endpoint.ed + ED_HEAD);
        write_dword_at(endpoint.ed + ED_HEAD, (head & ED_TOGGLE) | endpoint.td as u32);
    }

    fn clear_toggle(&self, endpoint: OhciEndpoint) {
        let head = read_dword_at(endpoint.ed + ED_HEAD);
        write_dword_at(endpoint.ed + ED_HEAD, head & !ED_TOGGLE);
    }

    fn usb_error(code: u8) -> UsbError {
        match code {
            CC_STALL => UsbError::Halted,
            CC_DEVICE_NOT_RESPONDING => UsbError::NoDevice,
            CC_DATA_OVERRUN | CC_BUFFER_OVERRUN => UsbError::Babble,
            CC_BUFFER_UNDERRUN => UsbError::Buffer,
            _ => UsbError::Transaction,
        }
    }

    fn dump_control(&self, error: UsbError) {
        let page = self.control_page();
        bootlog::log(&format!(
            "USB: OHCI {} control error {:?}, HEAD {:#010x}, TDs {:#010x} {:#010x} {:#010x}, CONTROL {:#010x} COMMAND {:#010x} INTR {:#010x}\n",
            self.label(),
            error,
            self.read(REG_CONTROL_HEAD_ED),
            self.td_info(page + CONTROL_TD_SETUP),
            self.td_info(page + CONTROL_TD_DATA),
            self.td_info(page + CONTROL_TD_STATUS),
            self.read(REG_CONTROL),
            self.read(REG_COMMAND),
            self.read(REG_INTERRUPT_STATUS)
        ));
    }

    fn check_phase(&self, td: usize, allow_underrun: bool, required: bool) -> Result<(), UsbError> {
        let code = condition_code(self.td_info(td));
        if code == CC_NOT_ACCESSED {
            return if required {
                Err(UsbError::Transaction)
            } else {
                Ok(())
            };
        }
        if code == 0 || (allow_underrun && is_success(code)) {
            return Ok(());
        }
        Err(Self::usb_error(code))
    }

    fn await_control(&self, has_data: bool) -> Result<(), UsbError> {
        let page = self.control_page();
        let ed = page + CONTROL_ED;
        let status_td = page + CONTROL_TD_STATUS;
        let timeout = self.budget.control_timeout_ms(CONTROL_TIMEOUT_MS);
        let completed = self.wait_for(timeout, || {
            let head = read_dword_at(ed + ED_HEAD);
            head & ED_HALTED != 0 || condition_code(self.td_info(status_td)) != CC_NOT_ACCESSED
        });
        if !completed {
            self.dump_control(UsbError::Timeout);
            return Err(UsbError::Timeout);
        }
        let result = self
            .check_phase(page + CONTROL_TD_SETUP, false, true)
            .and_then(|_| {
                if has_data {
                    self.check_phase(page + CONTROL_TD_DATA, true, true)
                } else {
                    Ok(())
                }
            })
            .and_then(|_| self.check_phase(status_td, false, true));
        if let Err(error) = result {
            self.dump_control(error);
            return Err(error);
        }
        Ok(())
    }

    fn control_transfer(
        &self,
        target: UsbTarget,
        setup: SetupPacket,
        data_out: Option<&[u8]>,
        data_in: Option<&mut [u8]>,
    ) -> Result<(), UsbError> {
        if data_out.is_some_and(|data| data.len() > CONTROL_DATA_BYTES)
            || data_in.as_ref().is_some_and(|data| data.len() > CONTROL_DATA_BYTES)
        {
            return Err(UsbError::Buffer);
        }
        let page = self.control_page();
        let setup_buffer = page + CONTROL_SETUP_BUF;
        let data_buffer = page + CONTROL_DATA_BUF;
        for (index, byte) in setup.encode().iter().enumerate() {
            unsafe { write_volatile((setup_buffer + index) as *mut u8, *byte) };
        }
        if let Some(data) = data_out {
            for (index, byte) in data.iter().enumerate() {
                unsafe { write_volatile((data_buffer + index) as *mut u8, *byte) };
            }
        }
        let data_length = data_out
            .map(|data| data.len())
            .or_else(|| data_in.as_ref().map(|data| data.len()))
            .unwrap_or(0);
        let data_direction = if data_length == 0 {
            None
        } else if data_out.is_some() {
            Some(Direction::Out)
        } else {
            Some(Direction::In)
        };
        let status_direction = data_direction.map(Direction::flip).unwrap_or(Direction::In);
        let tail_td = page + CONTROL_TD_TAIL;
        let status_td = page + CONTROL_TD_STATUS;
        let data_td = page + CONTROL_TD_DATA;
        let setup_td = page + CONTROL_TD_SETUP;
        self.write_td(tail_td, 0, 0, 0, 0);
        self.write_td(
            status_td,
            status_info(status_direction),
            0,
            0,
            tail_td,
        );
        let after_setup = match data_direction {
            Some(direction) => {
                self.write_td(
                    data_td,
                    data_info(direction),
                    data_buffer,
                    data_length,
                    status_td,
                );
                data_td
            }
            None => status_td,
        };
        self.write_td(
            setup_td,
            setup_info(),
            setup_buffer,
            SETUP_PACKET_SIZE,
            after_setup,
        );

        let info = endpoint_info(
            target.address,
            0,
            None,
            target.speed == DeviceSpeed::Low,
            target.max_packet,
        );
        self.write_ed(page + CONTROL_ED, info, setup_td, tail_td, 0);
        self.write(REG_COMMAND, COMMAND_CLF);
        self.await_control(data_direction.is_some())?;
        self.clear_done();
        if let Some(out) = data_in {
            if data_direction == Some(Direction::In) {
                let received = transferred(
                    data_length,
                    self.td_current_buffer(data_td),
                    data_buffer,
                );
                for (index, byte) in out.iter_mut().take(received).enumerate() {
                    *byte = unsafe { read_volatile((data_buffer + index) as *const u8) };
                }
            }
        }
        Ok(())
    }

    fn await_endpoint(&self, endpoint: OhciEndpoint, timeout_ms: u64) -> Result<(), UsbError> {
        let completed = self.wait_for(timeout_ms, || {
            let head = read_dword_at(endpoint.ed + ED_HEAD);
            head & ED_HALTED != 0
                || condition_code(self.td_info(endpoint.td)) != CC_NOT_ACCESSED
        });
        if !completed {
            return Err(UsbError::Timeout);
        }
        let code = condition_code(self.td_info(endpoint.td));
        if !is_success(code) {
            return Err(Self::usb_error(code));
        }
        Ok(())
    }

    fn interrupt_poll(
        &self,
        endpoint: OhciEndpoint,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        let code = condition_code(self.td_info(endpoint.td));
        if code == CC_NOT_ACCESSED {
            return Ok(None);
        }
        let received = transferred(
            endpoint.length,
            self.td_current_buffer(endpoint.td),
            endpoint.buffer,
        );
        self.clear_done();
        if !is_success(code) {
            self.clear_toggle(endpoint);
            self.arm_endpoint(
                endpoint,
                transfer_info(endpoint.direction),
                endpoint.buffer,
                endpoint.length,
            );
            return Err(Self::usb_error(code));
        }
        let count = received.min(out.len());
        for (index, byte) in out.iter_mut().take(count).enumerate() {
            *byte = unsafe { read_volatile((endpoint.buffer + index) as *const u8) };
        }
        self.arm_endpoint(
            endpoint,
            transfer_info(endpoint.direction),
            endpoint.buffer,
            endpoint.length,
        );
        Ok(Some(count))
    }

    fn bulk_transfer(
        &self,
        index: u8,
        direction: Direction,
        length: usize,
        data: Option<&[u8]>,
    ) -> Result<usize, UsbError> {
        let endpoint = *self.endpoints.get(index as usize).ok_or(UsbError::NoDevice)?;
        if !endpoint.active {
            return Err(UsbError::NoDevice);
        }
        if endpoint.direction != direction {
            return Err(UsbError::Unsupported);
        }
        if length > DMA_PAGE_BYTES {
            return Err(UsbError::Buffer);
        }
        let buffer = self.bulk_page();
        if let Some(data) = data {
            for (offset, byte) in data.iter().enumerate() {
                unsafe { write_volatile((buffer + offset) as *mut u8, *byte) };
            }
        }
        self.arm_endpoint(endpoint, transfer_info(direction), buffer, length);
        self.write(REG_COMMAND, COMMAND_BLF);
        if let Err(error) = self.await_endpoint(endpoint, BULK_TIMEOUT_MS) {
            self.clear_toggle(endpoint);
            return Err(error);
        }
        let received = match direction {
            Direction::Out => length,
            Direction::In => transferred(length, self.td_current_buffer(endpoint.td), buffer),
        };
        self.clear_done();
        Ok(received)
    }

    fn reset(&self) -> bool {
        self.write(REG_INTERRUPT_DISABLE, INTERRUPT_ALL);
        self.write(REG_INTERRUPT_STATUS, INTERRUPT_ALL);
        self.write(REG_COMMAND, COMMAND_HCR);
        if !self.wait_for(RESET_TIMEOUT_MS, || {
            self.read(REG_COMMAND) & COMMAND_HCR == 0
        }) {
            bootlog::log(&format!(
                "USB: OHCI {} controller reset timed out\n",
                self.label()
            ));
            return false;
        }
        true
    }

    fn start(&self) -> bool {
        write_dword_at(self.hcca() + HCCA_DONE_HEAD, 0);
        for slot in 0..PERIODIC_SLOTS {
            write_dword_at(
                self.hcca() + HCCA_INTERRUPT_TABLE + slot * 4,
                0,
            );
        }
        self.write(REG_HCCA, self.hcca() as u32);
        self.write(REG_FM_INTERVAL, FM_INTERVAL);
        self.write(REG_PERIODIC_START, PERIODIC_START);
        self.write(REG_LS_THRESHOLD, LS_THRESHOLD);
        self.write(REG_CONTROL_HEAD_ED, 0);
        self.write(REG_BULK_HEAD_ED, 0);
        self.write(REG_INTERRUPT_DISABLE, INTERRUPT_ALL);
        self.write(
            REG_CONTROL,
            CONTROL_CBSR | CONTROL_HCFS_OPERATIONAL,
        );
        if !self.wait_for(RESET_TIMEOUT_MS, || {
            self.read(REG_CONTROL) & CONTROL_HCFS_MASK == CONTROL_HCFS_OPERATIONAL
        }) {
            bootlog::log(&format!(
                "USB: OHCI {} did not enter the operational state\n",
                self.label()
            ));
            return false;
        }
        true
    }

    fn init_control(&self) {
        let page = self.control_page();
        let ed = page + CONTROL_ED;
        let tail = page + CONTROL_TD_TAIL;
        self.write_td(tail, 0, 0, 0, 0);
        let info = endpoint_info(0, 0, None, false, 8);
        self.write_ed(ed, info, tail, tail, 0);
        self.write(REG_CONTROL_HEAD_ED, ed as u32);
        let control = self.read(REG_CONTROL);
        self.write(
            REG_CONTROL,
            control | CONTROL_PLE | CONTROL_CLE | CONTROL_BLE,
        );
    }

    fn power_ports(&self) {
        let descriptor = self.read(REG_RH_DESCRIPTOR_A);
        if descriptor & RH_A_NPS != 0 {
            return;
        }
        if descriptor & RH_A_PSM != 0 {
            for port in 0..self.ports {
                self.write(self.port_register(port), RH_PS_PPS);
            }
        } else {
            self.write(REG_RH_STATUS, RH_HS_LPSC);
        }
        let good_ms = (((descriptor >> RH_A_POTPGT_SHIFT) & 0xff) as u64 * 2).max(100);
        delay_ms(good_ms);
    }

    fn port_register(&self, port: usize) -> usize {
        REG_RH_PORT_BASE + port * 4
    }

    fn reset_port(&self, port: usize) -> Option<(DeviceSpeed, u32)> {
        let register = self.port_register(port);
        if self.read(register) & RH_PS_CCS == 0 {
            return None;
        }
        self.write(register, RH_PS_PRS | RH_PS_CLEAR_CHANGES);
        delay_ms(PORT_RESET_HOLD_MS);
        if !self.wait_for(PORT_RESET_TIMEOUT_MS, || {
            self.read(register) & RH_PS_PRS == 0
        }) {
            bootlog::log(&format!(
                "USB: OHCI {} port {}: reset did not complete, status {:#010x}\n",
                self.label(),
                port,
                self.read(register)
            ));
            return None;
        }
        let mut status = self.read(register);
        self.write(register, status & RH_PS_CLEAR_CHANGES);
        if status & RH_PS_CCS == 0 {
            return None;
        }
        if status & RH_PS_PES == 0 {
            self.write(register, RH_PS_PES);
            delay_ms(PORT_SETTLE_MS);
            status = self.read(register);
        }
        let speed = if status & RH_PS_LSDA != 0 {
            DeviceSpeed::Low
        } else {
            DeviceSpeed::Full
        };
        Some((speed, status))
    }

    fn trace_ports(&self) {
        let mut snapshot = String::new();
        let mut connected = 0;
        for port in 0..self.ports {
            let status = self.read(self.port_register(port));
            if status & RH_PS_CCS != 0 {
                connected += 1;
            }
            if port > 0 {
                snapshot.push(' ');
            }
            snapshot.push_str(&format!("{:08x}", status));
        }
        bootlog::log(&format!(
            "USB: OHCI {} ports: {}, {} connected\n",
            self.label(),
            snapshot,
            connected
        ));
    }

    fn scan_ports(&mut self, progress: &mut dyn FnMut()) {
        let label = self.label();
        for port in 0..self.ports {
            if self.budget.expired() {
                bootlog::log(&format!(
                    "USB: OHCI {} scan budget exhausted, {} port(s) not scanned\n",
                    label,
                    self.ports - port
                ));
                break;
            }
            let status = self.read(self.port_register(port));
            if status & RH_PS_CCS == 0 {
                self.claimed &= !(1 << port);
                continue;
            }
            if self.claimed & (1 << port) != 0 {
                continue;
            }
            let Some((speed, status)) = self.reset_port(port) else {
                bootlog::log(&format!(
                    "USB: OHCI {} port {}: device left during reset\n",
                    label, port
                ));
                continue;
            };
            bootlog::log(&format!(
                "USB: OHCI {} port {}: {}-speed device connected, STATUS {:#010x}\n",
                label,
                port,
                speed.name(),
                status
            ));
            match enumerate(self, speed, None, port as u8 + 1) {
                Ok(_) => self.claimed |= 1 << port,
                Err(error) => {
                    bootlog::log(&format!(
                        "USB: OHCI {} port {}: enumeration failed: {:?}\n",
                        label, port, error
                    ));
                    delay_ms(PORT_RETRY_DELAY_MS);
                    progress();
                    if let Some((speed, _)) = self.reset_port(port) {
                        delay_ms(PORT_SETTLE_MS);
                        match enumerate(self, speed, None, port as u8 + 1) {
                            Ok(_) => self.claimed |= 1 << port,
                            Err(error) => bootlog::log(&format!(
                                "USB: OHCI {} port {}: enumeration retry failed: {:?}\n",
                                label, port, error
                            )),
                        }
                    }
                }
            }
            progress();
        }
    }

    fn endpoint_interval(&self, ed: usize) -> usize {
        for endpoint in &self.endpoints {
            if endpoint.ed == ed {
                return endpoint.interval;
            }
        }
        PERIODIC_SLOTS
    }

    fn link_periodic(&self, index: usize) {
        let endpoint = self.endpoints[index];
        let mut slot = 0;
        while slot < PERIODIC_SLOTS {
            let mut link = self.hcca() + HCCA_INTERRUPT_TABLE + slot * 4;
            loop {
                let here = read_dword_at(link) & !0x0f;
                if here == 0 || here as usize == endpoint.ed {
                    break;
                }
                if endpoint.interval > self.endpoint_interval(here as usize) {
                    break;
                }
                link = here as usize + ED_NEXT;
            }
            let here = read_dword_at(link) & !0x0f;
            if here as usize != endpoint.ed {
                write_dword_at(endpoint.ed + ED_NEXT, here);
                write_dword_at(link, endpoint.ed as u32);
            }
            slot += endpoint.interval;
        }
    }

    fn link_bulk(&self, ed: usize) {
        let mut here = self.read(REG_BULK_HEAD_ED);
        if here == 0 {
            self.write(REG_BULK_HEAD_ED, ed as u32);
            return;
        }
        loop {
            let next = read_dword_at(here as usize + ED_NEXT);
            if next == 0 {
                write_dword_at(here as usize + ED_NEXT, ed as u32);
                return;
            }
            here = next;
        }
    }

    fn unlink_bulk(&self, ed: usize) {
        let head = (self.read(REG_BULK_HEAD_ED) & !0x0f) as usize;
        if head == ed {
            self.write(REG_BULK_HEAD_ED, read_dword_at(ed + ED_NEXT));
            return;
        }
        let mut here = head;
        for _ in 0..=self.endpoints.len() {
            if here == 0 {
                return;
            }
            let next = read_dword_at(here + ED_NEXT);
            if (next & !0x0f) as usize == ed {
                write_dword_at(here + ED_NEXT, read_dword_at(ed + ED_NEXT));
                return;
            }
            here = (next & !0x0f) as usize;
        }
    }

    fn unlink_periodic(&self, ed: usize) {
        for slot in 0..PERIODIC_SLOTS {
            let mut link = self.hcca() + HCCA_INTERRUPT_TABLE + slot * 4;
            for _ in 0..=self.endpoints.len() {
                let node = (read_dword_at(link) & !0x0f) as usize;
                if node == 0 {
                    break;
                }
                if node == ed {
                    write_dword_at(link, read_dword_at(ed + ED_NEXT));
                    break;
                }
                link = node + ED_NEXT;
            }
        }
    }

    fn allocate_endpoint(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
        kind: PipeKind,
    ) -> Option<u8> {
        if kind == PipeKind::Interrupt && endpoint & 0x80 == 0 {
            return None;
        }
        let existing = self.endpoints.iter().position(|entry| !entry.active);
        let index = match existing {
            Some(index) => index,
            None => {
                if self.endpoints.len() >= MAX_PIPES {
                    return None;
                }
                self.endpoints.len()
            }
        };
        let ed = self.pipe_page() + index * ED_SIZE;
        let td = self.pipe_page() + PIPE_TD_BASE + index * PIPE_TD_STRIDE;
        let tail = td + TD_SIZE;
        let direction = if endpoint & 0x80 != 0 {
            Direction::In
        } else {
            Direction::Out
        };
        let low_speed = target.speed == DeviceSpeed::Low;
        let info = endpoint_info(
            target.address,
            endpoint & 0x0f,
            Some(direction),
            low_speed,
            max_packet,
        );
        let (buffer, length) = match kind {
            PipeKind::Interrupt => (
                self.pipe_page() + PIPE_BUF_BASE + index * PIPE_BUF_BYTES,
                (max_packet as usize).clamp(1, PIPE_BUF_BYTES),
            ),
            PipeKind::Bulk => (self.bulk_page(), DMA_PAGE_BYTES),
        };
        self.write_td(tail, 0, 0, 0, 0);
        self.write_ed(ed, info, tail, tail, 0);
        let entry = OhciEndpoint {
            address: target.address,
            kind,
            ed,
            td,
            tail,
            buffer,
            length,
            interval: periodic_interval(interval),
            direction,
            active: true,
        };
        match existing {
            Some(index) => self.endpoints[index] = entry,
            None => self.endpoints.push(entry),
        }
        match kind {
            PipeKind::Interrupt => {
                self.link_periodic(index);
                self.arm_endpoint(
                    entry,
                    transfer_info(direction),
                    entry.buffer,
                    entry.length,
                );
            }
            PipeKind::Bulk => self.link_bulk(ed),
        }
        Some(index as u8)
    }
}

impl UsbHost for OhciHost {
    fn name(&self) -> &'static str {
        "OHCI"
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
        self.control_transfer(target, setup, None, Some(out))
    }

    fn control_write(&mut self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError> {
        self.control_transfer(target, setup, None, None)
    }

    fn control_write_data(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        self.control_transfer(target, setup, Some(data), None)
    }

    fn interrupt_in(
        &mut self,
        pipe: u8,
        toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        let _ = toggle;
        let endpoint = *self.endpoints.get(pipe as usize).ok_or(UsbError::NoDevice)?;
        if !endpoint.active {
            return Err(UsbError::NoDevice);
        }
        self.interrupt_poll(endpoint, out)
    }

    fn max_transfer(&self) -> usize {
        CONTROL_DATA_BYTES
    }

    fn bulk_limit(&self) -> usize {
        DMA_PAGE_BYTES
    }

    fn reset_toggle(&mut self, pipe: u8) {
        if let Some(endpoint) = self.endpoints.get(pipe as usize) {
            self.clear_toggle(*endpoint);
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

    fn poll_ports(&mut self, visit: &mut dyn FnMut(PortEvent)) {
        for port in 0..self.ports {
            let bit = 1u16 << port;
            let connected = self.read(self.port_register(port)) & RH_PS_CCS != 0;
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
        port < self.ports && self.read(self.port_register(port)) & RH_PS_CCS != 0
    }

    fn release_port(&mut self, location: PortLocation) -> Vec<DeviceKey> {
        if location.is_root() {
            let port = location.root_port.saturating_sub(1) as usize;
            if port < self.ports {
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
        let addresses: Vec<u8> = released.iter().map(|device| device.address).collect();
        let targets: Vec<(usize, usize, PipeKind)> = self
            .endpoints
            .iter()
            .enumerate()
            .filter(|(_, endpoint)| addresses.contains(&endpoint.address))
            .map(|(index, endpoint)| (index, endpoint.ed, endpoint.kind))
            .collect();
        for (index, ed, kind) in targets {
            self.endpoints[index].active = false;
            match kind {
                PipeKind::Interrupt => self.unlink_periodic(ed),
                PipeKind::Bulk => self.unlink_bulk(ed),
            }
        }
        for address in &addresses {
            self.drop_address(*address);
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

    fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    fn open_interrupt(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
    ) -> Option<u8> {
        self.allocate_endpoint(target, endpoint, max_packet, interval, PipeKind::Interrupt)
    }

    fn open_bulk(&mut self, target: UsbTarget, endpoint: u8, max_packet: u16) -> Option<u8> {
        self.allocate_endpoint(target, endpoint, max_packet, 1, PipeKind::Bulk)
    }

    fn close_pipe(&mut self, pipe: u8) {
        let Some(endpoint) = self.endpoints.get(pipe as usize).copied() else {
            return;
        };
        self.endpoints[pipe as usize].active = false;
        match endpoint.kind {
            PipeKind::Interrupt => self.unlink_periodic(endpoint.ed),
            PipeKind::Bulk => self.unlink_bulk(endpoint.ed),
        }
    }

    fn bulk_out(&mut self, pipe: u8, data: &[u8]) -> Result<usize, UsbError> {
        if data.len() > DMA_PAGE_BYTES {
            return Err(UsbError::Buffer);
        }
        self.bulk_transfer(pipe, Direction::Out, data.len(), Some(data))
    }

    fn bulk_in(&mut self, pipe: u8, out: &mut [u8]) -> Result<usize, UsbError> {
        if out.is_empty() || out.len() > DMA_PAGE_BYTES {
            return Err(UsbError::Buffer);
        }
        let received = self.bulk_transfer(pipe, Direction::In, out.len(), None)?;
        let buffer = self.bulk_page();
        for (index, byte) in out.iter_mut().take(received).enumerate() {
            *byte = unsafe { read_volatile((buffer + index) as *const u8) };
        }
        Ok(received)
    }
}

impl OhciHost {
    fn init_hardware(&mut self) -> bool {
        if !self.reset() {
            return false;
        }
        let descriptor_a = self.read(REG_RH_DESCRIPTOR_A);
        self.ports = (descriptor_a & RH_A_NDP_MASK) as usize;
        if self.ports == 0 || self.ports > 15 {
            bootlog::log(&format!(
                "USB: OHCI {} root hub reports {} port(s), clamping\n",
                self.label(),
                self.ports
            ));
            self.ports = self.ports.clamp(1, 15);
        }
        if !self.start() {
            return false;
        }
        self.init_control();
        bootlog::log(&format!(
            "USB: OHCI {} revision {:#04x}, {} port(s), RH_A {:#010x} RH_B {:#010x}\n",
            self.label(),
            self.read(REG_REVISION) & 0xff,
            self.ports,
            descriptor_a,
            self.read(REG_RH_DESCRIPTOR_B)
        ));
        self.power_ports();
        true
    }
}

pub fn init(
    controller: &UsbController,
    budget: Budget,
    progress: &mut dyn FnMut(),
) -> Option<OhciHost> {
    let base = controller.base as usize;
    bootlog::log(&format!(
        "USB: OHCI {}:{:02X}.{} MMIO {:#x}\n",
        controller.bus, controller.device, controller.function, base
    ));
    let mem = match DmaMemory::new(PAGE_COUNT) {
        Some(mem) => mem,
        None => {
            bootlog::log("USB: OHCI failed to allocate schedule memory\n");
            return None;
        }
    };
    let mut host = OhciHost {
        base,
        location: (controller.bus, controller.device, controller.function),
        mem,
        addresses: AddressPool::new(MAX_DEVICE_ADDRESS),
        devices: Vec::new(),
        endpoints: Vec::new(),
        claimed: 0,
        attach_reported: 0,
        ports: 0,
        budget,
    };
    if !host.init_hardware() {
        return None;
    }
    host.trace_ports();
    host.scan_ports(progress);
    Some(host)
}
