use crate::kernel::drivers::{i2c_hid, usb};
use crate::kernel::fs::{FsError, VfsManager};
use crate::kernel::utils::bootlog;

pub fn save_log(vfs: &VfsManager) -> Result<(), FsError> {
    usb::log_interrupt_state();
    i2c_hid::log_state();
    vfs.write_boot_log(&bootlog::snapshot())
}
