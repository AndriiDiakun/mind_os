use alloc::string::String;
use alloc::vec::Vec;

use super::cmos;
use super::i18n::{tr, Msg};
use super::sync::SpinMutex;

const CAPACITY: usize = 64;

#[derive(Clone)]
pub enum EventText {
    Msg(Msg),
    Drive { id: u8, suffix: Msg },
    DriveModel { id: u8, model: String },
    Text(String),
}

impl EventText {
    pub fn resolve(&self) -> String {
        match self {
            Self::Msg(msg) => String::from(tr(*msg)),
            Self::Drive { id, suffix } => {
                let mut text = String::from(tr(Msg::EventDrivePrefix));
                text.push((b'A' + (id % 26)) as char);
                text.push_str(tr(*suffix));
                text
            }
            Self::DriveModel { id, model } => {
                let mut text = String::from(tr(Msg::EventDrivePrefix));
                text.push((b'A' + (id % 26)) as char);
                text.push_str(": ");
                text.push_str(model);
                text
            }
            Self::Text(text) => text.clone(),
        }
    }
}

#[derive(Clone)]
pub struct Event {
    pub secs: u32,
    pub text: EventText,
    pub warn: bool,
}

static EVENTS: SpinMutex<Vec<Event>> = SpinMutex::new(Vec::new());

pub fn record_msg(msg: Msg) {
    push(EventText::Msg(msg), false);
}

pub fn record_event(text: EventText) {
    push(text, false);
}

pub fn warn(text: String) {
    push(EventText::Text(text), true);
}

pub fn warn_msg(msg: Msg) {
    push(EventText::Msg(msg), true);
}

fn push(text: EventText, warn: bool) {
    if matches!(&text, EventText::Text(value) if value.is_empty()) {
        return;
    }
    let secs = cmos::seconds_of_day();
    let mut events = EVENTS.lock();
    if events.len() >= CAPACITY {
        events.remove(0);
    }
    events.push(Event { secs, text, warn });
}

pub fn recent(count: usize) -> Vec<Event> {
    let events = EVENTS.lock();
    let start = events.len().saturating_sub(count);
    events[start..].to_vec()
}
