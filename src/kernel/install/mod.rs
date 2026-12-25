mod boot_entry;
mod target;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use uefi::table::runtime::RuntimeServices;
use uefi::table::{Runtime, SystemTable};
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::{err_text, parse_drive_id, FatFs, FsError, PartitionKind, VfsManager};
use crate::kernel::terminal::commands::CommandOutput;
use crate::kernel::terminal::theme;
use crate::kernel::utils::i18n::{tr, Msg};
use crate::kernel::BootInfo;
use target::Candidate;

const FALLBACK_IMAGE: &str = "\\EFI\\BOOT\\BOOTX64.EFI";
const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;

struct RuntimeSlot(UnsafeCell<Option<SystemTable<Runtime>>>);

unsafe impl Sync for RuntimeSlot {}

static RUNTIME_SLOT: RuntimeSlot = RuntimeSlot(UnsafeCell::new(None));

pub fn store_runtime(table: SystemTable<Runtime>) {
    unsafe {
        *RUNTIME_SLOT.0.get() = Some(table);
    }
}

pub fn runtime() -> Option<&'static RuntimeServices> {
    unsafe {
        (*RUNTIME_SLOT.0.get())
            .as_ref()
            .map(|table| table.runtime_services())
    }
}

enum InstallError {
    Fs(FsError),
    NoBoot,
    ImageMissing,
    ImageTooLarge,
}

fn error(text: &'static str) -> CommandOutput {
    CommandOutput::Single(String::from(text), theme::red())
}

fn fail(err: InstallError) -> CommandOutput {
    match err {
        InstallError::Fs(err) => error(err_text(err)),
        InstallError::NoBoot | InstallError::ImageMissing => error(tr(Msg::InstallImageMissing)),
        InstallError::ImageTooLarge => error(tr(Msg::InstallImageTooLarge)),
    }
}

fn kind_label(kind: PartitionKind) -> &'static str {
    match kind {
        PartitionKind::Esp => tr(Msg::PartEsp),
        PartitionKind::BasicData => tr(Msg::PartBasic),
        PartitionKind::Recovery => tr(Msg::PartRecovery),
        PartitionKind::Msr => tr(Msg::PartMsr),
        PartitionKind::Fat | PartitionKind::Other => tr(Msg::PartOther),
    }
}

fn drive_letter(id: u8) -> char {
    (b'A' + id % 26) as char
}

fn target_line(candidate: &Candidate) -> String {
    let letter = drive_letter(candidate.drive_id);
    format!(
        "  [{}] {} @{}, {} MiB",
        letter,
        kind_label(candidate.partition.kind),
        candidate.partition.start_lba,
        candidate.partition.sectors / 2048
    )
}

fn whole_disk_hint(letters: &str) -> CommandOutput {
    CommandOutput::Multiple(vec![
        (
            format!("{} {}", tr(Msg::InstallWholeDisk), letters),
            theme::red(),
        ),
        (String::from(tr(Msg::InstallWholeDiskHint)), theme::overlay()),
    ])
}

