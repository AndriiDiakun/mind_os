#![allow(dead_code)]

mod kernel {
    pub mod memory {
        pub mod paging {
            pub mod layout {
                pub const PAGE_SIZE: u64 = 4096;
                pub const USER_VA_BASE: u64 = 0x0000_2000_0000_0000;
                pub const USER_SPACE_BYTES: u64 = 512 * 1024 * 1024 * 1024;

                pub const fn align_down(value: u64, align: u64) -> u64 {
                    value & !(align - 1)
                }

                pub const fn align_up(value: u64, align: u64) -> u64 {
                    align_down(value.saturating_add(align - 1), align)
                }
            }

            pub fn map_user_page(
                _pdpt: u64,
                _va: u64,
                _frame: u64,
                _writable: bool,
                _executable: bool,
            ) -> bool {
                true
            }

            pub fn unmap_user_page(_pdpt: u64, _va: u64) -> Option<u64> {
                None
            }
        }

        pub use crate::FrameAllocator;

        pub static FRAME_ALLOCATOR: FrameAllocator = FrameAllocator;
    }

    pub mod utils {
        pub mod timer {
            pub fn read_tsc() -> u64 {
                0
            }
        }
    }
}

use std::alloc::{alloc_zeroed, dealloc, Layout as AllocLayout};

pub struct FrameAllocator;

pub struct FrameGuard;

impl FrameAllocator {
    pub fn lock(&self) -> FrameGuard {
        FrameGuard
    }
}

fn frame_layout() -> AllocLayout {
    AllocLayout::from_size_align(4096, 4096).unwrap()
}

impl FrameGuard {
    pub fn allocate_zeroed_frame(&self) -> Option<*mut u8> {
        let frame = unsafe { alloc_zeroed(frame_layout()) };
        if frame.is_null() {
            None
        } else {
            Some(frame)
        }
    }

    pub fn deallocate_frame(&self, frame: *mut u8) {
        if !frame.is_null() {
            unsafe { dealloc(frame, frame_layout()) };
        }
    }
}

#[path = "../src/kernel/user/config.rs"]
mod config;

#[path = "../src/kernel/user/layout.rs"]
mod layout;

#[path = "../src/kernel/user/elf.rs"]
mod elf;

#[path = "../src/kernel/user/loader.rs"]
mod loader;

#[cfg(test)]
mod tests {
    use super::elf;
    use super::layout;
    use super::loader::{self, LoadError};

    #[test]
    fn aslr_uses_the_full_aligned_image_window() {
        assert_eq!(layout::ASLR_ALIGN, 4096);
        assert_eq!(layout::ASLR_SLOTS, 16_777_216);
        assert_eq!(layout::IMAGE_BASE % layout::ASLR_ALIGN, 0);
        assert_eq!(
            layout::ASLR_SLOTS * layout::ASLR_ALIGN,
            layout::IMAGE_LIMIT - layout::IMAGE_BASE
        );
    }

    const EHDR: usize = 64;
    const PHDR: usize = 56;
    const FILE_SIZE: usize = 0x4000;
    const PF_R: u32 = 4;
    const DT_NULL: i64 = 0;

    #[derive(Clone, Copy)]
    struct Segment {
        kind: u32,
        flags: u32,
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
        align: u64,
    }

    fn segment(
        kind: u32,
        flags: u32,
        offset: u64,
        vaddr: u64,
        filesz: u64,
        memsz: u64,
    ) -> Segment {
        Segment {
            kind,
            flags,
            offset,
            vaddr,
            filesz,
            memsz,
            align: 1,
        }
    }

    fn executable(vaddr: u64) -> Segment {
        segment(
            elf::PT_LOAD,
            PF_R | elf::PF_X,
            0x1000,
            vaddr,
            0x1000,
            0x1000,
        )
    }

    fn writable(vaddr: u64) -> Segment {
        segment(
            elf::PT_LOAD,
            PF_R | elf::PF_W,
            0x2000,
            vaddr,
            0x1000,
            0x1000,
        )
    }

