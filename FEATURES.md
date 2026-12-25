# What Mind OS can do today

Mind OS starts straight from a USB stick or an internal disk — there is no other operating system
underneath. It is an experimental system for looking inside a PC, working with its files and running
small programs. It is not a replacement for Windows, macOS or Linux yet.

## See what is inside the computer

- The processor, its cores, memory, screen and firmware.
- Every drive with its real capacity, partitions and filesystems.
- USB controllers, ports, keyboards, mice, flash drives and touchpads.
- Devices can be connected or removed while the system is running; a moved device is picked up again
  without a reboot, and a flash drive comes back under the same letter.
- A boot journal is saved to the disk the system started from.

## Work with files

- Read and write FAT16/FAT32 and exFAT drives, read NTFS; internal disks and USB sticks work the same
  way.
- Folders, long names, Cyrillic names, MBR and GPT disks.
- Browse, open, create, edit and delete files and folders.
- Copy and move files between folders and drives; a folder or drive root as the destination keeps the
  original file name, and exFAT drives accept files larger than 4 GB.
- A finished copy is already on the drive, so a flash drive can be unplugged as soon as the copy is done.
- A full-screen text editor with saving, copy and paste, a movable cursor and an unsaved-changes
  warning.
- A pager for long output and large files, scrolled with the mouse wheel.
- Each program keeps its own current folder.
- Locked BitLocker volumes are reported as locked instead of disappearing.
- The real read speed of a drive can be measured.

## Work with local AI models

- Models run on **MindLM**, the author's own inference engine written from scratch for this system:
  GGUF v3, K-quants, AVX2 kernels with a faster 8-bit integer mode on modern processors, zero-copy
  weights mapped into the process, no host OS underneath.
- Runs single-file GGUF v3 models with a dense Qwen2 architecture and the gpt2/qwen2 tokenizer, using
  F32/F16/BF16/Q4_0/Q5_0/Q8_0/Q4_K/Q6_K tensors. Tested with Qwen2.5-Coder-0.5B-Instruct Q4_K_M
  (379 MiB), which answers at about 30-32 tokens per second on the tested desktop CPUs after about
  0.3 s of prefill (19.8 on the Q505U laptop, 5.02 on the 2011 MacBook Pro), and
  Qwen2.5-Coder-7B-Instruct Q4_K_M (4.68 GB / 4.36 GiB), at 3.4-3.9 tokens per second on the tested
  desktop CPUs (2.18 on the Q505U, 0.37 on the MacBook Pro), one core.
- MoE, SSM, hybrid and other architectures (for example `qwen4exp`), other tokenizer pre-tokenizers
  (for example `qwen4`) and split GGUF files are not supported.
- Inspect a model file: its name, size, structure and integrity, with progress while reading.
- Chat with a local model loaded into memory. The system shows the real model name and supported
  context, keeps the conversation as `You:`/`AI:` turns, and prints the answer word by word.
- The conversation is remembered within the model context; `reset` starts a new one. Grouped-KV
  attention with a compact 16-bit cache, vectorized AVX2/FMA kernels and fast softmax reduce KV-cache
  memory on AVX2 processors; the effect on long-context speed is still under controlled measurement.
- A repetition penalty is applied to discourage a small model from repeating the same sentence in
  longer chats.
- Answers are not cut at a fixed length; they continue until the model finishes or the context is
  full.
- While an answer is being written, only Esc is accepted: the first press stops it, the second ends
  the chat with a short goodbye. Esc during loading cancels the load and releases the memory.
- An optional speed line shows how many tokens per second the model produces and how much context is used; `-n N` stops an answer at N tokens and `--ids` prints the generated token ids.
- `--log <file>` saves each chat turn's text, speed, context and token ids to a file on the boot drive for later comparison.
- Long conversations can be scrolled with the mouse wheel, Ctrl+Up/Ctrl+Down or Page Up/Page Down; the last several hundred lines are kept.
- A model that does not fit in memory is reported immediately, with the memory it needs and the
  memory available.
- A model with an unsupported architecture or tokenizer is rejected before its weights are loaded,
  so an incompatible file is reported quickly.
- The conversation uses as much context as the free memory allows, up to 2048 tokens, and the chat
  shows the limit when it is lower than the model supports.
- Everything runs offline; model data never leaves the machine.

## Use the system

- A live dashboard with the processor, memory, drives, USB state and recent events.
- All available processor cores are started at boot and used by the scheduler.
- A command line with help, unique command history and full-line editing: move with the arrow keys or
  Home/End, delete with Backspace/Delete and correct a typo in the middle of a line; each command is
  separated by a blank line and its output scrolls the transcript up.
- Files can be copied, moved and deleted from the command line; copies stream in chunks with progress, and Esc cancels a copy and removes the partial file.
- English and Ukrainian interface, with English and Ukrainian typing layouts switched independently.
- Two terminal themes: `theme hud` for the official dark cyan look and `theme classic` for the flat original palette; the theme applies for the current session.
- System information, uptime, language, keyboard layout, screen clearing, reboot and shutdown.
- Also runs in QEMU, so it can be tried without a spare PC.
- The `about` command shows the creator and accepted community contributors; ideas are welcome in Discord and credited on the [CREDITS.md](CREDITS.md) page.
- Built-in programs live in the `APPS` folder as `.mxe` files and are found first by name from any folder.

## Run programs safely

- Programs run separately from the system core and cannot read or change its memory.
- A program cannot run memory it has just written, and each launch is placed at a random address.
- Every program has its own number, memory and open files.
- A program can give up system rights it no longer needs; restarting or powering off is checked
  against a dedicated right.
- Each program's calculations stay separate when the system switches between programs.
- Several programs can run at once and share processor time, so a program that never finishes cannot
  freeze the shell.
- A failing program is stopped and reported; the rest of the system keeps running.
- When a program ends, the shell shows a non-zero exit code and stays ready.
- While a program is closing, keystrokes are ignored until the shell prompt appears, so text cannot appear on the wrong line.
- Programs can open, read, write, copy, move and delete files on mounted drives.
- Small demo programs are included.

## Recover and diagnose

- Hold F11 during the boot animation to open a recovery console even if the normal shell cannot start.
- The recovery console shows the live dashboard and pages long output.
- Logs, USB state, memory, paging and processor information are available.
- The latest system log can be saved to the boot disk with `savelog` from the shell or recovery console.
- A deliberate fault can show that the system catches it and keeps running.
- The file tools and the editor work in recovery too.
- Returning to the normal system does not need a reboot.

## Install (optional)

- The running system can be copied to a FAT32 EFI partition on an internal disk and added to the
  boot menu.
- The target disk is always chosen explicitly; nothing is formatted or repartitioned silently.
- The copy and its boot entry can be removed cleanly.

## What's next

Work in progress for the next release:

- Answers from tens-of-gigabytes models and faster generation on all processor cores.
- Loading a very large model (tens of gigabytes) from an internal disk.
