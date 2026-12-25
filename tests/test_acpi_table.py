from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "acpi_table.rs"


def test_acpi_table_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "acpi_table_tests")
