from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "i2c" / "lpss_spec.rs"


def test_lpss_spec_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "lpss_spec_tests")
