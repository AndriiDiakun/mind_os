#![no_main]
#![no_std]
#![feature(abi_x86_interrupt)]
#![feature(alloc_error_handler)]

extern crate alloc;

mod kernel;

use core::cell::UnsafeCell;
use kernel::utils::math::{format_u32, format_u32_padded};
use kernel::utils::sync::SpinMutex;
use uefi::cstr16;
use uefi::CStr16;
use uefi::data_types::Guid;
use uefi::prelude::*;
use uefi::proto::console::gop::{GraphicsOutput, PixelFormat};
use uefi::proto::device_path::{DevicePath, DevicePathNodeEnum, LoadedImageDevicePath};
use uefi::proto::loaded_image::LoadedImage;
use uefi::proto::media::file::{File, FileAttribute, FileMode, FileType};
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::table::boot::{AllocateType, MemoryType, SearchType};
use uefi::table::runtime::VariableVendor;

const ACPI_20_GUID: Guid = Guid::parse_or_panic("8868e871-e4f1-11d3-bc22-0080c73c8881");
const ACPI_10_GUID: Guid = Guid::parse_or_panic("eb9d2d31-2d88-11d3-9a16-0090273fc14d");
const LOG_PATH: &str = "MINDOS.LOG";
const IMAGE_PATH_LIMIT: usize = 256;

struct ImagePathSlot(UnsafeCell<[u8; IMAGE_PATH_LIMIT]>);

unsafe impl Sync for ImagePathSlot {}

static IMAGE_PATH: ImagePathSlot = ImagePathSlot(UnsafeCell::new([0u8; IMAGE_PATH_LIMIT]));

struct RawLog {
    buf: [u8; 4096],
    len: usize,
}

static RAW_LOG: SpinMutex<RawLog> = SpinMutex::new(RawLog {
    buf: [0; 4096],
    len: 0,
});

fn raw_log_add(text: &str) {
    if let Some(mut log) = RAW_LOG.try_lock() {
        let bytes = text.as_bytes();
        let free = log.buf.len() - log.len;
        let take = free.min(bytes.len());
        let start = log.len;
        let end = log.len + take;
        log.buf[start..end].copy_from_slice(&bytes[..take]);
        log.len = end;
    }
}

fn num(value: u32, buf: &mut [u8; 10]) -> &str {
    format_u32(value, buf)
}

fn hex_u64(value: u64, buf: &mut [u8; 18]) -> &str {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    buf[0] = b'0';
    buf[1] = b'x';
    let mut pos = 2;
    if value == 0 {
        buf[pos] = b'0';
        pos += 1;
    } else {
        let mut started = false;
        let mut shift = 60;
        loop {
            let digit = ((value >> shift) & 0xF) as usize;
            if digit != 0 || started {
                buf[pos] = DIGITS[digit];
                pos += 1;
                started = true;
            }
            if shift == 0 {
                break;
            }
            shift -= 4;
        }
    }
    core::str::from_utf8(&buf[..pos]).unwrap_or("")
}

fn log_session_time(st: &SystemTable<Boot>) {
    let Ok(time) = st.runtime_services().get_time() else {
        raw_log_add("SESSION: RTC unavailable\n");
        return;
    };
    let mut year_buf = [0u8; 10];
    let mut part_buf = [0u8; 10];
    raw_log_add("SESSION: ");
    raw_log_add(num(time.year() as u32, &mut year_buf));
    raw_log_add("-");
    raw_log_add(format_u32_padded(time.month() as u32, &mut part_buf));
    raw_log_add("-");
    raw_log_add(format_u32_padded(time.day() as u32, &mut part_buf));
    raw_log_add(" ");
    raw_log_add(format_u32_padded(time.hour() as u32, &mut part_buf));
    raw_log_add(":");
    raw_log_add(format_u32_padded(time.minute() as u32, &mut part_buf));
    raw_log_add(":");
    raw_log_add(format_u32_padded(time.second() as u32, &mut part_buf));
    raw_log_add(" (UEFI local)\n");
}

