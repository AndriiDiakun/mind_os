use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use embedded_graphics::pixelcolor::Rgb888;
use mindos_common::command::{self, Command, Target};
use mindos_common::format::{format_uptime_into, UptimeUnits};
use mindos_common::style::Style;
use mindos_common::theme::ThemeKind;
use crate::kernel::drivers::block::{BlockDevice, SECTOR_SIZE};
use crate::kernel::drivers::cpu::CpuInfo;
use crate::kernel::drivers::keymap::{self, KeyboardLayout};
use crate::kernel::drivers::usb;
use crate::kernel::fs::{err_text, parse_drive_id, FsError, VfsManager};
use crate::kernel::install;
use crate::kernel::lm::{self, report, LmError};
use crate::kernel::memory::KERNEL_HEAP_SIZE;
use crate::kernel::memory::paging::{self, report as paging_report};
use crate::kernel::services::console;
use crate::kernel::sysinfo;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::buildinfo;
use crate::kernel::utils::cmos;
use crate::kernel::utils::i18n::{current_lang, set_lang, tr, Lang, Msg};
use crate::kernel::utils::reboot;
use crate::kernel::utils::serial;
use crate::kernel::utils::timer;
use crate::kernel::BootInfo;
use super::editor::EDITOR_MAX_BYTES;
use super::{listing, theme};

pub enum CommandOutput {
    Single(String, Rgb888),
    Multiple(Vec<(String, Rgb888)>),
    Clear,
    StartLogPager { lines: Vec<String> },
    StartEditor { path: String, content: Vec<u8> },
    StartUser,
}

fn single(text: &'static str, color: Rgb888) -> CommandOutput {
    CommandOutput::Single(String::from(text), color)
}

fn error(text: &'static str) -> CommandOutput {
    CommandOutput::Single(String::from(text), theme::red())
}

const PATH_LIMIT: usize = 48;
const CAT_LIMIT: u64 = EDITOR_MAX_BYTES as u64;

fn clamp_path(path: &str, max: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max {
        return String::from(path);
    }
    let keep = max.saturating_sub(3) / 2;
    let mut out: String = chars[..keep].iter().collect();
    out.push_str("...");
    out.extend(chars[chars.len() - keep..].iter());
    out
}

fn styled(lines: Vec<(String, Style)>) -> CommandOutput {
    CommandOutput::Multiple(
        lines
            .into_iter()
            .map(|(text, style)| (text, theme::style_color(style)))
            .collect(),
    )
}

fn list_command(vfs: &VfsManager, target: Option<&str>) -> CommandOutput {
    let listing = match target {
        Some(path) => vfs.list_dir_at(path),
        None => vfs.list_dir_at("."),
    };
    let (path, entries) = match listing {
        Ok(listing) => listing,
        Err(err) => return error(err_text(err)),
    };
    let mut title = String::from(tr(Msg::DirTitlePrefix));
    title.push_str(&clamp_path(&path, PATH_LIMIT));
    let mut output = vec![(title, theme::mauve())];
    if entries.is_empty() {
        output.push((String::from(tr(Msg::EmptyDir)), theme::overlay()));
        return CommandOutput::Multiple(output);
    }
    let items: Vec<listing::Item> = entries
        .iter()
        .map(|entry| listing::Item {
            name: &entry.name,
            is_dir: entry.is_dir,
            size: entry.size,
        })
        .collect();
    output.extend(listing::layout(&items, console::columns()).into_iter().map(
        |(text, kind)| match kind {
            listing::RowKind::Dir => (text, theme::teal()),
            listing::RowKind::File => (text, theme::text()),
        },
    ));
    CommandOutput::Multiple(output)
}

fn cat_command(vfs: &VfsManager, target: &str) -> CommandOutput {
    let data = match vfs.read_file(target, CAT_LIMIT) {
        Ok(data) => data,
        Err(err) => return error(err_text(err)),
    };
    let mut heading = String::from(tr(Msg::CatHeaderPrefix));
    heading.push_str(&clamp_path(target, PATH_LIMIT));
    let mut output = vec![(heading, theme::mauve())];
    if data.is_empty() {
        output.push((String::from(tr(Msg::EmptyFile)), theme::overlay()));
        return CommandOutput::Multiple(output);
    }
    let text = String::from_utf8_lossy(&data);
    output.extend(text.lines().map(|line| (String::from(line), theme::text())));
    CommandOutput::Multiple(output)
}

