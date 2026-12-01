from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "usb" / "pool.rs"


def test_pool_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "usb_pool_tests")
