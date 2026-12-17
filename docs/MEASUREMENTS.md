# Measurement protocol

This document defines how the numbers in `docs/PAPER.md` and in the README are produced. It is written
before the campaign so that the procedure can be checked and repeated independently.

## Research question

What does it cost, in throughput and memory, to run LLM inference inside a from-scratch OS with no
host kernel underneath, compared with the same engine on a host OS and with a mature runtime on the
same CPU and model?

## Arms

| Arm | Engine | Environment | What it isolates |
|---|---|---|---|
| A | MindLM (the engine vendored in Mind OS) | Mind OS, bare metal | the target system |
| B | MindLM, the same source | Windows host | the environment: OS, drivers, syscalls, memory |
| C | llama.cpp (through Ollama) | Windows host | the engine implementation |

A vs B compares the same code on two environments; B vs C compares two engines on the same host.
Neither comparison requires a claim that one part is the whole difference.

## Models

- Qwen2.5-Coder-0.5B-Instruct Q4_K_M, 397,808,000 B — the same file for every arm (the Ollama blob is
  copied to the Mind OS stick, so the bytes are identical).
- Qwen2.5-Coder-7B-Instruct Q4_K_M, 4,683,074,048 B — i5-11400 and Ryzen 5 5500 only (16 GB is enough
  for weights, KV cache and the kernel).

## Fixed settings

- Prompt: `Write a Rust function that adds two numbers`.
- Context 2048, maximum 128 new tokens, greedy decoding (temperature 0), seed 42, repetition penalty
  1.3 over the last 96 tokens (the same values `chat` uses in Mind OS), one thread everywhere.
- Same model file, same prompt, same limits for all arms. A run that ends early at EOS is reported with
  its actual token count. Tested model: Qwen2.5-Coder-0.5B-Instruct Q4_K_M, 397,808,000 B,
  SHA-256 `20693AEB02C63304E263A72453B6AB89E1C700A87C6948CAC523AC1E6F7CADE0`.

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

## Results (measured campaign)

Measurements were made on 2026-12-16 with Mind OS 0.1.32 pre-release builds (the inference code is
identical across the builds used) and a host `mindlm-host.exe` built from the same `mindlm-core`
sources. Models: 0.5B
Qwen2.5-Coder-0.5B-Instruct Q4_K_M, 397,808,000 B, SHA-256
`20693AEB02C63304E263A72453B6AB89E1C700A87C6948CAC523AC1E6F7CADE0`; 7B
Qwen2.5-Coder-7B-Instruct Q4_K_M, 4,683,074,048 B, SHA-256
`60E05F2100071479F596B964F89F510F057CE397EA22F2833A0CFE029BFC2463`. Prompt
`Write a Rust function that adds two numbers` (16 prompt tokens), greedy, seed 42, repeat penalty
1.3 / last 96, context 2048, one thread. The tables below repeat the raw runs; the full log archive is
kept with the reproducibility materials. Six requests were made per series; the protocol discards the
first for the 5-run statistics, while the raw column keeps all six.

**Host mode.** `backend: avx2` shows only the SIMD level. Arm B must be run with
`$env:MINDOS_LM_INT8 = "all"`; without it the host uses the float kernels (`off` is the default for
the exact numerical checks). The Windows 11 runs at 22.14–22.37 tok/s are that **float control**,
not arm B(int8).

### Core i5-11400 (MSI B560M-A Pro), 0.5B

| Arm | All six runs, tok/s | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A — Mind OS int8 | 27.5, 29.6, 29.6, 29.6, 29.6, 29.6 | 29.6 (29.6–29.6) | 4.64, 4.31 ×5 | 0.33 ×6 | 128 |
| B — host int8 (`MINDOS_LM_INT8=all`) | 30.00, 30.04, 30.36, 30.15, 29.88, 30.08 | 30.10 (29.88–30.36) | 4.27, 4.26, 4.22, 4.25, 4.28, 4.25 | 0.32 ×6 | 128 |
| B — host float (`MINDOS_LM_INT8` unset) | 22.37, 22.20, 22.27, 22.36, 22.14, 22.27 | 22.25 (22.14–22.36) | 5.72–5.78 | 0.52–0.54 | 128 |
| C — Ollama / llama.cpp CPU-only, session 3 | 33.41, 33.26, 33.39, 33.28, 32.81, 33.51 | 33.25 (32.81–33.51) | 3.831, 3.849, 3.833, 3.846, 3.901, 3.819 | 37 tok, 0.367 s cold | 128 |

