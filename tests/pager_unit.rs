extern crate alloc;
extern crate self as embedded_graphics;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub mod pixelcolor {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Rgb888(pub u8, pub u8, pub u8);

    impl Rgb888 {
        pub const fn new(red: u8, green: u8, blue: u8) -> Self {
            Self(red, green, blue)
        }
    }
}

mod kernel {
    pub mod fs {
        use alloc::vec::Vec;
        pub use crate::FsError;

        pub struct OpenFile {
            data: Vec<u8>,
            position: usize,
            size: u64,
        }

        impl OpenFile {
            pub fn new(data: Vec<u8>) -> Self {
                let size = data.len() as u64;
                Self {
                    data,
                    position: 0,
                    size,
                }
            }

            pub fn size(&self) -> u64 {
                self.size
            }
        }

        pub struct VfsManager {
            chunk: usize,
        }

        impl VfsManager {
            pub fn new(chunk: usize) -> Self {
                Self { chunk }
            }

            pub fn read_handle(
                &self,
                handle: &mut OpenFile,
                buffer: &mut [u8],
            ) -> Result<usize, FsError> {
                let remaining = handle.data.len().saturating_sub(handle.position);
                let count = remaining.min(buffer.len()).min(self.chunk.max(1));
                buffer[..count]
                    .copy_from_slice(&handle.data[handle.position..handle.position + count]);
                handle.position += count;
                Ok(count)
            }
        }
    }

    pub mod ui {
        #[derive(Clone, Copy)]
        pub struct Metrics(pub i32);

        impl Metrics {
            pub fn terminal_char_w(&self, _ch: char) -> i32 {
                self.0
            }
        }
    }

    pub mod utils {
        pub mod text {
            use alloc::string::String;
            use alloc::vec::Vec;

            pub fn wrap_px(
                text: &str,
                max_px: i32,
                width: &dyn Fn(char) -> i32,
            ) -> Vec<String> {
                if text.is_empty() {
                    return alloc::vec![String::new()];
                }
                let mut lines = Vec::new();
                let mut line = String::new();
                let mut used = 0;
                for ch in text.chars() {
                    let advance = width(ch);
                    if used + advance > max_px && !line.is_empty() {
                        lines.push(core::mem::take(&mut line));
                        used = 0;
                    }
                    line.push(ch);
                    used += advance;
                }
                if !line.is_empty() {
                    lines.push(line);
                }
                lines
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FsError {
    ReadError,
}

mod theme {
    use embedded_graphics::pixelcolor::Rgb888;

    pub fn text() -> Rgb888 {
        Rgb888::new(255, 255, 255)
    }
}

#[path = "../src/kernel/terminal/line_edit.rs"]
mod line_edit;

#[path = "../src/kernel/terminal/clipboard.rs"]
mod clipboard;

#[path = "../src/kernel/terminal/pager.rs"]
mod pager;

use kernel::fs::{OpenFile, VfsManager};
use kernel::ui::Metrics;
use pager::{Pager, PagerState};

fn file_pager(data: &[u8], char_width: i32, max_px: i32) -> Pager {
    Pager::file(
        OpenFile::new(data.to_vec()),
        Metrics(char_width),
        max_px,
    )
}

fn collect_pages(pager: &mut Pager, vfs: &VfsManager, page_len: usize) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut saw_eof = false;
    for _ in 0..256 {
        let mut page = Vec::new();
        match pager.next_page(vfs, &mut page, page_len) {
            PagerState::Running => {
                lines.extend(page.into_iter().map(|line| line.text));
            }
            PagerState::Eof => {
                lines.extend(page.into_iter().map(|line| line.text));
                saw_eof = true;
                break;
            }
            PagerState::Binary => panic!("unexpected binary"),
            PagerState::Error(_) => panic!("unexpected read error"),
        }
    }
    (lines, saw_eof)
}

#[test]
fn pages_keep_every_line_from_the_start() {
    let mut pager = file_pager(b"a\nb\nc\nd\n", 1, 16);
    let vfs = VfsManager::new(2);
    let mut page = Vec::new();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 2),
        PagerState::Running
    ));
    let first: Vec<&str> = page.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(first, vec!["a", "b"]);
    assert!(page.iter().all(|line| !line.continuation));
    page.clear();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 2),
        PagerState::Running
    ));
    let second: Vec<&str> = page.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(second, vec!["c", "d"]);
    let (rest, eof) = collect_pages(&mut pager, &vfs, 2);
    assert!(eof);
    assert!(rest.is_empty());
}

#[test]
fn wrapping_survives_one_byte_reads() {
    let mut pager = file_pager(b"abcdefgh\n", 1, 4);
    let vfs = VfsManager::new(1);
    let mut page = Vec::new();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 2),
        PagerState::Running
    ));
    assert_eq!(page[0].text, "abcd");
    assert!(!page[0].continuation);
    assert_eq!(page[1].text, "efgh");
    assert!(page[1].continuation);
    page.clear();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 2),
        PagerState::Eof
    ));
}

#[test]
fn tabs_and_utf8_are_decoded_across_reads() {
    let mut pager = file_pager("a\tb\nПривіт\n".as_bytes(), 1, 64);
    let vfs = VfsManager::new(1);
    let (lines, eof) = collect_pages(&mut pager, &vfs, 10);
    assert!(eof);
    assert_eq!(lines, vec!["a    b", "Привіт"]);
}

#[test]
fn binary_content_switches_to_binary_state() {
    let mut pager = file_pager(&[0x00, 0x01, 0x02], 1, 64);
    let vfs = VfsManager::new(2);
    let mut page = Vec::new();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 10),
        PagerState::Binary
    ));
    assert_eq!(pager.size(), 3);
    assert!(pager.all_text().is_none());
}

#[test]
fn text_pager_pages_and_copies_whole_text() {
    let mut pager = Pager::text(
        vec![String::from("one"), String::from("two"), String::from("three")],
        Metrics(1),
        64,
    );
    let vfs = VfsManager::new(1);
    let mut page = Vec::new();
    assert!(matches!(
        pager.next_page(&vfs, &mut page, 2),
        PagerState::Running
    ));
    let text: Vec<&str> = page.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(text, vec!["one", "two"]);
    assert_eq!(pager.all_text().as_deref(), Some("one\ntwo\nthree\n"));
}
