pub fn read_room(depth: u32, level: u32) -> usize {
    depth.saturating_sub(level) as usize
}

pub fn may_issue_read(room: usize, outstanding: usize, remaining: usize) -> bool {
    remaining > 0 && outstanding < room && outstanding < remaining
}

pub fn transfer_complete(
    issued: usize,
    total: usize,
    received: usize,
    read_len: usize,
    stop_detected: bool,
) -> bool {
    stop_detected && issued == total && received == read_len
}

pub fn transfer_short(
    issued: usize,
    total: usize,
    received: usize,
    read_len: usize,
    stop_detected: bool,
) -> bool {
    stop_detected && issued == total && received < read_len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_never_underflows() {
        assert_eq!(read_room(64, 0), 64);
        assert_eq!(read_room(64, 30), 34);
        assert_eq!(read_room(64, 64), 0);
        assert_eq!(read_room(64, 90), 0);
    }

    #[test]
    fn issues_only_into_free_fifo_space() {
        assert!(may_issue_read(64, 0, 356));
        assert!(may_issue_read(64, 63, 356));
        assert!(!may_issue_read(64, 64, 356));
        assert!(!may_issue_read(0, 0, 356));
    }

    #[test]
    fn issues_only_needed_bytes() {
        assert!(may_issue_read(64, 0, 1));
        assert!(!may_issue_read(64, 1, 1));
        assert!(!may_issue_read(64, 0, 0));
    }

    #[test]
    fn completion_requires_stop_and_all_bytes() {
        assert!(transfer_complete(358, 358, 356, 356, true));
        assert!(!transfer_complete(358, 358, 356, 356, false));
        assert!(!transfer_complete(357, 358, 356, 356, true));
        assert!(!transfer_complete(358, 358, 355, 356, true));
        assert!(transfer_complete(4, 4, 0, 0, true));
    }

    #[test]
    fn short_read_detected_only_after_stop() {
        assert!(transfer_short(358, 358, 300, 356, true));
        assert!(!transfer_short(358, 358, 300, 356, false));
        assert!(!transfer_short(300, 358, 300, 356, true));
        assert!(!transfer_short(358, 358, 356, 356, true));
    }
}
