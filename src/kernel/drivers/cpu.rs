pub struct CpuInfo {
    pub vendor: [u8; 13],
    pub brand: [u8; 49],
}

impl CpuInfo {
    pub fn detect() -> Self {
        let mut vendor = [0u8; 13];
        let mut brand = [0u8; 49];

        let cpuid0 = core::arch::x86_64::__cpuid(0);
        vendor[0..4].copy_from_slice(&cpuid0.ebx.to_le_bytes());
        vendor[4..8].copy_from_slice(&cpuid0.edx.to_le_bytes());
        vendor[8..12].copy_from_slice(&cpuid0.ecx.to_le_bytes());

        let ext = core::arch::x86_64::__cpuid(0x8000_0000);
        if ext.eax >= 0x8000_0004 {
            for i in 0..3 {
                let leaf = 0x8000_0002 + i;
                let c = core::arch::x86_64::__cpuid(leaf);
                let off = (i as usize) * 16;
                brand[off..off + 4].copy_from_slice(&c.eax.to_le_bytes());
                brand[off + 4..off + 8].copy_from_slice(&c.ebx.to_le_bytes());
                brand[off + 8..off + 12].copy_from_slice(&c.ecx.to_le_bytes());
                brand[off + 12..off + 16].copy_from_slice(&c.edx.to_le_bytes());
            }
        }

        Self { vendor, brand }
    }

    pub fn vendor_str(&self) -> &str {
        core::str::from_utf8(&self.vendor[..12]).unwrap_or("Unknown")
    }

    pub fn brand_str(&self) -> &str {
        let len = self.brand.iter().position(|&b| b == 0).unwrap_or(48);
        if len == 0 {
            return self.vendor_str();
        }
        let raw = core::str::from_utf8(&self.brand[..len]).unwrap_or("x86_64 CPU");
        raw.trim()
    }

    pub fn logical_threads(&self) -> u32 {
        let leaf = core::arch::x86_64::__cpuid(1);
        let count = (leaf.ebx >> 16) & 0xFF;
        count.max(1)
    }
}
