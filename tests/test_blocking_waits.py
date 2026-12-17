import re
from pathlib import Path

from tests.rust_unit import ROOT

TASK = ROOT / "src" / "kernel" / "task" / "mod.rs"
SYSCALL = ROOT / "src" / "kernel" / "user" / "syscall.rs"


def test_block_on_never_halts_with_interrupts_disabled() -> None:
    text = TASK.read_text(encoding="utf-8")
    start = text.find("pub fn block_on")
    end = text.find("pub struct WaitUntil", start)
    body = text[start:end]
    assert "interrupts::are_enabled()" in body
    halt = body.find("instructions::hlt()")
    assert halt != -1
    assert body.find("are_enabled") < halt


def test_syscall_mask_clears_the_interrupt_flag_on_entry() -> None:
    text = SYSCALL.read_text(encoding="utf-8")
    mask = text.find("SFMask::write(")
    assert mask != -1
    assert "RFlags::INTERRUPT_FLAG" in text[mask : mask + 200]


def test_syscall_dispatch_stays_on_the_entry_interrupt_state() -> None:
    text = SYSCALL.read_text(encoding="utf-8")
    start = text.find("fn syscall_dispatch")
    assert start != -1
    body = text[start : start + 200]
    assert not re.search(r"interrupts::(enable|disable)\(\)", body)
