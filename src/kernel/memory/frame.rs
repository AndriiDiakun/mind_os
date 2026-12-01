#[derive(Clone, Copy)]
pub struct PhysicalMemoryRegion {
    pub start: u64,
    pub pages: u64,
}

pub struct FrameAllocator {
    regions: [PhysicalMemoryRegion; 32],
    region_count: usize,
    current_region: usize,
    current_page: u64,
    allocated_frames: usize,
}

impl FrameAllocator {
    pub const fn empty() -> Self {
        Self {
            regions: [PhysicalMemoryRegion { start: 0, pages: 0 }; 32],
            region_count: 0,
            current_region: 0,
            current_page: 0,
            allocated_frames: 0,
        }
    }

    pub fn init(&mut self, regions: &[PhysicalMemoryRegion]) {
        let count = regions.len().min(self.regions.len());
        self.regions[..count].copy_from_slice(&regions[..count]);
        self.region_count = count;
        self.current_region = 0;
        self.current_page = 0;
        self.allocated_frames = 0;
    }

    #[allow(dead_code)]
    pub fn allocate_frame(&mut self) -> Option<*mut u8> {
        while self.current_region < self.region_count {
            let reg = &self.regions[self.current_region];
            if self.current_page < reg.pages {
                let addr = reg.start + (self.current_page * 4096);
                self.current_page += 1;
                self.allocated_frames += 1;
                return Some(addr as *mut u8);
            }
            self.current_region += 1;
            self.current_page = 0;
        }
        None
    }

    pub fn allocate_contiguous_frames(&mut self, count: usize) -> Option<*mut u8> {
        let pages_needed = count as u64;
        while self.current_region < self.region_count {
            let reg = &self.regions[self.current_region];
            let remaining = reg.pages.saturating_sub(self.current_page);
            if remaining >= pages_needed {
                let addr = reg.start + (self.current_page * 4096);
                self.current_page += pages_needed;
                self.allocated_frames += count;
                return Some(addr as *mut u8);
            }
            self.current_region += 1;
            self.current_page = 0;
        }
        None
    }

    #[allow(dead_code)]
    pub fn allocated_frames(&self) -> usize {
        self.allocated_frames
    }
}
