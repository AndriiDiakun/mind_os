from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "acpi_i2c.rs"


def test_acpi_i2c_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "acpi_i2c_tests")
