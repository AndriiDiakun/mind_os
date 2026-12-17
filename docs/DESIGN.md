# Mind OS design

This document records the official visual language of Mind OS. The boot screen, the post-boot
terminal and the repository social preview share the same palette and geometry.

Two terminal themes are available; the choice is session-only and the system starts with `hud`:

- **`hud`** — the official dark cyan palette, soft glow background and HUD header brackets;
- **`classic`** — the earlier flat `#11111B` background, previous semantic colours and no frame.

Switch with `theme hud` or `theme classic`; `theme` prints the active theme. Both themes keep the
same optimized terminal redraw logic; `classic` only replaces the gradient background with a solid
fill. `hud` stays the default as the official visual identity; `classic` is available when the
cheapest redraw is preferred. Before the HUD background optimization a single-series pilot measured
`classic` about 0.7-1.5 tok/s faster than `hud`; after it a second single-series pilot measured
about 0.0-0.7 tok/s (mean about 0.4). A third single-series run on the 16-bit-KV build measured a
1.6-2.0 tok/s gap at short context and 0.0-0.7 tok/s at long context, so `hud` stays the default.
See [MEASUREMENTS.md](MEASUREMENTS.md).

## Palette

The palette is defined once in `common/src/palette.rs`; kernel code maps it to the framebuffer.

| Role | Token | Hex |
|---|---|---|
| Terminal background | `BACKGROUND` | `#0A0E16` |
| Upper-right cyan glow | `GLOW_CYAN` | `#1C7091` |
| Lower-left blue glow | `GLOW_BLUE` | `#18426E` |
| Raised surface | `SURFACE` | `#111A27` |
| Borders and separators | `BORDER` | `#2C5367` |
| Primary accent | `ACCENT` | `#67E8F9` |
| Secondary accent | `ACCENT_DIM` | `#3AA8C9` |
| Main text | `TEXT` | `#F4F7FB` |
| Muted text | `MUTED` | `#8A9CB0` |
| Faint labels | `FAINT` | `#6C7086` |
| Titles | `TITLE` | `#B4BEFE` |
| Success | `SUCCESS` | `#A6E3A1` |
| Warning | `WARNING` | `#F9E2AF` |
| Error | `ERROR` | `#F38BA8` |
| Selection | `SELECTION` | `#16283A` |
| White | `WHITE` | `#FFFFFF` |
| Boot screen background | `BOOT_BACKGROUND` | `#11111B` |

## Surfaces

- The terminal background is `#0A0E16` with two soft radial glows: cyan from the upper-right
  corner and deep blue from the lower-left corner.
- Raised elements use `#111A27` with a `#2C5367` border and rounded corners.
- The boot screen keeps its own `#11111B` dark surface, progress ring and four-stage checklist.
- Screenshots and the social preview use the same colours as the running system.

### Classic theme

The `classic` theme keeps its original Catppuccin-style semantic colours and flat `#11111B`
background: title `#CBA6F7`, directory `#89DCEB`, text `#CDD6F4`, muted `#BAC2DE`, success
`#A6E3A1`, error `#F38BA8`, border `#313244`, surface `#181825`.

## Header frame

The top of the terminal is framed by two thin HUD corner brackets: a left bracket around the
clock and day and a right bracket around the RAM and version labels. Each bracket has a beveled
inner notch and a short accent bar. The rest of the display below the header is reserved for
user output, the editor and the prompt.

## Motion and emphasis

- Only the progress ring, progress bar, caret and active chat output animate.
- Primary actions and focus use `ACCENT`; secondary decoration uses `ACCENT_DIM` or `BORDER`.
- Error text and destructive confirmations use `ERROR`; success messages use `SUCCESS`.
