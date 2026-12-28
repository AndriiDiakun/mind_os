# Reproducing Mind OS

The steps below rebuild Mind OS, run the test bench and repeat the measurement procedure behind the
numbers in the README and `docs/PAPER.md`. The full protocol, per-run values, environments and
limitations are in `docs/MEASUREMENTS.md`; raw machine log files from the campaign are not included
in this repository. Mind OS is a single UEFI file; nothing else is installed on the machine.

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

The full protocol, raw runs and limitations are in `docs/MEASUREMENTS.md`. The 1.0.1 campaign table
in `docs/PAPER.md` was measured on Mind OS 1.0.1, `mindlm-host` and Ollama 0.40.25; earlier
battery-disconnected MacBook runs and pilot observations are kept there as historical data. The
1.0.0 release adds a faster Q5_0 kernel for the 0.5B model. MindLM 1.1.0 adds new model families,
tokenizers, sampling profiles and input hardening; the 1.1.0 tree has not been re-measured across
all campaign machines. A 1.1.0 control check on the i5-11400F (Windows host, fresh Linux host and
bare-metal Mind OS) is recorded in `docs/MEASUREMENTS.md`; the Mind OS control used a lowercase
`rust` prompt, so it is a cross-check rather than a replacement campaign.

**Inference.** Copy the model file to the boot volume, then run five measured answers after one
warm-up, with the 128-token cap and `reset` between runs:

```text
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128 --ids
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128 --ids --log LOGS\RUN1.TXT
```

`-v` prints the prefill time, generated tokens and tokens-per-second line under each answer. The table
in `docs/PAPER.md` is the Mind OS 1.0.1 campaign, where these settings were the fixed defaults. On a
current build temperature 0 still makes decoding greedy, so the model's top-k and top-p settings do not
affect selection, and the explicit flags above reproduce the 1.0.1 sampling configuration.
`--bench` instead forces deterministic greedy decoding (temperature 0, top-p 1.0, no top-k, seed 42
and no repetition penalty) for comparable new runs; it does not reproduce the 1.0.1 campaign penalty.
Without any sampling flags `chat` uses each model's recommended sampling defaults, which can be
overridden with `--temp F`, `--top-p F`, `--top-k N`, `--seed N`, `--repeat-penalty F` and
`--repeat-last-n N`. The repetition penalty applies once per distinct token in current builds, unlike
the 1.0.1 campaign build, so exact token ids near ties can differ. One core is used by design. The tested models are Qwen2.5-Coder-0.5B-Instruct Q4_K_M,
Qwen2.5-Coder-7B-Instruct Q4_K_M, Llama 3.2 1B Instruct Q4_K_M, SmolLM2 1.7B Instruct Q4_K_M,
Gemma 3 4B Instruct Q4_K_M, Ministral 8B Instruct Q4_K_M, Qwen3 4B Q4_K_M,
DeepSeek-R1-Distill-Qwen-7B Q4_K_M and Phi 4 Q4_K_M; the 7B and 8B files need exFAT or
NTFS because they are larger than 4 GiB, and Llama 3.2 is verified from a fragmented NTFS file as
well. Every listed model has a host engine check; Llama 3.2, SmolLM2 1.7B, Gemma 3 4B, Ministral 8B,
Qwen3 4B, DeepSeek-R1-Distill-Qwen-7B and Phi 4 also have live Mind OS checks recorded in
`docs/MEASUREMENTS.md`.
`chat` starts with a 2048-token context for fast loading, shows a hint for increasing it, and
`-c N` sets a larger or smaller context up to the model's supported limit and available memory.
Models with optional thinking start with thinking off and `--think` enables it. The loaded model
prints whether thinking is on and the command to enable it. DeepSeek always thinks and cannot turn it
off; other models without thinking report that thinking is not supported.
`--ids` prints the generated token ids for the A/B equivalence check. `--log` writes one block per turn
with the prompt, response, prefill, generated tokens, speed, context and ids; create the folder first
with `mkdir LOGS`.

**Host arm (same engine).** Build the included `mindlm-host` harness from the same `mindlm-core`
sources, enable the integer kernels and run the same prompt and settings:

```powershell
cargo build --release --manifest-path vendor\mindlm-host\Cargo.toml --target x86_64-pc-windows-msvc
$env:MINDOS_LM_INT8 = "all"
.\vendor\mindlm-host\target\x86_64-pc-windows-msvc\release\mindlm-host.exe chat QWEN.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
```

