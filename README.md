<h1 align="center">Mind OS</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue.svg" alt="License: GPL v3"></a>
  <img src="https://img.shields.io/badge/platform-x86__64%20UEFI-lightgrey" alt="Platform: x86_64 UEFI">
  <img src="https://img.shields.io/badge/language-Rust-orange" alt="Language: Rust">
  <img src="https://img.shields.io/badge/no__std-yes-green" alt="no_std">
</p>

**An experimental 64-bit operating system written from scratch in Rust — own UEFI bootloader, own `no_std` kernel, FAT16/32 and exFAT with write support, read-only NTFS, ATA/AHCI/NVMe drivers, own USB stack (UHCI / OHCI / EHCI / xHCI), HID over I2C touchpads and a text shell.**

One file on a FAT32 stick — and a computer with no installed operating system boots into Mind OS: from that point the system works directly with the CPU, memory, storage and USB devices, with no Windows, Linux or any other OS underneath.

**Status:** stage 1 — a bare-metal x86_64 kernel with a shell.

**Runs on:** any 64-bit x86 PC or Intel Mac with UEFI — one stick, no installer and no disk, ~10 MiB of RAM for the kernel and framebuffer.

> Українською: [README.uk.md](README.uk.md)

---

![Mind OS boot screen in QEMU: the "Mind OS" wordmark under a glowing progress ring, a rounded progress bar and a four-stage checklist with checkmarks](docs/screenshots/boot-qemu.png)

*QEMU/OVMF, 1280×800 — the real boot screen, not a mockup.*

<p align="center">
  <img src="docs/screenshots/bare-metal-three-machines.jpg" width="100%" alt="Three real machines running Mind OS: a Core i5-11400 desktop, a MacBook Pro Late 2011 and an ASUS laptop at the boot screen">
</p>

