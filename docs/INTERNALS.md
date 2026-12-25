# Mind OS — architecture and internals

This document describes how Mind OS is built for readers of the code and for people who collect
logs from real hardware. The user-facing overview is in [README](../README.md).

- [FEATURES](../FEATURES.md) — what works today in plain language.
- [CHANGELOG](../CHANGELOG.md) — what changed in each version.
- [MEASUREMENTS](MEASUREMENTS.md) — measurement protocol, raw results, machines and limits.
- [PAPER](PAPER.md) — technical report on the design and evaluation.
- [REPRODUCE](REPRODUCE.md) — how to build, run and reproduce every published number.

## Repository layout

```
mind_os/
├── common/                # Shared #![no_std] mindos-common crate for kernel and Ring 3
├── src/
│   ├── main.rs            # UEFI loader: GOP, memory map, boot volume, ExitBootServices
│   └── kernel/            # Bare-metal kernel
│       ├── drivers/       # ATA, AHCI, NVMe, PCI, USB, PS/2, I2C-HID, display
│       ├── fs/            # VFS, FAT16/32, exFAT, NTFS, partition tables
│       ├── interrupts/    # GDT/IDT, APIC, preemption, SMP, fault handling
│       ├── memory/        # Frame allocator, heap, page tables, KPTI
│       ├── terminal/      # Terminal, editor, pager, dashboard, recovery commands
│       ├── user/          # ELF loader, Ring 3 processes, capabilities, syscalls
│       └── utils/         # Timer, ACPI, AML, CMOS, logging, ports, serial
├── user/                  # Ring 3 crate: shell, chat, demos and syscall wrappers
├── vendor/mindlm-core/    # MindLM inference engine (no_std, one dependency: libm)
├── vendor/mindlm-host/    # Host measurement CLI for MindLM (not part of mind_os.efi)
├── scripts/               # Build, QEMU stand, image and release tooling
├── tests/                 # Python and Rust host tests
├── docs/                  # This document, vision, report, measurements, screenshots
├── build.rs               # Build stamp: source revision [-dirty] and UTC time
├── run.py                 # Build and test console
└── Cargo.toml             # Workspace and kernel dependencies
```

## Boot sequence

The firmware starts `BOOTX64.EFI` as a UEFI application.

1. Save a session timestamp, open the GOP and choose a linear RGB/BGR pixel format with a
   backbuffer allocated through UEFI boot services.
2. Find the ACPI RSDP, read Secure Boot and SetupMode variables, and check for a pending recovery
   request.
3. Identify the boot volume in this order: `LoadedImageDevicePath`, the `DevicePath` on the loaded
   image device, the `DevicePath` on the SimpleFileSystem handle, or an unpartitioned FAT volume.
4. Write `MINDOS.LOG` (UEFI stage) and `MINDOS.ID` (the build stamp) to the boot volume.
5. Read the UEFI memory map, record the loaded image base and size, and call
   `ExitBootServices`.
6. Enter `kernel_main` with the framebuffer, memory map, ACPI pointer, boot volume identity,
   runtime services and image range.

The kernel validates the memory map, reserves a 4 MiB heap, builds its own page tables, calibrates
the timer and enables the interrupt controllers. It then paints the boot screen, initialises USB,
I2C and storage, mounts the boot volume, writes the base `BOOT.LOG` snapshot and starts the shell
or recovery console. `F11` during the boot screen enters recovery; a crash loop after three quick
failures also switches to recovery.

## Memory and paging

- `memory::regions` translates the UEFI memory map into conventional RAM, executable, MMIO and
  trampoline regions. The 4 MiB kernel heap prefers a large conventional region below 4 GiB and
  above 1 MiB, which keeps 32-bit DMA controllers inside their address range and leaves low memory
  for the AP trampoline. The on-disk log records `MEM: heap <start>..<end>`.
- `memory::frame` manages physical pages, freed-frame reuse and 2 MiB blocks. `memory::heap` is a
  bounded `GlobalAlloc` implementation with per-class accounting, lost-byte diagnostics and
  corruption checks.
