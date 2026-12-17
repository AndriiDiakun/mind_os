# Mind OS: a bare-metal AI-native operating system in Rust with an integrated LLM inference engine

**Design and single-core evaluation of an integrated inference runtime**

Andrii Diakun — AI Architect & Independent AI Researcher
ORCID [0009-0001-5573-1885](https://orcid.org/0009-0001-5573-1885)

Technical report, December 2026. Version 1.0.0 (measurements on the 0.1.32 pre-release build).
Source code: https://github.com/AndriiDiakun/mind_os
License: this document is licensed under CC BY 4.0; the code is GPL-3.0-only.

## Abstract

Mind OS is a 64-bit operating system written from scratch in Rust. It boots from one UEFI file on a
FAT32 stick, brings up all processor cores, runs Ring 3 processes with capability-based rights, owns
FAT16/32 and exFAT with write support, read-only NTFS, ATA/AHCI/NVMe and a from-scratch USB stack, and
runs large language models inside itself. The model runtime, **MindLM**, is a `no_std` engine written
for this system: GGUF v3, K-quantized tensors, AVX2/FMA kernels with integer 8-bit kernels on AVX2
CPUs, byte-level BPE, zero-copy weights mapped into a Ring 3 process and a reusable activation scratch.

This report answers a narrow question: *what are the measured performance and memory differences when
LLM inference runs inside a from-scratch OS with no host kernel underneath, compared with the same
engine on a host OS and with a mature runtime on the same CPU?* On Qwen2.5-Coder-0.5B-Instruct
Q4_K_M, one core of a Core i5-11400, Mind OS generates 29.6 tokens/s, the same engine on Windows
reaches 30.10 tokens/s, and llama.cpp through Ollama reaches 33.25 tokens/s; Mind OS reaches 89.0% of
the mature runtime. On the 7B model the figures are 3.43, 3.45 and 4.20 tokens/s (81.7%). The same
engine is slightly faster on the Windows host on the Intel desktop and laptop (−1.7% and −5.2% for
Mind OS) but faster on Mind OS on the Ryzen 5 5500 (+17.0% on 0.5B and +11.0% on 7B). The environment
difference is therefore small compared with the engine difference and depends on the platform; it is
reported as a measured difference, not as the cost of an operating system. The integer kernels give a
+35% speedup over the float kernels on the 0.5B host and 2.83× on the 7B Ryzen host, consistent with
the float kernels being instruction-bound (a hypothesis still to confirm with a controlled
microbenchmark or hardware counters). Threads remain the next engineering step.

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
3. a reproducible artifact: source code, a QEMU bench, boot logs and a citable release.

Research question: *what are the measured performance and memory differences when LLM inference runs
inside a from-scratch OS with no host kernel underneath, compared with the same engine on a host OS
and with a mature host runtime on the same CPU?*

## 2. Related work

The idea of running an application together with a minimal OS is old: library operating systems
(Porter et al., ASPLOS 2011) and unikernels (Madhavapeddy et al., ASPLOS 2013) remove the general-purpose
kernel and specialize the system for one workload. Mind OS follows that line but targets an interactive
machine with storage, USB and a user space, and adds a model runtime as a first-class component.

On the inference side, llama.cpp (Gerganov et al.) established GGUF as a practical container and
weight-only quantization as a way to run models on CPUs; 4-bit post-training quantization (GPTQ, AWQ)
made small models usable without a GPU; Qwen2.5-Coder (Qwen Team, 2024) provides the tested 0.5B model.
MindLM is not a port of llama.cpp: it shares the file format and the general transformer structure, and
implements its own loader, kernels, memory mapping and sampling inside Mind OS.

Mind OS does not claim a new inference algorithm, a performance advantage over Linux, or the first
specialized operating system for one workload. The contribution is the implementation of an integrated
model runtime in a self-contained bare-metal system and the empirical study of running it there.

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
hybrid architectures and other tokenizer pre-tokenizers are outside this version's scope. The forward pass uses AVX2/FMA kernels with integer 8-bit dot kernels on AVX2 CPUs
(per-32-block activation quantization with `maddubs`/`madd`), grouped-KV AVX2/FMA attention and
vectorized softmax in the 1.0.0 build, an SSE4.1 tier and a scalar fallback. One
reusable prepared-activation buffer is shared across projections on a token, and prefill uses strided
output writes, so the hot loop avoids per-matmul allocations. The engine keeps a 16-bit KV cache on
AVX2 CPUs (32-bit elsewhere) sized from free memory and samples with a repetition penalty. The integer mode is selected per tensor kind; the
float kernels remain for CPUs without AVX2 and for exact numerical checks.

The integration point that matters for this report is memory. The model file is read through the OS's
own FAT/exFAT/NTFS/USB stack, mapped read-only into the process with 2 MiB pages above 2 MiB, and the
tensor bytes are borrowed from that mapping: a loaded model costs its file size and no weights are
copied. Inference runs in a normal Ring 3 process; the kernel never reads model weights and model data
is never executed.

## 5. Evaluation

**Setup.** One core/one thread, the same model file per comparison, the same prompt
(`Write a Rust function that adds two numbers`, 16 prompt tokens), greedy decoding (temperature 0,
seed 42), repetition penalty 1.3 over the last 96 tokens, context 2048 and a cap of 128 new tokens.
The models are Qwen2.5-Coder-0.5B-Instruct Q4_K_M (397,808,000 B) and Qwen2.5-Coder-7B-Instruct
Q4_K_M (4,683,074,048 B), with SHA-256 recorded in `docs/MEASUREMENTS.md`. Each series has one
discarded warm-up and five measured runs; the tables below give the mean of the five and the full
raw runs and ranges are in `docs/MEASUREMENTS.md`. Mind OS and the host use the same `mindlm-core`
sources; the host switches the integer kernels with `MINDOS_LM_INT8=all` (unset gives the float
control), and arm C is Ollama/llama.cpp with server-side prompt caching, CPU-only (`num_gpu 0`,
`num_thread 1`). Ollama was not available on the Ryzen 5 5500 or the laptop, so arm C is reported on
the i5-11400 only. The numbers below were measured on the 0.1.32 pre-release build; the 1.0.0
release adds a faster Q5_0 integer kernel for the 0.5B model (same-session host comparison: 29.4-29.7
vs 28.1-28.3 tokens/s, about +4%; isolated kernel about 9.9 to 11.1 GB/s), while the 7B model has no
Q5_0 tensors and is unchanged. The flashed 1.0.0 build was checked with `--ids` on the i5-11400 and
matches the 1.0.0 host on both models (128/128 ids on 0.5B, 126/126 on 7B). The campaign figures are
therefore conservative for 0.5B in 1.0.0 and are not a direct measurement of the release kernel.

| Machine | Model | A: Mind OS | B: host int8 | B: host float | C: Ollama / llama.cpp |
|---|---|---:|---:|---:|---:|
| MSI B560M-A Pro, Core i5-11400 | 0.5B | 29.6 | 30.10 | 22.25 | 33.25 |
| MSI B560M-A Pro, Core i5-11400 | 7B | 3.43 | 3.45 | — | 4.20 |
| ASUS Q505U, Core i5-8250U | 0.5B | 19.32 | 20.38 | 13.83* | — |
| ASUS Prime B450M-A II, Ryzen 5 5500 | 0.5B | 30.14 | 25.76 | — | — |
| ASUS Prime B450M-A II, Ryzen 5 5500 | 7B | 3.90 | 3.51 | 1.24† | — |

All values are decode tokens per second, mean of five measured runs. `*` the laptop float series was
noisy (12.19–14.99) before stabilising; `†` a single cold float control run on the Ryzen 7B. On the
i5 7B series the end-of-sequence token arrived after 126 tokens instead of the 128 cap.

**Prefill.** On the i5-11400, 16 prompt tokens take 0.33 s on Mind OS and 0.32 s on the host for
0.5B; Ollama's cold prompt eval is 37 tokens in 0.367 s (later requests hit its prompt cache, ~0.03 s).
For 7B the prefill is 4.12–4.15 s on Mind OS, 4.11–4.29 s on the host and 3.480 s cold in Ollama.
On the Ryzen, 0.5B prefill is 0.31 s in both engines and 7B is 3.70 s on Mind OS vs 4.16 s on the
host; the laptop gives 0.51 s (Mind OS) and 0.47 s (host) for 0.5B.

**Portability outside the campaign.** On a 2011 MacBook Pro (Core i7-2760QM, 8 GB RAM) one 0.5B
run produced 16 prompt tokens of prefill in 8.11 s and 128 generated tokens in
118.29 s (128/118.29 = 1.08 tokens/s, displayed as 1.0), using 458 MB of the 7.8 GB RAM. The CPU lacks
AVX2, so this run uses the SSE4.1/float tier; the boot log shows all 8 logical CPUs online, heap
below 4 GiB, EHCI USB working, the boot drive mounted and the terminal ready in 8.06 s. Shell
commands, Ring 3 programs, the editor and file creation on the FAT stick also worked on the same
machine. This is a portability check only and is not included in the A/B/C tables or ratios.

**Storage.** `bench 256` reaches 789 MiB/s on a real laptop NVMe (PM951) — the drive's own practical
read speed. In QEMU/OVMF the same drivers reach about 1015 MiB/s on AHCI and 640 MiB/s on NVMe; ATA PIO
and USB are limited by their protocols (about 5.5 and 57 MiB/s in the emulator).

**Memory.** The kernel heap is 4 MiB; the kernel plus framebuffer fit in about 10 MiB. A model costs its
file size in RAM because its weights are never copied. The conversation length is derived from the
memory left after the model is loaded, capped at 2048 tokens.

**Reproducibility.** Every change is verified in QEMU/OVMF; the bench, the test suite and the procedure
for each number are documented in `docs/REPRODUCE.md`, and the measurement protocol, raw runs and
limitations are in `docs/MEASUREMENTS.md`. Boot logs from real machines are written to the boot
volume and can be attached to reports.

## 6. Discussion

### Bare-metal vs host, and the engine

With the same engine and model, the measured difference between Mind OS and the host is modest and
changes sign with the platform. On the Core i5-11400, Mind OS reaches 29.6 vs 30.10 tokens/s on the
host for 0.5B (−1.7%) and 3.43 vs 3.45 for 7B (−0.5%); on the Core i5-8250U laptop it is 19.32 vs
20.38 (−5.2%). On the Ryzen 5 5500 the direction reverses: Mind OS is faster by 17.0% on 0.5B (30.14
vs 25.76) and by 11.0% on 7B (3.90 vs 3.51). This is not a measurement of operating-system kernel
overhead: memory allocation, page mapping (Mind OS maps the model with 2 MiB pages while the host
reads into a heap buffer), compiler flags, ABI, timing method, CPU frequency and background load can
differ even between A and B. We therefore speak of measured performance differences between
bare-metal and host-based execution of the same inference engine, not of a measured OS cost. The
environment difference is smaller than the engine-level differences discussed below, and it does not
have a universal sign.

Against llama.cpp through Ollama on the same i5-11400, Mind OS reaches 89.0% of its throughput on the
0.5B model (29.6 vs 33.25 tokens/s) and 81.7% on 7B (3.43 vs 4.20); the same source on the host
reaches 90.5% and 82.1%. The remaining gap of about 11% and 18% is therefore attributable to the
inference engine rather than to the environment; arm C was not measured on the Ryzen and laptop, so
the comparison there is open. MindLM does not yet reach parity with the mature runtime on the i5.

### Kernel design and bottleneck analysis

The float AVX2 path dequantized each block to f32 and ran 8-wide FMA. Removing the Q5_0 to Q8_0
load-time repack cut the memory traffic of the Q5_0 tensors by about half but changed decode speed
from 23.54 to 23.98 tokens/s (+1.9%), far below the traffic reduction; the data pointed to
instruction throughput rather than memory bandwidth. The integer implementation replaced those
kernels with 8-bit dot products (`maddubs`/`madd`, 32 weights per instruction pair) and per-32-block
activation quantization. On the i5-11400 host, 0.5B decode rose from 22.25 (float control) to 30.10
tokens/s (+35.3%); on the Ryzen 5 5500, 7B rose from 1.24 to 3.51 tokens/s (2.83×). The larger gain
on 7B, whose tensors are almost all Q4_K/Q6_K, is consistent with the instruction-bound
explanation; confirming it still requires a controlled microbenchmark (fixed bytes, varying
instruction count, cycle counters per block) or hardware counters, which is future work. Reusing the
prepared activation buffer removed three of seven per-layer quantizations and per-matmul allocations,
but its effect on decode rate stayed within host noise; it is an engineering cleanup, not the source
of the speedup. A dedicated Q5_0 integer kernel in 1.0.0 precomputes the 5-bit activation offset and
processes rows sequentially; it raised that kernel's isolated bandwidth from about 9.9 to 11.1 GB/s
and 0.5B host decode by about 4% in a same-session comparison.

Multithreaded kernels are the next engineering step: the scheduler already runs processes on all
cores, and thread support inside one address space is what parallel inference needs. On the
i5-11400 with llama.cpp CPU-only, one thread reaches 35.69 tokens/s and six threads 84.21 (2.36×,
about 33.5 GB/s out of the ~35–42 GB/s practical dual-channel DDR4-3200 bandwidth); prompt eval
rises from 102.9 to 325.0 tokens/s. This bounds the gain from threads for a memory-bound kernel.

What the experiment shows is that a bare-metal runtime can carry real 0.5B and 7B models with
modest, platform-dependent differences from a host, while the choice of engine moves throughput much
more than the environment; the model, the filesystem and the scheduler share one address-space model
without a general-purpose kernel in between.

## 7. Limitations

- No network, no graphical desktop; the interface is a text terminal.
- NTFS is read-only; no ext4 or APFS.
- Inference is single-threaded; no GPU or NPU backend; thread scaling was not measured for MindLM.
- The host is Windows only; no Linux host was tested.
- Arm C (Ollama/llama.cpp) was measured only on the Core i5-11400; it is missing on the Ryzen 5 5500
  and the laptop, where only A/B are available.
- Five measured runs per series give ranges rather than confidence intervals; session drift (for
  example host 0.5B from 28.23 to 30.10 tokens/s) and the noisy Ollama 0.5B session are recorded in
  `docs/MEASUREMENTS.md`. Temperature, power profile and frequency were not logged.
- Equivalence between Mind OS and the host was verified on the 0.1.32 build on both models: the
  output text and the generated token ids matched (128/128 ids on 0.5B, 126/126 on 7B). The 1.0.0
  Q5_0 kernel changes 0.5B rounding after token 90 and leaves the 7B ids unchanged; the flashed
  1.0.0 build was checked on the i5-11400 and also matches the 1.0.0 host on both models.
- The instruction-bound explanation for the float kernels is inferred from speed and traffic
  experiments; a controlled microbenchmark or hardware counters remain to be run.
- The 7B model was measured on the i5 and Ryzen desktops; the Q505U and the 2011 MacBook Pro were
  tested only with 0.5B (the MacBook in one SSE4.1/float run only), and tens-of-gigabytes models are
  still a future target.

## 8. Availability

Source code, documentation, measured numbers and the QEMU bench are published in the repository and
archived on Zenodo (DOI in the repository's `CITATION.cff` and README). The release includes a
ready-to-write USB image so the system can be booted without a toolchain.

## References

- D. Porter, S. Boyd-Wickizer, E. Howell, J. Howell, G. Hunt, R. Olinsky, E. Witchel. *Rethinking the Library OS from the Top Down.* ASPLOS 2011.
- A. Madhavapeddy, R. Mortier, C. Rotsos, D. Scott, B. Singh, T. Gazagnaire, S. Smith, S. Hand, J. Crowcroft. *Unikernels: Library Operating Systems for the Cloud.* ASPLOS 2013.
- E. Frantar, S. Ashkboos, T. Hoefler, D. Alistarh. *GPTQ: Accurate Post-Training Quantization for Generative Pre-trained Transformers.* ICLR 2023.
- J. Lin, J. Tang, H. Tang, S. Yang, W.-M. Chen, W.-C. Wang, G. Xiao, X. Dang, C. Gan, S. Han. *AWQ: Activation-aware Weight Quantization for On-Device LLM Compression and Acceleration.* MLSys 2024.
- G. Gerganov et al. *llama.cpp: LLM inference in C/C++.* https://github.com/ggml-org/llama.cpp
- ggml-org. *GGUF file format specification.* https://github.com/ggml-org/ggml/blob/master/docs/gguf.md
- Qwen Team. *Qwen2.5 Technical Report.* arXiv:2412.15115, 2024.