*The same build on three real machines: a Core i5-11400 desktop, a MacBook Pro Late 2011 on a Core i7-2760QM and an ASUS laptop at the boot screen. No QEMU here. [2 minutes of video →](https://youtu.be/48rKAM8663I)*

## What you can do with it today

Mind OS is not a full OS yet, but it is already useful for:

- **Inventory a machine with no OS.** Boot the stick and the dashboard shows the CPU model and
  thread count, RAM, firmware, build hash, every detected drive with its model and size, USB
  controllers and devices, and the last boot events. `usb` adds ports, pipes and storage state;
  `mem` shows physical RAM and the kernel heap; `cpu` shows the CPU brand.

- **Check used hardware before you buy it.** Boot it and see whether the CPU and RAM are detected,
  whether the disks are found and readable, whether the USB ports, keyboard and trackpad respond.
  `drives` lists model and capacity, `bench` measures the real read speed of the current drive.
- **Diagnose a PC that no longer boots.** The OS runs from the stick, keeps a journal and writes
  `MINDOS.LOG` / `BOOT.LOG` back to it; `log`, `savelog` and the fault screen (register dump)
  turn "it just hangs" into something you can attach to a bug report.
- **Read and edit text files on FAT and exFAT disks.** `ls`, `cd`, `pwd`, `cat`/`read` (with a pager for
  large files), the built-in editor, `write`, `rm` and `mkdir` work on internal ATA/AHCI/NVMe disks and
  USB sticks alike.
  Paths can be nested (`cd docs/notes`, `ls D:\backup`, `mkdir a/b/c`); long names and Cyrillic
  names work; MBR and GPT are recognised. NTFS volumes are readable, not writable. `ls` always
  shows folders first, then files, each group in alphabetical order, laid out in up to three
  columns with a neat separator; long names wrap, and a long listing is paged (any key for the
  next page, `q` to quit) so the top never scrolls away. `drives` numbers every
  partition and `drive B 4` mounts the one you mean; BitLocker volumes are detected and reported
  as locked, never skipped silently.
- **Leave a note without touching the installed system.** Write a file to the stick, or to a FAT
  or exFAT partition you explicitly choose — handy on a machine whose own OS will not start.
- **Measure a drive instead of trusting the label.** `bench 64` reads 64 MiB from the current
  drive and prints MiB/s — useful for a used SSD, a suspicious USB stick or a "fast" SD card.
- **Learn or teach what an OS actually is.** The whole system is one UEFI file about a megabyte
  and a readable Rust codebase: boot, interrupts, memory, FAT, AHCI/NVMe, USB, a text UI. It also
  runs in QEMU.
- **Help our project improve.** Every boot on a new machine and every log attached to an issue
  helps make Mind OS better for you and future users.

<p align="center">
  <img src="docs/screenshots/home-qemu.png" width="100%" alt="Boot dashboard: CPU, RAM, firmware, build, drives, USB state and recent events">
</p>

<p align="center">
  <img src="docs/screenshots/terminal-qemu.png" width="49%" alt="Terminal with the help command list">
  <img src="docs/screenshots/fs-qemu.png" width="49%" alt="Directory listing on a FAT32 disk with long and Cyrillic file names">
</p>

Top: the dashboard that greets you after boot — live CPU, RAM, firmware, build hash, mounted
drives, USB state and recent events, all read at runtime. Bottom left: `help` — the full command
set. Bottom right: `ls` on a FAT32 disk with long and Cyrillic file names. Every frame is a real
capture from QEMU/OVMF, not a rendered mockup; `python -m scripts.ui_probe` reproduces these runs
and writes fresh frames to `target/ui_probe/`.

## What it needs

Mind OS needs only one thing: a **64-bit x86 machine with UEFI**.

| Component | Requirement |
|---|---|
| **CPU** | any x86_64 processor — Intel or AMD, one core is enough |
| **Firmware** | UEFI with GOP (a linear framebuffer); CSM/Legacy off, Secure Boot off |
| **RAM** | ~10 MiB at 1280×800: a 4 MiB kernel heap plus a screen-sized back buffer. If the back buffer cannot be allocated, the system falls back to single buffering. The firmware needs its own memory — on the QEMU bench, 128 MB total leaves 70 MB usable. |
| **Disk** | no installation needed. The OS is one `BOOTX64.EFI` about a megabyte on a FAT32 stick (or an internal FAT32 ESP); internal ATA/AHCI/NVMe disks and USB drives are optional. |
| **Display** | any GOP mode; 1280×800 is the reference, 1024×768 or larger is comfortable |
| **Input** | PS/2 or USB keyboard; mouse/trackpad optional — every command works from the keyboard |

Nothing extra is needed before the first boot: no partition table, no bootloader chain, no drivers
to load. The firmware passes the machine's characteristics to the Mind OS kernel. Installation to
an internal disk is optional and runs from the stick. The ready-made USB image is 34 MiB (the
minimum FAT32 volume size); the OS itself is under two megabytes.

**Not supported:** 32-bit x86 (including tablets with 32-bit UEFI), BIOS/CSM-only machines, ARM
and Apple Silicon, firmware without GOP, and Secure Boot with an unsigned image.

**Not a rescue suite:** it reads and writes FAT16/FAT32 and exFAT, and reads NTFS — no ext4 or
APFS, no NTFS write, no BitLocker unlock, no deleted-file recovery, no SMART, no temperature or
battery sensors, no network.

## Project goals

Today a computer stores files, and a person reassembles the context alone: every morning you have
to remember what you were working on, what was decided and where the needed material lives.

The long-term goal of Mind OS is to build an operating system where the main object is not files
and windows, but the user's context: projects, knowledge, decisions, notes, work history and
agents.

This is not Windows with a built-in assistant. The idea is that the command "continue work on
Mind OS" restores the whole working context: open tasks, recent decisions, related material and
the current state of the project, instead of merely launching a set of programs.

Read more in the vision: [English](docs/mind-os-vision-en.md), [Українська](docs/mind-os-vision-uk.md).

## What Mind OS is today

**Mind OS** is an experimental operating system for `x86_64`. It does not use the Rust standard
library (`#![no_std]`) and has no third-party runtime: the firmware loads it directly through
**UEFI**, and from that point on it owns the machine.

Instead of the legacy 16-bit BIOS path, the system initialises straight into full 64-bit long
mode, takes control of the CPU, memory and graphics adapter, and runs in Ring 0 with nothing
between it and the hardware.

It is **not** a replacement for Linux or Windows, and it is **not** a finished OS.

**What it is not:** no SMP, no virtual memory, no user space, no processes or syscalls; no
network, no sound, no graphical desktop — the UI is a text terminal. Not a daily driver, not a
production system, not a distribution.

> **Mind OS** is the name of the system; `mind_os` is the repository, crate and binary name.

Mind OS is designed and written from scratch by **Andrii Diakun (Андрій Дякун)** — AI Architect & Independent AI Researcher.

## Why Mind OS is written in Rust

For an operating system, the choice of Rust matters not because the language is popular, but
because of its approach to memory safety. Many mistakes that in C or C++ may only surface while
the system is running are caught by Rust at build time.

Put simply, the compiler does not let you accidentally use already freed memory, ignore an error,
or corrupt data without an explicit decision by the developer.

For the project this brings several benefits:

- less risk of critical bugs in the kernel;
- safer refactoring of drivers and internal modules;
- control over memory without a garbage collector;
- predictable behaviour with no hidden background machinery.

Mind OS uses Rust in `no_std` mode, without the standard library and without a third-party
runtime. After booting through UEFI the system works directly with the hardware, and every
component — from graphics to storage drivers — is written in one language.

### An honest caveat

Rust does not eliminate every possible mistake automatically.

When working with hardware the kernel still uses `unsafe`, and in some places assembly is
required. Bugs in driver logic, misread specifications or hardware interaction errors remain the
developer's responsibility regardless of the chosen language.

Rust does not make code perfect, but it helps eliminate a large class of memory problems and
makes risky parts of the code explicit and controlled.

## Try it in two minutes (no toolchain required)

To **run** the system you only need a USB stick and a PC. Any FAT32 stick will do; installing Rust,
Python or QEMU is not required.

1. Download `mindos_usb.img` from the [Releases](../../releases) page.
2. Write it to a USB stick with **Rufus** or **Etcher** (choose "write image", not "copy file").
3. Reboot, open the firmware boot menu (F12 / F11 / F8 / Esc — depends on the board) and pick
   the entry marked **`UEFI:`** followed by your stick's name.

**Secure Boot must be disabled** — the image is unsigned, so firmware with Secure Boot enabled
refuses to start `BOOTX64.EFI` (on some boards a red "Secure Boot Violation" screen appears; the
OS itself cannot report this, because at that moment its code is not running yet).

If the stick does not appear in the boot menu: enable **UEFI mode** (CSM/Legacy off), disable
**Fast Boot**, set **USB Support: Full Initial**, and try the other menu key.

### Manual layout (copying files)

If you would rather not write the ready-made image, you can create a bootable stick yourself.

1. Format the stick as FAT32.
2. Create the `EFI\BOOT\` directory on it.
3. Copy `BOOTX64.EFI` there.

You can also copy the demo files from the archive if you like, but they are not needed to run the
system.

In effect, the whole of Mind OS is one file: `BOOTX64.EFI`.

### Install to an internal disk (optional)

Mind OS can copy itself to an existing FAT32 EFI System Partition and create its own UEFI boot
entry — no second OS, no image writer and no partition editor. Boot from a stick, then run:

```text
install            # list drives that have a suitable FAT32 partition
install b check    # dry run: target, path, image size and free space
install b          # copy to \EFI\MindOS\BOOTX64.EFI and add a "Mind OS" entry
uninstall b        # remove the file and the boot entry
```

The target is always explicit: the installer never picks a disk on its own, never formats or
repartitions, and never overwrites `EFI\BOOT\BOOTX64.EFI`. On the chosen drive it prefers an ESP,
falls back to another FAT partition, verifies the copied file byte for byte, and writes a
`Boot####` entry plus `BootOrder` through UEFI runtime services. A whole-disk FAT volume without a
partition table cannot host a boot entry; create an ESP or a FAT partition first. With Secure Boot
enabled the files are still copied, but the entry will not start until Secure Boot is disabled.

Logs go to the volume the OS booted from, so an internal installation writes them to its ESP.
`python run.py --usb` still writes only to removable drives, so an internal disk cannot be
overwritten by accident.

> If a release has no assets yet, build from source with the steps below.

## Build from source

### Build requirements

1. **Rust** — pinned to a nightly channel in `rust-toolchain.toml`; `rustup` fetches the right
   toolchain automatically.
2. UEFI target:

   ```powershell
   rustup target add x86_64-unknown-uefi
   ```

3. **Python 3** — for the control console (`run.py`) and the test harness.
4. **QEMU** for `x86_64` with `OVMF.fd` firmware — only needed to run in an emulator.

### Control console

```powershell
python run.py
```

An interactive menu with environment checks. Direct flags:

```powershell
python run.py --status  # environment diagnostics (Rust, QEMU, OVMF)
python run.py --build   # release build
python run.py --check   # syntax check
python run.py --test    # automated headless boot test in QEMU
python run.py --run     # build and run in a QEMU window
python run.py --dist    # USB distribution: folder for a stick + image for Rufus/Etcher
python run.py --usb     # build + copy the image to a plugged-in FAT32 stick
python run.py --clean   # clean the target directory
```

Manual build:

```powershell
cargo build --release --target x86_64-unknown-uefi
# result: target\x86_64-unknown-uefi\release\mind_os.efi
```

Quick developer loop: plug in a FAT32 stick and run `python run.py --usb`. The script builds
first and copies the fresh image only after a successful build (auto-detect, or explicitly:
`python run.py --usb H:`).

> Only `EFI\BOOT\BOOTX64.EFI` is required to boot; the demo files from `--dist` are optional.

## Proven on hardware

QEMU/OVMF is the reference bench where every change is verified. Real machines are a separate
stage — and that is exactly where the project needs help.

| Platform | Verified |
|---|---|
| QEMU/OVMF | ✅ primary bench: disks, FAT, USB, UI |
| ASUS Q505U (laptop) | ✅ boot, xHCI, USB stick, USB keyboard and mouse, I2C HID touchpad, NVMe |
| MacBook Pro Late 2011, Core i7-2760QM | ✅ boot, graphics, log, built-in keyboard and trackpad |
| MSI B560M-A Pro, Core i5-11400 | ✅ boot, keyboard, mouse |
| ASUS Prime B450M-A II, Ryzen 5 5500 | ✅ boot, keyboard, mouse, USB stick, log written to disk |

On the MacBook there is no PS/2 controller at all, so input goes entirely through the USB stack.

This device list is deliberately narrow — it contains only what has actually been tested.

| Device | Result |
|---|---|
| Razer V2 Pro (1000 Hz) | ✅ cursor, buttons, wheel |
| Bloody V7 (1000 Hz) | ✅ cursor, buttons, wheel |
| Trackpad on MacBook Pro Late 2011 | ✅ works as a mouse: pointer, text selection, copy |
| Trackpad on ASUS Q505U | ✅ works as a pointer: cursor, text selection, copy (HID over I2C) |

A trackpad is handled as a pointer. PS/2 and USB trackpads behave as ordinary mice (PS/2 AUX or HID
boot protocol), while the ASUS one is a HID-over-I2C device with an absolute pointer. Multitouch
gestures (scroll, pinch, two-finger selection) are **not implemented**: only the first contact and
the buttons are decoded. High-polling-rate mice above 1000 Hz have not been tested.

Keyboard state (Caps/Num/Scroll Lock, the keypad and LED mirroring) was verified live on ASUS
Q505U, MSI B560M-A Pro and ASUS Prime B450M-A II; where a keyboard has no physical Caps/Num LEDs,
the state was confirmed by typed input. The path is controller-agnostic: PS/2 and USB (UHCI, OHCI,
EHCI, xHCI) share one state and one keymap, so any compliant keyboard behaves the same.

## Features

### Boot and graphics

- UEFI bootloader: GOP, physical memory map, correct `ExitBootServices`.
- Direct linear framebuffer access with flicker-free double buffering in RGB, BGR and bitmask
  pixel formats; the procedural boot animation adapts its layout to the resolution.
- Boot diagnostics log on screen while **Shift** is held; if no keyboard is found, it is shown
  automatically.

### Kernel, interrupts, time

- Own GDT/TSS with separate stacks for critical exceptions and an IDT with handlers for every
  x86_64 exception; a fault screen shows a register dump and the faulting location, mirrored to COM1.
- LAPIC timer at 100 Hz calibrated against the RTC, with no hardcoded frequencies; full session
  date-time and a machine description in the journal.
- Own page allocator and kernel heap pool — `Vec`, `String`, `Box` and `format!` work.

### Storage and filesystem

- ATA PIO, SATA AHCI (MSI completion) and NVMe (MSI-X completion) behind one `BlockDevice`
  interface, so the filesystem never knows what kind of drive it is talking to; multi-bus PCI
  enumeration reaches controllers behind root ports.
- FAT16/FAT32: read **and write**, long file names (LFN) in any Unicode script, streaming reads
  of files of any size.
- exFAT: read **and write**, 64-bit cluster addressing, directories that grow across clusters,
  names up to 255 UTF-16 characters.
- NTFS: **read-only** — boot sector, MFT records, runlists and directory indexes, streaming reads
  of files of any size.
- MBR and GPT: every partition is listed with its number, type, size and filesystem. ESP, recovery
  and MSR are never mounted automatically, and BitLocker volumes are reported as locked instead of
  being silently replaced by another partition. Capacity is 48-bit, so disks above 128 GiB are
  reported and readable in full.
- A USB stick becomes an ordinary drive: `drives`, `ls`, `cat`/`read` and `write` work exactly as with
  SATA or NVMe.

### USB

- UHCI, OHCI, EHCI and xHCI controllers: USB 1.1, 2.0 and 3.x, port power, FS/LS transfer from
  EHCI to UHCI/OHCI companions, legacy handoff from firmware, and hubs, including nested ones.
- USB keyboard and mouse in boot protocol: cursor movement, selection, buttons, wheel.
- USB mass storage (BOT/SCSI): reading from and writing to flash drives.
- Hot-plug on root ports and hubs: devices attach and detach without a reboot, a removed stick
  disappears from `drives` and comes back under the same letter; `usb` prints the live controller,
  port, pipe and storage state, `savelog` writes the journal on demand.
- Bounded attach: a failing device is probed with short timeouts, retried with backoff and a
  software port reset, so the shell is never blocked for seconds by one dead endpoint.
- Fast storage reads: multi-sector USB `READ10`/`WRITE10`, AHCI `READ DMA`/`WRITE DMA`, and NVMe
  transfers batched several commands deep; `bench [MiB]` measures the current drive's read speed —
  on a real NVMe laptop that is ~790 MiB/s.

### Touchpads (HID over I2C)

- DesignWare I2C controllers inside Intel LPSS (clock gate, private reset, BAR remap), discovered
  by PCI class, bound to devices through ACPI `_ADR`, with an own AML scanner for `_CRS`: the
  touchpad address comes from the serial-bus descriptor instead of a hardcoded list.
- HIDI2C bring-up: `SET_POWER`, `RESET`, HID and report descriptors, then input reports at 100 Hz;
  the absolute pointer is mapped to the screen. Verified on real hardware (ASUS Q505U); QEMU has no
  DesignWare I2C model, so this path is only tested on live machines.

### Terminal

- Interactive terminal with command history and a cursor you can place by mouse click or move with
  `Left`/`Right`/`Home`/`End`/`Delete`; PS/2 and USB keyboards are equal input sources.
- The home screen is a live dashboard — CPU model and threads, RAM, firmware, build hash, mounted
  drives with sizes, USB controllers and devices, recent events — and `clear` brings it back.
  Chips under the prompt open files, a drive picker, a language picker, the log, help and about; the
  underlined `Dashboard` label in the header returns from any scrollback.
- Commands: `help`, `info`, `about`, `cpu`, `mem`, `uptime`, `log`, `usb`, `savelog`, `clear`,
  `echo`, `reboot`, `lang`, `keys`, `drives`, `drive`, `ls`/`dir`, `cd`, `mkdir`, `pwd`,
  `cat`/`read`, `write`, `edit`, `rm`/`del`, `bench`. `write <file> [text]` writes a line or opens
  the editor, `edit <file>` opens it directly and `rm <file>` deletes a file (directories are
  refused); paths can be nested.
- File editor: line numbers, cursor by arrows or a mouse click, `Ctrl+S` saves, `Ctrl+V` pastes
  multi-line text, `Ctrl+C` copies the current line, `Esc` exits (with a warning if the buffer is
  unsaved), up to 256 KiB of UTF-8 text.
- Keyboard layouts: `keys eng` / `keys uk`, or `Alt+Shift` to cycle; Cyrillic works both in the
  editor and in the command line, and the editor status bar shows the active layout. UI language
  (`lang`) and typing layout are independent.
- `drives` lists every partition with its number, type, size, filesystem and volume label;
  `drive B` picks a readable data partition, `drive B 4` mounts that one explicitly. `int3`
  deliberately raises a breakpoint exception, so you can watch the kernel catch it and keep running.
- Paging for `cat`/`read`, `log`, `usb` and long listings (`SPACE`/`ENTER` — next page, `Esc`/`Q`
  — quit), binary file detection.
- Clipboard: `Ctrl+C` copies the mouse selection, otherwise the whole output of the last command;
  inside the pager it copies the entire buffer, not just the visible page. `Ctrl+V` pastes into
  the editor or inserts a single-line command; multi-line text shows a hint to use the editor.
- Bilingual interface (Ukrainian / English) switchable at runtime; all UI labels, commands and
  dashboard events follow `lang`. Raw `usb`/`log` dumps and the boot screen stay in English.
- Caps Lock, Num Lock and Scroll Lock state, mirrored to the keyboard LEDs over PS/2 (`0xED`) and
  USB HID `SET_REPORT`; the numeric keypad follows Num Lock — digits and `.`, operators and Enter
  always, arrows when Num Lock is off.

## Logs and diagnostics

The system writes two logs **to the volume it booted from** — the stick, or the ESP if you
installed it on an internal disk:

- **`MINDOS.LOG`** — UEFI stage: video mode, memory map, Secure Boot state.
- **`BOOT.LOG`** — a snapshot of the kernel journal taken when the terminal starts.

The first journal lines show which build is running, when and on which machine: `BUILD`,
`SESSION`, `MACHINE`. That is enough to compare logs from different PCs without guessing.

During a session the journal is available through the `log` command (pageable) and on the boot
screen while **Shift** is held. Lines produced after the terminal starts stay in memory and are
not appended to disk.

## How to help

Issues are open and welcome. The most valuable help right now is a boot on new hardware: firmware
behaves differently on every board, and that is where the most interesting bugs live.

If you booted it:

1. name the CPU and the board (or the laptop model);
2. say what works and what does not — keyboard, mouse, stick, disks;
3. attach `BOOT.LOG` from the stick or a photo of the screen.

Laptops, boards from different vendors, old hardware and unusual USB configurations are
especially useful — including machines with OHCI and EHCI.

I post research, intermediate results and logs on Discord — there is a dedicated Mind OS channel:
[discord.gg/MEeaWAxQru](https://discord.gg/MEeaWAxQru).

**Pull requests are not accepted** for now — the project is developed solo and I cannot review
contributions properly. Bug reports, hardware logs and ideas in Issues are the useful path.

## Documentation

- The vision: [English](docs/mind-os-vision-en.md), [Українська](docs/mind-os-vision-uk.md) - the direction and what it requires.
- [docs/INTERNALS.md](docs/INTERNALS.md) — architecture, modules, and how to build and read a log from real hardware.
- [docs/concepts/](docs/concepts/) — UI studies marked as concepts.
- [NOTICE](NOTICE), [LICENSES.md](LICENSES.md), [CITATION.cff](CITATION.cff) — attribution, image
  licences and citation metadata.

## License

Copyright (C) 2026 Andrii Diakun.

The code and the documentation are licensed under the **GNU General Public
License, version 3 only** — SPDX identifier `GPL-3.0-only`, full text in
[LICENSE](LICENSE).

What that means in practice:

- you may use, study, modify and redistribute this system, including commercially;
- a distributed modified version has to stay under the GPL and publish its source;
- the code cannot be taken into a closed product, and the notices cannot be removed;
- there is no warranty and no liability.

The boot screen and the `about` command print the copyright and licence notice,
as GPLv3 §5(d) asks for interactive programs.

### Names and marks

The GPL covers the code, not the identity of the project. The name **Mind OS**,
the logo and the UI concepts in [`docs/concepts/`](docs/concepts/) are not part
of the licence and stay with the author. A fork is welcome under the GPL, but it
may not present itself as this project or carry this name.

### Third-party components and images

The kernel links `uefi*` (MPL-2.0), `x86_64`, `bit_field`,
`embedded-graphics`, `log`, `bitflags` (MIT OR Apache-2.0) and `u8g2-fonts`
(MIT OR Apache-2.0; its fonts come from u8g2 under the BSD licence). Details are
in [NOTICE](NOTICE). All of these are compatible with GPLv3.

The screenshots in [`docs/screenshots/`](docs/screenshots/) and the UI concepts in
[`docs/concepts/`](docs/concepts/) are licensed under **CC BY 4.0**, not the GPL:
reuse is allowed with attribution. The exact wording and the credit line are in
[LICENSES.md](LICENSES.md).

---

Author: **Andrii Diakun** · [GitHub](https://github.com/AndriiDiakun) · ORCID [0009-0001-5573-1885](https://orcid.org/0009-0001-5573-1885)