fn write_mindos_log(st: &SystemTable<Boot>, image_handle: Handle) {
    let boot_services = st.boot_services();

    let device = match sfs_handle(st, image_handle) {
        Some(handle) => handle,
        None => return,
    };

    let mut volume = match boot_services.open_protocol_exclusive::<SimpleFileSystem>(device) {
        Ok(volume) => volume,
        Err(_) => return,
    };

    let mut root = match volume.open_volume() {
        Ok(root) => root,
        Err(_) => return,
    };

    let log_path = cstr16!("MINDOS.LOG");

    let snapshot = RAW_LOG.lock();
    let data = &snapshot.buf[..snapshot.len];

    if let Ok(old_file) = root.open(log_path, FileMode::Read, FileAttribute::empty()) {
        if let Ok(FileType::Regular(mut old_regular)) = old_file.into_type() {
            let mut existing = [0u8; 4096];
            let existing_len = old_regular.read(&mut existing).unwrap_or(0);
            if existing_len == data.len() && existing[..existing_len] == *data {
                return;
            }
        }
    }

    let _ = root
        .open(log_path, FileMode::ReadWrite, FileAttribute::empty())
        .and_then(|old_file| old_file.delete());

    let file = match root.open(log_path, FileMode::CreateReadWrite, FileAttribute::empty()) {
        Ok(file) => file,
        Err(_) => return,
    };

    let mut regular = match file.into_type() {
        Ok(FileType::Regular(regular)) => regular,
        _ => return,
    };

    let _ = regular.set_position(0);
    let _ = regular.write(data);

    if let Ok(marker_file) = root
        .open(cstr16!("MINDOS.ID"), FileMode::ReadWrite, FileAttribute::empty())
    {
        let _ = marker_file.delete();
    }
    if let Ok(marker_file) = root.open(
        cstr16!("MINDOS.ID"),
        FileMode::CreateReadWrite,
        FileAttribute::empty(),
    ) {
        if let Ok(FileType::Regular(mut marker)) = marker_file.into_type() {
            let _ = marker.set_position(0);
            let _ = marker.write(crate::kernel::utils::buildinfo::STAMP.as_bytes());
        }
    }
}

enum PathVolume {
    Found(kernel::BootVolume),
    Unpartitioned,
    Invalid,
}

fn volume_from_path(path: &DevicePath) -> PathVolume {
    for node in path.node_iter() {
        let Ok(DevicePathNodeEnum::MediaHardDrive(drive)) = node.as_enum() else {
            continue;
        };
        let length = node.length() as usize;
        if length < 42 {
            raw_log_add("BOOT: boot volume: MediaHardDrive node too short\n");
            return PathVolume::Invalid;
        }
        let raw = unsafe { core::slice::from_raw_parts(node.as_ffi_ptr() as *const u8, length) };
        let mut signature = [0u8; 16];
        signature.copy_from_slice(&raw[24..40]);
        let signature_type = raw[41];
        let start = drive.partition_start();
        let sectors = drive.partition_size();
        if start > u32::MAX as u64 || sectors == 0 || sectors > u32::MAX as u64 {
            raw_log_add("BOOT: boot volume: invalid partition range in device path\n");
            return PathVolume::Invalid;
        }
        let is_gpt = match signature_type {
            1 => false,
            2 => true,
            0 => {
                signature = [0u8; 16];
                true
            }
            _ => {
                raw_log_add("BOOT: boot volume: unknown signature type in device path\n");
                return PathVolume::Invalid;
            }
        };
        let mut b1 = [0u8; 18];
        let mut b2 = [0u8; 18];
        let mut b3 = [0u8; 18];
        let mut b4 = [0u8; 18];
        raw_log_add("BOOT: boot volume: LBA ");
        raw_log_add(hex_u64(start, &mut b1));
        raw_log_add(", sectors ");
        raw_log_add(hex_u64(sectors, &mut b2));
        raw_log_add(", gpt ");
        raw_log_add(hex_u64(is_gpt as u64, &mut b3));
        raw_log_add(", signature ");
        raw_log_add(hex_u64(signature[0] as u64, &mut b4));
        raw_log_add("..");
        raw_log_add(hex_u64(signature[15] as u64, &mut b4));
        raw_log_add("\n");
        return PathVolume::Found(kernel::BootVolume {
            start_lba: start as u32,
            sectors: sectors as u32,
            signature,
            is_gpt,
        });
    }
    PathVolume::Unpartitioned
}

