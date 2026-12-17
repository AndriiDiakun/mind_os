use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use crate::kernel::drivers::pci::{read_config_u32, write_config_u32, UsbController};
use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::dma::{write_dword_at, DmaMemory};
use crate::kernel::drivers::usb::device::{
    DeviceKey, DevicePlacement, DeviceSpeed, Pipe, PipeKind, TtRoute, UsbDevice, UsbTarget,
    MAX_PIPES,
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
use crate::kernel::utils::bootlog;

const PAGE_BYTES: usize = 4096;
const PAGE_FRAME_LIST: usize = 0;
const PAGE_SCHEDULE: usize = 1;
const PAGE_DATA: usize = 2;
const PAGE_INTR: usize = 3;
const PAGE_ANCHOR: usize = 4;
const PAGE_COUNT: usize = 5;

const INTR_SLOT_STRIDE: usize = 512;
const INTR_SLOTS: usize = PAGE_BYTES / INTR_SLOT_STRIDE;
const INTR_QTD_OFFSET: usize = 128;
const INTR_BUF_OFFSET: usize = 256;
const INTR_BUF_SIZE: usize = INTR_SLOT_STRIDE - INTR_BUF_OFFSET;
const INTR_CANARY_OFFSET: usize = 240;
const INTR_CANARY: u32 = 0x4d4f_5321;

const QH_OFFSET: usize = 0;
const QTD_SETUP_OFFSET: usize = 128;
const QTD_DATA_OFFSET: usize = 256;
const QTD_STATUS_OFFSET: usize = 384;
const SETUP_BUF_OFFSET: usize = 192;
const DESCRIPTOR_BUF_OFFSET: usize = 256;
const DESCRIPTOR_BUF_SIZE: usize = PAGE_BYTES - DESCRIPTOR_BUF_OFFSET;

const QH_NEXT: usize = 0;
const QH_EP_CHAR: usize = 4;
const QH_EP_CAP: usize = 8;
const QH_CURRENT_QTD: usize = 12;
const QH_NEXT_QTD: usize = 16;
const QH_ALT_NEXT_QTD: usize = 20;
const QH_OVERLAY_TOKEN: usize = 24;
const QH_OVERLAY_BUF0: usize = 28;
const QH_OVERLAY_WORDS: usize = 5;

const QTD_NEXT: usize = 0;
const QTD_TOKEN: usize = 8;
const QTD_BUF0: usize = 12;
const QTD_BUF_WORDS: usize = 5;

const QTD_TERMINATE: u32 = 1;
const QTD_XACT_ERR: u32 = 1 << 3;
const QTD_BABBLE: u32 = 1 << 4;
const QTD_BUF_ERR: u32 = 1 << 5;
const QTD_HALT: u32 = 1 << 6;
const QTD_ACTIVE: u32 = 1 << 7;
const QTD_MISSED: u32 = 0x3 << 2;
const QTD_SPLIT_STATE: u32 = 1 << 1;
const QTD_PING_STATE: u32 = 1 << 0;
const QTD_PID_OUT: u32 = 0 << 8;
const QTD_PID_IN: u32 = 1 << 8;
const QTD_PID_SETUP: u32 = 2 << 8;
const QTD_CERR: u32 = 3 << 10;
const QTD_IOC: u32 = 1 << 15;
const QTD_TOGGLE: u32 = 1 << 31;
const QTD_BYTES_SHIFT: u32 = 16;

const QH_DEV_ADDR_MASK: u32 = 0x7f;
const QH_HEAD: u32 = 1 << 15;
const QH_EPS_FULL: u32 = 0 << 12;
const QH_EPS_LOW: u32 = 1 << 12;
const QH_EPS_HIGH: u32 = 2 << 12;
const QH_MP_LEN_SHIFT: u32 = 16;
const QH_CTRL_FLAG: u32 = 1 << 27;
const QH_RL_CONTROL: u32 = 4 << 28;
const QH_RL_BULK: u32 = 4 << 28;
const QH_MULT_ONE: u32 = 1 << 30;
const QH_TYPE_QH: u32 = 0x2;
const QH_TERMINATE: u32 = 1;
const QH_DTC: u32 = 1 << 14;
const QH_EP_NUMBER_SHIFT: u32 = 8;
const QH_SMASK_ONE: u32 = 0x01;
const QH_EP_CAP_HUB_ADDR_SHIFT: u32 = 16;
const QH_EP_CAP_HUB_PORT_SHIFT: u32 = 23;

const HANDOFF_TIMEOUT_MS: u64 = 2000;
const HALT_TIMEOUT_MS: u64 = 500;
const RUN_TIMEOUT_MS: u64 = 100;
const RUN_SETTLE_MS: u64 = 5;
const ASYNC_TIMEOUT_MS: u64 = 100;
const ASYNC_IDLE_MS: u64 = 200;
const TRANSFER_TIMEOUT_MS: u64 = 1000;
const BULK_TIMEOUT_MS: u64 = 2000;
const PORT_RESET_HOLD_MS: u64 = 50;
const PORT_SETTLE_MS: u64 = 20;
const PORT_POWER_MS: u64 = 100;
const PORT_ATTACH_POLL_MS: u64 = 100;
const PORT_ATTACH_POLLS: u32 = 10;
const PORT_RETRY_DELAY_MS: u64 = 150;

pub struct EhciHost {
    regs: EhciRegs,
    location: (u8, u8, u8),
    mem: DmaMemory,
    addresses: AddressPool,
    devices: Vec<UsbDevice>,
    pipes: Vec<Pipe>,
    claimed: u16,
    attach_reported: u16,
    handovers: usize,
    diagnosed: Cell<bool>,
    interrupt_polls: [u32; INTR_SLOTS],
    interrupt_errors: [bool; INTR_SLOTS],
    interrupt_microframe: [u8; INTR_SLOTS],
    budget: Budget,
}

fn clear_qh_overlay(qh: usize) {
    write_dword_at(qh + QH_OVERLAY_TOKEN, 0);
    for word in 0..QH_OVERLAY_WORDS {
        write_dword_at(qh + QH_OVERLAY_BUF0 + word * 4, 0);
    }
}

fn qh_ep_char(pipe: &Pipe) -> u32 {
    let eps = match pipe.target.speed {
        DeviceSpeed::Low => QH_EPS_LOW,
        DeviceSpeed::Full => QH_EPS_FULL,
        DeviceSpeed::High | DeviceSpeed::Super => QH_EPS_HIGH,
    };
    (pipe.target.address as u32 & QH_DEV_ADDR_MASK)
        | ((pipe.endpoint as u32) << QH_EP_NUMBER_SHIFT)
        | eps
        | (pipe.max_packet as u32) << QH_MP_LEN_SHIFT
}

fn split_masks(microframe: usize) -> (u32, u32) {
    let mf = microframe % 8;
    let mut complete = 0u32;
    for step in 2..=4 {
        complete |= 1 << ((mf + step) % 8);
    }
    (1 << mf, complete)
}

fn qh_ep_cap(pipe: &Pipe, microframe: usize) -> u32 {
    let mut epcap = QH_MULT_ONE;
    match split_target(pipe) {
        Some(tt) => {
            let (s_mask, c_mask) = split_masks(microframe);
            epcap |= s_mask | (c_mask << 8);
            epcap |= (tt.hub_address as u32) << QH_EP_CAP_HUB_ADDR_SHIFT;
            epcap |= (tt.port as u32) << QH_EP_CAP_HUB_PORT_SHIFT;
        }
        None => {
            epcap |= QH_SMASK_ONE;
        }
    }
    epcap
}

fn split_target(pipe: &Pipe) -> Option<TtRoute> {
    match pipe.target.route {
        Some(route) if route.needs_split(pipe.target.speed) => route.tt,
        _ => None,
    }
}

impl UsbHost for EhciHost {
    fn name(&self) -> &'static str {
        "EHCI"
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

    fn max_transfer(&self) -> usize {
        DESCRIPTOR_BUF_SIZE
    }

    fn bulk_limit(&self) -> usize {
        DESCRIPTOR_BUF_SIZE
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
        let ports = self.regs.read32(CAP_HC_S_PARAMS) & HC_S_PARAMS_PORTS_MASK;
        self.scan_ports(ports as usize, false, progress);
    }

    fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    fn poll_ports(&mut self, visit: &mut dyn FnMut(PortEvent)) {
        let ports = (self.regs.read32(CAP_HC_S_PARAMS) & HC_S_PARAMS_PORTS_MASK) as usize;
        for port in 0..ports {
            let bit = 1u16 << port;
            let connected = self.regs.read_port_sc(port) & PORT_SC_CONNECT != 0;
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
        let ports = (self.regs.read32(CAP_HC_S_PARAMS) & HC_S_PARAMS_PORTS_MASK) as usize;
        let port = root_port.saturating_sub(1) as usize;
        port < ports && self.regs.read_port_sc(port) & PORT_SC_CONNECT != 0
    }

    fn release_port(&mut self, location: PortLocation) -> Vec<DeviceKey> {
        if location.is_root() {
            let ports = (self.regs.read32(CAP_HC_S_PARAMS) & HC_S_PARAMS_PORTS_MASK) as usize;
            let port = location.root_port.saturating_sub(1) as usize;
            if port < ports {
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
        self.rebuild_interrupt_schedule();
        released
            .iter()
            .map(|device| DeviceKey::new(self.location, device))
            .collect()
    }

    fn companion_handovers(&self) -> usize {
        self.handovers
    }

    fn open_interrupt(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
    ) -> Option<u8> {
        if max_packet as usize > INTR_BUF_SIZE {
            return None;
        }
        let pipe = Pipe {
            target,
            endpoint: endpoint & 0x0f,
            max_packet,
            interval,
            kind: PipeKind::Interrupt,
            toggle: false,
            active: true,
        };
        let slot = open_slot(&mut self.pipes, MAX_PIPES, |entry| !entry.active, pipe)? as usize;
        if slot >= INTR_SLOTS {
            self.pipes[slot].active = false;
            return None;
        }
        let pipe = self.pipes[slot];
        self.setup_interrupt(slot, pipe);
        Some(slot as u8)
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
        let Some(entry) = self.pipes.get_mut(pipe as usize) else {
            return;
        };
        if entry.kind != PipeKind::Interrupt {
            entry.active = false;
            return;
        }
        entry.active = false;
        self.rebuild_interrupt_schedule();
    }

    fn bulk_out(&mut self, pipe: u8, data: &[u8]) -> Result<usize, UsbError> {
        if data.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let buffer = self.mem.page(PAGE_DATA) + DESCRIPTOR_BUF_OFFSET;
        for (offset, byte) in data.iter().enumerate() {
            unsafe { write_volatile((buffer + offset) as *mut u8, *byte) };
        }
        self.bulk_transfer(pipe, QTD_PID_OUT, data.len())
    }

    fn bulk_in(&mut self, pipe: u8, out: &mut [u8]) -> Result<usize, UsbError> {
        if out.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        let transferred = self.bulk_transfer(pipe, QTD_PID_IN, out.len())?;
        let buffer = self.mem.page(PAGE_DATA) + DESCRIPTOR_BUF_OFFSET;
        for (offset, byte) in out.iter_mut().take(transferred).enumerate() {
            *byte = unsafe { read_volatile((buffer + offset) as *const u8) };
        }
        Ok(transferred)
    }

    fn interrupt_in(
        &mut self,
        pipe: u8,
        toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        self.poll_interrupt(pipe, toggle, out)
    }

    fn supports_split(&self) -> bool {
        true
    }

    fn log_interrupt_state(&self) {
        self.dump_interrupt_state();
    }

    fn reset_toggle(&mut self, pipe: u8) {
        if let Some(entry) = self.pipes.get_mut(pipe as usize) {
            entry.toggle = false;
        }
    }
}

impl EhciHost {
    fn wait_for<F: FnMut() -> bool + core::marker::Unpin>(
        &self,
        timeout_ms: u64,
        mut check: F,
    ) -> bool {
        block_on(wait_until(timeout_ms, move || if check() { Some(true) } else { None }))
    }

    fn halted(&self) -> bool {
        self.regs.read_op(USBSTS) & USBSTS_HALT != 0
    }

    fn halt(&self) {
        self.regs.write_op(USBINTR, 0);
        self.regs
            .clear_op_bits(USBCMD, USBCMD_RUN | USBCMD_ASE | USBCMD_PSE);
        if !self.wait_for(HALT_TIMEOUT_MS, || self.halted()) {
            bootlog::log(&format!(
                "USB: EHCI did not halt in time: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op(USBCMD),
                self.regs.read_op(USBSTS)
            ));
        }
    }

    fn reset(&self) -> bool {
        if !self.halted() {
            self.halt();
        }
        self.regs.set_op_bits(USBCMD, USBCMD_HCRST);
        if !self.wait_for(HALT_TIMEOUT_MS, || self.regs.read_op(USBCMD) & USBCMD_HCRST == 0) {
            bootlog::log(&format!(
                "USB: EHCI reset incomplete: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op(USBCMD),
                self.regs.read_op(USBSTS)
            ));
            return false;
        }
        if !self.wait_for(HALT_TIMEOUT_MS, || self.halted()) {
            bootlog::log(&format!(
                "USB: EHCI halted state missing after reset: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op(USBCMD),
                self.regs.read_op(USBSTS)
            ));
            return false;
        }
        self.regs.write_op(USBINTR, 0);
        self.regs.write_op(USBSTS, USBSTS_CLEAR);
        self.regs.write_op(CTRL_DS_SEGMENT, 0);
        self.regs
            .write_op(PERIODIC_LIST_BASE, self.mem.page(PAGE_FRAME_LIST) as u32);
        bootlog::log(&format!(
            "USB: EHCI reset complete, USBSTS {:#010x}, CONFIGFLAG {:#x}\n",
            self.regs.read_op(USBSTS),
            self.regs.read_op(CONFIG_FLAG)
        ));
        true
    }

    fn init_schedule(&self) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let qh = schedule + QH_OFFSET;
        let anchor = self.mem.page(PAGE_ANCHOR);
        write_dword_at(qh + QH_NEXT, (anchor as u32 & !0x1f) | QH_TYPE_QH);
        write_dword_at(qh + QH_EP_CHAR, QH_EPS_HIGH | (64 << QH_MP_LEN_SHIFT));
        write_dword_at(qh + QH_EP_CAP, QH_MULT_ONE);
        write_dword_at(qh + QH_CURRENT_QTD, 0);
        write_dword_at(qh + QH_NEXT_QTD, QTD_TERMINATE);
        write_dword_at(qh + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        clear_qh_overlay(qh);

        write_dword_at(anchor + QH_NEXT, (qh as u32 & !0x1f) | QH_TYPE_QH);
        write_dword_at(anchor + QH_EP_CHAR, QH_HEAD);
        write_dword_at(anchor + QH_EP_CAP, 0);
        write_dword_at(anchor + QH_CURRENT_QTD, 0);
        write_dword_at(anchor + QH_NEXT_QTD, QTD_TERMINATE);
        write_dword_at(anchor + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        clear_qh_overlay(anchor);

        let frame_list = self.mem.page(PAGE_FRAME_LIST);
        for frame in 0..1024 {
            write_dword_at(frame_list + frame * 4, QH_TERMINATE);
        }
        fence(Ordering::SeqCst);
    }

    fn run(&self) -> bool {
        self.regs.write_op(USBCMD, USBCMD_RUN);
        let _ = self.regs.read_op(USBCMD);
        delay_ms(RUN_SETTLE_MS);
        self.regs.write_op(CONFIG_FLAG, 1);
        let _ = self.regs.read_op(CONFIG_FLAG);
        let running = self.wait_for(RUN_TIMEOUT_MS, || !self.halted());
        bootlog::log(&format!(
            "USB: EHCI run: USBCMD {:#010x}, USBSTS {:#010x}, CONFIGFLAG {:#x}, running {}\n",
            self.regs.read_op(USBCMD),
            self.regs.read_op(USBSTS),
            self.regs.read_op(CONFIG_FLAG),
            running as u8
        ));
        if running {
            let frame = self.regs.read_op(FRINDEX);
            delay_ms(20);
            let next = self.regs.read_op(FRINDEX);
            if frame == next {
                bootlog::log(&format!(
                    "USB: EHCI frame index is not advancing: FRINDEX {:#06x}, USBCMD {:#010x}, USBSTS {:#010x}\n",
                    next,
                    self.regs.read_op(USBCMD),
                    self.regs.read_op(USBSTS)
                ));
            }
        }
        if !running {
            bootlog::log(&format!(
                "USB: EHCI controller refused to start: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op(USBCMD),
                self.regs.read_op(USBSTS)
            ));
        }
        running
    }

    fn enable_async(&self) {
        let anchor = self.mem.page(PAGE_ANCHOR) as u32;
        self.regs.write_op(ASYNC_LIST_ADDR, anchor);
        let readback = self.regs.read_op(ASYNC_LIST_ADDR);
        if readback != anchor {
            bootlog::log(&format!(
                "USB: EHCI ASYNCLISTADDR rejected: wrote {:#010x}, read {:#010x}\n",
                anchor, readback
            ));
        }
        self.regs.set_op_bits(USBCMD, USBCMD_ASE);
        let async_ready =
            self.wait_for(ASYNC_TIMEOUT_MS, || self.regs.read_op(USBSTS) & USBSTS_ASS != 0);
        let status = self.regs.read_op(USBSTS);
        bootlog::log(&format!(
            "USB: EHCI start: USBCMD {:#010x}, USBSTS {:#010x}, async {}, halted {}\n",
            self.regs.read_op(USBCMD),
            status,
            async_ready as u8,
            (status & USBSTS_HALT != 0) as u8
        ));
        if !async_ready {
            bootlog::log("USB: EHCI async schedule did not start in time\n");
        }
    }

    fn idle_check(&self) {
        delay_ms(ASYNC_IDLE_MS);
        let status = self.regs.read_op(USBSTS);
        bootlog::log(&format!(
            "USB: EHCI async idle after {} ms: USBSTS {:#010x} ({}), USBCMD {:#010x}, QH curr {:#010x}, overlay {:#010x}, anchor next {:#010x}, frame {:#06x}\n",
            ASYNC_IDLE_MS,
            status,
            status_flags(status),
            self.regs.read_op(USBCMD),
            self.mem.read_dword(PAGE_SCHEDULE, QH_CURRENT_QTD),
            self.mem.read_dword(PAGE_SCHEDULE, QH_OVERLAY_TOKEN),
            self.mem.read_dword(PAGE_ANCHOR, QH_NEXT),
            self.regs.read_op(FRINDEX)
        ));
        if status & USBSTS_HSE != 0 {
            bootlog::log("USB: EHCI HSE with empty schedule\n");
        }
    }

    fn setup_interrupt(&mut self, slot: usize, pipe: Pipe) {
        let base = self.mem.page(PAGE_INTR) + slot * INTR_SLOT_STRIDE;
        let qh = base;
        let qtd = base + INTR_QTD_OFFSET;

        write_dword_at(qh + QH_EP_CHAR, qh_ep_char(&pipe));
        write_dword_at(qh + QH_EP_CAP, qh_ep_cap(&pipe, 0));
        write_dword_at(qh + QH_CURRENT_QTD, 0);
        write_dword_at(qh + QH_NEXT_QTD, QTD_TERMINATE);
        write_dword_at(qh + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        clear_qh_overlay(qh);

        write_dword_at(qtd + QTD_NEXT, QTD_TERMINATE);
        write_dword_at(qtd + 4, QTD_TERMINATE);
        write_dword_at(qtd + QTD_TOKEN, 0);
        write_dword_at(qtd + QTD_BUF0, (base + INTR_BUF_OFFSET) as u32);
        for word in 1..QTD_BUF_WORDS {
            write_dword_at(qtd + QTD_BUF0 + word * 4, 0);
        }
        write_dword_at(base + INTR_CANARY_OFFSET, INTR_CANARY);
        self.rebuild_interrupt_schedule();
    }

    fn rebuild_interrupt_schedule(&mut self) {
        let base = self.mem.page(PAGE_INTR);
        let frame_list = self.mem.page(PAGE_FRAME_LIST);
        let mut order: Vec<(usize, usize)> = self
            .pipes
            .iter()
            .enumerate()
            .filter(|(_, pipe)| pipe.active && pipe.kind == PipeKind::Interrupt)
            .map(|(slot, pipe)| (slot, periodic_period(pipe.target.speed, pipe.interval)))
            .collect();
        order.sort_by(|left, right| right.1.cmp(&left.1));

        for index in 0..order.len() {
            let (slot, _) = order[index];
            let qh = base + slot * INTR_SLOT_STRIDE;
            let next = match order.get(index + 1) {
                Some((next_slot, _)) => {
                    ((base + next_slot * INTR_SLOT_STRIDE) as u32) | QH_TYPE_QH
                }
                None => QH_TERMINATE,
            };
            write_dword_at(qh + QH_NEXT, next);
        }

        let mut groups: Vec<(u8, usize)> = Vec::new();
        for &(slot, _) in order.iter() {
            let pipe = self.pipes[slot];
            let microframe = match split_target(&pipe) {
                Some(tt) => {
                    let index = match groups.iter().position(|(hub, _)| *hub == tt.hub_address) {
                        Some(index) => index,
                        None => {
                            groups.push((tt.hub_address, 0));
                            groups.len() - 1
                        }
                    };
                    let microframe = groups[index].1 % 8;
                    groups[index].1 += 1;
                    microframe
                }
                None => 0,
            };
            self.interrupt_microframe[slot] = microframe as u8;
            write_dword_at(
                base + slot * INTR_SLOT_STRIDE + QH_EP_CAP,
                qh_ep_cap(&pipe, microframe),
            );
        }

        for entry in 0..1024usize {
            let head = order
                .iter()
                .find(|(_, period)| entry % period == 0)
                .map(|(slot, _)| ((base + slot * INTR_SLOT_STRIDE) as u32) | QH_TYPE_QH)
                .unwrap_or(QH_TERMINATE);
            write_dword_at(frame_list + entry * 4, head);
        }
        if !order.is_empty() {
            let was_running = self.regs.read_op(USBCMD) & USBCMD_PSE != 0;
            self.regs.set_op_bits(USBCMD, USBCMD_PSE);
            let running =
                self.wait_for(HALT_TIMEOUT_MS, || self.regs.read_op(USBSTS) & USBSTS_PS != 0);
            if !was_running {
                bootlog::log(&format!(
                    "USB: EHCI periodic schedule {}, USBCMD {:#010x}, USBSTS {:#010x}\n",
                    if running { "running" } else { "NOT running" },
                    self.regs.read_op(USBCMD),
                    self.regs.read_op(USBSTS)
                ));
            }
        }
    }

    fn arm_interrupt(&self, slot: usize, length: usize, reset: bool) {
        let base = self.mem.page(PAGE_INTR) + slot * INTR_SLOT_STRIDE;
        let qtd = base + INTR_QTD_OFFSET;
        let token =
            QTD_ACTIVE | QTD_PID_IN | QTD_CERR | QTD_IOC | (length as u32) << QTD_BYTES_SHIFT;
        write_dword_at(qtd + QTD_NEXT, QTD_TERMINATE);
        write_dword_at(qtd + 4, QTD_TERMINATE);
        write_dword_at(qtd + QTD_TOKEN, token);
        write_dword_at(qtd + QTD_BUF0, (base + INTR_BUF_OFFSET) as u32);
        for word in 1..QTD_BUF_WORDS {
            write_dword_at(qtd + QTD_BUF0 + word * 4, 0);
        }
        if reset {
            clear_qh_overlay(base);
            write_dword_at(base + QH_CURRENT_QTD, 0);
        }
        write_dword_at(base + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        fence(Ordering::SeqCst);
        write_dword_at(base + QH_NEXT_QTD, qtd as u32);
    }

    fn poll_interrupt(
        &mut self,
        slot: u8,
        _toggle: bool,
        out: &mut [u8],
    ) -> Result<Option<usize>, UsbError> {
        let index = slot as usize;
        if index >= INTR_SLOTS || out.is_empty() {
            return Err(UsbError::NoDevice);
        }
        let pipe = *self.pipes.get(index).ok_or(UsbError::NoDevice)?;
        if !pipe.active {
            return Err(UsbError::NoDevice);
        }
        self.interrupt_polls[index] = self.interrupt_polls[index].saturating_add(1);
        let length = out.len().min(pipe.max_packet.max(1) as usize);
        let token_offset = index * INTR_SLOT_STRIDE + INTR_QTD_OFFSET + QTD_TOKEN;

        if self.mem.read_dword(PAGE_INTR, token_offset) & QTD_ACTIVE != 0 {
            return Ok(None);
        }

        let token = self.mem.read_dword(PAGE_INTR, token_offset);
        if token == 0 {
            self.arm_interrupt(index, length, true);
            return Ok(None);
        }
        if let Some(error) = Self::qtd_error(token) {
            if !core::mem::replace(&mut self.interrupt_errors[index], true) {
                let (bus, device, function) = self.location;
                let overlay =
                    self.mem.read_dword(PAGE_INTR, index * INTR_SLOT_STRIDE + QH_OVERLAY_TOKEN);
                bootlog::log(&format!(
                    "USB: EHCI {:02x}:{:02x}.{} pipe {} qTD error {:?}: addr {}, ep {:#04x}, {}, token {:#010x} [{}], overlay {:#010x} [{}], FRINDEX {:#06x}, USBSTS {:#010x}\n",
                    bus,
                    device,
                    function,
                    index,
                    error,
                    pipe.target.address,
                    pipe.endpoint,
                    pipe.target.speed.name(),
                    token,
                    qtd_flags(token),
                    overlay,
                    qtd_flags(overlay),
                    self.regs.read_op(FRINDEX),
                    self.regs.read_op(USBSTS)
                ));
            }
            self.arm_interrupt(index, length, true);
            return Err(error);
        }
        self.interrupt_errors[index] = false;
        let overlay = self.mem.read_dword(
            PAGE_INTR,
            index * INTR_SLOT_STRIDE + QH_OVERLAY_TOKEN,
        );
        if overlay & QTD_ACTIVE != 0 {
            return Ok(None);
        }

        let remaining = (((token >> QTD_BYTES_SHIFT) & 0x7fff) as usize).min(length);
        let transferred = length - remaining;
        let buffer = self.mem.page(PAGE_INTR) + index * INTR_SLOT_STRIDE + INTR_BUF_OFFSET;
        for (offset, byte) in out.iter_mut().take(transferred).enumerate() {
            *byte = unsafe { read_volatile((buffer + offset) as *const u8) };
        }
        self.arm_interrupt(index, length, false);
        Ok(Some(transferred))
    }

    fn dump_interrupt_state(&self) {
        let frame_list = self.mem.page(PAGE_FRAME_LIST);
        let mut logged = false;
        for (slot, pipe) in self.pipes.iter().enumerate() {
            if !pipe.active || pipe.kind != PipeKind::Interrupt {
                continue;
            }
            if !logged {
                logged = true;
                let (bus, device, function) = self.location;
                bootlog::log(&format!(
                    "USB: EHCI {:02x}:{:02x}.{} periodic: base {:#010x}, readback {:#010x}, FRINDEX {:#06x}, USBCMD {:#010x}, USBSTS {:#010x}\n",
                    bus,
                    device,
                    function,
                    frame_list as u32,
                    self.regs.read_op(PERIODIC_LIST_BASE),
                    self.regs.read_op(FRINDEX),
                    self.regs.read_op(USBCMD),
                    self.regs.read_op(USBSTS)
                ));
            }
            let offset = slot * INTR_SLOT_STRIDE;
            let qh = self.mem.page(PAGE_INTR) + offset;
            let pointer = (qh as u32) | QH_TYPE_QH;
            let mut first = None;
            let mut stride = 0usize;
            let mut entries = 0usize;
            let mut last = 0usize;
            for entry in 0..1024usize {
                if self.mem.read_dword(PAGE_FRAME_LIST, entry * 4) != pointer {
                    continue;
                }
                if first.is_none() {
                    first = Some(entry);
                } else if stride == 0 {
                    stride = entry - last;
                }
                last = entry;
                entries += 1;
            }
            let slots = match first {
                Some(entry) if entries > 1 => {
                    format!("entry {} every {} ({} entries)", entry, stride, entries)
                }
                Some(entry) => format!("entry {} only", entry),
                None => String::from("chained"),
            };
            let ep_char = self.mem.read_dword(PAGE_INTR, offset + QH_EP_CHAR);
            let ep_cap = self.mem.read_dword(PAGE_INTR, offset + QH_EP_CAP);
            let microframe = self.interrupt_microframe[slot];
            let expected_cap = qh_ep_cap(pipe, microframe as usize);
            if ep_char != qh_ep_char(pipe) || ep_cap != expected_cap {
                bootlog::log(&format!(
                    "USB: EHCI pipe {} QH damaged: EP_CHAR {:#010x} expected {:#010x}, EP_CAP {:#010x} expected {:#010x}\n",
                    slot,
                    ep_char,
                    qh_ep_char(pipe),
                    ep_cap,
                    expected_cap
                ));
            }
            let canary = self.mem.read_dword(PAGE_INTR, offset + INTR_CANARY_OFFSET);
            if canary != INTR_CANARY {
                bootlog::log(&format!(
                    "USB: EHCI pipe {} slot canary {:#010x} expected {:#010x}\n",
                    slot, canary, INTR_CANARY
                ));
            }
            let (hub, port) = match split_target(pipe) {
                Some(tt) => (tt.hub_address, tt.port),
                None => (0, 0),
            };
            let qtd = offset + INTR_QTD_OFFSET;
            let token = self.mem.read_dword(PAGE_INTR, qtd + QTD_TOKEN);
            let buffer = self.mem.read_dword(PAGE_INTR, qtd + QTD_BUF0);
            let overlay = self.mem.read_dword(PAGE_INTR, offset + QH_OVERLAY_TOKEN);
            bootlog::log(&format!(
                "USB: EHCI pipe {}: addr {}, ep {:#04x}, {}, interval {} ms, TT hub {} port {}, microframe {}, S-mask {:#04x}, C-mask {:#04x}, mult {}, max packet {}, QH {:#010x}, EP_CHAR {:#010x}, EP_CAP {:#010x}, {}, polls {}, QH next {:#010x} current {:#010x} next qTD {:#010x} alt {:#010x}, qTD {:#010x} buf {:#010x} token {:#010x} [{}], overlay {:#010x} [{}]\n",
                slot,
                pipe.target.address,
                pipe.endpoint,
                pipe.target.speed.name(),
                pipe.interval,
                hub,
                port,
                microframe,
                ep_cap & 0xff,
                (ep_cap >> 8) & 0xff,
                (ep_cap >> 30) & 0x3,
                (ep_char >> QH_MP_LEN_SHIFT) & 0x7ff,
                qh as u32,
                ep_char,
                ep_cap,
                slots,
                self.interrupt_polls[slot],
                self.mem.read_dword(PAGE_INTR, offset + QH_NEXT),
                self.mem.read_dword(PAGE_INTR, offset + QH_CURRENT_QTD),
                self.mem.read_dword(PAGE_INTR, offset + QH_NEXT_QTD),
                self.mem.read_dword(PAGE_INTR, offset + QH_ALT_NEXT_QTD),
                (self.mem.page(PAGE_INTR) + qtd) as u32,
                buffer,
                token,
                qtd_flags(token),
                overlay,
                qtd_flags(overlay)
            ));
        }
    }

    fn bulk_transfer(&mut self, index: u8, pid: u32, length: usize) -> Result<usize, UsbError> {
        let per_pipe = *self.pipes.get(index as usize).ok_or(UsbError::NoDevice)?;
        if !per_pipe.active {
            return Err(UsbError::NoDevice);
        }
        if length > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        self.arm_bulk(per_pipe, length, pid);
        let result = self.await_completion(&[QTD_STATUS_OFFSET], BULK_TIMEOUT_MS);
        if result.is_err() {
            self.reset_toggle(index);
        }
        result?;
        let token = self.qtd_token_at(QTD_STATUS_OFFSET);
        self.pipes[index as usize].toggle = token & QTD_TOGGLE != 0;
        let remaining = ((token >> QTD_BYTES_SHIFT) & 0x7fff) as usize;
        Ok(length.saturating_sub(remaining))
    }

    fn arm_bulk(&self, pipe: Pipe, length: usize, pid: u32) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let qh = schedule + QH_OFFSET;
        let qtd = schedule + QTD_STATUS_OFFSET;
        let eps = match pipe.target.speed {
            DeviceSpeed::Low => QH_EPS_LOW,
            DeviceSpeed::Full => QH_EPS_FULL,
            DeviceSpeed::High | DeviceSpeed::Super => QH_EPS_HIGH,
        };
        let split = match pipe.target.route {
            Some(route) if route.needs_split(pipe.target.speed) => route.tt,
            _ => None,
        };
        let mut ep_char = (pipe.target.address as u32 & QH_DEV_ADDR_MASK)
            | ((pipe.endpoint as u32) << QH_EP_NUMBER_SHIFT)
            | eps
            | (pipe.max_packet as u32) << QH_MP_LEN_SHIFT;
        if split.is_none() {
            ep_char |= QH_RL_BULK;
        }
        write_dword_at(qh + QH_EP_CHAR, ep_char);
        let mut epcap = QH_MULT_ONE;
        if let Some(tt) = split {
            epcap |= (tt.hub_address as u32) << QH_EP_CAP_HUB_ADDR_SHIFT;
            epcap |= (tt.port as u32) << QH_EP_CAP_HUB_PORT_SHIFT;
        }
        write_dword_at(qh + QH_EP_CAP, epcap);
        write_dword_at(qh + QH_NEXT_QTD, qtd as u32);
        write_dword_at(qh + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        write_dword_at(
            qh + QH_OVERLAY_TOKEN,
            if pipe.toggle { QTD_TOGGLE } else { 0 },
        );
        for word in 0..QH_OVERLAY_WORDS {
            write_dword_at(qh + QH_OVERLAY_BUF0 + word * 4, 0);
        }

        let mut token = QTD_ACTIVE | pid | QTD_CERR | QTD_IOC;
        token |= (length as u32) << QTD_BYTES_SHIFT;
        if pipe.toggle {
            token |= QTD_TOGGLE;
        }
        write_dword_at(qtd + QTD_NEXT, QTD_TERMINATE);
        write_dword_at(qtd + 4, QTD_TERMINATE);
        write_dword_at(qtd + QTD_TOKEN, token);
        write_dword_at(qtd + QTD_BUF0, (self.mem.page(PAGE_DATA) + DESCRIPTOR_BUF_OFFSET) as u32);
        for word in 1..QTD_BUF_WORDS {
            write_dword_at(qtd + QTD_BUF0 + word * 4, 0);
        }
    }

    fn arm_control(&self, target: UsbTarget, first_qtd_offset: usize) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let qh = schedule + QH_OFFSET;
        let eps = match target.speed {
            DeviceSpeed::Low => QH_EPS_LOW,
            DeviceSpeed::Full => QH_EPS_FULL,
            DeviceSpeed::High | DeviceSpeed::Super => QH_EPS_HIGH,
        };
        let split = match target.route {
            Some(route) if route.needs_split(target.speed) => route.tt,
            _ => None,
        };
        let mut ep_char = (target.address as u32 & QH_DEV_ADDR_MASK)
            | eps
            | (target.max_packet as u32) << QH_MP_LEN_SHIFT
            | QH_DTC
            | QH_RL_CONTROL;
        if split.is_some() {
            ep_char |= QH_CTRL_FLAG;
        }
        write_dword_at(qh + QH_EP_CHAR, ep_char);
        let mut epcap = QH_MULT_ONE;
        if let Some(tt) = split {
            epcap |= (tt.hub_address as u32) << QH_EP_CAP_HUB_ADDR_SHIFT;
            epcap |= (tt.port as u32) << QH_EP_CAP_HUB_PORT_SHIFT;
        }
        write_dword_at(qh + QH_EP_CAP, epcap);
        write_dword_at(qh + QH_CURRENT_QTD, 0);
        write_dword_at(qh + QH_ALT_NEXT_QTD, QTD_TERMINATE);
        clear_qh_overlay(qh);
        let qtd = schedule + first_qtd_offset;
        fence(Ordering::SeqCst);
        write_dword_at(qh + QH_NEXT_QTD, qtd as u32);
        fence(Ordering::SeqCst);
        if !self.diagnosed.replace(true) {
            bootlog::log(&format!(
                "USB: EHCI first transfer: QH [{:#010x} {:#010x} {:#010x} {:#010x} {:#010x} {:#010x}], qTD [{:#010x} {:#010x} {:#010x} {:#010x}], USBCMD {:#010x}, USBSTS {:#010x}, ASYNCLISTADDR {:#010x}, PERIODICLISTBASE {:#010x}\n",
                self.mem.read_dword(PAGE_SCHEDULE, QH_NEXT),
                self.mem.read_dword(PAGE_SCHEDULE, QH_EP_CHAR),
                self.mem.read_dword(PAGE_SCHEDULE, QH_EP_CAP),
                self.mem.read_dword(PAGE_SCHEDULE, QH_CURRENT_QTD),
                self.mem.read_dword(PAGE_SCHEDULE, QH_NEXT_QTD),
                self.mem.read_dword(PAGE_SCHEDULE, QH_ALT_NEXT_QTD),
                self.mem.read_dword(PAGE_SCHEDULE, first_qtd_offset + QTD_NEXT),
                self.mem.read_dword(PAGE_SCHEDULE, first_qtd_offset + 4),
                self.mem.read_dword(PAGE_SCHEDULE, first_qtd_offset + QTD_TOKEN),
                self.mem.read_dword(PAGE_SCHEDULE, first_qtd_offset + QTD_BUF0),
                self.regs.read_op(USBCMD),
                self.regs.read_op(USBSTS),
                self.regs.read_op(ASYNC_LIST_ADDR),
                self.regs.read_op(PERIODIC_LIST_BASE)
            ));
        }
    }

    fn fill_qtd(
        &self,
        offset: usize,
        pid: u32,
        length: u16,
        toggle: bool,
        next: Option<usize>,
        buffer: Option<usize>,
    ) {
        let schedule = self.mem.page(PAGE_SCHEDULE);
        let qtd = schedule + offset;
        let next_value = match next {
            Some(target) => (schedule + target) as u32,
            None => QTD_TERMINATE,
        };
        write_dword_at(qtd + QTD_NEXT, next_value);
        write_dword_at(qtd + 4, QTD_TERMINATE);
        let mut token =
            QTD_ACTIVE | pid | QTD_CERR | (length as u32) << QTD_BYTES_SHIFT | QTD_IOC;
        if toggle {
            token |= QTD_TOGGLE;
        }
        write_dword_at(qtd + QTD_TOKEN, token);
        for word in 0..QTD_BUF_WORDS {
            let value = if word == 0 { buffer.unwrap_or(0) } else { 0 };
            write_dword_at(qtd + QTD_BUF0 + word * 4, value as u32);
        }
    }

    fn control_timeout(&self) -> u64 {
        self.budget.control_timeout_ms(TRANSFER_TIMEOUT_MS)
    }

    fn await_completion(&self, chain: &[usize], timeout_ms: u64) -> Result<(), UsbError> {
        let last = *chain.last().ok_or(UsbError::Buffer)?;
        let finished = self.wait_for(timeout_ms, || {
            self.qtd_error_at(last).is_some()
                || self.qtd_token_at(last) & QTD_ACTIVE == 0
                || chain
                    .iter()
                    .any(|offset| *offset != last && self.qtd_error_at(*offset).is_some())
        });
        if !finished {
            self.dump_transfer(chain);
            return Err(UsbError::Timeout);
        }
        for offset in chain {
            if let Some(error) = self.qtd_error_at(*offset) {
                self.dump_transfer(chain);
                return Err(error);
            }
        }
        Ok(())
    }

    fn qtd_token_at(&self, offset: usize) -> u32 {
        self.mem.read_dword(PAGE_SCHEDULE, offset + QTD_TOKEN)
    }

    fn qtd_error_at(&self, offset: usize) -> Option<UsbError> {
        Self::qtd_error(self.qtd_token_at(offset))
    }

    fn dump_transfer(&self, chain: &[usize]) {
        let mut tokens = String::new();
        for offset in chain {
            if !tokens.is_empty() {
                tokens.push(' ');
            }
            tokens.push_str(&format!("{:08x}", self.qtd_token_at(*offset)));
        }
        bootlog::log(&format!(
            "USB: EHCI transfer stalled: qTD [{}], QH overlay {:#010x}, ep {:#010x}, USBCMD {:#010x}, USBSTS {:#010x}\n",
            tokens,
            self.mem.read_dword(PAGE_SCHEDULE, QH_OVERLAY_TOKEN),
            self.mem.read_dword(PAGE_SCHEDULE, QH_EP_CHAR),
            self.regs.read_op(USBCMD),
            self.regs.read_op(USBSTS)
        ));
        bootlog::log(&format!(
            "USB: EHCI QH detail: next {:#010x}, cap {:#010x}, curr {:#010x}, next_qtd {:#010x}, alt {:#010x}, async_addr {:#010x}\n",
            self.mem.read_dword(PAGE_SCHEDULE, QH_NEXT),
            self.mem.read_dword(PAGE_SCHEDULE, QH_EP_CAP),
            self.mem.read_dword(PAGE_SCHEDULE, QH_CURRENT_QTD),
            self.mem.read_dword(PAGE_SCHEDULE, QH_NEXT_QTD),
            self.mem.read_dword(PAGE_SCHEDULE, QH_ALT_NEXT_QTD),
            self.regs.read_op(ASYNC_LIST_ADDR)
        ));
        if let Some(first) = chain.first() {
            bootlog::log(&format!(
                "USB: EHCI first qTD: next {:#010x}, alt {:#010x}, token {:#010x}, buf {:#010x}, anchor next {:#010x}\n",
                self.mem.read_dword(PAGE_SCHEDULE, first + QTD_NEXT),
                self.mem.read_dword(PAGE_SCHEDULE, first + 4),
                self.mem.read_dword(PAGE_SCHEDULE, first + QTD_TOKEN),
                self.mem.read_dword(PAGE_SCHEDULE, first + QTD_BUF0),
                self.mem.read_dword(PAGE_ANCHOR, QH_NEXT)
            ));
        }
    }

    fn qtd_error(token: u32) -> Option<UsbError> {
        if token & QTD_HALT == 0 {
            return None;
        }
        Some(if token & QTD_BABBLE != 0 {
            UsbError::Babble
        } else if token & QTD_XACT_ERR != 0 {
            UsbError::Transaction
        } else if token & QTD_BUF_ERR != 0 {
            UsbError::Buffer
        } else {
            UsbError::Halted
        })
    }

    fn write_setup(&self, setup: SetupPacket) {
        self.write_buffer(SETUP_BUF_OFFSET, &setup.encode());
    }

    fn write_buffer(&self, offset: usize, bytes: &[u8]) {
        let data_page = self.mem.page(PAGE_DATA);
        for (index, byte) in bytes.iter().enumerate() {
            unsafe { write_volatile((data_page + offset + index) as *mut u8, *byte) };
        }
    }

    fn transfer_read(
        &self,
        target: UsbTarget,
        setup: SetupPacket,
        out: &mut [u8],
    ) -> Result<(), UsbError> {
        if out.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        self.write_setup(setup);
        let data_page = self.mem.page(PAGE_DATA);
        let schedule = self.mem.page(PAGE_SCHEDULE);
        self.fill_qtd(
            QTD_SETUP_OFFSET,
            QTD_PID_SETUP,
            SETUP_PACKET_SIZE as u16,
            false,
            Some(QTD_DATA_OFFSET),
            Some(data_page + SETUP_BUF_OFFSET),
        );
        self.fill_qtd(
            QTD_DATA_OFFSET,
            QTD_PID_IN,
            out.len() as u16,
            true,
            Some(QTD_STATUS_OFFSET),
            Some(data_page + DESCRIPTOR_BUF_OFFSET),
        );
        self.fill_qtd(QTD_STATUS_OFFSET, QTD_PID_OUT, 0, true, None, None);
        let chain: &[usize] = if out.is_empty() {
            write_dword_at(
                schedule + QTD_SETUP_OFFSET + QTD_NEXT,
                (schedule + QTD_STATUS_OFFSET) as u32,
            );
            &[QTD_SETUP_OFFSET, QTD_STATUS_OFFSET]
        } else {
            &[QTD_SETUP_OFFSET, QTD_DATA_OFFSET, QTD_STATUS_OFFSET]
        };
        self.arm_control(target, QTD_SETUP_OFFSET);
        self.await_completion(chain, self.control_timeout())?;
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = unsafe {
                read_volatile((data_page + DESCRIPTOR_BUF_OFFSET + index) as *const u8)
            };
        }
        Ok(())
    }

    fn transfer_write(&self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError> {
        self.write_setup(setup);
        let data_page = self.mem.page(PAGE_DATA);
        self.fill_qtd(
            QTD_SETUP_OFFSET,
            QTD_PID_SETUP,
            SETUP_PACKET_SIZE as u16,
            false,
            Some(QTD_STATUS_OFFSET),
            Some(data_page + SETUP_BUF_OFFSET),
        );
        self.fill_qtd(QTD_STATUS_OFFSET, QTD_PID_IN, 0, true, None, None);
        self.arm_control(target, QTD_SETUP_OFFSET);
        self.await_completion(
            &[QTD_SETUP_OFFSET, QTD_STATUS_OFFSET],
            self.control_timeout(),
        )
    }

    fn transfer_write_data(
        &self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        if data.len() > DESCRIPTOR_BUF_SIZE {
            return Err(UsbError::Buffer);
        }
        if data.is_empty() {
            return self.transfer_write(target, setup);
        }
        self.write_setup(setup);
        self.write_buffer(DESCRIPTOR_BUF_OFFSET, data);
        let data_page = self.mem.page(PAGE_DATA);
        self.fill_qtd(
            QTD_SETUP_OFFSET,
            QTD_PID_SETUP,
            SETUP_PACKET_SIZE as u16,
            false,
            Some(QTD_DATA_OFFSET),
            Some(data_page + SETUP_BUF_OFFSET),
        );
        self.fill_qtd(
            QTD_DATA_OFFSET,
            QTD_PID_OUT,
            data.len() as u16,
            true,
            Some(QTD_STATUS_OFFSET),
            Some(data_page + DESCRIPTOR_BUF_OFFSET),
        );
        self.fill_qtd(QTD_STATUS_OFFSET, QTD_PID_IN, 0, true, None, None);
        self.arm_control(target, QTD_SETUP_OFFSET);
        self.await_completion(
            &[QTD_SETUP_OFFSET, QTD_DATA_OFFSET, QTD_STATUS_OFFSET],
            self.control_timeout(),
        )
    }

    fn power_ports(&self, port_count: usize) {
        bootlog::log(&format!(
            "USB: EHCI ports before power: {}\n",
            self.port_snapshot(port_count)
        ));
        let mut changed = false;
        for port in 0..port_count {
            if self.regs.read_port_sc(port) & PORT_SC_PPOWER == 0 {
                self.regs.set_port_sc_bits(port, PORT_SC_PPOWER);
                changed = true;
            }
        }
        if changed {
            delay_ms(PORT_POWER_MS);
        }
        let mut waited = 0;
        while waited < PORT_ATTACH_POLL_MS * PORT_ATTACH_POLLS as u64
            && self.connected_ports(port_count) == 0
        {
            delay_ms(PORT_ATTACH_POLL_MS);
            waited += PORT_ATTACH_POLL_MS;
        }
        bootlog::log(&format!(
            "USB: EHCI ports after {} ms: {}\n",
            waited,
            self.port_snapshot(port_count)
        ));
    }

    fn connected_ports(&self, port_count: usize) -> usize {
        (0..port_count)
            .filter(|port| self.regs.read_port_sc(*port) & PORT_SC_CONNECT != 0)
            .count()
    }

    fn port_snapshot(&self, port_count: usize) -> String {
        let mut text = String::new();
        for port in 0..port_count {
            if port > 0 {
                text.push(' ');
            }
            text.push_str(&format!("{:08x}", self.regs.read_port_sc(port)));
        }
        text
    }

    fn trace_ports(&self, port_count: usize) -> usize {
        let mut powered = 0;
        let mut connected = 0;
        for port in 0..port_count {
            let status = self.regs.read_port_sc(port);
            if status & PORT_SC_PPOWER != 0 {
                powered += 1;
            }
            if status & PORT_SC_CONNECT != 0 {
                connected += 1;
            }
            if status & (PORT_SC_CONNECT | PORT_SC_PED | PORT_SC_POWNER) != 0 {
                bootlog::log(&format!(
                    "USB: EHCI port {}: PORTSC {:#010x} ({})\n",
                    port,
                    status,
                    port_state(status)
                ));
            }
        }
        bootlog::log(&format!(
            "USB: EHCI: {} port(s), {} powered, {} connected\n",
            port_count, powered, connected
        ));
        connected
    }

    fn hand_to_companion(&mut self, port: usize) -> bool {
        let before = self.regs.read_port_sc(port);
        self.regs.write_port_sc(
            port,
            (before | PORT_SC_POWNER) & !(PORT_SC_CSC | PORT_SC_PED | PORT_SC_PRESET),
        );
        delay_ms(PORT_SETTLE_MS);
        let status = self.regs.read_port_sc(port);
        if status & PORT_SC_POWNER != 0 {
            self.handovers += 1;
            bootlog::log(&format!(
                "USB: EHCI port {}: {} device handed to companion controller\n",
                port,
                port_state(before)
            ));
            true
        } else {
            bootlog::log(&format!(
                "USB: EHCI port {}: companion handover rejected, PORTSC {:#010x} ({})\n",
                port,
                status,
                port_state(status)
            ));
            false
        }
    }

    fn scan_ports(&mut self, port_count: usize, trace: bool, progress: &mut dyn FnMut()) {
        self.power_ports(port_count);
        if trace {
            self.trace_ports(port_count);
        }
        for port in 0..port_count {
            if self.budget.expired() {
                bootlog::log(&format!(
                    "USB: EHCI scan budget exhausted, {} port(s) not scanned\n",
                    port_count - port
                ));
                break;
            }
            let status = self.regs.read_port_sc(port);
            if status & PORT_SC_CONNECT == 0 {
                self.claimed &= !(1 << port);
                continue;
            }
            if status & PORT_SC_POWNER != 0 {
                self.claimed |= 1 << port;
                continue;
            }
            if self.claimed & (1 << port) != 0 {
                continue;
            }
            if self.regs.read_port_sc(port) & PORT_SC_PED == 0 {
                self.regs.set_port_sc_bits(port, PORT_SC_PRESET);
                delay_ms(PORT_RESET_HOLD_MS);
                self.regs.clear_port_sc_bits(port, PORT_SC_PRESET);
                delay_ms(PORT_SETTLE_MS);
                if self.regs.read_port_sc(port) & PORT_SC_PED == 0 {
                    let status = self.regs.read_port_sc(port);
                    if status & PORT_SC_CONNECT == 0 {
                        bootlog::log(&format!(
                            "USB: EHCI port {}: device left during reset, PORTSC {:#010x}\n",
                            port, status
                        ));
                    } else if self.hand_to_companion(port) {
                        self.claimed |= 1 << port;
                    } else {
                        bootlog::log(&format!(
                            "USB: EHCI port {}: not enabled after reset, PORTSC {:#010x} ({})\n",
                            port,
                            status,
                            port_state(status)
                        ));
                    }
                    continue;
                }
            }
            bootlog::log(&format!(
                "USB: EHCI port {}: high-speed device connected\n",
                port
            ));
            for attempt in 1..=2u32 {
                progress();
                match enumerate(self, DeviceSpeed::High, None, port as u8 + 1) {
                    Ok(_) => {
                        self.claimed |= 1 << port;
                        break;
                    }
                    Err(error) => {
                        let status = self.regs.read_port_sc(port);
                        bootlog::log(&format!(
                            "USB: EHCI port {}: attempt {} of 2: {:?}, PORTSC {:#010x} ({})\n",
                            port,
                            attempt,
                            error,
                            status,
                            port_state(status)
                        ));
                        if self.regs.read_op(USBSTS) & USBSTS_HSE != 0 {
                            bootlog::log("USB: EHCI HSE detected, resetting controller\n");
                            self.halt();
                            if self.reset() {
                                self.init_schedule();
                                if self.run() {
                                    self.enable_async();
                                }
                            }
                        }
                        delay_ms(PORT_RETRY_DELAY_MS);
                        progress();
                    }
                }
            }
        }
    }
}

fn status_flags(status: u32) -> alloc::string::String {
    let mut flags: Vec<&str> = Vec::new();
    if status & USBSTS_USBINT != 0 {
        flags.push("interrupt");
    }
    if status & USBSTS_USBERRINT != 0 {
        flags.push("error");
    }
    if status & USBSTS_PCD != 0 {
        flags.push("port-change");
    }
    if status & USBSTS_FLR != 0 {
        flags.push("frame-rollover");
    }
    if status & USBSTS_HSE != 0 {
        flags.push("host-system-error");
    }
    if status & USBSTS_IAA != 0 {
        flags.push("async-advance");
    }
    if status & USBSTS_HALT != 0 {
        flags.push("halted");
    }
    if status & USBSTS_PS != 0 {
        flags.push("periodic");
    }
    if status & USBSTS_ASS != 0 {
        flags.push("async");
    }
    flags.join(", ")
}

fn qtd_flags(token: u32) -> alloc::string::String {
    let mut flags: Vec<&str> = Vec::new();
    if token & QTD_ACTIVE != 0 {
        flags.push("active");
    }
    if token & QTD_HALT != 0 {
        flags.push("halted");
    }
    if token & QTD_BUF_ERR != 0 {
        flags.push("buffer-error");
    }
    if token & QTD_BABBLE != 0 {
        flags.push("babble");
    }
    if token & QTD_XACT_ERR != 0 {
        flags.push("xact-error");
    }
    if token & QTD_MISSED != 0 {
        flags.push("missed-microframe");
    }
    if token & QTD_SPLIT_STATE != 0 {
        flags.push("complete-split");
    }
    if token & QTD_PING_STATE != 0 {
        flags.push("ping-error");
    }
    let remaining = (token >> QTD_BYTES_SHIFT) & 0x7fff;
    if flags.is_empty() {
        return format!("{} byte(s) left", remaining);
    }
    format!("{}, {} byte(s) left", flags.join(", "), remaining)
}

fn port_state(status: u32) -> alloc::string::String {
    let mut flags: Vec<&str> = Vec::new();
    if status & PORT_SC_CONNECT != 0 {
        flags.push("connected");
    }
    if status & PORT_SC_PED != 0 {
        flags.push("enabled");
    }
    if status & PORT_SC_PPOWER != 0 {
        flags.push("powered");
    }
    if status & PORT_SC_POWNER != 0 {
        flags.push("companion-owned");
    }
    if status & PORT_SC_PRESET != 0 {
        flags.push("resetting");
    }
    if status & PORT_SC_LINE_K != 0 {
        flags.push("line-k");
    }
    if status & PORT_SC_LINE_J != 0 {
        flags.push("line-j");
    }
    flags.join(", ")
}

fn periodic_period(speed: DeviceSpeed, interval: u8) -> usize {
    let frames = match speed {
        DeviceSpeed::High | DeviceSpeed::Super => {
            let microframes = 1usize << (interval.clamp(1, 16) as u32 - 1);
            (microframes / 8).max(1)
        }
        DeviceSpeed::Full | DeviceSpeed::Low => (interval as usize).max(1),
    };
    let frames = frames.min(128);
    1usize << frames.ilog2()
}

fn legacy_handoff(controller: &UsbController, eecp: u8) {
    if eecp == 0 {
        bootlog::log("USB: EHCI legacy capability not found, EECP 0x00\n");
        return;
    }
    if eecp < 0x40 || eecp > 0xFB {
        bootlog::log(&format!(
            "USB: EHCI legacy capability offset {:#04x} is outside config space\n",
            eecp
        ));
        return;
    }
    let leg_sup = read_config_u32(controller.bus, controller.device, controller.function, eecp);
    if (leg_sup & LEGSUP_ID_MASK) as u8 != EOC_ID_LEGACY {
        bootlog::log(&format!(
            "USB: EHCI legacy capability at {:#04x} has id {:#04x}\n",
            eecp,
            leg_sup & LEGSUP_ID_MASK
        ));
        return;
    }
    let leg_ctl = read_config_u32(controller.bus, controller.device, controller.function, eecp + 4);
    if leg_ctl != 0 {
        write_config_u32(controller.bus, controller.device, controller.function, eecp + 4, 0);
        bootlog::log(&format!(
            "USB: EHCI legacy SMI enables cleared, USBLEGCTLSTS {:#010x}\n",
            leg_ctl
        ));
    }
    if leg_sup & LEGSUP_BIOS_OWNED == 0 {
        bootlog::log("USB: EHCI legacy handoff not required\n");
        return;
    }
    write_config_u32(
        controller.bus,
        controller.device,
        controller.function,
        eecp,
        leg_sup | LEGSUP_OS_OWNED,
    );
    write_config_u32(controller.bus, controller.device, controller.function, eecp + 4, 0);
    let released = block_on(wait_until(HANDOFF_TIMEOUT_MS, || {
        let state = read_config_u32(controller.bus, controller.device, controller.function, eecp);
        if state & LEGSUP_BIOS_OWNED == 0 {
            Some(true)
        } else {
            None
        }
    }));
    if released {
        bootlog::log("USB: EHCI legacy handoff complete\n");
    } else {
        let state = read_config_u32(controller.bus, controller.device, controller.function, eecp);
        bootlog::log(&format!(
            "USB: EHCI legacy handoff timed out, USBLEGSUP {:#010x}\n",
            state
        ));
    }
}

pub fn init(controller: &UsbController, budget: Budget, progress: &mut dyn FnMut()) -> Option<EhciHost> {
    let regs = EhciRegs::new(controller.base as usize);
    let hcsparams = regs.read32(CAP_HC_S_PARAMS);
    let hccparams = regs.read32(CAP_HC_C_PARAMS);
    let port_count = (hcsparams & HC_S_PARAMS_PORTS_MASK) as usize;
    bootlog::log(&format!(
        "USB: EHCI {}:{:02X}.{} MMIO {:#x}, {} port(s), HCSPARAMS {:#010x} (PPC {}, companion controllers {}), HCCPARAMS {:#010x} (64-bit {}, EECP {:#04x})\n",
        controller.bus,
        controller.device,
        controller.function,
        controller.base,
        port_count,
        hcsparams,
        (hcsparams & HC_S_PARAMS_PPC != 0) as u8,
        (hcsparams >> HC_S_PARAMS_N_CC_SHIFT) & HC_S_PARAMS_N_CC_MASK,
        hccparams,
        (hccparams & HC_C_PARAMS_64BIT != 0) as u8,
        ((hccparams & HC_C_PARAMS_EECP_MASK) >> HC_C_PARAMS_EECP_SHIFT) as u8
    ));

    let mem = match DmaMemory::new(PAGE_COUNT) {
        Some(mem) => mem,
        None => {
            bootlog::log("USB: EHCI failed to allocate schedule memory\n");
            return None;
        }
    };
    bootlog::log(&format!(
        "USB: EHCI {}:{:02X}.{} DMA {:#010x}..{:#010x}\n",
        controller.bus,
        controller.device,
        controller.function,
        mem.page(0),
        mem.page(PAGE_COUNT - 1) + PAGE_BYTES - 1
    ));
    if mem.page(PAGE_COUNT - 1) + PAGE_BYTES > 0x1_0000_0000 {
        bootlog::log("USB: EHCI DMA memory is above 4 GiB, controller disabled\n");
        return None;
    }
    let mut host = EhciHost {
        regs,
        location: (controller.bus, controller.device, controller.function),
        mem,
        addresses: AddressPool::new(MAX_DEVICE_ADDRESS),
        devices: Vec::new(),
        pipes: Vec::new(),
        claimed: 0,
        attach_reported: 0,
        handovers: 0,
        diagnosed: Cell::new(false),
        interrupt_polls: [0; INTR_SLOTS],
        interrupt_errors: [false; INTR_SLOTS],
        interrupt_microframe: [0; INTR_SLOTS],
        budget,
    };

    let eecp = ((hccparams & HC_C_PARAMS_EECP_MASK) >> HC_C_PARAMS_EECP_SHIFT) as u8;
    legacy_handoff(controller, eecp);
    host.halt();
    if !host.reset() {
        bootlog::log("USB: EHCI reset incomplete, controller disabled\n");
        return None;
    }
    host.init_schedule();
    if !host.run() {
        return None;
    }
    host.enable_async();
    host.idle_check();
    host.scan_ports(port_count, true, progress);

    Some(host)
}
