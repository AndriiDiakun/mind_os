use core::sync::atomic::{AtomicU8, Ordering};

pub use mindos_common::i18n::{Lang, Msg};

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

pub fn current_lang() -> Lang {
    if CURRENT_LANG.load(Ordering::Relaxed) == Lang::Uk as u8 {
        Lang::Uk
    } else {
        Lang::En
    }
}

pub fn set_lang(lang: Lang) {
    CURRENT_LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn tr(msg: Msg) -> &'static str {
    mindos_common::i18n::text(msg, current_lang())
}

pub fn plural(count: u32, one: Msg, few: Msg, many: Msg) -> &'static str {
    let msg = match mindos_common::i18n::plural_form(count, current_lang()) {
        0 => one,
        1 => few,
        _ => many,
    };
    tr(msg)
}
