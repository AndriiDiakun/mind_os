from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "acpi_fadt.rs"


def test_acpi_fadt_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "acpi_fadt_tests")
