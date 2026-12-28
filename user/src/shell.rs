mod commands;
pub mod file_source;
mod gguf;
mod model;
mod output;
mod system;

use mindos_common::command::{self, Command, Target};
use mindos_common::i18n::{text, Lang, Msg};
use mindos_common::style::Style;

use alloc::string::String;
use crate::{lang as query_lang, println, read, set_prompt, set_style, yield_now, LANG_UK};

const LINE_LIMIT: usize = 256;

fn current_lang() -> Lang {
    if query_lang() == LANG_UK {
        Lang::Uk
    } else {
        Lang::En
    }
}

fn read_line(buffer: &mut [u8]) -> Option<usize> {
    loop {
        let count = read(0, buffer);
        if count > 0 {
            return Some(count as usize);
        }
        if count < 0 {
            return None;
        }
        yield_now();
    }
}

fn trim_line(bytes: &[u8]) -> &str {
    let text = core::str::from_utf8(bytes).unwrap_or("");
    text.trim_matches(|ch: char| matches!(ch, '\r' | '\n' | ' ' | '\t'))
}

fn print_help(lang: Lang) {
    output::message(Style::Title, Msg::HelpShellTitle, lang);
    let width = command::usage_width(Target::Shell) + command::HELP_GAP;
    for group in command::HELP_GROUPS {
        let mut started = false;
        for entry in command::help_entries(Target::Shell) {
            if command::group_of(entry.command) != group {
                continue;
            }
            if !started {
                started = true;
                output::message(Style::Title, group.title(), lang);
                let mut rule = String::from("  ");
                for _ in 0..width {
                    rule.push('-');
                }
                output::line(Style::Muted, &rule);
            }
            set_style(Style::Muted as u8);
            println!(
                "  {:<width$}- {}",
                entry.usage,
                text(entry.description, lang),
                width = width
            );
        }
    }
}

fn execute(line: &str, lang: &mut Lang, app: &'static str, app_version: &'static str) -> bool {
    let (name, rest) = command::split_command(line);
    let Some(parsed) = Command::parse(name) else {
        if commands::launch(name) >= 0 {
            return true;
        }
        output::message(Style::Error, Msg::UnknownCommand, *lang);
        return true;
    };
    if !command::allowed(parsed, Target::Shell) {
        output::message(Style::Error, Msg::UnknownCommand, *lang);
        return true;
    }
    match parsed {
        Command::Help => print_help(*lang),
        Command::Exit => return false,
        Command::Ls => commands::ls(rest, *lang),
        Command::Cd => commands::cd(rest, *lang),
        Command::Pwd => commands::pwd(*lang),
        Command::Cat => commands::cat(rest, *lang),
        Command::Copy => commands::copy(rest, *lang),
        Command::Move => commands::move_file(rest, *lang),
        Command::Write => commands::write(rest, *lang),
        Command::Rm => commands::rm(rest, *lang),
        Command::Mkdir => commands::mkdir(rest, *lang),
        Command::Rmdir => commands::rmdir(rest, *lang),
        Command::Echo => output::line(Style::Text, rest),
        Command::Run => commands::run(rest, *lang),
        Command::Edit => commands::edit(rest, *lang),
        Command::Gguf => gguf::run(rest, *lang),
        Command::Model => model::run(rest, *lang),
        Command::Chat => commands::chat(rest, *lang),
        Command::Ram => commands::ram(rest, *lang),
        Command::Drives => commands::drives(*lang),
        Command::Drive => commands::drive(rest, *lang),
        Command::Mem => commands::mem(*lang),
        Command::Cpu => commands::cpu(*lang),
        Command::Savelog => commands::savelog(*lang),
        Command::Uptime => commands::uptime(*lang),
        Command::Lang => commands::lang(rest, lang),
        Command::Theme => system::theme_command(rest, *lang),
        Command::Info => system::info(*lang, app, app_version),
        Command::About => system::about(*lang, app, app_version),
        Command::Keys => system::keys_command(rest, *lang),
        Command::Reboot => system::reboot_command(rest, *lang),
        Command::Shutdown => system::shutdown_command(rest, *lang),
        Command::Clear => {
            crate::clear_screen();
        }
        _ => output::message(Style::Error, Msg::UnknownCommand, *lang),
    }
    true
}

pub fn run(welcome: bool, app: &'static str, app_version: &'static str) -> ! {
    let mut lang = current_lang();
    if welcome {
        output::message(Style::Hint, Msg::ShellWelcome, lang);
    }
    let mut buffer = [0u8; LINE_LIMIT];
    loop {
        let _ = set_prompt("mind> ", "");
        let Some(count) = read_line(&mut buffer) else {
            output::message(Style::Error, Msg::ShellInputFailed, lang);
            break;
        };
        let line = trim_line(&buffer[..count]);
        if line.is_empty() {
            continue;
        }
        let (name, _) = command::split_command(line);
        let clearing = Command::parse(name) == Some(Command::Clear);
        let mark = crate::heap::mark();
        let alive = execute(line, &mut lang, app, app_version);
        crate::heap::reset(mark);
        if !alive {
            break;
        }
        if !clearing {
            println!();
        }
    }
    output::message(Style::Hint, Msg::SessionEnded, lang);
    let _ = set_prompt("", "");
    crate::exit(0)
}