- `memory::paging` builds the kernel identity map with 2 MiB pages, marks non-executable ranges
  with NX, maps the framebuffer and MMIO as write-combining or uncached, and keeps the kernel image
  range executable independently of firmware memory types. Mutable page tables and TLB
  invalidation are guarded by a `SpinMutex`.
- `memory::paging::kpti` keeps per-CPU kernel/user CR3 pairs and switches address spaces at Ring 3
  boundaries. Each process owns its page-table hierarchy and releases it in `Drop`.

## Interrupts, timers and CPU state

- The kernel owns its GDT, TSS, IDT and exception handlers. Faults produce a register dump on
  screen and on COM1 when a UART is present.
- The PIC is remapped and masked; the local APIC drives the 100 Hz tick and the IOAPIC routes
  device interrupts. The APIC timer is calibrated through the RTC update-in-progress window, with a
  PIT fallback when the RTC is unavailable.
- Uptime uses a calibrated TSC clock with an APIC-tick fallback. Delays, timeouts and deadlines use
  the same monotonic source.
- `cpu::enable_float` enables FXSAVE or XSAVE/AVX depending on CPUID and XCR0 support. Per-process
  FPU/SIMD state is saved on syscall entry and timer preemption. `enable_protections` enables SMEP
  and SMAP when available and clears FSGSBASE for Ring 3.
- SMP discovery reads the MADT (ACPI entries of types 0 and 9), starts application processors
  through a low-memory real/protected/long-mode trampoline with INIT-SIPI-SIPI, and gives each CPU
  its own GDT, TSS, IST stacks, KPTI page and local APIC timer. Idle APs sleep in `hlt` and are
  woken by a reschedule IPI.
- The scheduler is preemptive in Ring 3: a timer-quantum expiry records a yield request, and
  processes run on any online CPU. Kernel mode is never preempted.

## Storage and filesystems

- `drivers::block` is the common `BlockDevice` interface; `BlockDevice` implementations cover ATA
  PIO, AHCI (IDENTIFY/READ/WRITE DMA with MSI or polling), NVMe (admin/IO queues, PRP lists, MSI-X
  or polling) and USB mass storage.
- AHCI and NVMe split 64-bit addresses for command tables and DMA buffers. The NVMe driver uses a
  queue depth of 8 and batches completions; AHCI uses 128-sector DMA transfers.
- VFS operations take a per-process `FsContext` containing the mount key, current directory node
  and `..` stack. Paths support drive prefixes, `/` and `\`, `.` and `..`, nested directories and
  Cyrillic names. Directory order and `ls` column layout are shared between filesystems and the
  terminal.
- Filesystem support: FAT16/FAT32 read/write with LFN, exFAT read/write with allocation bitmap and
  up-case table, NTFS read-only with MFT records, runlists and index entries. MBR and GPT partition
  tables, ESP/recovery/MSR/basic-data classification and volume labels are parsed in
  `fs::partition` and `fs::partition_label`.
- Drive probing is bounded by budgets and read limits so a slow or dead medium cannot block the
  terminal. Removable media can be removed and reconnected without reboot: drives keep stable
  letters and IDs, reads return `DriveOffline`, and the boot volume is rebound when it returns.

## Input devices

- `ps2` owns the i8042 controller, routes IRQ1 and IRQ12, and feeds a PS/2 keyboard and AUX
  mouse/touchpad. The driver resynchronises three-byte mouse packets and works with both mice and
  trackpads in fallback mode.
- USB HID devices are handled by `drivers::usb::hid`. Keyboards use the boot protocol; mice read
  the HID report descriptor through the control endpoint, parse it with `hid_core`, use report
  protocol, and fall back to boot protocol when the descriptor is unavailable. Keyboards are polled
  on every tick and their reports are merged into one queue.
- HID over I2C is discovered through ACPI AML namespace scanning for PNP0C50 devices, DesignWare
  and Intel LPSS controllers, and the HIDI2C descriptor protocol. Absolute coordinates are scaled
  to screen pixels; relative reports are merged with USB and PS/2 input through `MouseBatch`.

## USB stack

- Controllers are found through PCI class `0C/03`: UHCI, OHCI, EHCI and xHCI. Each HCD implements
  the same `UsbHost` contract: port scan, control/bulk/interrupt transfers, address or slot
  management, and port events.
- Shared enumeration and the hub driver support nested hubs, FS/LS devices behind high-speed hubs
  (split transactions on EHCI), port power and reset, and device descriptors.
- Mass storage uses the Bulk-Only Transport protocol with CBW/CSW, INQUIRY, READ CAPACITY, READ10,
  WRITE10 and Bulk-Only Reset recovery. Reads and writes are split by the controller transfer
  limit and FAT accesses are cached and batched.
- Hot-plug is edge-driven: root-port and hub changes become `Attached`/`Removed` events, failed
  probes are retried through a small work queue, and removed device records become tombstones so
  indices and drive letters do not shift. A reconnected device with the same key revives its
  record.
- DMA memory for the legacy controllers is allocated below 4 GiB because UHCI/OHCI/EHCI use 32-bit
  addresses; xHCI uses 64-bit structures and supports the full address space.

## Ring 3 user space

- `user` is a separate `#![no_std]` crate built for the hard-float SSE2 target
  `x86_64-mindos-none`. It uses a bump allocator over `brk` with mark/reset boundaries.
