from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "i18n.rs"


def test_i18n_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "i18n_tests")