Ollama 0.5B sessions on the same day: session 1: 32.52, 32.71, 32.58, 32.36, 32.66, 32.40 (cold
prefill 37 tok / 0.370 s, load 4.476 s); session 2 was noisy: 22.57, 28.87, 29.84, 27.37, 33.35,
32.85 (decode 5.672, 4.433, 4.290, 4.676, 3.838, 3.897 s; cold load 6.745 s); session 3 is the
table above (cold load 1.683 s). The warm prompt-eval is ~0.031–0.036 s because of Ollama's prompt
cache. The session-2 swing is recorded as machine noise; the ratio below uses the stable session 3.

### Core i5-11400 (MSI B560M-A Pro), 7B

| Arm | All six runs, tok/s | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A — Mind OS int8 | 3.4 ×6 (36.74 s ×6) | 3.43 (3.4 reported) | 36.74 ×6 | 4.12–4.15 | 126 |
| B — host int8 | 3.40, 3.46, 3.43, 3.48, 3.42, 3.44 | 3.45 (3.42–3.48) | 37.08, 36.39, 36.72, 36.24, 36.85, 36.61 | 4.14, 4.14, 4.23, 4.11, 4.13, 4.29 | 126 |
| C — Ollama / llama.cpp CPU-only, current session | 4.20, 4.20, 4.21, 4.21, 4.21, 4.19 | 4.20 (4.19–4.21) | 30.458, 30.445, 30.397, 30.370, 30.424, 30.513 | 37 tok, 3.480 s cold | 128 |

An earlier Ollama 7B session gave 4.25, 4.25, 4.26, 4.25, 4.27, 4.27 (mean 4.26, cold prefill 37 tok /
3.417 s, cold load 4.696 s); the current session repeats at 4.20 (cold load 29.301 s).

### ASUS Q505U (Core i5-8250U), 0.5B

| Arm | All six runs, tok/s | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A — Mind OS int8 | 19.1, 19.4, 19.0, 19.4, 19.4, 19.4 | 19.32 (19.0–19.4) | 6.67, 6.56, 6.71, 6.57, 6.58, 6.58 | 0.52, 0.51, 0.53, 0.51, 0.51, 0.51 | 128 |
| B — host int8 (`MINDOS_LM_INT8=all`) | 20.68, 20.44, 20.46, 20.39, 20.31, 20.29 | 20.38 (20.29–20.46) | 6.19, 6.26, 6.26, 6.28, 6.30, 6.31 | 0.48, 0.47, 0.48, 0.47, 0.47, 0.47 | 128 |
| B — host float (earlier control, noisy) | 15.36, 12.19, 13.32, 14.19, 14.99, 14.48 | 13.83 (12.19–14.99) | 8.54–10.50 | 0.79–1.07 | 128 |

C on the laptop and Ryzen is not measured (Ollama not installed; Q505U's protocol role is arm A/B
only); a Linux host was not tested. The observed campaign matrix is closed on the available hardware,
with these gaps recorded.

### ASUS Prime B450M-A II (Ryzen 5 5500), 0.5B

Host and Mind OS runs used the same builds and `$env:MINDOS_LM_INT8 = "all"`; Ollama is not installed
on this machine, so arm C is not measured; A/B cover the platform comparison.

| Arm | All six runs, tok/s | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| A — Mind OS int8 | 30.3, 30.1, 30.2, 30.1, 30.1, 30.2 | 30.14 (30.1–30.2) | 4.22, 4.23, 4.22, 4.24, 4.24, 4.23 | 0.30, 0.31 ×5 | 128 |
| B — host int8 (`MINDOS_LM_INT8=all`) | 25.63, 25.66, 25.49, 25.96, 25.78, 25.92 | 25.76 (25.49–25.96) | 4.99, 4.99, 5.02, 4.93, 4.96, 4.94 | 0.31, 0.31, 0.30, 0.31, 0.31, 0.31 | 128 |
| C — Ollama / llama.cpp CPU-only | not measured (no Ollama on the machine) | — | — | — | — |

### ASUS Prime B450M-A II (Ryzen 5 5500), 7B

