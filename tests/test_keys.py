from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "keys.rs"


def test_keys_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "keys_tests")
