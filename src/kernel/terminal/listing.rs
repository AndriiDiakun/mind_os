use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub const MIN_COL_CHARS: usize = 30;
pub const MAX_COLUMNS: usize = 3;
pub const SEPARATOR: &str = " | ";
const DIR_PREFIX: &str = "[DIR] ";
const FILE_INDENT: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowKind {
    Dir,
    File,
}

pub struct Item<'a> {
    pub name: &'a str,
    pub is_dir: bool,
    pub size: &'a str,
}

pub fn columns(total_chars: usize) -> usize {
    (total_chars / MIN_COL_CHARS).clamp(1, MAX_COLUMNS)
}

pub fn layout(items: &[Item<'_>], total_chars: usize) -> Vec<(String, RowKind)> {
    if items.is_empty() {
        return Vec::new();
    }
    let total_chars = total_chars.max(1);
    let columns = columns(total_chars);
    let separator_len = SEPARATOR.chars().count();
    let usable = total_chars.saturating_sub(separator_len * columns.saturating_sub(1));
    let cell = (usable / columns).max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    while start < items.len() {
        let is_dir = items[start].is_dir;
        let mut end = start;
        while end < items.len() && end - start < columns && items[end].is_dir == is_dir {
            end += 1;
        }
        let cells: Vec<Vec<String>> = items[start..end]
            .iter()
            .map(|item| cell_lines(item, cell))
            .collect();
        let height = cells.iter().map(Vec::len).max().unwrap_or(1);
        for line in 0..height {
            let mut text = String::new();
            for (index, lines) in cells.iter().enumerate() {
                if index > 0 {
                    text.push_str(SEPARATOR);
                }
                let content = lines.get(line).map(String::as_str).unwrap_or("");
                text.push_str(content);
                let used = content.chars().count();
                for _ in used..cell {
                    text.push(' ');
                }
            }
            while text.ends_with(' ') {
                text.pop();
            }
            rows.push((text, if is_dir { RowKind::Dir } else { RowKind::File }));
        }
        start = end;
    }
    rows
}

fn cell_lines(item: &Item<'_>, cell: usize) -> Vec<String> {
    let prefix = if item.is_dir { DIR_PREFIX } else { "" };
    let prefix_len = prefix.chars().count();
    let indent_len = if item.is_dir { prefix_len } else { FILE_INDENT };
    let indent = " ".repeat(indent_len);
    let first_width = cell.saturating_sub(prefix_len).max(1);
    let next_width = cell.saturating_sub(indent_len).max(1);
    let suffix = if item.is_dir {
        String::new()
    } else {
        format!(" ({})", item.size)
    };
    let chars: Vec<char> = item.name.chars().collect();
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let width = if start == 0 { first_width } else { next_width };
        let end = (start + width).min(chars.len());
        let mut line = String::new();
        if start == 0 {
            line.push_str(prefix);
        } else {
            line.push_str(&indent);
        }
        line.extend(&chars[start..end]);
        if end == chars.len() {
            if suffix.is_empty() {
                lines.push(line);
                return lines;
            }
            if line.chars().count() + suffix.chars().count() <= cell {
                line.push_str(&suffix);
                lines.push(line);
            } else {
                lines.push(line);
                let mut size_line = indent.clone();
                let available = cell.saturating_sub(indent_len).max(1);
                size_line.extend(suffix.trim_start().chars().take(available));
                lines.push(size_line);
            }
            return lines;
        }
        lines.push(line);
        start = end;
    }
}
