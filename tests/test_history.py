from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "history_unit.rs"


def test_history_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "history_tests")
