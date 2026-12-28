use alloc::string::String;
use alloc::vec::Vec;

use super::{
    TokenizerError, TOKEN_TYPE_CONTROL, TOKEN_TYPE_UNKNOWN, TOKEN_TYPE_USER_DEFINED,
};

pub struct SpecialToken {
    pub text: String,
    pub id: u32,
}

pub fn collect(
    tokens: &[String],
    types: &[i32],
    include_unknown: bool,
    flags: &mut [bool],
) -> Result<Vec<SpecialToken>, TokenizerError> {
    let mut specials = Vec::new();
    for (id, token) in tokens.iter().enumerate() {
        let kind = types[id];
        let is_special = kind == TOKEN_TYPE_CONTROL
            || kind == TOKEN_TYPE_USER_DEFINED
            || (include_unknown && kind == TOKEN_TYPE_UNKNOWN);
        if !is_special {
            continue;
        }
        if token.is_empty() {
            return Err(TokenizerError::EmptySpecialToken);
        }
        flags[id] = true;
        specials.push(SpecialToken {
            text: token.clone(),
            id: id as u32,
        });
    }
    specials.sort_by(|left, right| right.text.len().cmp(&left.text.len()));
    Ok(specials)
}

pub fn encode<F>(
    specials: &[SpecialToken],
    strip_whitespace: bool,
    text: &str,
    out: &mut Vec<u32>,
    mut plain: F,
) where
    F: FnMut(&str, &mut Vec<u32>),
{
    let mut rest = text;
    loop {
        let mut best: Option<(usize, u32, usize)> = None;
        for special in specials {
            if let Some(position) = rest.find(special.text.as_str()) {
                let length = special.text.len();
                let better = match best {
                    Some((best_position, _, best_length)) => {
                        position < best_position
                            || (position == best_position && length > best_length)
                    }
                    None => true,
                };
                if better {
                    best = Some((position, special.id, length));
                }
            }
        }
        match best {
            Some((position, id, length)) => {
                let before = &rest[..position];
                let before = if strip_whitespace {
                    before.trim_end()
                } else {
                    before
                };
                plain(before, out);
                out.push(id);
                let after = &rest[position + length..];
                rest = if strip_whitespace {
                    after.trim_start()
                } else {
                    after
                };
            }
            None => {
                plain(rest, out);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn special(text: &str, id: u32) -> SpecialToken {
        SpecialToken {
            text: String::from(text),
            id,
        }
    }

    #[test]
    fn matches_leftmost_longest_without_stripping() {
        let specials = [special("<|end|>", 1), special("<|end|>more", 2)];
        let mut out = Vec::new();
        encode(
            &specials,
            false,
            "a <|end|>more b<|end|>",
            &mut out,
            |text, out| {
                if !text.is_empty() {
                    out.push(text.len() as u32 + 10);
                }
            },
        );
        assert_eq!(out, [12, 2, 12, 1]);
    }

    #[test]
    fn strips_whitespace_around_specials() {
        let specials = [special("<|end|>", 1)];
        let mut out = Vec::new();
        encode(
            &specials,
            true,
            "a \t<|end|>\n b",
            &mut out,
            |text, out| {
                out.extend(text.bytes().map(u32::from));
            },
        );
        assert_eq!(out, [b'a' as u32, 1, b'b' as u32]);
        out.clear();
        encode(&specials, true, " <|end|> ", &mut out, |text, out| {
            out.extend(text.bytes().map(u32::from));
        });
        assert_eq!(out, [1]);
    }

    #[test]
    fn rejects_empty_special_in_collection() {
        let tokens = vec![String::from(""), String::from("<|end|>")];
        let types = vec![TOKEN_TYPE_CONTROL, TOKEN_TYPE_CONTROL];
        let mut flags = vec![false; 2];
        assert!(matches!(
            collect(&tokens, &types, false, &mut flags).err(),
            Some(TokenizerError::EmptySpecialToken)
        ));
    }
}
