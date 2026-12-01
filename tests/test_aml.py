from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "aml.rs"


def test_aml_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "aml_tests")
