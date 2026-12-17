use mindos_common::errno::text_for;
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::style::Style;

use crate::{println, set_style};

pub fn line(style: Style, message: &str) {
    set_style(style as u8);
    println!("{}", message);
}

pub fn message(style: Style, msg: Msg, lang: Lang) {
    line(style, text(msg, lang));
}

pub fn prefixed(style: Style, prefix: Msg, suffix: &str, lang: Lang) {
    set_style(style as u8);
    println!("{}{}", text(prefix, lang), suffix);
}

pub fn error(context: &str, code: i64, lang: Lang) {
    set_style(Style::Error as u8);
    println!("{}: {} ({})", context, text_for(code, lang), code);
}

pub fn status(prefix: Msg, code: i64, lang: Lang) {
    set_style(Style::Muted as u8);
    println!("{} {:#x}", text(prefix, lang), code);
}
