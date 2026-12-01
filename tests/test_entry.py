from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "entry_unit.rs"


def test_entry_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "entry_tests")