fn split_write_args(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim_start();
    let (name, body) = if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        (
            String::from(&after_quote[..end]),
            String::from(after_quote[end + 1..].trim()),
        )
    } else {
        let split = rest.find(char::is_whitespace)?;
        (String::from(&rest[..split]), String::from(rest[split..].trim()))
    };
    if name.is_empty() {
        return None;
    }
    let body = body
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(&body);
    Some((name, String::from(body)))
}

fn write_command(vfs: &VfsManager, rest: &str) -> CommandOutput {
    if rest.is_empty() {
        return error(tr(Msg::UsageWrite));
    }
    let (target, body) = match split_write_args(rest) {
        Some(parts) => parts,
        None => (quoted_arg(&[rest]), String::new()),
    };
    if body.is_empty() {
        return open_editor(vfs, target);
    }
    let mut data = body;
    data.push('\n');
    match vfs.write_file(&target, data.as_bytes()) {
        Ok(()) => {
            let mut msg = String::from(tr(Msg::WriteOkPrefix));
            msg.push_str(&clamp_path(&target, PATH_LIMIT));
            CommandOutput::Single(msg, theme::green())
        }
        Err(err) => error(err_text(err)),
    }
}

fn bench(vfs: &VfsManager, arg: Option<&str>) -> CommandOutput {
    let Some(drive) = vfs.current_drive() else {
        return error(tr(Msg::NoDrivesDetected));
    };
    if !drive.is_online() {
        return error(tr(Msg::ErrDriveOffline));
    }
    let mib = match arg {
        Some(raw) => match raw.trim().parse::<u32>() {
            Ok(value) if value > 0 => value.min(BENCH_MIB_MAX),
            _ => return error(tr(Msg::BadBenchSize)),
        },
        None => BENCH_MIB_DEFAULT,
    };
    let sectors = (mib as u64 * (1024 * 1024 / SECTOR_SIZE as u64))
        .min(drive.sectors() as u64) as u32;
    if sectors == 0 {
        return error(tr(Msg::NoDrivesDetected));
    }
    let mut buf = vec![0u8; BENCH_CHUNK as usize * SECTOR_SIZE];
    let hz = timer::tsc_hz();
    let start_tsc = timer::read_tsc();
    let started_ms = timer::uptime_ms();
    let mut done = 0u32;
    while done < sectors {
        let run = (sectors - done).min(BENCH_CHUNK);
        if drive.read_sectors(done, run, &mut buf).is_err() {
            return error(tr(Msg::ErrRead));
        }
        done += run;
    }
    let elapsed_us = match hz {
        Some(hz) => timer::read_tsc().wrapping_sub(start_tsc) * 1_000_000 / hz,
        None => timer::uptime_ms().saturating_sub(started_ms) * 1000,
    }
    .max(1);
    let bytes = sectors as u64 * SECTOR_SIZE as u64;
    let tenths = bytes * 10 * 1_000_000 / (elapsed_us * 1024 * 1024);
    let mut text = String::from(tr(Msg::BenchPrefix));
    text.push_str(&format!("{} MiB", bytes / (1024 * 1024)));
    text.push_str(tr(Msg::BenchIn));
    text.push_str(&format!(
        "{}.{}",
        elapsed_us / 1000,
        (elapsed_us % 1000) / 100
    ));
    text.push_str(tr(Msg::BenchMillis));
    text.push_str(&format!("{}.{}", tenths / 10, tenths % 10));
    text.push_str(tr(Msg::BenchSpeed));
    CommandOutput::Single(text, theme::green())
}

fn quoted_arg(args: &[&str]) -> String {
    let joined = args.join(" ");
    let trimmed = joined.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        return String::from(&trimmed[1..trimmed.len() - 1]);
    }
    String::from(trimmed)
}

