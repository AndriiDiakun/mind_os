use alloc::format;
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::style::Style;
use mindos_common::theme::ThemeKind;
use mindos_common::version;

use crate::{build_info, keys, reboot, shutdown, theme_get, theme_set};

use super::output;

const BUILD_LIMIT: usize = 128;

fn build_lines(buffer: &mut [u8; BUILD_LIMIT]) -> (&str, &str) {
    let count = build_info(buffer);
    if count <= 0 {
        return ("?", "?");
    }
    let text = core::str::from_utf8(&buffer[..count as usize]).unwrap_or("?\n?");
    let mut parts = text.splitn(2, '\n');
    let version = parts.next().unwrap_or("?");
    let stamp = parts.next().unwrap_or("?");
    (version, stamp)
}

fn layout_label(id: u64) -> &'static str {
    if id == 1 {
        "UK"
    } else {
        "EN"
    }
}

pub fn info(lang: Lang, app: &str, app_version: &str) {
    let mut buffer = [0u8; BUILD_LIMIT];
    let (kernel_version, stamp) = build_lines(&mut buffer);
    output::prefixed(Style::Success, Msg::InfoTitlePrefix, kernel_version, lang);
    output::prefixed(Style::Text, Msg::InfoBuildPrefix, stamp, lang);
    output::prefixed(
        Style::Text,
        Msg::InfoAppPrefix,
        &version::label(app, app_version),
        lang,
    );
    output::message(Style::Text, Msg::InfoArch, lang);
    output::message(Style::Text, Msg::InfoStorage, lang);
    output::message(Style::Text, Msg::InfoInput, lang);
    output::message(Style::Text, Msg::InfoLicense, lang);
}

pub fn about(lang: Lang, app: &str, app_version: &str) {
    output::message(Style::Success, Msg::AboutTagline, lang);
    output::message(Style::Text, Msg::AboutCopyright, lang);
    output::message(Style::Text, Msg::AboutLicense, lang);
    output::message(Style::Text, Msg::AboutWarranty, lang);
    output::message(Style::Muted, Msg::AboutLicenseFile, lang);
    output::message(Style::Accent, Msg::AboutThanksHeader, lang);
    for credit in mindos_common::credits::THANKS {
        output::line(
            Style::Text,
            &format!("  {} - {}", credit.name(lang), credit.role(lang)),
        );
    }
    output::prefixed(
        Style::Accent,
        Msg::AboutSourcePrefix,
        "https://github.com/AndriiDiakun/mind_os",
        lang,
    );
    let mut buffer = [0u8; BUILD_LIMIT];
    let (_, stamp) = build_lines(&mut buffer);
    output::prefixed(Style::Text, Msg::AboutBuildPrefix, stamp, lang);
    output::prefixed(
        Style::Text,
        Msg::AboutAppPrefix,
        &version::label(app, app_version),
        lang,
    );
}

pub fn theme_command(rest: &str, lang: Lang) {
    let arg = rest.trim();
    if arg.is_empty() {
        let current = ThemeKind::from_id(theme_get().max(0) as u64).unwrap_or(ThemeKind::Hud);
        output::line(
            Style::Text,
            &format!("{}{}", text(Msg::ThemeNowPrefix, lang), current.name()),
        );
        return;
    }
    let Some(kind) = ThemeKind::parse(arg) else {
        output::message(Style::Error, Msg::BadTheme, lang);
        return;
    };
    let result = theme_set(kind.id());
    if result < 0 {
        output::error("theme", result, lang);
        return;
    }
    output::line(
        Style::Success,
        &format!("{}{}", text(Msg::ThemeNowPrefix, lang), kind.name()),
    );
}

pub fn keys_command(rest: &str, lang: Lang) {
    let name = rest.trim();
    if name.is_empty() {
        let current = keys(0, 0);
        output::prefixed(Style::Accent, Msg::KeysNowPrefix, layout_label(current as u64), lang);
        return;
    }
    let target = if name.eq_ignore_ascii_case("eng")
        || name.eq_ignore_ascii_case("en")
        || name.eq_ignore_ascii_case("english")
    {
        0
    } else if name.eq_ignore_ascii_case("uk")
        || name.eq_ignore_ascii_case("ua")
        || name.eq_ignore_ascii_case("ukrainian")
    {
        1
    } else {
        output::message(Style::Error, Msg::BadKeys, lang);
        return;
    };
    keys(1, target);
    output::prefixed(Style::Success, Msg::KeysNowPrefix, layout_label(target), lang);
}

pub fn reboot_command(rest: &str, lang: Lang) {
    let arg = rest.trim();
    if arg.is_empty() {
        output::message(Style::Error, Msg::RebootMsg, lang);
        reboot(0);
        return;
    }
    if arg.eq_ignore_ascii_case("recovery") {
        output::message(Style::Error, Msg::RebootRecoveryMsg, lang);
        reboot(1);
        return;
    }
    output::message(Style::Error, Msg::UsageReboot, lang);
}

pub fn shutdown_command(rest: &str, lang: Lang) {
    if !rest.trim().is_empty() {
        output::message(Style::Error, Msg::UsageShutdown, lang);
        return;
    }
    output::message(Style::Error, Msg::ShutdownMsg, lang);
    shutdown();
}
