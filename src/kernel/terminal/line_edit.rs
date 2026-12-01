use alloc::string::String;

pub fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

pub fn prev_boundary(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
    text[..cursor]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index)
}

pub fn next_boundary(text: &str, cursor: usize) -> usize {
    let cursor = ceil_boundary(text, cursor);
    text[cursor..]
        .chars()
        .next()
        .map_or(text.len(), |ch| cursor + ch.len_utf8())
}

pub fn insert(text: &mut String, cursor: &mut usize, ch: char, limit: usize) -> bool {
    if text.len() + ch.len_utf8() > limit {
        return false;
    }
    let at = floor_boundary(text, *cursor);
    text.insert(at, ch);
    *cursor = at + ch.len_utf8();
    true
}

pub fn backspace(text: &mut String, cursor: &mut usize) -> bool {
    let at = floor_boundary(text, *cursor);
    let prev = prev_boundary(text, at);
    if prev == at {
        return false;
    }
    text.replace_range(prev..at, "");
    *cursor = prev;
    true
}

pub fn delete(text: &mut String, cursor: &mut usize) -> bool {
    let at = floor_boundary(text, *cursor);
    let next = next_boundary(text, at);
    if next == at {
        return false;
    }
    text.replace_range(at..next, "");
    *cursor = at;
    true
}

pub fn visible_window<F>(text: &str, cursor: usize, available: i32, width: F) -> (usize, usize)
where
    F: Fn(char) -> i32,
{
    let available = available.max(1);
    let cursor = floor_boundary(text, cursor);
    let mut start = 0;
    let mut used = 0;
    for (index, ch) in text[..cursor].char_indices().rev() {
        let advance = width(ch).max(0);
        if used + advance > available {
            start = index + ch.len_utf8();
            break;
        }
        used += advance;
        start = index;
    }
    let mut end = start;
    let mut used = 0;
    for (index, ch) in text[start..].char_indices() {
        let advance = width(ch).max(0);
        if used + advance > available {
            end = start + index;
            break;
        }
        used += advance;
        end = start + index + ch.len_utf8();
    }
    (start, end)
}

pub fn cursor_at_x<F>(text: &str, start: usize, end: usize, x: i32, width: F) -> usize
where
    F: Fn(char) -> i32,
{
    let start = floor_boundary(text, start);
    let end = ceil_boundary(text, end).max(start).min(text.len());
    if x <= 0 {
        return start;
    }
    let mut used = 0;
    for (index, ch) in text[start..end].char_indices() {
        let advance = width(ch).max(0);
        if x < used + (advance + 1) / 2 {
            return start + index;
        }
        used += advance;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(_: char) -> i32 {
        1
    }

    #[test]
    fn insert_respects_cursor() {
        let mut text = String::from("ac");
        let mut cursor = 1;
        assert!(insert(&mut text, &mut cursor, 'b', 16));
        assert_eq!(text, "abc");
        assert_eq!(cursor, 2);
    }

    #[test]
    fn insert_tracks_multibyte_boundaries() {
        let mut text = String::from("аб");
        let mut cursor = text.len();
        assert!(insert(&mut text, &mut cursor, 'в', 16));
        assert_eq!(text, "абв");
        assert_eq!(cursor, text.len());
        assert!(insert(&mut text, &mut cursor, 'г', 16));
        assert_eq!(text, "абвг");
        assert_eq!(cursor, text.len());
    }

    #[test]
    fn insert_stops_at_limit() {
        let mut text = String::from("ab");
        let mut cursor = 2;
        assert!(!insert(&mut text, &mut cursor, 'c', 2));
        assert_eq!(text, "ab");
        assert_eq!(cursor, 2);
    }

    #[test]
    fn backspace_removes_previous_char() {
        let mut text = String::from("aбc");
        let mut cursor = text.len();
        assert!(backspace(&mut text, &mut cursor));
        assert_eq!(text, "aб");
        assert_eq!(cursor, 3);
        assert!(backspace(&mut text, &mut cursor));
        assert_eq!(text, "a");
        assert_eq!(cursor, 1);
    }

    #[test]
    fn backspace_at_start_does_nothing() {
        let mut text = String::from("abc");
        let mut cursor = 0;
        assert!(!backspace(&mut text, &mut cursor));
        assert_eq!(text, "abc");
        assert_eq!(cursor, 0);
    }

    #[test]
    fn delete_removes_next_char() {
        let mut text = String::from("aбc");
        let mut cursor = 1;
        assert!(delete(&mut text, &mut cursor));
        assert_eq!(text, "ac");
        assert_eq!(cursor, 1);
    }

    #[test]
    fn delete_at_end_does_nothing() {
        let mut text = String::from("abc");
        let mut cursor = 3;
        assert!(!delete(&mut text, &mut cursor));
        assert_eq!(text, "abc");
        assert_eq!(cursor, 3);
    }

    #[test]
    fn boundaries_walk_utf8_chars() {
        let text = "aбв";
        assert_eq!(prev_boundary(text, text.len()), 3);
        assert_eq!(prev_boundary(text, 3), 1);
        assert_eq!(prev_boundary(text, 1), 0);
        assert_eq!(next_boundary(text, 0), 1);
        assert_eq!(next_boundary(text, 1), 3);
        assert_eq!(next_boundary(text, 3), 5);
        assert_eq!(next_boundary(text, 5), 5);
    }

    #[test]
    fn window_keeps_cursor_visible_at_the_end() {
        let (start, end) = visible_window("abcdef", 6, 3, unit);
        assert_eq!((start, end), (3, 6));
    }

    #[test]
    fn window_starts_at_zero_when_text_fits() {
        let (start, end) = visible_window("abc", 3, 5, unit);
        assert_eq!((start, end), (0, 3));
    }

    #[test]
    fn window_never_hides_cursor() {
        let (start, end) = visible_window("abcdef", 2, 3, unit);
        assert!(start <= 2 && end >= 2);
        assert!(end - start <= 3);
    }

    #[test]
    fn cursor_maps_click_to_nearest_boundary() {
        let text = "abcd";
        assert_eq!(cursor_at_x(text, 0, 4, -5, unit), 0);
        assert_eq!(cursor_at_x(text, 0, 4, 0, unit), 0);
        assert_eq!(cursor_at_x(text, 0, 4, 1, unit), 1);
        assert_eq!(cursor_at_x(text, 0, 4, 3, unit), 3);
        assert_eq!(cursor_at_x(text, 0, 4, 4, unit), 4);
        assert_eq!(cursor_at_x(text, 0, 4, 99, unit), 4);
    }

    #[test]
    fn cursor_maps_inside_visible_window() {
        let text = "abcdef";
        assert_eq!(cursor_at_x(text, 3, 6, 0, unit), 3);
        assert_eq!(cursor_at_x(text, 3, 6, 2, unit), 5);
        assert_eq!(cursor_at_x(text, 3, 6, 99, unit), 6);
    }
}
