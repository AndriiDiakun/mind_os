use alloc::collections::BinaryHeap;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

use super::lookup;

pub(super) struct Spm {
    scores: Vec<f32>,
    sorted: Vec<u32>,
    byte_ids: [u32; 256],
    byte_tokens: Vec<(u32, u8)>,
}

impl Spm {
    pub(super) fn new(
        scores: Vec<f32>,
        sorted: Vec<u32>,
        byte_ids: [u32; 256],
        mut byte_tokens: Vec<(u32, u8)>,
    ) -> Self {
        byte_tokens.sort_by_key(|&(id, _)| id);
        Self {
            scores,
            sorted,
            byte_ids,
            byte_tokens,
        }
    }

    pub(super) fn byte_for_id(&self, id: u32) -> Option<u8> {
        self.byte_tokens
            .binary_search_by_key(&id, |&(token_id, _)| token_id)
            .ok()
            .map(|index| self.byte_tokens[index].1)
    }

    pub(super) fn encode(&self, tokens: &[String], text: &str, out: &mut Vec<u32>) {
        if text.is_empty() {
            return;
        }
        let mut escaped = String::with_capacity(text.len());
        for symbol in text.chars() {
            if symbol == ' ' {
                escaped.push('\u{2581}');
            } else {
                escaped.push(symbol);
            }
        }
        let count = escaped.chars().count();
        if count == 0 {
            return;
        }
        let mut symbols = Vec::with_capacity(count);
        for (index, (offset, symbol)) in escaped.char_indices().enumerate() {
            symbols.push(Symbol {
                start: offset,
                end: offset + symbol.len_utf8(),
                prev: index as i32 - 1,
                next: if index + 1 < count {
                    index as i32 + 1
                } else {
                    -1
                },
                active: true,
            });
        }

        let mut heap = BinaryHeap::new();
        for index in 1..count {
            try_add(&mut heap, &symbols, &escaped, tokens, self, index as i32 - 1, index as i32);
        }
        while let Some(bigram) = heap.pop() {
            let left = bigram.left as usize;
            let right = bigram.right as usize;
            if !symbols[left].active || !symbols[right].active {
                continue;
            }
            let size = (symbols[left].end - symbols[left].start)
                + (symbols[right].end - symbols[right].start);
            if size != bigram.size {
                continue;
            }
            let right_next = symbols[right].next;
            symbols[left].end = symbols[right].end;
            symbols[right].active = false;
            symbols[left].next = right_next;
            if right_next >= 0 {
                symbols[right_next as usize].prev = left as i32;
            }
            let previous = symbols[left].prev;
            let next = symbols[left].next;
            try_add(&mut heap, &symbols, &escaped, tokens, self, previous, left as i32);
            try_add(&mut heap, &symbols, &escaped, tokens, self, left as i32, next);
        }

        let mut index = 0i32;
        while index != -1 {
            let symbol = &symbols[index as usize];
            let piece = &escaped[symbol.start..symbol.end];
            if let Some(id) = lookup::find(tokens, &self.sorted, piece) {
                out.push(id);
            } else {
                for &byte in piece.as_bytes() {
                    out.push(self.byte_ids[byte as usize]);
                }
            }
            index = symbol.next;
        }
    }
}

struct Symbol {
    start: usize,
    end: usize,
    prev: i32,
    next: i32,
    active: bool,
}

struct Bigram {
    score: f32,
    left: u32,
    right: u32,
    size: usize,
    tid: u32,
}

impl PartialEq for Bigram {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Bigram {}

impl Ord for Bigram {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.left.cmp(&self.left))
            .then_with(|| other.size.cmp(&self.size))
            .then_with(|| other.tid.cmp(&self.tid))
            .then_with(|| other.right.cmp(&self.right))
    }
}

impl PartialOrd for Bigram {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn try_add(
    heap: &mut BinaryHeap<Bigram>,
    symbols: &[Symbol],
    escaped: &str,
    tokens: &[String],
    spm: &Spm,
    left: i32,
    right: i32,
) {
    if left < 0 || right < 0 {
        return;
    }
    let left_index = left as usize;
    let right_index = right as usize;
    if !symbols[left_index].active || !symbols[right_index].active {
        return;
    }
    let start = symbols[left_index].start;
    let end = symbols[right_index].end;
    let text = &escaped[start..end];
    let Some(tid) = lookup::find(tokens, &spm.sorted, text) else {
        return;
    };
    let score = spm.scores[tid as usize];
    let size = end - start;
    heap.push(Bigram {
        score,
        left: left as u32,
        right: right as u32,
        size,
        tid,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn fixture() -> (Vec<String>, Spm) {
        let mut tokens = Vec::new();
        for byte in 0..256u16 {
            tokens.push(alloc::format!("<0x{byte:02X}>"));
        }
        for token in ["▁", "a", "b", "ab", "▁ab", "c"] {
            tokens.push(String::from(token));
        }
        let mut scores = vec![0.0f32; 256];
        scores.extend([-2.0f32, -3.0, -3.0, -1.0, -1.0, -3.0]);
        let mut sorted: Vec<u32> = (0..tokens.len() as u32).collect();
        sorted.sort_by(|&left, &right| {
            tokens[left as usize]
                .cmp(&tokens[right as usize])
                .then(left.cmp(&right))
        });
        let mut byte_ids = [0u32; 256];
        for (byte, id) in byte_ids.iter_mut().enumerate() {
            *id = byte as u32;
        }
        let byte_tokens = (0..256u32).map(|id| (id, id as u8)).collect();
        (
            tokens,
            Spm::new(scores, sorted, byte_ids, byte_tokens),
        )
    }

    #[test]
    fn merges_by_score_and_falls_back_to_bytes() {
        let (tokens, spm) = fixture();
        let mut out = Vec::new();
        spm.encode(&tokens, "ab", &mut out);
        assert_eq!(out, [259]);
        let mut out = Vec::new();
        spm.encode(&tokens, "a b", &mut out);
        assert_eq!(out, [257, 256, 258]);
        let mut out = Vec::new();
        spm.encode(&tokens, "é", &mut out);
        assert_eq!(out, [0xC3, 0xA9]);
        let mut out = Vec::new();
        spm.encode(&tokens, "a b a b", &mut out);
        assert_eq!(out, [257, 256, 258, 256, 257, 256, 258]);
        let mut out = Vec::new();
        spm.encode(&tokens, "", &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn maps_byte_ids_back_to_values() {
        let (_, spm) = fixture();
        assert_eq!(spm.byte_for_id(0x41), Some(0x41));
        assert_eq!(spm.byte_for_id(259), None);
    }

}
