from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "keymap_unit.rs"


def test_keymap_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "keymap_tests")
