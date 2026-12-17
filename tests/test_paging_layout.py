import re
from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "memory" / "paging" / "layout.rs"
ABI = ROOT / "src" / "kernel" / "user" / "abi.rs"

PATTERN = re.compile(r"pub const USER_VA_BASE: u64 = (0x[0-9A-Fa-f_]+);")


def user_va_base(path: Path) -> int:
    match = PATTERN.search(path.read_text(encoding="utf-8"))
    assert match, f"USER_VA_BASE not found in {path}"
    return int(match.group(1).replace("_", ""), 0)


def test_paging_layout_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "paging_layout_tests")


def test_user_va_base_matches_the_abi_window() -> None:
    assert user_va_base(SOURCE) == user_va_base(ABI)