    fn dynamic(offset: u64, filesz: u64) -> Segment {
        segment(elf::PT_DYNAMIC, PF_R, offset, layout::IMAGE_BASE, filesz, filesz)
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn build(entry: u64, segments: &[Segment]) -> Vec<u8> {
        let mut bytes = vec![0u8; FILE_SIZE];
        bytes[0..4].copy_from_slice(b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        put_u16(&mut bytes, 16, elf::ET_EXEC);
        put_u16(&mut bytes, 18, elf::EM_X86_64);
        put_u32(&mut bytes, 20, 1);
        put_u64(&mut bytes, 24, entry);
        put_u64(&mut bytes, 32, EHDR as u64);
        put_u16(&mut bytes, 52, EHDR as u16);
        put_u16(&mut bytes, 54, PHDR as u16);
        put_u16(&mut bytes, 56, segments.len() as u16);
        for (index, item) in segments.iter().enumerate() {
            let base = EHDR + index * PHDR;
            put_u32(&mut bytes, base, item.kind);
            put_u32(&mut bytes, base + 4, item.flags);
            put_u64(&mut bytes, base + 8, item.offset);
            put_u64(&mut bytes, base + 16, item.vaddr);
            put_u64(&mut bytes, base + 24, item.vaddr);
            put_u64(&mut bytes, base + 32, item.filesz);
            put_u64(&mut bytes, base + 40, item.memsz);
            put_u64(&mut bytes, base + 48, item.align);
        }
        bytes
    }

    fn put_dynamic_tag(bytes: &mut [u8], offset: usize, index: usize, tag: i64, value: u64) {
        put_u64(bytes, offset + index * 16, tag as u64);
        put_u64(bytes, offset + index * 16 + 8, value);
    }

    fn prepare_error(image: &[u8]) -> LoadError {
        match loader::prepare(image) {
            Ok(_) => panic!("expected the loader to reject the image"),
            Err(error) => error,
        }
    }

    fn load(image: &[u8]) -> loader::LoadedImage {
        let prepared = match loader::prepare(image) {
            Ok(prepared) => prepared,
            Err(error) => panic!("unexpected loader error: {}", error.as_str()),
        };
        match prepared.commit(0) {
            Ok(loaded) => loaded,
            Err(error) => panic!("unexpected commit error: {}", error.as_str()),
        }
    }

    #[test]
    fn entry_must_land_inside_an_executable_segment() {
        let base = layout::IMAGE_BASE;
        let image = build(base + 0x1800, &[executable(base), writable(base + 0x1000)]);
        assert!(prepare_error(&image) == LoadError::EntryOutOfRange);

        let outside = build(base + 0x3000, &[executable(base), writable(base + 0x1000)]);
        assert!(prepare_error(&outside) == LoadError::EntryOutOfRange);

        let past_end = build(base + 0x1000, &[executable(base), writable(base + 0x1000)]);
        assert!(prepare_error(&past_end) == LoadError::EntryOutOfRange);
    }

    #[test]
    fn rejects_images_over_the_page_budget() {
        let base = layout::IMAGE_BASE;
        let huge = segment(
            elf::PT_LOAD,
            PF_R | elf::PF_X,
            0x1000,
            base,
            0x1000,
            0x1000_0000,
        );
        let image = build(base, &[huge]);
        assert!(prepare_error(&image) == LoadError::TooManyPages);
    }

    #[test]
    fn zero_length_segments_are_skipped() {
        let base = layout::IMAGE_BASE;
        let empty = Segment {
            memsz: 0,
            filesz: 0,
            ..executable(base + 0x1000)
        };
        let image = build(base, &[executable(base), empty]);
        assert_eq!(load(&image).pages(), 1);

        let only_empty = build(base, &[empty]);
        assert!(prepare_error(&only_empty) == LoadError::EntryOutOfRange);
    }

    #[test]
    fn shared_pages_cannot_be_writable_and_executable() {
        let base = layout::IMAGE_BASE;
        let image = build(
            base,
            &[
                segment(elf::PT_LOAD, PF_R | elf::PF_W, 0x2000, base, 0, 0x2000),
                segment(elf::PT_LOAD, PF_R | elf::PF_X, 0, base, 0, 0x1000),
            ],
        );
        assert!(prepare_error(&image) == LoadError::WritableExecutable);

        let separate = build(base, &[executable(base), writable(base + 0x1000)]);
        assert_eq!(load(&separate).pages(), 2);
    }

    #[test]
    fn relocations_apply_inside_the_loaded_image() {
        let base = layout::IMAGE_BASE;
        let mut image = build(
            base,
            &[
                executable(base),
                writable(base + 0x1000),
                dynamic(0x3000, 64),
            ],
        );
        put_dynamic_tag(&mut image, 0x3000, 0, elf::DT_RELA, base + 0x1000);
        put_dynamic_tag(&mut image, 0x3000, 1, elf::DT_RELASZ, 24);
        put_dynamic_tag(&mut image, 0x3000, 2, elf::DT_RELAENT, 24);
        put_dynamic_tag(&mut image, 0x3000, 3, DT_NULL, 0);
        put_u64(&mut image, 0x2000, base + 0x10);
        put_u64(&mut image, 0x2008, elf::R_X86_64_RELATIVE as u64);
        put_u64(&mut image, 0x2010, 0x30);
        assert_eq!(load(&image).relocations, 1);
    }

    #[test]
    fn a_relocation_table_outside_the_image_is_rejected() {
        let base = layout::IMAGE_BASE;
        let mut image = build(
            base,
            &[
                executable(base),
                writable(base + 0x1000),
                dynamic(0x3000, 48),
            ],
        );
        put_dynamic_tag(&mut image, 0x3000, 0, elf::DT_RELA, base + 0x5000);
        put_dynamic_tag(&mut image, 0x3000, 1, elf::DT_RELASZ, 24);
        put_dynamic_tag(&mut image, 0x3000, 2, elf::DT_RELAENT, 24);
        assert!(prepare_error(&image) == LoadError::RelocationOutOfRange);
    }

    #[test]
    fn a_relocation_target_outside_the_image_is_rejected() {
        let base = layout::IMAGE_BASE;
        let mut image = build(
            base,
            &[
                executable(base),
                writable(base + 0x1000),
                dynamic(0x3000, 64),
            ],
        );
        put_dynamic_tag(&mut image, 0x3000, 0, elf::DT_RELA, base + 0x1000);
        put_dynamic_tag(&mut image, 0x3000, 1, elf::DT_RELASZ, 24);
        put_dynamic_tag(&mut image, 0x3000, 2, elf::DT_RELAENT, 24);
        put_dynamic_tag(&mut image, 0x3000, 3, DT_NULL, 0);
        put_u64(&mut image, 0x2000, base + 0x5000);
        put_u64(&mut image, 0x2008, elf::R_X86_64_RELATIVE as u64);
        put_u64(&mut image, 0x2010, 0);
        assert!(prepare_error(&image) == LoadError::RelocationOutOfRange);
    }
}
