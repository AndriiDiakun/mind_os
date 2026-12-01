from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "tests" / "listing_unit.rs"


def test_listing_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "listing_tests")