fn find_boot_volume(st: &SystemTable<Boot>, image_handle: Handle) -> Option<kernel::BootVolume> {
    let boot_services = st.boot_services();
    let mut unpartitioned = false;

    match boot_services.open_protocol_exclusive::<LoadedImageDevicePath>(image_handle) {
        Ok(path) => match volume_from_path(&path) {
            PathVolume::Found(volume) => return Some(volume),
            PathVolume::Unpartitioned => unpartitioned = true,
            PathVolume::Invalid => {}
        },
        Err(_) => raw_log_add("BOOT: boot volume: LoadedImageDevicePath not available\n"),
    }

    if let Ok(image) = boot_services.open_protocol_exclusive::<LoadedImage>(image_handle) {
        let device = image.device();
        if let Ok(path) = boot_services.open_protocol_exclusive::<DevicePath>(device) {
            raw_log_add("BOOT: boot volume: using device path from LoadedImage\n");
            match volume_from_path(&path) {
                PathVolume::Found(volume) => return Some(volume),
                PathVolume::Unpartitioned => unpartitioned = true,
                PathVolume::Invalid => {}
            }
        }
    }

    if let Some(handle) = sfs_handle(st, image_handle) {
        if let Ok(path) = boot_services.open_protocol_exclusive::<DevicePath>(handle) {
            raw_log_add("BOOT: boot volume: using device path from SimpleFileSystem\n");
            match volume_from_path(&path) {
                PathVolume::Found(volume) => return Some(volume),
                PathVolume::Unpartitioned => unpartitioned = true,
                PathVolume::Invalid => {}
            }
        }
    }

    if unpartitioned {
        raw_log_add("BOOT: boot volume: no MediaHardDrive node, assuming unpartitioned media\n");
        return Some(kernel::BootVolume {
            start_lba: 0,
            sectors: 0,
            signature: [0u8; 16],
            is_gpt: false,
        });
    }

    raw_log_add("BOOT: boot volume identity unavailable\n");
    None
}

fn sfs_handle(st: &SystemTable<Boot>, image_handle: Handle) -> Option<Handle> {
    let boot_services = st.boot_services();
    if let Ok(image) = boot_services.open_protocol_exclusive::<LoadedImage>(image_handle) {
        let device = image.device();
        if boot_services
            .open_protocol_exclusive::<SimpleFileSystem>(device)
            .is_ok()
        {
            return Some(device);
        }
    }
    boot_services
        .get_handle_for_protocol::<SimpleFileSystem>()
        .ok()
}

fn find_image_path(st: &SystemTable<Boot>, image_handle: Handle) -> Option<&'static str> {
    let path = st
        .boot_services()
        .open_protocol_exclusive::<LoadedImageDevicePath>(image_handle)
        .ok()?;
    let mut found = None;
    for node in path.node_iter() {
        let Ok(DevicePathNodeEnum::MediaFilePath(file)) = node.as_enum() else {
            continue;
        };
        let mut buffer = [0u8; IMAGE_PATH_LIMIT];
        let mut length = 0usize;
        let mut valid = true;
        for unit in file.path_name() {
            if unit == 0 {
                break;
            }
            let Some(ch) = char::from_u32(unit as u32) else {
                valid = false;
                break;
            };
            let mut encoded = [0u8; 4];
            let bytes = ch.encode_utf8(&mut encoded).as_bytes();
            if length + bytes.len() > buffer.len() {
                valid = false;
                break;
            }
            buffer[length..length + bytes.len()].copy_from_slice(bytes);
            length += bytes.len();
        }
        if valid && length > 0 {
            if let Ok(text) = core::str::from_utf8(&buffer[..length]) {
                found = Some(store_image_path(text));
            }
        }
    }
    found
}

