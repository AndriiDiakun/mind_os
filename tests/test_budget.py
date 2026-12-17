from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "budget_unit.rs"


def test_budget_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "budget_tests")
