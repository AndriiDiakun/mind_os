from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "ntfs_unit.rs"


def test_ntfs_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "ntfs_tests")
