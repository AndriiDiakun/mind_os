pub const PAGE_SIZE: u64 = 4096;
pub const PAGE_ENTRIES: usize = 512;
pub const LARGE_PAGE_SIZE: u64 = PAGE_SIZE * PAGE_ENTRIES as u64;
pub const PDPT_SPAN: u64 = LARGE_PAGE_SIZE * PAGE_ENTRIES as u64;
pub const PML4_SPAN: u64 = PDPT_SPAN * PAGE_ENTRIES as u64;
pub const USER_SPACE_BYTES: u64 = PDPT_SPAN * PAGE_ENTRIES as u64;
pub const IDENTITY_MIN_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const USER_VA_BASE: u64 = 0x0000_2000_0000_0000;
pub const KPTI_DATA_VA: u64 = 0xFFFF_FF80_0000_0000;
pub const MMIO_ENSURE_BYTES: u64 = LARGE_PAGE_SIZE;

pub mod kpti_data {
    pub const KERNEL_CR3: usize = 0;
    pub const USER_CR3: usize = 8;
    pub const SYSCALL_STACK_TOP: usize = 16;
    pub const USER_RSP: usize = 24;
    pub const USER_RFLAGS: usize = 32;
    pub const IRET_STACK_TOP: usize = 40;
    pub const ACTIVE: usize = 48;
    pub const USER_RAX: usize = 56;
    pub const CPU: usize = 64;
    pub const FPU_PTR: usize = 72;
    pub const FPU_SCRATCH_PTR: usize = 80;
    pub const FPU_MASK: usize = 88;
    pub const FPU_SCRATCH: usize = 128;
    pub const FPU_AREA_SIZE: usize = 1024;
    pub const SIZE: usize = FPU_SCRATCH + FPU_AREA_SIZE;
}

pub mod flags {
    pub const PRESENT: u64 = 1 << 0;
    pub const WRITABLE: u64 = 1 << 1;
    pub const USER: u64 = 1 << 2;
    pub const WRITE_THROUGH: u64 = 1 << 3;
    pub const CACHE_DISABLE: u64 = 1 << 4;
    pub const LARGE: u64 = 1 << 7;
    pub const NX: u64 = 1 << 63;
    pub const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
    pub const LARGE_ADDR_MASK: u64 = 0x000F_FFFF_FFE0_0000;
}

pub const fn pml4_index(addr: u64) -> usize {
    ((addr >> 39) & 0x1FF) as usize
}

pub const fn pdpt_index(addr: u64) -> usize {
    ((addr >> 30) & 0x1FF) as usize
}

pub const fn pd_index(addr: u64) -> usize {
    ((addr >> 21) & 0x1FF) as usize
}

pub const fn pt_index(addr: u64) -> usize {
    ((addr >> 12) & 0x1FF) as usize
}