- The ELF64 PIE loader validates program headers, relocations, W^X permissions and address ranges
  before mapping a process. Each process has its own address space, heap, stack (256 KiB), file
  table, working directory, FPU state and capability set.
- Syscalls enter through `syscall`/`sysret` and expose files, directories, processes
  (`spawn`/`wait`/`exec`), memory (`brk`, anonymous `mmap`, `mmap_file`/`map_fill`), terminal
  control, input events, language, reboot, and read-only system queries. Capabilities gate
  machine-wide operations (`CAP_SYS_BOOT`, `CAP_SYS_RAWIO`, `CAP_SYS_MOUNT`, `CAP_SYS_TIME`,
  `CAP_KILL`, `CAP_SYS_PTRACE`, `CAP_SYS_TTY_CONFIG`); a process can drop rights irreversibly.
- The shell, editor, file commands, model commands and `chat` are Ring 3 programs. The kernel
  editor is shared between the recovery console and Ring 3 through a kernel edit job, and the
  streaming file pager is shared the same way, so `cat`/`read` show long files page by page in both
  shells; the mouse wheel scrolls loaded history back and forward and loads the next page at the
  bottom.
- The 2 MiB user mappings are used for large `mmap_file` regions so model weights stay zero-copy
  and page-table overhead stays small.

## Terminal, logs and diagnostics

- The terminal has a dashboard mode and a transcript mode, EN/UK message catalogues, line editing
  (cursor movement, Home/End, Backspace/Delete in the middle of a line), a pager, the full-screen
  editor, mouse support, unique command history and a chat prompt. The boot screen shows the four stages
  and can display the live boot journal while Shift is held. After boot the `hud` theme draws the
  official dark cyan glow background and HUD corner brackets defined in `common/src/palette.rs` and
  `docs/DESIGN.md`; `theme classic` switches to the flat original palette and solid background,
  while both themes share the same optimized redraw path.
- `MINDOS.LOG` is written by the UEFI stage before `ExitBootServices`. `BOOT.LOG` is a kernel
  snapshot written at terminal readiness and refreshed with late snapshots while input is idle;
  `log` shows the live ring in RAM and `savelog` writes a snapshot on demand. Logs always go to the
  boot volume, not to the first disk found.
- `BOOT.LOG` includes build stamp, session time, machine details, memory map summary, USB and
  storage probes, VFS mounts, input readiness and boot timing. USB input counters and the boot log
  late snapshots help diagnose keyboards and removable media without a serial port.
- Panic and fault screens show the message, file/line and the tail of the boot journal, and print
  the same details to COM1 when present. `reboot` tries ACPI reset, port `0xCF9`, the 8042 and a
  final triple fault. `shutdown` saves the log and powers off through ACPI S5 (with the
  `_S5` sleep types parsed from DSDT/SSDT and the FADT PM1 control blocks), then the UEFI runtime
  shutdown service and emulator power-off ports as fallbacks.

## MindLM inference engine