Model Qwen2.5-Coder-7B Q4_K_M (4,683,074,048 B); `MINDOS_LM_INT8=all`. The host int8 series has five
runs (no separate int8 warm-up; the float run before it warmed the disk only); the OS series has six
runs and discards the cold first run for the 5-run statistics. The OS speed column is `126 / decode_s`
— the UI shows floored tenths (`3.5/3.8/3.9`).

| Arm | Runs | 5 measured mean (min–max) | Decode time, s | Prefill, s | Tokens |
|---|---|---|---|---|---|
| B — host float (cold control, single run) | 1 | 1.24 | 101.89 | 7.40 | 126 |
| B — host int8 (`MINDOS_LM_INT8=all`) | 3.52, 3.45, 3.49, 3.55, 3.54 | 3.51 (3.45–3.55) | 35.79, 36.50, 36.11, 35.53, 35.55 | 4.15, 4.22, 4.36, 4.06, 4.03 | 126 |
| A — Mind OS int8 | 3.57, 3.87, 3.88, 3.87, 3.92, 3.94 (UI: 3.5, 3.8, 3.8, 3.8, 3.9, 3.9) | 3.90 (3.87–3.94) | 35.28, 32.54, 32.51, 32.56, 32.16, 31.96 | 3.68, 3.69, 3.72, 3.71, 3.70, 3.69 | 126 |
| C — Ollama / llama.cpp CPU-only | not measured (no Ollama on the machine) | — | — | — | — |

### Observed comparisons (numbers only)

- Same engine A vs B: i5 0.5B 29.6 vs 30.10 (−1.7%); i5 7B 3.43 vs 3.45 (−0.5%); Q505U 0.5B
  19.32 vs 20.38 (−5.2%); Ryzen 5 5500 0.5B 30.14 vs 25.76 (+17.0%, Mind OS faster); Ryzen 7B 3.90
  vs 3.51 (+11.0%, Mind OS faster). The host is equal or slightly faster on Intel and the laptop, but
  slower on Ryzen for both models; the environment difference is platform-dependent and is not a
  measured OS kernel cost.
- Engine mode on the host: 0.5B int8 30.10 vs float 22.25 (+35.3%); Q505U 20.38 vs float 13.83
  (+47.4%, with the noisy float control); 7B on Ryzen 3.51 vs float 1.24 (2.83×, +183%, single cold
  float run) — the K-quant-heavy 7B model gains far more from int8 than 0.5B, consistent with the
  instruction-bound float kernels.
- MindLM vs llama.cpp (i5-11400 only; no C on Ryzen): 0.5B OS 29.6 / C 33.25 = 89.0%; host B
  30.10 / 33.25 = 90.5%; 7B OS 3.43 / C 4.20 = 81.7%; host B 3.45 / C 4.20 = 82.1%. An earlier
  Ollama session with C 32.54/4.26 gives ~91%/80.5%. Parity with llama.cpp is not reached.
- Equivalence: both engines generated 128 tokens on 0.5B and 126 tokens on 7B (EOS before the 128
  cap); the OS text was compared visually with the host output and matched on both models. A
  verification run of the build with `--ids` produced token-id sequences identical to the host:
  128/128 ids on 0.5B (context 144) and 126/126 ids on 7B (context 142). That verification series:
  0.5B six runs 29.5, 28.1, 29.5, 29.5, 29.4, 29.5 tok/s (display), prefill 0.33–0.34 s; 7B first
  cold run 40.23 s (3.1 tok/s), five measured runs 37.02–37.03 s (3.4 tok/s, mean 3.40), prefill
  4.14–4.15 s — consistent with the campaign table within ~1%.
- Cold start: OS 0.5B was 27.5 tok/s on the first run and 29.6 afterwards; prefill was 0.33 s on both
  sides at 0.5B and 4.12–4.29 s at 7B.
- Session drift: earlier host int8 0.5B gave 28.23 tok/s vs 30.10 now (+6.6%); earlier Ollama 7B
  gave 4.26 vs 4.20 now. Compare arms within one session where possible.

### Protocol notes

- The generation histories of OS `chat` and the host are aligned (prompt tokens are included in the
  repetition-penalty window); token counts match as above.
- The protocol cap is 128 new tokens: OS `chat QWEN.GGUF -v -n 128` matches host `--max-tokens 128`.
- Host mode is explicit only through `MINDOS_LM_INT8`; it must be `all` for B and recorded as `off`
  only for the float control. Neither `chat -v` on OS nor host prints the int8 mask.
