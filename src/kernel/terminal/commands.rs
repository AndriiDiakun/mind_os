use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use embedded_graphics::pixelcolor::Rgb888;
use crate::kernel::drivers::block::SECTOR_SIZE;
use crate::kernel::drivers::cpu::CpuInfo;
use crate::kernel::drivers::keymap::{self, KeyboardLayout};
use crate::kernel::drivers::usb;
use crate::kernel::fs::entry::FsEntry;
use crate::kernel::fs::volume::FileReader;
use crate::kernel::fs::{err_text, parse_drive_id, partition, FsError, VfsManager};
use crate::kernel::install;
use crate::kernel::memory::{class_bytes, heap_stats, KERNEL_HEAP_SIZE, HEAP_CLASSES};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::buildinfo;
use crate::kernel::utils::cmos;
use crate::kernel::utils::i18n::{plural, set_lang, tr, Lang, Msg};
use crate::kernel::utils::math::{format_size, format_u32};
use crate::kernel::utils::reboot;
use crate::kernel::utils::serial;
use crate::kernel::utils::timer;
use crate::kernel::BootInfo;
use super::{storage_view, theme};
use super::editor::EDITOR_MAX_BYTES;

pub enum CommandOutput {
    Single(String, Rgb888),
    Multiple(Vec<(String, Rgb888)>),
    DirListing { title: String, entries: Vec<FsEntry> },
    Clear,
    StartPager { reader: Box<dyn FileReader> },
    StartLogPager { lines: Vec<String> },
    StartEditor { path: String, content: Vec<u8> },
}

fn single(text: &'static str, color: Rgb888) -> CommandOutput {
    CommandOutput::Single(String::from(text), color)
}

fn error(text: &'static str) -> CommandOutput {
    CommandOutput::Single(String::from(text), theme::RED)
}

fn drive_error(vfs: &VfsManager, id: u8, number: Option<u32>, err: FsError) -> CommandOutput {
    let message = match err {
        FsError::Encrypted => tr(Msg::ErrEncrypted),
        FsError::PartitionNotFound => tr(Msg::PartitionNotFound),
        FsError::UnsupportedFs if number.is_some() => tr(Msg::UnreadablePartition),
        FsError::UnsupportedFs => tr(Msg::NoDataPartition),
        _ => return error(err_text(err)),
    };
    let Some(drive) = vfs.drives().iter().find(|drive| drive.id() == id) else {
        return error(err_text(err));
    };
    let parts = partition::scan_partitions(drive.as_ref());
    let mut list = Vec::new();
    let mut header = String::from(message);
    if err == FsError::PartitionNotFound {
        header.push((b'A' + (id % 26)) as char);
    }
    list.push((header, theme::RED));
    if parts.is_empty() {
        list.push(storage_view::no_table_line());
        return CommandOutput::Multiple(list);
    }
    list.extend(storage_view::partition_lines(drive.as_ref(), &parts, None));
    if number.is_none() {
        let mut hint = String::from(tr(Msg::ChoosePartitionHint));
        hint.push((b'A' + (id % 26)) as char);
        hint.push_str(" <");
        hint.push_str(tr(Msg::PartitionNumber));
        hint.push('>');
        list.push((hint, theme::TEAL));
    }
    CommandOutput::Multiple(list)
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
    CommandOutput::Single(text, theme::GREEN)
}

fn quoted_arg(args: &[&str]) -> String {
    let joined = args.join(" ");
    let trimmed = joined.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        return String::from(&trimmed[1..trimmed.len() - 1]);
    }
    String::from(trimmed)
}

fn split_write_args(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim_start();
    let (name_part, text_part) = if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        (String::from(&after_quote[..end]), String::from(after_quote[end + 1..].trim()))
    } else {
        let split = rest.find(char::is_whitespace)?;
        (String::from(&rest[..split]), String::from(rest[split..].trim()))
    };
    let text = text_part
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(&text_part);
    Some((name_part, String::from(text)))
}

