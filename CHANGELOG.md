# What changed in Mind OS

The newest version is on top. Each entry lists what a user can do now, or what
works faster and more reliably than before. Related work is grouped in one order:
devices and USB first, then disks and file systems, local AI, the terminal, and
the system core.

## 1.1.0

- Large fragmented files on NTFS read completely, even when a file is split across many fragments.
- MindLM runs the Llama 3.2, SmolLM2, Gemma 3, Mistral/Ministral, Qwen3, DeepSeek-R1-Distill and Phi 4 model families alongside Qwen2.5-Coder, with optional thinking through `chat --think`, recommended sampling defaults and `--bench` for repeatable comparisons; model loading reports damaged, oversized or unsupported files with a clear message.
- `chat` starts with a fast default context, shows the active context and a hint for increasing it, and `-c N` changes the limit; while a large model frees memory after exit, the terminal shows an unloading message with elapsed time.
- In the shell, recovery console and pager, `Ctrl+C` copies selected text and `Ctrl+V` pastes a command into the line; app versions and build stamps appear in `chat --version`, the chat log header and `info`/`about`, and typographic punctuation displays cleanly.
- Damaged or maliciously crafted disks and programs are rejected safely, so the system stays responsive.

## 1.0.1

- More USB mice work with the wheel.
- `chat --log <file>` saves each answer's text, speed, context and token ids to a file on the boot drive, and the chat prompt returns as soon as an answer ends.
- The mouse wheel scrolls pages in the pager, `read` and `cat`; `read` and `cat` show long files page by page so the beginning stays visible, and command history stores each unique command once.
- Damaged or maliciously crafted disks, model files and programs are rejected safely, so the system stays responsive.
- System programs live in the `APPS` folder as `.mxe` files and are found first by name from any folder, before local files and the boot root.

## 1.0.0 — First DOI release

- Internal disks, NVMe drives and a full USB stack with hubs, keyboards, mice, drives and hot-plug; single-run reads on a real NVMe reached the drive's practical speed.
- FAT16/32 and exFAT with write support, read-only NTFS, MBR and GPT, copies with progress and clean cancellation, and installation to an internal disk.
- MindLM, my own inference engine: local models, including Qwen2.5-Coder, run on one core without a video card, and incompatible models are rejected before loading.
- A text shell and editor, English and Ukrainian, `reboot` and `shutdown`; the terminal uses the official dark cyan HUD with `theme classic` for the flat palette, and `about` credits accepted community contributors in `CREDITS.md`.
- Mind OS becomes a citable release: one UEFI file on a FAT32 stick boots a self-contained 64-bit system — boot, memory, interrupts and a recovery console — with no Linux or Windows underneath; all processor cores run isolated programs with their own memory, files and rights, the scheduler shares the time, and a failing program is stopped while the system keeps running.

## 0.1.32

- `chat -n N` stops an answer after N new tokens, and `--ids` prints the
  generated token ids on a separate `ids` line for comparing builds and models.

## 0.1.31

- The shell command line can be edited in the middle of a command: Left/Right
  move the cursor, Home/End jump to the ends of the line, and Delete removes the
  character under the cursor.

## 0.1.30

- A long copy stays in control: the keyboard answers, one Esc stops the copy and
  removes the partial file.
- A large model loads the same way: Esc cancels the load, and a fast disk keeps
  its full speed.

## 0.1.29

- A chat with a model that does not fit in memory stops at once and reports the
  memory it needs and the memory available, so the reason is clear before any
  long wait.
- A chat takes the longest conversation that fits in the memory left after the
  model is loaded, up to 2048 tokens, and shows the real limit when the model
  itself supports more.
- Large models load faster and answer faster too.

## 0.1.28

- Large files can be copied to exFAT drives, including model files bigger
  than 4 GB that do not fit on FAT32; the copy shows the usual progress, and
  Esc cancels it and removes the partial file.
- Space on an exFAT drive is reserved before the copy starts, so the transfer
  keeps a steady pace, and copying over an existing file reuses its place on the
  disk, so a rewrite starts immediately.
- When a copy finishes, a flash drive that supports safe removal can be unplugged
  as soon as the shell reports success.
