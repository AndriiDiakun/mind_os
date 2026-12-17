use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::style::Style;

use crate::model_meta::{read_model_metadata, MetadataError};

use super::output;

const SAMPLES: [&str; 2] = ["Hello", "Привіт"];

pub fn run(rest: &str, lang: Lang) {
    let path = rest.trim();
    if path.is_empty() {
        output::message(Style::Error, Msg::UsageModel, lang);
        return;
    }
    let metadata = match read_model_metadata(path) {
        Ok(metadata) => metadata,
        Err(MetadataError::File(code)) => {
            output::error("model", code, lang);
            return;
        }
        Err(MetadataError::Gguf(error)) => {
            output::line(
                Style::Error,
                &format!("{} {}", text(Msg::GgufInvalid, lang), error),
            );
            return;
        }
        Err(MetadataError::Unsupported(error)) => {
            output::line(
                Style::Error,
                &format!("{} {}", text(Msg::ModelUnsupported, lang), error),
            );
            return;
        }
    };

    output::prefixed(Style::Title, Msg::ModelTitle, &format!(" {path}"), lang);
    let architecture = metadata.architecture.as_deref().unwrap_or("?");
    let config = metadata.config;
    let tokenizer = metadata.tokenizer;
    output::line(
        Style::Text,
        &format!(
            "{}: {}",
            text(Msg::ModelArchitecture, lang),
            architecture
        ),
    );
    output::line(
        Style::Text,
        &format!(
            "{}: {}, {}: {}",
            text(Msg::ModelLayers, lang),
            config.layers,
            text(Msg::ModelHidden, lang),
            config.hidden
        ),
    );
    output::line(
        Style::Text,
        &format!(
            "{}: {}, {}: {}",
            text(Msg::ModelFeedForward, lang),
            config.feed_forward,
            text(Msg::ModelHeadDim, lang),
            config.head_dim
        ),
    );
    output::line(
        Style::Text,
        &format!(
            "{}: {}, {}: {}",
            text(Msg::ModelHeads, lang),
            config.heads,
            text(Msg::ModelKvHeads, lang),
            config.heads_kv
        ),
    );
    let vocab = match metadata.context {
        Some(context) => format!(
            "{}: {}, {}: {}",
            text(Msg::ModelVocab, lang),
            config.vocab,
            text(Msg::ModelContext, lang),
            context
        ),
        None => format!("{}: {}", text(Msg::ModelVocab, lang), config.vocab),
    };
    output::line(Style::Text, &vocab);
    output::line(
        Style::Text,
        &format!(
            "{}: {}, {}: {}, {}: {}",
            text(Msg::ModelTokenizer, lang),
            tokenizer.token_count(),
            text(Msg::ModelMerges, lang),
            tokenizer.merge_count(),
            text(Msg::ModelSpecials, lang),
            tokenizer.special_count()
        ),
    );
    for sample in SAMPLES {
        let ids = tokenizer.encode_to_vec(sample);
        let joined: Vec<String> = ids.iter().map(|id| format!("{id}")).collect();
        output::line(
            Style::Text,
            &format!(
                "{}: \"{}\": {}",
                text(Msg::ModelSample, lang),
                sample,
                joined.join(", ")
            ),
        );
        output::line(
            Style::Text,
            &format!(
                "{}: \"{}\"",
                text(Msg::ModelDecoded, lang),
                tokenizer.decode(&ids)
            ),
        );
    }
}
