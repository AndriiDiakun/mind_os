# Measurement protocol

This document defines how the numbers in `docs/PAPER.md` and in the README are produced. The 1.0.1
campaign series come first, followed by the separate 1.1.0 control check; the earlier
battery-disconnected MacBook runs and the pilot observations are retained at the end as historical
context. The controlled comparison table in `docs/PAPER.md` uses the 1.0.1 campaign; the 1.1.0
controls and the pilot context cited in the report are identified separately where they appear.

## Contents

- [Research question](#research-question) · [Arms](#arms) · [Models](#models) · [Fixed settings](#fixed-settings) · [Procedure](#procedure)
- [1.0.1 campaign results](#101-campaign-results) · [1.1.0 control check](#110-control-check-2026-12-28)
- [Historical and pilot observations](#historical-and-pilot-observations)
- [Commands](#commands) · [Storage observations](#storage-observations) · [Memory](#memory) · [Machines](#machines) · [Threats to validity](#threats-to-validity)

## Research question

What are the measured decode-throughput differences when LLM inference runs inside a from-scratch OS
with no host kernel underneath, compared with the same engine on a host OS and with a mature runtime
on the same CPU and model? A controlled per-arm memory-use comparison was not part of this campaign;
memory is treated as a design property in `docs/PAPER.md` and a measured memory table remains future
work.

## Arms

| Arm | Engine | Environment | What it isolates |
|---|---|---|---|
| A | MindLM (the engine vendored in Mind OS) | Mind OS, bare metal | the target system |
| B | MindLM, the same source | Host OS (Windows, Linux) | the environment: OS, drivers, syscalls, memory |
| C | llama.cpp (through Ollama) | Host OS (Windows, Linux) | the engine implementation |

A vs B compares the same code on two environments; B vs C compares two engines on the same host.
Neither comparison requires a claim that one part is the whole difference. The 1.0.1 campaign
matrix covers Windows and Linux on the i5-11400F, Q505U and Ryzen 5 5500, plus the battery-connected
MacBook Pro Late 2011 validation below.

## Models

### [Qwen2.5-Coder-0.5B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF)

397,808,000 B — the same file for every arm (the Ollama blob is copied to the Mind OS stick, so the
bytes are identical); SHA-256 `20693AEB02C63304E263A72453B6AB89E1C700A87C6948CAC523AC1E6F7CADE0`.

### [Qwen2.5-Coder-7B-Instruct Q4_K_M](https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF)

4,683,074,048 B (4.68 GB / 4.36 GiB) — measured on i5-11400F, Ryzen 5 5500, Q505U and MacBook Pro
Late 2011 (16 GB is enough for weights, KV cache and the kernel); SHA-256
`60E05F2100071479F596B964F89F510F057CE397EA22F2833A0CFE029BFC2463`. The exact tested files are
identified by SHA-256; the upstream Hugging Face revision was not separately logged.

### [Llama 3.2 1B Instruct Q4_K_M](https://huggingface.co/bartowski/Llama-3.2-1B-Instruct-GGUF)

807,694,464 B (807.7 MB) — live check on the Core i5-11400F; SHA-256
`6F85A640A97CF2BF5B8E764087B1E83DA0FDB51D7C9FAB7D0FECE9385611DF83`. This model was added after the
controlled Qwen2.5-Coder campaign and is not part of the PAPER comparison matrix.

### [Gemma 3 4B Instruct](https://huggingface.co/google/gemma-3-4b-it)

Q4_K_M, 3,338,792,448 B
(3.34 GB) — SHA-256 `AEDA25E63EBD698FAB8638FFB778E68BED908B960D39D0BECC650FA981609D25`.
Host engine text check (tokenization, greedy chat and logits) and live Mind OS check on the MSI
B560M-A Pro, Core i5-11400F, Mind OS 1.1.0 pre-release, app `chat 1.0.2` (early app-version scheme,
see Protocol notes), build stamp 2026-12-25T23:47Z:
turn 1 prompt 18 tokens, prefill 2.36 s, 1545 generated tokens in 279.98 s (5.5 tok/s), context
1563/2048; turn 2 prompt 12 tokens, prefill 1.76 s, 12 generated tokens in 2.19 s (5.4 tok/s),
context 1586/2048. The live log was hand-trimmed (partial response and ids), numeric lines are
intact. Full 131072-token context check on the MSI B560M-A Pro, Core i5-11400F, 33026 MB RAM,
Mind OS 1.1.0 pre-release, app `chat 0.1.1`, build stamp 2026-12-26T04:00Z: turn 1 prompt 16 tokens, prefill
2.11 s, 39 generated tokens in 6.55 s (5.9 tok/s), context 55/131072; turn 2 prompt 18 tokens,
prefill 2.39 s, 42 generated tokens in 7.01 s (5.9 tok/s), context 114/131072; terminal ready at
11995 ms, clean exit. Context figures are copied from the logs; logged prompt and generated counts
can differ by one token from the context counter at turn boundaries. Vision tensors are ignored;
the model is not part of the PAPER comparison matrix.

### [Ministral 8B Instruct](https://huggingface.co/mistralai/Ministral-8B-Instruct-2410)

Q4_K_M,
4,911,499,648 B (4.9 GB) — SHA-256
`79E9E9E315A93E98A320D2A94860CB2AA05846D90AFB565BE445A40D55BB1CEC`. Host engine text check:
tokenization matched the official Hugging Face tokenizer on 148 samples and chat templates; greedy
2+2 chat answered `4` (16 prompt tokens, prefill 8.26 s, one generated token in 0.80 s, host float).
Live Mind OS check on the MSI B560M-A Pro, Core i5-11400F, 33026 MB total / 32554 MB usable RAM,
Mind OS 1.1.0 pre-release, app `chat 0.1.1`, build stamp 2026-12-26T04:00Z, model file `ministral8b.gguf`
loaded from NTFS (`record 92272 attribute list, 25 data segment(s), 3532 run(s)`): default
2048-token context, prompt 11 tokens, prefill 2.99 s, 128 generated tokens in 38.66 s (3.3 tok/s),
context 139/2048; terminal ready at 11614 ms and the process exited cleanly. Full 32768-token
context check on the same build: turn 1 prompt 11 tokens, prefill 2.99 s, 305 generated tokens in
93.21 s (3.2 tok/s), context 316/32768; turn 2 prompt 11 tokens, prefill 3.07 s, 2 generated
tokens in 0.62 s (3.2 tok/s), context 329/32768, answer `4.`; terminal ready at 11656 ms, clean
exit. The model is not part of the PAPER comparison matrix.

### [Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B-GGUF)

Q4_K_M, 2,497,280,960 B (2.5 GB) — SHA-256
`FBE1D5EDD4CE802AE3AE7C7E4AB7D09789D697FDAC1FC7929F8DF4CA3C41BAE3`. Host engine check with
`MINDOS_LM_INT8=all` on the i5-11400F: architecture `qwen3`, 36 layers, context 32768, hidden 2560,
FFN 9728, 32 heads / 8 KV heads, head_dim 128, tokenizer `gpt2`/`qwen2`; tokenization of
`2+2 one number only answer` gave 7 tokens; tokenization matched the official Hugging Face
`tokenizer.json` on 1,696 samples including Unicode text, whitespace, special tokens and chat
templates. Default thinking off: prompt 19 tokens, prefill 3.01 s,
16 generated tokens in 2.91 s (5.49 tok/s), response starts `The expression "2 + 2" equals **4**`.
With `--think`: prompt 15 tokens, prefill 2.41 s, 48 generated tokens in 8.87 s (5.41 tok/s),
response starts with the thinking block. Two-turn `--dialog` continuation ran at 5.55 and 5.50
tok/s. Live Mind OS check on the MSI B560M-A Pro, Core i5-11400F, Mind OS 1.1.0 pre-release, app `chat 0.1.2`,
build stamp `2026-12-26T07:56Z`, model `qwen3.gguf` loaded from internal NTFS (`record 199574
attribute list, 5 data segment(s), 575 run(s)`): default thinking off, prompt `Write a Rust
function that adds two numbers without explaining it` 23 tokens, prefill 3.29 s, 29 generated
tokens in 4.83 s (6.0 tok/s), context 52/2048; repeated turn prefill 3.30 s, 29 tokens in 4.82 s
(6.0 tok/s), context 52/2048, correct `fn add` Rust answer. With `--think`: prompt 19 tokens,
prefill 2.72 s, 128 generated tokens in 21.46 s (5.9 tok/s), context 147/2048, response starts
with the thinking block and reached the 128-token cap during thinking. `BOOT.LOG` terminal ready at
12115 ms, processes exited cleanly. The model is not part of the PAPER comparison matrix.

### [Phi 4](https://huggingface.co/microsoft/phi-4)

Q4_K_M, 9,053,114,816 B (9.05 GB / 8.4 GiB) —
SHA-256 `009ABA717C09D4A35890C7D35EB59D54E1DBA884C7C526E7197D9C13AB5911D9`. Host engine check on
the i5-11400F with `MINDOS_LM_INT8=all` on AVX2: architecture `phi3`, 40 layers, context 16384,
hidden 5120, FFN 17920, 40 heads / 10 KV heads, head_dim 128, tokenizer `gpt2`/`dbrx`, fused
`attn_qkv` (Q5_K) and fused `ffn_up`; tokenization of the chat prompt gave 14 tokens, and
tokenization matched the official Hugging Face `tokenizer.json` on 1,696 samples including Unicode
text, whitespace, special tokens and chat templates. Greedy
`2+2 one number only answer` answered `4`; before the int8 Q5_K kernel was enabled the AVX2 int8
host check took prefill 14 tokens in 10.13 s and 1 token in 0.85 s (1.18 tok/s). With the int8
Q5_K kernel: prefill 14 tokens in 8.43 s and 1 token in 0.63 s (1.59 tok/s), and a 24-token
generation took 15.12 s at 1.59 tok/s with 15 prompt tokens and 9.05 s prefill. A full-context
host check with `--ctx 16384` answered `4`: prefill 14 tokens in 8.31 s and 1 token in 0.63 s
(1.59 tok/s). Two-turn `--dialog --ctx 64` answered `4` then `6` (prefill 10.21 and 10.52 s,
1.16 and 1.10 tok/s, contexts 16 and 32, before int8 Q5_K). SSE4.1 backend also answered `4`:
prefill 14 tokens in 22.19 s, 1 token in 2.74 s (0.36 tok/s). Live Mind OS check on the MSI
B560M-A Pro, Core i5-11400F, Mind OS 1.1.0 pre-release, app `chat 0.1.3`, build stamp `2026-12-26T09:24Z`,
model `ph4.gguf`: turn 1 prompt `Write a Rust function that adds two numbers` prefill 15 tokens
in 9.22 s, 128 generated tokens in 95.18 s (1.3 tok/s), context 143/2048; turn 2 prompt `2+2 one
number answer only` prefill 15 tokens in 9.30 s, 128 generated tokens in 96.55 s (1.3 tok/s),
context 286/2048. Both answers were truncated at the 128-token cap, and the second turn answered
about `3 + 4` rather than `2 + 2`. `BOOT.LOG` terminal ready at 11470 ms, no faults or panics,
processes exited. Full-context live check with the int8 `Q5_K` build on the same machine, Mind OS
1.1.0 pre-release, app `chat 0.1.4`, build stamp `2026-12-26T14:31Z`, model `ph4.gguf`, `--ctx 16384`: turn 1
prompt `Write a Rust function that adds two numbers` prefill 15 tokens in 8.16 s, 449 generated
tokens in 259.95 s (1.7 tok/s), context 464/16384; turn 2 the same prompt prefill 15 tokens in
8.16 s, 449 generated tokens in 259.86 s (1.7 tok/s), context 464/16384; `BOOT.LOG` terminal
ready at 12072 ms, clean exit. Final smoke check on the same machine, Mind OS 1.1.0 pre-release, app
`chat 0.1.5`, build stamp `2026-12-26T20:36Z`, model `ph4.gguf`: six logged turns with
`2+2 one number only answer` each answered `4` (prefill 14 tokens in 7.61-7.70 s, 1 generated
token in 0.56-0.57 s, 1.7 tok/s, context 15/2048); `BOOT.LOG` terminal ready at 11599 ms, clean
exit with no faults or panics. The model is not part of the PAPER comparison matrix.

### [SmolLM2 1.7B Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct)

Q4_K_M,
1,055,609,824 B (1.06 GB) — SHA-256
`77665EA4815999596525C636FBEB56BA8B080B46AE85EFEF4F0D986A139834D7`. Host engine check on the
tested Core i5 with `MINDOS_LM_INT8=all` on AVX2: architecture `llama`, 24 layers, context 8192,
hidden 2048, FFN 8192, 32 heads / 32 KV heads, head_dim 64, tokenizer `gpt2`/`smollm`;
tokenization matched the official Hugging Face `tokenizer.json` on 1,585 samples including
Unicode text, whitespace, missing byte symbols, special tokens and the ChatML template. Greedy
`2+2 one number only answer` answered `4`: 37 prompt tokens in 2.75 s prefill and 1 token in
0.08 s (12.75 tok/s); a 128-token Rust answer took 10.13 s (12.64 tok/s) and another prompt produced
a complete `add_numbers` function. With the float backend the `2+2` prompt produced `The answer is
4.` (6 tokens, 4.74 s prefill, 1.11 s decode, 5.41 tok/s). Logits after the chat `Hello` prompt
were finite and plausible (`Hello` top at 23.75). Live Mind OS check on the MSI B560M-A Pro,
Core i5-11400F, Mind OS 1.1.0 pre-release, app `chat 0.1.6`, build stamp `2026-12-26T21:32Z`, model
`smoll.gguf`: two turns with `Write a Rust function that adds two numbers`, each 38 prompt tokens
in 2.47 s prefill, 363 generated tokens in 27.37 and 27.29 s (13.2 and 13.3 tok/s), context
401/2048. The model is not part of the PAPER comparison matrix.

### [DeepSeek-R1-Distill-Qwen-7B](https://huggingface.co/deepseek-ai/DeepSeek-R1-Distill-Qwen-7B)

Q4_K_M, 4,683,073,504 B (4.68 GB / 4.36 GiB) — SHA-256
`731ECE8D06DC7EDA6F6572997FEB9EE1258DB0784827E642909D9B565641937B`. Host engine check on the
tested Core i5 with `MINDOS_LM_INT8=all` on AVX2: architecture `qwen2`, 28 layers, context
131072, hidden 3584, FFN 18944, 28 heads / 4 KV heads, head_dim 128, tokenizer
`gpt2`/`deepseek-r1-qwen`, untied `output.weight`; tokenization matched the official Hugging
Face `tokenizer.json` on 1,606 samples including Unicode text, whitespace, special tokens and
the DeepSeek chat template. Greedy `2+2 one number only answer` produced a thinking block and
answer `4`: 10 prompt tokens in 2.85 s prefill and 87 generated tokens in 27.17 s (3.20 tok/s),
stopping at its own end-of-sentence token before the 256-token cap. Live Mind OS logs with
`chat 0.1.9` (build stamp `2026-12-27T01:10Z`) for `This is test. Result in one number only.
Short answer. 2+2?` produced wrong arithmetic with both the recommended profile and `--bench`
because both used repetition penalty 1.30; the tokenizer still split `2`, `+`, `2` into the
expected ids. On the host the same prompt with repetition penalty 1.0 answered `4`. The sampler now
applies repetition penalty once per distinct token and the profiles set 1.0 for DeepSeek and for
`--bench`. Final sampling live checks on the MSI B560M-A Pro, Core i5-11400F, Mind OS 1.1.0 pre-release,
app `chat 0.1.10`, build stamp `2026-12-27T03:35Z`: DeepSeek default profile answered `4` after
a thinking block (21 prompt tokens prefill 5.44 s, 75 generated tokens 26.89 s = 2.7 tok/s, context
96/2048), `--bench` answered `4` (103 tokens 29.56 s = 3.4 tok/s, context 124/2048); Phi 4
default and `--bench` answered `4` (25 prompt tokens prefill 13.59/13.62 s, 1 token 0.57 s =
1.7 tok/s, context 26/2048); Qwen3 default answered `4` (30 prompt tokens prefill 4.32 s, 1 token
0.30 s, context 31/2048); Qwen3 `--think` answered `4` after thinking (26 prompt tokens prefill
3.73 s, 141 generated tokens 33.72 s = 4.1 tok/s, context 167/2048). `BOOT.LOG` processes exited
0x0 without faults or panics. The model is not part of the PAPER comparison matrix.

## Fixed settings

- Prompt: `Write a Rust function that adds two numbers`.
- Context 2048, maximum 128 new tokens, greedy decoding (temperature 0), seed 42, repetition penalty
  1.3 over the last 96 tokens, one thread everywhere. The 1.0.1 campaign used in `docs/PAPER.md` had
  these settings fixed. Current `chat` defaults to each model's recommended sampling profile;
  `--bench` selects deterministic greedy decoding with seed 42 and no repetition penalty, so it does
  not reproduce the 1.0.1 penalty. To match the 1.0.1 settings on a current build pass
  `--temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96`; temperature 0 makes
  decoding greedy. Current 1.1.0 builds apply the repetition penalty once per distinct token rather than
  once per occurrence, so ids near ties can differ from the 1.0.1 campaign.
- Same model file, same prompt, same limits for all arms. A run that ends early at EOS is reported with
  its actual token count. MindLM and the host tokenize the prompt as 16 tokens; Ollama's chat template
  evaluates 37 prompt tokens, so cold prefill times are not normalized to the same token count.
- Percentages and ratios are computed from the means of the recorded per-run speeds or logged decode
  times (excluding the discarded warm-up) before display rounding, then rounded to one decimal place
  for percentages and two decimals for ratios; recomputing them from rounded table values can differ
  slightly.

## Procedure

1. Close other applications; use AC power; keep the laptop on the performance profile.
2. Clean page cache is not available, so every arm gets one discarded warm-up run before the measured
   ones.
3. Five measured runs per arm per model per machine; the same session where possible.
4. Record: prefill time and prompt tokens, generated tokens and decode time, load time, the free
   memory before and after loading, the thread count, the model file SHA-256 and the build/version.
5. Keep the raw value of every measured run (all five, not only the mean); the report gives
   mean/min/max and the raw table goes into the appendix. Keep results and interpretation in
   separate sections of the paper.
6. H3 (after threads exist in MindLM): run 1..6 threads on the i5 and the Ryzen; measure the actual
   memory bandwidth of each machine with a memcpy/STREAM-like test instead of deriving it from
   tokens/s; report where scaling stops paying.

7. Equivalence check between arms (especially A vs B): record the SHA-256 of the GGUF file, the
   `mindlm-core` version and build stamp, compiler flags and SIMD dispatch (the `backend` line), prompt,
   context length, generation settings and the number of processed tokens; compare output text or
   token ids (`--ids` on the host and `chat` in Mind OS) and, where feasible, logits numerically.
8. Record the environment of every series: CPU model and turbo/boost state, power profile,
   temperature, background load, memory frequency, OS version. A STREAM-like bandwidth test gives the
   machine ceiling, not the traffic of the engine itself; do not equate the two.
9. Results are reported as observed: a small or large difference, or Mind OS being slower, is a
   finding that needs explanation, not a success or failure.

Ollama caches processed prompt prefixes in memory, so from the second identical request only one
token is evaluated (about 31 ms). Prompt-prefill numbers are therefore taken from the first, cold
request of a freshly loaded model; decode numbers are taken from the measured runs.

## 1.0.1 campaign results

In this document, "current-version" refers to the Mind OS 1.0.1 campaign described here, not to the
later 1.1.0 tree. The campaign was measured on 2026-12-22 and 2026-12-23 with the 1.0.1 builds: Mind
OS 1.0.1 builds stamped 2026-12-23 (`2026-12-23T09:32Z` on Q505U and `2026-12-23T10:41Z` on
i5-11400F/Ryzen/MacBook), the `mindlm-host` measurement harness built from the same source for
Windows and Linux (source in `vendor/mindlm-host`; Windows binary 633,856 B, SHA-256
`487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`; Linux binary sizes and SHA-256
values were not recorded separately; `backend: avx2`, `backend: sse4.1` on the non-AVX2 MacBook) and
Ollama 0.40.25. Model files are identified by SHA-256 above; the same files were used on all machines
and their SHA-256 values were verified identical everywhere. The Q505U Windows Ollama series below
was measured on 2026-12-23 and belongs to the 1.0.1 campaign matrix.

### ASUS Q505U (Core i5-8250U), current-version Ollama C (Windows host)

Windows 10 Home 22H2 build 19045.6466, Core i5-8250U 1.60/1.80 GHz, 12.0 GB RAM (11.9 GB usable),
Ollama 0.40.25, clean runs measured 2026-12-23. Model SHA-256 values match the campaign models.
Six requests per series, one discarded warm-up, five measured runs, same prompt and settings.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| C - Ollama 0.5B, configured CPU-only, clean run | 21.66, 22.31, 22.58, 21.91, 22.44, 22.11 | 22.27 (21.91-22.58) | 5.908, 5.737, 5.670, 5.843, 5.703, 5.788 | 37 tok, 0.711 s cold; 0.047-0.052 s warm | 128 |

An HWInfo-logged 0.5B run was excluded from the timing table because HWInfo added about 3% overhead
(21.57 tok/s vs 22.27 clean). HWInfo showed a maximum package temperature of 91 C and maximum
package power of 23.4 W on 0.5B and 21.1 W on 7B. The 7B clean series was measured in the same
current-version pass:

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| C - Ollama 7B, configured CPU-only, clean run | 2.93, 2.93, 2.95, 2.94, 2.92, 2.92 | 2.93 (2.92-2.95) | 43.710, 43.663, 43.384, 43.501, 43.876, 43.896 | 37 tok, 5.419 s cold; 0.347-0.367 s warm | 128 |

The HWInfo 7B run was 2.91 tok/s and is excluded from the clean timing table, with maximum package
power 21.1 W and maximum package temperature 91 C. The saved Ollama JSON logs do not include a
backend/GPU flag; CPU-only execution is configured (`num_gpu 0`) but not independently logged (see
Threats to validity).

### ASUS Q505U (Core i5-8250U), Linux host (Ubuntu 26.04.1 LTS)

Environment: Ubuntu 26.04.1 LTS, kernel `7.0.0-48-generic`, Core i5-8250U (8 logical CPUs), 11 GiB
RAM, 4 GiB swap, Rust 1.100.1, `mindlm-host` built from the same source (Linux binary hash not
recorded separately), `backend: avx2`; Ubuntu is installed
on an external 111.8 GB drive connected by USB 3. Governor reported `powersave`,
`powerprofilesctl get` = `performance`, `energy_performance_preference` = `performance`,
`intel_pstate/no_turbo` = `0`; `/sys/firmware/acpi/platform_profile` is absent on this laptop. The
latest idle/after-run snapshot showed package 57°C, fan 2800 RPM and battery 0.00 W on AC power.
Active snapshots: 0.5B int8 package 74°C with fan 3500 RPM, 0.5B float package 83°C with fan 3300 RPM,
7B int8 package 81°C with fan 3000 RPM, 7B float package 83–87°C with fan 2800 RPM. Model SHA-256
for 0.5B is `20693AEB02C63304E263A72453B6AB89E1C700A87C6948CAC523AC1E6F7CADE0`, 7B is
`60E05F2100071479F596B964F89F510F057CE397EA22F2833A0CFE029BFC2463`.

The 0.5B host series on the earlier 7.0.0-30 kernel is not included here; the current-kernel 0.5B
host series below is the complete published series.

| Arm | All six runs, tok/s | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B — host 0.5B int8 (`MINDOS_LM_INT8=all`) | 19.68, 19.71, 19.72, 19.68, 19.62, 19.60 | 19.67 (19.60–19.72) | 6.50, 6.49, 6.49, 6.50, 6.52, 6.53 | 0.49, 0.48, 0.48, 0.48, 0.49, 0.52 | 128 |
| B — host 0.5B float (`MINDOS_LM_INT8=off`) | 13.77, 13.95, 14.04, 14.01, 13.98, 13.99 | 13.99 (13.95–14.04) | 9.30, 9.17, 9.12, 9.14, 9.16, 9.15 | 0.80, 0.82, 0.79, 0.80, 0.79, 0.83 | 128 |
| B — host 7B int8 (`MINDOS_LM_INT8=all`) | 1.98, 1.98, 1.98, 1.98, 1.98, 1.98 | 1.98 (1.98–1.98) | 63.59, 63.70, 63.54, 63.48, 63.48, 63.53 | 7.16, 7.18, 7.13, 7.12, 7.12, 7.13 | 126 |
| B — host 7B float (`MINDOS_LM_INT8=off`) | 0.87, 0.87, 0.85, 0.86, 0.87, 0.84 | 0.86 (0.84–0.87) | 145.59, 145.27, 149.03, 145.84, 145.18, 150.30 | 11.03, 10.74, 10.86, 10.83, 10.82, 10.97 | 126 |
| C — Ollama 0.5B, configured CPU-only | 20.15, 19.88, 19.92, 20.01, 20.04, 20.00 | 19.97 (19.88–20.04) | 6.353, 6.438, 6.426, 6.396, 6.389, 6.400 | 37 tok, 0.644 s cold; 0.052–0.061 s warm | 128 |
| C — Ollama 7B, configured CPU-only | 2.34, 2.34, 2.32, 2.32, 2.33, 2.32 | 2.33 (2.32–2.34) | 54.809, 54.793, 55.204, 55.115, 54.860, 55.125 | 37 tok, 6.784 s cold; 0.442–0.449 s warm | 128 |

The 0.5B host int8 and float ids are identical (128/128); on 0.5B int8 gives 19.67 vs 13.99 tok/s
(+40.6%). On 7B, six int8 and six float host runs produced 126/126 identical ids and identical output
text; int8 gives 1.98 vs 0.86 tok/s, a 2.31× gain (+131.5%). Ollama cold load was 0.89 s for 0.5B and
17.48 s for 7B; later prefill times hit Ollama's prompt cache. Ollama version `0.40.25` was recorded
in the saved environment notes.

Comparisons: on 0.5B, Linux host int8 19.67 vs current Windows host int8 22.40 is −12.2%, vs current
Mind OS 19.78 is −0.6%, and vs Linux Ollama 19.97 is 98.5% (Ollama about 1.5% faster). On 7B, Linux
host int8 1.98 vs current Windows host 2.36 is −16.1%, vs current Mind OS 2.18 is −9.2%, and vs
Ollama 2.33 is 85.0% (Ollama about 1.18× faster); 7B int8 vs float is 2.31× (+131.5%). The Windows
and Linux sessions are different, so the host-OS difference is within the recorded session drift and
is not a controlled Windows vs Linux decomposition yet.

### ASUS Q505U (Core i5-8250U), current-version Mind OS 1.0.1 A (Windows host)

Mind OS 1.0.1 build stamped `2026-12-23T09:32Z` was run from the flashed boot stick with
`chat --ids --log`. `BOOT.LOG` records Core i5-8250U, 12416 MB total / 11938 MB usable RAM, 8
logical CPUs online, HWP 1, turbo 1, GOP 1920x1080 BGR, secure boot off, terminal ready at 6802 ms.
`QWEN.GGUF` (397,808,000 B) SHA-256 is `20693AEB02C63304E263A72453B6AB89E1C700A87C6948CAC523AC1E6F7CADE0`,
matching the campaign model. The 7B log names `7b.gguf` (SHA-256 `60E05F2100071479F596B964F89F510F057CE397EA22F2833A0CFE029BFC2463`,
same file across all machines) and produced 126 tokens at EOS. The log prints `speed` in floored
tenths; the table gives `tokens / decode time` to two decimals from the logged decode time and the
shown one-decimal value in parentheses.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A - Mind OS 1.0.1 0.5B int8 | 19.91 (19.9), 19.84 (19.8), 20.19 (20.1), 20.16 (20.1), 19.48 (19.4), 19.22 (19.1) | 19.78 (19.22-20.19) | 6.43, 6.45, 6.34, 6.35, 6.57, 6.66 | 0.51, 0.54, 0.50, 0.50, 0.51, 0.56 | 128 |
| A - Mind OS 1.0.1 7B int8 | 2.20 (2.1), 2.21 (2.2), 2.21 (2.2), 2.18 (2.1), 2.17 (2.1), 2.14 (2.1) | 2.18 (2.14-2.21) | 57.32, 57.12, 56.97, 57.82, 58.17, 59.00 | 6.78, 6.93, 6.52, 6.91, 7.21, 6.93 | 126 |

The 0.5B ids are identical (128/128) across all six turns with context 144/2048; the 7B ids are
identical (126/126) across all six turns with context 142/2048. The logged one-decimal warm means
are 19.70 on 0.5B and 2.14 on 7B. Against the Q505U Linux host current-kernel series, Mind OS 0.5B
19.78 vs host int8 19.67 is +0.6% and 7B 2.18 vs host int8 1.98 is +10.1%. Against Linux Ollama
0.5B 19.97 and 7B 2.33, Mind OS reaches 99.0% and 93.6%; against clean Windows Ollama 22.27 and
2.93 it reaches 88.8% and 74.4%. Sessions differ, so these are observed differences, not a
controlled host-OS decomposition. Per-run values are recorded in the table; raw log files are not
included in this repository.

### ASUS Q505U (Core i5-8250U), current-version Windows host B

The current host harness (SHA-256 `487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`,
633,856 B, `backend : avx2`) was run on the Q505U under Windows 10 Home 22H2 build 19045.6466
(Core i5-8250U 1.60 GHz, 1.80 GHz, 12.0 GB RAM with 11.9 GB usable) with clean logs. The earlier
host binary (SHA-256 `DA14D0D4...`) logs are separate and excluded from the current-version series.
Model SHA-256 values for 0.5B and 7B match the campaign models.
Six requests per series, one discarded warm-up, five measured runs, same prompt and settings.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - host 0.5B int8 (`MINDOS_LM_INT8=all`) | 22.38, 22.22, 22.34, 22.50, 22.46, 22.50 | 22.40 (22.22-22.50) | 5.72, 5.76, 5.73, 5.69, 5.70, 5.69 | 0.47 x6 | 128 |
| B - host 0.5B float (`MINDOS_LM_INT8=off`) | 16.04, 16.08, 16.10, 16.02, 16.02, 15.88 | 16.02 (15.88-16.10) | 7.98, 7.96, 7.95, 7.99, 7.99, 8.06 | 0.78, 0.79, 0.78, 0.78, 0.78, 0.78 | 128 |
| B - host 7B int8 (`MINDOS_LM_INT8=all`) | 2.35, 2.36, 2.38, 2.35, 2.32, 2.37 | 2.36 (2.32-2.38) | 53.55, 53.28, 52.95, 53.72, 54.33, 53.25 | 6.40, 6.22, 6.12, 6.15, 6.23, 6.15 | 126 |
| B - host 7B float (`MINDOS_LM_INT8=off`) | 0.96, 0.94, 0.94, 0.94, 0.94, 0.94 | 0.94 (0.94-0.94) | 131.10, 133.90, 133.96, 134.25, 134.38, 134.50 | 10.15, 10.36, 10.53, 10.42, 10.58, 10.67 | 126 |

The host 0.5B int8 and float ids are identical (128/128 across all 12 runs) and match the Mind OS
1.0.1 logs; the 7B int8 and float runs produced 126/126 identical ids and match the Mind OS 1.0.1
logs. On 0.5B int8 gives 22.40 vs 16.02 tok/s (+39.8%); on 7B int8 gives 2.36 vs 0.94 tok/s
(2.51x, +150.8%). Host int8 reaches 100.6% of clean Windows Ollama on 0.5B (22.40 vs 22.27) and
80.4% on 7B (2.36 vs 2.93). Against the current Q505U Linux host int8 19.67 (0.5B) and 1.98 (7B),
the Windows host gives +13.9% and +18.8%; float gives +14.5% and +9.2% (16.02 vs 13.99, 0.94 vs
0.86). Against Mind OS 1.0.1 A on the same laptop (19.78 and 2.18), the Windows host is faster by
13.2% on 0.5B and 8.3% on 7B. Sessions and environments differ, so Windows vs Linux host and host
vs Mind OS differences are observed, not decomposed.

### Core i5-11400F (MSI B560M-A Pro), current-version host and Ollama (Windows 11)

This series repeats the host and Ollama arms on the current host engine and Ollama build. Environment:
Windows 11 Pro build 26300, Core i5-11400F (6 cores, 12 logical CPUs), 32 GiB RAM, balanced power
scheme, the shared `mindlm-host` build (SHA-256 `487B76F7...`), `backend: avx2`, Ollama `0.40.25`.
Model SHA-256 values match the campaign models. Six requests per series, one discarded warm-up,
five measured runs, same prompt and settings. Windows host compiler version and flags were not
logged; the binary SHA-256, size and backend line are recorded.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - host 0.5B int8 (`MINDOS_LM_INT8=all`) | 30.74, 31.21, 31.20, 31.33, 31.01, 31.25 | 31.20 (31.01-31.33) | 4.16, 4.10, 4.10, 4.09, 4.13, 4.10 | 0.33 x6 | 128 |
| B - host 0.5B float (`MINDOS_LM_INT8=off`) | 21.88, 21.87, 21.94, 21.92, 21.94, 21.89 | 21.91 (21.87-21.94) | 5.85, 5.85, 5.83, 5.84, 5.83, 5.85 | 0.55, 0.56, 0.55, 0.55, 0.55, 0.56 | 128 |
| B - host 7B int8 (`MINDOS_LM_INT8=all`) | 3.33, 3.35, 3.35, 3.34, 3.35, 3.35 | 3.35 (3.34-3.35) | 37.80, 37.63, 37.66, 37.69, 37.62, 37.64 | 4.37, 4.33, 4.32, 4.33, 4.33, 4.32 | 126 |
| B - host 7B float (`MINDOS_LM_INT8=off`) | 1.35, 1.35, 1.34, 1.35, 1.35, 1.34 | 1.35 (1.34-1.35) | 93.38, 93.59, 94.04, 93.42, 93.42, 93.85 | 7.01, 6.94, 6.90, 6.89, 6.87, 6.87 | 126 |
| C - Ollama 0.5B, configured CPU-only | 32.17, 32.30, 32.55, 32.05, 32.23, 32.30 | 32.29 (32.05-32.55) | 3.979, 3.963, 3.933, 3.994, 3.972, 3.962 | 37 tok, 0.330 s cold; 0.032-0.033 s warm | 128 |
| C - Ollama 7B, configured CPU-only | 4.33, 4.40, 4.41, 4.40, 4.41, 4.41 | 4.41 (4.40-4.41) | 29.534, 29.096, 29.054, 29.080, 29.020, 29.000 | 37 tok, 2.911 s cold; 0.230-0.235 s warm | 128 |

The host 0.5B int8 and float ids are identical (128/128 across all 12 runs); int8 gives 31.20 vs
21.91 tok/s (+42.4%). On 7B, int8 and float host runs produced 126/126 identical ids; int8 gives
3.35 vs 1.35 tok/s (2.49x, +148.7%). Host int8 reaches 96.6% of Ollama on 0.5B (31.20 vs 32.29) and
76.0% on 7B (3.35 vs 4.41). Ollama cold load was 1.58 s for 0.5B and 3.81 s for 7B. Per-run values are recorded in the
table; raw log files are not included in this repository.

### Core i5-11400F (MSI B560M-A Pro), current-version Mind OS 1.0.1 A (Windows host)

Mind OS 1.0.1 build stamped `2026-12-23T10:41Z` was run from the flashed boot stick with
`chat --ids --log`; `MINDOS.LOG` session is 2026-12-23 12:59:04. `QWEN.GGUF` SHA-256 matches the
campaign model; the 7B log names `7b.gguf` and produced 126 tokens at EOS. As on the Q505U, the log
prints `speed` in floored tenths; the table gives `tokens / decode time` to two decimals from the
logged decode time and the shown one-decimal value in parentheses.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A - Mind OS 1.0.1 0.5B int8 | 30.84 (30.8), 31.14 (31.0), 31.14 (31.0), 31.07 (31.0), 31.14 (31.0), 31.14 (31.1) | 31.13 (31.07-31.14) | 4.15, 4.11, 4.11, 4.12, 4.11, 4.11 | 0.33 x6 | 128 |
| A - Mind OS 1.0.1 7B int8 | 3.44 (3.4), 3.44 (3.4), 3.44 (3.4), 3.44 (3.4), 3.44 (3.4), 3.44 (3.4) | 3.44 (3.44-3.44) | 36.66, 36.63, 36.62, 36.62, 36.62, 36.62 | 4.12, 4.15, 4.12, 4.14, 4.12, 4.15 | 126 |

All six 0.5B runs produced 128/128 identical ids with context 144/2048; all six 7B runs produced
126/126 identical ids with context 142/2048; response text was identical across turns. The logged
one-decimal warm means are 31.02 on 0.5B and 3.40 on 7B. Against the current i5-11400F host int8
31.20 (0.5B) and 3.35 (7B), Mind OS gives 31.13 (-0.2%) and 3.44 (+2.7%). Against current Ollama
32.29 and 4.41, Mind OS reaches 96.4% and 78.0%. This build includes the 1.0.1 chat `--log`,
long-file pager and chat prompt fixes, with MindLM unchanged from 1.0.0. Per-run values are
recorded in the table; raw log files are not included in this repository.

### Core i5-11400F (MSI B560M-A Pro), current-version Linux host B and Ollama C

Environment: Ubuntu 26.04.1 LTS, kernel `7.0.0-48-generic`, Intel Core i5-11400F (6 cores, 12
threads, lscpu snapshot 72% scaling, max 4400 MHz, min 800 MHz), 32 GiB RAM (31 GiB visible) and
4 GiB swap, Linux root on an external USB 3 drive, Rust/Cargo 1.100.1, `backend : avx2`,
`mindlm-host` built from the same source (Linux binary hash not recorded separately), Ollama
`0.40.25`. The i5 session notes do not repeat a host binary SHA-256; the model files were the
campaign files on the same disk and flash drive used on all machines, and their SHA-256 values were
verified identical on every machine. `power.txt` records profile `performance`, governor
`powersave`, EPP `performance`, `no_turbo=0`; after the 0.5B run coretemp package was 36°C (cores
32-36°C). Active snapshots: package 54°C after Ollama 0.5B, 56°C during 7B int8 (cores 35-56°C),
53°C during 7B float (cores 35-53°C), 35°C after Ollama 7B (cores 32-35°C). Active frequency during
runs was not logged. Six requests per series, one discarded warm-up, five measured runs, same
prompt and settings.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - host 0.5B int8 (`MINDOS_LM_INT8=all`) | 32.34, 32.71, 32.88, 32.94, 32.76, 32.69 | 32.80 (32.69-32.94) | 3.96, 3.91, 3.89, 3.89, 3.91, 3.92 | 0.31 x6 | 128 |
| B - host 0.5B float (`MINDOS_LM_INT8=off`) | 22.76, 22.93, 22.92, 22.89, 22.95, 22.76 | 22.89 (22.76-22.95) | 5.62, 5.58, 5.58, 5.59, 5.58, 5.62 | 0.51 x6 | 128 |
| B - host 7B int8 (`MINDOS_LM_INT8=all`) | 3.49, 3.53, 3.52, 3.52, 3.50, 3.53 | 3.52 (3.50-3.53) | 36.11, 35.72, 35.80, 35.80, 35.98, 35.74 | 4.05, 4.01, 4.01, 4.00, 4.03, 4.01 | 126 |
| B - host 7B float (`MINDOS_LM_INT8=off`) | 1.38, 1.37, 1.40, 1.41, 1.41, 1.38 | 1.39 (1.37-1.41) | 91.32, 92.11, 89.71, 89.57, 89.66, 91.35 | 7.03, 6.74, 7.05, 7.04, 7.02, 7.10 | 126 |
| C - Ollama 0.5B, configured CPU-only | 37.25, 37.28, 37.48, 37.10, 36.71, 37.02 | 37.12 (36.71-37.48) | 3.436, 3.434, 3.415, 3.450, 3.487, 3.458 | 37 tok, 0.287 s cold; 0.028-0.029 s warm | 128 |
| C - Ollama 7B, configured CPU-only | 4.38, 4.38, 4.38, 4.37, 4.37, 4.37 | 4.37 (4.37-4.38) | 29.236, 29.239, 29.255, 29.273, 29.268, 29.273 | 37 tok, 2.696 s cold; 0.230-0.236 s warm | 128 |

The host 0.5B int8 and float runs produced 128/128 identical ids across all 12 runs; the 7B int8
and float runs produced 126/126 identical ids across all 12 runs. On 0.5B int8 gives 32.80 vs
22.89 tok/s (+43.3%); on 7B int8 gives 3.52 vs 1.39 tok/s (2.53x, +152.5%). Host int8 reaches
88.4% of Linux Ollama on 0.5B (32.80 vs 37.12) and 80.5% on 7B (3.52 vs 4.37). Linux host is
+5.1% above the Windows host int8 on both models (32.80 vs 31.20, 3.52 vs 3.35); float is +4.5%
and +3.5% (22.89 vs 21.91, 1.39 vs 1.35). Against Mind OS 1.0.1 A (31.13/3.44), the Linux host is
ahead by 5.4% on 0.5B and 2.3% on 7B. Linux Ollama is +15.0% above Windows Ollama on 0.5B (37.12
vs 32.29) and -0.7% below on 7B (4.37 vs 4.41). Ollama cold load was 10.326 s for 0.5B and 142.483 s
for 7B (warm reloads 0.000-0.001 s). Per-run values are recorded in the table; raw log files are not
included in this repository.

### ASUS Prime B450M-A II (Ryzen 5 5500), current-version Windows host B and Ollama C

The current host harness (SHA-256
`487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`, 633,856 B, `backend : avx2`)
and Ollama `0.40.25` were run on the Ryzen 5 5500 under Windows 11 Pro 26H2 build `26300.10253`
(3.60 GHz, 16.0 GB RAM with 15.8 GB usable, NVIDIA GTX 1070 8GB). Model SHA-256 values match the
campaign models: `QWEN.GGUF` `20693AEB...F7CADE0` and `7b.gguf` `60E05F21...BFC2463`. Six requests
per series, one discarded warm-up, five measured runs, same prompt and settings. The executable
SHA-256 was checked to match the stick binary hash above.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - host 0.5B int8 (`MINDOS_LM_INT8=all`) | 30.48, 30.19, 30.44, 29.34, 30.48, 30.42 | 30.17 (29.34-30.48) | 4.20, 4.24, 4.20, 4.36, 4.20, 4.21 | 0.30 x6 | 128 |
| B - host 0.5B float (`MINDOS_LM_INT8=off`) | 20.42, 20.57, 20.60, 20.74, 20.64, 20.47 | 20.60 (20.47-20.74) | 6.27, 6.22, 6.21, 6.17, 6.20, 6.25 | 0.59, 0.59, 0.59, 0.59, 0.58, 0.59 | 128 |
| B - host 7B int8 (`MINDOS_LM_INT8=all`) | 3.42, 3.53, 3.53, 3.52, 3.50, 3.50 | 3.52 (3.50-3.53) | 36.81, 35.74, 35.70, 35.76, 36.03, 35.98 | 4.12, 4.17, 4.14, 4.12, 4.12, 4.14 | 126 |
| B - host 7B float (`MINDOS_LM_INT8=off`) | 1.23, 1.24, 1.23, 1.24, 1.24, 1.22 | 1.23 (1.22-1.24) | 102.20, 101.76, 102.40, 101.93, 101.73, 102.98 | 6.95, 6.95, 7.05, 7.05, 7.02, 7.05 | 126 |
| C - Ollama 0.5B, configured CPU-only | 30.83, 30.66, 30.64, 31.08, 30.84, 31.00 | 30.84 (30.64-31.08) | 4.152, 4.175, 4.177, 4.119, 4.151, 4.129 | 37 tok, 0.489 s cold; 0.033-0.035 s warm | 128 |
| C - Ollama 7B, configured CPU-only | 3.98, 4.00, 3.85, 3.94, 3.93, 4.00 | 3.94 (3.85-4.00) | 32.193, 32.015, 33.233, 32.508, 32.609, 32.028 | 37 tok, 3.381 s cold; 0.248-0.259 s warm | 128 |

The host 0.5B int8 and float runs produced 128/128 identical ids across all 12 runs and identical
output text; the 7B int8 and float runs produced 126/126 identical ids and identical output text.
On 0.5B int8 gives 30.17 vs 20.60 tok/s (+46.4%); on 7B int8 gives 3.52 vs 1.23 tok/s (2.85x,
+184.9%). Host int8 reaches 97.8% of Ollama on 0.5B (30.17 vs 30.84) and 89.3% on 7B (3.52 vs
3.94). Ollama cold load was 1.534 s for 0.5B and 4.058 s for 7B; later requests reloaded in
0.005-0.006 s. The Ollama JSON logs do not include a GPU flag; the timings are consistent with
CPU-only execution, and no separate `ollama ps` or environment log was saved. Per-run values are
recorded in the table; raw log files are not included in this repository.

### ASUS Prime B450M-A II (Ryzen 5 5500), current-version Linux host B and Ollama C

Environment: Ubuntu 26.04.1 LTS, kernel `7.0.0-48-generic`, AMD Ryzen 5 5500 (6 cores, 12 threads,
max 4268.6 MHz, 14 GiB visible RAM and 4 GiB swap), Linux root on an external USB 3 drive, Rust and
Cargo 1.100.1, `backend : avx2`, `mindlm-host` built from the same source (Linux binary size and
SHA-256 not recorded separately), Ollama `0.40.25`, power profile `balanced`, governor `powersave`, EPP
`balance_performance`; idle `k10temp` Tctl was 49.8°C and 51.6°C, active temperature and frequency
were not logged. Model files were the campaign files on the same disk and flash drive used across
all machines, with SHA-256 values verified identical on every machine (`QWEN.GGUF`
`20693AEB...F7CADE0` and `7b.gguf` `60E05F21...BFC2463`). Six requests per series, one discarded
warm-up, five measured runs, same prompt and settings.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - host 0.5B int8 (`MINDOS_LM_INT8=all`) | 29.71, 29.82, 29.92, 29.88, 29.82, 29.88 | 29.86 (29.82-29.92) | 4.31, 4.29, 4.28, 4.28, 4.29, 4.28 | 0.30, 0.31, 0.30, 0.30, 0.30, 0.30 | 128 |
| B - host 0.5B float (`MINDOS_LM_INT8=off`) | 19.89, 19.75, 19.52, 20.03, 19.88, 20.00 | 19.84 (19.52-20.03) | 6.44, 6.48, 6.56, 6.39, 6.44, 6.40 | 0.58, 0.59, 0.67, 0.59, 0.59, 0.58 | 128 |
| B - host 7B int8 (`MINDOS_LM_INT8=all`) | 3.37, 3.37, 3.37, 3.38, 3.38, 3.38 | 3.38 (3.37-3.38) | 37.41, 37.34, 37.34, 37.26, 37.31, 37.26 | 4.18, 4.16, 4.19, 4.18, 4.18, 4.16 | 126 |
| B - host 7B float (`MINDOS_LM_INT8=off`) | 1.18, 1.22, 1.22, 1.22, 1.22, 1.22 | 1.22 (1.22-1.22) | 106.74, 103.03, 103.08, 103.39, 103.33, 102.90 | 7.92, 7.18, 7.22, 7.18, 7.18, 7.18 | 126 |
| C - Ollama 0.5B, configured CPU-only | 33.13, 33.26, 33.19, 33.30, 33.16, 33.10 | 33.20 (33.10-33.30) | 3.863, 3.848, 3.856, 3.844, 3.860, 3.867 | 37 tok, 0.423 s cold; 0.029-0.032 s warm | 128 |
| C - Ollama 7B, configured CPU-only | 3.71, 3.72, 3.75, 3.73, 3.76, 3.76 | 3.74 (3.72-3.76) | 34.520, 34.412, 34.169, 34.334, 34.023, 34.043 | 37 tok, 4.382 s cold; 0.265-0.275 s warm | 128 |

The host 0.5B int8 and float runs produced 128/128 identical ids across all 12 runs and match the
Windows host ids; the 7B int8 and float runs produced 126/126 identical ids and match the Windows
host ids. On 0.5B int8 gives 29.86 vs 19.84 tok/s (+50.5%); on 7B int8 gives 3.38 vs 1.22 tok/s
(2.77x, +177.0%). Host int8 reaches 89.9% of Ollama on 0.5B (29.86 vs 33.20) and 90.4% on 7B
(3.38 vs 3.74). Ollama cold load was 15.149 s for 0.5B and 192.368 s for 7B (an outlier; warm
reloads were 0.001 s for 0.5B and 0.083-0.483 s for 7B), and the JSON logs do not record a GPU
flag. Windows host int8 is +1.0%/+4.1% above Linux host on 0.5B/7B (30.17 vs 29.86, 3.52 vs 3.38),
and float is +3.9%/+0.8% (20.60 vs 19.84, 1.23 vs 1.22). Windows Ollama is 30.84/3.94 against
Linux Ollama 33.20/3.74: Linux is +7.7% ahead on 0.5B and Windows is +5.3% ahead on 7B. Per-run
values are recorded in the table; raw log files are not included in this repository.

### ASUS Prime B450M-A II (Ryzen 5 5500), current Mind OS 1.0.1 A (Windows host)

Mind OS 1.0.1 build stamped `2026-12-23T10:41Z` (`MINDOS.LOG` session 2026-12-23 19:31:25) was run
from the flashed boot stick with `chat --ids --log`. `BOOT.LOG` records AMD
Ryzen 5 5500, 16402 MB total / 15924 MB usable RAM, 79 memory descriptors, GOP 1920x1080 BGR,
secure boot off, HWP 0, turbo 0, terminal ready at 8039 ms. `QWEN.GGUF` and `7b.gguf` are the same
campaign models used on every machine, with SHA-256 values verified identical; the 7B log names
`7b.gguf` and produced 126 tokens at EOS. The log prints `speed` in floored tenths; the table gives `tokens / decode time` to two
decimals from the logged decode time and the shown one-decimal value in parentheses.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A - Mind OS 1.0.1 0.5B int8 | 31.45 (31.3), 31.60 (31.5), 31.60 (31.5), 31.92 (31.9), 31.60 (31.5), 31.76 (31.7) | 31.70 (31.60-31.92) | 4.07, 4.05, 4.05, 4.01, 4.05, 4.03 | 0.30, 0.30, 0.29, 0.30, 0.30, 0.29 | 128 |
| A - Mind OS 1.0.1 7B int8 | 3.86 (3.8), 3.86 (3.8), 3.86 (3.8), 3.86 (3.8), 3.86 (3.8), 3.88 (3.8) | 3.86 (3.86-3.88) | 32.65, 32.62, 32.62, 32.62, 32.62, 32.51 | 3.72, 3.69, 3.72, 3.69, 3.72, 3.67 | 126 |

The 0.5B ids are identical (128/128) across all six turns with context 144/2048; the 7B ids are
identical (126/126) across all six turns with context 142/2048; both match the Linux and Windows
host ids. The logged one-decimal warm means are 31.62 on 0.5B and 3.80 on 7B. Mind OS is +6.2% on
0.5B and +14.2% on 7B over the Linux host int8 (31.70 vs 29.86; 3.86 vs 3.38), and +5.1%/+9.7%
over the Windows host int8 (31.70 vs 30.17; 3.86 vs 3.52). Against Ollama it reaches 95.5%/103.2%
of the Linux runs (33.20/3.74) and 102.8%/98.0% of the Windows runs (30.84/3.94). This build has
MindLM unchanged from 1.0.0. Per-run values are recorded in the table; raw log files are not
included in this repository.

### MacBook Pro Late 2011, battery-connected validation (current)

Current measurements on the MacBook Pro A1286 Late 2011 with the battery connected: Core i7-2760QM
@ 2.40 GHz, 4 cores / 8 threads, max 3500 MHz, min 800 MHz, 8 GB DDR3, GOP 1440x900; the lscpu
snapshot showed 61% scaling after the 0.5B run and 83% during the 7B int8 run; CPU has AVX but no
AVX2, so the SSE4.1/float tier is used and int8 and float are the same kernel tier; inference is
single-threaded. Linux environment: Ubuntu 26.04.1 LTS, kernel `7.0.0-48-generic`, Rust/Cargo
1.100.1, 7.2 GiB visible RAM and 4 GiB swap, Linux root on an external USB 3 drive, `backend :
sse4.1`, Ollama `0.40.25`, power profile `performance`, governor `schedutil`, `no_turbo=0`,
`platform_profile`/EPP unavailable. `power.txt` collected after the 0.5B run records BAT0 11.90 V,
32.3°C, 491 mA, `coretemp` package 56°C and fans 2003/2000 RPM. `sensors7b-int.txt` collected
during the 7B int8 run records fans 4217/4224 RPM, `coretemp` package 92°C (cores 74-92°C) and
BAT0 11.97 V, 32.8°C, 490 mA; `power-7b-int.txt` records power profile `performance` and
`no_turbo=0` (its governor line is absent there; `system.txt` records `schedutil`). Active
frequency during runs was not logged. Model outputs and ids match the campaign models. Six
requests per series, one discarded warm-up, five measured runs, same prompt and settings.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - Linux host 0.5B int8 (`MINDOS_LM_INT8=all`) | 6.23, 6.10, 5.98, 6.14, 5.91, 5.92 | 6.01 (5.91-6.14) | 20.56, 20.97, 21.42, 20.85, 21.67, 21.62 | 1.86, 1.79, 1.80, 1.79, 1.83, 1.90 | 128 |
| B - Linux host 0.5B float (`MINDOS_LM_INT8=off`) | 6.20, 5.25, 6.05, 6.16, 6.08, 5.21 | 5.75 (5.21-6.16) | 20.66, 24.38, 21.16, 20.77, 21.07, 24.56 | 1.79, 1.79, 1.82, 1.79, 1.79, 1.79 | 128 |
| B - Linux host 7B int8 (`MINDOS_LM_INT8=all`) | 0.46, 0.45, 0.45, 0.45, 0.45, 0.45 | 0.45 (0.45-0.45) | 275.26, 279.02, 281.09, 280.36, 279.99, 279.78 | 18.25, 18.07, 18.07, 18.39, 18.38, 18.43 | 126 |
| B - Linux host 7B float (`MINDOS_LM_INT8=off`) | 0.45, 0.38, 0.45, 0.45, 0.45, 0.45 | 0.44 (0.38-0.45) | 279.41, 335.46, 279.13, 278.74, 281.00, 277.52 | 18.36, 18.41, 18.41, 18.26, 18.30, 18.33 | 126 |
| C - Ollama 0.5B, configured CPU-only | 12.07, 11.95, 11.94, 11.97, 11.97, 11.94 | 11.95 (11.94-11.97) | 10.604, 10.708, 10.718, 10.698, 10.695, 10.721 | 37 tok, 1.557 s cold; 0.087-0.088 s warm | 128 |
| C - Ollama 7B, configured CPU-only | 1.41, 1.36, 1.35, 1.35, 1.33, 1.35 | 1.35 (1.33-1.36) | 91.073, 93.863, 94.908, 94.939, 95.960, 94.787 | 37 tok, 16.972 s cold; 0.742-0.765 s warm | 128 |
| A - Mind OS 1.0.1 0.5B int8 | 5.52 (5.5), 5.45 (5.4), 4.92 (4.9), 5.05 (5.0), 4.89 (4.8), 4.81 (4.8), 5.30 (5.3) | 5.02 (4.81-5.45) | 23.20, 23.48, 26.02, 25.35, 26.18, 26.59, 24.14 | 2.18, 2.22, 2.34, 2.34, 2.20, 2.39, 2.26 | 128 |
| A - Mind OS 1.0.1 7B int8 | 0.37 (0.3), 0.36 (0.3), 0.38 (0.3), 0.38 (0.3), 0.38 (0.3), 0.37 (0.3) | 0.37 (0.36-0.38) | 341.50, 352.80, 331.77, 335.60, 332.60, 344.77 | 25.07, 25.06, 25.21, 24.18, 25.69, 23.93 | 126 |

All four host series produced identical ids across all 12 int8/float runs on each model: 128/128 on
0.5B and 126/126 on 7B, matching the campaign models. On 0.5B int8 6.01 vs float 5.75 (+4.5%,
same SSE4.1/float tier; two slower float runs), on 7B int8 0.45 vs float 0.44 (+2.3%, one slower
float run of 0.38, same tier). Host int8 reaches 50.3% of Ollama on 0.5B (6.01 vs 11.95) and 33.3%
on 7B (0.45 vs 1.35). Ollama cold load was 16.463 s for 0.5B and 170.290 s for 7B; warm reloads
were 0.001 s and 0.001-0.003 s. Compared with the battery-disconnected series below, the
battery-connected results are consistently about 4x higher: 0.5B host int8 1.48 -> 6.01 (4.06x,
+306.1%) and float 1.48 -> 5.75 (3.89x, +288.5%), 7B host int8 0.11 -> 0.45 (4.09x, +309.1%) and
float 0.11 -> 0.44 (4.00x, +300.0%), Ollama 0.5B 3.03 -> 11.95 (3.94x, +294.4%) and 7B 0.36 -> 1.35
(3.75x, +275.0%). The first MacBook series below were power-limited and are superseded.

Mind OS 1.0.1 build stamped `2026-12-23T10:41Z` (`MINDOS.LOG` session 2001-01-01 00:01:45;
`BOOT.LOG` records Intel Core i7-2760QM, 8183 MB total / 8026 MB usable RAM, 8 logical CPUs, GOP
1440x900 BGR, HWP 0, turbo 1, terminal ready at 9689 ms) was run from the flashed stick with
`chat --ids --log`; the 0.5B log has seven turns (first discarded; turns 2-6 measured, turn 7
repeats 5.30) and the 7B log has six. The 0.5B ids are identical (128/128) across all seven turns
and match the Linux host; 7B ids are identical (126/126) across all six turns and match the Linux
host and campaign. Mind OS reaches 42.0% of Ollama on 0.5B (5.02 vs 11.95) and 27.4% on 7B (0.37
vs 1.35); the Linux host int8 is +19.7% above Mind OS on 0.5B (6.01 vs 5.02) and +21.6% on 7B
(0.45 vs 0.37). The battery-connected Mind OS 0.5B result is 3.51x (+251.0%) above the old
battery-disconnected 1.43 tok/s and 4.65x above the old 1.08 tok/s portability run. Per-run values
are recorded in the table; raw log files are not included in this repository.

### Host kernel microbenchmark (2026-12-25, current)

A controlled host microbenchmark compares the float AVX2 and int8 AVX2 kernels of `mindlm-core` on
identical byte streams. Command: `mindlm-host microbench --mib 128 --runs 5 --passes 4`. For each
quantized type the tool builds a deterministic 128 MiB weight buffer (rows of 256 elements), runs
one discarded warm-up and five measured series of four passes with the same input vector, and
reports the mean and range of the series. Both modes read the same buffer; the only controlled
change is the kernel instruction path (float AVX2 versus int8 AVX2). The tool requires the AVX2
backend. Environment: Windows 11 Pro build 26300, Core i5-11400F (6 cores / 12 threads, 2.60 GHz),
cargo/rustc 1.102.0-nightly, release profile (`opt-level=3`, `lto=thin`, `codegen-units=1`),
`mindlm-host` binary SHA-256 `3779907D315A88DA73834289B70DFEF3D5018C3B6B84212BB6601780B0343262`
(647,168 B), `backend: avx2`, single thread. Two independent sessions were recorded; the table gives
the mean across the two sessions and the speedup range across sessions.

| Type | Float AVX2 GB/s | Int8 AVX2 GB/s | Float ns/block | Int8 ns/block | Int8 speedup |
|---|---:|---:|---:|---:|---:|
| Q4_0 | 7.04 | 11.02 | 2.56 | 1.64 | 1.56-1.57x |
| Q5_0 | 6.82 | 9.67 | 3.23 | 2.28 | 1.41-1.43x |
| Q8_0 | 14.14 | 17.64 | 2.41 | 1.93 | 1.24-1.25x |
| Q4_K | 4.76 | 10.84 | 30.27 | 13.29 | 2.23-2.33x |
| Q6_K | 6.00 | 11.82 | 35.05 | 17.78 | 1.93-2.01x |

Because the memory traffic is identical and the int8 path raises streaming throughput for every
type — most strongly on Q4_K and Q6_K, which dominate the 7B model — the float kernels on this host
are limited by instruction throughput rather than memory bandwidth. The microbenchmark uses
synthetic weights on one host; hardware performance counters and a separate memory-bandwidth
ceiling measurement were not part of this run. Raw session logs with environment metadata were
recorded for this pass (not included in the repository).

### Observed comparisons

- Same engine A vs B: current i5 0.5B 31.13 vs 31.20 (-0.2%) and 7B 3.44 vs 3.35 (+2.7%); current
  Q505U Windows host 0.5B 19.78 vs 22.40 (-11.7%) and 7B 2.18 vs 2.36 (-7.6%). Current Ryzen Mind
  OS 1.0.1 A gives 31.70/3.86 against Windows host 30.17/3.52 (+5.1%/+9.7%) and Linux host
  29.86/3.38 (+6.2%/+14.2%), so Mind OS is faster on Ryzen for both current hosts. The host is
  faster on the Q505U laptop, equal or mixed on the i5, and slower on the Ryzen; the environment
  difference is platform-dependent and is not a measured OS kernel cost.

- Linux host validation on Q505U (Ubuntu 26.04.1 LTS, kernel 7.0.0-48): 0.5B int8 19.67 vs float
  13.99 (+40.6%, 128/128 ids identical); 7B int8 1.98 vs float 0.86 (+131.5%, 126/126 ids
  identical); Linux 0.5B int8 19.67 vs current Windows host int8 22.40 (−12.2%); Linux 0.5B int8
  19.67 vs current Mind OS 19.78 (−0.6%); Linux 0.5B int8 19.67 vs Ollama 19.97 (98.5%); Linux 7B
  int8 1.98 vs current Windows host 2.36 (−16.1%); Linux 7B int8 1.98 vs current Mind OS 2.18
  (−9.2%); Linux 7B int8 1.98 vs Ollama 2.33 (85.0%). The host-OS difference on 0.5B is within the
  recorded session drift and is not a controlled OS-cost measurement.

- Current-version Ryzen 5 5500 Linux host and Ollama: 0.5B int8 29.86 vs float 19.84 (+50.5%,
  128/128 ids identical across all 12 runs), 7B int8 3.38 vs float 1.22 (2.77x, +177.0%, 126/126
  ids identical across all 12 runs); all ids match the Windows host and Mind OS 1.0.1 A. Ollama
  0.40.25 gives 33.20 on 0.5B and 3.74 on 7B, so host int8 reaches 89.9% and 90.4% of Linux
  Ollama; Windows host int8 is +1.0%/+4.1% above Linux host, and Windows float is +3.9%/+0.8%.
  Linux Ollama is +7.7% above Windows Ollama on 0.5B (33.20 vs 30.84), while Windows Ollama is
  +5.3% above Linux on 7B (3.94 vs 3.74).

- Current-version i5-11400F Windows host and Ollama: 0.5B int8 31.20 vs float 21.91 (+42.4%, 128/128
  ids identical), 7B int8 3.35 vs float 1.35 (2.49x, +148.7%, 126/126 ids identical); Ollama 0.40.25
  gives 32.29 on 0.5B and 4.41 on 7B, so host int8 reaches 96.6% and 76.0% of Ollama.

- Current-version i5-11400F Linux host and Ollama: 0.5B int8 32.80 vs float 22.89 (+43.3%, 128/128
  ids identical across all 12 runs), 7B int8 3.52 vs float 1.39 (2.53x, +152.5%, 126/126 ids
  identical across all 12 runs); backend `avx2`, model SHA-256 values verified identical across all
  machines. Linux Ollama 0.40.25 gives 37.12 on 0.5B and 4.37 on 7B, so host int8 reaches 88.4% and
  80.5% of Linux Ollama.
  Linux host int8 is +5.1% above Windows host int8 on both models (32.80 vs 31.20, 3.52 vs 3.35)
  and float is +4.5%/+3.5% (22.89 vs 21.91, 1.39 vs 1.35). Against Mind OS 1.0.1 A (31.13/3.44),
  Linux host is ahead by 5.4%/2.3%. Linux Ollama is +15.0% above Windows on 0.5B (37.12 vs 32.29)
  and -0.7% below Windows on 7B (4.37 vs 4.41).

- Current-version i5-11400F Mind OS 1.0.1 A (`chat --ids --log`): 0.5B 31.13 tok/s
  (logged one-decimal mean 31.02, 128/128 identical ids) and 7B 3.44 tok/s (logged 3.40, 126/126
  identical ids). Mind OS is -0.2% against current host int8 on 0.5B (31.13 vs 31.20), +2.7% on 7B
  (3.44 vs 3.35), 96.4% of current Ollama on 0.5B (32.29) and 78.0% on 7B (4.41).

- Current-version Ryzen 5 5500 Windows host and Ollama: 0.5B int8 30.17 vs float 20.60 (+46.4%,
  128/128 ids identical across all 12 runs), 7B int8 3.52 vs float 1.23 (2.85x, +184.9%, 126/126
  ids identical across all 12 runs); Ollama 0.40.25 gives 30.84 on 0.5B and 3.94 on 7B, so host
  int8 reaches 97.8% and 89.3% of Ollama.

- Current-version Ryzen 5 5500 Mind OS 1.0.1 A (`chat --ids --log`): 0.5B 31.70
  tok/s (logged one-decimal mean 31.62, 128/128 identical ids) and 7B 3.86 tok/s (logged 3.80,
  126/126 identical ids); ids match both hosts. Mind OS is +5.1% on 0.5B and +9.7% on 7B against
  the Windows host int8 (30.17/3.52), +6.2%/+14.2% against the Linux host int8 (29.86/3.38),
  102.8%/98.0% of Windows Ollama (30.84/3.94) and 95.5%/103.2% of Linux Ollama (33.20/3.74).

- Current-version Q505U Mind OS 1.0.1 A (`chat --ids --log`): 0.5B 19.78 tok/s
  (logged one-decimal mean 19.70, 128/128 identical ids) and 7B 2.18 tok/s (logged 2.14, 126/126
  identical ids). Mind OS 0.5B is +0.6% over Linux host int8 19.67 and 99.0% of Linux Ollama 19.97;
  7B is +10.1% over Linux host int8 1.98 and 93.6% of Linux Ollama 2.33; against clean Windows
  Ollama it reaches 88.8% (0.5B) and 74.4% (7B).

- Current-version Q505U Windows host B (SHA-256 `487B76F7...`, `backend : avx2`): 0.5B
  int8 22.40 vs float 16.02 (+39.8%, 128/128 identical ids), 7B int8 2.36 vs float 0.94 (2.51x,
  +150.8%, 126/126 identical ids); ids match Mind OS 1.0.1. Host int8 reaches 100.6% of Windows
  Ollama on 0.5B (22.40 vs 22.27) and 80.4% on 7B (2.36 vs 2.93); against the Q505U Linux host
  current int8 19.67/1.98 it is +13.9%/+18.8%; against Mind OS 1.0.1 A 19.78/2.18 the host is
  faster by 13.2%/8.3%.

- Ollama C on Q505U Windows vs Linux (clean runs): Windows 0.5B 22.27 vs Linux 19.97 (+11.5%), Windows
  7B 2.93 vs Linux 2.33 (+25.8%). On Ryzen, Windows Ollama C is 30.84 on 0.5B and 3.94 on 7B, while
  Linux Ollama is 33.20/3.74. On i5-11400F, Windows Ollama is 32.29/4.41 and Linux Ollama is
  37.12/4.37; Linux is +15.0% ahead on 0.5B and Windows is +0.8% ahead on 7B.

- Engine mode on the host: current i5 Windows 31.20 vs 21.91 (+42.4%) and 7B 3.35 vs 1.35 (+148.7%);
  current i5 Linux 32.80 vs 22.89 (+43.3%) and 7B 3.52 vs 1.39 (2.53x, +152.5%); current Q505U
  Windows 0.5B 22.40 vs 16.02 (+39.8%) and 7B 2.36 vs 0.94 (+150.8%); current Q505U Linux 0.5B
  19.67 vs 13.99 (+40.6%) and 7B 1.98 vs 0.86 (2.31x, +131.5%); current Ryzen 5 5500 Windows 0.5B
  30.17 vs 20.60 (+46.4%) and 7B 3.52 vs 1.23 (2.85x, +184.9%) and Linux 0.5B 29.86 vs 19.84
  (+50.5%) and 7B 3.38 vs 1.22 (2.77x, +177.0%) - the K-quant-heavy 7B model gains far more from
  int8 than 0.5B, consistent with the instruction-bound float kernels.

- MindLM vs llama.cpp (i5-11400F Windows/Linux, Q505U Windows/Linux and Ryzen 5 5500 Windows/Linux): current
  i5 Windows 0.5B OS 31.13 / C 32.29 = 96.4% and host B 31.20 / C 32.29 = 96.6%; current i5 Windows
  7B OS 3.44 / C 4.41 = 78.0% and host B 3.35 / C 4.41 = 76.0%. Current i5 Linux 0.5B OS 31.13 / C
  37.12 = 83.9% and host B 32.80 / C 37.12 = 88.4%; current i5 Linux 7B OS 3.44 / C 4.37 = 78.7%
  and host B 3.52 / C 4.37 = 80.5%. On Q505U Linux 0.5B, current host int8 19.67 / C 19.97 = 98.5%
  and current Mind OS 19.78 / C 19.97 = 99.0%; on 7B, host int8 1.98 / C 2.33 = 85.0%. On Q505U
  Windows 0.5B, current host B 22.40 / 22.27 =
  100.6%, and current Mind OS 1.0.1 A gives 19.78 / 22.27 = 88.8%; 7B current host B 2.36 / 2.93 =
  80.4%, current Mind OS 1.0.1 A gives 2.18 / 2.93 = 74.4% against Windows Ollama and 2.18 / 2.33 =
  93.6% against Linux Ollama. On the current Ryzen 5 5500 Windows host, host int8 reaches 97.8% of
  Windows Ollama on 0.5B (30.17/30.84) and 89.3% on 7B (3.52/3.94); on Linux it reaches 89.9%
  (29.86/33.20) and 90.4% (3.38/3.74) of Linux Ollama. Mind OS 1.0.1 A on Ryzen reaches 102.8%/98.0%
  of Windows Ollama and 95.5%/103.2% of Linux Ollama. Parity with llama.cpp is not reached on the
  i5-11400F or on the Ryzen 5 5500 hosts; on i5 Linux the host reaches 88.4%/80.5% and Mind OS
  83.9%/78.7% of Linux Ollama; Mind OS on Ryzen is within 4.5% of Linux Ollama on 0.5B
  and exceeds it on 7B in this session; on the Q505U 0.5B the host gap is about 1.5% on Linux, the
  host matches Windows Ollama, and the Mind OS gap is about 11.2% on Windows. On i5-11400F the
  Linux host reaches 88.4%/80.5% of Linux Ollama and Mind OS reaches 83.9%/78.7%, so parity with
  llama.cpp is not reached on that machine either.

- Equivalence: on 0.5B both engines generated 128 tokens; on 7B Mind OS and the host generated 126
  tokens at EOS while Ollama generated 128; the OS text was compared visually with the host output
  and matched on both models. A verification run of the build with `--ids` produced token-id
  sequences identical to the host: 128/128 ids on 0.5B (context 144) and 126/126 ids on 7B
  (context 142).

- Session drift: series were measured in separate sessions; the 1.1.0 control check below compares
  its means with the separate-session 1.0.1 campaign means. Compare arms within one session where
  possible.

### Protocol notes

- The generation histories of OS `chat` and the host are aligned (prompt tokens are included in the
  repetition-penalty window); token counts match as above.
- The protocol cap is 128 new tokens: OS `chat QWEN.GGUF -v -n 128` matches host `--max-tokens 128`.
- Host mode is explicit only through `MINDOS_LM_INT8`; it must be `all` for B and recorded as `off`
  only for the float control. Neither `chat -v` on OS nor host prints the int8 mask.
- Full token-id (`--ids`) equivalence is verified on the flashed 1.0.0 release build and on the
  1.0.1 campaign builds, and matches the host ids (128/128 on 0.5B, 126/126 on 7B); the Linux Q505U
  1.0.0 host and the current i5, Q505U and Ryzen Windows/Linux hosts also match int8 and float ids
  128/128 on 0.5B and 126/126 on 7B. Current Windows/Linux hosts, Ollama C and Mind OS 1.0.1 A are
  measured on all three campaign machines, with MacBook validation also complete. Ollama's 7B series
  generated 128 tokens while MindLM stopped at EOS after 126; Ollama prefill used a 37-token chat
  template while MindLM used 16 prompt tokens. The saved Ollama JSON logs do not include a backend or
  GPU flag; CPU-only execution is configured (`num_gpu 0`, `num_thread 1`) but not independently
  logged on Windows.
- Early 1.1.0 pre-release builds on 2026-12-25 and 2026-12-26 temporarily carried app versions
  `1.0.x` (`chat 1.0.1` and `chat 1.0.2` in the Llama 3.2 and Gemma 3 logs). On 2026-12-26 the
  app version scheme was reset to independent `0.1.x` values starting at `chat 0.1.1` and
  `shell 0.1.1`, so later logs and the 1.1.0 release use `chat 0.1.1` to `0.1.11`.

### Llama 3.2 1B live check (2026-12-26, Mind OS 1.1.0 pre-release)

Single interactive session on the MSI B560M-A Pro with Core i5-11400F, build stamped
`2026-12-25T22:46Z` (`chat 1.0.1`, early app-version scheme, see Protocol notes; OS 1.1.0 pre-release), model read from an internal NTFS volume (`807,694,464 B`, SHA-256 above) in a
single 1709-run `$ATTRIBUTE_LIST` file (`BOOT.LOG`: 11 data segments, 1709 runs). `chat llama.gguf`
answered four turns: 128 tokens in 7.03 s (18.1 tok/s, prefill 18 tokens 0.71 s), 128 in 7.16 s
(17.8 tok/s, prefill 13 tokens 0.52 s), 128 in 7.31 s (17.5 tok/s, prefill 17 tokens 0.70 s) and
96 in 5.56 s (17.2 tok/s, prefill 18 tokens 0.77 s); context grew from 146 to 546 of 2048 tokens.
Host sanity check on the same machine: `MINDOS_LM_INT8=all` and float produced identical first 32
token ids, 17.44 vs 7.45 tok/s. This is a live check, not a five-run controlled series; the raw
interactive log is not included in the repository.

## 1.1.0 control check (2026-12-28)

This control check was run on the MSI B560M-A Pro (Core i5-11400F, 6 cores / 12 threads, 32 GiB RAM)
on 2026-12-28 under Windows 11 Pro, Ubuntu 26.04.1 LTS and Mind OS 1.1.0. It is separate from the
1.0.1 campaign above and does not replace its tables in `docs/PAPER.md`.

### Windows host control

On Windows 11 Pro build 26300, the `mindlm-host` binary built from the 1.1.0 `vendor/mindlm-host`
(755,200 B, SHA-256 `1D893EFC60318850AD87674FEFEDD50B73DFD117FF3332FBA5CA0C3D3B452F1E`) was compared
in the same session with the 1.0.1 campaign Windows binary (633,856 B, SHA-256
`487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`), using the same model files
(`QWEN2.GGUF` `20693AEB...`, `7B.GGUF` `60E05F21...`), campaign prompt
`Write a Rust function that adds two numbers`, settings
(`--max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids`),
one thread and `MINDOS_LM_INT8=all` or `off`. Six runs per series, first discarded, five measured.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| 1.0.1 binary, 0.5B int8 | 30.45, 30.39, 30.42, 30.30, 30.23, 30.19 | 30.31 (30.19-30.42) | 4.20, 4.21, 4.21, 4.23, 4.23, 4.24 | 0.34, 0.35, 0.34, 0.34, 0.34, 0.34 | 128 |
| 1.0.1 binary, 0.5B float | 21.38, 21.53, 21.69, 21.39, 21.57, 21.57 | 21.55 (21.39-21.69) | 5.99, 5.94, 5.90, 5.98, 5.93, 5.93 | 0.56 x6 | 128 |
| 1.0.1 binary, 7B int8 | 3.25, 3.23, 3.24, 3.21, 3.23, 3.24 | 3.23 (3.21-3.24) | 38.76, 39.00, 38.90, 39.25, 38.98, 38.93 | 4.47, 4.46, 4.51, 4.46, 4.50, 4.45 | 126 |
| 1.1.0 binary, 0.5B int8 | 29.76, 30.24, 28.17, 30.13, 30.44, 30.36 | 29.87 (28.17-30.44) | 4.30, 4.23, 4.54, 4.25, 4.21, 4.22 | 0.35, 0.34, 0.33, 0.34, 0.34, 0.33 | 128 |
| 1.1.0 binary, 0.5B float | 21.06, 21.35, 18.50, 20.94, 21.10, 21.09 | 20.60 (18.50-21.35) | 6.08, 5.99, 6.92, 6.11, 6.07, 6.07 | 0.65, 0.57, 0.58, 0.57, 0.59, 0.67 | 128 |
| 1.1.0 binary, 7B int8 | 3.14, 3.21, 3.20, 3.24, 3.02, 3.28 | 3.19 (3.02-3.28) | 40.79, 39.88, 40.03, 39.49, 42.41, 39.00 | 4.79, 4.60, 4.72, 4.55, 4.49, 4.42 | 128 |

In the same session the 1.1.0 host binary was 1.4% slower on 0.5B int8, 4.4% slower on 0.5B float
(one run at 18.50 tok/s; the other four were 20.94-21.35) and 1.2% slower on 7B int8 than the
same-session 1.0.1 binary. Against the 1.0.1 campaign Windows host arms measured in a different
session (31.20/21.91/3.35 tok/s, tables above), the 1.1.0 host means are 4.3%/6.0%/4.8% lower;
sessions and builds differ, so that cross-session gap includes session drift. On 0.5B the 1.1.0
int8 and float runs produced the same 128 token ids as each other and as the 1.0.1 binary (128/128).
On 7B the 1.1.0 runs produced 128 tokens and diverged from the 1.0.1 126-token sequence at token 41
(zero-based index 40); the 1.1.0 sampler applies the repetition penalty once per distinct token
rather than once per occurrence (see Fixed settings), which can change greedy ids near ties.

### Linux host control

On Ubuntu 26.04.1 LTS with kernel `7.0.0-48-generic`, a fresh `mindlm-host` 1.1.0 build was run on
the same MSI B560M-A Pro with Core i5-11400F (6 cores / 12 threads, lscpu snapshot 71% scaling, max
4400 MHz, min 800 MHz), 30 GiB total RAM (26 GiB free, 28 GiB available) and 4 GiB swap, Linux root
on an external USB 3 drive, Rust/Cargo 1.100.1 and `backend: avx2`. Power settings were profile
`performance`, governor `powersave`, EPP `performance` and `no_turbo=0`; active frequency was not
logged. Sensors showed a 43°C initial package, 54°C after the 7B float series and 56°C after the 7B
int8 series; these are post-run snapshots, not active temperatures. The Linux host binary size and
SHA-256 were not recorded separately in this session; the model files were the campaign files on
the same disk and flash drive used on all machines, and their SHA-256 values were verified
identical on every machine. Runs used the standard
`docs/REPRODUCE.md` command:
`--max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids`
with prompt `Write a Rust function that adds two numbers`, one thread and `MINDOS_LM_INT8=all` or
`off`. Six runs per series, first discarded, five measured.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| 1.1.0 Linux binary, 0.5B int8 | 32.83, 32.76, 32.61, 32.99, 32.93, 33.02 | 32.86 (32.61-33.02) | 3.90, 3.91, 3.93, 3.88, 3.89, 3.88 | 0.31 x6 | 128 |
| 1.1.0 Linux binary, 0.5B float | 23.13, 23.11, 23.08, 23.01, 23.11, 23.11 | 23.08 (23.01-23.11) | 5.53, 5.54, 5.55, 5.56, 5.54, 5.54 | 0.51, 0.51, 0.51, 0.50, 0.51, 0.51 | 128 |
| 1.1.0 Linux binary, 7B int8 | 3.46, 3.54, 3.56, 3.58, 3.53, 3.55 | 3.55 (3.53-3.58) | 37.00, 36.19, 35.97, 35.75, 36.22, 36.07 | 4.03, 4.05, 4.05, 4.00, 4.07, 4.05 | 128 |
| 1.1.0 Linux binary, 7B float | 1.31, 1.37, 1.41, 1.41, 1.40, 1.38 | 1.39 (1.37-1.41) | 97.34, 93.19, 91.06, 91.09, 91.73, 92.48 | 7.48, 6.75, 6.76, 6.57, 6.82, 6.77 | 128 |

Within each model all six runs of both modes produced identical 128/128 ids, and int8 and float
matched each other. The ids also match the 1.1.0 Windows host control exactly (128/128 on both
models). Against the separate-session 1.0.1 campaign Linux host means (32.80/22.89/3.52/1.39 tok/s,
tables above), the 1.1.0 Linux host means are +0.2%/+0.8%/+0.9%/+0.0% before rounding, within 1%;
sessions and builds differ, so this is a cross-session comparison, not an interleaved A/B. On 7B the
1.1.0 runs produce 128 tokens from the same repetition-penalty dedup change described above.

### Bare-metal Mind OS control

The flashed Mind OS 1.1.0 build is stamped `2026-12-28T15:48Z` (app `chat 0.1.11`); its
`BOOTX64.EFI` is 2,354,176 B, SHA-256
`E45728623BBF0AC1EF7F4F8A55E7682C5070FA0B9CCE5745F557E777CF945A0C`. The model files are the campaign
files (`QWEN2.GGUF` `20693AEB...`, `7B.GGUF` `60E05F21...`), on the same disk and flash drive used on
all machines, with SHA-256 values verified identical on every machine. Runs used `-n 128`, `--ids`,
`--log` and effective sampling recorded in the chat log as
`temperature=0.00 top_p=1.00 top_k=20 seed=42 repeat_penalty=1.30 repeat_last_n=96 profile=custom`.
The boot log for the session records terminal ready at 11,843 ms and the final model processes
exiting with status 0x0 before a requested reboot. Six turns per model, first discarded, five
measured; the chat log prints speed in floored tenths, so the table gives `tokens / decode time` to
two decimals from the logged decode time and the shown one-decimal value in parentheses.

| Arm | All six runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| Mind OS 1.1.0, 0.5B int8 | 31.30 (31.2), 31.68 (31.6), 31.60 (31.5), 31.60 (31.5), 31.60 (31.5), 31.60 (31.5) | 31.62 (31.60-31.68) | 4.09, 4.04, 4.05, 4.05, 4.05, 4.05 | 0.33 x6 | 128 |
| Mind OS 1.1.0, 7B int8 | 3.48 (3.4) x6 | 3.48 (3.48-3.48) | 36.81, 36.76, 36.76, 36.76, 36.76, 36.76 | 4.12, 4.15, 4.13, 4.14, 4.15, 4.14 | 128 |

Within each model the generated ids were identical across all six turns (128/128 for 0.5B and
128/128 for 7B). Both models used the prompt `Write a rust function that adds two numbers` (lowercase
`r`), whereas the 1.0.1 campaign used `Write a Rust function that adds two numbers`; the case
difference changes the prompt token ids and therefore the generated sequence. A 1.1.0 host run with
the same lowercase prompt reproduced the Mind OS token ids exactly (128/128 on both models). Because
the prompt case differs from the campaign and only the i5-11400F was re-run, the controlled tables
in `docs/PAPER.md` remain the 1.0.1 campaign.

## Historical and pilot observations

The observations below are retained for provenance and are not part of the controlled comparison table.

### Release 1.0.0 update (Q5_0 kernel)

The 1.0.0 release adds a faster int8 kernel for Q5_0 weights used by the 0.5B model. In a
same-session host comparison on the i5-11400F with the same model, prompt and settings, 0.5B decode
with the 1.0.0 kernel gave six runs of 29.57, 28.90, 29.07, 29.31, 29.43 and 29.53 tok/s against
paired earlier-kernel runs of 28.12 and 28.27 tok/s (about +4%); an isolated Q5_0 dot microbenchmark
on real model rows moved from about 9.9 to 11.1 GB/s. The 7B model contains no Q5_0 tensors: its
measurements and token ids are unchanged (the 1.0.0 host still matches 126/126 ids).

The 0.5B Q5_0 kernel changes the floating-point accumulation order, so greedy token ids can diverge
from the earlier kernel late in an answer while Mind OS and the host use the same kernel. A live
check of the flashed 1.0.0 build on the i5-11400F matched the 1.0.0 host on both models: 0.5B
128/128 ids (context 144; one run: prefill 0.33 s, decode 4.46 s, display 28.6 tok/s) and 7B
126/126 ids (context 142; first cold run: prefill 4.15 s, decode 40.23 s, display 3.1 tok/s). The
screenshot caption in the README records one earlier single 1.0.0 run on the i5-11400F: 128 tokens
in 4.14 s (30.9 tokens/s as displayed); it is an illustrative single run, not part of the five-run
table.

### Context-length scaling and theme overhead (pilot, single series, before HUD background LUT)

This first series was taken before the HUD background LUT optimization. A pilot run outside the
five-run A/B/C campaign measured how decode speed falls as the chat context
grows, and compared the two terminal themes. Settings: Qwen2.5-Coder-0.5B-Instruct Q4_K_M, one core
of the MSI B560M-A Pro / Core i5-11400F, Mind OS 1.0.0 (build stamp recorded in the run's
`BOOT.LOG`), one thread. The same prompt `Write a Rust function that adds two numbers` was sent
repeatedly without `reset`; each answer generated up to 128 new tokens, so the context grew by
about 147 tokens per turn (`context` below is the context used as reported by `chat -v`). HUD and
classic were each measured once in one series; the values are tokens/s.

| Context (tokens) | HUD (tok/s) | Classic (tok/s) | Classic - HUD |
|---:|---:|---:|---:|
| 145 | 30.0 | 31.3 | 1.3 |
| 292 | 29.4 | 30.8 | 1.4 |
| 439 | 28.9 | 30.4 | 1.5 |
| 586 | 28.8 | 30.0 | 1.2 |
| 733 | 28.5 | 29.5 | 1.0 |
| 880 | 28.0 | 29.1 | 1.1 |
| 1027 | 27.5 | 28.7 | 1.2 |
| 1174 | 27.2 | 28.2 | 1.0 |
| 1321 | 26.6 | 27.7 | 1.1 |
| 1468 | 26.2 | 27.3 | 1.1 |
| 1615 | 25.9 | 26.9 | 1.0 |
| 1762 | 25.5 | 26.5 | 1.0 |
| 1909 | 25.2 | 26.1 | 0.9 |
| 2048 | 25.0 | 25.7 | 0.7 |

Observations from this single series: from 145 to 2048 context tokens, HUD fell from 30.0 to 25.0
tok/s (-16.7%) and classic from 31.3 to 25.7 tok/s (-17.9%); classic was faster by 0.7-1.5 tok/s
(mean about 1.1 tok/s) at every point, consistent with the cheaper flat background and no HUD
corners. The prefix continues until the 2048-token context limit; `reset` clears the context and
returns the starting speed. This is a pilot, not a five-run series: theme order, thermal state,
turbo and session drift were not controlled, so the values are not a replacement for the campaign
tables above. An earlier pre-optimization HUD observation in the same conversation reached about
20.7 tok/s at context 1896; that series reaches 25.2 tok/s at 1909 (HUD) and 26.1 tok/s
(classic) in this single series.

### HUD background LUT follow-up (pilot, single series)

A second single-series pilot on the same machine, model, prompt, settings and context growth (~146
tokens per turn) repeated the theme comparison with the compile-time HUD background color table.
HUD and classic were again measured once each; the values are tokens/s.

| Context (tokens) | HUD (tok/s) | Classic (tok/s) | Classic - HUD |
|---:|---:|---:|---:|
| 144 | 30.7 | 31.3 | 0.6 |
| 290 | 30.1 | 30.8 | 0.7 |
| 436 | 29.7 | 30.4 | 0.7 |
| 582 | 29.4 | 29.9 | 0.5 |
| 728 | 29.0 | 29.5 | 0.5 |
| 874 | 28.7 | 28.7 | 0.0 |
| 1020 | 28.3 | 28.7 | 0.4 |
| 1166 | 27.8 | 28.2 | 0.4 |
| 1312 | 27.3 | 27.8 | 0.5 |
| 1458 | 27.0 | 27.3 | 0.3 |
| 1604 | 26.5 | 26.9 | 0.4 |
| 1750 | 26.0 | 26.5 | 0.5 |
| 1896 | 25.7 | 25.8 | 0.1 |
| 2042 | 25.4 | 25.7 | 0.3 |

Relative to the first series, HUD improved by 0.4-0.8 tok/s across the range, while classic ranged
from -0.4 to +0.1 tok/s and was mostly unchanged. The classic-minus-HUD gap shrank from 0.7-1.5 tok/s (mean about 1.1) to
0.0-0.7 tok/s (mean about 0.4), so the HUD theme remains the default and its remaining cost is close
to run-to-run variation. HUD fell from 30.7 to 25.4 tok/s (-17.3%) and classic from 31.3 to 25.7 tok/s
(-17.9%) as context grew; this decay is attention work, not background drawing. Like the first
series, this is one single run per theme, not a five-run campaign.

### Post-16-bit-KV context run (pilot, single series)

A third single-series run repeated the same prompt, settings and context growth (~146 tokens per
turn) on the flashed 1.0.0 build that includes the HUD background LUT and the 16-bit KV cache.
HUD was measured first immediately after boot and classic second, with no `reset` between turns;
the values are tokens/s.

| Context (tokens) | HUD (tok/s) | Classic (tok/s) | Classic - HUD |
|---:|---:|---:|---:|
| 144 | 29.3 | 31.3 | 2.0 |
| 290 | 28.8 | 30.8 | 2.0 |
| 436 | 28.6 | 30.5 | 1.9 |
| 582 | 28.2 | 30.1 | 1.9 |
| 728 | 27.9 | 29.7 | 1.8 |
| 874 | 27.6 | 29.3 | 1.7 |
| 1020 | 27.3 | 29.1 | 1.8 |
| 1166 | 27.0 | 28.7 | 1.7 |
| 1312 | 26.8 | 28.4 | 1.6 |
| 1458 | 26.6 | 26.9 | 0.3 |
| 1604 | 26.8 | 26.8 | 0.0 |
| 1750 | 26.8 | 27.5 | 0.7 |
| 1896 | 26.8 | 27.1 | 0.3 |
| 2042 | 26.6 | 26.8 | 0.2 |

At the long end (1750-2042 tokens) both themes are 0.8-1.3 tok/s faster than in the second series
(HUD 26.6-26.8 vs 25.4-26.0, classic 26.8-27.5 vs 25.7-26.5), which is consistent with the 16-bit
cache reducing attention work, though the host validation above saw the same change within
run-to-run variation and this is only one live series. The short-context difference is not stable:
HUD is 1.1-1.4 tok/s lower than the second series while classic is unchanged within 0.2 tok/s,
the classic series drops sharply from 28.4 at 1312 to 26.9 at 1458 and then partly recovers, and
the themes converge near 26.8 tok/s at the long end. With HUD strictly first after boot and classic
second, run order, thermal state or frequency drift can explain that pattern; it should not be read
as a code regression. The classic-minus-HUD gap is 1.8-2.0 tok/s at 144-728, 1.6-1.9 at 874-1312
and 0.0-0.7 at 1458-2042 (overall mean about 1.3 tok/s); HUD remains the default as the official
identity, and the theme cost needs controlled repeated runs before drawing a new conclusion.

### 16-bit KV cache validation (host)

The 1.0.0 engine stores KV cache entries as 16-bit floats on AVX2 CPUs (with hardware F16C
conversion) and keeps the 32-bit cache on older CPUs. Paired host builds of the earlier 32-bit-cache
and 16-bit-cache engine were compared on the i5-11400F, one thread, with the same model, prompt,
greedy settings and seed. With the float kernels, 0.5B short-prompt 128-token answers matched
128/128 ids (decode 21.05 vs 21.06 tok/s); a 1373-token prompt with 16 new tokens matched 16/16 ids
(decode 19.43 vs 20.03 tok/s, a single-run +3%); 7B matched 16/16 ids. With the int8 kernels used
by Mind OS (`MINDOS_LM_INT8=all`), 0.5B prefill was unchanged (0.34 s short, 30.4 s for 1373
prompt tokens), short decode was 29.8 vs 29.6 tok/s and long decode was 26.5 vs 26.4 tok/s (within
run-to-run variation); 7B matched 16/16 ids at 3.17 vs 3.16 tok/s. The 16-bit cache halves KV memory
and adds no measurable conversion cost, but greedy ids can diverge late on int8 near-ties: on the
0.5B short answer the first difference was at token 95 (33/128 positions after it) and on the
long prompt at token 27 of the 128-token run, while the answers stayed coherent. The cache is
selected once per model load from CPU capability; non-AVX2 CPUs keep the 32-bit path rather than
paying scalar half conversion. BF16 was not used because it has fewer mantissa bits than F16 for
the bounded KV values and lacks the same hardware conversion support.

### Earlier MacBook portability check (battery disconnected)


The original portability check on Mind OS 1.0.0 was one 0.5B `chat` run on a 2011 MacBook Pro
(Core i7-2760QM @ 2.40 GHz, 8 GB RAM, 8 logical CPUs, GOP 1440x900): prefill 16 tokens in 8.11 s,
128 tokens in 118.29 s (display 1.0 tok/s; 128/118.29 = 1.08 tok/s), context 144/2048, RAM 458 MB
of 7.8 GB after loading the 379 MB model. The boot log shows heap below 4 GiB
(`0x40200000..0x40600000`), EHCI USB working, all 8 logical CPUs online, the boot drive mounted by
VFS and the terminal ready at 8.06 s. Shell commands, Ring 3 programs, the editor and file
creation on the FAT stick were exercised on the same machine as a functional check. The earlier
portability run was made with the battery disconnected.

#### Superseded MacBook runs (battery disconnected)

The earlier MacBook series below were made with the battery disconnected and are kept only as raw
history; they are not used in clean comparisons.

| Arm | All runs, tok/s | 5 measured mean (min-max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B - Linux host 0.5B int8 (`MINDOS_LM_INT8=all`) | 1.47, 1.48, 1.48, 1.48, 1.48, 1.48 | 1.48 (1.48-1.48) | 87.18, 86.48, 86.50, 86.56, 86.59, 86.52 | 10.10, 7.86, 7.91, 7.84, 7.87, 7.83 | 128 |
| B - Linux host 0.5B float (`MINDOS_LM_INT8=off`) | 1.47, 1.48, 1.48, 1.48, 1.48, 1.48 | 1.48 (1.48-1.48) | 86.93, 86.49, 86.47, 86.47, 86.56, 86.38 | 8.04, 7.83, 7.92, 7.83, 7.84, 7.85 | 128 |
| B - Linux host 7B int8 (`MINDOS_LM_INT8=all`) | 0.11, 0.11, 0.09, 0.11, 0.11, 0.11 | 0.11 (0.09-0.11) | 1134.65, 1134.01, 1379.16, 1133.77, 1133.12, 1136.30 | 80.43, 80.16, 80.19, 79.26, 78.92, 80.42 | 126 |
| B - Linux host 7B float (`MINDOS_LM_INT8=off`) | 0.11 x6 | 0.11 (0.11-0.11) | 1132.62, 1130.37, 1134.51, 1137.41, 1128.40, 1133.15 | 80.58, 80.71, 80.26, 80.65, 80.44, 79.88 | 126 |
| C - Ollama 0.5B, CPU-only | 3.03, 3.02, 3.03, 3.03, 3.02, 3.04 | 3.03 (3.02-3.04) | 42.289, 42.366, 42.306, 42.309, 42.328, 42.122 | 37 tok, 6.495 s cold; 0.330-0.343 s warm | 128 |
| C - Ollama 7B, CPU-only | 0.36 x6 | 0.36 (0.36-0.36) | 357.026, 356.888, 357.335, 357.451, 357.141, 357.117 | 37 tok, 72.688 s cold; 2.780-2.834 s warm | 128 |
| A - Mind OS 1.0.1 0.5B int8 | 1.42 (1.4), 1.43 (1.4) x6 | 1.43 (1.43-1.43) | 89.89, 89.69, 89.72, 89.72, 89.71, 89.71, 89.71 | 8.06, 7.68, 8.02, 7.55, 8.04, 7.70, 8.07 | 128 |

Mind OS 1.0.1 build of 2026-12-23 (`BOOT.LOG`: i7-2760QM, 8183 MB total / 8026 MB usable RAM, GOP
1440x900 BGR, HWP 0, turbo 1, terminal ready 8092 ms); its 0.5B log contains seven turns of which
the first is discarded and turns 2-6 are measured; 128/128 ids match the Linux host and campaign.
Old battery-disconnected comparisons (not clean): Linux host 0.5B 1.48 vs Mind OS 1.43 (+3.5%
host), Ollama 3.03 (host 48.9% of Ollama, Mind OS 47.2%); 7B Linux host 0.11 vs Ollama 0.36 (host
29.6% of Ollama).

### Earlier float-engine baseline

The pre-int8 host baseline was 23.98 tok/s (23.88–24.06) with 16 tokens / 0.37 s prefill on the
i5-11400F; Ollama was 33.43 tok/s (33.30–33.64), 37 tokens / 0.37 s cold prefill. The host arm was
re-measured after removing the Q5_0 to Q8_0 load-time repack: Mind OS reads Q5_0 weights directly from
the zero-copy mapping, so the host now uses the same kernel path (23.54 tok/s with the repack, 23.98
without; less memory traffic and identical code on both sides). Removing the repack cut memory traffic
by about half for the Q5_0 tensors but changed speed by only 1.9%, so the engine was
instruction-bound, not bandwidth-bound.

Bottleneck check (i5-11400F, one thread, same model): MindLM decoded about 11.8 billion weights per second
on the 0.5B model (23.98 tok/s x 0.494 B parameters) and about 9.6 billion on the 7B model (1.32 tok/s x 7.25 B);
llama.cpp through Ollama reached about 16.5 billion on 0.5B (33.43 tok/s) and about 35 billion on 7B
(4.85 tok/s, short sample). With the same 0.5B model, Ollama with `num_gpu 0` gives 35.69 tok/s at
`num_thread 1` and 84.21 tok/s at `num_thread 6` (2.36x, effective ~33.5 GB/s of the ~35-42 GB/s
practical dual-channel DDR4-3200 bandwidth); prompt eval rises from 102.9 to 325.0 tok/s. These
numbers motivate a controlled microbenchmark of instruction-bound kernels and thread-scaling
measurements; confirming instruction-bound behaviour requires a controlled microbenchmark (fixed
bytes, varying instruction count) or hardware counters; the controlled host microbenchmark above now
covers the instruction-bound check, while thread-scaling measurement remains future work.

Ollama loaded the 0.5B model with 345.65 MiB of tensors, a 24.00 MiB KV cache for 2048 cells and
37.51 MiB of compute buffers, all in host RAM (`size_vram: 0`); the prompt cache was 1.92 MiB per
conversation.

## Commands

Mind OS (arm A):

```text
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128 --ids
chat QWEN.GGUF --temp 0 --top-p 1.0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 -v -n 128 --ids --log LOGS\RUN1.TXT
```

`-v` prints the model size and the free memory after loading, then for every answer the prefill time,
the generated tokens and the tokens-per-second line. `-n N` / `--max-tokens N` stops the answer at N
new tokens; without it the answer runs to the model's stop token or the context limit. `--ids` / `-i`
prints the generated token ids on a separate `ids` line. Use the same `N` as the host for the speed
table; for text/ids equivalence run both without a cap (or with a cap above EOS) and compare the full
output.

Host MindLM (arm B). Build the harness from `vendor/mindlm-host` with
`cargo build --release --manifest-path vendor/mindlm-host/Cargo.toml --target x86_64-pc-windows-msvc`
(this uses the same `vendor/mindlm-core` sources as Mind OS; pass
`--target x86_64-unknown-linux-gnu` on Linux because the repository's `.cargo/config.toml` selects
the UEFI target for the OS build). On Windows run the built
`vendor\mindlm-host\target\x86_64-pc-windows-msvc\release\mindlm-host.exe`:

```powershell
$env:MINDOS_LM_INT8 = "all"
.\vendor\mindlm-host\target\x86_64-pc-windows-msvc\release\mindlm-host.exe chat MODEL.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
```

`MINDOS_LM_INT8=off` selects the float kernels for comparison; `all` selects the int8 kernels for
Q4_0/Q5_0/Q8_0/Q4_K/Q5_K/Q6_K, the same int8 set `chat` enables on Mind OS. Without the variable the host uses
the float kernels. Record the `backend` line, the `MINDOS_LM_INT8` setting and the binary SHA-256
with every run. On Linux the same command uses the built binary:

```bash
MINDOS_LM_INT8=all ./vendor/mindlm-host/target/x86_64-unknown-linux-gnu/release/mindlm-host chat MODEL.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
MINDOS_LM_INT8=off ./vendor/mindlm-host/target/x86_64-unknown-linux-gnu/release/mindlm-host chat MODEL.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
```

llama.cpp through Ollama, CPU only (arm C): API `/api/generate` with `stream: false` and options
`num_gpu: 0`, `num_thread: 1`, `num_predict: 128`, `num_ctx: 2048`, `temperature: 0`, `seed: 42`,
`repeat_penalty: 1.3`, `repeat_last_n: 96`; read `prompt_eval_count`/`prompt_eval_duration` for prefill
and `eval_count`/`eval_duration` for decode. The text UI equivalent is:

```text
/set parameter num_gpu 0
/set parameter num_thread 1
/set parameter num_predict 128
Write a Rust function that adds two numbers
```

## Storage observations

These are single-run engineering observations, not a repeated benchmark series; no raw log archive
was kept for them. They are used only as qualitative notes in `docs/PAPER.md`.

- ASUS Q505U `PM951` NVMe, Mind OS `bench 256`: 789 MiB/s; `bench 4`: 121.8 MiB/s. The drive is the
  practical limit; no repeated runs or per-run raw logs were recorded.
- QEMU/OVMF bench: AHCI about 1015 MiB/s, NVMe about 640 MiB/s, ATA PIO about 5.5 MiB/s and xHCI USB
  about 57 MiB/s (single observations in the emulator bench).
- 379 MB flash-to-flash copy on the i5-11400F: 125 s total, with read 56.4 s, write 69.0 s and
  prepare about 0.5 s after in-place cluster reuse.
- 397 MB copy to a clean 8 GB JetFlash (i5-11400F, 0.1.31): open 0 s, prepare 18.3 s, read 53.4 s,
  write 64.6 s; the destination refused `SYNCHRONIZE CACHE`, so the flush was skipped for the
  session after the first refusal.
- `gguf scan` CRC-32: 0.5B 447.8 MiB/s, 7B 194.4 MiB/s on internal SATA (single runs).

## Memory

A controlled per-arm memory comparison was not part of the current campaign. The report treats
memory as a design property; if measured in future work, record:

- Arm A: model bytes, free RAM after loading (printed by `chat -v`), kernel heap live (from `mem`
  before the run), process pages (from `mem` while a program runs, where available).
- Arms B and C: the process working set from the host task manager, and the model file size.
- The KV cache size is derived from the context and the model configuration.

## Machines

| Machine | CPU | RAM | Role |
|---|---|---|---|
| MSI B560M-A Pro | Core i5-11400F | 32 GB DDR4-3200 | all arms measured for 0.5B/7B: Mind OS 1.0.1 A, Windows/Linux host B and Windows/Linux Ollama C |
| ASUS Prime B450M-A II | Ryzen 5 5500 | 16 GB DDR4-3200 | all current arms measured for 0.5B/7B: Mind OS 1.0.1 A, Windows/Linux host B, Windows/Linux Ollama C |
| ASUS Q505U | Core i5-8250U | 11 GiB usable | all current arms measured for 0.5B/7B: Mind OS 1.0.1 A, Windows host B, Linux host B, Windows and Linux Ollama |
| MacBook Pro Late 2011 | Core i7-2760QM | 8 GB DDR3 | battery-connected Linux host/Ollama and Mind OS 1.0.1 A measured on 0.5B/7B (host 6.01/5.75 and 0.45/0.44; Ollama 11.95/1.35; Mind OS 5.02 and 0.37; SSE4.1/float); earlier battery-disconnected runs superseded |

## Threats to validity

- **Provenance and missing logs.** The main campaign host is Windows; a Linux host validation on the Q505U, i5-11400F and Ryzen 5
  5500 (Ubuntu 26.04.1 LTS, kernel 7.0.0-48) covers 0.5B/7B host int8/float and Ollama 0.5B/7B,
  plus the MacBook Pro Late 2011 validation. The host harness source is `vendor/mindlm-host`; the
  633,856-byte Windows binary reported SHA-256 `487B76F7FAFFA005F26396D80728E6EA51E82AF7E032B5D684A8903096244AAA`.
  The Linux ELF binaries were built from the same source, but their sizes and SHA-256 values were
  not recorded separately (the Q505U Linux and MacBook logs did not repeat a binary hash either).
  Model files were the campaign files on the same disk and flash drive used across all machines,
  and their SHA-256 values were verified identical on every machine; the i5 and Ryzen Linux session
  notes do not repeat the hash line. The 1.1.0 Linux host control has no separately recorded binary
  size or SHA-256; its model files are the same campaign files with verified identical SHA-256, and
  its ids match the 1.1.0 Windows host control. All 1.0.1 campaign Ollama sessions used 0.40.25.
  The exact upstream model revision and the bundled llama.cpp commit were not logged.

- **Campaign coverage and Mind OS builds.** All three campaign machines have Mind OS 1.0.1 A, Windows/Linux host B and Windows/Linux Ollama C
  measured for 0.5B and 7B. Two Mind OS 1.0.1 builds were used on 2026-12-23 (Q505U and
  i5/Ryzen/MacBook); both carry the same MindLM engine and differ only in terminal, pager and chat
  UI fixes. Windows host compiler version and flags were not logged.

- **Model scope.** One model family and two sizes; the conclusions are about these models, not all LLMs.

- **Token cap and generated length.** Timing is millisecond-grained; the same 128-token cap was used for A/B. On 0.5B both engines
  generated 128 tokens. On 7B, Mind OS and the host stopped at EOS after 126 tokens while Ollama
  generated 128 tokens, so 7B rate comparisons span slightly different generated lengths.

- **Session drift and interleaving.** Session drift is material: series were measured in separate
  sessions, and the separate-session 1.1.0 controls recorded above differ from the 1.0.1 campaign
  means by 0.0% to +0.9% on the Linux host and -4.3% to -6.0% on the Windows host (where build and
  session differ). Cold Ollama loads on the 1.0.1 campaign reached 192.368 s for 7B on Ryzen Linux,
  142.483 s on i5 Linux and 170.290 s on the MacBook. Current A/B and host-OS deltas are comparable
  to or smaller than this drift, and host and Mind OS runs were not interleaved; a multi-session
  interleaved design with confidence intervals remains future work.

- **Ollama CPU-only evidence.** Every Ollama request set `num_gpu: 0` and `num_thread: 1`, as documented in the commands in
  `docs/REPRODUCE.md` and in the API options above. The saved JSON logs do not echo a separate
  backend/GPU flag and no `ollama ps` snapshot was saved, so CPU-only execution follows from the
  request options rather than from a separate backend log line.

- **Prompt-token mismatch for prefill.** MindLM and the host evaluated a 16-token prompt while Ollama evaluated a 37-token templated
  prompt; prefill times are not normalized to the same token count. For example on the i5-11400F
  Windows 0.5B series, 0.33 s / 16 = 0.021 s per token for MindLM versus 0.330 s / 37 = 0.0089 s per
  token for Ollama. A matched-template prefill comparison remains future work.

- **Memory, storage notes and raw logs.** Memory use is described from the design, not from a controlled per-arm memory table. Storage
  observations are single-run notes without a repeated protocol or raw log archive. Raw machine
  log files from the inference campaign are not included in this repository; the per-run values
  and SHA-256 identifiers are recorded in this document. Mind OS builds are identified by build
  stamp and app version: `BOOTX64.EFI` size and SHA-256 are recorded for the 1.1.0 bare-metal
  control build above, while they were not recorded for the 1.0.1 campaign builds.

- **Host/OS platform difference.** In the 1.0.1 campaign Mind OS 1.0.1 A is faster on Ryzen than
  both hosts: 31.70/3.86 against Windows host 30.17/3.52 and Linux host 29.86/3.38. The host is
  faster on the Q505U laptop and mixed on the i5-11400F. The environment difference is
  platform-dependent and is not a measured OS cost. Compiler flags, allocation, page mapping (the OS
  uses 2 MiB pages for the mapped model while the host reads into a heap buffer), TLB pressure,
  timers, frequency and background load are not decomposed; the Ryzen gap is recorded as an
  observation, not explained.

- **Power profiles, temperatures and frequencies.** Temperature, EPP/platform profile and frequency are not logged for the Windows campaign; the Linux
  Q505U runs recorded governor `powersave`, `powerprofilesctl`/EPP `performance`, `no_turbo=0`, no
  `platform_profile` file, an idle snapshot of 57°C package with fan 2800 RPM and battery 0.00 W on
  AC, and active snapshots of 74°C (0.5B int8), 83°C (0.5B float), 81°C (7B int8) and 83–87°C (7B
  float). The i5 Linux runs recorded profile `performance`, governor `powersave`, EPP `performance`,
  `no_turbo=0`, lscpu 72% scaling (max 4400 MHz, min 800 MHz), package 36°C after 0.5B, 54°C after
  Ollama 0.5B, 56°C during 7B int8, 53°C during 7B float and 35°C after Ollama 7B; active frequency
  during runs was not logged. The Ryzen Linux runs recorded power profile `balanced`, governor
  `powersave`, EPP `balance_performance` and idle `k10temp` Tctl 49.8°C and 51.6°C; active
  temperatures and frequencies were not logged.

- **Token-id equivalence across builds.** The 1.0.0 Q5_0 kernel changes 0.5B rounding after token 90
  but not the 7B ids; the flashed 1.0.0 build was checked on the i5-11400F and matches the 1.0.0
  host ids (128/128 on 0.5B, 126/126 on 7B). On the
  Q505U Linux host, int8 and float ids also matched 128/128; on the current i5, Q505U and Ryzen
  Windows/Linux hosts they matched 128/128 on 0.5B and 126/126 on 7B across all int8/float runs.
  The current Q505U Mind OS 1.0.1 build, the i5/Ryzen/MacBook 1.0.1 build and the current Q505U
  Windows host also produced 128/128 identical ids on 0.5B and 126/126 on 7B across all six turns,
  and host ids match the OS ids.

- **MacBook validation limits.** The MacBook Pro Late 2011 has battery-connected Linux host/Ollama and Mind OS 1.0.1 A
  measurements on 0.5B and 7B (host 6.01/5.75 and 0.45/0.44 tok/s; Ollama 11.95/1.35 tok/s; Mind OS
  5.02 and 0.37 tok/s; SSE4.1/float path); earlier MacBook data, including the earlier portability
  run at 1.08 tok/s and the first Linux/Ollama/Mind OS series, were made with the battery
  disconnected and are superseded. Active frequency during runs was not logged. The
  MacBook remains outside the clean A/B/C campaign ratios.

- **Effective bandwidth vs hardware counters.** The measured bandwidth (`tokens/s × model bytes`) is an effective figure, not a hardware counter.
  The host microbenchmark uses synthetic weights on the i5-11400F and compares identical byte
  streams across float and int8 AVX2 kernels; hardware counters and a separate memory-bandwidth
  ceiling were not measured.