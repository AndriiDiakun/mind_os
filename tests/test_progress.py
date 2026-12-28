from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "common" / "src" / "progress.rs"


def test_progress_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "progress_tests")
