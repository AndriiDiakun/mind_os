use super::port::{inb, outb};
use super::timer;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

const INDEX: u16 = 0x70;
const DATA: u16 = 0x71;
const REG_A: u8 = 0x0A;
const REG_B: u8 = 0x0B;
const REG_SECOND: u8 = 0x00;
const REG_MINUTE: u8 = 0x02;
const REG_HOUR: u8 = 0x04;
const REG_DAY: u8 = 0x07;
const REG_MONTH: u8 = 0x08;
const REG_YEAR: u8 = 0x09;
const REG_CENTURY: u8 = 0x32;
const UIP: u8 = 1 << 7;
const DM_BINARY: u8 = 1 << 2;
const HOUR_24: u8 = 1 << 1;
const HOUR_PM: u8 = 1 << 7;
const UIP_WAIT_TSC: u64 = 1 << 33;
const MIN_YEAR: u16 = 1980;
const MAX_YEAR: u16 = 2107;
const READ_ATTEMPTS: usize = 4;
const CLOCK_CACHE_MS: u64 = 200;

static CLOCK: AtomicU32 = AtomicU32::new(u32::MAX);
static CLOCK_AT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

pub fn read(index: u8) -> u8 {
    unsafe {
        outb(INDEX, index);
        inb(DATA)
    }
}

pub fn update_in_progress() -> bool {
    read(REG_A) & UIP != 0
}

pub fn wait_uip(expected: bool) -> bool {
    let deadline = timer::read_tsc().wrapping_add(UIP_WAIT_TSC);
    while update_in_progress() != expected {
        if timer::read_tsc() >= deadline {
            return false;
        }
        spin_loop();
    }
    true
}

pub fn seconds_of_day() -> u32 {
    if !timer::has_time_source() {
        return read_seconds_of_day();
    }
    let now = timer::uptime_ms();
    let cached = CLOCK.load(Ordering::Relaxed);
    if cached != u32::MAX
        && now.saturating_sub(CLOCK_AT.load(Ordering::Relaxed)) < CLOCK_CACHE_MS
    {
        return cached;
    }
    let value = read_seconds_of_day();
    CLOCK.store(value, Ordering::Relaxed);
    CLOCK_AT.store(now, Ordering::Relaxed);
    value
}

fn read_seconds_of_day() -> u32 {
    let mut previous = None;
    let mut last = 0;
    for _ in 0..READ_ATTEMPTS {
        let _ = wait_uip(false);
        let status = read(REG_B);
        let bcd = status & DM_BINARY == 0;
        let hour = decode_hour(status, read(REG_HOUR), bcd);
        let minute = decode(bcd, read(REG_MINUTE)) as u8;
        let second = decode(bcd, read(REG_SECOND)) as u8;
        if hour >= 24 || minute >= 60 || second >= 60 {
            continue;
        }
        let value = u32::from(hour) * 3600 + u32::from(minute) * 60 + u32::from(second);
        if previous == Some(value) {
            return value;
        }
        previous = Some(value);
        last = value;
    }
    last
}

fn decode_hour(status: u8, raw: u8, bcd: bool) -> u8 {
    if status & HOUR_24 != 0 {
        (decode(bcd, raw & !HOUR_PM) % 24) as u8
    } else {
        let hour = (decode(bcd, raw & !HOUR_PM) % 12) as u8;
        if raw & HOUR_PM != 0 {
            hour + 12
        } else {
            hour
        }
    }
}

pub fn now() -> Option<DateTime> {
    let mut reading = read_datetime();
    for _ in 1..READ_ATTEMPTS {
        let next = read_datetime();
        if reading == next {
            break;
        }
        reading = next;
    }
    is_valid(&reading).then_some(reading)
}

fn read_datetime() -> DateTime {
    let _ = wait_uip(false);
    let status = read(REG_B);
    let bcd = status & DM_BINARY == 0;
    let hour_raw = read(REG_HOUR);
    let hour = u32::from(decode_hour(status, hour_raw, bcd));
    let year_two = decode(bcd, read(REG_YEAR));
    let century = decode(bcd, read(REG_CENTURY));
    let year = if (19..=21).contains(&century) {
        century * 100 + year_two
    } else {
        2000 + year_two
    };
    DateTime {
        year: year as u16,
        month: decode(bcd, read(REG_MONTH)) as u8,
        day: decode(bcd, read(REG_DAY)) as u8,
        hour: hour as u8,
        minute: decode(bcd, read(REG_MINUTE)) as u8,
        second: decode(bcd, read(REG_SECOND)) as u8,
    }
}

fn is_valid(value: &DateTime) -> bool {
    (MIN_YEAR..=MAX_YEAR).contains(&value.year)
        && (1..=12).contains(&value.month)
        && (1..=31).contains(&value.day)
        && value.hour < 24
        && value.minute < 60
        && value.second < 60
}

fn decode(bcd: bool, value: u8) -> u32 {
    if bcd {
        u32::from(value >> 4) * 10 + u32::from(value & 0x0F)
    } else {
        u32::from(value)
    }
}
