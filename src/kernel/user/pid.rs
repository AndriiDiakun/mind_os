pub const ROOT_PID: u32 = 1;

pub fn allocate(next: &mut u32, max: u32, used: impl Fn(u32) -> bool) -> Option<u32> {
    if max <= ROOT_PID {
        return None;
    }
    let first = ROOT_PID + 1;
    let mut candidate = if *next > ROOT_PID && *next <= max {
        *next
    } else {
        first
    };
    for _ in ROOT_PID..max {
        let pid = candidate;
        candidate = if candidate >= max { first } else { candidate + 1 };
        if !used(pid) {
            *next = candidate;
            return Some(pid);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{allocate, ROOT_PID};

    #[test]
    fn first_pid_follows_the_root() {
        let mut next = ROOT_PID + 1;
        assert_eq!(allocate(&mut next, 4, |_| false), Some(2));
        assert_eq!(next, 3);
    }

    #[test]
    fn skips_used_pids_and_keeps_the_cursor() {
        let mut next = 2;
        let pid = allocate(&mut next, 4, |pid| pid == 2 || pid == 3);
        assert_eq!(pid, Some(4));
        assert_eq!(next, 2);
    }

    #[test]
    fn wraps_after_the_last_pid() {
        let mut next = 4;
        assert_eq!(allocate(&mut next, 4, |_| false), Some(4));
        assert_eq!(allocate(&mut next, 4, |_| false), Some(2));
    }

    #[test]
    fn returns_none_when_every_pid_is_used() {
        let mut next = 3;
        assert_eq!(allocate(&mut next, 3, |_| true), None);
        assert_eq!(next, 3);
    }

    #[test]
    fn a_single_root_leaves_no_child_pids() {
        let mut next = 2;
        assert_eq!(allocate(&mut next, ROOT_PID, |_| false), None);
        assert_eq!(allocate(&mut next, 0, |_| false), None);
    }

    #[test]
    fn repairs_a_cursor_outside_the_range() {
        let mut next = 0;
        assert_eq!(allocate(&mut next, 3, |_| false), Some(2));
        let mut next = 99;
        assert_eq!(allocate(&mut next, 3, |_| false), Some(2));
    }
}
