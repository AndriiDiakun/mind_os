use super::loader;
use super::sched;
use crate::kernel::interrupts::gdt;

#[derive(Clone, Copy)]
pub enum StartError {
    Gdt,
    Syscall,
    Load(loader::LoadError),
}

impl StartError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gdt => "GDT selectors are not ready",
            Self::Syscall => "syscall entry is not configured",
            Self::Load(error) => error.as_str(),
        }
    }
}

pub struct Session;

impl Session {
    pub fn start(selectors: gdt::Selectors, bytes: &[u8]) -> Result<Self, loader::LoadError> {
        sched::start(selectors, bytes)?;
        Ok(Self)
    }

    pub fn step(&mut self) -> sched::Step {
        sched::step()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        sched::stop();
    }
}
