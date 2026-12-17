#[repr(C, align(64))]
pub struct FpuState {
    pub(super) data: [u8; 1024],
}

impl FpuState {
    pub const fn zeroed() -> Self {
        Self { data: [0; 1024] }
    }
}

const _: () = assert!(core::mem::size_of::<FpuState>() == 1024);
const _: () = assert!(core::mem::align_of::<FpuState>() == 64);
