mod designware;
pub mod lpss;
pub mod lpss_spec;
pub mod pipeline;

use alloc::boxed::Box;

use crate::kernel::drivers::pci::I2cController;

pub use designware::DesignWareI2c;

pub const DESIGNWARE_COMPONENT_REG: u32 = 0xFC;
pub const DESIGNWARE_COMPONENT: u32 = 0x4457_0140;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I2cError {
    NotDesignWare,
    Unclocked,
    Busy,
    Timeout,
    Abort(u32),
    Invalid,
}

const ABRT_7B_ADDR_NOACK: u32 = 1 << 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct I2cState {
    pub status: u32,
    pub enable: u32,
    pub raw: u32,
    pub abort: u32,
    pub txflr: u32,
    pub rxflr: u32,
}

impl core::fmt::Display for I2cState {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            formatter,
            "status {:#010x}, enable {:#010x}, raw {:#010x}, abort {:#010x}, txflr {}, rxflr {}",
            self.status, self.enable, self.raw, self.abort, self.txflr, self.rxflr
        )
    }
}

impl I2cError {
    pub fn address_nack(self) -> bool {
        matches!(self, I2cError::Abort(source) if source & ABRT_7B_ADDR_NOACK != 0)
    }
}

pub trait I2cBus: Send {
    fn write(&mut self, address: u8, data: &[u8]) -> Result<(), I2cError>;

    fn read(&mut self, address: u8, read: &mut [u8]) -> Result<(), I2cError>;

    fn write_read(
        &mut self,
        address: u8,
        data: &[u8],
        read: &mut [u8],
    ) -> Result<(), I2cError>;

    fn state(&self) -> Option<I2cState> {
        None
    }
}

pub fn open(controller: &I2cController) -> Result<Box<dyn I2cBus>, I2cError> {
    DesignWareI2c::new(controller.bar).map(|bus| Box::new(bus) as Box<dyn I2cBus>)
}
