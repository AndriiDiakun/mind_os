# Screenshots

Real captures only. No mockups here — UI concepts live in [`../concepts/`](../concepts/).

## Current captures

| File | What it shows |
|---|---|
| [`boot-qemu.png`](boot-qemu.png) | Boot screen: progress ring, wordmark, rounded progress bar, four-stage checklist, licence line |
| [`home-qemu.png`](home-qemu.png) | Dashboard after boot: system, storage, USB and recent events from live runtime data, plus command chips |
| [`terminal-qemu.png`](terminal-qemu.png) | Terminal with the `help` command set |
| [`fs-qemu.png`](fs-qemu.png) | `ls` on a FAT32 disk: long file names, Cyrillic names |
| [`bare-metal-three-machines.jpg`](bare-metal-three-machines.jpg) | The same build on three physical machines: a Core i5-11400 desktop, a MacBook Pro Late 2011 and an ASUS laptop |

The four `*-qemu.png` frames are QEMU/OVMF at 1280×800, taken from the current build; the `.jpg`
is a photo of real hardware. `python -m scripts.ui_probe` reproduces the QEMU runs and writes
fresh frames to `target/ui_probe/`.

## What belongs here

| File | What it shows | How to capture |
|---|---|---|
| `boot-qemu.png` | Boot screen (progress ring + checklist) | QEMU window, screenshot of the window |
| `home-qemu.png` | Dashboard after boot | QEMU window, screenshot |
| `terminal-qemu.png` | Terminal with `help` / `info` / `log` output | QEMU window, screenshot |
| `fs-qemu.png` | `drives`, `ls`, `cat` on a real disk image | QEMU window, screenshot |
| `bare-metal-<machine>.jpg` | The same system booted on physical hardware | photo of the screen; include the machine in frame if possible |

Naming: `<what>-<where>.<ext>`, lowercase, no spaces. Compress to keep the repo small
(target: under 300 KB per image).

## Before publishing a bare-metal photo

- Crop or blur anything that identifies a specific device unit (stickers with serial numbers,
  asset tags, license labels).
- Avoid reflections in the screen that reveal the room or other people.
- Prefer daylight shots without glare; the boot journal has to stay readable.

Photos of the author's own machines are fine; photos taken in someone else's office or with
other people visible are not published without permission.

## Licence

Screenshots and photos in this folder are licensed under **CC BY 4.0**, not the GPL that covers
the code. Reuse is allowed with attribution:

```text
Screenshot by Andrii Diakun (Mind OS), CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

See [`../../LICENSES.md`](../../LICENSES.md) for the exact terms.
