from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "ahci_fis_unit.rs"


def test_ahci_fis_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "ahci_fis_tests")
