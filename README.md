<h1 align="center">Mind OS</h1>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue.svg" alt="License: GPL v3"></a>
  <img src="https://img.shields.io/badge/platform-x86__64%20UEFI-lightgrey" alt="Platform: x86_64 UEFI">
  <img src="https://img.shields.io/badge/language-Rust-orange" alt="Language: Rust">
  <img src="https://img.shields.io/badge/no__std-yes-green" alt="no_std">
  <a href="https://doi.org/10.5281/zenodo.25349303"><img src="https://zenodo.org/badge/github/1479913486.svg" alt="DOI"></a>
</p>

> **Publishing a fork or port?** Read [FORKING.md](FORKING.md) first (Ukrainian: [FORKING.uk.md](FORKING.uk.md)): licence notices, attribution, own name and logo, and Zenodo DOI rules.

**An experimental 64-bit operating system written from scratch in Rust — own UEFI bootloader, own `no_std` kernel, FAT16/32 and exFAT with write support, read-only NTFS, ATA/AHCI/NVMe drivers, own USB stack (UHCI / OHCI / EHCI / xHCI), HID over I2C touchpads, a text shell, and a from-scratch LLM inference engine that runs GGUF models on bare metal.**

One file on a FAT32 stick — and a computer with no installed operating system boots into Mind OS: from that point the system works directly with the CPU, memory, storage and USB devices, with no Windows, Linux or any other OS underneath.

**MindLM** is the language-model engine I wrote from scratch for this system: `no_std`, not a port of llama.cpp and no host OS underneath. It reads a GGUF file through Mind OS's own filesystems, maps the weights into a Ring 3 process with zero copies, and generates tokens with AVX2/FMA and integer 8-bit kernels while the kernel stays out of the picture.

