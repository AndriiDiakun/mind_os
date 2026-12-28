# Screenshots

Real captures only. UI concepts live in [`../concepts/`](../concepts/).

| File | What it shows |
|---|---|
| [`boot-qemu.png`](boot-qemu.png) | Boot screen: progress ring, wordmark, rounded progress bar, four-stage checklist, licence line |
| [`home-qemu.png`](home-qemu.png) | Recovery console dashboard, entered with **F11** at boot: system, storage, USB and recent events from live runtime data, plus command chips |
| [`terminal-qemu.png`](terminal-qemu.png) | User shell (`mind>`) with the `help` command set |
| [`fs-qemu.png`](fs-qemu.png) | `ls` in the user shell on a FAT32 disk: long file names, Cyrillic names |
| [`bare-metal-three-machines.jpg`](bare-metal-three-machines.jpg) | Mind OS 0.1.0 on three physical machines: a Core i5-11400 desktop, a MacBook Pro Late 2011 and an ASUS laptop, as proof that the system boots on real hardware |
| [`chat-pc.jpg`](chat-pc.jpg) | Mind OS 1.0.0 on a physical desktop: a single-core `chat qwen.gguf -v -n 128` run generated 128 tokens in 4.14 s at 30.9 tokens/s |

The four `*-qemu.png` frames are QEMU/OVMF at 1280×800 with the default `hud` theme; they are
regenerated with `python -m scripts.ui_probe`, which writes fresh frames to `target/ui_probe/`.
The PNG files do not embed a build stamp; the final 1.1.0 release screenshots should be refreshed
from the tagged build.
The `.jpg` files are photos of real hardware.

## Licence

Screenshots and photos in this folder are licensed under **CC BY 4.0**, not the GPL that covers
the code. Reuse is allowed with attribution:

```text
Screenshot by Andrii Diakun (Mind OS), CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

See [`../../LICENSES.md`](../../LICENSES.md) for the exact terms.
