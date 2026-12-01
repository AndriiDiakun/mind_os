from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "ata_identify_unit.rs"


def test_ata_identify_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "ata_identify_tests")
