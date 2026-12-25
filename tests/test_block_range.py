from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "block_range.rs"


def test_block_range_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "block_range_tests")
