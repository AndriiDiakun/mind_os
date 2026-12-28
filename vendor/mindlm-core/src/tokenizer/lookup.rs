use alloc::string::String;
use alloc::vec::Vec;

pub(super) fn sorted_ids(tokens: &[String]) -> Vec<u32> {
    let mut sorted: Vec<u32> = (0..tokens.len() as u32).collect();
    sorted.sort_by(|&left, &right| {
        tokens[left as usize]
            .cmp(&tokens[right as usize])
            .then(left.cmp(&right))
    });
    sorted
}

pub(super) fn find(tokens: &[String], sorted: &[u32], text: &str) -> Option<u32> {
    let mut low = 0usize;
    let mut high = sorted.len();
    while low < high {
        let middle = low + (high - low) / 2;
        let id = sorted[middle];
        if tokens[id as usize].as_str() < text {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    let id = *sorted.get(low)?;
    (tokens[id as usize].as_str() == text).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tokens_and_prefers_the_lowest_id() {
        let tokens = vec![
            String::from("beta"),
            String::from("alpha"),
            String::from("alpha"),
        ];
        let sorted = sorted_ids(&tokens);
        assert_eq!(find(&tokens, &sorted, "alpha"), Some(1));
        assert_eq!(find(&tokens, &sorted, "beta"), Some(0));
        assert_eq!(find(&tokens, &sorted, "gamma"), None);
        assert_eq!(find(&tokens, &sorted, ""), None);
    }
}
