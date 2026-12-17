#[cfg(not(test))]
use alloc::format;
#[cfg(not(test))]
use crate::kernel::utils::{bootlog, sync::SpinMutex, timer};

const WINDOW_MS: u64 = 1000;

pub struct FaultLog {
    last_ms: Option<u64>,
    suppressed: u64,
}

impl FaultLog {
    pub const fn new() -> Self {
        Self {
            last_ms: None,
            suppressed: 0,
        }
    }

    pub fn record(&mut self, now_ms: u64) -> Option<u64> {
        if let Some(last) = self.last_ms {
            if now_ms.saturating_sub(last) < WINDOW_MS {
                self.suppressed = self.suppressed.saturating_add(1);
                return None;
            }
        }
        self.last_ms = Some(now_ms);
        Some(core::mem::take(&mut self.suppressed))
    }
}

#[cfg(not(test))]
static FAULTS: SpinMutex<FaultLog> = SpinMutex::new(FaultLog::new());

#[cfg(not(test))]
pub fn fault(pointer: u64, len: u64, write: bool, reason: &str) {
    let recorded = match FAULTS.try_lock() {
        Some(mut log) => log.record(timer::uptime_ms()),
        None => return,
    };
    let Some(suppressed) = recorded else {
        return;
    };
    let access = if write { "write" } else { "read" };
    if suppressed == 0 {
        bootlog::log(&format!(
            "USER: EFAULT {access} ptr {pointer:#x} len {len} ({reason})\n"
        ));
    } else {
        bootlog::log(&format!(
            "USER: EFAULT {access} ptr {pointer:#x} len {len} ({reason}), {suppressed} suppressed\n"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::FaultLog;

    #[test]
    fn the_first_rejection_is_logged_immediately() {
        let mut log = FaultLog::new();
        assert_eq!(log.record(0), Some(0));
    }

    #[test]
    fn a_burst_is_suppressed_until_the_window_passes() {
        let mut log = FaultLog::new();
        assert_eq!(log.record(10_000), Some(0));
        assert_eq!(log.record(10_001), None);
        assert_eq!(log.record(10_999), None);
        assert_eq!(log.record(11_000), Some(2));
        assert_eq!(log.record(11_500), None);
        assert_eq!(log.record(12_000), Some(1));
    }

    #[test]
    fn a_backwards_timestamp_cannot_bypass_the_limit() {
        let mut log = FaultLog::new();
        assert_eq!(log.record(5_000), Some(0));
        assert_eq!(log.record(4_000), None);
        assert_eq!(log.record(5_999), None);
        assert_eq!(log.record(6_000), Some(2));
    }
}
