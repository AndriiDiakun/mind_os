from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "hid_core.rs"


def test_hid_core_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "hid_core_tests")