- Full token-id (`--ids`) equivalence is verified on both the 0.1.32 campaign build and the flashed
  1.0.0 release build, and matches the host ids (128/128 on 0.5B, 126/126 on 7B); C on the
  Q505U/Ryzen remains unmeasured and is recorded as a gap, not a blocker.

### Release 1.0.0 update (Q5_0 kernel)

The campaign above was measured on the 0.1.32 pre-release build. The 1.0.0 release adds a faster
int8 kernel for Q5_0 weights used by the 0.5B model. In a same-session host comparison on the
i5-11400 with the same model, prompt and settings, 0.5B decode with the 1.0.0 kernel gave six runs
of 29.57, 28.90, 29.07, 29.31, 29.43 and 29.53 tok/s against paired 0.1.32-kernel runs of 28.12 and
28.27 tok/s (about +4%); an isolated Q5_0 dot microbenchmark on real model rows moved from about
9.9 to 11.1 GB/s. The 7B model contains no Q5_0 tensors: its measurements and token ids are
unchanged (the 1.0.0 host still matches 126/126 ids).

The 0.5B Q5_0 kernel changes the floating-point accumulation order. The 1.0.0 host produces the same
token ids as 0.1.32 through token 90 and different greedy tokens after that; Mind OS and the host
use the same kernel. A live check of the flashed 1.0.0 build on the i5-11400 confirmed that Mind OS
matches the 1.0.0 host on both models: 0.5B 128/128 ids (context 144; one run: prefill 0.33 s,
decode 4.46 s, display 28.6 tok/s) and 7B 126/126 ids (context 142; first cold run: prefill 4.15 s,
decode 40.23 s, display 3.1 tok/s). Both live runs were cold first runs: the 0.5B 4.46 s is 0.18 s
faster than the 0.1.32 cold first run (4.64 s), while the 7B cold run is identical (40.23 s,
prefill 4.15 s); the warm 0.1.32 runs were 4.31 s for 0.5B and 37.02-37.03 s for 7B. The campaign
tables are the 0.1.32 measurements and are conservative for 0.5B in 1.0.0; they are not a direct
measurement of the 1.0.0 0.5B OS build.

### Context-length scaling and theme overhead (pilot, single series, before HUD background LUT)