fn store_image_path(text: &str) -> &'static str {
    let mut length = 0usize;
    for ch in text.chars() {
        let next = length + ch.len_utf8();
        if next > IMAGE_PATH_LIMIT {
            break;
        }
        length = next;
    }
    unsafe {
        let buffer = &mut *IMAGE_PATH.0.get();
        buffer[..length].copy_from_slice(&text.as_bytes()[..length]);
        core::str::from_utf8_unchecked(&buffer[..length])
    }
}

fn find_acpi_rsdp(st: &SystemTable<Boot>) -> (u64, &'static str) {
    let mut rsdp: u64 = 0;
    let mut version: &'static str = "none";
    for entry in st.config_table() {
        if entry.guid == ACPI_20_GUID {
            return (entry.address as u64, "ACPI 2.0");
        }
        if entry.guid == ACPI_10_GUID {
            rsdp = entry.address as u64;
            version = "ACPI 1.0";
        }
    }
    (rsdp, version)
}

fn read_bool_variable(st: &SystemTable<Boot>, name: &CStr16) -> Option<bool> {
    let mut buffer = [0u8; 8];
    let (value, _) = st
        .runtime_services()
        .get_variable(name, &VariableVendor::GLOBAL_VARIABLE, &mut buffer)
        .ok()?;
    value.first().map(|byte| *byte != 0)
}

fn read_secure_boot(st: &SystemTable<Boot>) -> Option<bool> {
    read_bool_variable(st, cstr16!("SecureBoot"))
}

fn take_recovery_request(st: &SystemTable<Boot>) -> bool {
    let name = cstr16!("MindOsRecovery");
    let requested = st
        .runtime_services()
        .get_variable(name, &VariableVendor::GLOBAL_VARIABLE, &mut [0u8; 8])
        .ok()
        .and_then(|(value, _)| value.first().map(|byte| *byte != 0))
        .unwrap_or(false);
    if requested {
        let _ = st
            .runtime_services()
            .delete_variable(name, &VariableVendor::GLOBAL_VARIABLE);
    }
    requested
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    kernel::panic_report(info)
}

#[alloc_error_handler]
fn alloc_error(layout: core::alloc::Layout) -> ! {
    kernel::memory::report_alloc_error(layout.size(), layout.align())
}

