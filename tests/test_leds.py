from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "leds.rs"


def test_leds_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "leds_tests")
