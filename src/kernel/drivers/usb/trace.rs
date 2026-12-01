use alloc::format;
use alloc::string::String;

use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::events::{self, EventData, EventKind};
use crate::kernel::drivers::usb::host::PortLocation;
use crate::kernel::utils::{bootlog, timer};

pub struct AttachTrace {
    kind: &'static str,
    event_kind: EventKind,
    host: u8,
    location: PortLocation,
    address: u8,
    started: u64,
    last: u64,
}

impl AttachTrace {
    pub fn new(
        kind: &'static str,
        event_kind: EventKind,
        host: u8,
        location: PortLocation,
        address: u8,
    ) -> Self {
        let now = timer::uptime_ms();
        bootlog::log(&format!(
            "USB: {} addr {}: attach start ({})\n",
            kind,
            address,
            location.label()
        ));
        events::record(
            event_kind,
            host,
            Some(location),
            address,
            "start",
            EventData::None,
        );
        Self {
            kind,
            event_kind,
            host,
            location,
            address,
            started: now,
            last: now,
        }
    }

    pub fn stage(&mut self, stage: &'static str) {
        self.emit(stage, String::new(), EventData::None);
    }

    pub fn fail(&mut self, stage: &'static str, error: UsbError) {
        self.emit(stage, format!(" failed ({:?})", error), EventData::Failed(error));
    }

    pub fn done(&mut self) {
        self.emit("done", String::from(" ok"), EventData::Ok);
    }

    fn emit(&mut self, stage: &'static str, detail: String, data: EventData) {
        let now = timer::uptime_ms();
        let delta = now.saturating_sub(self.last);
        let total = now.saturating_sub(self.started);
        bootlog::log(&format!(
            "USB: {} addr {}: {} (+{} ms, total {} ms){}\n",
            self.kind, self.address, stage, delta, total, detail
        ));
        events::record(
            self.event_kind,
            self.host,
            Some(self.location),
            self.address,
            stage,
            data,
        );
        self.last = now;
    }
}
