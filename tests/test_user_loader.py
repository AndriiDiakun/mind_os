from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "loader_unit.rs"


def test_user_loader_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_loader_tests")
