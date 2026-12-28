pub const SCAN: u64 = 0;
pub const LOAD: u64 = 1;
pub const THINK: u64 = 2;
pub const COPY: u64 = 3;
pub const PREPARE: u64 = 4;
pub const UNLOAD: u64 = 5;
pub const UNLOAD_NOTICE_PAGES: u64 = 32 * 1024;

pub fn should_show_unload(small_pages: u64) -> bool {
    small_pages >= UNLOAD_NOTICE_PAGES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_unload_progress_for_large_address_spaces() {
        assert!(!should_show_unload(0));
        assert!(!should_show_unload(UNLOAD_NOTICE_PAGES - 1));
        assert!(should_show_unload(UNLOAD_NOTICE_PAGES));
        assert!(should_show_unload(4_000_000));
    }
}