fn gguf_args(parts: &[&str]) -> Option<(String, bool)> {
    let rest = parts.get(1..)?;
    let (target, full_scan) = match rest {
        ["scan"] => return None,
        ["scan", tail @ ..] => (quoted_arg(tail), true),
        _ => match rest.split_last() {
            Some((last, head)) if !head.is_empty() && last.eq_ignore_ascii_case("scan") => {
                (quoted_arg(head), true)
            }
            _ => (quoted_arg(rest), false),
        },
    };
    if target.trim().is_empty() {
        return None;
    }
    Some((target, full_scan))
}

fn gguf_command(
    vfs: &VfsManager,
    parts: &[&str],
    progress: &mut dyn FnMut(u64, u64),
) -> CommandOutput {
    let Some((target, full_scan)) = gguf_args(parts) else {
        return error(tr(Msg::UsageGguf));
    };
    let lines = if full_scan {
        lm::scan_with_progress(vfs, &target, progress).map(|scan| report::scan_lines(&scan))
    } else {
        lm::describe(vfs, &target).map(|summary| report::summary_lines(&summary))
    };
    match lines {
        Ok(lines) => {
            let mut output = Vec::with_capacity(lines.len() + 1);
            output.push((format!("{} {}", tr(Msg::GgufTitle), target), theme::mauve()));
            output.extend(lines.into_iter().map(|line| (line, theme::subtext())));
            CommandOutput::Multiple(output)
        }
        Err(LmError::Fs(err)) => error(err_text(err)),
        Err(LmError::Gguf(err)) => {
            CommandOutput::Single(format!("{} {}", tr(Msg::GgufInvalid), err), theme::red())
        }
        Err(LmError::Source) => error(tr(Msg::ErrRead)),
    }
}

fn read_editor_content(vfs: &VfsManager, path: &str) -> Result<Vec<u8>, CommandOutput> {
    let mut reader = match vfs.open_file(path) {
        Ok(reader) => reader,
        Err(FsError::NotFound) => return Ok(Vec::new()),
        Err(err) => return Err(error(err_text(err))),
    };
    if reader.size() as usize > EDITOR_MAX_BYTES {
        return Err(error(tr(Msg::EditorTooLarge)));
    }
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match vfs.read_next(reader.as_mut(), &mut buf) {
            Ok(0) => break,
            Ok(read) => {
                data.extend_from_slice(&buf[..read]);
                if data.len() > EDITOR_MAX_BYTES {
                    return Err(error(tr(Msg::EditorTooLarge)));
                }
            }
            Err(err) => return Err(error(err_text(err))),
        }
    }
    Ok(data)
}

fn open_editor(vfs: &VfsManager, path: String) -> CommandOutput {
    match read_editor_content(vfs, &path) {
        Ok(content) => CommandOutput::StartEditor { path, content },
        Err(output) => output,
    }
}

const BENCH_MIB_DEFAULT: u32 = 4;
const BENCH_MIB_MAX: u32 = 256;
const BENCH_CHUNK: u32 = 256;

