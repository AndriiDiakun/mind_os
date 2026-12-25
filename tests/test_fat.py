from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "fat_unit.rs"


def test_fat_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "fat_tests")