This first series was taken before the HUD background LUT optimization. A pilot run outside the
five-run A/B/C campaign measured how decode speed falls as the chat context
grows, and compared the two terminal themes. Settings: Qwen2.5-Coder-0.5B-Instruct Q4_K_M, one core
of the MSI B560M-A Pro / Core i5-11400, Mind OS 1.0.0 (build stamp recorded in the run's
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

Relative to the first series, HUD improved by 0.4-0.8 tok/s across the range; classic was unchanged
within about 0.1 tok/s. The classic-minus-HUD gap shrank from 0.7-1.5 tok/s (mean about 1.1) to
0.0-0.7 tok/s (mean about 0.4), so the HUD theme remains the default and its remaining cost is close
to run-to-run noise. HUD fell from 30.7 to 25.4 tok/s (-17.3%) and classic from 31.3 to 25.7 tok/s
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
(HUD 26.6-26.8 vs 25.7-26.0, classic 26.8-27.5 vs 25.8-26.5), which is consistent with the 16-bit
cache reducing attention work, though the host validation above saw the same change within
run-to-run noise and this is only one live series. The short-context difference is not stable:
HUD is 1.1-1.4 tok/s lower than the second series while classic is unchanged within 0.2 tok/s,
the classic series drops sharply from 28.4 at 1312 to 26.9 at 1458 and then partly recovers, and
the themes converge near 26.8 tok/s at the long end. With HUD strictly first after boot and classic
second, run order, thermal state or frequency drift can explain that pattern; it should not be read
as a code regression. The classic-minus-HUD gap is 1.6-2.0 tok/s at 144-728, 1.6-1.8 at 436-1312
and 0.0-0.7 at 1458-2042 (overall mean about 1.3 tok/s); HUD remains the default as the official
identity, and the theme cost needs controlled repeated runs before drawing a new conclusion.

### 16-bit KV cache validation (host)

The 1.0.0 engine stores KV cache entries as 16-bit floats on AVX2 CPUs (with hardware F16C
conversion) and keeps the 32-bit cache on older CPUs. Paired host builds of the earlier 32-bit-cache
and 16-bit-cache engine were compared on the i5-11400, one thread, with the same model, prompt,
greedy settings and seed. With the float kernels, 0.5B short-prompt 128-token answers matched
128/128 ids (decode 21.05 vs 21.06 tok/s); a 1373-token prompt with 16 new tokens matched 16/16 ids
(decode 19.43 vs 20.03 tok/s, a single-run +3%); 7B matched 16/16 ids. With the int8 kernels used
by Mind OS (`MINDOS_LM_INT8=all`), 0.5B prefill was unchanged (0.34 s short, 30.4 s for 1373
prompt tokens), short decode was 29.8 vs 29.6 tok/s and long decode was 26.5 vs 26.4 tok/s (within
run-to-run noise); 7B matched 16/16 ids at 3.17 vs 3.16 tok/s. The 16-bit cache halves KV memory
and adds no measurable conversion cost, but greedy ids can diverge late on int8 near-ties: on the
0.5B short answer the first difference was at token 95 (33/128 positions after it) and on the
long prompt at token 27 of the 128-token run, while the answers stayed coherent. The cache is
selected once per model load from CPU capability; non-AVX2 CPUs keep the 32-bit path rather than
paying scalar half conversion. BF16 was not used because it has fewer mantissa bits than F16 for
the bounded KV values and lacks the same hardware conversion support.

### Additional platform validation: MacBook Pro Late 2011

Outside the A/B/C campaign, the same 0.5B model file was run once on a 2011 MacBook Pro (Core
i7-2760QM @ 2.40 GHz, 8 GB RAM, 8 logical CPUs, GOP 1440x900; Mind OS 1.0.0). The CPU
has XSAVE/AVX but no AVX2, so the engine uses its SSE4.1/float kernel tier instead of the 8-bit
integer kernels; inference is single-threaded. One `chat` run: prefill 16 tokens in 8.11 s, 128
tokens in 118.29 s (display 1.0 tok/s; 128/118.29 = 1.08 tok/s), context 144/2048, RAM 458 MB of
7.8 GB after loading the 379 MB model. The boot log shows heap below 4 GiB
(`0x40200000..0x40600000`), EHCI USB working, all 8 logical CPUs online, the boot drive mounted by
VFS and the terminal ready at 8.06 s. Shell commands, Ring 3 programs, the editor and file
creation on the FAT stick were exercised on the same machine as a functional check. This is a
portability check only: it has no host arm, no five-run series, no 7B run and no A/B/C ratios.

### Earlier float-engine baseline

The pre-int8 host baseline was 23.98 tok/s (23.88–24.06) with 16 tokens / 0.37 s prefill on the
i5-11400; Ollama was 33.43 tok/s (33.30–33.64), 37 tokens / 0.37 s cold prefill. The host arm was
re-measured after removing the Q5_0 to Q8_0 load-time repack: Mind OS reads Q5_0 weights directly from
the zero-copy mapping, so the host now uses the same kernel path (23.54 tok/s with the repack, 23.98
without; less memory traffic and identical code on both sides). Removing the repack cut memory traffic
by about half for the Q5_0 tensors but changed speed by only 1.9%, so the engine was
instruction-bound, not bandwidth-bound.

Bottleneck check (i5-11400, one thread, same model): MindLM decoded about 14 billion weights per second
on both the 0.5B model (23.98 tok/s x 0.494 B parameters) and the 7B model (1.32 tok/s x 7.25 B);
llama.cpp through Ollama reached about 16.5 billion on 0.5B (33.43 tok/s) and about 35 billion on 7B
(4.85 tok/s, short sample). With the same 0.5B model, Ollama with `num_gpu 0` gives 35.69 tok/s at
`num_thread 1` and 84.21 tok/s at `num_thread 6` (2.36x, effective ~33.5 GB/s of the ~35-42 GB/s
practical dual-channel DDR4-3200 bandwidth); prompt eval rises from 102.9 to 325.0 tok/s. These
numbers motivate a controlled microbenchmark of instruction-bound kernels and thread-scaling
measurements; confirming instruction-bound behaviour requires a controlled microbenchmark (fixed
bytes, varying instruction count) or hardware counters.

Ollama loaded the 0.5B model with 345.65 MiB of tensors, a 24.00 MiB KV cache for 2048 cells and
37.51 MiB of compute buffers, all in host RAM (`size_vram: 0`); the prompt cache was 1.92 MiB per
conversation.

## Commands

Mind OS (arm A):

```text
chat QWEN.GGUF -v -n 128
chat QWEN.GGUF -v -n 128 --ids
```

`-v` prints the model size and the free memory after loading, then for every answer the prefill time,
the generated tokens and the tokens-per-second line. `-n N` / `--max-tokens N` stops the answer at N
new tokens; without it the answer runs to the model's stop token or the context limit. `--ids` / `-i`
prints the generated token ids on a separate `ids` line. Use the same `N` as the host for the speed
table; for text/ids equivalence run both without a cap (or with a cap above EOS) and compare the full
output.

Host MindLM (arm B):

```powershell
$env:MINDOS_LM_INT8 = "all"
mindlm-host.exe chat MODEL.GGUF --max-tokens 128 --temperature 0 --seed 42 --repeat-penalty 1.3 --repeat-last-n 96 --ctx 2048 --ids "Write a Rust function that adds two numbers"
```

`MINDOS_LM_INT8=off` selects the float kernels for comparison; `all` selects the int8 kernels for
Q4_0/Q5_0/Q8_0/Q4_K/Q6_K, the same set `chat` enables on Mind OS. Without the variable the host uses
the float kernels. Record the `backend` line, the `MINDOS_LM_INT8` setting and the build stamp with
every run.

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

## Memory

- Arm A: model bytes, free RAM after loading (printed by `chat -v`), kernel heap live (from `mem`
  before the run), process pages (from `mem` while a program runs, where available).
- Arms B and C: the process working set from the host task manager, and the model file size.
- The KV cache size is derived from the context and the model configuration; the formula is stated in
  the paper.

## Machines

| Machine | CPU | RAM | Role |
|---|---|---|---|
| MSI B560M-A Pro | Core i5-11400 | 32 GB DDR4-3200 | all arms, both models |
| ASUS Prime B450M-A II | Ryzen 5 5500 | 16 GB DDR4-3200 | all arms, both models |
| ASUS Q505U | Core i5-8250U | — | arm A/B, 0.5B |
| MacBook Pro Late 2011 | Core i7-2760QM | 8 GB DDR3 | portability validation only: one 0.5B run (SSE4.1/float path) |

## Threats to validity

- The host is Windows, not Linux; a Linux host may differ.
- One model family and two sizes; the conclusions are about these models, not all LLMs.
- Timing is millisecond-grained; the same 128-token cap was used for A/B, while 7B stopped at its
  natural EOS after 126 tokens on both engines. The OS 0.5B first run was 27.5 vs 29.6 warm; the
  discarded warm-up run is kept in the raw column.
- Session drift is material: host int8 0.5B moved 28.23 -> 30.10 tok/s between sessions (+6.6%);
  Ollama 0.5B had a noisy session (22.57–33.35) and two stable ones (32.36–33.51); Ollama 7B moved
  4.26 -> 4.20; cold Ollama loads ranged 1.7–29.3 s. Compare arms within one session where possible.
- The host was slightly faster than Mind OS on the Intel desktop and laptop (A/B −0.5% to −5.2%) but
  slower on the Ryzen 5 5500 for both models (0.5B +17.0%, 7B +11.0%); the environment difference is
  platform-dependent and is not a measured OS cost. Compiler flags, allocation, page mapping (the OS
  uses 2 MiB pages for the mapped model while the host reads into a heap buffer), TLB pressure,
  timers, frequency and Windows background load are not decomposed; the Ryzen gap is recorded as an
  observation, not explained.
- Temperature, power profile and frequency are not logged yet; the earlier noisy Windows 10 float
  series (12.19–15.36 tok/s) stabilised to 20.29–20.68 tok/s with int8.
- The A/B token ids matched on both models on 0.1.32 (128/128 on 0.5B, 126/126 on 7B). The 1.0.0
  Q5_0 kernel changes 0.5B rounding after token 90 but not the 7B ids; the flashed 1.0.0 build was
  checked on the i5-11400 and matches the 1.0.0 host ids (128/128 on 0.5B, 126/126 on 7B). C on the
  Q505U/Ryzen remains unmeasured.
- The MacBook Pro Late 2011 was validated once on 0.5B only (SSE4.1/float path); it is outside the
  campaign and was not used for the 7B model or A/B/C comparisons.
- The measured bandwidth (`tokens/s × model bytes`) is an effective figure, not a hardware counter.
