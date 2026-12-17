# Reproducing Mind OS

Every number in the README and in `docs/PAPER.md` can be reproduced with the steps below. Mind OS is a
single UEFI file; nothing else is installed on the machine.

## 1. Toolchain

- Rust, pinned by `rust-toolchain.toml` (`rustup` installs it automatically);
- the UEFI target:

  ```powershell
  rustup target add x86_64-unknown-uefi
  ```

- Python 3 for `run.py` and the test harness;
- QEMU for `x86_64` with `OVMF.fd` — only for the emulator bench.

## 2. Build

```powershell
python run.py --status   # Rust, QEMU and OVMF present?
python run.py --build    # release build
```

Result: `target\x86_64-unknown-uefi\release\mind_os.efi` — the whole operating system, about 2 MB.
The build stamp (`BUILD: mind_os <hash> <time>`) is printed at boot and written to `BOOT.LOG`, so a
log always identifies the build it came from.

## 3. Run in QEMU

```powershell
python run.py --test              # headless boot test, writes ✅ SUCCESS
python run.py --run               # interactive window
python -m scripts.ui_probe        # scripted user-session frames into target/ui_probe/
python -m scripts.ui_probe --recovery
python -m pytest tests/           # unit and image tests
```

The QEMU bench is the reference for every change: disks (ATA, AHCI, NVMe), FAT/exFAT/NTFS images, USB
(xHCI, EHCI, UHCI, OHCI), keyboard and mouse, the user session and the recovery console.

## 4. Boot on real hardware

```powershell
python run.py --dist              # dist/: mindos_usb.img, mindos_usb.zip, BOOTX64.EFI, SHA256SUMS.txt
```

1. Write `dist/mindos_usb.img` with Rufus or `dd` (image mode), or copy the contents of the zip onto a
   FAT32 stick.
2. Boot with the firmware's **UEFI:** entry; **Secure Boot must be off** (the image is unsigned).
3. BIOS/CSM-only machines and 32-bit UEFI are not supported.

## 5. Reproduce the measured numbers

The full protocol, raw runs and limitations are in `docs/MEASUREMENTS.md`. The published campaign
tables were measured on the 0.1.32 pre-release build; the 1.0.0 release adds a faster Q5_0 kernel
for the 0.5B model (about 4% faster on the i5-11400 host in a same-session comparison), so those
0.5B figures are conservative for the release.

**Inference.** Copy the model file to the boot volume, then run five measured answers after one
warm-up, with the 128-token cap and `reset` between runs:

```text
chat QWEN.GGUF -v -n 128
chat QWEN.GGUF -v -n 128 --ids
```

`-v` prints the prefill time, generated tokens and tokens-per-second line under each answer. One core
is used by design. The tested models are Qwen2.5-Coder-0.5B-Instruct Q4_K_M and
Qwen2.5-Coder-7B-Instruct Q4_K_M; the 7B file needs exFAT or NTFS because it is larger than 4 GiB.
`--ids` prints the generated token ids for the A/B equivalence check.

**Host arm (same engine).** Build `mindlm-host` from the same `mindlm-core` sources, enable the
integer kernels and run the same prompt and settings:

```powershell
$env:MINDOS_LM_INT8 = "all"
mindlm-host.exe chat QWEN.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
```

`MINDOS_LM_INT8=off` (or unset) gives the float control; `--ids` prints token ids for the equivalence
check.

**Reference arm (Ollama/llama.cpp).** CPU-only, one thread, `/api/generate` with `num_gpu: 0`,
`num_thread: 1`, `num_predict: 128`, `num_ctx: 2048`, `temperature: 0`, `seed: 42`,
`repeat_penalty: 1.3`, `repeat_last_n: 96`; read `prompt_eval_count`/`prompt_eval_duration` for
prefill and `eval_count`/`eval_duration` for decode. The published arms and ranges are in
`docs/MEASUREMENTS.md`.

**Storage.**

```text
drive C
bench 256
```

`bench` reports MiB/s. The published 789 MiB/s is the practical read speed of a PM951 NVMe in a laptop,
not a theoretical interface figure.

**Model integrity.**

```text
gguf QWEN.GGUF scan
```

Streams the whole file and prints its CRC-32; compare it with the host:

```powershell
Get-FileHash .\Qwen2-0.5B-Instruct-Q4_K_M.gguf -Algorithm SHA256
```

(the OS prints CRC-32, so use any CRC-32 tool for a byte-for-byte comparison).

**Copies.** `cp <source> <destination>` prints the size, elapsed time, average speed and, for long runs,
where the time went. Both source and destination can be internal disks or USB sticks.

## 6. Logs

- `MINDOS.LOG` — the UEFI stage: video mode, memory map, Secure Boot state.
- `BOOT.LOG` — the kernel journal at terminal start: build, session, machine, CPU, memory, disks, USB,
  interrupt and timer state.

Both are written to the volume the system booted from. `log` shows the live journal, `savelog` writes it
on demand. A bug report is most useful with `BOOT.LOG` and the machine model.

## 7. Verification matrix

| Platform | What was verified |
|---|---|
| QEMU/OVMF | Primary bench: boot, disks, FAT, USB, UI, copies, chat |
| MSI B560M-A Pro, Core i5-11400 | Boot, keyboard, mouse, USB sticks, hot-plug, `chat` ~29.6 tokens/s on 0.5B and ~3.4 on 7B (0.1.32 campaign; 1.0.0 0.5B is faster) |
| ASUS Prime B450M-A II, Ryzen 5 5500 | Boot, keyboard, mouse, USB stick, `chat` ~30.1 tokens/s on 0.5B and ~3.9 on 7B (0.1.32 campaign) |
| ASUS Q505U, Core i5-8250U | Boot, xHCI, USB stick, USB keyboard and mouse, I2C HID touchpad, NVMe, `chat` ~19.3 tokens/s on 0.5B (0.1.32 campaign) |
| MacBook Pro Late 2011, Core i7-2760QM | Boot, graphics, log, built-in keyboard and trackpad; shell, Ring 3 programs, editor, file creation; 0.5B `chat` one run ~1.0 tokens/s on the SSE4.1/float path |

Only tested hardware is listed. The list is deliberately narrow; reports from new machines are the most
valuable contribution.

## 8. Measurement caveats

- Numbers are means of five measured runs after one warm-up; raw runs and ranges are in
  `docs/MEASUREMENTS.md`. Session drift and Ollama variance are material.
- Laptop results depend on firmware power policy; Mind OS requests the highest performance state when
  the firmware exposes it, but thermal limits still apply, and temperature/frequency were not logged.
- The host baseline uses the same model file and one thread on Windows; a Linux host was not tested,
  and arm C was measured only on the i5-11400.
- The host is equal or slightly faster than Mind OS with the same engine on Intel and the laptop, while
  Mind OS is faster on Ryzen; this is a platform-dependent environment difference, not an OS cost.
