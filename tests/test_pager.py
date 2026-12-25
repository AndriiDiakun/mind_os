from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "pager_unit.rs"


def test_pager_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "pager_tests")
