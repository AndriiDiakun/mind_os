use alloc::vec;
use alloc::vec::Vec;

use super::abi::{EAGAIN, ECHILD};
use super::config;
use super::file::FileTable;
use super::pid;
use super::process::Process;

pub const ROOT_PID: u32 = pid::ROOT_PID;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    Running,
    Waiting(Option<u32>),
    Editing,
    Paging,
    Zombie(u64),
}

pub enum Wait {
    Ready { pid: u32, code: u64 },
    Blocked,
    NoChild,
}

pub enum Next {
    Ready(Option<u64>),
    Waiting(Option<u32>),
    Editing,
    Paging,
}

pub struct Claim {
    pub pid: u32,
    pub process: Process,
    pub files: FileTable,
    pub generation: u64,
}

struct Slot {
    pid: u32,
    parent: Option<u32>,
    process: Option<Process>,
    files: Option<FileTable>,
    status: Status,
    wake: Option<u64>,
}

pub struct Table {
    slots: Vec<Slot>,
    next: u32,
    cursor: u32,
    generation: u64,
}

impl Table {
    pub fn new(process: Process, generation: u64) -> Self {
        Self {
            slots: vec![Slot {
                pid: ROOT_PID,
                parent: None,
                process: Some(process),
                files: Some(FileTable::new()),
                status: Status::Ready,
                wake: None,
            }],
            next: ROOT_PID + 1,
            cursor: ROOT_PID,
            generation,
        }
    }

    pub fn claim(&mut self, allow_root: bool, allow_user: bool) -> Option<Claim> {
        let index = self.next_ready(self.cursor, allow_root, allow_user)?;
        if self.slots[index].process.is_none() || self.slots[index].files.is_none() {
            return None;
        }
        let pid = self.slots[index].pid;
        self.cursor = pid;
        let slot = &mut self.slots[index];
        if let Some(value) = slot.wake.take() {
            if let Some(process) = slot.process.as_mut() {
                process.resume_with(value);
            }
        }
        slot.status = Status::Running;
        let process = slot.process.take()?;
        let files = slot.files.take()?;
        Some(Claim {
            pid,
            process,
            files,
            generation: self.generation,
        })
    }

    pub fn put(&mut self, pid: u32, process: Process, files: FileTable, next: Next, generation: u64) {
        if generation != self.generation {
            return;
        }
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.pid == pid) else {
            return;
        };
        match next {
            Next::Ready(wake) => {
                slot.status = Status::Ready;
                slot.wake = wake;
            }
            Next::Waiting(target) => {
                slot.status = Status::Waiting(target);
                slot.wake = None;
            }
            Next::Editing => {
                slot.status = Status::Editing;
                slot.wake = None;
            }
            Next::Paging => {
                slot.status = Status::Paging;
                slot.wake = None;
            }
        }
        slot.process = Some(process);
        slot.files = Some(files);
    }

    fn wake_status(&mut self, pid: u32, value: u64, generation: u64, status: Status) -> bool {
        if generation != self.generation {
            return false;
        }
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.pid == pid) else {
            return false;
        };
        if slot.status != status {
            return false;
        }
        slot.wake = Some(value);
        slot.status = Status::Ready;
        true
    }

    pub fn wake_edit(&mut self, pid: u32, value: u64, generation: u64) -> bool {
        self.wake_status(pid, value, generation, Status::Editing)
    }

    pub fn wake_pager(&mut self, pid: u32, value: u64, generation: u64) -> bool {
        self.wake_status(pid, value, generation, Status::Paging)
    }

    pub fn spawn(&mut self, parent: u32, process: Process, generation: u64) -> Result<u32, u64> {
        if generation != self.generation {
            return Err(ECHILD);
        }
        if !self.slots.iter().any(|slot| slot.pid == parent) {
            return Err(ECHILD);
        }
        if self.slots.len() >= config::PROCESS_LIMIT {
            return Err(EAGAIN);
        }
        let pid = pid::allocate(&mut self.next, config::PROCESS_LIMIT as u32, |pid| {
            self.slots.iter().any(|slot| slot.pid == pid)
        })
        .ok_or(EAGAIN)?;
        self.slots.push(Slot {
            pid,
            parent: Some(parent),
            process: Some(process),
            files: Some(FileTable::new()),
            status: Status::Ready,
            wake: None,
        });
        Ok(pid)
    }

    pub fn wait(&mut self, parent: u32, target: Option<u32>, generation: u64) -> Wait {
        if generation != self.generation {
            return Wait::NoChild;
        }
        if let Some(target) = target {
            let known = self
                .slots
                .iter()
                .any(|slot| slot.parent == Some(parent) && slot.pid == target);
            if !known {
                return Wait::NoChild;
            }
        }
        let zombie = self.slots.iter().find(|slot| {
            slot.parent == Some(parent)
                && target.is_none_or(|pid| slot.pid == pid)
                && matches!(slot.status, Status::Zombie(_))
        });
        if let Some(slot) = zombie {
            let pid = slot.pid;
            let Status::Zombie(code) = slot.status else {
                unreachable!()
            };
            self.remove(pid);
            return Wait::Ready { pid, code };
        }
        if !self.slots.iter().any(|slot| slot.parent == Some(parent)) {
            return Wait::NoChild;
        }
        Wait::Blocked
    }

    pub fn finish(&mut self, pid: u32, code: u64, generation: u64) -> Option<u32> {
        if generation != self.generation {
            return None;
        }
        let parent = {
            let slot = self.slots.iter_mut().find(|slot| slot.pid == pid)?;
            slot.status = Status::Zombie(code);
            slot.parent
        };
        if pid == ROOT_PID {
            return None;
        }
        let parent = parent?;
        let waiting = matches!(
            self.slots.iter().find(|slot| slot.pid == parent).map(|slot| slot.status),
            Some(Status::Waiting(target)) if target.is_none() || target == Some(pid)
        );
        if !waiting {
            return None;
        }
        self.remove(pid);
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.pid == parent) {
            slot.wake = Some(code);
            slot.status = Status::Ready;
        }
        Some(parent)
    }

    pub fn has_ready(&self, allow_root: bool) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.status == Status::Ready && (allow_root || slot.pid != ROOT_PID))
    }

    fn next_ready(&self, after: u32, allow_root: bool, allow_user: bool) -> Option<usize> {
        let mut first = None;
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.status != Status::Ready {
                continue;
            }
            if slot.pid == ROOT_PID {
                if !allow_root {
                    continue;
                }
            } else if !allow_user {
                continue;
            }
            if slot.pid > after {
                return Some(index);
            }
            if first.is_none() {
                first = Some(index);
            }
        }
        first
    }

    fn remove(&mut self, pid: u32) {
        let mut victims = vec![pid];
        let mut index = 0;
        while index < victims.len() {
            let parent = victims[index];
            for slot in &self.slots {
                if slot.parent == Some(parent) && !victims.contains(&slot.pid) {
                    victims.push(slot.pid);
                }
            }
            index += 1;
        }
        self.slots.retain(|slot| !victims.contains(&slot.pid));
    }
}
