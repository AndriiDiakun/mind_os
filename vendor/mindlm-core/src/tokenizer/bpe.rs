use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub struct MergeEntry {
    pub key: u64,
    pub rank: u32,
    pub result: u32,
}

pub fn merge_key(left: u32, right: u32) -> u64 {
    ((left as u64) << 32) | right as u64
}

pub struct MergeTable {
    entries: Vec<MergeEntry>,
}

impl MergeTable {
    pub fn new(mut entries: Vec<MergeEntry>) -> Self {
        entries.sort_unstable_by_key(|entry| entry.key);
        Self { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn rank(&self, left: u32, right: u32) -> Option<(u32, u32)> {
        let key = merge_key(left, right);
        self.entries
            .binary_search_by_key(&key, |entry| entry.key)
            .ok()
            .map(|index| (self.entries[index].rank, self.entries[index].result))
    }
}

pub fn merge(symbols: &[u32], table: &MergeTable, out: &mut Vec<u32>) {
    let mut current = symbols.to_vec();

    loop {
        let mut best: Option<(u32, usize, u32)> = None;
        for index in 0..current.len().saturating_sub(1) {
            if let Some((rank, result)) = table.rank(current[index], current[index + 1]) {
                let better = match best {
                    Some((best_rank, _, _)) => rank < best_rank,
                    None => true,
                };
                if better {
                    best = Some((rank, index, result));
                }
            }
        }

        let Some((_, position, result)) = best else {
            break;
        };

        let left = current[position];
        let right = current[position + 1];
        let mut next = Vec::with_capacity(current.len());
        let mut index = 0usize;
        while index < current.len() {
            if index + 1 < current.len() && current[index] == left && current[index + 1] == right {
                next.push(result);
                index += 2;
            } else {
                next.push(current[index]);
                index += 1;
            }
        }
        current = next;
    }

    out.extend_from_slice(&current);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn table(entries: &[(u32, u32, u32)]) -> MergeTable {
        MergeTable::new(
            entries
                .iter()
                .enumerate()
                .map(|(rank, &(left, right, result))| MergeEntry {
                    key: merge_key(left, right),
                    rank: rank as u32,
                    result,
                })
                .collect(),
        )
    }

    fn run(symbols: &[u32], merges: &MergeTable) -> Vec<u32> {
        let mut out = Vec::new();
        merge(symbols, merges, &mut out);
        out
    }

    #[test]
    fn merges_chain_to_a_single_symbol() {
        let merges = table(&[(1, 2, 4), (4, 3, 5)]);
        assert_eq!(run(&[1, 2, 3], &merges), vec![5]);
    }

    #[test]
    fn applies_lowest_rank_first() {
        let merges = table(&[(1, 2, 4), (2, 3, 5)]);
        assert_eq!(run(&[1, 2, 3], &merges), vec![4, 3]);
    }

    #[test]
    fn merges_every_occurrence() {
        let merges = table(&[(1, 2, 4)]);
        assert_eq!(run(&[1, 2, 1, 2], &merges), vec![4, 4]);
    }

    #[test]
    fn leaves_unknown_pairs_alone() {
        let merges = table(&[(1, 2, 4)]);
        assert_eq!(run(&[3, 3], &merges), vec![3, 3]);
        assert_eq!(run(&[], &merges), Vec::<u32>::new());
    }

    #[test]
    fn finds_entries_by_key() {
        let merges = table(&[(7, 8, 9)]);
        assert_eq!(merges.rank(7, 8), Some((0, 9)));
        assert_eq!(merges.rank(8, 7), None);
        assert_eq!(merges.len(), 1);
    }
}
