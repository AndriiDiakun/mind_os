# UI concepts

These are **design studies**, not screenshots. The boot-screen study is implemented; the System UI
studies are still a direction and do not exist in the code.

The system currently boots into a text terminal. There is no graphical System UI, no window
manager, no taskbar and no application framework.

| File | What it explores | Status |
|---|---|---|
| [`boot-screen-concept.jpg`](boot-screen-concept.jpg) | Boot screen with a progress indicator and named stages | Implemented: the shipped boot screen uses a progress ring, wordmark, rounded bar and a four-stage checklist, then hands over to the terminal |
| [`home-screen-concept.jpg`](home-screen-concept.jpg) | Home as an intent and context surface: one prompt field and the agent presence, with no icon grid | Concept only. Requires the graphical System UI, local model runtime and context store |
| [`working-decisions-concept.jpg`](working-decisions-concept.jpg) | A typed video workspace assembled around an intent, with a proposed edit and explicit Apply and Dismiss controls | Concept only. Illustrates a task workspace with transparent, reversible actions; no video tools or generative workspace layer exist yet |
| [`context-spaces-concept.jpg`](context-spaces-concept.jpg) | Context spaces linked to the central agent orb, each with its own objects and state | Concept only. Requires the context store, typed tools and System UI |

The concepts show the intended direction and are kept clearly separate from real captures in
[`../screenshots/`](../screenshots/). The direction behind the concepts is described in
[`../mind-os-vision-en.md`](../mind-os-vision-en.md). The System UI studies are
[`home-screen-concept.jpg`](home-screen-concept.jpg),
[`working-decisions-concept.jpg`](working-decisions-concept.jpg) and
[`context-spaces-concept.jpg`](context-spaces-concept.jpg); they are compressed copies of the
design studies and remain concepts only, not current product behaviour.

## Licence

The images in this folder are licensed under **CC BY 4.0**, not the GPL that covers the code.
Reuse is allowed with attribution:

```text
UI concept by Andrii Diakun (Mind OS), CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

See [`../../LICENSES.md`](../../LICENSES.md) for the exact terms.