fn whole_disk_letters(ids: &[u8]) -> String {
    ids.iter()
        .map(|id| drive_letter(*id).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn missing_target(vfs: &VfsManager, id: u8) -> CommandOutput {
    if target::whole_disk(vfs, id) {
        whole_disk_hint(&drive_letter(id).to_string())
    } else {
        error(tr(Msg::InstallNoPartition))
    }
}

fn list(vfs: &VfsManager) -> CommandOutput {
    let targets = target::candidates(vfs);
    let mut lines = vec![(String::from(tr(Msg::InstallTitle)), theme::mauve())];
    if targets.is_empty() {
        let whole = target::whole_disk_ids(vfs);
        if whole.is_empty() {
            lines.push((String::from(tr(Msg::InstallNoTargets)), theme::red()));
        } else {
            lines.push((
                format!("{} {}", tr(Msg::InstallWholeDisk), whole_disk_letters(&whole)),
                theme::red(),
            ));
            lines.push((String::from(tr(Msg::InstallWholeDiskHint)), theme::overlay()));
        }
    } else {
        for candidate in &targets {
            lines.push((target_line(candidate), theme::teal()));
        }
    }
    lines.push((String::from(tr(Msg::InstallUsage)), theme::overlay()));
    CommandOutput::Multiple(lines)
}

fn read_image(vfs: &VfsManager, boot_info: &BootInfo) -> Result<Vec<u8>, InstallError> {
    let id = vfs.boot_drive_id().ok_or(InstallError::NoBoot)?;
    let drives = vfs.drives();
    let drive = drives
        .iter()
        .find(|drive| drive.id() == id)
        .ok_or(InstallError::NoBoot)?
        .as_ref();
    let fs = match boot_info.boot_volume {
        Some(volume) if volume.start_lba > 0 => {
            FatFs::open_at(drive, volume.start_lba, volume.sectors).map_err(InstallError::Fs)?
        }
        _ => FatFs::open(drive).map_err(InstallError::Fs)?,
    };
    let path = boot_info.image_path.replace('/', "\\");
    let limit = MAX_IMAGE_BYTES as u64;
    let image = fs
        .read_file_path_limited(drive, &path, limit)
        .or_else(|_| fs.read_file_path_limited(drive, FALLBACK_IMAGE, limit))
        .map_err(|err| match err {
            FsError::BufferTooSmall => InstallError::ImageTooLarge,
            other => InstallError::Fs(other),
        })?;
    if image.is_empty() {
        return Err(InstallError::ImageMissing);
    }
    Ok(image)
}

fn dry_run(
    candidate: &Candidate,
    drive: &dyn crate::kernel::drivers::block::BlockDevice,
    fs: &FatFs,
    image: &[u8],
    boot_info: &BootInfo,
) -> CommandOutput {
    let mut lines = vec![
        (String::from(tr(Msg::InstallDryRunTitle)), theme::mauve()),
        (target_line(candidate), theme::teal()),
        (
            format!("  -> {}", boot_entry::ENTRY_PATH),
            theme::subtext(),
        ),
        (format!("  {} KiB", image.len() / 1024), theme::subtext()),
    ];
    match fs.free_bytes(drive) {
        Ok(free) if free < image.len() as u64 => {
            lines.push((String::from(tr(Msg::ErrNoSpace)), theme::red()));
        }
        Ok(free) => lines.push((
            format!("{}{} MiB", tr(Msg::InstallFreePrefix), free / (1024 * 1024)),
            theme::subtext(),
        )),
        Err(err) => lines.push((String::from(err_text(err)), theme::red())),
    }
    if boot_info.runtime.is_none() {
        lines.push((String::from(tr(Msg::InstallEntryFailed)), theme::red()));
    }
    if boot_info.secure_boot == Some(true) {
        lines.push((String::from(tr(Msg::InstallSecureBoot)), theme::red()));
    }
    CommandOutput::Multiple(lines)
}

fn install(
    candidate: &Candidate,
    drive: &dyn crate::kernel::drivers::block::BlockDevice,
    fs: &FatFs,
    image: &[u8],
    boot_info: &BootInfo,
) -> CommandOutput {
    if let Err(err) = fs.write_file_path(drive, boot_entry::ENTRY_PATH, image) {
        return error(err_text(err));
    }
    match fs.read_file_path_limited(drive, boot_entry::ENTRY_PATH, MAX_IMAGE_BYTES as u64) {
        Ok(copy) if copy == image => {}
        _ => return error(tr(Msg::InstallVerifyFailed)),
    }
    let mut lines = vec![
        (String::from(tr(Msg::InstallDone)), theme::green()),
        (target_line(candidate), theme::teal()),
    ];
    match boot_info
        .runtime
        .and_then(|runtime| boot_entry::write(runtime, &candidate.partition))
    {
        Some(index) => lines.push((format!("  Boot{:04X}", index), theme::subtext())),
        None => lines.push((String::from(tr(Msg::InstallEntryFailed)), theme::red())),
    }
    if boot_info.secure_boot == Some(true) {
        lines.push((String::from(tr(Msg::InstallSecureBoot)), theme::red()));
    }
    CommandOutput::Multiple(lines)
}

pub fn run(
    vfs: &VfsManager,
    boot_info: &BootInfo,
    arg: Option<&str>,
    check: bool,
) -> CommandOutput {
    let Some(raw) = arg else {
        return list(vfs);
    };
    let Some(id) = parse_drive_id(raw) else {
        return error(tr(Msg::BadDriveNumber));
    };
    let Some(candidate) = target::find(vfs, id) else {
        return missing_target(vfs, id);
    };
    let drives = vfs.drives();
    let Some(drive) = drives.get(candidate.drive_index) else {
        return error(tr(Msg::InstallNoPartition));
    };
    let drive = drive.as_ref();
    let fs = match FatFs::open_at(
        drive,
        candidate.partition.start_lba,
        candidate.partition.sectors,
    ) {
        Ok(fs) => fs,
        Err(err) => return error(err_text(err)),
    };
    let image = match read_image(vfs, boot_info) {
        Ok(image) => image,
        Err(err) => return fail(err),
    };
    if check {
        dry_run(&candidate, drive, &fs, &image, boot_info)
    } else {
        install(&candidate, drive, &fs, &image, boot_info)
    }
}

pub fn uninstall(
    vfs: &VfsManager,
    boot_info: &BootInfo,
    arg: Option<&str>,
) -> CommandOutput {
    let Some(raw) = arg else {
        return error(tr(Msg::InstallUsage));
    };
    let Some(id) = parse_drive_id(raw) else {
        return error(tr(Msg::BadDriveNumber));
    };
    let Some(candidate) = target::find(vfs, id) else {
        return missing_target(vfs, id);
    };
    let drives = vfs.drives();
    let Some(drive) = drives.get(candidate.drive_index) else {
        return error(tr(Msg::InstallNoPartition));
    };
    let drive = drive.as_ref();
    let fs = match FatFs::open_at(
        drive,
        candidate.partition.start_lba,
        candidate.partition.sectors,
    ) {
        Ok(fs) => fs,
        Err(err) => return error(err_text(err)),
    };
    let file_removed = match fs.delete_file_path(drive, boot_entry::ENTRY_PATH) {
        Ok(()) => true,
        Err(FsError::NotFound) | Err(FsError::DirNotFound) => false,
        Err(err) => return error(err_text(err)),
    };
    let entries_removed = match boot_info.runtime {
        Some(runtime) => boot_entry::remove(runtime, &candidate.partition),
        None => 0,
    };
    if !file_removed && entries_removed == 0 {
        if boot_info.runtime.is_none() {
            return error(tr(Msg::UninstallEntryLeft));
        }
        return error(tr(Msg::UninstallNotFound));
    }
    let mut lines = vec![
        (String::from(tr(Msg::UninstallDone)), theme::green()),
        (target_line(&candidate), theme::teal()),
    ];
    if entries_removed > 0 {
        lines.push((format!("  Boot#### x{}", entries_removed), theme::subtext()));
    }
    if boot_info.runtime.is_none() {
        lines.push((String::from(tr(Msg::UninstallEntryLeft)), theme::red()));
    }
    CommandOutput::Multiple(lines)
}
