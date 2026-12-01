use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::PortLocation;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

const CAPACITY: usize = 96;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Attach,
    Detach,
    Storage,
    Vfs,
    Boot,
}

impl EventKind {
    fn label(self) -> &'static str {
        match self {
            Self::Attach => "attach",
            Self::Detach => "detach",
            Self::Storage => "storage",
            Self::Vfs => "vfs",
            Self::Boot => "boot",
        }
    }
}

#[derive(Clone, Copy)]
pub enum EventData {
    None,
    Ok,
    Failed(UsbError),
    Count(u32),
    Millis(u32),
    Drives { total: u32, added: u32 },
    Boot(u8),
}

#[derive(Clone, Copy)]
pub struct Event {
    pub uptime_ms: u64,
    pub kind: EventKind,
    pub host: u8,
    pub location: Option<PortLocation>,
    pub address: u8,
    pub stage: &'static str,
    pub data: EventData,
}

impl Event {
    pub fn line(self) -> String {
        let location = match self.location {
            Some(location) => location.label(),
            None => String::from("-"),
        };
        let detail = match self.data {
            EventData::None => String::new(),
            EventData::Ok => String::from(" ok"),
            EventData::Failed(error) => format!(" failed {:?}", error),
            EventData::Count(value) => format!(" {}", value),
            EventData::Millis(value) => format!(" {} ms", value),
            EventData::Drives { total, added } => format!(" drives {} +{}", total, added),
            EventData::Boot(id) => format!(" boot {}", (b'A' + id % 26) as char),
        };
        format!(
            "{:>8} ms {:<8} host {} {} addr {}{} [{}]",
            self.uptime_ms,
            self.kind.label(),
            self.host,
            location,
            self.address,
            detail,
            self.stage
        )
    }
}

static EVENTS: SpinMutex<Vec<Event>> = SpinMutex::new(Vec::new());

pub fn record(
    kind: EventKind,
    host: u8,
    location: Option<PortLocation>,
    address: u8,
    stage: &'static str,
    data: EventData,
) {
    let event = Event {
        uptime_ms: timer::uptime_ms(),
        kind,
        host,
        location,
        address,
        stage,
        data,
    };
    let Some(mut events) = EVENTS.try_lock() else {
        return;
    };
    if events.len() >= CAPACITY {
        events.remove(0);
    }
    events.push(event);
}

pub fn record_vfs(total: usize, added: usize, boot: Option<u8>) {
    record(
        EventKind::Vfs,
        0,
        None,
        0,
        "rescan",
        EventData::Drives {
            total: total as u32,
            added: added as u32,
        },
    );
    if let Some(id) = boot {
        record(EventKind::Boot, 0, None, id, "rebind", EventData::Boot(id));
    }
}

pub fn recent(count: usize) -> Vec<Event> {
    let Some(events) = EVENTS.try_lock() else {
        return Vec::new();
    };
    let start = events.len().saturating_sub(count);
    events[start..].to_vec()
}

pub fn count() -> usize {
    EVENTS.try_lock().map_or(0, |events| events.len())
}
