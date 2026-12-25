use alloc::string::String;
use alloc::vec::Vec;

use super::cap::CapSet;
use super::fault;
use super::loader;
use super::space::{self, UserSpace};
use super::syscall;
use crate::kernel::fs::FsContext;
use crate::kernel::interrupts::gdt;
use crate::kernel::memory::paging;
use crate::kernel::services::console;

pub const STEP_LIMIT: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Runnable,
    Yielded,
    Exited(u64),
    Faulted,
}

pub enum Event {
    Yielded,
    Spawn { path: String, args: String },
    Wait(Option<u32>),
    Exec(String),
    Edit(String),
    Pager(String),
    Exited(u64),
    Faulted(fault::Fault),
}

pub struct Step {
    pub event: Event,
    pub lines: Vec<console::Line>,
}

pub struct Process {
    space: Option<UserSpace>,
    state: State,
    caps: CapSet,
    args: String,
}

impl Process {
    pub fn build(selectors: gdt::Selectors, bytes: &[u8]) -> Result<Self, loader::LoadError> {
        Ok(Self::from_space(space::build(selectors, bytes)?))
    }

    pub fn build_in(
        selectors: gdt::Selectors,
        bytes: &[u8],
        fs: FsContext,
        caps: CapSet,
    ) -> Result<Self, loader::LoadError> {
        Ok(Self::from_space_in(space::build_in(selectors, bytes, fs)?, caps))
    }

    pub fn from_space(space: UserSpace) -> Self {
        Self::from_space_in(space, CapSet::all())
    }

    fn from_space_in(space: UserSpace, caps: CapSet) -> Self {
        Self {
            space: Some(space),
            state: State::Runnable,
            caps,
            args: String::new(),
        }
    }

    pub fn args(&self) -> &str {
        &self.args
    }

    pub fn set_args(&mut self, args: String) {
        self.args = args;
    }

    pub fn caps(&self) -> CapSet {
        self.caps
    }

    pub fn set_caps(&mut self, caps: CapSet) {
        self.caps = caps;
    }

    pub fn fs(&self) -> &FsContext {
        &self.space().fs
    }

    pub fn entry(&self) -> u64 {
        self.space().image.entry
    }

    pub fn base(&self) -> u64 {
        self.space().image.base
    }

    pub fn pages(&self) -> usize {
        let space = self.space();
        space.image.pages() + space.stack_pages()
    }

    pub fn bytes(&self) -> u64 {
        self.space().image.bytes
    }

    pub fn relocations(&self) -> usize {
        self.space().image.relocations
    }

    pub fn resume_with(&mut self, value: u64) {
        let space = self.space_mut();
        space.context.rax = value;
        self.state = State::Runnable;
    }

    pub fn replace(&mut self, space: UserSpace) {
        let previous = self.space.replace(space);
        drop(previous);
        self.state = State::Runnable;
    }

    fn space(&self) -> &UserSpace {
        self.space.as_ref().expect("process space")
    }

    fn space_mut(&mut self) -> &mut UserSpace {
        self.space.as_mut().expect("process space")
    }

    pub fn step(&mut self) -> Step {
        match self.state {
            State::Exited(code) => {
                return Step {
                    event: Event::Exited(code),
                    lines: Vec::new(),
                };
            }
            State::Faulted => {
                let fault = fault::last().unwrap_or(fault::Fault {
                    kind: fault::KIND_GENERAL_PROTECTION,
                    error: 0,
                    rip: self.space().context.rip,
                    address: 0,
                });
                return Step {
                    event: Event::Faulted(fault),
                    lines: Vec::new(),
                };
            }
            State::Runnable | State::Yielded => {}
        }

        {
            let space = self.space_mut();
            let _switch = paging::use_user(space.tables.pdpt());
            let _memory_guard = super::mem::bind(&mut space.memory);
            let _fs_guard = super::file::bind_fs(&mut space.fs);
            super::entry::resume(&space.context, &space.fpu);
        }
        let lines = console::drain_lines();

        if let Some((context, path, args)) = syscall::take_spawn() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Spawn { path, args },
                lines,
            };
        }

        if let Some((context, target)) = syscall::take_wait() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Wait(target),
                lines,
            };
        }

        if let Some((context, path)) = syscall::take_edit() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Edit(path),
                lines,
            };
        }

        if let Some((context, path)) = syscall::take_pager() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Pager(path),
                lines,
            };
        }

        if let Some(context) = syscall::take_yield() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Yielded,
                lines,
            };
        }

        if let Some((context, path)) = syscall::take_exec() {
            let space = self.space_mut();
            space.context = context;
            self.state = State::Yielded;
            return Step {
                event: Event::Exec(path),
                lines,
            };
        }

        if let Some(code) = syscall::take_exit() {
            self.state = State::Exited(code);
            return Step {
                event: Event::Exited(code),
                lines,
            };
        }

        let space = self.space();
        let fault = fault::last().unwrap_or(fault::Fault {
            kind: fault::KIND_GENERAL_PROTECTION,
            error: 0,
            rip: space.context.rip,
            address: 0,
        });
        self.state = State::Faulted;
        Step {
            event: Event::Faulted(fault),
            lines,
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.space.take();
    }
}