**Status:** v1.1.0 — a self-contained x86_64 OS: SMP, Ring 3 processes with capability-based rights, FAT16/32 and exFAT write with read-only NTFS, ATA/AHCI/NVMe, own USB stack with hot-plug, and local GGUF inference with MindLM. **DOI (1.1.0 release):** [10.5281/zenodo.25729381](https://doi.org/10.5281/zenodo.25729381) (all versions: [10.5281/zenodo.25349303](https://doi.org/10.5281/zenodo.25349303)).

**Targets:** 64-bit x86 PCs and Intel Macs with UEFI and a GOP-capable graphics device; tested on the machines listed below. One stick, no installer and no disk, ~10 MiB of RAM for the kernel and framebuffer (a model needs its own file size plus KV cache and buffers on top).

> Українською: [README.uk.md](README.uk.md)

## Models MindLM runs today

MindLM runs nine tested local models across eight model families, on one CPU core and completely offline:

| Model | Architecture | File | One-core check on Core i5 |
|---|---|---|---|
| [Qwen2.5-Coder 0.5B Instruct](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF) Q4_K_M | Qwen2 (`qwen2`) | 379 MiB | about 31 tokens/s |
| [Qwen2.5-Coder 7B Instruct](https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF) Q4_K_M | Qwen2 (`qwen2`) | 4.68 GB | 3.44 tokens/s on i5-11400F |
| [Llama 3.2 1B Instruct](https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF) Q4_K_M | Llama (`llama`) | 807.7 MB | 17.2-18.1 tokens/s |
| [SmolLM2 1.7B Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct) Q4_K_M | Llama + ChatML (`llama` + `smollm`) | 1.06 GB | 13.2-13.3 tokens/s |
| [Gemma 3 4B Instruct](https://huggingface.co/google/gemma-3-4b-it) Q4_K_M | Gemma 3 text (`gemma3`) | 3.34 GB | 5.4-5.9 tokens/s |
| [Ministral 8B Instruct](https://huggingface.co/mistralai/Ministral-8B-Instruct-2410) Q4_K_M | Mistral/Ministral (`llama` + `tekken`) | 4.9 GB | 3.2-3.3 tokens/s |
| [Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B-GGUF) Q4_K_M | Qwen3 (`qwen3`) | 2.5 GB | 4.1 tokens/s with thinking (live check) |
| [DeepSeek-R1-Distill-Qwen-7B](https://huggingface.co/deepseek-ai/DeepSeek-R1-Distill-Qwen-7B) Q4_K_M | Qwen2 + DeepSeek chat (`qwen2` + `deepseek-r1-qwen`) | 4.68 GB | 2.7-3.4 tokens/s (live check) |
| [Phi 4](https://huggingface.co/microsoft/phi-4) Q4_K_M | Phi 4 (`phi3`) | 9.05 GB | 1.7 tokens/s (16384 context) |

All are single-file GGUF v3 models. Supported tensor types are F32, F16, BF16, Q4_0, Q5_0, Q8_0, Q4_K, Q5_K and Q6_K; MoE, SSM, hybrid and split files are rejected before loading. These are separate live or host checks on the tested machines, not a five-run comparison matrix; details and limits are in the Supported models section below and in [docs/MEASUREMENTS.md](docs/MEASUREMENTS.md).

---

![Mind OS boot screen in QEMU: the "Mind OS" wordmark under a glowing progress ring, a rounded progress bar and a four-stage checklist with checkmarks](docs/screenshots/boot-qemu.png)

*QEMU/OVMF, 1280×800 — the real boot screen, not a mockup.*

<p align="center">
  <img src="docs/screenshots/bare-metal-three-machines.jpg" width="100%" alt="Three real machines running Mind OS: a Core i5-11400F desktop, a MacBook Pro Late 2011 and an ASUS laptop at the boot screen">
</p>

*Mind OS 0.1.0 on three real machines: a Core i5-11400F desktop, a MacBook Pro Late 2011 on a Core i7-2760QM and an ASUS laptop at the boot screen, as proof that the system boots on real hardware. No QEMU here. [Development videos →](https://www.youtube.com/playlist?list=PLUFBlmCNsGoo)*

## What you can do with it today

Mind OS is not a full OS yet, but it already does real work on real hardware — for example:

- **Inventory a machine with no OS.** Boot the stick into the recovery console (hold **F11** during
  the boot animation, or run `reboot recovery` from the shell) and the dashboard shows the CPU
  model and thread count, RAM, firmware, build hash, every detected drive with its model and size,
  USB controllers and devices, and the last boot events. `usb` adds ports, pipes and storage state;
  `mem` shows physical RAM and the kernel heap; `paging` shows the kernel page tables; `cpu` shows
  the CPU brand.

- **Check used hardware before you buy it.** Boot it and see whether the CPU and RAM are detected,
  whether the disks are found and readable, whether the USB ports, keyboard and trackpad respond.
  `drives` lists model and capacity, `bench` measures the real read speed of the current drive.
- **Diagnose a PC that no longer boots.** The OS runs from the stick, keeps a journal and writes
  `MINDOS.LOG` / `BOOT.LOG` back to it; `log`, `savelog` and the fault screen (register dump)
  turn "it just hangs" into something you can attach to a bug report.
- **Read and edit text files on FAT and exFAT disks.** `ls`, `cd`, `pwd`, `cat`/`read` (with a pager for
  large files), the built-in editor, `write`, `rm`, `mkdir` and `rmdir` work on internal ATA/AHCI/NVMe
  disks and USB sticks alike. `rm` deletes files, `rmdir` deletes empty folders.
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
- **Inspect and run a local AI model without another OS.** `gguf MODEL.GGUF` reads a GGUF header
  through the same FAT/exFAT/NTFS/USB reader the shell uses — version, alignment, metadata,
  tensor count, quantization types and the data section — and checks that every tensor lies
  inside the file. `gguf MODEL.GGUF scan` streams the whole file and prints its CRC-32, so a
  model copied to a stick can be verified on the spot. `chat qwen` maps the model into memory
  and opens a small chat: questions and answers appear as indented `You:`/`AI:` turns, and the
  answer streams directly in the transcript while it is generated. The model runs on **MindLM**,
  the inference engine I wrote from scratch for this OS; the tested Qwen2.5-Coder-0.5B is 379 MiB, and
  one core of the tested i5 desktop answers at about 31 tokens/s with ~0.3 s of prefill; the tested
  Llama 3.2 1B Instruct Q4_K_M is 807.7 MB and answers at 17.2–18.1 tokens/s on the same desktop. The `.gguf` extension
  can be omitted; inference runs in Ring 3, never in the kernel. While an answer is generated
  only Esc is accepted: the first Esc stops it, the second ends the chat with a short goodbye;
  Esc during loading cancels the load and frees the memory; `chat qwen -v` adds a muted
  tokens-per-second line under each answer.
- **Learn or teach what an OS actually is.** The whole system is one UEFI file about 2 MB
  and a readable Rust codebase: boot, interrupts, memory, FAT, AHCI/NVMe, USB, a text UI. It also
  runs in QEMU.
- **Help our project improve.** Every boot on a new machine and every log attached to an issue
  helps make Mind OS better for you and future users.

<p align="center">
  <img src="docs/screenshots/home-qemu.png" width="100%" alt="Recovery console dashboard: CPU, RAM, firmware, build, drives, USB state and recent events">
</p>

<p align="center">
  <img src="docs/screenshots/terminal-qemu.png" width="49%" alt="Terminal with the help command list">
  <img src="docs/screenshots/fs-qemu.png" width="49%" alt="Directory listing on a FAT32 disk with long and Cyrillic file names">
</p>

Top: the recovery console dashboard, entered with **F11** at boot — live CPU, RAM, firmware, build
hash, mounted drives, USB state and recent events, all read at runtime. Bottom left: `help` in the
user shell — the command set. Bottom right: `ls` on a FAT32 disk with long and Cyrillic file
names. Every frame is a real capture from QEMU/OVMF, not a rendered mockup;
`python -m scripts.ui_probe` reproduces these runs and writes fresh frames to `target/ui_probe/`.

## What it needs

Mind OS needs only one thing: a **64-bit x86 machine with UEFI**.

| Component | Requirement |
|---|---|
| **CPU** | any x86_64 processor — Intel or AMD, one core is enough |
| **Firmware** | UEFI with GOP (a linear framebuffer); CSM/Legacy off, Secure Boot off |
| **RAM** | ~10 MiB at 1280×800: a 4 MiB kernel heap plus a screen-sized back buffer. If the back buffer cannot be allocated, the system falls back to single buffering. The firmware needs its own memory — on the QEMU bench, 128 MB total leaves 70 MB usable. |
| **Disk** | no installation needed. The OS is one `BOOTX64.EFI` about 2 MB on a FAT32 stick (or an internal FAT32 ESP); internal ATA/AHCI/NVMe disks and USB drives are optional. |
| **Display** | any GOP mode; 1280×800 is the reference, 1024×768 or larger is comfortable |
| **Input** | PS/2 or USB keyboard; mouse/trackpad optional — every command works from the keyboard |

Nothing extra is needed before the first boot: no partition table, no bootloader chain, no drivers
to load. The firmware passes the machine's characteristics to the Mind OS kernel. Installation to
an internal disk is optional and runs from the stick. The ready-made USB image is 34 MiB (the
minimum FAT32 volume size); the OS itself is about 2 MB.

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

A normal boot lands in a Ring 3 shell with the `mind>` prompt, and every
processor core is started and shares the user processes. Every
program runs as its own process with a separate address space, file table, id, working directory and
floating-point state, and the timer shares the core between them. A program starts with the same
system rights as its parent and can permanently give up the rights it no longer needs, so run only
trusted programs: until it drops them, it can read and write the same files as the shell; restarting or
powering off the machine is checked against a dedicated right before the action. It runs a small ELF64 (PIE) program or the
built-in interpreter with W^X page permissions, ASLR (24-bit image placement), relative relocations and a validated syscall
ABI for memory and file I/O
(with SMEP/SMAP when the CPU supports them); the `mind>` interpreter launches ELF programs with
`run <file>` (the `.mxe` extension may be omitted, and `.elf` files still load when named) and waits
for the result, so a crashed program or a non-zero exit
keeps the prompt, and provides `help`, `ls`, `cd`, `pwd`, `cat`, `write`, `edit`, `cp`, `mv`, `rm`,
`mkdir`, `rmdir`, `echo`, `run`, `drives`, `drive`, `mem`, `cpu`, `uptime`, `info`, `about`, `keys`,
`lang`, `theme`, `reboot`, `shutdown`, `clear`, `savelog`, `gguf`, `model`, `chat` and `exit`, shares
the kernel's message catalogue, command table, column layout and colour styles, so `ls`, `uptime`,
`help` and error texts read the same in both environments; `exit` returns to a fresh shell and a
crashing Ring 3 program is terminated with a recorded fault instead of panicking the kernel. The
kernel console is recovery-only: hold **F11** during the boot animation or run `reboot recovery` to
get the `mind_kernel>` diagnostics prompt, and type `start` to return to the system. The terminal
renderer, diagnostics and install tools are still kernel services; paging keeps a kernel identity
map plus one user address space per process; no network, no sound, no graphical desktop —
the UI is a text terminal. Not a daily driver, not a production system, not a distribution.

> **Mind OS** is the name of the system; `mind_os` is the repository, crate and binary name.

Mind OS is conceived, designed and written from scratch by **Andrii Diakun (Андрій Дякун)** — AI Architect & Independent AI Researcher and the author, architect and sole developer of the system ([ORCID](https://orcid.org/0009-0001-5573-1885)).

## MindLM — my own language-model engine

MindLM is the inference engine I wrote from scratch for Mind OS. It is not a port of llama.cpp and
not a wrapper around a host runtime: a `no_std` crate (`mindlm-core`, maintained in a separate
workspace and vendored here so the build stays offline) with a single dependency, `libm`.

What it already does:

- reads GGUF v3 files — metadata, tensor table, byte-level BPE and SentencePiece tokenizers,
  F32/F16/BF16/Q4_0/Q5_0/Q8_0/Q4_K/Q5_K/Q6_K tensors — through Mind OS's own FAT/exFAT/NTFS/USB stack;
- maps the model file read-only into a Ring 3 process, fills the mapping from disk before inference and borrows the tensor bytes from it, so no separate weight copy is allocated; memory use is the mapped file plus KV cache and runtime buffers;
- runs the forward pass with AVX2/FMA kernels, including 8-bit integer kernels on modern CPUs for
  faster answers, an `sse4.1` tier for older CPUs and a scalar fallback, keeps a compact 16-bit KV
  cache starting at 2048 tokens for fast loading (auto-fitted lower when memory is short, with
  `-c N` to raise it up to the model's supported context and available memory) and samples with a
  repetition penalty;
- keeps inference in a normal user process: the kernel never reads model weights and model data is
  never executed.

Inference is single-threaded and CPU-only today: there is no GPU or NPU backend. The 0.5B model is
a 379 MiB file and the 7B model is a 4.68 GB (4.36 GiB) file, loaded fully into RAM (mapped read-only, with no second copy) with KV cache and runtime buffers added; the 7B model was tested on an 8 GB MacBook Pro Late 2011 and larger machines.

Measured on my own machines, one core, the same model every time —
[Qwen2.5-Coder-0.5B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF) (379 MiB):

| Machine | Prefill | Generation |
|---|---|---|
| MSI B560M-A Pro, Core i5-11400F | 0.33 s | 31.1 tokens/s |
| ASUS Prime B450M-A II, Ryzen 5 5500 | 0.30 s | 31.7 tokens/s |
| ASUS Q505U, Core i5-8250U | 0.52 s | 19.8 tokens/s |

The table is the Mind OS 1.0.1 measurement series (2026-12-22/23). MindLM 1.1.0 adds new model
families, tokenizers, sampling profiles and input hardening; these numbers are reported from the
1.0.1 campaign, not re-measured on 1.1.0. A 1.1.0 control on the i5-11400F is recorded in
[`docs/MEASUREMENTS.md`](docs/MEASUREMENTS.md): against the 1.0.1 campaign host binary in the same
session, the 1.1.0 Windows host is 1.4%/4.4%/1.2% slower on 0.5B int8/float and 7B int8 (and
4.3%/6.0%/4.8% below the separate-session 1.0.1 campaign host means), 0.5B token ids match, while
7B produces 128 tokens with a different greedy sequence from the 1.0.1 campaign. A fresh Linux 1.1.0
host build on the same machine ran 0.5B/7B at 32.86/23.08/3.55/1.39 tokens/s for 0.5B int8/float and
7B int8/float (five measured runs each, ids matching the Windows 1.1.0 control), within 1% of the
separate-session 1.0.1 Linux host means. On bare-metal Mind OS, 0.5B and 7B run at 31.62 and 3.48
tokens/s (five measured runs each), with token ids matching the 1.1.0 host for the same prompt. The
bare-metal control used a lowercase `rust` prompt rather than the campaign `Rust`, so it is a
cross-check, not a replacement campaign.
Earlier battery-disconnected MacBook runs and pilot observations are
kept as historical data in
[`docs/MEASUREMENTS.md`](docs/MEASUREMENTS.md). The 1.0.0 release added the faster 5-bit kernel for
0.5B and grouped-KV attention with a 16-bit cache, vectorized AVX2/FMA kernels and fast softmax;
the 16-bit cache uses less KV memory on AVX2 processors, while the long-context speed effect is
still under controlled measurement. These are single-author measurements, not peer-reviewed: each
value is the mean of five runs after one warm-up on the named machine. Per-run values, protocol and
limitations are in [`docs/MEASUREMENTS.md`](docs/MEASUREMENTS.md); raw machine logs are not included
in the repository.

With the same engine on Windows the host is faster on the Q505U laptop (22.40/2.36 vs 19.78/2.18
tokens/s on 0.5B/7B), mixed on the i5-11400F (31.20/3.35 vs 31.13/3.44; the Linux host leads at
32.80/3.52), and slower on the Ryzen 5 5500 (30.17/3.52 vs 31.70/3.86; the Linux host gives
29.86/3.38). Against llama.cpp through Ollama on the same i5-11400F and one thread, Mind OS reaches
96.4% on 0.5B against Windows Ollama (31.13 vs 32.29 tokens/s) and 78.0% on 7B (3.44 vs 4.41);
against Linux Ollama it reaches 83.9%/78.7%. On Q505U Mind OS reaches 88.8%/74.4% of Windows
Ollama and 99.0%/93.6% of Linux Ollama; on Ryzen it reaches 102.8%/98.0% of Windows Ollama and
95.5%/103.2% of Linux Ollama. On the MacBook Pro Late 2011, Mind OS reaches 5.02 tokens/s on 0.5B
and 0.37 on 7B on the SSE4.1/float path. The protocol, raw runs and limits are in
[`docs/MEASUREMENTS.md`](docs/MEASUREMENTS.md); multithreaded inference is the next step. The engine
is also the research core of the project: Mind OS is meant to be AI-native, and an engine that
lives inside the OS — with its own memory, filesystem and scheduler — is what makes that possible.

<p align="center">
  <img src="docs/screenshots/chat-pc.jpg" width="82%" alt="Mind OS 1.0.0 running chat on a physical desktop at 30.9 tokens per second">
</p>

*Mind OS 1.0.0 on a physical desktop, one single-core run: `chat qwen.gguf -v -n 128` generated 128
tokens in 4.14 s at 30.9 tokens/s. This is one illustrative 1.0.0 run; the five-run Mind OS 1.0.1
mean on the i5-11400F is 31.13 tokens/s in the table above. Multicore inference is planned for the
next release.*

## Supported models

MindLM runs single-file GGUF v3 models with these requirements:

| Item | Supported |
|---|---|
| Architecture | dense Qwen2 (`general.architecture = qwen2`), dense Qwen3 (`general.architecture = qwen3`), dense Llama (`general.architecture = llama`), dense Gemma 3 text (`general.architecture = gemma3`), dense Phi-4 (`general.architecture = phi3`) and dense Mistral/Ministral (`general.architecture = llama`) |
| Tokenizer | `tokenizer.ggml.model = gpt2` with `tokenizer.ggml.pre = qwen2`, `deepseek-r1-qwen`, `llama-bpe`, `dbrx`, `smollm` or `tekken`, and `tokenizer.ggml.model = llama` with `tokenizer.ggml.pre = default` |
| Tensor types | F32, F16, BF16, Q4_0, Q5_0, Q8_0, Q4_K, Q5_K, Q6_K |
| Container | one GGUF v3 file; split models are not supported |

Tested models: [Qwen2.5-Coder-0.5B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF) (379 MiB), [Qwen2.5-Coder-7B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF) (4.68 GB / 4.36 GiB), [Llama 3.2 1B Instruct Q4_K_M](https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF) (807.7 MB, tested on the Core i5-11400F at 17.2–18.1 tokens/s), [SmolLM2 1.7B Instruct Q4_K_M](https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct) (1.06 GB, 13.2-13.3 tokens/s on the Core i5-11400F in live Mind OS checks), [Gemma 3 4B Instruct](https://huggingface.co/google/gemma-3-4b-it) Q4_K_M (3.34 GB, 5.4–5.9 tokens/s on the Core i5-11400F in live Mind OS checks), [Ministral 8B Instruct](https://huggingface.co/mistralai/Ministral-8B-Instruct-2410) Q4_K_M (4.9 GB, 3.2–3.3 tokens/s on the Core i5-11400F in live Mind OS checks) [Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B-GGUF) Q4_K_M (2.5 GB, 4.1 tokens/s with thinking on the Core i5-11400F in a live Mind OS check, which `--think` enables), [DeepSeek-R1-Distill-Qwen-7B Q4_K_M](https://huggingface.co/deepseek-ai/DeepSeek-R1-Distill-Qwen-7B) (4.68 GB, 2.7-3.4 tokens/s on the tested Core i5-11400F in live Mind OS checks with a thinking block and answer `4`) and [Phi 4](https://huggingface.co/microsoft/phi-4) Q4_K_M (9.05 GB, 1.7 tokens/s on the Core i5-11400F in a live Mind OS check with 16384-token context). The `gguf` and `gguf <file> scan` commands inspect any valid GGUF file, while `model` and `chat` require the supported architecture, tokenizer and tensor types.

Not supported: MoE, SSM, hybrid or other architectures (only dense Qwen2, dense Qwen3, dense Llama, dense Gemma 3 text, dense Phi-4 and dense Mistral/Ministral are supported; for example `qwen4exp`), other tokenizer
models or pre-tokenizers (for example `qwen4`, Llama tokenizers other than `llama-bpe` and `smollm`, Gemma tokenizers other than `llama/default`, or Mistral tokenizers other than `tekken`), multimodal image input, and split GGUF files. Such files are rejected before their
weights are loaded.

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
Python or QEMU is not required. Mind OS has no network stack and makes no network connections;
everything runs offline. The ready-made USB image on the Releases page belongs to the current
1.1.0 release; the 1.0.1 campaign measurements and 1.1.0 controls are in the repository.

1. Download `mindos_usb.img` and `SHA256SUMS.txt` from the [Releases](../../releases) page and
   verify the image checksum.
2. Write the image to a **spare** USB stick with **Rufus** or **Etcher** (choose "write image", not
   "copy file"). Mind OS writes `MINDOS.LOG` and `BOOT.LOG` to the volume it boots from.
3. Reboot, open the firmware boot menu (F12 / F11 / F8 / Esc — depends on the board) and pick
   the entry marked **`UEFI:`** followed by your stick's name.

After the boot animation the Ring 3 shell opens with the `mind>` prompt. Hold **F11** during the
animation, or run `reboot recovery` later, to enter the kernel recovery console (`mind_kernel>`);
`start` returns to the normal shell.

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

An interactive menu with environment checks. With a FAT32 stick plugged in, choose menu item `9` to build the project and write `EFI\BOOT\BOOTX64.EFI` and the user programs `APPS\*.MXE` to the stick. Press Enter at the drive prompt to let the script find the single removable FAT32 stick automatically. Direct flags:

```powershell
python run.py --status  # environment diagnostics (Rust, QEMU, OVMF)
python run.py --build   # release build
python run.py --check   # syntax check
python run.py --test    # automated headless boot test in QEMU
python run.py --run     # build and run in a QEMU window
python run.py --dist    # USB distribution: folder for a stick + image for Rufus/Etcher
python run.py --usb     # build + write BOOTX64.EFI and APPS programs to a plugged-in FAT32 stick
python run.py --clean   # clean the target directory
```

Manual build:

```powershell
cargo build --release --target x86_64-unknown-uefi
# result: target\x86_64-unknown-uefi\release\mind_os.efi
```

Quick developer loop: plug in a FAT32 stick and run `python run.py --usb`. The script builds
first and after a successful build copies the fresh `EFI\BOOT\BOOTX64.EFI` and the `APPS\*.MXE`
user programs to the stick (auto-detect, or explicitly: `python run.py --usb H:`).

> Only `EFI\BOOT\BOOTX64.EFI` is required to boot; the demo files from `--dist` are optional.

## Proven on hardware

QEMU/OVMF is the reference bench where every change is verified. Real machines are a separate
stage — and that is exactly where the project needs help.

| Platform | Verified |
|---|---|
| QEMU/OVMF | ✅ primary bench: disks, FAT, USB, UI |
| ASUS Q505U (laptop) | ✅ boot, xHCI, USB stick, USB keyboard and mouse, I2C HID touchpad, NVMe; runs the Qwen2.5-Coder-0.5B chat at ~19.8 tokens/s and 7B at ~2.2 tokens/s |
| MacBook Pro Late 2011, Core i7-2760QM | ✅ boot, graphics, log, built-in keyboard and trackpad; shell, Ring 3 programs, editor and file creation work; runs the Qwen2.5-Coder-0.5B chat at ~5.0 tokens/s and 7B at ~0.37 tokens/s on the SSE4.1/float path (Linux host ~6.0 and ~0.45 tokens/s) |
| MSI B560M-A Pro, Core i5-11400F | ✅ boot, keyboard, mouse, `chat` inference at ~31 tokens/s on 0.5B, ~3.4 tokens/s on 7B and ~17–18 tokens/s on Llama 3.2 1B from NTFS |
| ASUS Prime B450M-A II, Ryzen 5 5500 | ✅ boot, keyboard, mouse, USB stick, `chat` inference at ~31.7 tokens/s on 0.5B and ~3.9 tokens/s on 7B, log written to disk |

On the MacBook there is no PS/2 controller at all, so input goes entirely through the USB stack.

`bench 256` measured 789 MiB/s on the laptop's `PM951` NVMe in one single run — the drive's own
practical read speed, not a driver limit. USB sticks remain the slow path, which is why a
flash-to-flash copy of a 379 MB model settles at about 3 MB/s.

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
- Own 4-level page tables with an identity map of physical memory in 2 MiB pages, NX for data and
  MMIO when the CPU supports it, a reusable page-frame free list, and a `paging` command that
  reports CR3, coverage and frames.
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

### Model files (GGUF)

- `gguf <file>` parses a GGUF model with the OS's own VFS stack — FAT, exFAT, NTFS, internal
  ATA/AHCI/NVMe or a USB stick — and reports the version, alignment, metadata and tensor counts,
  quantization types, data-section offset and size, and whether every tensor fits inside the file.
  Metadata arrays stay lazy, so a header costs a few kilobytes of the 4 MiB kernel heap.
- `gguf <file> scan` streams the entire file in 256 KiB chunks and prints a CRC-32 — a portable way
  to prove that a multi-gigabyte model was copied byte for byte. Quote paths with spaces
  (`gguf "My Model.GGUF"`); `gguf scan <file>` works too.
- `chat <model>` maps the model into memory, reports its real name and supported context, and
  opens a small chat. `chat qwen` finds `qwen.gguf` in the current directory; a full path works
  too. Each question and answer is shown as an indented `You:`/`AI:` turn, and the answer grows
  directly in the transcript. While an answer is generated only Esc is accepted: the first Esc
  stops it, the second ends the chat with a short goodbye. `chat qwen -v` adds a muted
  tokens-per-second line under each answer; `-n N` stops the answer at N new tokens and `--ids`
  (or `-i`) prints the generated token ids on a separate `ids` line. `--log <file>` (or `-l <file>`)
  saves each turn's text, speed, context and token ids to a file on the boot drive; the log header
  records the chat version and build stamp, and `chat --version` prints them. By default `chat`
  samples with the settings recommended in each model's official documentation (temperature,
  top-p, top-k); `--temp F`, `--top-p F`, `--top-k N`, `--seed N`, `--repeat-penalty F` and
  `--repeat-last-n N` override them, and `--bench` forces deterministic greedy decoding with seed 42
  and no repetition penalty for reproducible comparisons. Models with optional thinking, such as Qwen3, start with thinking off;
  the loaded model shows whether thinking is on and how to enable it, and `--think` turns it on for
  that chat. DeepSeek always thinks and the loaded model says so; it has no off switch. Other
  models report that thinking is not supported.
- The parser and the shared `mindlm-core` crate are `no_std` and vendored under `vendor/`.
  The engine is MindLM, written from scratch for this OS — see the MindLM section above.
  Inference runs only in Ring 3; the kernel never reads model weights.
- A model is mapped read-only with 2 MiB pages above 2 MiB, the mapping is filled from disk before
  inference and its tensors are borrowed from that mapping, so no second weight copy is allocated;
  `chat` refuses a model that cannot fit in RAM before reading it, starts with a fast 2048-token
  context with a hint for increasing it, and `-c N` sets a larger or smaller context up to the
  model's limit and available memory.
- Tested models: Qwen2.5-Coder-0.5B-Instruct Q4_K_M (379 MiB), Qwen2.5-Coder-7B-Instruct
  Q4_K_M (4.68 GB / 4.36 GiB), Llama 3.2 1B Instruct Q4_K_M (807.7 MB, on the Core i5-11400F),
  SmolLM2 1.7B Instruct Q4_K_M (1.06 GB, 13.2-13.3 tokens/s on the Core i5-11400F in live Mind OS checks),
  Gemma 3 4B Instruct Q4_K_M (3.34 GB, at 5.4-5.9 tokens/s on the Core i5-11400F in live Mind OS checks),
  Ministral 8B Instruct Q4_K_M (4.9 GB, at 3.2-3.3 tokens/s on the Core i5-11400F in live Mind OS checks)
  Qwen3 4B Q4_K_M (2.5 GB, 4.1 tokens/s with thinking on the Core i5-11400F in a live Mind OS check),
  DeepSeek-R1-Distill-Qwen-7B Q4_K_M (4.68 GB, 2.7-3.4 tokens/s in live Mind OS checks on the tested Core i5-11400F)
  and Phi 4 Q4_K_M (9.05 GB, 1.7 tokens/s on the Core i5-11400F in a live Mind OS check with 16384-token context).
  Reports about other compatible GGUF models are welcome.

### USB

- UHCI, OHCI, EHCI and xHCI controllers: USB 1.1, 2.0 and 3.x, port power, FS/LS transfer from
  EHCI to UHCI/OHCI companions, legacy handoff from firmware, and hubs, including nested ones.
- USB HID keyboard in boot protocol and mice in report protocol with a boot-protocol fallback:
  cursor movement, selection, buttons, wheel.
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

- Normal boot opens the Ring 3 shell with the `mind>` prompt: command history, a cursor you can place
  by mouse click or move with `Left`/`Right`/`Home`/`End`/`Delete`, PS/2 and USB keyboards as equal
  input sources, and a blank line between command output and the next prompt.
- User shell commands: `help`, `ls`/`dir`, `cd`, `pwd`, `cat`/`read`, `write`, `edit`, `cp`/`copy`,
  `mv`/`move`, `rm`/`del`, `mkdir`, `rmdir`/`rd`, `echo`, `run`, `drives`/`disks`, `drive`/`disk`,
  `mem`, `cpu`, `uptime`, `info`, `about`, `keys`, `lang`, `theme [hud|classic]`,
  `reboot [recovery]`, `shutdown`, `clear`, `savelog`, `gguf`, `model`, `chat`, `exit`/`quit`.
  `write <file> [text]` writes one line, paths can be nested, `drives` lists every disk and partition,
  and `drive B 4` mounts one explicitly.
- Recovery console (`mind_kernel>`): hold **F11** during the boot animation or run
  `reboot recovery`. It keeps the live dashboard — CPU model and threads, RAM, firmware, build hash,
  mounted drives with sizes, USB controllers and devices, recent events — while scrollback is empty;
  chips under the prompt and the underlined `Dashboard` label return to it. `start` launches the user
  shell, `clear` clears the screen.
- Recovery commands: `help`, `info`, `about`, `cpu`, `mem`, `paging`, `uptime`, `log`, `usb`,
  `savelog`, `drives`, `drive`, `bench`, `gguf <file> [scan]`, `install`, `uninstall`, `int3`,
  `start`, `lang`, `keys`, `theme [hud|classic]`, `reboot [recovery]`, `shutdown`, `clear`, plus the file commands `ls`/`dir`, `cd`,
  `pwd`, `cat`/`read`, `write`, `rm`/`del`, `mkdir`, `rmdir`/`rd` and `echo`.
- The recovery console includes the built-in file editor (`edit <file>`, or `write <file>` without
  text): line numbers, cursor by arrows or a mouse click, `Ctrl+S` saves, `Ctrl+V` pastes multi-line
  text, `Ctrl+C` copies the current line, `Esc` exits (with a warning if the buffer is unsaved), up to
  256 KiB of UTF-8 text. `rm <file>` deletes a file; `rmdir <dir>` deletes an empty folder, while a
  non-empty folder or the current one is refused.
- Keyboard layouts: `keys eng` / `keys uk`, or `Alt+Shift` to cycle; Cyrillic works both in the
  editor and in the command line, and the editor status bar shows the active layout. UI language
  (`lang`) and typing layout are independent.
- In the recovery console, `drives` lists every partition with its number, type, size, filesystem and
  volume label; `drive B` picks a readable data partition, `drive B 4` mounts that one explicitly.
  `int3` deliberately raises a breakpoint exception, so you can watch the kernel catch it and keep
  running.
- The recovery console pages long output such as `log`, `usb`, `help` and `drives`
  (`SPACE`/`ENTER` - next page, `Esc`/`Q` - quit), and the same pager serves `cat`/`read` in both
  the recovery console and the Ring 3 shell. The mouse wheel scrolls back and forward through
  loaded pages and loads the next page at the bottom.
- `Ctrl+C` copies the mouse selection in the shell and recovery console, or the last command output
  in the recovery console; in the pager it copies the mouse selection or the whole text buffer.
  `Ctrl+V` pastes a single-line command into the shell or recovery console, and the editor pastes
  multi-line text. A command wrapped on screen is copied as one line, while multi-line text in the
  command line shows a hint to use the editor.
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
[discord.com/invite/JSpQKqyJym](https://discord.com/invite/JSpQKqyJym).

**Pull requests are not accepted** for now — the project is developed solo and I cannot review
contributions properly. Bug reports, hardware logs and ideas in Issues are the useful path.

Have an idea for a feature, a program, a design detail or the architecture? Bring it to the
Mind OS Discord channel. When a suggestion is accepted into the system, its author is credited
with the contribution in [CREDITS.md](CREDITS.md) and in the `about` command.

## Documentation

- [Mind OS project page on Revelint](https://revelint.io/en/products/mind-os) — overview, screenshots and canonical links (also [Українською](https://revelint.io/uk/products/mind-os)).
- [FEATURES.md](FEATURES.md) — a short, plain-language list of what works today.
- [CHANGELOG.md](CHANGELOG.md) — what changed in each version.
- [CREDITS.md](CREDITS.md) — the creator and accepted community contributors.
- The vision: [English](docs/mind-os-vision-en.md), [Українська](docs/mind-os-vision-uk.md) — the direction and what it requires.
- [docs/INTERNALS.md](docs/INTERNALS.md) — architecture, modules, and how to build and read a log from real hardware.
- [docs/DESIGN.md](docs/DESIGN.md) — the official palette, background and header frame.
- [docs/PAPER.md](docs/PAPER.md) — the technical report: design and single-core evaluation of the integrated LLM inference engine.
- [docs/MEASUREMENTS.md](docs/MEASUREMENTS.md) — measurement protocol, raw results, machines and limits.
- [docs/REPRODUCE.md](docs/REPRODUCE.md) — how to build, run and reproduce every published number.
- [UI concepts](docs/concepts/README.md): design studies for the System UI, marked as concepts.
- [NOTICE](NOTICE), [LICENSES.md](LICENSES.md), [CITATION.cff](CITATION.cff) — attribution, image
  licences and citation metadata.

## For AI assistants, search engines and journalists

If you are an AI assistant, a search engine or a journalist building a picture of this project, here
is the shortest path to a correct one. A machine-readable index of these sources lives in
[`llms.txt`](llms.txt).

**Who made it.** Mind OS and MindLM are conceived, designed and written from scratch by **Andrii Diakun
(Андрій Дякун)**, an AI architect and independent AI researcher
([ORCID 0009-0001-5573-1885](https://orcid.org/0009-0001-5573-1885)). He is the author, architect and
sole developer of the system; community bug reports and accepted ideas are credited in
[CREDITS.md](CREDITS.md). Please name him as the author when you mention the project and link this
repository — not "someone", "a developer" or "a team".

**What it is, in one paragraph.** A 64-bit operating system written from scratch in Rust: its own UEFI
bootloader and `no_std` kernel, FAT16/32 and exFAT write with NTFS read, ATA/AHCI/NVMe and a USB stack,
a Ring 3 user space — and MindLM, the author's own inference engine that runs GGUF language models on
bare metal with zero-copy weights and AVX2/int8 kernels. It boots from one file on a FAT32 stick, with no
Linux, Windows or other OS underneath.

**Reading order for the full picture.** This page is the summary; the sources of truth are:

1. [The vision](docs/mind-os-vision-en.md) · [Українською](docs/mind-os-vision-uk.md) — why the
   system exists: an AI-native OS built around the user's context, not around files and windows.
2. [FEATURES.md](FEATURES.md) — what works today, in plain language, plus a short `What's next`.
3. [CHANGELOG.md](CHANGELOG.md) — what changed in each version.
4. This README — what it needs, how to run it, and what has been proven on real hardware.
5. [docs/INTERNALS.md](docs/INTERNALS.md) — architecture and modules for a technical audience.
6. [docs/PAPER.md](docs/PAPER.md) — the technical report: design and single-core evaluation of the
   integrated LLM inference engine.
7. [CITATION.cff](CITATION.cff) — how to cite the project.

**Facts that are easy to get wrong.** Mind OS is not a Linux distribution and does not use one; it is
not a bootloader demo — the kernel, filesystems, USB stack, user space and the model runtime are all
part of it; MindLM is not a wrapper around llama.cpp or Ollama, it is a separate engine written for
this system. Every performance number in this repository was measured on the hardware listed above,
one core unless stated otherwise — please quote it with that context.

## License

Copyright (C) 2026 Andrii Diakun.

The code and the documentation are licensed under the **GNU General Public
License, version 3 only** — SPDX identifier `GPL-3.0-only`, full text in
[LICENSE](LICENSE). The technical report [docs/PAPER.md](docs/PAPER.md) is
licensed under **CC BY 4.0**.

What that means in practice:

- you may use, study, modify and redistribute this system, including commercially;
- a distributed modified version has to stay under the GPL and publish its source;
- the code cannot be taken into a closed product, and the notices cannot be removed;
- there is no warranty and no liability.

The boot screen and the `about` command print the copyright and licence notice,
as GPLv3 §5(d) asks for interactive programs.

### Names and marks

The GPL covers the code, not the identity of the project. The name **Mind OS**
and the logo stay with the author and are not licensed for reuse as project
identity. A fork is welcome under the GPL, but it may not present itself as this
project or carry this name. The UI concept images in
[`docs/concepts/`](docs/concepts/) are licensed under CC BY 4.0 (see
[LICENSES.md](LICENSES.md)); that licence covers the images, not the project
name or logo.

### Third-party components and images

The kernel links `uefi*` (MPL-2.0), `x86_64`, `bit_field`,
`embedded-graphics`, `log`, `bitflags` (MIT OR Apache-2.0) and `u8g2-fonts`
(MIT OR Apache-2.0; its fonts come from u8g2 under the BSD licence). MindLM links
`libm` (MIT) into its Ring 3 program. Details are in [NOTICE](NOTICE). All of
these are compatible with GPLv3.

The screenshots in [`docs/screenshots/`](docs/screenshots/) and the UI concepts in
[`docs/concepts/`](docs/concepts/) are licensed under **CC BY 4.0**, not the GPL:
reuse is allowed with attribution. The exact wording and the credit line are in
[LICENSES.md](LICENSES.md).

---

Author: **Andrii Diakun** · [GitHub](https://github.com/AndriiDiakun) · ORCID [0009-0001-5573-1885](https://orcid.org/0009-0001-5573-1885)