pub const fn align_down(value: u64, align: u64) -> u64 {
    value & !(align - 1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    Normal,
    Device,
    WriteCombining,
}

impl MemoryKind {
    pub const fn is_io(self) -> bool {
        !matches!(self, Self::Normal)
    }

    pub const fn cache_flags(self) -> u64 {
        match self {
            Self::Normal => 0,
            Self::Device => flags::WRITE_THROUGH | flags::CACHE_DISABLE,
            Self::WriteCombining => flags::WRITE_THROUGH,
        }
    }
}

pub const fn entry_is_device(entry: u64) -> bool {
    entry & (flags::WRITE_THROUGH | flags::CACHE_DISABLE)
        == (flags::WRITE_THROUGH | flags::CACHE_DISABLE)
}

pub const fn entry_is_write_combining(entry: u64) -> bool {
    entry & (flags::WRITE_THROUGH | flags::CACHE_DISABLE) == flags::WRITE_THROUGH
}

pub const fn entry_matches(entry: u64, kind: MemoryKind) -> bool {
    match kind {
        MemoryKind::Normal => true,
        MemoryKind::Device => entry_is_device(entry),
        MemoryKind::WriteCombining => entry_is_write_combining(entry),
    }
}

pub const fn align_up(value: u64, align: u64) -> u64 {
    align_down(value.saturating_add(align - 1), align)
}

pub const fn image_span(base: u64, size: u64) -> Option<(u64, u64)> {
    if base == 0 || size == 0 {
        return None;
    }
    let Some(end) = base.checked_add(size) else {
        return None;
    };
    let start = align_down(base, PAGE_SIZE);
    let end = align_up(end, PAGE_SIZE);
    let Some(bytes) = end.checked_sub(start) else {
        return None;
    };
    Some((start, bytes / PAGE_SIZE))
}

pub const fn page_chunk(address: u64, end: u64) -> usize {
    if end <= address {
        return 0;
    }
    let page = PAGE_SIZE - (address & (PAGE_SIZE - 1));
    let remaining = end - address;
    if page < remaining {
        page as usize
    } else {
        remaining as usize
    }
}

pub const fn user_table_physical(entry: u64, identity_end: u64) -> Option<u64> {
    if entry & flags::LARGE != 0 {
        return None;
    }
    user_frame(entry, identity_end)
}

pub const fn user_page_physical(
    entry: u64,
    va: u64,
    write: bool,
    identity_end: u64,
) -> Option<u64> {
    if write && entry & flags::WRITABLE == 0 {
        return None;
    }
    match user_frame(entry, identity_end) {
        Some(frame) => Some(frame | (va & (PAGE_SIZE - 1))),
        None => None,
    }
}

const fn user_frame(entry: u64, identity_end: u64) -> Option<u64> {
    if entry & (flags::PRESENT | flags::USER) != (flags::PRESENT | flags::USER) {
        return None;
    }
    let frame = entry & flags::ADDR_MASK;
    if frame == 0 || frame >= identity_end {
        return None;
    }
    Some(frame)
}

pub const fn user_page_entry(
    existing: u64,
    frame: u64,
    writable: bool,
    executable: bool,
    nx: bool,
) -> Option<u64> {
    if existing & flags::PRESENT != 0 {
        return None;
    }
    let mut value = frame | flags::PRESENT | flags::USER;
    if writable {
        value |= flags::WRITABLE;
    }
    if nx && !executable {
        value |= flags::NX;
    }
    Some(value)
}

pub const fn user_large_page_entry(
    existing: u64,
    block: u64,
    writable: bool,
    executable: bool,
    nx: bool,
) -> Option<u64> {
    if existing & flags::PRESENT != 0 {
        return None;
    }
    if block == 0 || block & (LARGE_PAGE_SIZE - 1) != 0 {
        return None;
    }
    let mut value = block | flags::PRESENT | flags::USER | flags::LARGE;
    if writable {
        value |= flags::WRITABLE;
    }
    if nx && !executable {
        value |= flags::NX;
    }
    Some(value)
}

pub const fn user_large_page_physical(
    entry: u64,
    va: u64,
    write: bool,
    identity_end: u64,
) -> Option<u64> {
    if entry & flags::LARGE == 0
        || entry & (flags::PRESENT | flags::USER) != (flags::PRESENT | flags::USER)
    {
        return None;
    }
    if write && entry & flags::WRITABLE == 0 {
        return None;
    }
    let block = entry & flags::LARGE_ADDR_MASK;
    if block == 0 || block >= identity_end {
        return None;
    }
    Some(block | (va & (LARGE_PAGE_SIZE - 1)))
}

#[cfg(test)]
mod tests {
    use super::{
        align_down, align_up, entry_is_device, entry_is_write_combining, entry_matches, flags,
        image_span,
        kpti_data, page_chunk, user_large_page_entry, user_large_page_physical, user_page_entry,
        user_page_physical, user_table_physical, MemoryKind,
        pd_index, pdpt_index, pml4_index, pt_index, IDENTITY_MIN_BYTES, KPTI_DATA_VA,
        LARGE_PAGE_SIZE, PAGE_SIZE, PDPT_SPAN, PML4_SPAN, USER_VA_BASE,
    };

    #[test]
    fn indices_split_an_address_into_512_entry_levels() {
        assert_eq!(pml4_index(0), 0);
        assert_eq!(pml4_index(USER_VA_BASE), 64);
        assert_eq!(pdpt_index(0), 0);
        assert_eq!(pdpt_index(PDPT_SPAN), 1);
        assert_eq!(pd_index(LARGE_PAGE_SIZE), 1);
        assert_eq!(pt_index(0), 0);
        assert_eq!(pt_index(PAGE_SIZE), 1);
        assert_eq!(pt_index(PAGE_SIZE * 511), 511);
        assert_eq!(pt_index(PAGE_SIZE * 512), 0);
    }

    #[test]
    fn spans_match_the_entry_counts() {
        assert_eq!(LARGE_PAGE_SIZE, 2 * 1024 * 1024);
        assert_eq!(PDPT_SPAN, 1024 * 1024 * 1024);
        assert_eq!(PML4_SPAN, 512 * 1024 * 1024 * 1024);
        assert_eq!(IDENTITY_MIN_BYTES, 4 * 1024 * 1024 * 1024);
    }

    #[test]
    fn alignment_rounds_outward() {
        assert_eq!(align_down(0, LARGE_PAGE_SIZE), 0);
        assert_eq!(align_down(LARGE_PAGE_SIZE + 1, LARGE_PAGE_SIZE), LARGE_PAGE_SIZE);
        assert_eq!(align_up(0, LARGE_PAGE_SIZE), 0);
        assert_eq!(align_up(1, LARGE_PAGE_SIZE), LARGE_PAGE_SIZE);
        assert_eq!(align_up(LARGE_PAGE_SIZE, LARGE_PAGE_SIZE), LARGE_PAGE_SIZE);
    }

    #[test]
    fn kpti_data_lives_in_the_last_canonical_pml4_slot() {
        assert_eq!(KPTI_DATA_VA >> 47, 0x1_FFFF);
        assert_eq!(pml4_index(KPTI_DATA_VA), 511);
        assert_eq!(kpti_data::KERNEL_CR3, 0);
        assert_eq!(kpti_data::USER_CR3, 8);
        assert_eq!(kpti_data::SYSCALL_STACK_TOP, 16);
        assert_eq!(kpti_data::USER_RSP, 24);
        assert_eq!(kpti_data::USER_RFLAGS, 32);
        assert_eq!(kpti_data::IRET_STACK_TOP, 40);
        assert_eq!(kpti_data::ACTIVE, 48);
        assert_eq!(kpti_data::USER_RAX, 56);
        assert_eq!(kpti_data::CPU, 64);
        assert_eq!(kpti_data::FPU_PTR, 72);
        assert_eq!(kpti_data::FPU_SCRATCH_PTR, 80);
        assert_eq!(kpti_data::FPU_MASK, 88);
        assert_eq!(kpti_data::FPU_SCRATCH, 128);
        assert_eq!(kpti_data::FPU_SCRATCH % 16, 0);
        assert_eq!(kpti_data::SIZE, 1152);
        assert_eq!(kpti_data::SIZE % 8, 0);
    }

    #[test]
    fn flags_keep_the_high_nx_bit_separate_from_the_address() {
        assert_eq!(flags::PRESENT, 1);
        assert_eq!(flags::WRITABLE, 2);
        assert_eq!(flags::USER, 4);
        assert_eq!(flags::LARGE, 128);
        assert_eq!(flags::NX, 1 << 63);
        assert_eq!(flags::ADDR_MASK & flags::NX, 0);
        assert_eq!(flags::ADDR_MASK & 0xF_FFFF_FFFF_F000, 0xF_FFFF_FFFF_F000);
    }

    #[test]
    fn memory_kinds_select_the_expected_cache_bits() {
        assert_eq!(MemoryKind::Normal.cache_flags(), 0);
        assert_eq!(
            MemoryKind::Device.cache_flags(),
            flags::WRITE_THROUGH | flags::CACHE_DISABLE
        );
        assert_eq!(
            MemoryKind::WriteCombining.cache_flags(),
            flags::WRITE_THROUGH
        );
        assert!(!MemoryKind::Normal.is_io());
        assert!(MemoryKind::Device.is_io());
        assert!(MemoryKind::WriteCombining.is_io());
    }

    #[test]
    fn entry_checks_distinguish_uncached_and_write_combining() {
        let base = flags::PRESENT | flags::WRITABLE | flags::LARGE;
        assert!(!entry_is_device(base));
        assert!(!entry_is_write_combining(base));
        assert!(entry_is_device(base | MemoryKind::Device.cache_flags()));
        assert!(!entry_is_write_combining(base | MemoryKind::Device.cache_flags()));
        assert!(entry_is_write_combining(
            base | MemoryKind::WriteCombining.cache_flags()
        ));
        assert!(!entry_is_device(
            base | MemoryKind::WriteCombining.cache_flags()
        ));
        assert!(entry_matches(base, MemoryKind::Normal));
        assert!(entry_matches(
            base | MemoryKind::Device.cache_flags(),
            MemoryKind::Device
        ));
        assert!(entry_matches(
            base | MemoryKind::WriteCombining.cache_flags(),
            MemoryKind::WriteCombining
        ));
    }

    #[test]
    fn user_tables_must_be_present_user_and_inside_the_identity_map() {
        let identity_end = IDENTITY_MIN_BYTES;
        let table = 0x20_000 | flags::PRESENT | flags::USER | flags::WRITABLE;
        assert_eq!(user_table_physical(table, identity_end), Some(0x20_000));
        assert_eq!(
            user_table_physical(table | flags::NX, identity_end),
            Some(0x20_000)
        );
        assert_eq!(user_table_physical(table & !flags::USER, identity_end), None);
        assert_eq!(
            user_table_physical(table & !flags::PRESENT, identity_end),
            None
        );
        assert_eq!(user_table_physical(table | flags::LARGE, identity_end), None);
        assert_eq!(
            user_table_physical(
                PAGE_SIZE | flags::PRESENT | flags::USER,
                identity_end
            ),
            Some(PAGE_SIZE)
        );
        assert_eq!(
            user_table_physical(flags::PRESENT | flags::USER, identity_end),
            None
        );
        assert_eq!(
            user_table_physical(
                identity_end | flags::PRESENT | flags::USER,
                identity_end
            ),
            None
        );
        assert_eq!(
            user_table_physical(
                (identity_end - PAGE_SIZE) | flags::PRESENT | flags::USER,
                identity_end
            ),
            Some(identity_end - PAGE_SIZE)
        );
    }

    #[test]
    fn user_pages_need_the_frame_bounds_and_write_rights() {
        let identity_end = IDENTITY_MIN_BYTES;
        let page = 0x30_000 | flags::PRESENT | flags::USER | flags::WRITABLE;
        assert_eq!(
            user_page_physical(page, 0, false, identity_end),
            Some(0x30_000)
        );
        assert_eq!(
            user_page_physical(page, 0x123, false, identity_end),
            Some(0x30_123)
        );
        assert_eq!(
            user_page_physical(page, 0x123, true, identity_end),
            Some(0x30_123)
        );
        assert_eq!(
            user_page_physical(page, 0x1000, false, identity_end),
            Some(0x30_000)
        );
        assert_eq!(
            user_page_physical(page & !flags::WRITABLE, 0x123, true, identity_end),
            None
        );
        assert_eq!(
            user_page_physical(page & !flags::WRITABLE, 0x123, false, identity_end),
            Some(0x30_123)
        );
        assert_eq!(
            user_page_physical(page & !flags::USER, 0, false, identity_end),
            None
        );
        assert_eq!(
            user_page_physical(page & !flags::PRESENT, 0, false, identity_end),
            None
        );
        assert_eq!(
            user_page_physical(
                flags::PRESENT | flags::USER | flags::WRITABLE,
                0,
                false,
                identity_end
            ),
            None
        );
        assert_eq!(
            user_page_physical(
                identity_end | flags::PRESENT | flags::USER,
                0,
                false,
                identity_end
            ),
            None
        );
        assert_eq!(
            user_page_physical(
                (identity_end - PAGE_SIZE) | flags::PRESENT | flags::USER,
                PAGE_SIZE - 1,
                false,
                identity_end
            ),
            Some(identity_end - 1)
        );
    }

    #[test]
    fn page_chunks_stay_inside_one_page() {
        assert_eq!(page_chunk(0x1000, 0x2000), PAGE_SIZE as usize);
        assert_eq!(page_chunk(0x1000, 0x1800), 0x800);
        assert_eq!(page_chunk(0x1FF0, 0x2000), 0x10);
        assert_eq!(page_chunk(0x1FF0, 0x3000), 0x10);
        assert_eq!(page_chunk(0x2000, 0x2001), 1);
        assert_eq!(page_chunk(0x1000, 0x1000), 0);
        assert_eq!(page_chunk(0x2000, 0x1000), 0);
    }

    #[test]
    fn page_chunks_cover_the_whole_range_exactly() {
        let start = 0x1F00;
        let end = start + 3 * PAGE_SIZE + 0x20;
        let mut address = start;
        let mut calls = 0;
        while address < end {
            let chunk = page_chunk(address, end);
            assert!(chunk > 0);
            assert!((address & (PAGE_SIZE - 1)) + chunk as u64 <= PAGE_SIZE);
            assert!(address + chunk as u64 <= end);
            address += chunk as u64;
            calls += 1;
        }
        assert_eq!(address, end);
        assert_eq!(calls, 4);
    }

    #[test]
    fn user_page_entries_refuse_to_replace_a_present_mapping() {
        let frame = 0x40_000;
        assert_eq!(
            user_page_entry(0, frame, true, false, true),
            Some(frame | flags::PRESENT | flags::USER | flags::WRITABLE | flags::NX)
        );
        assert_eq!(
            user_page_entry(0, frame, false, true, true),
            Some(frame | flags::PRESENT | flags::USER)
        );
        assert_eq!(
            user_page_entry(0, frame, false, false, false),
            Some(frame | flags::PRESENT | flags::USER)
        );
        assert_eq!(
            user_page_entry(flags::NX, frame, false, false, true),
            Some(frame | flags::PRESENT | flags::USER | flags::NX)
        );
        assert_eq!(
            user_page_entry(flags::PRESENT, frame, false, false, false),
            None
        );
        assert_eq!(
            user_page_entry(
                frame | flags::PRESENT | flags::USER | flags::WRITABLE,
                0x50_000,
                true,
                false,
                true
            ),
            None
        );
    }

    #[test]
    fn image_span_covers_unaligned_image_pages() {
        assert_eq!(image_span(0, 0x200000), None);
        assert_eq!(image_span(0x100000, 0), None);
        assert_eq!(image_span(0x20_1234, 0x1F00), Some((0x20_1000, 3)));
        assert_eq!(
            image_span(0x20_0000, 0x20_0000),
            Some((0x20_0000, 0x200))
        );
        assert_eq!(image_span(u64::MAX, 1), None);
    }

    #[test]
    fn large_page_entries_set_ps_without_pat() {
        let block = 0x40_0000;
        let value = user_large_page_entry(0, block, false, false, true).unwrap();
        assert_eq!(value & flags::LARGE, flags::LARGE);
        assert_eq!(value & (1 << 12), 0);
        assert_eq!(value & flags::LARGE_ADDR_MASK, block);
        assert_eq!(
            value,
            block | flags::PRESENT | flags::USER | flags::LARGE | flags::NX
        );
        assert_eq!(
            user_large_page_entry(0, block, true, true, true),
            Some(block | flags::PRESENT | flags::USER | flags::LARGE | flags::WRITABLE)
        );
    }

    #[test]
    fn large_page_entries_need_an_aligned_free_slot() {
        let block = 0x40_0000;
        assert_eq!(user_large_page_entry(flags::PRESENT, block, false, false, true), None);
        assert_eq!(
            user_large_page_entry(0, block | flags::LARGE, false, false, true),
            None
        );
        assert_eq!(
            user_large_page_entry(0, block + PAGE_SIZE, false, false, true),
            None
        );
        assert_eq!(user_large_page_entry(0, 0, false, false, true), None);
    }

    #[test]
    fn large_page_translation_keeps_the_offset_inside_the_block() {
        let block = 0x40_0000;
        let entry = block | flags::PRESENT | flags::USER | flags::LARGE;
        assert_eq!(
            user_large_page_physical(entry, 0x40_0000 + 0x1234, false, 0x1_0000_0000),
            Some(block + 0x1234)
        );
        assert_eq!(
            user_large_page_physical(entry, 0x40_0000 + 0x1234, true, 0x1_0000_0000),
            None
        );
        let writable = entry | flags::WRITABLE;
        assert_eq!(
            user_large_page_physical(writable, 0x40_0000 + 0x10, true, 0x1_0000_0000),
            Some(block + 0x10)
        );
        assert_eq!(
            user_large_page_physical(block | flags::PRESENT | flags::LARGE, 0, false, 0x1_0000_0000),
            None
        );
        assert_eq!(
            user_large_page_physical(
                block | flags::PRESENT | flags::USER,
                0x40_0000,
                false,
                0x1_0000_0000
            ),
            None
        );
        assert_eq!(
            user_large_page_physical(entry, 0x40_0000, false, 0x40_0000),
            None
        );
    }
}
