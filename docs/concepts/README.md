# UI concepts

These are **design studies**, not screenshots. The boot-screen study is implemented; the desktop
study is still a direction and does not exist in the code.

The system currently boots into a text terminal. There is no graphical desktop, no window
manager, no taskbar and no application framework.

| File | What it explores | Status |
|---|---|---|
| `boot-screen-concept.jpg` | Boot screen with a progress indicator and named stages | Implemented: the shipped boot screen uses a progress ring, wordmark, rounded bar and a four-stage checklist, then hands over to the terminal |
| `desktop-concept.jpg` | A possible home screen built around current focus, suggested next step, agents and context | Concept only. Requires user mode, a graphics stack, a compositor, a context store, networking and a model runtime |

The concepts show the intended direction and are kept clearly separate from real captures in
[`../screenshots/`](../screenshots/). The direction behind `desktop-concept.jpg` is described in
[`../mind-os-vision-en.md`](../mind-os-vision-en.md).

## Licence

The images in this folder are licensed under **CC BY 4.0**, not the GPL that covers the code.
Reuse is allowed with attribution:

```text
UI concept by Andrii Diakun (Mind OS), CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

See [`../../LICENSES.md`](../../LICENSES.md) for the exact terms.
