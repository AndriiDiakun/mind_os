pub const MIN_COL_CHARS: usize = 30;
pub const MAX_COLUMNS: usize = 3;
pub const SEPARATOR: &str = " | ";
pub const ROW_LIMIT: usize = 2048;

const DIR_PREFIX: &str = "[DIR] ";
const FILE_INDENT: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowKind {
    Dir,
    File,
}

#[derive(Clone, Copy)]
pub struct Item<'a> {
    pub name: &'a str,
    pub is_dir: bool,
    pub size: u64,
}

pub trait Items {
    fn len(&self) -> usize;
    fn item(&self, index: usize) -> Item<'_>;
}

impl Items for [Item<'_>] {
    fn len(&self) -> usize {
        let slice: &[Item<'_>] = self;
        slice.len()
    }

    fn item(&self, index: usize) -> Item<'_> {
        self[index]
    }
}

pub fn columns(total_chars: usize) -> usize {
    (total_chars / MIN_COL_CHARS).clamp(1, MAX_COLUMNS)
}

pub fn layout_rows<D: Items + ?Sized, F: FnMut(&str, RowKind)>(
    items: &D,
    total_chars: usize,
    mut emit: F,
) {
    if items.len() == 0 {
        return;
    }
    let total_chars = total_chars.max(1);
    let columns = columns(total_chars);
    let separator_len = SEPARATOR.chars().count();
    let usable = total_chars.saturating_sub(separator_len * columns.saturating_sub(1));
    let cell = (usable / columns).max(1);
    let mut row = RowBuffer::new();
    let mut scratch = RowBuffer::new();
    let mut start = 0;
    while start < items.len() {
        let is_dir = items.item(start).is_dir;
        let mut end = start;
        while end < items.len() && end - start < columns && items.item(end).is_dir == is_dir {
            end += 1;
        }
        let mut height = 1;
        for index in start..end {
            height = height.max(cell_line_count(&items.item(index), cell, &mut scratch));
        }
        for line in 0..height {
            row.clear();
            for index in start..end {
                if index > start {
                    row.push_str(SEPARATOR);
                }
                let item = items.item(index);
                let used = write_cell_line(&item, cell, line, &mut row, &mut scratch);
                for _ in used..cell {
                    row.push_char(' ');
                }
            }
            row.trim_end();
            emit(row.as_str(), if is_dir { RowKind::Dir } else { RowKind::File });
        }
        start = end;
    }
}

fn cell_line_count(item: &Item<'_>, cell: usize, scratch: &mut RowBuffer) -> usize {
    let mut count = 0;
    for_each_cell_line(item, cell, scratch, |_| count += 1);
    count
}

fn write_cell_line(
    item: &Item<'_>,
    cell: usize,
    target: usize,
    out: &mut RowBuffer,
    scratch: &mut RowBuffer,
) -> usize {
    let mut index = 0;
    let mut used = 0;
    for_each_cell_line(item, cell, scratch, |text| {
        if index == target {
            out.push_str(text);
            used = text.chars().count();
        }
        index += 1;
    });
    used
}

fn for_each_cell_line<F: FnMut(&str)>(
    item: &Item<'_>,
    cell: usize,
    scratch: &mut RowBuffer,
    mut emit: F,
) {
    let prefix = if item.is_dir { DIR_PREFIX } else { "" };
    let prefix_len = prefix.chars().count();
    let indent_len = if item.is_dir { prefix_len } else { FILE_INDENT };
    let first_width = cell.saturating_sub(prefix_len).max(1);
    let next_width = cell.saturating_sub(indent_len).max(1);
    let mut size_buf = [0u8; 20];
    let size_text = if item.is_dir {
        ""
    } else {
        crate::format::format_size_into(item.size, &mut size_buf)
    };
    let suffix_len = if item.is_dir {
        0
    } else {
        size_text.chars().count() + 3
    };
    let name_len = item.name.chars().count();
    let mut start = 0;
    loop {
        let width = if start == 0 { first_width } else { next_width };
        let end = (start + width).min(name_len);
        scratch.clear();
        if start == 0 {
            scratch.push_str(prefix);
        } else {
            for _ in 0..indent_len {
                scratch.push_char(' ');
            }
        }
        for (index, ch) in item.name.chars().enumerate() {
            if index >= end {
                break;
            }
            if index >= start {
                scratch.push_char(ch);
            }
        }
        if end == name_len {
            if suffix_len == 0 {
                emit(scratch.as_str());
                return;
            }
            if scratch.chars() + suffix_len <= cell {
                scratch.push_str(" (");
                scratch.push_str(size_text);
                scratch.push_char(')');
                emit(scratch.as_str());
            } else {
                emit(scratch.as_str());
                scratch.clear();
                for _ in 0..indent_len {
                    scratch.push_char(' ');
                }
                let available = cell.saturating_sub(indent_len).max(1);
                let mut used = 0;
                for ch in "(".chars().chain(size_text.chars()).chain(")".chars()) {
                    if used >= available {
                        break;
                    }
                    scratch.push_char(ch);
                    used += 1;
                }
                emit(scratch.as_str());
            }
            return;
        }
        emit(scratch.as_str());
        start = end;
    }
}

pub struct RowBuffer {
    bytes: [u8; ROW_LIMIT],
    len: usize,
    chars: usize,
}

impl RowBuffer {
    pub fn new() -> Self {
        Self {
            bytes: [0u8; ROW_LIMIT],
            len: 0,
            chars: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.chars = 0;
    }

    pub fn push_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.push_char(ch);
        }
    }

    pub fn push_char(&mut self, ch: char) {
        let mut encoded = [0u8; 4];
        let text = ch.encode_utf8(&mut encoded);
        if self.len + text.len() > ROW_LIMIT {
            return;
        }
        self.bytes[self.len..self.len + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        self.chars += 1;
    }

    pub fn chars(&self) -> usize {
        self.chars
    }

    pub fn trim_end(&mut self) {
        while self.len > 0 && self.bytes[self.len - 1] == b' ' {
            self.len -= 1;
            self.chars -= 1;
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}
