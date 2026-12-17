from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "elf.rs"


def test_user_elf_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_elf_tests")