#[entry]
fn main(image_handle: Handle, st: SystemTable<Boot>) -> Status {
    raw_log_add("mind_os: UEFI stage start\n");
    log_session_time(&st);

    raw_log_add("GOP: ");
    let graphics_handle = match st
        .boot_services()
        .get_handle_for_protocol::<GraphicsOutput>()
    {
        Ok(handle) => {
            raw_log_add("found\n");
            handle
        }
        Err(err) => {
            raw_log_add("NOT FOUND (firmware may only provide UGA)\n");
            write_mindos_log(&st, image_handle);
            return err.status();
        }
    };

    if let Ok(handles) = st
        .boot_services()
        .locate_handle_buffer(SearchType::from_proto::<GraphicsOutput>())
    {
        raw_log_add("GOP: adapters with GOP: ");
        raw_log_add(num(handles.len() as u32, &mut [0u8; 10]));
        raw_log_add("\n");
        for (slot, handle) in handles.iter().enumerate() {
            match st
                .boot_services()
                .open_protocol_exclusive::<GraphicsOutput>(*handle)
            {
                Ok(mut gop) => {
                    let info = gop.current_mode_info();
                    let (w, h) = info.resolution();
                    let mut fb = gop.frame_buffer();
                    let fb_base = fb.as_mut_ptr() as u64;
                    raw_log_add("GOP: handle ");
                    raw_log_add(num(slot as u32, &mut [0u8; 10]));
                    raw_log_add(": ");
                    raw_log_add(num(w as u32, &mut [0u8; 10]));
                    raw_log_add("x");
                    raw_log_add(num(h as u32, &mut [0u8; 10]));
                    raw_log_add(", stride ");
                    raw_log_add(num(info.stride() as u32, &mut [0u8; 10]));
                    raw_log_add(", fb ");
                    let mut hex_buf = [0u8; 18];
                    raw_log_add(hex_u64(fb_base, &mut hex_buf));
                    raw_log_add("\n");
                }
                Err(_) => {
                    raw_log_add("GOP: handle ");
                    raw_log_add(num(slot as u32, &mut [0u8; 10]));
                    raw_log_add(": open failed\n");
                }
            }
        }
    }

    let mut graphics = match st
        .boot_services()
        .open_protocol_exclusive::<GraphicsOutput>(graphics_handle)
    {
        Ok(g) => g,
        Err(err) => {
            raw_log_add("GOP: open failed\n");
            write_mindos_log(&st, image_handle);
            return err.status();
        }
    };

    let mode_info = graphics.current_mode_info();
    let (width, height) = mode_info.resolution();
    let reported_stride = mode_info.stride();
    let pixel_format = match mode_info.pixel_format() {
        PixelFormat::Rgb => kernel::KernelPixelFormat::Rgb,
        PixelFormat::Bgr => kernel::KernelPixelFormat::Bgr,
        PixelFormat::Bitmask => match mode_info.pixel_bitmask() {
            Some(mask) => kernel::KernelPixelFormat::from_masks(mask.red, mask.green, mask.blue),
            None => kernel::KernelPixelFormat::Rgb,
        },
        PixelFormat::BltOnly => {
            raw_log_add("GOP: BltOnly mode, no linear framebuffer\n");
            write_mindos_log(&st, image_handle);
            return Status::UNSUPPORTED;
        }
    };
    if !pixel_format.is_supported() {
        raw_log_add("GOP: pixel bitmask not renderable, linear buffer unusable\n");
        write_mindos_log(&st, image_handle);
        return Status::UNSUPPORTED;
    }
    let stride = reported_stride.max(width);

    let mut fb = graphics.frame_buffer();
    let fb_base = fb.as_mut_ptr();
    let fb_size = fb.size();

    drop(graphics);

    let mut w_buf = [0u8; 10];
    let mut h_buf = [0u8; 10];
    let mut s_buf = [0u8; 10];
    let mut fb_buf = [0u8; 10];
    raw_log_add("GOP: mode ");
    raw_log_add(num(width as u32, &mut w_buf));
    raw_log_add("x");
    raw_log_add(num(height as u32, &mut h_buf));
    raw_log_add(", stride ");
    raw_log_add(num(stride as u32, &mut s_buf));
    if reported_stride < width {
        raw_log_add(" px (clamped to width)\n");
    } else {
        raw_log_add(" px\n");
    }
    raw_log_add("GOP: pixel format ");
    raw_log_add(pixel_format.label());
    raw_log_add(", framebuffer bytes ");
    raw_log_add(num(fb_size as u32, &mut fb_buf));
    raw_log_add("\n");

    let fb_config = kernel::FrameBufferConfig {
        base: fb_base,
        size: fb_size,
        width,
        height,
        stride,
        format: pixel_format,
    };

    kernel::interrupts::exceptions::set_framebuffer(fb_config);

    let (acpi_rsdp, acpi_version) = find_acpi_rsdp(&st);
    raw_log_add("ACPI: ");
    raw_log_add(acpi_version);
    if acpi_rsdp != 0 {
        raw_log_add(", RSDP found\n");
    } else {
        raw_log_add(", RSDP MISSING\n");
    }

    let frame_bytes = fb_config.frame_bytes();
    let page_count = (frame_bytes + 4095) / 4096;
    let backbuffer_ptr = match st.boot_services().allocate_pages(
        AllocateType::AnyPages,
        MemoryType::LOADER_DATA,
        page_count,
    ) {
        Ok(addr) => {
            raw_log_add("BACKBUFFER: allocated ");
            raw_log_add(num(page_count as u32, &mut fb_buf));
            raw_log_add(" page(s) for ");
            raw_log_add(num(frame_bytes as u32, &mut fb_buf));
            raw_log_add(" bytes at ");
            let mut hex_buf = [0u8; 18];
            raw_log_add(hex_u64(addr as u64, &mut hex_buf));
            raw_log_add("\n");
            Some(addr as *mut u8)
        }
        Err(_) => {
            raw_log_add("BACKBUFFER: allocation FAILED (single buffering)\n");
            None
        }
    };

    let secure_boot = read_secure_boot(&st);
    let setup_mode = read_bool_variable(&st, cstr16!("SetupMode"));
    let recovery = take_recovery_request(&st);
    raw_log_add("SECUREBOOT: ");
    raw_log_add(kernel::bool_state_label(secure_boot));
    raw_log_add("\nSETUP_MODE: ");
    raw_log_add(kernel::bool_state_label(setup_mode));
    raw_log_add("\nRECOVERY: ");
    raw_log_add(if recovery { "requested\n" } else { "off\n" });

    raw_log_add("UEFI: log flush then ExitBootServices\n");

    let boot_volume = find_boot_volume(&st, image_handle);
    let image_path =
        find_image_path(&st, image_handle).unwrap_or("\\EFI\\BOOT\\BOOTX64.EFI");
    match boot_volume {
        Some(volume) => {
            raw_log_add("BOOT: volume start ");
            raw_log_add(num(volume.start_lba, &mut [0u8; 10]));
            raw_log_add(", sectors ");
            raw_log_add(num(volume.sectors, &mut [0u8; 10]));
            raw_log_add(if volume.signature.iter().all(|byte| *byte == 0) {
                ", no signature\n"
            } else if volume.is_gpt {
                ", GPT\n"
            } else {
                ", MBR\n"
            });
        }
        None => raw_log_add("BOOT: boot volume identity unavailable\n"),
    }

    let (image_base, image_size) =
        match st.boot_services().open_protocol_exclusive::<LoadedImage>(image_handle) {
            Ok(image) => {
                let (base, size) = image.info();
                (base as u64, size)
            }
            Err(_) => (0, 0),
        };

    raw_log_add("IMAGE: base ");
    let mut image_base_buf = [0u8; 18];
    raw_log_add(hex_u64(image_base, &mut image_base_buf));
    raw_log_add(", size ");
    let mut image_size_buf = [0u8; 18];
    raw_log_add(hex_u64(image_size, &mut image_size_buf));
    raw_log_add("\n");

    raw_log_add("SFS: writing ");
    raw_log_add(LOG_PATH);
    raw_log_add("\n");
    write_mindos_log(&st, image_handle);

    let (runtime_st, memory_map) = st.exit_boot_services();
    x86_64::instructions::interrupts::disable();
    kernel::install::store_runtime(runtime_st);

    let mut total_memory_bytes = 0u64;
    let mut usable_memory_bytes = 0u64;
    let mut phys_top = 0u64;
    let mut memory_regions_count = 0usize;

    for desc in memory_map.entries() {
        let size = desc.page_count.saturating_mul(4096);
        total_memory_bytes += size;
        memory_regions_count += 1;
        phys_top = phys_top.max(desc.phys_start.saturating_add(size));
        if desc.ty == MemoryType::CONVENTIONAL {
            usable_memory_bytes += size;
        }
    }

    let boot_info = kernel::BootInfo {
        fb: fb_config,
        backbuffer: backbuffer_ptr,
        total_memory_bytes,
        usable_memory_bytes,
        phys_top,
        memory_regions_count,
        memory_map,
        acpi_rsdp,
        boot_volume,
        secure_boot,
        setup_mode,
        recovery,
        runtime: kernel::install::runtime(),
        image_path,
        image_base,
        image_size,
    };

    kernel::kernel_main(boot_info);
}
