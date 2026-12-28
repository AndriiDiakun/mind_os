use mindlm_core::tokenizer::Tokenizer;

use crate::chatml::ChatFormat;

pub fn collect(
    tokenizer: &Tokenizer,
    format: ChatFormat,
    extra: &[String],
) -> Result<Vec<u32>, String> {
    let mut stops = format
        .stop_ids(tokenizer)
        .map_err(|error| error.to_string())?;
    for marker in extra {
        let id = marker_id(
            marker,
            |text| tokenizer.token_id(text),
            tokenizer.token_count(),
        )?;
        push(&mut stops, id);
    }
    Ok(stops)
}

fn marker_id<F>(marker: &str, exact: F, vocab: usize) -> Result<u32, String>
where
    F: Fn(&str) -> Option<u32>,
{
    let marker = marker.trim();
    if marker.is_empty() {
        return Err(String::from("--stop needs a token or a token id"));
    }
    if let Some(id) = exact(marker) {
        return Ok(id);
    }
    let id = marker
        .parse::<u32>()
        .map_err(|_| format!("--stop {marker}: no such token"))?;
    if id as usize >= vocab {
        return Err(format!("--stop {marker}: no token with id {id}"));
    }
    Ok(id)
}

fn push(stops: &mut Vec<u32>, id: u32) {
    if !stops.contains(&id) {
        stops.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_ids_unique() {
        let mut stops = Vec::new();
        push(&mut stops, 3);
        push(&mut stops, 3);
        push(&mut stops, 5);
        assert_eq!(stops, [3, 5]);
    }

    #[test]
    fn accepts_a_token_id() {
        assert_eq!(marker_id("7", |_| None, 10).expect("id"), 7);
    }

    #[test]
    fn rejects_an_id_outside_the_vocabulary() {
        assert!(marker_id("10", |_| None, 10).is_err());
    }

    #[test]
    fn prefers_a_token_over_a_number() {
        assert_eq!(
            marker_id("5", |text| (text == "5").then_some(3), 10).expect("id"),
            3
        );
    }

    #[test]
    fn rejects_unknown_text() {
        assert!(marker_id("never", |_| None, 10).is_err());
    }

    #[test]
    fn rejects_an_empty_marker() {
        assert!(marker_id("  ", |_| None, 10).is_err());
    }
}