`MINDOS_LM_INT8=off` (or unset) gives the float control; `--ids` prints token ids for the equivalence
check. Record the binary SHA-256, size and `backend` line with every run. The harness source is in
`vendor/mindlm-host`; it is not part of the `mind_os.efi` boot image. The repository's
`.cargo/config.toml` selects the `x86_64-unknown-uefi` target for Mind OS, so pass the host target
explicitly (on Linux use `--target x86_64-unknown-linux-gnu` and the matching
`vendor/mindlm-host/target/x86_64-unknown-linux-gnu/release/mindlm-host` binary).

**Host microbenchmark.** With the AVX2 backend and the same built harness, compare identical byte
streams across float and int8 kernels:

```powershell
.\vendor\mindlm-host\target\x86_64-pc-windows-msvc\release\mindlm-host.exe microbench --mib 128 --runs 5 --passes 4
```

The tool prints TSV rows with mean/min/max milliseconds, GB/s, ns/block and int8 speedup per type.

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

`bench` reports MiB/s. The published 789 MiB/s is a single-run observation of the practical read
speed of a PM951 NVMe in a laptop, not a repeated benchmark or a theoretical interface figure; the
storage observations and their limits are in `docs/MEASUREMENTS.md`.

**Model integrity.**

```text
gguf QWEN.GGUF scan
```

Streams the whole file and prints its CRC-32; compare it with the host:

```powershell
Get-FileHash .\MODEL.GGUF -Algorithm SHA256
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
| MSI B560M-A Pro, Core i5-11400F | Boot, keyboard, mouse, USB sticks, hot-plug, `chat` 31.1 tokens/s on 0.5B and 3.4 on 7B (Mind OS 1.0.1; current Linux host 32.8/3.5 and Windows host 31.2/3.4) |
| ASUS Prime B450M-A II, Ryzen 5 5500 | Boot, keyboard, mouse, USB stick, `chat` 31.7 tokens/s on 0.5B and 3.9 on 7B (Mind OS 1.0.1) |
| ASUS Q505U, Core i5-8250U | Boot, xHCI, USB stick, USB keyboard and mouse, I2C HID touchpad, NVMe, `chat` 19.8 tokens/s on 0.5B and 2.2 on 7B (Mind OS 1.0.1) |
| MacBook Pro Late 2011, Core i7-2760QM | Boot, graphics, log, built-in keyboard and trackpad; shell, Ring 3 programs, editor, file creation; Qwen2.5-Coder on the SSE4.1/float path (Mind OS 0.5B 5.02 and 7B 0.37 tokens/s; Linux host 6.01 and 0.45 tokens/s) |

Only tested hardware is listed. The list is deliberately narrow; reports from new machines are the most
valuable contribution.

## 8. Measurement caveats

- Numbers are means of five measured runs after one warm-up; raw runs, ranges and environments are
  in `docs/MEASUREMENTS.md`. Session drift and Ollama variance are material.
- Laptop results depend on firmware power policy; Mind OS requests the highest performance state when
  the firmware exposes it, but thermal limits still apply.
- The 1.0.1 campaign matrix covers Windows/Linux host and Ollama validation on i5-11400F, Q505U,
  Ryzen 5 5500 and MacBook Pro Late 2011 in `docs/MEASUREMENTS.md`.
- The same-engine host/OS difference is small and changes sign: the Windows host is faster on
  Q505U, mixed on i5-11400F (the Linux host leads Mind OS), and Mind OS is faster on Ryzen; several
  differences are comparable to recorded session drift, so this is an observed platform-dependent
  environment difference, not a measured OS cost.
- Every Ollama request set `num_gpu: 0` and `num_thread: 1` (see the reference command above).
  The saved JSON logs do not echo a separate backend/GPU flag; prefill used a 37-token templated
  prompt versus a 16-token prompt for MindLM; 7B Ollama generated 128 tokens while MindLM stopped
  at EOS after 126. A controlled memory table and raw log archive remain future work.
- Provenance limits of the 1.0.1 campaign: raw machine logs are not included in the repository;
  the Windows host compiler version and flags were not logged; the Linux host binary sizes and
  SHA-256 values were not recorded separately; the saved Ollama logs have no backend/GPU flag and
  no `ollama ps` snapshot; the exact upstream model revision, bundled llama.cpp commit and some
  active CPU frequencies and temperatures were not logged. For future series record
  `rustc -Vv`, `cargo --version`, the built binary SHA-256 and size, the model SHA-256, and
  `ollama ps` or the server log with each machine's environment notes.
