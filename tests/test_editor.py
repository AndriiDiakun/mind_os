from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "editor_unit.rs"


def test_editor_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "editor_tests")
