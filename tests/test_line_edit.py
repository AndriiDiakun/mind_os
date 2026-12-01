from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "line_edit_unit.rs"


def test_line_edit_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "line_edit_tests")
