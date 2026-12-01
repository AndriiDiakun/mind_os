from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "utils" / "math.rs"


def test_math_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "math_tests")
