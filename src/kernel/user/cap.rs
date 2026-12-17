pub const CAP_SYS_BOOT: u64 = 1;
pub const CAP_SYS_RAWIO: u64 = 2;
pub const CAP_SYS_MOUNT: u64 = 4;
pub const CAP_SYS_TIME: u64 = 8;
pub const CAP_KILL: u64 = 16;
pub const CAP_SYS_PTRACE: u64 = 32;
pub const CAP_SYS_TTY_CONFIG: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapSet(u64);

impl CapSet {
    pub const KNOWN: u64 = CAP_SYS_BOOT
        | CAP_SYS_RAWIO
        | CAP_SYS_MOUNT
        | CAP_SYS_TIME
        | CAP_KILL
        | CAP_SYS_PTRACE
        | CAP_SYS_TTY_CONFIG;

    pub const fn all() -> Self {
        Self(Self::KNOWN)
    }

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits & Self::KNOWN)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    pub const fn contains(self, capability: u64) -> bool {
        capability != 0 && self.0 & capability == capability
    }

    pub fn drop_bits(&mut self, mask: u64) -> bool {
        if mask & !Self::KNOWN != 0 {
            return false;
        }
        self.0 &= !mask;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CapSet, CAP_KILL, CAP_SYS_BOOT, CAP_SYS_MOUNT, CAP_SYS_PTRACE, CAP_SYS_RAWIO,
        CAP_SYS_TIME, CAP_SYS_TTY_CONFIG,
    };

    #[test]
    fn every_defined_capability_is_known() {
        assert_eq!(CapSet::KNOWN, 127);
        assert_eq!(CapSet::all().bits(), CapSet::KNOWN);
        assert_eq!(CapSet::from_bits(0).bits(), 0);
    }

    #[test]
    fn bits_are_single_and_distinct() {
        let caps = [
            CAP_SYS_BOOT,
            CAP_SYS_RAWIO,
            CAP_SYS_MOUNT,
            CAP_SYS_TIME,
            CAP_KILL,
            CAP_SYS_PTRACE,
            CAP_SYS_TTY_CONFIG,
        ];
        for (index, left) in caps.iter().enumerate() {
            assert_eq!(left.count_ones(), 1);
            for right in &caps[index + 1..] {
                assert_eq!(left & right, 0);
            }
        }
    }

    #[test]
    fn full_set_contains_every_known_bit() {
        let all = CapSet::all();
        assert!(all.contains(CAP_SYS_BOOT));
        assert!(all.contains(CAP_SYS_RAWIO));
        assert!(all.contains(CAP_SYS_MOUNT));
        assert!(all.contains(CAP_SYS_TIME));
        assert!(all.contains(CAP_KILL));
        assert!(all.contains(CAP_SYS_PTRACE));
        assert!(all.contains(CAP_SYS_TTY_CONFIG));
        assert!(!CapSet::from_bits(0).contains(CAP_SYS_BOOT));
        assert!(!all.contains(0));
        assert!(!all.contains(1 << 20));
    }

    #[test]
    fn dropping_is_irreversible_and_keeps_other_bits() {
        let mut caps = CapSet::all();
        assert!(caps.drop_bits(CAP_SYS_BOOT));
        assert!(!caps.contains(CAP_SYS_BOOT));
        assert!(caps.contains(CAP_SYS_TTY_CONFIG));
        assert!(caps.drop_bits(CAP_SYS_BOOT | CAP_SYS_MOUNT));
        assert!(!caps.contains(CAP_SYS_MOUNT));
        assert_eq!(caps.bits(), CapSet::KNOWN & !(CAP_SYS_BOOT | CAP_SYS_MOUNT));
    }

    #[test]
    fn unknown_bits_are_rejected_without_changes() {
        let mut caps = CapSet::all();
        assert!(!caps.drop_bits(1 << 40));
        assert!(!caps.drop_bits(CAP_SYS_BOOT | (1 << 40)));
        assert_eq!(caps, CapSet::all());
    }

    #[test]
    fn from_bits_ignores_unknown_bits() {
        assert_eq!(CapSet::from_bits(u64::MAX).bits(), CapSet::KNOWN);
        assert_eq!(CapSet::from_bits(CAP_SYS_BOOT).bits(), CAP_SYS_BOOT);
        assert_eq!(CapSet::from_bits(1 << 40).bits(), 0);
    }

    #[test]
    fn dropping_nothing_succeeds() {
        let mut caps = CapSet::all();
        assert!(caps.drop_bits(0));
        assert_eq!(caps, CapSet::all());
    }
}
