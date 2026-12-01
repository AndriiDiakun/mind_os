from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "partition_unit.rs"


def test_partition_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "partition_tests")
