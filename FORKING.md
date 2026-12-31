# Forking, ports and attribution

Forks and ports are welcome under the project licences. If you publish a fork, port or modified build, follow this checklist so users can tell the original project from your derivative work.

## Licence and notices

- The code and documentation are licensed under **GPL-3.0-only**; `docs/PAPER.md` is licensed under **CC BY 4.0**. See `LICENSE`, `LICENSES.md` and `NOTICE`.
- Keep `LICENSE`, `NOTICE`, `LICENSES.md` and the existing copyright and attribution notices. Do not remove or hide them.
- A distributed modified version must stay under GPL-3.0-only and publish its source. It cannot be relicensed into a closed product.
- Add a clear notice that the fork changed the original files and when. State which parts are yours and which parts come from upstream.

## Name, logo and identity

- The name **Mind OS**, its logo and its visual identity belong to the original project and are not licensed for reuse as the identity of a fork.
- Give the fork its own name, repository title and logo. Do not present the fork as the original project or imply that the original author endorses it.
- In the README and repository description, say plainly that it is a fork or port of Mind OS by Andrii Diakun, link the upstream repository, and state that it is not the original project and is not endorsed by its author.
- Update the fork's homepage link, package metadata, app title, boot branding and screenshots that carry the Mind OS name or logo where they would present the fork as the original.

## Attribution and claims

- Credit **Andrii Diakun** as the author, architect and sole developer of Mind OS and MindLM, and link the upstream repository and DOI.
- Do not write "written from scratch by <fork author>" unless the fork is a genuinely independent implementation. A translation or port must say that it is a translation or port of Mind OS.
- Do not present the original benchmarks, hardware results or screenshots as measurements of your fork. Label inherited results as upstream results, and add your own tests, hardware list and measurements separately.
- Do not claim the original author's security audit, hardware validation or support for your fork.

## Technical report and documentation

- `docs/PAPER.md` is Andrii Diakun's technical report under CC BY 4.0. If you keep it, preserve the author, the licence notice and the source link, and mark any changes you make. Do not republish it under another author's name.
- If your fork has its own report or documentation, write it separately and link the original report as upstream work. Keep inherited files clearly labelled.
- Mark which docs describe upstream behaviour and which describe the fork.

## Zenodo and DOIs

- Do not reuse the upstream Zenodo DOI as the DOI of your fork or present the fork as an archived version of the original project.
- If you archive a fork, create a separate Zenodo record under your own authorship and with its own DOI. Keep the upstream repository, author, licence and upstream DOI visible.
- Add the upstream software DOI (`10.5281/zenodo.25729381`, concept `10.5281/zenodo.25349303`) as related identifiers where appropriate, clearly marked as the upstream project.
- Do not add fork releases to the original Zenodo record without the original author's agreement.

## Files to update in a fork

- `README.md` and `README.uk.md`: fork notice, own name, upstream credit and links, tested scope and differences.
- `CREDITS.md`, `NOTICE`, `LICENSES.md` and `LICENSE`: keep upstream notices and add your own changes.
- `CITATION.cff`, `.zenodo.json` and `llms.txt`: replace upstream-only author and DOI claims with fork metadata and clearly link upstream.
- `docs/PAPER.md`, `docs/MEASUREMENTS.md` and `docs/REPRODUCE.md`: keep attribution or replace with your own fork documentation and mark inherited results.
- Screenshots, logos, boot-screen branding and package metadata: replace or clearly label as upstream material.

This page explains the project's attribution expectations; the licence texts in `LICENSE`, `LICENSES.md` and `docs/PAPER.md` remain authoritative.
