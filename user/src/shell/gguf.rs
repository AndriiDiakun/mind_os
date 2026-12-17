use alloc::format;

use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::lm;
use mindos_common::style::Style;

use super::file_source::FileSource;
use super::output;
use crate::{progress, uptime_ms};

pub fn run(rest: &str, lang: Lang) {
    let mut parts = rest.split_whitespace();
    let Some(path) = parts.next() else {
        output::message(Style::Error, Msg::UsageGguf, lang);
        return;
    };
    let mut scan = false;
    for extra in parts {
        if extra.eq_ignore_ascii_case("scan") {
            scan = true;
        } else {
            output::message(Style::Error, Msg::UsageGguf, lang);
            return;
        }
    }
    if scan {
        scan_file(path, lang);
    } else {
        describe(path, lang);
    }
}

fn describe(path: &str, lang: Lang) {
    let source = match FileSource::open(path) {
        Ok(source) => source,
        Err(code) => {
            output::error("gguf", code, lang);
            return;
        }
    };
    let summary = match lm::summarize(source) {
        Ok(summary) => summary,
        Err(error) => {
            output::line(
                Style::Error,
                &format!("{} {}", text(Msg::GgufInvalid, lang), error),
            );
            return;
        }
    };
    output::prefixed(Style::Title, Msg::GgufTitle, &format!(" {path}"), lang);
    for line in lm::summary_lines(lang, &summary) {
        output::line(Style::Text, &line);
    }
}

fn scan_file(path: &str, lang: Lang) {
    let source = match FileSource::open(path) {
        Ok(source) => source,
        Err(code) => {
            output::error("gguf", code, lang);
            return;
        }
    };
    let scan = match lm::scan_source(
        &source,
        uptime_ms,
        Some(&mut |done: u64, total: u64| {
            let _ = progress(done, total, mindos_common::progress::SCAN);
        }),
    ) {
        Ok(scan) => scan,
        Err(_) => {
            let _ = progress(0, 0, mindos_common::progress::SCAN);
            output::message(Style::Error, Msg::ErrRead, lang);
            return;
        }
    };
    let _ = progress(0, 0, mindos_common::progress::SCAN);
    output::prefixed(Style::Title, Msg::GgufTitle, &format!(" {path}"), lang);
    for line in lm::scan_lines(lang, &scan) {
        output::line(Style::Text, &line);
    }
}
