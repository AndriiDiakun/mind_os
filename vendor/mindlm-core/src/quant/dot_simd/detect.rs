#[cfg(all(feature = "simd", target_arch = "x86_64"))]
use core::sync::atomic::{AtomicU8, Ordering};

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
const UNKNOWN: u8 = 0;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
const SCALAR: u8 = 1;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
const SSE41: u8 = 2;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
const AVX2: u8 = 3;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
static BACKEND: AtomicU8 = AtomicU8::new(UNKNOWN);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Scalar,
    Sse41,
    Avx2,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Self::Scalar => "scalar",
            Self::Sse41 => "sse4.1",
            Self::Avx2 => "avx2",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("scalar") {
            return Some(Self::Scalar);
        }
        if name.eq_ignore_ascii_case("avx2") {
            return Some(Self::Avx2);
        }
        if name.eq_ignore_ascii_case("sse4.1") || name.eq_ignore_ascii_case("sse41") {
            return Some(Self::Sse41);
        }
        None
    }
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn backend() -> &'static str {
    level().name()
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn backend() -> &'static str {
    Level::Scalar.name()
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn level() -> Level {
    match detect() {
        SSE41 => Level::Sse41,
        AVX2 => Level::Avx2,
        _ => Level::Scalar,
    }
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn level() -> Level {
    Level::Scalar
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn set_level(requested: Level) {
    let wanted = match requested {
        Level::Scalar => SCALAR,
        Level::Sse41 => SSE41,
        Level::Avx2 => AVX2,
    };
    BACKEND.store(wanted.min(detect()), Ordering::Relaxed);
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn set_level(_requested: Level) {}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn supported() -> bool {
    detect() != SCALAR
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn supported() -> bool {
    false
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
fn detect() -> u8 {
    let cached = BACKEND.load(Ordering::Relaxed);
    if cached != UNKNOWN {
        return cached;
    }
    let probed = probe();
    BACKEND.store(probed, Ordering::Relaxed);
    probed
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
fn probe() -> u8 {
    use core::arch::x86_64::{__cpuid, __cpuid_count, _xgetbv};

    let leaf = __cpuid(1);
    let avx = (1 << 27) | (1 << 28);
    if leaf.ecx & avx != avx {
        return SCALAR;
    }
    if unsafe { _xgetbv(0) } & 0x6 != 0x6 {
        return SCALAR;
    }
    if leaf.ecx & (1 << 19) == 0 {
        return SCALAR;
    }
    let avx2 = (1 << 12) | (1 << 29);
    if __cpuid(0).eax < 7 || leaf.ecx & avx2 != avx2 {
        return SSE41;
    }
    if __cpuid_count(7, 0).ebx & (1 << 5) == 0 {
        return SSE41;
    }
    AVX2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_names_to_levels() {
        assert_eq!(Level::from_name("scalar"), Some(Level::Scalar));
        assert_eq!(Level::from_name("SSE4.1"), Some(Level::Sse41));
        assert_eq!(Level::from_name("sse41"), Some(Level::Sse41));
        assert_eq!(Level::from_name("avx2"), Some(Level::Avx2));
        assert_eq!(Level::from_name("neon"), None);
    }

    #[test]
    fn keeps_every_level_named() {
        assert_eq!(Level::Scalar.name(), "scalar");
        assert_eq!(Level::Sse41.name(), "sse4.1");
        assert_eq!(Level::Avx2.name(), "avx2");
    }
}
