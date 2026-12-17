#[cfg(test)]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MountKey {
    pub drive: u8,
    pub start_lba: u32,
    pub number: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FsContext {
    mount: MountKey,
    dir: u64,
    stack: Vec<(String, u64)>,
}

impl FsContext {
    pub fn new(mount: MountKey, dir: u64, stack: Vec<(String, u64)>) -> Self {
        Self { mount, dir, stack }
    }

    pub fn mount(&self) -> MountKey {
        self.mount
    }

    pub fn dir(&self) -> u64 {
        self.dir
    }

    pub fn stack(&self) -> &[(String, u64)] {
        &self.stack
    }

    pub fn display(&self) -> String {
        format_path(self.mount.drive, &self.stack)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTarget {
    mount: MountKey,
    dir: u64,
    name: String,
}

impl FileTarget {
    pub fn new(mount: MountKey, dir: u64, name: String) -> Self {
        Self { mount, dir, name }
    }

    pub fn mount(&self) -> MountKey {
        self.mount
    }

    pub fn dir(&self) -> u64 {
        self.dir
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

pub fn format_path(drive: u8, stack: &[(String, u64)]) -> String {
    let mut path = String::new();
    path.push((b'A' + (drive % 26)) as char);
    path.push_str(":\\");
    for (name, _) in stack {
        path.push_str(name);
        path.push('\\');
    }
    path
}

#[cfg(test)]
mod tests {
    use super::{format_path, FileTarget, FsContext, MountKey};
    use alloc::string::String;
    use alloc::vec;

    fn name(text: &str) -> String {
        String::from(text)
    }

    #[test]
    fn empty_context_displays_the_mount_root() {
        assert_eq!(FsContext::default().display(), "A:\\");
    }

    #[test]
    fn drive_letters_wrap_after_z() {
        assert_eq!(format_path(0, &[]), "A:\\");
        assert_eq!(format_path(25, &[]), "Z:\\");
        assert_eq!(format_path(26, &[]), "A:\\");
        assert_eq!(format_path(28, &[]), "C:\\");
    }

    #[test]
    fn nested_stack_builds_a_trailing_separator_path() {
        let stack = vec![(name("Users"), 0u64), (name("mind"), 4u64)];
        assert_eq!(format_path(1, &stack), "B:\\Users\\mind\\");
    }

    #[test]
    fn context_reports_its_identity() {
        let key = MountKey {
            drive: 2,
            start_lba: 2048,
            number: 1,
        };
        let stack = vec![(name("docs"), 7u64)];
        let context = FsContext::new(key, 9, stack);
        assert_eq!(context.mount(), key);
        assert_eq!(context.dir(), 9);
        assert_eq!(context.stack().len(), 1);
        assert_eq!(context.display(), "C:\\docs\\");
    }

    #[test]
    fn cloned_contexts_are_independent() {
        let key = MountKey::default();
        let original = FsContext::new(key, 3, vec![(name("a"), 0u64)]);
        let mut copy = original.clone();
        copy = FsContext::new(key, 4, vec![(name("b"), 0u64)]);
        assert_eq!(original.display(), "A:\\a\\");
        assert_eq!(copy.display(), "A:\\b\\");
    }

    #[test]
    fn file_target_keeps_its_location() {
        let key = MountKey {
            drive: 0,
            start_lba: 0,
            number: 0,
        };
        let target = FileTarget::new(key, 12, name("note.txt"));
        assert_eq!(target.mount(), key);
        assert_eq!(target.dir(), 12);
        assert_eq!(target.name(), "note.txt");
    }
}
