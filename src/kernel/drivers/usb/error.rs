#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbError {
    Timeout,
    Halted,
    Babble,
    Transaction,
    Buffer,
    NoDevice,
    NoAddress,
    NoMemory,
    Unsupported,
}
