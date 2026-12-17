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

pub struct Protections {
    pub smep: bool,
    pub smap: bool,
}

pub fn enable_float() -> bool {
    use x86_64::registers::control::{Cr0, Cr0Flags, Cr4, Cr4Flags};

    let mut cr0 = Cr0::read();
    cr0.remove(Cr0Flags::EMULATE_COPROCESSOR | Cr0Flags::TASK_SWITCHED);
    cr0.insert(Cr0Flags::MONITOR_COPROCESSOR | Cr0Flags::NUMERIC_ERROR);
    unsafe { Cr0::write(cr0) };

    let mut cr4 = Cr4::read();
    cr4.insert(Cr4Flags::OSFXSR | Cr4Flags::OSXMMEXCPT_ENABLE);
    unsafe { Cr4::write(cr4) };

    crate::kernel::fpu::enable_xsave()
}

pub fn enable_protections() -> Protections {
    use x86_64::registers::control::{Cr4, Cr4Flags};

    let supported = core::arch::x86_64::__cpuid(0).eax >= 7;
    let features = if supported {
        core::arch::x86_64::__cpuid(7)
    } else {
        core::arch::x86_64::CpuidResult {
            eax: 0,
            ebx: 0,
            ecx: 0,
            edx: 0,
        }
    };
    let smep = features.ebx & (1 << 7) != 0;
    let smap = features.ebx & (1 << 20) != 0;

    let mut cr4 = Cr4::read();
    cr4.remove(Cr4Flags::FSGSBASE);
    if smep {
        cr4.insert(Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION);
    }
    if smap {
        cr4.insert(Cr4Flags::SUPERVISOR_MODE_ACCESS_PREVENTION);
    }
    unsafe { Cr4::write(cr4) };

    Protections { smep, smap }
}

pub struct Performance {
    pub hwp: bool,
    pub turbo: bool,
}

const MSR_PERF_CTL: u32 = 0x199;
const MSR_MISC_ENABLE: u32 = 0x1A0;
const MSR_TURBO_RATIO_LIMIT: u32 = 0x1AD;
const MSR_PM_ENABLE: u32 = 0x770;
const MSR_HWP_CAPABILITIES: u32 = 0x771;
const MSR_HWP_REQUEST: u32 = 0x774;

pub fn enable_performance() -> Performance {
    use x86_64::registers::model_specific::Msr;

    let leaf = core::arch::x86_64::__cpuid(0);
    if leaf.eax < 6 {
        return Performance {
            hwp: false,
            turbo: false,
        };
    }
    let hypervisor = core::arch::x86_64::__cpuid(0x4000_0000).eax;
    if hypervisor >= 0x4000_0000 {
        return Performance {
            hwp: false,
            turbo: false,
        };
    }
    let leaf6 = core::arch::x86_64::__cpuid(6);
    let turbo = leaf6.eax & (1 << 1) != 0;
    let hwp = leaf6.eax & (1 << 7) != 0;
    let intel = leaf.ebx == 0x756e_6547 && leaf.edx == 0x4965_6e69 && leaf.ecx == 0x6c65_746e;
    if !intel || !turbo {
        return Performance { hwp, turbo };
    }

    unsafe {
        let misc = Msr::new(MSR_MISC_ENABLE).read();
        if misc & (1 << 38) != 0 {
            Msr::new(MSR_MISC_ENABLE).write(misc & !(1 << 38));
        }
    }

    if hwp {
        unsafe {
            let enable = Msr::new(MSR_PM_ENABLE).read();
            if enable & 1 == 0 {
                Msr::new(MSR_PM_ENABLE).write(enable | 1);
            }
            let caps = Msr::new(MSR_HWP_CAPABILITIES).read();
            let highest = (caps & 0xFF) as u64;
            let lowest = ((caps >> 24) & 0xFF) as u64;
            if highest != 0 {
                let request = lowest | (highest << 8) | (highest << 16);
                Msr::new(MSR_HWP_REQUEST).write(request);
            }
        }
    } else {
        unsafe {
            let turbo_ratio = Msr::new(MSR_TURBO_RATIO_LIMIT).read() & 0xFF;
            let leaf16 = core::arch::x86_64::__cpuid(0x16);
            let ratio = if turbo_ratio != 0 {
                turbo_ratio
            } else if leaf.eax >= 0x16 && leaf16.ebx != 0 {
                (leaf16.ebx / 100) as u64
            } else {
                0
            };
            if ratio != 0 {
                let control = Msr::new(MSR_PERF_CTL).read();
                Msr::new(MSR_PERF_CTL)
                    .write((control & !0xFF00) | ((ratio & 0xFF) << 8));
            }
        }
    }

    Performance { hwp, turbo }
}
