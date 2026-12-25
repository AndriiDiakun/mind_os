# Mind OS: an AI-native operating system in Rust with an integrated LLM inference engine

**Design and single-core evaluation of the integrated LLM inference engine**

Andrii Diakun — AI Architect & Independent AI Researcher
ORCID [0009-0001-5573-1885](https://orcid.org/0009-0001-5573-1885)

Technical report, December 2026. Version 1.0.1 (current-version measurements; MindLM unchanged from 1.0.0).
Author technical report; not peer-reviewed.
**Scope note.** "AI-native" in the title names the long-term architectural goal described in the vision; this report evaluates the currently implemented bare-metal system and its LLM inference engine, with measured limits stated in Section 7.
Source code: https://github.com/AndriiDiakun/mind_os
License: this document is licensed under CC BY 4.0; the code is GPL-3.0-only.

## Abstract

Mind OS is a 64-bit operating system written from scratch in Rust. It boots from one UEFI file on a
FAT32 stick, brings up all processor cores, runs Ring 3 processes with capability-based rights, owns
FAT16/32 and exFAT with write support, read-only NTFS, ATA/AHCI/NVMe and a from-scratch USB stack, and
runs large language models inside itself. The model runtime, **MindLM**, is a `no_std` engine written
for this system: GGUF v3, K-quantized tensors, AVX2/FMA kernels with integer 8-bit kernels on AVX2
CPUs, byte-level BPE, zero-copy weights mapped into a Ring 3 process and a reusable activation scratch.

This report answers a narrow question: *what are the measured decode-throughput differences when
LLM inference runs inside a from-scratch OS with no host kernel underneath, compared with the same
engine on a host OS and with a mature runtime on the same CPU?* On Qwen2.5-Coder-0.5B-Instruct
Q4_K_M, one core of a Core i5-11400, Mind OS 1.0.1 generates 31.13 tokens/s, the same engine
reaches 31.20 tokens/s on the Windows host and 32.80 tokens/s on the Linux host, and llama.cpp
through Ollama reaches 32.28 tokens/s on Windows and 37.12 tokens/s on Linux; Mind OS reaches
96.4% of Windows Ollama and 83.9% of Linux Ollama. On the 7B model the figures are 3.44 (Mind OS),
3.35 (Windows host), 3.52 (Linux host), 4.41 (Windows Ollama) and 4.37 (Linux Ollama) tokens/s:
78.0% and 78.6% of Ollama. Across platforms the same-engine host/OS difference is modest and changes
sign: the Windows host is faster on the Q505U laptop (13.2%/8.3% on 0.5B/7B), on the i5-11400 the
Windows host is mixed (-0.2%/+2.7% for Mind OS) while the Linux host leads Mind OS by 5.4%/2.3%,
and Mind OS is faster on the Ryzen 5 5500 against both Windows (31.70/3.86 vs 30.17/3.52) and
Linux (29.86/3.38) hosts. These are observed differences from separate sessions, and several are
comparable to or smaller than the recorded session drift; they are not presented as the cost of an
operating system. Integer kernels give large gains over float on AVX2 hosts: +42.4% and +148.7% on
the i5-11400 Windows host, +43.3% and +152.5% on the i5-11400 Linux host, +39.8% and +150.8% on
Q505U, +46.4% and +184.9% on Ryzen Windows, and +50.5% and +177.0% on Ryzen Linux (0.5B/7B); on the
non-AVX2 MacBook Pro Late 2011 both modes use the SSE4.1/float tier, with measured means differing
by +4.5% (0.5B) and +2.3% (7B) within run noise. The large int8 gains reflect the float kernels
being instruction-bound: a controlled host microbenchmark on identical byte streams raises
streaming throughput by 1.24-2.33× (Q4_K 2.23-2.33×, Q6_K 1.93-2.01×). Threads remain the next
engineering step.

## 1. Introduction

Operating systems are organized around files and windows; AI arrives as an application layered on top.
Mind OS explores the opposite arrangement. The long-term goal is an AI-native system where local
inference is part of the operating system and the primary object is the user's context, not the folder
tree. The vision is public in the repository; this report is strictly about what is implemented and
measured today.

The contribution is not a new inference algorithm. It is an existence proof and an evaluation:

1. a complete vertical — UEFI loader, `no_std` kernel, SMP and Ring 3 user space, filesystems, block
   and USB drivers, and an LLM runtime — implemented in one Rust codebase with no host OS;
2. an end-to-end measurement of the same model on the same CPU, and a protocol that decomposes the
   observed difference into the environment (the same engine on a host) and the engine implementation
   (a mature runtime on the same host);
3. a documented build and measurement procedure: source code, the host measurement harness
   (`vendor/mindlm-host`), a QEMU bench, the recorded protocol, per-run tables and artifact SHA-256
   identifiers, and a citable release; raw machine logs are not included (see Limitations).

Research question: *what are the measured decode-throughput differences when LLM inference runs
inside a from-scratch OS with no host kernel underneath, compared with the same engine on a host OS
and with a mature host runtime on the same CPU?*

## 2. Related work

The idea of running an application together with a minimal OS is old: library operating systems
(Porter et al., ASPLOS 2011) and unikernels (Madhavapeddy et al., ASPLOS 2013) remove the general-purpose
kernel and specialize the system for one workload. Mind OS follows that line but targets an interactive
machine with storage, USB and a user space, and adds a model runtime as a first-class component.

On the inference side, llama.cpp (Gerganov et al.) established GGUF as a practical container and
weight-only quantization as a way to run models on CPUs; 4-bit post-training quantization (GPTQ, AWQ)
made small models usable without a GPU; the Qwen2.5-Coder family (Qwen Team, 2024) provides the tested
0.5B and 7B models. MindLM is not a port of llama.cpp: it shares the file format and the general
transformer structure, and implements its own loader, kernels, memory mapping and sampling inside Mind
OS.

Prior work on running machine-learning workloads in operating systems has mostly targeted host kernels,
GPU/accelerator drivers and serving stacks rather than a from-scratch bare-metal CPU-only kernel; this
report does not claim a systematic survey of that literature. The closest comparison in our evaluation
is a mature user-space runtime (llama.cpp through Ollama) on the same CPU, which isolates the engine
implementation from the environment. Mind OS does not claim a new inference algorithm, a performance
advantage over Linux, or the first specialized operating system for one workload. The contribution is
the implementation of an integrated model runtime in a self-contained bare-metal system and the
empirical study of running it there.

## 3. System design

**Boot and kernel.** The firmware loads a single PE/COFF image; Mind OS initializes its own GDT/IDT,
4-level paging with 2 MiB pages for the identity map, a frame allocator and a kernel heap, and a LAPIC
timer calibrated against the RTC. No BIOS path, no second-stage loader, no Linux kernel underneath.

**SMP and user space.** Every logical CPU is started. Processes run in Ring 3 with separate address
spaces, capability-based rights, W^X, ASLR, KPTI and SMEP/SMAP where available. A timer preempts user
code every 20 ms, and a faulting program is terminated with a recorded fault instead of panicking the
kernel. The interactive shell itself is a Ring 3 program.

**Storage and devices.** FAT16/32 and exFAT are read-write, NTFS is read-only, MBR and GPT are
recognized. ATA PIO, AHCI and NVMe sit behind one block interface, and the USB stack covers UHCI, OHCI,
EHCI and xHCI with hubs, HID input, mass storage and hot-plug. Copies stream in chunks, show progress
and cancel cleanly; a finished write is flushed to the medium where the device supports it.

## 4. MindLM

MindLM is a `no_std` crate with one dependency (`libm`). It parses single-file GGUF v3 metadata and
the tensor table lazily, implements the byte-level BPE tokenizer for the `gpt2`/`qwen2` pair, and
supports dense `qwen2` models with F32/F16/BF16 and Q4_0/Q5_0/Q8_0/Q4_K/Q6_K tensors. MoE, SSM,
hybrid architectures and other tokenizer pre-tokenizers are outside this version's scope. The forward
pass uses AVX2/FMA kernels with integer 8-bit dot kernels on AVX2 CPUs (per-32-block activation
quantization with `maddubs`/`madd`), grouped-KV AVX2/FMA attention and vectorized softmax in the
1.0.0 build, an SSE4.1 tier and a scalar fallback. One reusable prepared-activation buffer is shared
across projections on a token, and prefill uses strided output writes, so the hot loop avoids
per-matmul allocations. The engine keeps a 16-bit KV cache on AVX2 CPUs (32-bit elsewhere) sized
from free memory and samples with a repetition penalty. The integer mode is selected per tensor kind;
the float kernels remain for CPUs without AVX2 and for exact numerical checks.

The integration point that matters for this report is memory. The model file is read through the OS's
own FAT/exFAT/NTFS/USB stack, mapped read-only into the process with 2 MiB pages above 2 MiB, and the
tensor bytes are borrowed from that mapping: a loaded model is dominated by its file size because no
separate weight copy is allocated. Inference runs in a normal Ring 3 process; the kernel never reads
model weights and model data is never executed.

## 5. Evaluation

**Setup.** One core/one thread, the same model file per comparison, the same prompt
(`Write a Rust function that adds two numbers`, 16 prompt tokens in the MindLM/host tokenization),
greedy decoding (temperature 0, seed 42), repetition penalty 1.3 over the last 96 tokens, context 2048
and a cap of 128 new tokens. The models are Qwen2.5-Coder-0.5B-Instruct Q4_K_M (397,808,000 B) and
Qwen2.5-Coder-7B-Instruct Q4_K_M (4,683,074,048 B; 4.68 GB / 4.36 GiB), with SHA-256 recorded in
`docs/MEASUREMENTS.md`. The public GGUF repositories are
`https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF` and
`https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF`; the exact tested files are identified by
their SHA-256, and the upstream revision was not separately logged. Each series has one discarded
warm-up and five measured runs; the table gives the mean of the five and the full raw runs and ranges
are in `docs/MEASUREMENTS.md`. Mind OS and the host use the same `mindlm-core` sources; the host
switches the integer kernels with `MINDOS_LM_INT8=all` (unset gives the float control), and arm C is
Ollama/llama.cpp with server-side prompt caching, configured CPU-only (`num_gpu 0`, `num_thread 1`).
All decode and prefill values below use the current-version series measured on 2026-12-23: Mind OS
1.0.1 builds dated 2026-12-23 (MindLM unchanged from 1.0.0; the two builds differ only in terminal,
pager and chat UI fixes), the `mindlm-host` measurement binary (SHA-256
`487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`, 633,856 B, `backend: avx2`;
source in `vendor/mindlm-host`), Ollama 0.40.25 and the same campaign models. The original 0.1.32
campaign and earlier battery-disconnected MacBook runs are retained only as historical data in
`docs/MEASUREMENTS.md` and are not used in this report. The host microbenchmark in Discussion was
measured on 2026-12-25.

| Machine | Model | A: Mind OS | B: host int8 Win | B: host float Win | C: Ollama Win | B: host int8 Linux | B: host float Linux | C: Ollama Linux |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| MSI B560M-A Pro, Core i5-11400 | 0.5B | 31.13 | 31.20 | 21.91 | 32.28 | 32.80 | 22.89 | 37.12 |
| MSI B560M-A Pro, Core i5-11400 | 7B | 3.44 | 3.35 | 1.35 | 4.41 | 3.52 | 1.39 | 4.37 |
| ASUS Q505U, Core i5-8250U | 0.5B | 19.78 | 22.40 | 16.02 | 22.27 | 19.67 | 13.99 | 19.97 |
| ASUS Q505U, Core i5-8250U | 7B | 2.18 | 2.36 | 0.94 | 2.93 | 1.98 | 0.86 | 2.33 |
| ASUS Prime B450M-A II, Ryzen 5 5500 | 0.5B | 31.70 | 30.17 | 20.60 | 30.84 | 29.86 | 19.84 | 33.20 |
| ASUS Prime B450M-A II, Ryzen 5 5500 | 7B | 3.86 | 3.52 | 1.23 | 3.94 | 3.38 | 1.22 | 3.74 |

All values are decode tokens per second, mean of five measured runs. The 0.5B runs generated 128
tokens on every engine. On 7B, Mind OS and the host stopped at EOS after 126 tokens, while Ollama
generated 128 tokens; the 7B comparison therefore spans slightly different generated lengths (see
Limitations). Percentages and ratios in this report are computed from the recorded per-run speeds
or logged decode times before two-decimal display rounding; recomputing them from the rounded values
in the table can differ slightly.

**Platform notes.** Host and Mind OS ids match on both models (128/128 on 0.5B, 126/126 on 7B) across
all series; int8 and float host runs also produce identical ids. Q505U: Windows 10 Home 22H2 build
19045.6466, Core i5-8250U 1.60/1.80 GHz, 12.0 GB RAM (11.9 usable); Linux Ubuntu 26.04.1 LTS kernel
7.0.0-48, 11 GiB RAM, the shared `mindlm-host` build, external USB 3 root, governor `powersave`, EPP
`performance`, turbo enabled, idle 57°C package and fan 2800 RPM, active 74/83/81/83-87°C for 0.5B
int8/0.5B float/7B int8/7B float. i5-11400: Windows 11 Pro build 26300, 32 GiB RAM, balanced power
scheme; Linux Ubuntu 26.04.1 LTS kernel 7.0.0-48, 31 GiB visible RAM and 4 GiB swap, external USB 3
root, profile `performance`, governor `powersave`, EPP `performance`, `no_turbo=0`, lscpu 72% scaling
(max 4400 MHz, min 800 MHz); active frequency was not logged. Ryzen 5 5500: Windows 11 Pro 26H2 build
26300.10253, 3.60 GHz, 16.0 GB RAM (15.8 usable), NVIDIA GTX 1070 8GB; Linux Ubuntu 26.04.1 LTS
kernel 7.0.0-48, 6 cores / 12 threads, 14 GiB visible RAM and 4 GiB swap, external USB 3 root, power
profile `balanced`, governor `powersave`, EPP `balance_performance`, idle k10temp Tctl 49.8/51.6°C;
active frequency was not logged. Every Ollama request set `num_gpu 0` and `num_thread 1` (see
`docs/REPRODUCE.md`); the saved JSON logs do not echo a separate backend/GPU flag (see Limitations).
Cold loads were 0.89 s (Q505U
Linux 0.5B), 17.48 s (Q505U Linux 7B), 1.58 s (i5 Windows 0.5B), 3.81 s (i5 Windows 7B), 10.326 s
(i5 Linux 0.5B), 142.483 s (i5 Linux 7B), 15.149 s (Ryzen Linux 0.5B), 192.368 s (Ryzen Linux 7B),
1.534 s (Ryzen Windows 0.5B), 4.058 s (Ryzen Windows 7B), 16.463 s (MacBook 0.5B) and 170.290 s
(MacBook 7B); warm requests hit Ollama's prompt cache (0.03-0.09 s on 0.5B, 0.23-0.77 s on 7B).
Windows host temperatures and frequencies were not logged.

**Prefill.** MindLM and the host evaluated a 16-token prompt, while Ollama evaluated a 37-token
templated prompt; the cold prefill times below are reported as recorded and are not normalized to the
same token count (see Limitations). On the i5-11400, 16 prompt tokens take 0.33 s on Mind OS, 0.32 s
on the Windows host and 0.31 s (int8) / 0.51 s (float) on the Linux host for 0.5B; 7B prefill is
4.12-4.15 s on Mind OS, 4.11-4.29 s on Windows, 4.00-4.05 s (int8) / 6.74-7.10 s (float) on Linux.
On Q505U, 0.5B prefill is 0.50-0.56 s on Mind OS and 0.47 s on the host. On Ryzen Windows, 0.5B
prefill is 0.30 s with int8 and 0.58-0.59 s with float, and 7B is 4.12-4.17 s with int8 and
6.95-7.05 s with float; on Ryzen Linux, 0.5B is 0.30-0.31 s with int8 and 0.58-0.67 s with float,
and 7B is 4.16-4.19 s with int8 and 7.18-7.92 s with float; Mind OS on Ryzen is 0.29-0.30 s and
3.67-3.72 s. Ollama 0.40.25 cold prompt eval (37 tokens) is 0.330/2.911 s on i5 Windows, 0.287/2.696 s
on i5 Linux, 0.644/6.784 s on Q505U Linux, 0.711/5.419 s on Q505U Windows, 0.489/3.381 s on Ryzen
Windows and 0.423/4.382 s on Ryzen Linux for 0.5B/7B; on MacBook it is 1.557/16.972 s.

**MacBook Pro Late 2011 validation (battery connected).** On a MacBook Pro A1286 Late 2011 (Core
i7-2760QM @ 2.40 GHz, 4 cores / 8 threads, max 3500 MHz, min 800 MHz, 8 GB DDR3, GOP 1440x900; lscpu
snapshots showed 61% scaling after the 0.5B run and 83% during the 7B int8 run; CPU has AVX but no
AVX2, so the SSE4.1/float tier is used and int8 and float are the same kernel tier; single-threaded
inference), the Linux host gave 6.01 tokens/s on 0.5B int8 (five measured runs 5.91-6.14, prefill
1.79-1.90 s, decode 20.85-21.67 s, 128 tokens) and 5.75 on 0.5B float (five runs 5.21-6.16, prefill
1.79-1.82 s, decode 20.77-24.56 s, 128 tokens), with 128/128 identical ids across all 12 runs. On 7B
it gave 0.45 tokens/s with int8 (five runs 0.45, prefill 18.07-18.43 s, decode 279.02-281.09 s, 126
tokens) and 0.44 with float (five runs 0.38-0.45, prefill 18.26-18.41 s, decode 277.52-335.46 s, 126
tokens), with 126/126 identical ids across all 12 runs. Environment: Ubuntu 26.04.1 LTS, kernel
`7.0.0-48-generic`, Rust/Cargo 1.100.1, 7.2 GiB visible RAM and 4 GiB swap, root on an external USB 3
drive, `backend: sse4.1`, Ollama 0.40.25, power profile `performance`, governor `schedutil`,
`no_turbo=0`, `platform_profile`/EPP unavailable; `power.txt` after the 0.5B run records BAT0
11.90 V, 32.3°C, 491 mA, coretemp package 56°C and fans 2003/2000 RPM; `sensors7b-int.txt` during
the 7B int8 run records fans 4217/4224 RPM, coretemp package 92°C (cores 74-92°C) and BAT0 11.97 V,
32.8°C, 490 mA; active frequency during runs was not logged. Linux Ollama gave 11.95 tokens/s on
0.5B (five runs 11.94-11.97) and 1.35 on 7B (five runs 1.33-1.36, 128 tokens); host int8 is 50.3%
of Ollama on 0.5B and 33.3% on 7B. Mind OS 1.0.1 build of 2026-12-23 (`BOOT.LOG`: i7-2760QM,
8183 MB total / 8026 MB usable RAM, GOP 1440x900 BGR, terminal ready 9689 ms) gave 5.02 tokens/s on
0.5B (seven turns, first discarded, turns 2-6 measured, turn 7 repeats 5.30; five measured
4.81-5.45, prefill 2.20-2.39 s, decode 23.48-26.59 s, 128/128 identical ids) and 0.37 on 7B (six
turns; five measured 0.36-0.38, prefill 23.93-25.69 s, decode 331.77-352.80 s, 126/126 identical
ids); Mind OS reaches 42.0%/27.4% of Ollama and the Linux host int8 is +19.7%/+21.6% above Mind OS
on 0.5B/7B. Earlier battery-disconnected MacBook runs, including the 0.1.32/1.0.0 portability check,
are retained as historical data in `docs/MEASUREMENTS.md` and excluded; the battery-connected series
is about 4x higher throughout.

**Storage.** In single-run `bench` observations (one run per device, no repeated series), `bench 256`
reached 789 MiB/s on a real laptop NVMe (PM951) — the drive's own practical read speed. In QEMU/OVMF
the same drivers reached about 1015 MiB/s on AHCI and 640 MiB/s on NVMe; ATA PIO and USB were limited
by their protocols (about 5.5 and 57 MiB/s in the emulator). A 379 MB flash-to-flash copy took 125 s
(read 56.4 s, write 69.0 s). These are engineering observations recorded in `docs/MEASUREMENTS.md`,
not a repeated benchmark protocol.

**Memory.** The kernel heap is 4 MiB; the kernel plus framebuffer fit in about 10 MiB. Weights are
mapped read-only and borrowed, so no separate weight copy is allocated; memory use is the mapped
model file plus KV cache and runtime buffers. The conversation length is derived from the memory left
after the model is loaded, capped at 2048 tokens. A controlled per-arm memory measurement table was
not part of this campaign; the report therefore evaluates decode throughput and treats memory as a
design property. A full memory comparison remains future work.

**Build and measurement procedure.** Every change is verified in QEMU/OVMF; the bench, the test suite,
the host measurement harness (`vendor/mindlm-host`) and the procedure for each number are documented in
`docs/REPRODUCE.md`, and the measurement protocol, per-run tables, environments and limitations are in
`docs/MEASUREMENTS.md`. Raw machine log files from the campaign are not included in this repository;
the per-run values and artifact SHA-256 identifiers are recorded in `docs/MEASUREMENTS.md`. Boot logs
from real machines are written to the boot volume and can be attached to reports.

## 6. Discussion

### Bare-metal vs host, and the engine

With the same engine and model, the measured difference between Mind OS and the host is modest and
changes sign with the platform. On the Core i5-11400, Mind OS reaches 31.13 vs 31.20 tokens/s on the
Windows host for 0.5B (-0.2%) and 3.44 vs 3.35 for 7B (+2.7%); on the Linux host the same engine
reaches 32.80/3.52, so the Linux host leads Mind OS by 5.4%/2.3%. On the Q505U laptop the Windows host
is faster by 13.2%/8.3% on 0.5B/7B (19.78/2.18 vs 22.40/2.36), while Mind OS is +0.6%/+10.1% against
the Linux host. On the Ryzen 5 5500 Mind OS is faster against both the Windows host (+5.1%/+9.7%,
31.70/3.86 vs 30.17/3.52) and the Linux host (+6.2%/+14.2%, 29.86/3.38). This is not a measurement of
operating-system kernel overhead: memory allocation, page mapping (Mind OS maps the model with 2 MiB
pages while the host reads into a heap buffer), compiler flags, ABI, timing method, CPU frequency and
background load can differ even between A and B. The measured differences are also comparable to or
smaller than the recorded session drift on some machines (for example host int8 0.5B moved from
28.23 to 30.10 tokens/s, +6.6%, between sessions), and host and Mind OS runs were not interleaved.
We therefore speak of measured performance differences between bare-metal and host-based execution of
the same inference engine, not of a measured OS cost. The environment difference is smaller than the
engine-level differences discussed below, and it does not have a universal sign. Host-OS gaps are not
decomposed: the Q505U Windows host is +13.9%/+18.9% above the Linux host on int8 (22.40 vs 19.67,
2.36 vs 1.98), the Ryzen Windows host is +1.0%/+4.1% above Linux (30.17 vs 29.86, 3.52 vs 3.38), and
on the i5-11400 the Linux host is +5.1% above Windows int8 on both models (32.80 vs 31.20, 3.52 vs
3.35); sessions differ.

Against llama.cpp through Ollama, Mind OS reaches 96.4% on the i5-11400 0.5B against Windows Ollama
(31.13 vs 32.28 tokens/s) and 83.9% against Linux Ollama (31.13 vs 37.12); on 7B it reaches 78.0%
(3.44 vs 4.41) and 78.6% (3.44 vs 4.37). The same source on the host reaches 96.7%/76.0% of Windows
Ollama and 88.4%/80.5% of Linux Ollama on the i5-11400. On Q505U, Mind OS 1.0.1 A reaches
99.0%/93.6% of Linux Ollama (19.78/2.18 vs 19.97/2.33) and 88.8%/74.4% of Windows Ollama (22.27/2.93);
the Windows host reaches 100.6%/80.4% and the Linux host 98.5%/85.0%. On Ryzen 5 5500, Mind OS reaches
102.8%/98.0% of Windows Ollama (30.84/3.94) and 95.5%/103.2% of Linux Ollama (33.20/3.74), while host
int8 reaches 97.8%/89.3% and 89.9%/90.4%. On the MacBook Pro Late 2011, the Linux host reaches 50.3%
of Ollama on 0.5B (6.01 vs 11.95) and 33.3% on 7B (0.45 vs 1.35). MindLM does not yet reach parity
with the mature runtime on the i5-11400; on the Q505U Windows 0.5B host run it matches Ollama within
measurement noise, and on the Ryzen 5 5500 Mind OS is within 4.5% of Linux Ollama on 0.5B and exceeds
it on 7B in this session. On 7B, Ollama generated 128 tokens while MindLM stopped at EOS after 126,
so the 7B rates span slightly different lengths.

### Kernel design and bottleneck analysis

The float AVX2 path dequantized each block to f32 and ran 8-wide FMA. In an earlier host pilot (not
part of the current table), removing the Q5_0 to Q8_0 load-time repack cut the memory traffic of the
Q5_0 tensors by about half but changed decode speed from 23.54 to 23.98 tokens/s (+1.9%), far below
the traffic reduction; the data pointed to instruction throughput rather than memory bandwidth. The
integer implementation replaced those kernels with 8-bit dot products (`maddubs`/`madd`, 32 weights
per instruction pair) and per-32-block activation quantization. On the i5-11400 Windows host, 0.5B
decode rose from 21.91 (float control) to 31.20 tokens/s (+42.4%) with 128/128 identical ids; 7B
int8 rose from 1.35 to 3.35 tokens/s (2.49×, 126/126 identical ids). On the i5-11400 Linux host,
0.5B rose from 22.89 to 32.80 (+43.3%) and 7B from 1.39 to 3.52 (2.53×, +152.5%), with identical
ids across 12 runs on each model. On Q505U, 0.5B rose from 16.02 to 22.40 (+39.8%) and 7B from 0.94
to 2.36 (2.51×). On Ryzen Windows, 0.5B rose from 20.60 to 30.17 (+46.4%) and 7B from 1.23 to 3.52
(2.85×, +184.9%); on Ryzen Linux, 0.5B rose from 19.84 to 29.86 (+50.5%) and 7B from 1.22 to 3.38
(2.77×, +177.0%), with 128/128 and 126/126 identical ids on both hosts. On the non-AVX2 MacBook Pro
Late 2011, int8 and float use the same SSE4.1/float tier; measured means differ by +4.5% (0.5B) and
+2.3% (7B) within run noise. The larger gain on 7B, whose tensors are almost all Q4_K/Q6_K, is
consistent with the instruction-bound explanation. A controlled host microbenchmark on the
i5-11400 measured float and int8 AVX2 kernels on identical 128 MiB weight streams: int8 raised
streaming throughput from 4.76-14.14 GB/s to 9.67-17.64 GB/s across types, with Q4_K at 2.23-2.33×
and Q6_K at 1.93-2.01× (five measured runs per mode in two sessions). Because the memory traffic is
identical and bytes/s rises with the fewer-instruction int8 path, the float kernels are
instruction-limited on this host; hardware counters and a separate memory-bandwidth ceiling were
not measured. Reusing the prepared activation buffer removed three of seven
per-layer quantizations and per-matmul allocations, but its effect on decode rate stayed within host
noise; it is an engineering cleanup, not the source of the speedup. A dedicated Q5_0 integer kernel
in 1.0.0 precomputes the 5-bit activation offset and processes rows sequentially; it raised that
kernel's isolated bandwidth from about 9.9 to 11.1 GB/s and 0.5B host decode by about 4% in a
same-session comparison.

Multithreaded kernels are the next engineering step: the scheduler already runs processes on all
cores, and thread support inside one address space is what parallel inference needs. In an earlier
host pilot with llama.cpp CPU-only on the i5-11400, one thread reached 35.69 tokens/s and six
threads 84.21 (2.36×, about 33.5 GB/s out of the ~35–42 GB/s practical dual-channel DDR4-3200
bandwidth); prompt eval rose from 102.9 to 325.0 tokens/s. This bounds the gain from threads for a
memory-bound kernel.

What the experiment shows is that a bare-metal runtime can carry real 0.5B and 7B models with
modest, platform-dependent differences from a host, while the choice of engine moves throughput much
more than the environment; the model, the filesystem and the scheduler share one address-space model
without a general-purpose kernel in between.

## 7. Limitations

- No network, no graphical desktop; the interface is a text terminal.
- NTFS is read-only; no ext4 or APFS.
- Inference is single-threaded; no GPU or NPU backend; thread scaling was not measured for MindLM.
- The host validation covers Windows and Linux on the i5-11400, Q505U and Ryzen 5 5500, and the Linux
  host/Ollama/Mind OS validation on the MacBook Pro Late 2011 (Ubuntu 26.04.1 LTS, kernel 7.0.0-48).
  The host harness source is in `vendor/mindlm-host`; the tested 633,856-byte binary reported SHA-256
  `487B76F7...` where logged (Windows/stick and i5/Ryzen Linux), `backend: avx2` on AVX2 machines and
  `backend: sse4.1` on the MacBook. The binary SHA-256 was not repeated in the Q505U Linux or MacBook
  logs, and model SHA-256 values in the i5/Ryzen Linux logs were confirmed unchanged by the user
  rather than logged again. All current-version Ollama sessions used 0.40.25. The tested GGUF files
  are identified by SHA-256; the exact upstream revision and the bundled llama.cpp commit were not
  logged.
- The current-version result matrix is complete for 0.5B/7B on the i5-11400, Q505U and Ryzen 5 5500
  (Mind OS 1.0.1 A, Windows/Linux host B, Windows/Linux Ollama C), plus the MacBook Pro Late 2011
  battery-connected Linux/Ollama/Mind OS validation. The two Mind OS 1.0.1 builds used on 2026-12-23
  (Q505U and i5/Ryzen/MacBook) carry the same MindLM engine and differ only in terminal, pager and
  chat UI fixes. The Windows host compiler version and flags were not logged; its binary SHA-256,
  size and backend line are recorded.
- Five measured runs per series give ranges rather than confidence intervals; session drift and
  Ollama variance are recorded in `docs/MEASUREMENTS.md`. A/B differences smaller than the recorded
  session drift cannot be separated from session noise, and host and Mind OS runs were not
  interleaved; a multi-session interleaved design with confidence intervals remains future work.
  The Windows and Linux host runs are from different sessions, so the Q505U (+13.9%/+18.9% int8),
  i5-11400 (+5.1% Linux over Windows int8 on both models) and Ryzen (+1.0%/+4.1% int8) host-OS gaps
  are not decomposed. Cold Ollama 7B loads reached 192.368 s on Ryzen Linux, 142.483 s on i5 Linux
  and 170.290 s on the MacBook.
- Every Ollama request set `num_gpu 0` and `num_thread 1` (commands in `docs/REPRODUCE.md` and
  `docs/MEASUREMENTS.md`). The saved JSON logs do not echo a separate backend/GPU flag and no
  `ollama ps` snapshot was saved, so CPU-only execution follows from the request options rather
  than from a separate backend log line; this matters most on the Ryzen 5 5500 system with a
  discrete GPU.
- MindLM and the host evaluated a 16-token prompt; Ollama evaluated a 37-token templated prompt.
  Prefill times are reported as recorded and are not normalized to the same token count. For example,
  on the i5-11400 Windows 0.5B series, 0.33 s / 16 = 0.021 s per token for MindLM versus
  0.330 s / 37 = 0.0089 s per token for Ollama. A matched-template prefill comparison remains future
  work.
- On 0.5B both engines generated 128 tokens. On 7B, Mind OS and the host stopped at EOS after 126
  tokens while Ollama generated 128 tokens; decode-rate comparisons on 7B therefore span slightly
  different generated lengths.
- Temperature, EPP/platform profile, frequency and background load were not logged for the Windows
  campaign; the Linux Q505U runs recorded governor `powersave`, EPP `performance`, `no_turbo=0`, idle
  57°C package with fan 2800 RPM, and active 74/83/81/83-87°C for 0.5B int8/0.5B float/7B int8/7B
  float. The i5 Linux runs recorded profile `performance`, governor `powersave`, EPP `performance`,
  `no_turbo=0`, lscpu 72% scaling (max 4400 MHz, min 800 MHz), package 36°C after 0.5B, 54°C after
  Ollama 0.5B, 56°C during 7B int8, 53°C during 7B float and 35°C after Ollama 7B; active frequency
  during runs was not logged. The Ryzen Linux runs recorded profile `balanced`, governor `powersave`,
  EPP `balance_performance`, idle `k10temp` Tctl 49.8/51.6°C; active temperatures and frequencies
  were not logged. The MacBook connected runs recorded profile `performance`, governor `schedutil`,
  `no_turbo=0`, package 56°C/fans 2003-2000 RPM after 0.5B and package 92°C/fans 4217/4224 RPM
  during 7B int8; active frequency during runs was not logged.
- Mind OS and host produce identical token ids on both models (128/128 on 0.5B, 126/126 on 7B) across
  all current runs; int8 and float host runs also match each other. The Q505U and i5/Ryzen/MacBook
  Mind OS 1.0.1 builds match the current hosts on both models, and the MacBook Linux host ids match
  the campaign models.
- The 7B model was measured on i5, Ryzen, Q505U (hosts and Mind OS) and on the MacBook Pro Late 2011
  battery-connected Linux host/Ollama/Mind OS; tens-of-gigabytes models are still a future target.
- Memory use is described from the design and device observations, not from a controlled per-arm
  memory measurement table; the research question is therefore limited to decode throughput. A
  measured free-RAM/working-set/KV-cache comparison across arms is future work.
- Storage numbers are single-run engineering observations, not a repeated benchmark series, and their
  raw logs are not included in the repository.
- The instruction-bound explanation is supported by a controlled host microbenchmark on the
  i5-11400 (synthetic 128 MiB streams, identical bytes for float and int8, five runs per mode in two
  sessions); hardware performance counters and a separate memory-bandwidth ceiling were not
  measured.

## 8. Availability

Source code, documentation, the host measurement harness, measured numbers and the QEMU bench are
published in the repository. Version 1.0.0 is archived on Zenodo (DOI in the repository's
`CITATION.cff` and README); the current-version measurements in this report postdate that archive and
will be deposited with the next software/report archive (CC BY 4.0 for this report, GPL-3.0-only for
the code). That archived 1.0.0 release includes a ready-to-write USB image so the system can be
booted without a toolchain.

## References

- D. Porter, S. Boyd-Wickizer, E. Howell, J. Howell, G. Hunt, R. Olinsky, E. Witchel. *Rethinking the Library OS from the Top Down.* ASPLOS 2011.
- A. Madhavapeddy, R. Mortier, C. Rotsos, D. Scott, B. Singh, T. Gazagnaire, S. Smith, S. Hand, J. Crowcroft. *Unikernels: Library Operating Systems for the Cloud.* ASPLOS 2013.
- E. Frantar, S. Ashkboos, T. Hoefler, D. Alistarh. *GPTQ: Accurate Post-Training Quantization for Generative Pre-trained Transformers.* ICLR 2023.
- J. Lin, J. Tang, H. Tang, S. Yang, W.-M. Chen, W.-C. Wang, G. Xiao, X. Dang, C. Gan, S. Han. *AWQ: Activation-aware Weight Quantization for On-Device LLM Compression and Acceleration.* MLSys 2024.
- G. Gerganov et al. *llama.cpp: LLM inference in C/C++.* https://github.com/ggml-org/llama.cpp
- Ollama. https://ollama.com (version 0.40.25 tested).
- ggml-org. *GGUF file format specification.* https://github.com/ggml-org/ggml/blob/master/docs/gguf.md
- Qwen Team. *Qwen2.5 Technical Report.* arXiv:2412.15115, 2024.
- Qwen Team. *Qwen2.5-Coder Technical Report.* arXiv:2409.12186, 2024.
