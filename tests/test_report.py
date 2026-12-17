from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "report_unit.rs"


def test_report_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "report_tests")