fn read_editor_content(vfs: &mut VfsManager, path: &str) -> Result<Vec<u8>, CommandOutput> {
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

fn open_editor(vfs: &mut VfsManager, path: String) -> CommandOutput {
    match read_editor_content(vfs, &path) {
        Ok(content) => CommandOutput::StartEditor { path, content },
        Err(output) => output,
    }
}

const PATH_LIMIT: usize = 48;
const LS_GAP: usize = 2;
const BENCH_MIB_DEFAULT: u32 = 4;
const BENCH_MIB_MAX: u32 = 256;
const BENCH_CHUNK: u32 = 256;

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

fn format_uptime(total_secs: u64) -> String {
    let days = total_secs / 86400;
    let hours = (total_secs % 86400) / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;
    let mut buf = [0u8; 10];
    let mut out = String::new();
    if days > 0 {
        out.push_str(format_u32(days as u32, &mut buf));
        out.push_str(tr(Msg::UptimeDays));
    }
    if days > 0 || hours > 0 {
        out.push_str(format_u32(hours as u32, &mut buf));
        out.push_str(tr(Msg::UptimeHours));
    }
    if days > 0 || hours > 0 || minutes > 0 {
        out.push_str(format_u32(minutes as u32, &mut buf));
        out.push_str(tr(Msg::UptimeMinutes));
    }
    out.push_str(format_u32(seconds as u32, &mut buf));
    out.push_str(tr(Msg::UptimeSeconds));
    out
}

pub fn execute_command(
    input: &str,
    cpu_info: &CpuInfo,
    boot_info: &BootInfo,
    vfs: &mut VfsManager,
) -> CommandOutput {
    let text = input.trim();
    if text.is_empty() {
        return CommandOutput::Multiple(Vec::new());
    }

    let parts: Vec<&str> = text.split_whitespace().collect();
    let cmd = parts[0];

    if cmd == "help" {
        const COMMANDS: [(&str, Msg); 27] = [
            ("drives", Msg::HelpDrives),
            ("drive <C|0>", Msg::HelpDrive),
            ("install <drive>", Msg::HelpInstall),
            ("uninstall <drive>", Msg::HelpUninstall),
            ("ls / dir", Msg::HelpLs),
            ("cd <path>", Msg::HelpCd),
            ("mkdir <path>", Msg::HelpMkdir),
            ("pwd", Msg::HelpPwd),
            ("cat / read <file>", Msg::HelpCat),
            ("lang <en|uk>", Msg::HelpLang),
            ("keys <eng|uk>", Msg::HelpKeys),
            ("mem", Msg::HelpMem),
            ("cpu", Msg::HelpCpu),
            ("info", Msg::HelpInfo),
            ("about", Msg::HelpAbout),
            ("clear", Msg::HelpClear),
            ("echo <msg>", Msg::HelpEcho),
            ("reboot", Msg::HelpReboot),
            ("int3", Msg::HelpInt3),
            ("uptime", Msg::HelpUptime),
            ("write <file> [text]", Msg::HelpWrite),
            ("edit <file>", Msg::HelpEdit),
            ("rm <file>", Msg::HelpRm),
            ("log", Msg::HelpLog),
            ("bench [MiB]", Msg::HelpBench),
            ("usb", Msg::HelpUsb),
            ("savelog", Msg::HelpSavelog),
        ];
        let width = COMMANDS
            .iter()
            .map(|(name, _)| name.chars().count())
            .max()
            .unwrap_or(0);
        let mut list = vec![(String::from(tr(Msg::HelpTitle)), theme::MAUVE)];
        for (name, msg) in COMMANDS {
            let mut line = String::from("  ");
            line.push_str(name);
            for _ in name.chars().count()..width + LS_GAP {
                line.push(' ');
            }
            line.push_str("- ");
            line.push_str(tr(msg));
            list.push((line, theme::SUBTEXT));
        }
        CommandOutput::Multiple(list)
    } else if cmd == "write" {
        let rest = text[5..].trim_start();
        if rest.is_empty() {
            return error(tr(Msg::UsageWrite));
        }
        let (target, body) = match split_write_args(rest) {
            Some((target, body)) => (target, body),
            None => (quoted_arg(&parts[1..]), String::new()),
        };
        if body.is_empty() {
            return open_editor(vfs, target);
        }
        let mut data = String::from(body);
        data.push('\n');
        match vfs.write_file(&target, data.as_bytes()) {
            Ok(()) => {
                let mut msg = String::from(tr(Msg::WriteOkPrefix));
                msg.push_str(&target);
                CommandOutput::Single(msg, theme::GREEN)
            }
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "edit" {
        let target = quoted_arg(&parts[1..]);
        if target.trim().is_empty() {
            return error(tr(Msg::UsageEdit));
        }
        open_editor(vfs, target)
    } else if cmd == "rm" || cmd == "del" {
        let target = quoted_arg(&parts[1..]);
        if target.trim().is_empty() {
            return error(tr(Msg::UsageRm));
        }
        match vfs.delete_file(&target) {
            Ok(()) => {
                let mut msg = String::from(tr(Msg::RmOkPrefix));
                msg.push_str(&target);
                CommandOutput::Single(msg, theme::GREEN)
            }
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "keys" {
        match parts.get(1).map(|raw| raw.to_ascii_lowercase()) {
            None => {
                let mut msg = String::from(tr(Msg::KeysNowPrefix));
                msg.push_str(keymap::layout().label());
                CommandOutput::Single(msg, theme::TEAL)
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
                CommandOutput::Single(msg, theme::GREEN)
            }
        }
    } else if cmd == "lang" {
        match parts.get(1).copied() {
            Some("en") => {
                set_lang(Lang::En);
                single(tr(Msg::LangNow), theme::GREEN)
            }
            Some("uk") => {
                set_lang(Lang::Uk);
                single(tr(Msg::LangNow), theme::GREEN)
            }
            Some(_) => error(tr(Msg::BadLang)),
            None => single(tr(Msg::LangNow), theme::GREEN),
        }
    } else if cmd == "drives" || cmd == "disks" {
        let online: Vec<_> = vfs
            .drives()
            .iter()
            .filter(|drive| drive.is_online())
            .collect();
        if online.is_empty() {
            return single(tr(Msg::NoDrivesDetected), theme::RED);
        }

        let mut list = Vec::new();
        list.push((String::from(tr(Msg::StorageTitle)), theme::MAUVE));
        let cur_id = vfs.current_drive().map(|drive| drive.id());

        for drive in online {
            list.push(storage_view::drive_line(
                drive.id(),
                drive.model(),
                drive.size_mb(),
                cur_id == Some(drive.id()),
            ));
            let parts = partition::scan_partitions(drive.as_ref());
            if parts.is_empty() {
                list.push(storage_view::no_table_line());
                continue;
            }
            let mounted = vfs.mounted_partition(drive.id()).map(|part| part.number);
            list.extend(storage_view::partition_lines(drive.as_ref(), &parts, mounted));
        }
        CommandOutput::Multiple(list)
    } else if cmd == "drive" || cmd == "disk" {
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
        let switched = match number {
            Some(number) => vfs.mount_partition(id, number),
            None => vfs.switch_drive(id),
        };
        match switched {
            Ok(()) => {
                let mut msg = String::from(tr(Msg::SwitchedPrefix));
                msg.push((b'A' + (id % 26)) as char);
                if let Some(part) = vfs.current_partition() {
                    msg.push_str(tr(Msg::PartitionWord));
                    let mut num_buf = [0u8; 10];
                    msg.push_str(format_u32(part.number, &mut num_buf));
                    msg.push_str(" (");
                    msg.push_str(storage_view::fs_label(part.fs));
                    msg.push_str(", ");
                    msg.push_str(&format_size(part.size_mb() as u64 * 1024 * 1024));
                    msg.push(')');
                }
                msg.push('.');
                CommandOutput::Single(msg, theme::GREEN)
            }
            Err(err) => drive_error(vfs, id, number, err),
        }
    } else if cmd == "pwd" {
        if vfs.drives().is_empty() {
            return single(tr(Msg::NoDrivesDetected), theme::RED);
        }
        let mut msg = String::from(tr(Msg::CurrentPathPrefix));
        msg.push_str(&clamp_path(&vfs.current_path(), PATH_LIMIT));
        CommandOutput::Single(msg, theme::TEAL)
    } else if cmd == "ls" || cmd == "dir" {
        let listing = if parts.len() < 2 {
            vfs.list_dir().map(|entries| (vfs.current_path(), entries))
        } else {
            vfs.list_dir_at(&quoted_arg(&parts[1..]))
        };
        match listing {
            Ok((path, entries)) => {
                let mut title = String::from(tr(Msg::DirTitlePrefix));
                title.push_str(&clamp_path(&path, PATH_LIMIT));
                CommandOutput::DirListing { title, entries }
            }
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "cd" {
        if parts.len() < 2 {
            let _ = vfs.change_dir("/");
            return CommandOutput::Single(vfs.current_path(), theme::TEAL);
        }
        let target = quoted_arg(&parts[1..]);
        match vfs.change_dir(&target) {
            Ok(_) => CommandOutput::Single(clamp_path(&vfs.current_path(), PATH_LIMIT), theme::TEAL),
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "mkdir" || cmd == "md" {
        if parts.len() < 2 {
            return error(tr(Msg::UsageMkdir));
        }
        let target = quoted_arg(&parts[1..]);
        match vfs.create_dir(&target) {
            Ok(path) => {
                let mut msg = String::from(tr(Msg::MkdirOkPrefix));
                msg.push_str(&clamp_path(&path, PATH_LIMIT));
                CommandOutput::Single(msg, theme::GREEN)
            }
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "cat" || cmd == "read" {
        if parts.len() < 2 {
            return error(tr(Msg::UsageCat));
        }
        let target = quoted_arg(&parts[1..]);
        match vfs.open_file(&target) {
            Ok(reader) => CommandOutput::StartPager { reader },
            Err(err) => error(err_text(err)),
        }
    } else if cmd == "info" {
        let mut title = String::from(tr(Msg::InfoTitlePrefix));
        title.push_str(buildinfo::VERSION);
        let mut build = String::from(tr(Msg::InfoBuildPrefix));
        build.push_str(buildinfo::STAMP);
        let mut heap = String::from(tr(Msg::InfoHeapPrefix));
        heap.push_str(&format!("{}", KERNEL_HEAP_SIZE / (1024 * 1024)));
        heap.push_str(tr(Msg::InfoHeapSuffix));
        let list = vec![
            (title, theme::GREEN),
            (build, theme::SUBTEXT),
            (String::from(tr(Msg::InfoArch)), theme::SUBTEXT),
            (String::from(tr(Msg::InfoStorage)), theme::SUBTEXT),
            (heap, theme::SUBTEXT),
            (String::from(tr(Msg::InfoInput)), theme::SUBTEXT),
            (String::from(tr(Msg::InfoLicense)), theme::SUBTEXT),
        ];
        CommandOutput::Multiple(list)
    } else if cmd == "about" {
        let mut list = vec![
            (String::from(tr(Msg::AboutTagline)), theme::GREEN),
            (String::from(tr(Msg::AboutCopyright)), theme::SUBTEXT),
            (String::from(tr(Msg::AboutLicense)), theme::SUBTEXT),
            (String::from(tr(Msg::AboutWarranty)), theme::SUBTEXT),
            (String::from(tr(Msg::AboutLicenseFile)), theme::OVERLAY),
        ];
        let mut source = String::from(tr(Msg::AboutSourcePrefix));
        source.push_str("https://github.com/AndriiDiakun/mind_os");
        list.push((source, theme::TEAL));
        let mut build = String::from(tr(Msg::AboutBuildPrefix));
        build.push_str(buildinfo::STAMP);
        list.push((build, theme::SUBTEXT));
        CommandOutput::Multiple(list)
    } else if cmd == "cpu" {
        let mut msg = String::from(tr(Msg::CpuPrefix));
        msg.push_str(cpu_info.brand_str());
        CommandOutput::Single(msg, theme::GREEN)
    } else if cmd == "mem" {
        let usable_mb = (boot_info.usable_memory_bytes / (1024 * 1024)) as u32;
        let total_mb = (boot_info.total_memory_bytes / (1024 * 1024)) as u32;
        let snapshot = heap_stats();

        let mut u_buf = [0u8; 10];
        let mut t_buf = [0u8; 10];
        let mut ha_buf = [0u8; 10];
        let mut ht_buf = [0u8; 10];
        let mut wf_buf = [0u8; 10];
        let mut wn_buf = [0u8; 10];

        let mut phys_str = String::from(tr(Msg::MemPhysicalPrefix));
        phys_str.push_str(format_u32(usable_mb, &mut u_buf));
        phys_str.push_str(tr(Msg::MemFreeOf));
        phys_str.push_str(format_u32(total_mb, &mut t_buf));
        phys_str.push_str(tr(Msg::MemTotalSuffix));
        let mut heap_str = String::from(tr(Msg::MemKernelPrefix));
        heap_str.push_str(format_u32((snapshot.live_bytes / 1024) as u32, &mut ha_buf));
        heap_str.push_str(tr(Msg::MemInUseOf));
        heap_str.push_str(format_u32((snapshot.total_bytes / 1024) as u32, &mut ht_buf));
        heap_str.push_str(tr(Msg::MemKernelTotalSuffix));
        let mut walk_str = String::from(tr(Msg::MemHeapWalkPrefix));
        walk_str.push_str(format_u32((snapshot.walk_free / 1024) as u32, &mut wf_buf));
        walk_str.push_str(tr(Msg::MemFreeSuffix));
        walk_str.push_str(format_u32(snapshot.walk_nodes as u32, &mut wn_buf));
        walk_str.push_str(plural(
            snapshot.walk_nodes as u32,
            Msg::MemNodeOne,
            Msg::MemNodeFew,
            Msg::MemNodeMany,
        ));
        if !snapshot.walk_ok {
            walk_str.push_str(tr(Msg::MemCycle));
        }
        if snapshot.corrupt {
            walk_str.push_str(tr(Msg::MemCorrupt));
        }

        let mut list = vec![
            (phys_str, theme::GREEN),
            (heap_str, theme::TEAL),
            (walk_str, theme::SUBTEXT),
        ];
        let mut cb_buf = [0u8; 10];
        let mut ck_buf = [0u8; 10];
        for index in 0..HEAP_CLASSES {
            let blocks = snapshot.live_blocks[index];
            if blocks == 0 {
                continue;
            }
            let mut line = String::from(tr(Msg::MemUpToPrefix));
            line.push_str(format_u32(class_bytes(index) as u32, &mut cb_buf));
            line.push_str(tr(Msg::MemBytesSuffix));
            line.push_str(format_u32(blocks, &mut ck_buf));
            line.push_str(plural(blocks, Msg::MemBlockOne, Msg::MemBlockFew, Msg::MemBlockMany));
            line.push_str(format_u32((snapshot.live_class_bytes[index] / 1024) as u32, &mut cb_buf));
            line.push_str(tr(Msg::MemKiBSuffix));
            list.push((line, theme::OVERLAY));
        }

        CommandOutput::Multiple(list)
    } else if cmd == "clear" {
        CommandOutput::Clear
    } else if text.starts_with("echo ") {
        CommandOutput::Single(String::from(&text[5..]), theme::TEXT)
    } else if cmd == "reboot" {
        reboot::request();
        single(tr(Msg::RebootMsg), theme::RED)
    } else if cmd == "int3" {
        unsafe {
            core::arch::asm!("int3", options(nomem, nostack, preserves_flags));
        }
        single(tr(Msg::Int3Ok), theme::GREEN)
    } else if cmd == "log" {
        let lines = bootlog::report();
        if lines.is_empty() {
            single(tr(Msg::LogEmpty), theme::OVERLAY)
        } else {
            CommandOutput::StartLogPager { lines }
        }
    } else if cmd == "bench" {
        return bench(vfs, parts.get(1).copied());
    } else if cmd == "usb" {
        if parts.get(1).copied() == Some("bench") {
            return bench(vfs, parts.get(2).copied());
        }
        CommandOutput::StartLogPager {
            lines: usb::diagnostics::report(vfs),
        }
    } else if cmd == "savelog" {
        match vfs.write_boot_log(&bootlog::snapshot()) {
            Ok(()) => single(tr(Msg::BootLogSaved), theme::GREEN),
            Err(_) => single(tr(Msg::BootLogFailed), theme::RED),
        }
    } else if cmd == "uptime" {
        serial::write_str(&format!(
            "TRACE uptime ticks={} rtc={}\n",
            timer::ticks(),
            cmos::seconds_of_day()
        ));
        let mut msg = String::from(tr(Msg::UptimePrefix));
        msg.push_str(&format_uptime(timer::uptime_ms() / 1000));
        CommandOutput::Single(msg, theme::TEAL)
    } else if cmd == "install" {
        let check = parts.get(2).copied() == Some("check");
        install::run(vfs, boot_info, parts.get(1).copied(), check)
    } else if cmd == "uninstall" {
        install::uninstall(vfs, boot_info, parts.get(1).copied())
    } else {
        error(tr(Msg::UnknownCommand))
    }
}