pub fn execute_command(
    input: &str,
    cpu_info: &CpuInfo,
    boot_info: &BootInfo,
    vfs: &VfsManager,
    progress: &mut dyn FnMut(u64, u64),
) -> CommandOutput {
    let text = input.trim();
    if text.is_empty() {
        return CommandOutput::Multiple(Vec::new());
    }

    let parts: Vec<&str> = text.split_whitespace().collect();
    let Some(parsed) = Command::parse(parts[0]) else {
        return error(tr(Msg::UnknownCommand));
    };
    if !command::allowed(parsed, Target::Kernel) {
        return error(tr(Msg::UnknownCommand));
    }

    match parsed {
        Command::Help => {
            let mut list = vec![
                (String::from(tr(Msg::HelpSystemTitle)), theme::lavender()),
            ];
            let width = command::usage_width(Target::Kernel) + command::HELP_GAP;
            for group in command::HELP_GROUPS {
                let mut started = false;
                for entry in command::help_entries(Target::Kernel) {
                    if command::group_of(entry.command) != group {
                        continue;
                    }
                    if !started {
                        started = true;
                        list.push((String::from(tr(group.title())), theme::green()));
                        let mut rule = String::from("  ");
                        for _ in 0..width {
                            rule.push('-');
                        }
                        list.push((rule, theme::subtext()));
                    }
                    let mut line = String::from("  ");
                    line.push_str(entry.usage);
                    for _ in entry.usage.chars().count()..width {
                        line.push(' ');
                    }
                    line.push_str("- ");
                    line.push_str(tr(entry.description));
                    list.push((line, theme::subtext()));
                }
            }
            CommandOutput::Multiple(list)
        }
        Command::Start => {
            if parts.len() != 1 {
                return error(tr(Msg::UsageStart));
            }
            CommandOutput::StartUser
        }
        Command::Edit => {
            let target = quoted_arg(&parts[1..]);
            if target.trim().is_empty() {
                return error(tr(Msg::UsageEdit));
            }
            open_editor(vfs, target)
        }
        Command::Keys => match parts.get(1).map(|raw| raw.to_ascii_lowercase()) {
            None => {
                let mut msg = String::from(tr(Msg::KeysNowPrefix));
                msg.push_str(keymap::layout().label());
                CommandOutput::Single(msg, theme::teal())
            }
            Some(name) => {
                let layout = match name.as_str() {
                    "eng" | "en" | "english" => KeyboardLayout::En,
                    "uk" | "ua" | "ukrainian" => KeyboardLayout::Uk,
                    _ => return error(tr(Msg::BadKeys)),
                };
                keymap::set_layout(layout);
                let mut msg = String::from(tr(Msg::KeysNowPrefix));
                msg.push_str(layout.label());
                CommandOutput::Single(msg, theme::green())
            }
        },
        Command::Lang => match parts.get(1).copied() {
            Some("en") => {
                set_lang(Lang::En);
                single(tr(Msg::LangNow), theme::green())
            }
            Some("uk") => {
                set_lang(Lang::Uk);
                single(tr(Msg::LangNow), theme::green())
            }
            Some(_) => error(tr(Msg::BadLang)),
            None => single(tr(Msg::LangNow), theme::green()),
        },
        Command::Theme => match parts.get(1).copied() {
            None => CommandOutput::Single(
                format!(
                    "{}{}",
                    tr(Msg::ThemeNowPrefix),
                    theme::active_kind().name()
                ),
                theme::green(),
            ),
            Some(name) => match ThemeKind::parse(name) {
                Some(kind) => {
                    theme::set_kind(kind);
                    CommandOutput::Single(
                        format!("{}{}", tr(Msg::ThemeNowPrefix), kind.name()),
                        theme::green(),
                    )
                }
                None => error(tr(Msg::BadTheme)),
            },
        },
        Command::Drives => styled(sysinfo::drives(vfs)),
        Command::Drive => {
            if parts.len() < 2 || parts.len() > 3 {
                return error(tr(Msg::UsageDrive));
            }
            let Some(id) = parse_drive_id(parts[1]) else {
                return error(tr(Msg::BadDriveNumber));
            };
            let number = match parts.get(2) {
                Some(raw) => match raw.parse::<u32>() {
                    Ok(number) => Some(number),
                    Err(_) => return error(tr(Msg::BadPartitionNumber)),
                },
                None => None,
            };
            styled(sysinfo::drive(vfs, id, number))
        }
        Command::Info => {
            let mut title = String::from(tr(Msg::InfoTitlePrefix));
            title.push_str(buildinfo::VERSION);
            let mut build = String::from(tr(Msg::InfoBuildPrefix));
            build.push_str(buildinfo::STAMP);
            let mut heap = String::from(tr(Msg::InfoHeapPrefix));
            heap.push_str(&format!("{}", KERNEL_HEAP_SIZE / (1024 * 1024)));
            heap.push_str(tr(Msg::InfoHeapSuffix));
            let list = vec![
                (title, theme::green()),
                (build, theme::subtext()),
                (String::from(tr(Msg::InfoArch)), theme::subtext()),
                (String::from(tr(Msg::InfoStorage)), theme::subtext()),
                (heap, theme::subtext()),
                (String::from(tr(Msg::InfoInput)), theme::subtext()),
                (String::from(tr(Msg::InfoLicense)), theme::subtext()),
            ];
            CommandOutput::Multiple(list)
        }
        Command::About => {
            let mut list = vec![
                (String::from(tr(Msg::AboutTagline)), theme::green()),
                (String::from(tr(Msg::AboutCopyright)), theme::subtext()),
                (String::from(tr(Msg::AboutLicense)), theme::subtext()),
                (String::from(tr(Msg::AboutWarranty)), theme::subtext()),
                (String::from(tr(Msg::AboutLicenseFile)), theme::overlay()),
            ];
            let lang = current_lang();
            list.push((String::from(tr(Msg::AboutThanksHeader)), theme::teal()));
            for credit in mindos_common::credits::THANKS {
                let mut line = String::from("  ");
                line.push_str(credit.name(lang));
                line.push_str(" - ");
                line.push_str(credit.role(lang));
                list.push((line, theme::text()));
            }
            let mut source = String::from(tr(Msg::AboutSourcePrefix));
            source.push_str("https://github.com/AndriiDiakun/mind_os");
            list.push((source, theme::teal()));
            let mut build = String::from(tr(Msg::AboutBuildPrefix));
            build.push_str(buildinfo::STAMP);
            list.push((build, theme::subtext()));
            CommandOutput::Multiple(list)
        }
        Command::Cpu => {
            let (line, style) = sysinfo::cpu_line(cpu_info.brand_str());
            CommandOutput::Single(line, theme::style_color(style))
        }
        Command::Mem => {
            let (usable, total) = sysinfo::memory_bytes();
            styled(sysinfo::memory(usable, total))
        }
        Command::Ram => {
            let visible = match parts.get(1).copied() {
                None | Some("toggle") => console::toggle_ram_visible(),
                Some("on") => {
                    console::set_ram_visible(true);
                    true
                }
                Some("off") => {
                    console::set_ram_visible(false);
                    false
                }
                Some(_) => return error(tr(Msg::UsageRam)),
            };
            CommandOutput::Single(
                String::from(tr(if visible { Msg::RamOn } else { Msg::RamOff })),
                theme::green(),
            )
        }
        Command::Paging => {
            let snapshot = paging::snapshot();
            let mut list = vec![(String::from(tr(Msg::PagingTitle)), theme::mauve())];
            list.extend(
                paging_report::lines(&snapshot)
                    .into_iter()
                    .map(|line| (line, theme::subtext())),
            );
            CommandOutput::Multiple(list)
        }
        Command::Clear => CommandOutput::Clear,
        Command::Reboot => match parts.get(1).map(|raw| raw.to_ascii_lowercase()) {
            None => {
                reboot::request();
                single(tr(Msg::RebootMsg), theme::red())
            }
            Some(mode) if mode == "recovery" => {
                reboot::request_recovery();
                single(tr(Msg::RebootRecoveryMsg), theme::red())
            }
            Some(_) => error(tr(Msg::UsageReboot)),
        },
        Command::Shutdown => {
            if parts.len() > 1 {
                return error(tr(Msg::UsageShutdown));
            }
            reboot::request_shutdown();
            single(tr(Msg::ShutdownMsg), theme::red())
        }
        Command::Int3 => {
            unsafe {
                core::arch::asm!("int3", options(nomem, nostack, preserves_flags));
            }
            single(tr(Msg::Int3Ok), theme::green())
        }
        Command::Log => {
            let lines = bootlog::report();
            if lines.is_empty() {
                single(tr(Msg::LogEmpty), theme::overlay())
            } else {
                CommandOutput::StartLogPager { lines }
            }
        }
        Command::Bench => return bench(vfs, parts.get(1).copied()),
        Command::Gguf => return gguf_command(vfs, &parts, progress),
        Command::Usb => {
            if parts.get(1).copied() == Some("bench") {
                return bench(vfs, parts.get(2).copied());
            }
            CommandOutput::StartLogPager {
                lines: usb::diagnostics::report(vfs),
            }
        }
        Command::Savelog => match crate::kernel::diagnostics::save_log(vfs) {
            Ok(()) => single(tr(Msg::BootLogSaved), theme::green()),
            Err(_) => single(tr(Msg::BootLogFailed), theme::red()),
        },
        Command::Uptime => {
            serial::write_str(&format!(
                "TRACE uptime ticks={} rtc={}\n",
                timer::ticks(),
                cmos::seconds_of_day()
            ));
            let units = UptimeUnits {
                days: tr(Msg::UptimeDays),
                hours: tr(Msg::UptimeHours),
                minutes: tr(Msg::UptimeMinutes),
                seconds: tr(Msg::UptimeSeconds),
            };
            let mut buf = [0u8; 64];
            let mut msg = String::from(tr(Msg::UptimePrefix));
            msg.push_str(format_uptime_into(
                timer::uptime_ms() / 1000,
                &units,
                &mut buf,
            ));
            CommandOutput::Single(msg, theme::teal())
        }
        Command::Install => {
            let check = parts.get(2).copied() == Some("check");
            install::run(vfs, boot_info, parts.get(1).copied(), check)
        }
        Command::Uninstall => install::uninstall(vfs, boot_info, parts.get(1).copied()),
        Command::Ls => {
            let target = if parts.len() < 2 {
                None
            } else {
                Some(quoted_arg(&parts[1..]))
            };
            list_command(vfs, target.as_deref())
        }
        Command::Cd => {
            let target = if parts.len() < 2 {
                String::from("/")
            } else {
                quoted_arg(&parts[1..])
            };
            match vfs.change_dir(&target) {
                Ok(()) => CommandOutput::Single(
                    clamp_path(&vfs.current_path(), PATH_LIMIT),
                    theme::teal(),
                ),
                Err(err) => error(err_text(err)),
            }
        }
        Command::Pwd => {
            if vfs.drives().is_empty() {
                return error(tr(Msg::NoDrivesDetected));
            }
            let mut msg = String::from(tr(Msg::CurrentPathPrefix));
            msg.push_str(&clamp_path(&vfs.current_path(), PATH_LIMIT));
            CommandOutput::Single(msg, theme::teal())
        }
        Command::Cat => {
            if parts.len() < 2 {
                return error(tr(Msg::UsageCat));
            }
            cat_command(vfs, &quoted_arg(&parts[1..]))
        }
        Command::Write => write_command(vfs, text[parts[0].len()..].trim_start()),
        Command::Rm => {
            if parts.len() < 2 {
                return error(tr(Msg::UsageRm));
            }
            let target = quoted_arg(&parts[1..]);
            match vfs.delete_file(&target) {
                Ok(()) => {
                    let mut msg = String::from(tr(Msg::RmOkPrefix));
                    msg.push_str(&clamp_path(&target, PATH_LIMIT));
                    CommandOutput::Single(msg, theme::green())
                }
                Err(err) => error(err_text(err)),
            }
        }
        Command::Mkdir => {
            if parts.len() < 2 {
                return error(tr(Msg::UsageMkdir));
            }
            let target = quoted_arg(&parts[1..]);
            match vfs.create_dir(&target) {
                Ok(path) => {
                    let mut msg = String::from(tr(Msg::MkdirOkPrefix));
                    msg.push_str(&clamp_path(&path, PATH_LIMIT));
                    CommandOutput::Single(msg, theme::green())
                }
                Err(err) => error(err_text(err)),
            }
        }
        Command::Rmdir => {
            if parts.len() < 2 {
                return error(tr(Msg::UsageRmdir));
            }
            let target = quoted_arg(&parts[1..]);
            match vfs.delete_dir(&target) {
                Ok(()) => {
                    let mut msg = String::from(tr(Msg::RmdirOkPrefix));
                    msg.push_str(&clamp_path(&target, PATH_LIMIT));
                    CommandOutput::Single(msg, theme::green())
                }
                Err(err) => error(err_text(err)),
            }
        }
        Command::Echo => {
            CommandOutput::Single(String::from(text[parts[0].len()..].trim_start()), theme::text())
        }
        Command::Exit => error(tr(Msg::UnknownCommand)),
        Command::Run => error(tr(Msg::UnknownCommand)),
        Command::Copy => error(tr(Msg::UnknownCommand)),
        Command::Move => error(tr(Msg::UnknownCommand)),
        Command::Model => error(tr(Msg::UnknownCommand)),
        Command::Chat => error(tr(Msg::UnknownCommand)),
    }
}
