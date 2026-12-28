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
- Large fragmented files on NTFS are read completely.
- Folders, long names, Cyrillic names, MBR and GPT disks.
- Browse, open, create, edit and delete files and folders.
- Copy and move files between folders and drives; a folder or drive root as the destination keeps the
  original file name, and exFAT drives accept files larger than 4 GB.
- A finished copy is made safe to remove, so a flash drive can be unplugged as soon as the copy is done.
- A full-screen text editor with saving, copy and paste, a movable cursor and an unsaved-changes
  warning.
- A pager for long output and large files, scrolled with the mouse wheel.
- Each program keeps its own current folder.
- Locked BitLocker volumes are shown clearly as locked.
- The real read speed of a drive can be measured.

## Work with local AI models

- Models run on **MindLM**, my own inference engine written from scratch for this system: local files run offline with no host OS underneath.
- Runs single-file GGUF models from the Qwen2.5-Coder, Llama 3.2, SmolLM2, Gemma 3, Mistral/Ministral, Qwen3, DeepSeek-R1-Distill and Phi 4 families. The README lists the tested models and exact file requirements.
- Other model types, image input and split model files are not supported; incompatible files are rejected before loading.
- Inspect a model file and check its structure and integrity, with progress while reading.
- Chat with a local model loaded into memory. The system shows the real model name and supported context, keeps the conversation as `You:`/`AI:` turns, and prints the answer word by word.
- The conversation is remembered within the model context; `reset` starts a new one. Longer conversations fit comfortably in memory.
- Answers use the sampling settings recommended in each model's official documentation by default; `--temp F`, `--top-p F`, `--top-k N`, `--seed N`, `--repeat-penalty F` and `--repeat-last-n N` override them, and `--bench` forces deterministic greedy decoding for repeatable comparisons.
- Answers are not cut at a fixed length; they continue until the model finishes or the context is full.
- While an answer is being written, only Esc is accepted: the first press stops it, the second ends the chat with a short goodbye. Esc during loading cancels the load and releases the memory.
- An optional speed line shows how many tokens per second the model produces and how much context is used; `-n N` stops an answer at N tokens and `--ids` prints the generated token ids.
- `--log <file>` saves each chat turn's text, speed, context and token ids to a file on the boot drive for later comparison.
- Long conversations can be scrolled with the mouse wheel, Ctrl+Up/Ctrl+Down or Page Up/Page Down.
- A model that does not fit in memory is reported immediately, with the memory it needs and the memory available.
- The conversation starts with a fast default context, shows the active context out of the model's supported context with a hint for increasing it, and `-c N` or `--ctx N` sets a larger or smaller size up to the model's limit and available memory.
- Models with optional thinking, such as Qwen3, start with thinking off. The loaded model shows whether thinking is on and how to enable it, and `--think` turns thinking on for that chat. DeepSeek always thinks; the loaded model says so and it cannot be turned off. Other models report that thinking is not supported.
- While a large model frees memory after the chat exits, the terminal shows an unloading message with elapsed time so the wait is visible.
- Everything runs offline; model data never leaves the machine.

## Use the system

- A live dashboard with the processor, memory, drives, USB state and recent events.
- The system uses all available processor cores.
- A command line with help, unique command history and full-line editing: move with the arrow keys or
  Home/End, delete with Backspace/Delete and correct a typo in the middle of a line; each command is
  separated by a blank line and its output scrolls the transcript up.
- Select text with the mouse and press `Ctrl+C` to copy it in the shell, recovery console and pager;
  `Ctrl+V` pastes a single-line command into the command line, so a command read from a file can be
  reused without retyping.
- Files can be copied, moved and deleted from the command line; copies show progress, and Esc cancels a copy and removes the partial file.
- English and Ukrainian interface, with English and Ukrainian typing layouts switched independently.
- Two terminal themes: `theme hud` for the official dark cyan look and `theme classic` for the flat original palette; the theme applies for the current session.
- System information, uptime, language, keyboard layout, screen clearing, reboot and shutdown.
- `chat --version`, the chat log header and `info`/`about` show the version of the running app and the build stamp; an app's version changes only when that app changes.
- Also runs in QEMU, so it can be tried without a spare PC.
- The `about` command shows the creator and accepted community contributors; ideas are welcome in Discord and credited on the [CREDITS.md](CREDITS.md) page.
- Built-in programs live in the `APPS` folder as `.mxe` files and are found first by name from any folder.

## Run programs safely

- Programs run separately from the system core and cannot read or change its memory.
- A program cannot run memory it has just written, and each launch is placed at a random address so programs do not share fixed locations.
- Every program has its own number, memory and open files.
- A program starts with the same system rights as the shell, so run only trusted programs; it can
  give up rights it no longer needs, and restarting or powering off is checked against a dedicated
  right.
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
- Logs, USB state, memory and processor information are available.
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
