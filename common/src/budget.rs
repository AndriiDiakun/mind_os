#[derive(Clone, Copy)]
pub struct YieldBudget {
    limit: u64,
    interval_ms: u64,
    bytes: u64,
    last_ms: u64,
}

impl YieldBudget {
    pub const fn new(limit: u64, interval_ms: u64) -> Self {
        Self {
            limit,
            interval_ms,
            bytes: 0,
            last_ms: 0,
        }
    }

    pub fn start(&mut self, now_ms: u64) {
        self.bytes = 0;
        self.last_ms = now_ms;
    }

    pub fn tick(&mut self, now_ms: u64, bytes: u64) -> bool {
        self.bytes = self.bytes.saturating_add(bytes);
        let time_due =
            self.interval_ms != 0 && now_ms.saturating_sub(self.last_ms) >= self.interval_ms;
        if self.bytes >= self.limit || time_due {
            self.bytes = 0;
            self.last_ms = now_ms;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy)]
pub struct ChunkSize {
    size: usize,
    min: usize,
    max: usize,
}

impl ChunkSize {
    pub const fn new(min: usize, max: usize) -> Self {
        Self {
            size: min,
            min,
            max,
        }
    }

    pub const fn size(&self) -> usize {
        self.size
    }

    pub fn settle(&mut self, elapsed_ms: u64, target_ms: u64) {
        if elapsed_ms > target_ms {
            self.size = (self.size / 2).max(self.min);
        } else if elapsed_ms.saturating_mul(2) <= target_ms {
            self.size = self.size.saturating_mul(2).min(self.max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_yields_after_the_byte_limit() {
        let mut budget = YieldBudget::new(8, 20);
        budget.start(0);
        assert!(!budget.tick(1, 4));
        assert!(budget.tick(2, 4));
        assert!(!budget.tick(3, 4));
    }

    #[test]
    fn budget_yields_after_the_interval() {
        let mut budget = YieldBudget::new(1024, 20);
        budget.start(100);
        assert!(!budget.tick(110, 8));
        assert!(!budget.tick(119, 8));
        assert!(budget.tick(120, 8));
        assert!(!budget.tick(121, 8));
    }

    #[test]
    fn budget_keeps_counting_bytes_after_a_time_yield() {
        let mut budget = YieldBudget::new(100, 20);
        budget.start(0);
        assert!(budget.tick(25, 10));
        assert!(!budget.tick(26, 10));
        assert!(budget.tick(27, 90));
    }

    #[test]
    fn budget_survives_a_clock_that_does_not_move() {
        let mut budget = YieldBudget::new(4, 0);
        budget.start(7);
        assert!(!budget.tick(7, 1));
        assert!(budget.tick(7, 3));
    }

    #[test]
    fn chunk_starts_at_the_minimum_and_grows_when_fast() {
        let mut chunk = ChunkSize::new(64, 4096);
        assert_eq!(chunk.size(), 64);
        chunk.settle(1, 16);
        assert_eq!(chunk.size(), 128);
        chunk.settle(0, 16);
        assert_eq!(chunk.size(), 256);
    }

    #[test]
    fn chunk_stops_growing_at_the_maximum() {
        let mut chunk = ChunkSize::new(1024, 4096);
        for _ in 0..8 {
            chunk.settle(1, 16);
        }
        assert_eq!(chunk.size(), 4096);
    }

    #[test]
    fn chunk_shrinks_when_a_unit_takes_too_long() {
        let mut chunk = ChunkSize::new(64, 4096);
        chunk.settle(1, 16);
        chunk.settle(1, 16);
        assert_eq!(chunk.size(), 256);
        chunk.settle(17, 16);
        assert_eq!(chunk.size(), 128);
        chunk.settle(40, 16);
        chunk.settle(40, 16);
        assert_eq!(chunk.size(), 64);
        chunk.settle(40, 16);
        assert_eq!(chunk.size(), 64);
    }

    #[test]
    fn chunk_holds_steady_inside_the_target() {
        let mut chunk = ChunkSize::new(64, 4096);
        chunk.settle(4, 10);
        assert_eq!(chunk.size(), 128);
        chunk.settle(6, 10);
        assert_eq!(chunk.size(), 128);
        chunk.settle(9, 10);
        assert_eq!(chunk.size(), 128);
        chunk.settle(11, 10);
        assert_eq!(chunk.size(), 64);
    }
}
