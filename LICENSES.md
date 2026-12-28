# Licences in this repository

Different kinds of material carry different licences. Code and text are not the
same thing, and images are not code.

| Material | Licence | File |
|---|---|---|
| Source code (`src/`, `common/`, `user/`, `scripts/`, `build_support/`, `tests/`, `vendor/`, `run.py`, `build.rs`) | GNU GPL v3.0 only | [LICENSE](LICENSE) |
| Documentation and text (`README.md`, `README.uk.md`, `FEATURES.md`, `CHANGELOG.md`, `CREDITS.md`, `NOTICE`, `CITATION.cff`, `.zenodo.json`, `llms.txt`, `docs/INTERNALS.md`, `docs/MEASUREMENTS.md`, `docs/REPRODUCE.md`, `docs/mind-os-vision-*.md`) | GNU GPL v3.0 only | [LICENSE](LICENSE) |
| Technical report (`docs/PAPER.md`) | CC BY 4.0 | this file |
| Images: UI concepts (`docs/concepts/`), screenshots and photos (`docs/screenshots/`) | CC BY 4.0 | this file |
| Third-party crates | MPL-2.0, MIT OR Apache-2.0 or MIT | [NOTICE](NOTICE) |

## Code — GPL-3.0-only

`GPL-3.0-only` means version 3 of the GNU General Public License, with no
"or any later version" clause. The full text is in [LICENSE](LICENSE).

In short: you may use, study, modify and redistribute the code, including
commercially, as long as derivative works stay under the same licence and keep
the notices. There is no warranty.

## Images — CC BY 4.0

Images are licensed under the Creative Commons Attribution 4.0 International
licence: <https://creativecommons.org/licenses/by/4.0/>.

You may share and adapt them, including commercially, provided you give
appropriate credit, link to the licence and indicate whether changes were made.

Suggested attribution:

```text
UI concept by Andrii Diakun (Mind OS), CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

## Technical report — CC BY 4.0

`docs/PAPER.md` is a text document and is licensed under CC BY 4.0, so that it
can be quoted and reused in academic work with attribution. The code it
describes remains GPL-3.0-only.

Suggested attribution:

```text
Andrii Diakun, "Mind OS: an AI-native operating system in Rust with an
integrated LLM inference engine", technical report, v1.1.0, CC BY 4.0.
Source: https://github.com/AndriiDiakun/mind_os
```

The UI concepts in `docs/concepts/` are **design studies**: the boot-screen
study is implemented, while the System UI studies describe a direction that
does not exist in the code yet. When reusing a System UI study, keep the caption
"concept - not implemented".

## Names and marks

The GPL covers the code, not the identity of the project. The name **Mind OS**
(identifier `mind_os`) and the logo belong to the author. A fork may be
distributed under the GPL, but not under this name. The UI concept images are
licensed CC BY 4.0 as stated above; that does not grant use of the project name
or logo.
