# Vision — an AI-native operating system, and its first stage

Mind OS is an experimental operating system for `x86_64`, designed and written by
**Andrii Diakun (Андрій Дякун)**. This document describes what the project is meant to become.

Nothing below exists in the code today. Today Mind OS is a bare-metal kernel that boots through
its own UEFI path into a text shell — see [../README.md](../README.md). This is the first stage of
development, and the honest description of a direction, not a feature list.

## The goal

The goal is an **AI-native operating system**: not a conventional OS with an assistant attached to
it, but a system whose primary object is the user's **context** — the goal, the history, the
decisions, the material — rather than folders and windows.

The desktop model comes from Xerox PARC: applications, windows, directories, files. The user is
responsible for reassembling their own context every morning: which files matter, what was decided,
what is next. An OS that can hold context can do that work itself.

## What "context, not folders" means concretely

- The unit of work is a **space** — research, development, a piece of knowledge — not a process and
  not a window. Files, notes, sources, conversations and models are already part of it.
- **Agents** replace the ritual of opening Explorer, a browser, an IDE and a terminal. An assistant
  acts inside the space with the permissions it was given.
- **Context is the primary object.** Open tasks, the last commit, architecture, decisions and the
  reason behind them are first-class state. "Continue work on Mind OS" is a valid command, and the
  system assembles the working set itself.
- **Files do not disappear.** They remain the durable, inspectable storage layer. They stop being
  the interface.
- **Everything stays observable.** A user can always see what the system knows, where it came from
  and why an agent did what it did. 

## Offline and online intelligence

The system must be useful with the network cable unplugged, and better with it plugged in.

- **Offline.** A local model and deterministic tools work on local data: search, summaries,
  "what was I doing", "what changed", code navigation. No network, no accounts, no telemetry. This
  is the baseline, not a degraded mode.
- **Online.** Remote models are used when the user allows it, through explicit, revocable
  capabilities. The network extends the system; it is never a requirement for booting or working.
- **The kernel stays a kernel.** No model inference, no AI policy and no prompt handling in Ring 0.
  Models run in user space like any other service, with the same permission model.
- **Hardware honesty.** Local inference needs RAM, GPU or NPU support and drivers the project does
  not have yet. Until then the offline path is deterministic tooling, and the documentation says so.

## What it requires, in order

1. **M6 — user space.** Own page tables, Ring 3, syscalls, a program loader, `init` / `shell` as
   user-mode programs. This is the line after which the word "OS" is earned.
2. **M7 — scheduling and scale.** Preemptive processes, then SMP.
3. **M8 — graphics.** A framebuffer UI toolkit, input routing and a simple compositor.
4. **M9 — context and agents.** A content store over the VFS with indexes, a capability-based API,
   a network stack and a model runtime. Remote models first; local inference after GPU/NPU drivers.

No dates: each stage ships only when it works on the four test machines.

## First honest demo

After M6 and a minimal slice of M9: an assistant running as a user-space process that reads a
project through a capability API and answers "what was I doing / what is next", with explicit
permissions and no network. Remote models come after the network stack; until then the demo stays
deterministic and local.

## What this is not

- Not a claim that any of it works today.
- Not a promise of a release date or a product.
- Not an LLM in Ring 0.
- Not "the first AI-native OS" as a marketing claim; the category is still being defined, and this
  project is one attempt to build it from the kernel up.

## Principles

- The kernel stays a kernel: no AI logic in Ring 0.
- Context access is explicit and revocable; no ambient authority.
- User data stays local and inspectable.
- The system works offline first; the network is an extension.
- Concepts are labelled as concepts; screenshots are real.