- `vendor/mindlm-core` is a `no_std` crate with `libm` as its only dependency. It parses single-file
  GGUF v3 metadata and tensors, implements byte-level BPE with the `gpt2`/`qwen2` tokenizer, and
  runs dense `qwen2` models with F32/F16/BF16, Q4_0, Q5_0, Q8_0, Q4_K or Q6_K tensors. MoE, SSM,
  hybrid architectures and other tokenizer pre-tokenizers are rejected before weight loading.
- SIMD tiers are selected at runtime: AVX2 with FMA/F16C, SSE4.1/AVX1, and scalar. The AVX2 tier
  also provides per-32-block int8 activation quantization (`maddubs`/`madd`) for Q4_0, Q5_0, Q8_0,
  Q4_K and Q6_K; CPUs without AVX2 use the float kernels.
- Ring 3 maps the model file read-only with `mmap_file`/`map_fill` (2 MiB pages above 2 MiB) and
  the model borrows the tensor bytes directly. Before the weights are mapped, the GGUF metadata,
  architecture config and tokenizer are read through the streaming file source; unsupported models
  fail immediately without loading their tensors. A single `PreparedInput` scratch buffer is reused
  across projections per token, prefill uses strided outputs, and the KV cache is sized from free
  memory. On AVX2 CPUs the KV cache stores 16-bit floats with hardware F16C conversion; older CPUs
  keep the 32-bit cache. Attention traverses the cache by KV head so each key/value is loaded once
  per GQA group; AVX2/FMA dot, value accumulation and vectorized softmax are used on AVX2 CPUs. The
  attention code is split into cache, SIMD kernel and softmax modules. `chat` supports `-v`,
  `-n N`, `--ids`, `--log FILE`, Esc cancellation and a Reset/exit prompt. System programs are stored
  in `APPS` on the boot volume as `.mxe` files; for a plain name the loader checks `APPS` first, then
  the current folder and the boot root, while explicit paths are read directly. The `.mxe` file is
  still ELF inside, and `.elf` files load when named explicitly.
- The engine is single-threaded today. The architecture, measurements and limitations are
  documented in [PAPER](PAPER.md), [MEASUREMENTS](MEASUREMENTS.md) and [REPRODUCE](REPRODUCE.md);
  the tested model files and hardware list are in README.

## Installing to an internal ESP

`install` without arguments lists disks with a suitable FAT partition; `install <disk> check` is
a dry run, `install <disk>` copies the running `BOOTX64.EFI` to `\EFI\MindOS\BOOTX64.EFI` and
creates a `Boot####` entry, and `uninstall <disk>` removes the file and the boot entries. The
target disk is always chosen explicitly; partitions are never formatted or repartitioned. The file
is read back and compared byte for byte after writing. The boot entry is encoded as a HardDrive
device-path node (GPT GUID or MBR signature plus partition geometry), a FilePath node and an End
node, with `NON_VOLATILE | BOOTSERVICE_ACCESS | RUNTIME_ACCESS` attributes. Secure Boot state is
reported to the user.

To test NVRAM updates in QEMU use a writable pflash image or run `install` twice and `uninstall`
in one session; firmware NVRAM is not persistent with the default `-bios OVMF.fd`.

## QEMU stand and tests

- `python run.py --test` builds the EFI image, creates a FAT32 disk, boots QEMU/OVMF headless,
  waits for `BOOT.LOG` and verifies the FAT chain. The stand attaches an ATA whole-disk FAT32
  volume, an AHCI disk and an NVMe disk with marker files and 64-bit signatures. USB uses xHCI;
  EHCI, UHCI and OHCI paths are covered by separate QEMU configurations.
- `python run.py check` runs formatting, clippy, workspace tests and the `no_std` UEFI check.
  `python -m pytest tests/` runs Python tooling tests and host unit tests compiled with `rustc
  --test` for pure modules (math, layout, line editing, partitions, filesystem parsers, USB/OHCI,
  HID and ACPI helpers).
- `python -m scripts.ui_probe` drives the QEMU monitor to send keys, capture screens and check the
  terminal; `scripts/timer_check.py` verifies the 100 Hz tick against the RTC second.
- Verified hardware details and the current test matrix live in [README](../README.md) and
  [REPRODUCE](REPRODUCE.md); performance results and their limits live in
  [MEASUREMENTS](MEASUREMENTS.md).