- Writes to internal disks are completed as well, so a copy, an installed system
  or a saved log survives a power loss right afterwards.

## 0.1.27

- A copy shows its progress as a percentage with the file size and the elapsed
  time, for example `copying model.gguf: 42% in 1m 02s`, loading a model shows the
  same kind of percentage, and the mouse stays responsive while a copy runs.
- Preparing a large copy is much faster: free space is reserved ahead of time, and
  copying over an existing file reuses its space.
- Copying over an existing file asks `1. Yes` or `2. No` before it starts; adding
  `-y` to the command skips the question.
- A copy shows `preparing...` from the first moment, even while a sleeping drive
  wakes up, so the shell answers right away.
- The copy summary lists where the time went: opening the file, preparing the
  disk, reading and writing, which makes a slow drive easy to recognise.

## 0.1.26

- Copying a large file is several times faster, and the system keeps working
  smoothly while it runs.
- A copy shows two clear steps — preparing (space is reserved) and copying — and
  after a long run it prints the total time, the average speed and where the time
  went, so a slow drive is easy to recognise.
- A file copied into a folder or a drive root keeps its name, so
  `cp model.gguf g:\` is enough.
- Copying a file onto itself is refused, so the source is never lost.
- Programs such as `chat` can be started from any drive; the system finds the
  program on the disk it booted from.

## 0.1.25 — Local AI chat

- `chat model.gguf` runs a local model; the `.gguf` extension is
  optional, so `chat qwen` is enough.
- The answer appears word by word and the conversation is remembered inside the
  model context, so `reset` starts a new one; `-v` shows words per second and how
  much of the context is used; long answers and long output can be scrolled with
  the mouse wheel, Page Up and Page Down, and Ctrl+Up/Ctrl+Down.
- Esc stops an answer, a second Esc leaves the chat; Esc during loading cancels
  the load and frees the memory.
- Files of any size can be copied, and Esc cancels a copy and removes the partial
  file.
- The system uses the processor at its best supported performance and stays
  responsive during long model calculations.

## 0.1.3 — Models and memory

- Local model files can be inspected with `gguf` and `model`, and a large model
  loads from a USB stick.
- Memory use is shown in the header.
- Programs start faster, and large files copy faster.

## 0.1.2 — User shell

- The shell runs as a user program with its own commands, editor and keyboard
  layouts.
- `F11` or `reboot recovery` opens the recovery console.
- After three failures in a row the system restarts into recovery, so a broken
  session never leaves the machine stuck.

## 0.1.1 — Recovery and user space

- The system is split into a small recovery console and a full user session;
  `start` returns from recovery to the system.
- User programs run isolated from the kernel, with protected memory and controlled
  access to system services.
- A crash is reported on screen with a clear reason and where it happened.

## 0.1.0 — First public release

- PS/2 and USB keyboards and mice, hubs, flash drives and laptop touchpads.
- File tools and the built-in editor over FAT, exFAT (write) and NTFS (read) on
  ATA/AHCI/NVMe disks and USB sticks, with MBR and GPT partitions, long and
  Cyrillic names; logs are saved back to the boot disk.
- A complete kernel that boots from a USB stick or an internal disk and owns the
  machine: boot, interrupts, memory, the recovery console and a live dashboard
  with the processor, memory, firmware, drives, USB state and the current time.

## 0.0.5 — File systems

- FAT, exFAT (read and write) and NTFS (read only), disks with MBR and GPT
  partition tables, folders, long names and installing the system to a disk.

## 0.0.4 — USB devices

- USB keyboards, mice, hubs and flash drives are detected and usable next to
  PS/2 devices, and a device connected or removed while the system runs is
  picked up within a second; a flash drive comes back under the same letter in
  the same port.

## 0.0.3 — Drives and names

- Real drive letters, full and long file names, Cyrillic names, and reading large
  files sector by sector.

## 0.0.2 — Clear errors

- Interrupts and exceptions are handled, and a fault shows a readable screen with
  the reason.

## 0.0.1 — First boot

- A working kernel on real hardware with a simple shell and a hardware overview.
