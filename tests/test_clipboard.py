from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "clipboard_unit.rs"


def test_clipboard_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "clipboard_tests")
