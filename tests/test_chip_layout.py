from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "chip_layout_unit.rs"


def test_chip_layout_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "chip_layout_tests")
